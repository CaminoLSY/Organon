# Statistics and decision science

Use for new inference, measurement, forecasting, or decision questions.
Interpreting existing experimental results is a separate analysis task.

| Move | Question |
| --- | --- |
| Estimand | Which quantity, population, or intervention answers the scientific question? |
| Identification | Could unlimited observations determine it, or only bounds or an equivalence class? |
| Design | Can randomization or a sampling plan replace a modeling assumption? |
| Selection | Does conditioning on participation, an outcome, or a common effect create the association? |
| Pooling | Which heterogeneity should be shared across units, and which should remain distinct? |
| Analysis choice | Which plausible analysis choices change the result, and what claim survives them? |
| Loss | Does the downstream decision require a different target, score, or action? |
| Information value | Which uncertainty would change a decision if resolved? |
| Model uncertainty | Which plausible worlds lead to different minimax, regret, or average-case recommendations? |
| Sequential design | How can sampling, allocation, or stopping adapt while preserving the claimed validity? |
| Calibration | Does the probabilistic statement match outcomes, and does the score reward truthful probabilities? |
| Minimal assumptions | Which assumption can be weakened while retaining the particular guarantee we need? |
| Targeted measurement | What changes when the reported statistic becomes a behavioral target? |
| Heterogeneity | Is the object an average, distribution of effects, subgroup, tail, or recovery process? |
| Orthogonality and nuisance | Can first-order sensitivity to high-dimensional nuisance estimates be cancelled (Neyman orthogonality or double robustness)? |
| Exchangeability and ranks | Which permutation, symmetry, or rank guarantee survives without parametric distribution assumptions? |
| Post-selection validity | How does data-driven hypothesis selection, adaptive stopping, or cherry-picking alter the conditional distribution of the test? |

## Worked bridge: what does a forecasting score ask for?

Let `Y~Bernoulli(p)` and report `q in [0,1]`. Expected absolute error is
`p+q(1-2p)`, minimized at `q=0` when `p<1/2`. Expected Brier loss is
`p(1-q)^2+(1-p)q^2 = (q-p)^2+p(1-p)`, uniquely minimized at `q=p`.

Absolute error elicits a median decision, while Brier loss elicits the event
probability. Choose the quantity the downstream decision actually needs.
[Proper scoring rules: original article and definition](https://doi.org/10.1198/016214506000001437).

Branches include redesigning a probability benchmark, studying decisions under
different losses, separating calibration from informativeness, or describing
which decision contexts prefer which forecaster when no method dominates.

An aggregate can also reverse while subgroup outcomes improve. See the
[constructed mixture example](worked-transfers.md#aggregation-with-changing-populations).
The question might concern population composition, within-group change, or the
sampling process; these are different estimands.

Keep guarantees attached to their object. Marginal coverage is not conditional
coverage; finite-sample validity, dependence assumptions, and adaptive sampling
need their own argument. Use [mathematical transfers](mathematical-transfers.md) to expose
identifiability, residual estimators, or dual bounds when they matter.
