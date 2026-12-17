# Mathematics: finding questions within mathematics

Use these moves to find statements worth proving. Developing a proof and checking
a statement's open status are separate tasks.

| Move | Question |
| --- | --- |
| Specialization | What is the smallest nontrivial, symmetric, or extreme case? |
| Generalization | Which hypotheses does the argument actually use, and what fails when one is weakened? |
| Computation | What do exact small cases suggest, and what structure would a counterexample need? |
| Converse | Does the conclusion imply a hypothesis, perhaps with an additional condition? |
| Sharpness | Which constant, exponent, or construction is optimal, and what attains it? |
| Effective version | Can existence become a bound, rate, algorithm, or explicit construction? |
| Invariant | What is preserved or monotone, and what does it obstruct? |
| Change of language | Does an algebraic, geometric, probabilistic, combinatorial, or analytic formulation simplify the hard step? |
| Local to global | What prevents locally compatible objects or properties from fitting together globally? |
| Randomness | Can an average or positive-probability event prove existence? What prevents derandomization? |
| Classification | Which objects have the property, and which invariants separate them? |
| Refutation | Where does a counterexample first break the argument: lemma, hypothesis, or definition? What repaired statement survives it? |
| Rigidity | How can an object deform while preserving the property, and what controls near-extremizers? |
| Auxiliary problem | Is there a related unknown, dual formulation, or easier statement to work backward from? |
| Threshold and phase transition | Where does a property jump abruptly as density, dimension, or constraint ratio crosses a critical value? |
| Spectral or homological invariant | What do eigenvalues, characters, or cohomology groups reveal that pointwise or local inspection hides? |
| Compactness and finitization | Can a finite bound or uniformity statement be extracted from a limiting or compactness argument, and what does it leave non-constructive? |

## Worked bridge: a sharp inequality opens several questions

For `a,b>0`,
`(a+b)/2 - sqrt(ab) = (sqrt(a)-sqrt(b))^2/2`.
Thus the AM–GM deficit measures separation in square-root coordinates exactly.

- **Stability:** For more variables, which distance from the equal configuration
  does the deficit control? An unnormalized bound in original coordinates needs
  scale information.
- **Reverse inequality:** If `k>=1` and `a/b` lies in `[1/k,k]`, the sharp reverse
  bound is `(a+b)/(2sqrt(ab)) <= (1+k)/(2sqrt(k))`. Which assumption plays the role of this ratio bound
  in a richer setting?
- **Different language:** Apply concavity of logarithm, or convexity of its
  negative. Which quantitative convexity conditions control a deficit?
- **Classification:** Which functionals admit exact squared-error identities,
  and which permit only inequalities?

These are examples of question formation, not claims that the questions are open.
A concrete geometric source is the
[sharp quantitative isoperimetric inequality](https://annals.math.princeton.edu/2008/168-3/p06):
it relates an isoperimetric deficit to departure from the extremal shape under
the theorem's definitions. Inspect those definitions before transferring a bound.

A second small case: three binary variables cannot all differ pairwise, although
each individual pair constraint is feasible. This can open questions about
feasible graphs, additional states, or modified constraints. Compare a repaired
lemma, a restricted class, and a revised definition: each preserves a different
question. Any excluded counterexample needs a mathematical reason beyond its
failure to fit the conjecture.

Use [mathematical transfers](mathematical-transfers.md) when an equation or
mathematical operation is being borrowed into another research setting. Small
cases can suggest a conjecture or settle a stated local claim.
