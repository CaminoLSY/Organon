# Autoformalization fidelity, minimax lower bounds, and amplification

Open the relevant section when auditing Lean/formal theorem statements for
vacuity, constructing information-theoretic or complexity lower bounds, or
seeking structural proof tricks and hybrid solver checks.

## Autoformalization semantic-fidelity audit

A Lean 4 file that compiles with zero `sorry` can still be mathematically
worthless if the formalized statement diverges from the intended theorem
(the **compile–faithfulness gap**). Before trusting or proving a formalized
statement, verify all six failure modes:

1. **Vacuous hypotheses:** Check whether the premises are mutually inconsistent
   (allowing a proof of `False` and therefore any conclusion). Confirm
   non-vacuity by exhibiting at least one nontrivial concrete instance or model
   satisfying every hypothesis.
2. **Totalized partial-operation traps:** In Lean/Mathlib, natural-number
   subtraction truncates (`3 - 5 = 0`), division by zero yields `0` (`x / 0 = 0`),
   and `Real.log 0 = 0`. Verify explicit positivity, non-zero, and ordering
   hypotheses match the mathematical intent rather than exploiting junk values.
3. **Quantifier, domain, and typeclass drift:** Compare universe/type domains
   (`Nat` vs. `Int` vs. `Real`, finite vs. arbitrary sets, open vs. closed
   intervals) and quantifier order (`∀ ε > 0, ∃ N` vs. `∃ N, ∀ ε > 0`) word
   for word against the informal statement.
4. **Silent definition weakening:** Inspect every custom `def`, `structure`, or
   imported Mathlib predicate (e.g., measurable vs. continuous, weak vs. strong
   derivative, `Finset` vs. `Set`) to verify no unintended edge case was
   excluded or absorbed.
5. **Conclusion substitution:** Confirm the formalized goal proves the actual
   bound or equivalence—not an existential stub, weakened asymptotic, or
   trivially satisfied special case.
6. **Axiom and kernel cleanliness:** Build the declaring module under the
   project's pinned toolchain and inspect `#print axioms TheoremName` for
   transitive `sorryAx` or non-standard axioms.

## Minimax and impossibility lower-bound toolkit

When proving that *no* algorithm or estimator can beat a stated rate or limit,
match the construction to the geometry of the parameter space:

| Technique | Hard-instance geometry | Divergence & step | Best fit |
| --- | --- | --- | --- |
| **Le Cam two-point** | Two close parameters `theta_0, theta_1` separated by `2*delta` | Bound testing error via `TV`, `Hellinger`, or `KL` (`Pinsker` / `Bretagnolle-Huber`) | Parametric rates, functional estimation, sharp local constants |
| **Fano multi-hypothesis** | Packing of `M` points separated by `2*delta` in metric space | Bound mutual information via average pairwise `KL` or covering entropy (`log M` vs. `I(J; Y)`) | High-dimensional sparse recovery, nonparametric rates, model selection |
| **Assouad hypercube** | `2^d` hypotheses indexed by `{0,1}^d` flipping one coordinate at a time | Tensorize across `d` independent binary sub-problems via per-coordinate `TV` or `chi^2` | Product spaces, additive losses, coordinate-wise vector/matrix estimation |
| **Reduction / oracle barrier** | Embed a known hard problem (planted clique, 3-SAT, set disjointness, communication) | Preserve query, memory, or runtime budget under explicit model assumptions | Computational–statistical gaps, streaming/memory or distributed lower bounds |

Always check that the hard instances lie strictly inside the stated class
(respecting every regularity, sparsity, budget, or support constraint) and that
the sample-size tensorization (`KL(P^{\otimes n} || Q^{\otimes n}) = n * KL(P || Q)`)
uses the actual observation model (i.i.d. vs. adaptive/sequential queries).

## Amplification heuristics and hybrid solver triage

- **Tensor-power / amplification trick:** When a direct argument yields an
  inequality with a suboptimal constant `C > 1` or unwanted dimension factor,
  apply the statement to a `k`-fold tensor product or independent copy system
  where norms/measures multiply, take `k`-th roots, and let `k -> infinity` to
  squeeze out the extraneous constant.
- **Probabilistic method:** Prove existence of an object avoiding bad
  configurations by showing a random construction succeeds with strictly
  positive probability (first-moment / alteration / Lovász Local Lemma).
- **Extremal / infinite-descent principle:** Assume a minimal counterexample
  or extremal element (minimum weight, maximal intersection, minimal degree)
  and derive a strictly better feasible object.
- **Compactness / tightness:** Pass from finite or regular approximations to a
  limit via sequential compactness, Arzelà–Ascoli, or Prokhorov tightness,
  explicitly checking the uniform equicontinuity or tail-tightness hypothesis.
- **Hybrid CAS / SMT / finite pre-screen:** Before investing hours in a formal
  tactic script or lengthy inequality chain, test the conjecture and key
  intermediate lemmas with symbolic algebra, an SMT solver, or randomized
  finite instances (dimension `1, 2, 3`, boundary weights, singular matrices)
  to catch false lemmas early.
