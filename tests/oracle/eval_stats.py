"""Statistical helpers for agent/model evaluation and inference.

Pure standard-library calculations for four error-prone analyses:
  - reliability: pass@k, plug-in pass^k, all-k without replacement, Wilson interval
  - judge-cal: bias-corrected LLM-judge positive rate (Rogan-Gladen) with delta-method CI
  - multiplicity: Holm-Bonferroni (FWER) and Benjamini-Hochberg (FDR) adjusted p-values
  - evalue-combine: conditional product and fixed-set average e-values
"""
import argparse
import json
import math
from decimal import Decimal, InvalidOperation, localcontext
from fractions import Fraction
from statistics import NormalDist


def z_critical(alpha):
    if not (0.0 < alpha < 1.0):
        raise ValueError("alpha must lie strictly between 0 and 1.")
    if alpha / 2.0 == 0.0:
        raise ValueError("alpha is too small to represent its half-tail probability.")
    return -NormalDist().inv_cdf(alpha / 2.0)


def reliability(trials, successes, k, *, alpha=0.05):
    if trials < 1:
        raise ValueError("trials must be at least 1.")
    if not (0 <= successes <= trials):
        raise ValueError("successes must be between 0 and trials.")
    if not (1 <= k <= trials):
        raise ValueError("k must be between 1 and trials.")
    z = z_critical(alpha)

    # Exact unbiased pass@k = 1 - C(n - c, k) / C(n, k)
    if trials - successes < k:
        pass_at_k_frac = Fraction(1, 1)
    else:
        pass_at_k_frac = Fraction(1, 1) - Fraction(math.comb(trials - successes, k), math.comb(trials, k))

    # Empirical i.i.d. pass^k = (c / n)^k and exact without-replacement all-k probability C(c, k) / C(n, k)
    p_frac = Fraction(successes, trials)
    pass_pow_k_iid = (successes / trials) ** k
    all_k_wor_frac = Fraction(math.comb(successes, k), math.comb(trials, k)) if successes >= k else Fraction(0, 1)

    # Wilson score interval for single-trial success rate p
    p_hat = successes / trials
    denom = 1.0 + (z * z) / trials
    center = (p_hat + (z * z) / (2.0 * trials)) / denom
    half = (z / denom) * math.sqrt((p_hat * (1.0 - p_hat)) / trials + (z * z) / (4.0 * trials * trials))
    wilson = [max(0.0, center - half), min(1.0, center + half)]

    return {
        "trials": trials,
        "successes": successes,
        "k": k,
        "alpha": alpha,
        "single_trial_rate": {"exact": str(p_frac), "float": p_hat, "wilson_ci": wilson},
        "pass_at_k_unbiased": {"exact": str(pass_at_k_frac), "float": float(pass_at_k_frac)},
        "pass_pow_k_iid": pass_pow_k_iid,
        "all_k_without_replacement": {"exact": str(all_k_wor_frac), "float": float(all_k_wor_frac)},
    }


def judge_calibration(flagged, total, tp, fn, tn, fp, *, alpha=0.05):
    if total < 1 or not (0 <= flagged <= total):
        raise ValueError("total must be >= 1 and 0 <= flagged <= total.")
    if any(x < 0 for x in (tp, fn, tn, fp)):
        raise ValueError("Calibration counts (tp, fn, tn, fp) must be nonnegative.")
    n_pos = tp + fn
    n_neg = tn + fp
    if n_pos < 1 or n_neg < 1:
        raise ValueError("Calibration slice needs at least one true positive (tp+fn>=1) and one true negative (tn+fp>=1).")

    z = z_critical(alpha)
    p_obs = flagged / total
    q1 = tp / n_pos  # sensitivity = P(judge=1 | true=1)
    q0 = tn / n_neg  # specificity = P(judge=0 | true=0)
    # Compute differences as count ratios so an exact boundary stays exact.
    false_positive_rate = Fraction(fp, n_neg)
    separation = Fraction(tp, n_pos) - false_positive_rate
    if separation == 0:
        raise ValueError("Sensitivity equals the false-positive rate; prevalence is unidentified.")
    if separation < 0:
        raise ValueError("Inverted judge: verify label orientation before calibration.")
    youden_j = float(separation)
    theta_raw = float((Fraction(flagged, total) - false_positive_rate) / separation)
    theta_clamped = min(1.0, max(0.0, theta_raw))

    # Delta-method variance assuming eval sample and calibration slice are independent
    var_p = p_obs * (1.0 - p_obs) / total
    var_q1 = q1 * (1.0 - q1) / n_pos
    var_q0 = q0 * (1.0 - q0) / n_neg
    var_theta = (var_p + (theta_raw ** 2) * var_q1 + ((1.0 - theta_raw) ** 2) * var_q0) / (youden_j ** 2)
    se = math.sqrt(max(0.0, var_theta))
    ci_raw = [theta_raw - z * se, theta_raw + z * se]
    lower, upper = max(0.0, ci_raw[0]), min(1.0, ci_raw[1])
    warnings = []
    if lower > upper:
        warnings.append("Interval misses [0, 1]. Check label definitions and calibration transfer.")
    if min(tp, tn, fp, fn, flagged, total - flagged) == 0:
        warnings.append("Zero cell: the delta approximation can understate uncertainty.")
    if youden_j <= z * math.sqrt(var_q1 + var_q0):
        warnings.append("Calibration separation is weak. The ratio approximation may be unstable.")

    return {
        "eval_sample": {"flagged": flagged, "total": total, "observed_positive_rate": p_obs},
        "calibration_slice": {
            "tp": tp, "fn": fn, "tn": tn, "fp": fp,
            "sensitivity_q1": q1, "specificity_q0": q0, "youden_j": youden_j,
        },
        "corrected_positive_rate": {
            "raw": theta_raw,
            "clamped": theta_clamped,
            "out_of_bounds_warning": not (0.0 <= theta_raw <= 1.0),
            "delta_method_se": se,
            "alpha": alpha,
            "ci_raw": ci_raw,
            "ci_clamped": [lower, upper] if lower <= upper else None,
            "warnings": warnings,
            "assumptions": "Independent evaluation and calibration samples; stable conditional error rates.",
        },
    }


def multiplicity(pvals, *, alpha=0.05):
    if not pvals:
        raise ValueError("Provide at least one p-value.")
    if not (0.0 < alpha < 1.0):
        raise ValueError("alpha must lie strictly between 0 and 1.")
    for p in pvals:
        if not math.isfinite(p) or not (0.0 <= p <= 1.0):
            raise ValueError(f"Every p-value must be finite in [0, 1]; got {p!r}.")

    m = len(pvals)
    order = sorted(range(m), key=lambda idx: pvals[idx])

    # Holm-Bonferroni (FWER, step-down)
    holm_sorted = [0.0] * m
    running_max = 0.0
    for rank, idx in enumerate(order):
        val = min(1.0, (m - rank) * pvals[idx])
        running_max = max(running_max, val)
        holm_sorted[rank] = running_max
    holm = [0.0] * m
    for rank, idx in enumerate(order):
        holm[idx] = holm_sorted[rank]

    # Benjamini-Hochberg (FDR, step-up)
    bh_sorted = [0.0] * m
    running_min = 1.0
    for rank in range(m - 1, -1, -1):
        idx = order[rank]
        val = min(1.0, (m / (rank + 1)) * pvals[idx])
        running_min = min(running_min, val)
        bh_sorted[rank] = running_min
    bh = [0.0] * m
    for rank, idx in enumerate(order):
        bh[idx] = bh_sorted[rank]

    items = []
    for i, p in enumerate(pvals):
        items.append({
            "index": i,
            "p_raw": p,
            "p_holm_fwer": holm[i],
            "reject_holm": holm[i] <= alpha,
            "q_bh_fdr": bh[i],
            "reject_bh": bh[i] <= alpha,
        })
    return {
        "m": m,
        "alpha": alpha,
        "holm_rejected_count": sum(x["reject_holm"] for x in items),
        "bh_rejected_count": sum(x["reject_bh"] for x in items),
        "results": items,
    }


def _ratio(value):
    """Preserve decimal input, including values outside the binary64 range."""
    try:
        number = Decimal(str(value))
    except InvalidOperation as exc:
        raise ValueError(f"Invalid decimal: {value!r}") from exc
    if not number.is_finite() or number < 0 or abs(number.as_tuple().exponent) > 10000:
        raise ValueError("Expected a finite nonnegative decimal with exponent within ±10000.")
    return Fraction(number)


def _json_number(ratio):
    """Use decimal text when a JSON float would lose displayed precision."""
    with localcontext() as ctx:
        ctx.prec = 34
        ctx.Emax, ctx.Emin = 999999999, -999999999
        value = Decimal(ratio.numerator) / Decimal(ratio.denominator)
    rounded = float(value)
    if not math.isfinite(rounded) or Decimal(str(rounded)) != value:
        return str(value)
    return rounded


def evalue_combine(evals, *, alpha=0.05):
    if not evals:
        raise ValueError("Provide at least one e-value.")
    level = _ratio(alpha)
    if not 0 < level < 1:
        raise ValueError("alpha must lie strictly between 0 and 1.")
    threshold = 1 / level
    values = [_ratio(e) for e in evals]
    prod = math.prod(values)
    avg = sum(values) / len(values)

    return {
        "count": len(evals),
        "alpha": _json_number(level),
        "rejection_threshold": _json_number(threshold),
        "precision": "Decisions use exact input decimals. Display uses up to 34 significant digits.",
        "sequential_or_independent_product": {
            "e_product": _json_number(prod),
            "anytime_p": _json_number(1 / prod) if prod > 1 else 1.0,
            "reject": prod >= threshold,
            "validity_condition": "Requires each e_i to satisfy E[e_i | past] <= 1 under H0 (independent or sequential filtration).",
        },
        "arbitrary_dependence_average": {
            "e_average": _json_number(avg),
            "fixed_sample_p": _json_number(1 / avg) if avg > 1 else 1.0,
            "reject": avg >= threshold,
            "validity_condition": "Fixed set of valid e-values for the same null, equal weights. No optional stopping guarantee.",
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="mode", required=True)

    p_rel = sub.add_parser("reliability", help="Compare pass@k, plug-in pass^k and all-k without replacement.")
    p_rel.add_argument("--trials", type=int, required=True)
    p_rel.add_argument("--successes", type=int, required=True)
    p_rel.add_argument("--k", type=int, required=True)
    p_rel.add_argument("--alpha", type=float, default=0.05)

    p_cal = sub.add_parser("judge-cal", help="Bias-correct an automated judge rate from a human calibration slice.")
    p_cal.add_argument("--flagged", type=int, required=True, help="Items judged positive in the evaluation set.")
    p_cal.add_argument("--total", type=int, required=True, help="Total items in the evaluation set.")
    p_cal.add_argument("--tp", type=int, required=True, help="Calibration true positives.")
    p_cal.add_argument("--fn", type=int, required=True, help="Calibration false negatives.")
    p_cal.add_argument("--tn", type=int, required=True, help="Calibration true negatives.")
    p_cal.add_argument("--fp", type=int, required=True, help="Calibration false positives.")
    p_cal.add_argument("--alpha", type=float, default=0.05)

    p_mul = sub.add_parser("multiplicity", help="Compute Holm-Bonferroni (FWER) and Benjamini-Hochberg (FDR) adjustments.")
    p_mul.add_argument("--pvals", type=float, nargs="+", required=True)
    p_mul.add_argument("--alpha", type=float, default=0.05)

    p_ev = sub.add_parser("evalue-combine", help="Combine e-values sequentially (product) or under arbitrary dependence (average).")
    p_ev.add_argument("--evals", nargs="+", required=True)
    p_ev.add_argument("--alpha", default="0.05")

    args = parser.parse_args()
    try:
        if args.mode == "reliability":
            out = reliability(args.trials, args.successes, args.k, alpha=args.alpha)
        elif args.mode == "judge-cal":
            out = judge_calibration(args.flagged, args.total, args.tp, args.fn, args.tn, args.fp, alpha=args.alpha)
        elif args.mode == "multiplicity":
            out = multiplicity(args.pvals, alpha=args.alpha)
        else:
            out = evalue_combine(args.evals, alpha=args.alpha)
    except ValueError as exc:
        parser.error(str(exc))
    print(json.dumps(out, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
