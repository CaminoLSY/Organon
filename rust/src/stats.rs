//! Evaluation statistics matching `tests/oracle/eval_stats.py`.
//!
//! * `reliability`: exact unbiased pass@k, plug-in pass^k, all-k without
//!   replacement and the Wilson score interval.
//! * `judge_calibration`: Rogan-Gladen bias correction with a delta-method CI.
//! * `multiplicity`: Holm-Bonferroni (FWER) and Benjamini-Hochberg (FDR).
//! * `evalue_combine`: exact-decimal e-value product and average.
//!
//! All combinatorial counts and e-value decisions use exact rationals
//! (`BigRational`); floating-point arithmetic follows the reference operation
//! order for display values.

use crate::rational::{fraction_string, json_decimal_number, parse_nonnegative_decimal};
use crate::ToolError;
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};
use serde_json::{json, Value};
use std::cmp::Ordering;

/// Maximum number of factors allowed in an exact binomial coefficient.
const MAX_BINOMIAL_FACTORS: i64 = 10_000;

/// Horner evaluation matching left-to-right rational-polynomial order.
fn horner(r: f64, coefficients: &[f64]) -> f64 {
    let mut iter = coefficients.iter();
    let mut accumulator = *iter.next().expect("coefficient list is never empty");
    for coefficient in iter {
        accumulator = accumulator * r + *coefficient;
    }
    accumulator
}

/// Wichura AS241 inverse standard normal CDF, matching CPython's
/// `statistics.NormalDist().inv_cdf` rational approximation (including the
/// corrected tail-branch denominator used by CPython 3.14).
#[allow(clippy::excessive_precision, clippy::inconsistent_digit_grouping)]
fn normal_inv_cdf(p: f64) -> f64 {
    let q = p - 0.5;
    if q.abs() <= 0.425 {
        let r = 0.180_625 - q * q;
        let numerator = q * horner(
            r,
            &[
                2509.080_928_730_122_7,
                33430.575_583_588_128,
                67265.770_927_008_7,
                45921.953_931_549_87,
                13731.693_765_509_46,
                1971.590_950_306_551_4,
                133.141_667_891_784_38,
                3.387_132_872_796_366_6,
            ],
        );
        let denominator = horner(
            r,
            &[
                5226.495_278_852_855,
                28729.085_735_721_943,
                39307.895_800_092_71,
                21213.794_301_586_596,
                5394.196_021_424_751,
                687.187_007_492_057_9,
                42.313_330_701_600_91,
                1.0,
            ],
        );
        return numerator / denominator;
    }

    let r = if q > 0.0 { 1.0 - p } else { p };
    let mut r = (-r.ln()).sqrt();
    let mut value = if r <= 5.0 {
        r -= 1.6;
        let numerator = horner(
            r,
            &[
                7.745_450_142_783_414e-4,
                0.022_723_844_989_269_184,
                0.241_780_725_177_450_62,
                1.270_458_252_452_368_4,
                3.647_848_324_763_204_6,
                5.769_497_221_460_691,
                4.630_337_846_156_545,
                1.423_437_110_749_683_6,
            ],
        );
        let denominator = horner(
            r,
            &[
                1.050_750_071_644_416_8e-9,
                5.475_938_084_995_345e-4,
                0.015_198_666_563_616_457,
                0.148_103_976_427_480_07,
                0.689_767_334_985_1,
                1.676_384_830_183_803_8,
                2.053_191_626_637_759,
                1.0,
            ],
        );
        numerator / denominator
    } else {
        r -= 5.0;
        let numerator = horner(
            r,
            &[
                2.010_334_399_292_288_1e-7,
                2.711_555_568_743_487_6e-5,
                0.001_242_660_947_388_078_4,
                0.026_532_189_526_576_124,
                0.296_560_571_828_504_9,
                1.784_826_539_917_291_3,
                5.463_784_911_164_114,
                6.657_904_643_501_104,
            ],
        );
        let denominator = horner(
            r,
            &[
                2.044_263_103_389_939_7e-15,
                1.421_511_758_316_445_9e-7,
                1.846_318_317_510_054_7e-5,
                7.868_691_311_456_133e-4,
                0.014_875_361_290_850_615,
                0.136_929_880_922_735_8,
                0.599_832_206_555_887_9,
                1.0,
            ],
        );
        numerator / denominator
    };
    if q < 0.0 {
        value = -value;
    }
    value
}

/// Two-sided normal critical value `z` such that `P(|Z| > z) = alpha`.
pub fn z_critical(alpha: f64) -> Result<f64, ToolError> {
    if !(alpha > 0.0 && alpha < 1.0) {
        return Err(ToolError::invalid(
            "alpha must lie strictly between 0 and 1.",
        ));
    }
    let half = alpha / 2.0;
    if half == 0.0 {
        return Err(ToolError::invalid(
            "alpha is too small to represent its half-tail probability.",
        ));
    }
    Ok(-normal_inv_cdf(half))
}

fn binomial(n: i64, k: i64) -> Result<BigInt, ToolError> {
    if n < 0 || k < 0 {
        return Err(ToolError::invalid(
            "binomial arguments must be nonnegative.",
        ));
    }
    let k = k.min(n - k);
    if k > MAX_BINOMIAL_FACTORS {
        return Err(ToolError::invalid(format!(
            "n and k are too large for exact binomial computation (limit: {MAX_BINOMIAL_FACTORS} factors)."
        )));
    }
    let mut result = BigInt::one();
    for i in 1..=k {
        result = (result * BigInt::from(n - k + i)) / BigInt::from(i);
    }
    Ok(result)
}

fn rational_to_f64(value: &BigRational) -> f64 {
    match (value.numer().to_f64(), value.denom().to_f64()) {
        (Some(numerator), Some(denominator)) => numerator / denominator,
        _ => f64::NAN,
    }
}

fn exact_fraction_json(value: &BigRational) -> Value {
    json!({"exact": fraction_string(value), "float": rational_to_f64(value)})
}

/// Unbiased pass@k, plug-in pass^k, all-k without replacement and Wilson CI.
///
/// `n` is the number of trials, `c` the number of successes and `k` the
/// sample size drawn without replacement.
pub fn reliability_value(n: i64, c: i64, k: i64, alpha: f64) -> Result<Value, ToolError> {
    if n < 1 {
        return Err(ToolError::invalid("trials must be at least 1."));
    }
    if !(0 <= c && c <= n) {
        return Err(ToolError::invalid(
            "successes must be between 0 and trials.",
        ));
    }
    if !(1 <= k && k <= n) {
        return Err(ToolError::invalid("k must be between 1 and trials."));
    }
    let z = z_critical(alpha)?;

    // Exact unbiased pass@k = 1 - C(n - c, k) / C(n, k).
    let pass_at_k = if n - c < k {
        BigRational::one()
    } else {
        BigRational::one() - BigRational::new(binomial(n - c, k)?, binomial(n, k)?)
    };

    let p_fraction = BigRational::new(BigInt::from(c), BigInt::from(n));
    let pass_pow_k_iid = (c as f64 / n as f64).powf(k as f64);
    let all_k_without_replacement = if c >= k {
        BigRational::new(binomial(c, k)?, binomial(n, k)?)
    } else {
        BigRational::zero()
    };

    // Wilson score interval for the single-trial success rate.
    let p_hat = c as f64 / n as f64;
    let trials = n as f64;
    let denom = 1.0 + (z * z) / trials;
    let center = (p_hat + (z * z) / (2.0 * trials)) / denom;
    let half =
        (z / denom) * ((p_hat * (1.0 - p_hat)) / trials + (z * z) / (4.0 * trials * trials)).sqrt();
    let wilson = [f64::max(0.0, center - half), f64::min(1.0, center + half)];

    Ok(json!({
        "trials": n,
        "successes": c,
        "k": k,
        "alpha": alpha,
        "single_trial_rate": {
            "exact": fraction_string(&p_fraction),
            "float": p_hat,
            "wilson_ci": wilson,
        },
        "pass_at_k_unbiased": exact_fraction_json(&pass_at_k),
        "pass_pow_k_iid": pass_pow_k_iid,
        "all_k_without_replacement": exact_fraction_json(&all_k_without_replacement),
    }))
}

/// Holm-Bonferroni (FWER) and Benjamini-Hochberg (FDR) adjusted p-values.
pub fn multiplicity_value(pvals: &[f64], alpha: f64) -> Result<Value, ToolError> {
    if pvals.is_empty() {
        return Err(ToolError::invalid("Provide at least one p-value."));
    }
    if !(alpha > 0.0 && alpha < 1.0) {
        return Err(ToolError::invalid(
            "alpha must lie strictly between 0 and 1.",
        ));
    }
    for p in pvals {
        if !p.is_finite() || !(0.0..=1.0).contains(p) {
            return Err(ToolError::invalid(format!(
                "Every p-value must be finite in [0, 1]; got {p:?}."
            )));
        }
    }
    let m = pvals.len();
    let mut order: Vec<usize> = (0..m).collect();
    // Stable sort by raw p-value, matching Python's `sorted`.
    order.sort_by(|&left, &right| {
        pvals[left]
            .partial_cmp(&pvals[right])
            .unwrap_or(Ordering::Equal)
    });

    // Holm-Bonferroni (FWER, step-down).
    let mut holm_sorted = vec![0.0_f64; m];
    let mut running_max = 0.0_f64;
    for (rank, &idx) in order.iter().enumerate() {
        let val = f64::min(1.0, (m - rank) as f64 * pvals[idx]);
        running_max = f64::max(running_max, val);
        holm_sorted[rank] = running_max;
    }
    let mut holm = vec![0.0_f64; m];
    for (rank, &idx) in order.iter().enumerate() {
        holm[idx] = holm_sorted[rank];
    }

    // Benjamini-Hochberg (FDR, step-up).
    let mut bh_sorted = vec![0.0_f64; m];
    let mut running_min = 1.0_f64;
    for rank in (0..m).rev() {
        let idx = order[rank];
        let val = f64::min(1.0, (m as f64 / (rank + 1) as f64) * pvals[idx]);
        running_min = f64::min(running_min, val);
        bh_sorted[rank] = running_min;
    }
    let mut bh = vec![0.0_f64; m];
    for (rank, &idx) in order.iter().enumerate() {
        bh[idx] = bh_sorted[rank];
    }

    let mut items = Vec::with_capacity(m);
    let mut holm_rejected = 0usize;
    let mut bh_rejected = 0usize;
    for (index, p) in pvals.iter().enumerate() {
        let reject_holm = holm[index] <= alpha;
        let reject_bh = bh[index] <= alpha;
        if reject_holm {
            holm_rejected += 1;
        }
        if reject_bh {
            bh_rejected += 1;
        }
        items.push(json!({
            "index": index,
            "p_raw": p,
            "p_holm_fwer": holm[index],
            "reject_holm": reject_holm,
            "q_bh_fdr": bh[index],
            "reject_bh": reject_bh,
        }));
    }
    Ok(json!({
        "m": m,
        "alpha": alpha,
        "holm_rejected_count": holm_rejected,
        "bh_rejected_count": bh_rejected,
        "results": items,
    }))
}

/// Exact-decimal e-value combination: product (sequential/independent) and
/// equal-weight average (arbitrary dependence, fixed sample).
pub fn evalue_combine_value(evalues: &[String], alpha: &str) -> Result<Value, ToolError> {
    if evalues.is_empty() {
        return Err(ToolError::invalid("Provide at least one e-value."));
    }
    let level = parse_nonnegative_decimal(alpha)?;
    if !(level > BigRational::zero() && level < BigRational::one()) {
        return Err(ToolError::invalid(
            "alpha must lie strictly between 0 and 1.",
        ));
    }
    let threshold = BigRational::new(level.denom().clone(), level.numer().clone());
    let mut product = BigRational::one();
    let mut total = BigRational::zero();
    for token in evalues {
        let value = parse_nonnegative_decimal(token)?;
        product *= &value;
        total += &value;
    }
    let average = total / BigRational::from_integer(BigInt::from(evalues.len()));

    let product_anytime_p = if product > BigRational::one() {
        json_decimal_number(&BigRational::new(
            product.denom().clone(),
            product.numer().clone(),
        ))
    } else {
        json!(1.0)
    };
    let average_fixed_sample_p = if average > BigRational::one() {
        json_decimal_number(&BigRational::new(
            average.denom().clone(),
            average.numer().clone(),
        ))
    } else {
        json!(1.0)
    };
    Ok(json!({
        "count": evalues.len(),
        "alpha": json_decimal_number(&level),
        "rejection_threshold": json_decimal_number(&threshold),
        "precision": "Decisions use exact input decimals. Display uses up to 34 significant digits.",
        "sequential_or_independent_product": {
            "e_product": json_decimal_number(&product),
            "anytime_p": product_anytime_p,
            "reject": product >= threshold,
            "validity_condition": "Requires each e_i to satisfy E[e_i | past] <= 1 under H0 (independent or sequential filtration).",
        },
        "arbitrary_dependence_average": {
            "e_average": json_decimal_number(&average),
            "fixed_sample_p": average_fixed_sample_p,
            "reject": average >= threshold,
            "validity_condition": "Fixed set of valid e-values for the same null, equal weights. No optional stopping guarantee.",
        },
    }))
}

/// Rogan-Gladen bias-corrected positive rate with delta-method CI.
#[allow(clippy::too_many_arguments)]
pub fn judge_calibration_value(
    flagged: i64,
    total: i64,
    tp: i64,
    fn_count: i64,
    tn: i64,
    fp: i64,
    alpha: f64,
) -> Result<Value, ToolError> {
    if total < 1 || !(0 <= flagged && flagged <= total) {
        return Err(ToolError::invalid(
            "total must be >= 1 and 0 <= flagged <= total.",
        ));
    }
    if tp < 0 || fn_count < 0 || tn < 0 || fp < 0 {
        return Err(ToolError::invalid(
            "Calibration counts (tp, fn, tn, fp) must be nonnegative.",
        ));
    }
    let n_pos = tp + fn_count;
    let n_neg = tn + fp;
    if n_pos < 1 || n_neg < 1 {
        return Err(ToolError::invalid(
            "Calibration slice needs at least one true positive (tp+fn>=1) and one true negative (tn+fp>=1).",
        ));
    }
    let z = z_critical(alpha)?;
    let p_obs = flagged as f64 / total as f64;
    let q1 = tp as f64 / n_pos as f64;
    let q0 = tn as f64 / n_neg as f64;
    let false_positive_rate = BigRational::new(BigInt::from(fp), BigInt::from(n_neg));
    let separation = BigRational::new(BigInt::from(tp), BigInt::from(n_pos)) - &false_positive_rate;
    if separation.is_zero() {
        return Err(ToolError::invalid(
            "Sensitivity equals the false-positive rate; prevalence is unidentified.",
        ));
    }
    if separation.is_negative() {
        return Err(ToolError::invalid(
            "Inverted judge: verify label orientation before calibration.",
        ));
    }
    let youden_j = rational_to_f64(&separation);
    let theta_ratio = (BigRational::new(BigInt::from(flagged), BigInt::from(total))
        - &false_positive_rate)
        / &separation;
    let theta_raw = rational_to_f64(&theta_ratio);
    let theta_clamped = theta_raw.clamp(0.0, 1.0);

    let var_p = p_obs * (1.0 - p_obs) / total as f64;
    let var_q1 = q1 * (1.0 - q1) / n_pos as f64;
    let var_q0 = q0 * (1.0 - q0) / n_neg as f64;
    let var_theta = (var_p
        + (theta_raw * theta_raw) * var_q1
        + ((1.0 - theta_raw) * (1.0 - theta_raw)) * var_q0)
        / (youden_j * youden_j);
    let se = f64::max(0.0, var_theta).sqrt();
    let ci_raw = [theta_raw - z * se, theta_raw + z * se];
    let lower = f64::max(0.0, ci_raw[0]);
    let upper = f64::min(1.0, ci_raw[1]);
    let mut warnings: Vec<&str> = Vec::new();
    if lower > upper {
        warnings.push("Interval misses [0, 1]. Check label definitions and calibration transfer.");
    }
    if tp
        .min(tn)
        .min(fp)
        .min(fn_count)
        .min(flagged)
        .min(total - flagged)
        == 0
    {
        warnings.push("Zero cell: the delta approximation can understate uncertainty.");
    }
    if youden_j <= z * (var_q1 + var_q0).sqrt() {
        warnings.push("Calibration separation is weak. The ratio approximation may be unstable.");
    }

    Ok(json!({
        "eval_sample": {
            "flagged": flagged,
            "total": total,
            "observed_positive_rate": p_obs,
        },
        "calibration_slice": {
            "tp": tp,
            "fn": fn_count,
            "tn": tn,
            "fp": fp,
            "sensitivity_q1": q1,
            "specificity_q0": q0,
            "youden_j": youden_j,
        },
        "corrected_positive_rate": {
            "raw": theta_raw,
            "clamped": theta_clamped,
            "out_of_bounds_warning": !(0.0..=1.0).contains(&theta_raw),
            "delta_method_se": se,
            "alpha": alpha,
            "ci_raw": ci_raw,
            "ci_clamped": if lower <= upper { json!([lower, upper]) } else { Value::Null },
            "warnings": warnings,
            "assumptions": "Independent evaluation and calibration samples; stable conditional error rates.",
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(left: f64, right: f64) -> bool {
        (left - right).abs() <= 1e-12 * f64::max(1.0, right.abs())
    }

    #[test]
    fn z_critical_matches_cpython_normal_dist() {
        // Values from Python: -NormalDist().inv_cdf(alpha / 2).
        // Values printed by Python: -NormalDist().inv_cdf(alpha / 2).
        let cases = [
            (0.05, 1.959_963_984_540_053_8),
            (0.01, 2.575_829_303_548_9),
            (0.1, 1.644_853_626_951_472_6),
            (0.001, 3.290_526_731_491_894_5),
            (0.5, 0.674_489_750_196_081_7),
        ];
        for (alpha, expected) in cases {
            let z = z_critical(alpha).unwrap();
            assert!(
                (z - expected).abs() <= 1e-12,
                "alpha {alpha}: got {z}, expected {expected}"
            );
        }
        // Extreme tails exercise the r > 5 branch.
        let extreme = z_critical(1e-12).unwrap();
        assert!(
            (extreme - 7.130_506_848_171_323).abs() <= 1e-10,
            "extreme z: {extreme}"
        );
        assert!(z_critical(0.0).is_err());
        assert!(z_critical(1.0).is_err());
        assert!(z_critical(-0.1).is_err());
    }

    #[test]
    fn reliability_matches_reference_examples() {
        let single = reliability_value(10, 6, 1, 0.05).unwrap();
        assert_eq!(single["pass_at_k_unbiased"]["exact"], "3/5");
        assert_eq!(single["single_trial_rate"]["exact"], "3/5");
        assert_eq!(single["all_k_without_replacement"]["exact"], "3/5");
        assert!(close(single["pass_pow_k_iid"].as_f64().unwrap(), 0.6));
        assert!(close(
            single["pass_at_k_unbiased"]["float"].as_f64().unwrap(),
            0.6
        ));
        let wilson = single["single_trial_rate"]["wilson_ci"].as_array().unwrap();
        assert!(close(wilson[0].as_f64().unwrap(), 0.312_673_769_733_658_35));
        assert!(close(wilson[1].as_f64().unwrap(), 0.831_819_670_293_763_9));

        // pass@3 = 1 - C(4,3)/C(10,3) = 29/30; all-3 = C(6,3)/C(10,3) = 1/6; 0.6^3 = 0.216.
        let triple = reliability_value(10, 6, 3, 0.05).unwrap();
        assert_eq!(triple["pass_at_k_unbiased"]["exact"], "29/30");
        assert_eq!(triple["all_k_without_replacement"]["exact"], "1/6");
        assert!(close(triple["pass_pow_k_iid"].as_f64().unwrap(), 0.216));

        // Edge cases: no successes, all successes, k == n.
        let zero = reliability_value(5, 0, 2, 0.05).unwrap();
        assert_eq!(zero["pass_at_k_unbiased"]["exact"], "0");
        assert_eq!(zero["pass_pow_k_iid"], 0.0);
        let full = reliability_value(7, 7, 4, 0.01).unwrap();
        assert_eq!(full["pass_at_k_unbiased"]["exact"], "1");
        assert_eq!(full["all_k_without_replacement"]["exact"], "1");
    }

    #[test]
    fn reliability_rejects_invalid_arguments() {
        assert!(reliability_value(0, 0, 1, 0.05).is_err());
        assert!(reliability_value(10, 11, 1, 0.05).is_err());
        assert!(reliability_value(10, -1, 1, 0.05).is_err());
        assert!(reliability_value(10, 5, 0, 0.05).is_err());
        assert!(reliability_value(10, 5, 11, 0.05).is_err());
        assert!(reliability_value(10, 5, 1, 0.0).is_err());
        assert!(reliability_value(10, 5, 1, 1.0).is_err());
        assert!(reliability_value(10, 5, 1, f64::NAN).is_err());
    }

    #[test]
    fn multiplicity_holm_and_bh_match_reference() {
        let out = multiplicity_value(&[0.01, 0.04, 0.03], 0.05).unwrap();
        let items = out["results"].as_array().unwrap();
        let holm: Vec<bool> = items
            .iter()
            .map(|i| i["reject_holm"].as_bool().unwrap())
            .collect();
        let bh: Vec<bool> = items
            .iter()
            .map(|i| i["reject_bh"].as_bool().unwrap())
            .collect();
        assert_eq!(holm, vec![true, false, false]);
        assert_eq!(bh, vec![true, true, true]);
        assert_eq!(out["holm_rejected_count"], 1);
        assert_eq!(out["bh_rejected_count"], 3);
        assert_eq!(out["m"], 3);
        assert!(close(items[0]["p_holm_fwer"].as_f64().unwrap(), 0.03));
        assert!(close(items[1]["p_holm_fwer"].as_f64().unwrap(), 0.06));
        assert!(close(items[2]["p_holm_fwer"].as_f64().unwrap(), 0.06));
        assert!(close(items[0]["q_bh_fdr"].as_f64().unwrap(), 0.03));
        assert!(close(items[1]["q_bh_fdr"].as_f64().unwrap(), 0.04));
        assert!(close(items[2]["q_bh_fdr"].as_f64().unwrap(), 0.04));

        assert!(multiplicity_value(&[], 0.05).is_err());
        assert!(multiplicity_value(&[0.5], 1.0).is_err());
        assert!(multiplicity_value(&[1.5], 0.05).is_err());
        assert!(multiplicity_value(&[-0.1], 0.05).is_err());
        assert!(multiplicity_value(&[f64::NAN], 0.05).is_err());
    }

    #[test]
    fn evalue_combine_uses_exact_decimals() {
        let evals = vec!["2.0".to_string(), "10.0".to_string()];
        let out = evalue_combine_value(&evals, "0.05").unwrap();
        assert_eq!(out["alpha"], 0.05);
        assert_eq!(out["rejection_threshold"], 20.0);
        assert_eq!(out["sequential_or_independent_product"]["e_product"], 20.0);
        assert_eq!(out["sequential_or_independent_product"]["anytime_p"], 0.05);
        assert_eq!(out["sequential_or_independent_product"]["reject"], true);
        assert_eq!(out["arbitrary_dependence_average"]["e_average"], 6.0);
        assert_eq!(
            out["arbitrary_dependence_average"]["fixed_sample_p"],
            "0.1666666666666666666666666666666667"
        );
        assert_eq!(out["arbitrary_dependence_average"]["reject"], false);

        // Exact threshold decisions: a binary64 product would round both to 20.
        let just_above = vec![
            "4.000000000000000000000000000000001".to_string(),
            "5".to_string(),
        ];
        assert_eq!(
            evalue_combine_value(&just_above, "0.05").unwrap()["sequential_or_independent_product"]
                ["reject"],
            true
        );
        let just_below = vec![
            "3.999999999999999999999999999999999".to_string(),
            "5".to_string(),
        ];
        assert_eq!(
            evalue_combine_value(&just_below, "0.05").unwrap()["sequential_or_independent_product"]
                ["reject"],
            false
        );

        // Beyond binary64 range the displayed value becomes a decimal string.
        let huge = evalue_combine_value(&["1e400".to_string()], "0.05").unwrap();
        assert_eq!(
            huge["sequential_or_independent_product"]["e_product"],
            "1.000000000000000000000000000000000E+400"
        );
        assert_eq!(huge["sequential_or_independent_product"]["reject"], true);

        assert!(evalue_combine_value(&[], "0.05").is_err());
        assert!(evalue_combine_value(&["-1".to_string()], "0.05").is_err());
        assert!(evalue_combine_value(&["NaN".to_string()], "0.05").is_err());
        assert!(evalue_combine_value(&["2".to_string()], "1").is_err());
    }

    #[test]
    fn judge_calibration_handles_rogan_gladen_and_errors() {
        let out = judge_calibration_value(50, 100, 40, 10, 40, 10, 0.05).unwrap();
        assert!(close(
            out["calibration_slice"]["youden_j"].as_f64().unwrap(),
            0.6
        ));
        assert!(close(
            out["corrected_positive_rate"]["raw"].as_f64().unwrap(),
            0.5
        ));
        assert!(close(
            out["corrected_positive_rate"]["clamped"].as_f64().unwrap(),
            0.5
        ));
        assert!(close(
            out["corrected_positive_rate"]["delta_method_se"]
                .as_f64()
                .unwrap(),
            0.106_718_737_290_547_47
        ));
        assert_eq!(
            out["corrected_positive_rate"]["warnings"]
                .as_array()
                .unwrap()
                .len(),
            0
        );

        // Separation == 0 and inverted judges are rejected.
        assert!(judge_calibration_value(50, 100, 20, 20, 20, 20, 0.05).is_err());
        assert!(judge_calibration_value(50, 100, 10, 30, 30, 10, 0.05).is_err());
        assert!(judge_calibration_value(50, 0, 10, 10, 10, 10, 0.05).is_err());
    }
}
