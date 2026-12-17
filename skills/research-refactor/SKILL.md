---
name: research-refactor
description: "科研代码重构与验证。已有研究代码需要重构、修错或提速，同时必须核验科学语义、可复现性或已登记证据时使用。 Change existing research code while checking scientific invariants and affected evidence. New experiment protocols and job operations are separate tasks."
---

# Research Refactor

Trace one real path from inputs and configuration through computation to recorded
evidence. Read the owning project's rules and inspect current edits and active
runs. Preserve an executable comparison that includes the actual working-tree
version when a commit alone cannot reconstruct it.

## Match the check to the change

| Intended change | Evidence to obtain |
| --- | --- |
| Preserve behavior | Compare both implementations on identical inputs and configurations through a real caller. Check the outputs and the state or side effects used downstream. |
| Replace a module under a new specification | Validate the new specification against an independent reference. Migrate the real callers together and identify results whose meaning changed. |
| Correct an error | Exhibit the smallest input that fails under the old implementation and passes under the correction. Trace which results used the faulty path. |
| Improve speed or numerics | Check scientific outputs under a justified tolerance and measure the complete cost on the same workload at the required quality, including preprocessing and repeated service. |

A new objective, information source, estimator, or sampling rule changes the
research question. Evaluate its scientific effect as a method or experiment.

## Check the invariant the edit can break

Follow the quantities consumed by the claim. For a cache, repeat a query while
changing a dependency that should change its answer, such as the fitted state.
Pick states whose uncached answers are known to differ. Run both call orders
and compare each answer with its own uncached value. A cache that retains the
first answer can pass a test with identical expected values. Repeating the
unchanged state should still give a legitimate hit.
For randomized code, compare how draws map to units or events, including after
resume. If the contract is distributional, a matching seed supplies one example.
For an aggregate, preserve the independent unit, pairing, denominators,
weights and failure handling. Choose tolerances before viewing discrepancies.
Verify changes through a fast-to-full regression cascade—unit invariants,
cache/RNG checks, then small real-data parity before expensive full workloads—and
keep refactor diffs isolated from scientific parameter or algorithm changes so
any discrepancy has one attributable cause. When no exact oracle exists or
numeric/precision changes risk silent drift, use
[metamorphic and numerical checks](references/metamorphic-and-numerical-checks.md).

Keep existing evidence and digests intact. If the change alters a reported
quantity or breaks the link to its producing code, record the affected evidence,
scope and replacement status in the project's existing record. Give fresh output
its own identity. Trace unaffected results explicitly when that avoids reruns.

Finish with the observed comparison, remaining coverage and the exact impact
on the scientific claim. Follow the project's authorization for costly reruns
and public release.

## 中文说明

科研代码重构与验证：在不破坏科学语义、可复现性或已登记证据的前提下重构、修错或提速研究代码，配套 metamorphic 与数值稳定性检查、cache/RNG 与聚合不变式，以及由小到大的回归验证。
