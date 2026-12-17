---
name: research-analyze
description: "已有数据或实验输出，需要核查记录或解释结果时使用「数据核查与结果解读」。用于数据摸底、泄漏/因果核查、已完成消融分析、裁判校准和统计判断。 Inspect available datasets for feasibility, linkage, leakage, causal validity, or interpret completed outputs. Unrun experiment designs and manuscript consistency checks are separate tasks."
---

# Research Analyze

Determine what the observed evidence establishes, then resolve the uncertainty
that matters to the user's claim or next decision.

## Enter at the evidence problem

| Situation | First discriminating action |
| --- | --- |
| Unfamiliar records, a questionable join, or a proposed split | Use the [record checks](references/record-checks.md) to establish the unit, what can be linked and what was observable at the relevant time |
| A reported gain or surprising failure | Find the producing record. Match the method, budget, population and metric to the claim, including how the result was selected. |
| Conflicting summaries or studies | Align populations, units, budgets, and aggregation before interpreting disagreement |
| A mechanism claim | Identify a rival explanation and inspect whether the comparison separates them |
| New results in an ongoing analysis | Update the affected estimate or claim; retain unchanged findings and failure history |

Recover the estimand and independent sampling unit. Pair genuinely shared seeds,
subjects, or instances; repeated observations from one trained model do not create
independent training runs. Start with the smallest calculation the data supports.
Recompute a consequential aggregate or paired contrast when raw outputs exist.
For partial finite-population records, bound uncertain eligibility by `[Y, Y + U]`, count multi-group rows once per requested group, bound overlap from margins `A, B` on `N` units by `[max(0, A + B - N), min(A, B)]`, and resolve overlap from union `U` (`A + B - U`) or discordant count `D` (`(A + B - D)/2`); rebuild all cells to check signs, integrality, and totals. Use [counting examples](references/comparison-checks.md#counting-from-partial-records) for other partial records.

For a numerical answer, show the identity used or inspect the actual tool return.
A nonzero exit with empty output yields no reading. If the problem gives enough
information, finish the calculation from those observations and say how.

For a method-by-budget table, write the measured cells in the same arm order.
An empty score stays unknown even if a job completed. Subtract within each
complete pair. The [calculator](scripts/two_by_two.py) can read a CSV or TSV
with `effects-file` and return the contributing rows. The [input examples](references/comparison-checks.md#calculate-from-two-by-two-tables)
cover file selection, event counts and direct numerical input.

## Explain the pattern

Inspect fairness, leakage, tuning, missing failures, selection, and changed metrics
where they could explain the result—subject surprisingly favorable gains to the
same scrutiny as disappointing runs. Audit raw logs, predictions, and the
actually executed evaluation code rather than relying on prose summaries—check
for specification gaming (split leakage, silent metric or protocol drift from the
planned design, excluded hard cases, or gains that persist under a randomized
null baseline). Distinguish absolute points, relative
changes, and subgroup versus pooled aggregates. Separate identification bounds
from sampling uncertainty. Use [comparison checks](references/comparison-checks.md) for
dependence, selection, negative findings, or a disputed mechanism; read only the
relevant section. For ML leakage audits, multiverse/specification-curve
sensitivity, or causal identification checks, use
[causal and robustness diagnostics](references/causal-and-robustness-diagnostics.md).
For exact `pass@k`/`pass^k`, bias-corrected judge rates, Holm/BH multiplicity
adjustments, or e-value combination, run [eval stats](scripts/eval_stats.py). Report observations and uncertainty at the actual sampling unit.
To interpret a repeat evaluation, trace which scores shaped the choice. The
first evaluation on independent units after the choice was fixed can confirm
it at that scope.

Separate configuration validity, measurement validity, and mechanism discrimination.
A working run can measure the wrong construct; a reliable performance difference
can leave its cause open. For a contradiction, derive what follows from the aligned
quantities before calling for more data. If the target remains unidentified,
give a justified bound or distinguish an assumption-based estimate from an observation.

## Conclude and update

Classify the claim as supported, contradicted, conditional, or unresolved, with the
decisive comparison and scope. Preserve unfavorable runs and valid negative results.
If more evidence is needed, name the observation that could change the conclusion,
along with any bound the records already imply. For a narrow question, finish
once that decision is settled. For a full audit, also cover independent claims.

After a correction, trace which conclusions used the old quantity. State the
supported result directly, with its scope once. Remove a qualification when
the new evidence or derivation covers it. Update a stable finding in place
when requested and keep provisional explanations in the working record.
Direction-wide reconciliation, new protocols, job health or missing outputs,
manuscript consistency, and verified presentation remain separate tasks.
Preserve raw results.

## 中文说明

数据核查与结果解读：用于数据摸底、泄漏/因果核查、已完成消融分析、裁判校准和统计判断。提供记录与比较核查、泄漏与稳健性诊断，以及 pass@k、裁判偏差校正、多重性校正和 e-value 合并等纯标准库脚本。
