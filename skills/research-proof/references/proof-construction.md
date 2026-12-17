# Constructing and changing a proof route

Use when the goal is a new derivation or a stalled proof, not merely checking a
finished argument. A strategy earns its place by producing a useful intermediate
statement and discharging its hypotheses.

## Choose a route from the statement

| Structure in the goal | A route to try | Obligation to expose |
| --- | --- | --- |
| A universal inequality | Normalize, choose an extremal case, or transform to a nonnegative quantity | Domain, equality cases, and reversibility of transformations |
| Repeated updates or a rate | Find an invariant, potential, or telescoping difference | Initial value, per-step inequality, and accumulated error |
| A recursive or finite structure | Strengthen the induction hypothesis to include the boundary information the next step needs | Base case and closure of the stronger statement |
| Existence | Construct a witness, take a convergent subsequence, or use a fixed-point/variational argument | Feasibility and the actual compactness, continuity, or coercivity assumptions |
| Impossibility or non-identifiability | Build indistinguishable instances requiring different answers | Same allowed observations and incompatible conclusions |
| An optimization claim | Compare primal/dual bounds, exploit convexity, or derive optimality conditions | Feasibility, attainment, and whether the conditions are necessary or sufficient |

Work backward to a sufficient intermediate claim, then forward from the available
assumptions. If they do not meet, isolate that gap instead of importing the desired
conclusion into a lemma. A numerical case can reveal the missing condition; establish
the general implication separately.

## Worked route: expose a telescoping quantity

Suppose a_n >= 0 and a_(n+1) <= a_n - c*a_n^2 for all n, with c > 0.
For a_0 > 0, seek a_n <= a_0/(1+c*n*a_0).

While a_(n+1) > 0, the recurrence implies 0 < c*a_n < 1, so

    1/a_(n+1) >= 1/[a_n*(1-c*a_n)]
                = 1/a_n + c/(1-c*a_n) >= 1/a_n + c.

Summing gives 1/a_n >= 1/a_0 + c*n and the desired bound. If a term
reaches zero, nonnegativity and the recurrence keep every later term zero; if
a_0=0, the same observation resolves the whole sequence. The useful move was
changing to reciprocals, with positivity checked before division.

## Find the exact assumption

Let a linear measurement T act on a subspace S. When does T(x) = T(y) identify
x = y for all x,y in S? The difference x − y lies in S and in the kernel of T.
If that intersection contains only zero, the measurement identifies the input.
Conversely, any nonzero v in the intersection gives the indistinguishable pair
v and 0. Global injectivity is sufficient. Projection onto the first coordinate
in the plane works on the horizontal axis and fails on the vertical axis.
The same operation exposes why the weaker condition is both necessary and sufficient.

## Repair the route without changing the claim silently

If an estimate loses the needed rate, locate the lossy inequality and test whether
an extremal example shows a genuine limitation. If a lemma fails, identify which
conclusions depended on it; preserve unaffected steps. Try a different quantity or
intermediate statement before strengthening assumptions merely to rescue the proof.
When the theorem itself needs revision, state the altered quantifiers or assumptions
and prove that version. Keep any unproved remainder explicit.
