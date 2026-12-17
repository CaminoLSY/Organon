# Worked proof checks

Examples illustrate checks, not replacements for the theorem's actual hypotheses.

## Pointwise convergence does not justify exchanging expectation and limit

Let U be uniform on (0,1) and X_n = n * 1{U < 1/n}.
For each U > 0, X_n is eventually zero, so X_n -> 0 almost surely.
But E[X_n] = n * (1/n) = 1 for every n, whereas E[lim X_n] = 0.

A proof that exchanges these quantities solely from almost-sure convergence is
invalid. Verify a suitable additional theorem's hypotheses, such as integrable
domination or uniform integrability where applicable. Failure to establish one
sufficient condition is not itself proof that the conclusion is false.

## Pointwise quantifiers do not give a uniform bound

For f_n(x) = x^n on (0,1), every fixed x has f_n(x) -> 0.
However sup_{0<x<1} f_n(x) = 1 for every n, so convergence is not uniform.
The threshold N can depend on x; it cannot be moved before the quantifier over x.

When a rate is claimed uniformly over a parameter, inspect whether its constants
or threshold depend on that parameter. State explicitly what remains fixed.

## A repair changes the mathematical obligation

If a lemma needs compactness but the theorem assumes only boundedness in an
infinite-dimensional space, distinguish:
1. an unproved step in this proof;
2. a counterexample to the lemma under its stated hypotheses;
3. a counterexample to the final theorem.

Only the corresponding evidence justifies each conclusion. Adding compactness
creates a modified theorem that still needs proof and a scope check.
