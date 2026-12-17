---
name: research-proof
description: "数学推导与证明。用于构造或核验实质性推导、检查定理假设、寻找反例或核验形式化证明（含 Lean 4）。 Derive or verify a mathematical result, audit theorem assumptions, construct counterexamples, or verify formal proofs. Method design and empirical tests are separate tasks."
---

# Research Proof

Construct, verify, or refute the exact mathematical statement requested. Recover
the definitions, domain, assumptions, quantifiers, and conclusion before choosing
the proof action.

## Choose a proof action

| Request or obstacle | Productive move |
| --- | --- |
| Construct a proof | Work backward from the conclusion and forward from the assumptions; choose an intermediate statement that connects them |
| A derivation stalls | Isolate the unresolved implication; try a change of representation, invariant, stronger induction statement, or simpler case |
| The claim looks too strong | Search a boundary or degenerate family; verify both the assumptions and the violation algebraically |
| Audit an existing proof | Trace the decisive dependency and test its hypotheses; distinguish a proof gap from a false theorem |
| Continue after a failed lemma | Preserve valid steps, identify what depended on that lemma, and repair or replace only that route |

If the next mathematical step is unclear, use
[construction moves](references/proof-construction.md) to choose a route. Use
[worked checks](references/worked-counterexamples.md) for uniformity or
interchange traps, [the audit rubric](references/proof-audit-rubric.md) for
a substantive audit, and
[formalization and lower bounds](references/formalization-and-lower-bounds.md)
for Lean semantic-fidelity/vacuity audits, minimax lower bounds (Le Cam, Fano,
Assouad), or amplification routes. A construction request should produce mathematics, not an
audit report in place of a proof.

## Develop and check the argument

Try an informative small or extreme case early, then carry out the needed algebra.
State the intermediate lemma with its actual hypotheses. For a long argument,
track dependencies and the few unresolved obligations in existing working context;
an unresolved dependency prevents claiming its downstream conclusion as proved.

At each decisive step, check hypothesis discharge, implication direction, signs,
normalization, and boundary cases. Track parameter dependence, probability mode,
and uniformity of constants. Verify the conditions for exchanging limits,
expectations, derivatives, integrals, or extrema. Check the domain of symbolic
simplifications. Exact enumeration can settle a
finite claim when the enumerated cases cover its domain and the check implements
the stated predicate. For an unbounded family, find the argument that extends a
small case to all sizes, or verify one counterexample against the hypotheses.

When two attempts stall on the same inequality or missing condition, stop forcing
algebra on that route and test whether the obstruction belongs to the route or the
statement itself. Construct a verified counterexample, change route, or propose a
precisely altered theorem and prove what can be proved. A plausible counterexample
remains a candidate until its assumptions and failure are checked.

For a nontrivial formal proof, sketch the mathematical blueprint first and run a
quick finite or numerical counterexample check on intermediate claims before
investing in tactics; decompose the proof into typed intermediate lemmas or
`have` subgoals and iterate against compiler diagnostics rather than writing a
monolithic script. For a Lean 4 deliverable, compare the elaborated theorem type
with the requested statement, then build the declaring module with the project's
pinned toolchain. Use the first relevant type error or open goal to locate the
missing step. Inspect `#print axioms TheoremName` for transitive `sorryAx` and
assumptions outside the agreed foundation. Report the precise obligation if the
proof stays incomplete.

## Return the mathematical result

Lead with the proved statement, counterexample, or exact unresolved step. Check
that the final conclusion preserves the requested quantifiers, constants, and
scope. Mark any added assumption or weakened conclusion; a repaired theorem is
not a proof of the original. Give full derivations at the requested depth without
repeating every diagnostic check. Scientific mechanism design, empirical validation,
and exposition of established results remain separate tasks.

## 中文说明

数学推导与证明：构造或核验推导与证明、审计定理假设、寻找反例，并支持 Lean 4 形式化核验（含语义保真与 vacuity 检查）及极小极大下界推导。
