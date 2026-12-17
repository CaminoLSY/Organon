"""Exact deterministic statistical helpers for agent/model evaluation and inference.

Pure standard-library calculations for four error-prone analyses:
  - reliability: unbiased pass@k, pass^k, and Wilson interval from multi-trial counts
  - judge-cal: bias-corrected LLM-judge positive rate (Rogan-Gladen) with delta-method CI
  - multiplicity: Holm-Bonferroni (FWER) and Benjamini-Hochberg (FDR) adjusted p-values
  - evalue-combine: anytime-valid sequential product and arbitrary-dependence average e-values
"""
import argparse
import json
import math
from fractions import Fraction
from statistics import NormalDist


def z_critical(alpha):
    if not (0.0 < alpha < 1.0):
        raise ValueError("alpha must lie strictly between 0 and 1.")
    return NormalDist().inv_cdf(1.0 - alpha / 2.0)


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
    youden_j = q1 + q0 - 1.0
    if youden_j <= 0.0:
        raise ValueError(
            f"Judge sensitivity + specificity ({q1 + q0:.4f}) <= 1; calibration is unidentifiable (judge no better than chance)."
        )

    theta_raw = (p_obs + q0 - 1.0) / youden_j
    theta_clamped = min(1.0, max(0.0, theta_raw))

    # Delta-method variance assuming eval sample and calibration slice are independent
    var_p = p_obs * (1.0 - p_obs) / total
    var_q1 = q1 * (1.0 - q1) / n_pos
    var_q0 = q0 * (1.0 - q0) / n_neg
    var_theta = (var_p + (theta_raw ** 2) * var_q1 + ((1.0 - theta_raw) ** 2) * var_q0) / (youden_j ** 2)
    se = math.sqrt(max(0.0, var_theta))
    ci_raw = [theta_raw - z * se, theta_raw + z * se]
    ci_clamped = [max(0.0, ci_raw[0]), min(1.0, ci_raw[1])]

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
            "ci_clamped": ci_clamped,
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


def evalue_combine(evals, *, alpha=0.05):
    if not evals:
        raise ValueError("Provide at least one e-value.")
    if not (0.0 < alpha < 1.0):
        raise ValueError("alpha must lie strictly between 0 and 1.")
    for e in evals:
        if not math.isfinite(e) or e < 0.0:
            raise ValueError(f"Every e-value must be finite and >= 0; got {e!r}.")

    threshold = 1.0 / alpha
    prod = 1.0
    for e in evals:
        prod *= e
    avg = sum(evals) / len(evals)

    return {
        "count": len(evals),
        "alpha": alpha,
        "rejection_threshold": threshold,
        "sequential_or_independent_product": {
            "e_product": prod,
            "anytime_p": min(1.0, 1.0 / prod) if prod > 0.0 else 1.0,
            "reject": prod >= threshold,
            "validity_condition": "Requires each e_i to satisfy E[e_i | past] <= 1 under H0 (independent or sequential filtration).",
        },
        "arbitrary_dependence_average": {
            "e_average": avg,
            "anytime_p": min(1.0, 1.0 / avg) if avg > 0.0 else 1.0,
            "reject": avg >= threshold,
            "validity_condition": "Valid under arbitrary dependence across e-values (equal weights).",
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="mode", required=True)

    p_rel = sub.add_parser("reliability", help="Compute unbiased pass@k, pass^k, and Wilson CI.")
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
    p_ev.add_argument("--evals", type=float, nargs="+", required=True)
    p_ev.add_argument("--alpha", type=float, default=0.05)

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
    print(json.dumps(out, indent=2))


if __name__ == "__main__":
    main()
