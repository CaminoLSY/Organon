# Leakage taxonomy, multiverse robustness, and causal falsification

Open the relevant section when auditing ML pipelines for hidden leakage,
testing whether an empirical finding survives analytic flexibility, or checking
causal and observational identification claims.

## Eight-type leakage audit

Inspect the actual producing code and data splits against all eight pathways:

1. **Preprocessing on the full dataset:** Scalers, imputers, tokenizers, PCA,
   oversampling/SMOTE, or normalization fitted before splitting leak test
   distribution statistics into training.
2. **Feature selection or engineering on pooled data:** Selecting variables,
   embeddings, or clusters using held-out labels inflates out-of-sample scores.
3. **Temporal lookahead:** Any feature, target transform, or rolling aggregate
   computed from timestamps later than the prediction origin (including
   backfilled revisions or timezone shifts).
4. **Non-independent / grouped split leakage:** Same subject, patient, user,
   site, document family, or near-duplicate entity appearing in both train and
   test folds under different row IDs.
5. **Illegitimate proxy features:** Inputs unavailable at real decision time or
   downstream consequences of the outcome (e.g., billing codes or moderator
   flags written after the event).
6. **Test-set selection and tuning leakage:** Repeatedly picking architectures,
   prompts, thresholds, or checkpoints using held-out test feedback.
7. **Benchmark contamination:** Evaluation items or close paraphrases present
   in pretraining, retrieval indexes, or few-shot pools.
8. **Preference / judge leakage:** Using an evaluator model sharing training
   data, family bias, or synthetic generation lineage with one candidate arm.

## Multiverse, specification-curve, and parallel-trajectory checks

A single "clean" pipeline can still sit on a fragile branch of the garden of
forking paths:

- **Specification-curve / multiverse check:** List the consequential but
  defensible analytic forks (outlier rule, missing-data imputation, covariate
  set, normalization, CV scheme, threshold). Re-estimate across the grid or a
  representative subset and report what share of specifications preserve the
  effect sign and practical magnitude, rather than reporting one lucky choice.
- **Parallel independent analysis trajectories:** For complex exploratory data
  analysis, compare independently constructed analysis scripts or estimators
  targeting the same estimand; treat divergence across reasonable paths as an
  analytic-sensitivity finding to resolve before claiming consensus.
- **Multiplicity control:** When scanning subgroups, ablations, or metrics,
  apply explicit family-wise (Holm–Bonferroni) or false-discovery-rate
  (Benjamini–Hochberg) adjustments—or run [eval_stats.py](../scripts/eval_stats.py)
  `multiplicity`—and report the total number of hypotheses screened.

## Causal and observational falsification suite

Before presenting an observational or quasi-experimental contrast as causal,
run the checks matched to the identification design:

| Threat or design | Discriminating check | What failure implies |
| --- | --- | --- |
| Bad controls (DAG check) | Trace whether any covariate is a **post-treatment mediator** or a **collider** (common descendant of treatment and outcome/confounder) | Conditioning on it creates bias rather than removing confounding; drop it or change the estimand |
| Placebo timing / unit | Apply the estimator to pre-treatment dates, fake thresholds, or untouched groups where the true effect is zero | A sizable placebo effect signals confounding, trend bias, or pipeline error |
| Difference-in-differences (DiD) | Do not rely solely on an underpowered pre-trend null p-value; compute sensitivity bounds under plausible post-treatment trend violations (smoothness or relative-magnitude bounds) | If modest deviations from parallel trends overturn the sign, report the breakdown threshold explicitly |
| Omitted-variable sensitivity | Track how both the treatment coefficient and explained variance (`R^2`) move when adding informative controls; compute how strong unmeasured confounding would have to be to nullify the effect | Fragility under plausible unmeasured selection turns a point claim into a bounded range |
| Instrumental variables (IV) | Check first-stage strength and relevance; when instruments are weak, replace fragile 2SLS intervals with weak-IV robust confidence sets (e.g., Anderson–Rubin) and test exclusion plausibility via zero-first-stage subgroups | Weak instruments inflate bias and invalidate standard asymptotic CIs |
| Regression discontinuity (RDD) | Check running-variable density continuity around the cutoff (manipulation test), covariate balance at the cutoff, donut-hole checks, and bandwidth sensitivity | Density jumps or covariate discontinuities violate local randomization |
| Interference / spillovers | Test whether treated units affect nearby or network-connected controls (SUTVA violation) | Naive treated-vs.-control contrasts mix direct effects with spillover bias |

State the weakest identifying assumption that still delivers the reported sign
or bound; never promote a sensitivity-dependent observational contrast to an
unconditional causal fact.

## Exact statistical helpers (`eval_stats.py`)

Use the pure-stdlib [eval_stats.py](../scripts/eval_stats.py) when exact
arithmetic determines the verdict:

```sh
python scripts/eval_stats.py reliability --trials 10 --successes 7 --k 3
python scripts/eval_stats.py judge-cal --flagged 620 --total 1000 --tp 90 --fn 10 --tn 80 --fp 20
python scripts/eval_stats.py multiplicity --pvals 0.01 0.04 0.03 0.20 --alpha 0.05
python scripts/eval_stats.py evalue-combine --evals 2.5 4.0 3.0 --alpha 0.05
```

`judge-cal` flags out-of-bounds calibrated rates (warning of calibration-set
shift); `evalue-combine` reports both the sequential/independent product and
the arbitrary-dependence average separately.
