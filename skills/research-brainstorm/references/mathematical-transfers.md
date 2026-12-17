# Mathematical moves that generate research questions

Use a relevant operation when a verbal analogy is too weak. Equations here are
small scaffolds with explicit assumptions, not ready-made target-domain methods.
Work at the level needed to reveal a question; develop a formal proof when that
is the requested task.

## Eliminate a hidden quantity or change coordinates

If a relation `g(x,z)=0` determines `z=h(x)`, substitution may remove an intermediate
quantity. Ask whether the correspondence preserves feasible solutions and the
quantity we care about, and whether the eliminated quantity carried information
that is still needed elsewhere.

DPO is a concrete source of this style of thinking; see
[algorithm-inspiration.md](algorithm-inspiration.md). The transferable question is
which observable ratios, differences, optimality conditions, or invariants can
replace a difficult latent model. An unproved cancellation is a conjecture, not an
equivalence. A many-to-one map may be useful if the task only needs what it preserves.

## Correct the residual instead of rebuilding the answer

For IID samples and fixed coefficient `beta`, a control-variate estimator is

`mu_hat = mean(f(X_i) - beta * (g(X_i) - mu_g))`, with `mu_g = E[g(X)]` known.

Its expectation remains `E[f(X)]`. The variance depends on the residual, and need
not improve for an arbitrary coefficient. Estimating the coefficient on the same
samples can introduce bias. [Owen, chapter 8, section 8.9](https://artowen.su.domains/mc/Ch-var-basic.pdf).

Generative questions: Is there a tractable reference with a difficult but simpler
residual? Which part can be integrated, computed, or certified exactly? What if the
reference mean is only estimated, the coupling changes, or the residual contains
rare large failures? A predictor with low average error is not automatically a
valid control variate with a known mean.

This opens different directions: constructing the reference, choosing the coupling,
learning the residual, or understanding when residual correction is impossible.

## Change constraints into a coordination or certification question

For `min f(x)` subject to `c(x)<=0`, define
`L(x,lambda)=f(x)+lambda^T c(x)` and `d(lambda)=inf_x L(x,lambda)`.
For `lambda>=0`, `d(lambda)` is a lower bound on the primal optimum. Equality
of optimal primal and dual values needs additional conditions.
[Boyd and Vandenberghe, duality](https://see.stanford.edu/materials/lsocoee364a/05Duality.pdf).

Ask whether a hard coupled problem becomes understandable through constraint
residuals, shared quantities, or certificates. What must each subsystem reveal
to coordinate? What information does the dual bound certify even if the primal
solution is difficult? When do local constraints miss a global obstruction?

Mapping arbitrary disagreement to a multiplier does not supply a dual problem.
The new setting needs an actual constraint and a justified bound or update.

## Follow a family of problems to locate a structural change

Introduce a meaningful parameter `lambda`: noise, observation delay, coupling,
regularization, or access to information. For a differentiable solution branch
`F(z(lambda),lambda)=0` with invertible `F_z`, differentiation gives

`dz/dlambda = - inverse(F_z) * F_lambda`.

This local identity suggests questions about sensitivity, continuation, and which
structure survives as the easy regime approaches the hard one. A singular
Jacobian stops this argument; it does not by itself prove a phase transition or
impossibility. There may be other branches or parameterizations.

Ask where an assumption starts doing essential work, whether two apparently
different methods are limiting cases, or whether a difficult endpoint should be
approached through a different family. The chosen parameter must change something
scientifically meaningful, not merely rename an optimization schedule.

## Identify what observations can and cannot distinguish

Consider model parameters `theta` and admissible measurement actions `a`. If

`P_theta1(Y | a) = P_theta2(Y | a)` for every admissible `a`,

those observations cannot distinguish the two models. A target quantity may still
be identifiable if it is constant across the resulting equivalence class.

Generative questions: Can we estimate only the identifiable quantity? Add a new
observable? Design an action that breaks the equivalence? Characterize the minimum
information needed, or discover an invariant that avoids unnecessary identification?

For sequential settings the relevant equivalence concerns complete observable
histories under admissible policies, not merely matching one-step means.
Separate exact observational equivalence from differences too small to resolve
with the current noise level or sample size. More computation does not create
missing information.

## Move correction between scales

For a linear system `A x=b` and approximation `x_hat`, the residual
`r=b-A x_hat` satisfies `A e=r` for the exact error `e=x-x_hat`.
A coarse correction can solve `A_c e_c=R r` and update
`x_hat <- x_hat + P e_c` using restriction `R` and prolongation `P`.

Multilevel methods coordinate coarse corrections and fine-scale relaxation.
Their effectiveness depends on the operators and error components represented,
not on hierarchy alone.
[Brandt, multilevel finite-element methods](https://ntrs.nasa.gov/api/citations/19800014571/downloads/19800014571.pdf).

Ask what coarse variable captures a failure that local updates cannot remove,
which fine details must survive, and what consistency condition connects levels.
For reasoning, graphs, or symbolic objects, “coarse” needs a defined representation
and a transferable correction; a summary by itself is not a multigrid operator.

## Separate error sources before combining remedies

For true dynamics `f`, approximate dynamics `f_hat`, and state error
`e_t=||x_hat_t-x_t||`, suppose `f_hat` is Lipschitz with constant `L_t` on the
relevant states and its one-step error at `x_t` is at most `delta_t`. The triangle
inequality gives

`e_(t+1) <= L_t * e_t + delta_t`.

This distinguishes propagation from fresh error. It suggests different questions:
reduce model error, change a representation's sensitivity, shorten extrapolation,
or obtain an observation that corrects the state. An observation only helps if its
information and noise allow such a correction.

Use this as a conditional toy model. Do not assign a numerical error bound to text
reasoning without defining its state, distance, and observable anchor. If these
cannot be defined, their absence may itself be the new representation or
measurement problem. See [worked-transfers.md](worked-transfers.md).

## Quotient out symmetries or reduce to a maximal invariant

A maximal invariant `M(x)` labels the orbits of a group action. For an invariant
target, any two states in one orbit give the same answer. An equivariant output
transforms with the input and may require a frame to map the answer back.
Under sign reversal, `|x|` suffices for `x²`, while recovering `x` also needs its
sign away from zero.
[Lehmann and Romano, chapter 6](https://link.springer.com/book/10.1007/0-387-27605-X).

Which differences can search discard while keeping the requested output
recoverable? If the instrument fixes a preferred orientation, test whether the
symmetry survives measurement. If canonical frames become singular or ambiguous,
could local frames or an equivariant representation preserve the relation?

## Lift to a space where a nonlinear relation becomes linear or convex

A nonlinear state transition `x_(t+1) = T(x_t)` induces a linear composition
operator on observables `(U g)(x) = g(T(x))` and a linear pushforward on measures
`mu_(t+1) = T_# mu_t`. Similarly, a nonconvex quadratic relation `Y = x x^T` can be
lifted to a convex matrix cone `Y >= 0` by dropping the rank-one constraint.
[Koopman, 1931](https://www.pnas.org/doi/10.1073/pnas.17.5.315);
[Goemans and Williamson, 1995](https://dl.acm.org/doi/10.1145/227683.227684).

Generative questions: Does lifting trajectories to distributions, moments, observables,
or higher-order tensors convert a chaotic or nonconvex interaction into a spectral
or convex problem? Because infinite-dimensional lifting requires finite truncation
and convex relaxation requires rounding, ask what the **closure error** or
**integrality gap** exposes: when is the relaxation tight, and which geometric or
combinatorial configuration realizes the worst gap?

## Bound cumulative behavior through a potential or Lyapunov function

When individual steps can incur temporary spikes in cost or error, define a state potential bounded below,
`Phi(s) >= Phi_min`, and examine the amortized increment

`a_t = cost_t + Phi(s_(t+1)) - Phi(s_t)`.

If `a_t <= c_t` at each step, summing over `T` steps gives
`sum_(t=0)^(T-1) cost_t <= sum_(t=0)^(T-1) c_t + Phi(s_0) - Phi(s_T)`.
[Tarjan, 1985, amortized complexity](https://doi.org/10.1137/0606031).

Which earlier updates accumulate credit for a later expensive step? At a state
where `a_t > c_t`, the proposed per-step budget fails. Look for a different
potential or a sequence that actually exceeds the cumulative budget. For a
stability claim, examine the dynamics separately. Even a trajectory contracting
as `x_(t+1) = x_t/2` can incur a positive measurement cost at every step.

## Differentiate through an equilibrium or fixed point

Suppose a mechanism produces a state `z*(theta)` defined implicitly by an optimality,
stationarity, or equilibrium condition `F(z*(theta), theta) = 0`. When `F` is
continuously differentiable near the solution and the Jacobian `F_z` is invertible at `(z*, theta)`, the sensitivity
of a downstream objective `L(z*(theta))` satisfies

`dL/dtheta = - (L_z) * inverse(F_z) * F_theta`.

Solving one linear adjoint system `v^T F_z = L_z` yields the exact gradient without
unrolling or storing the forward solver's trajectory.
[Griewank and Walther, Evaluating Derivatives](https://epubs.siam.org/doi/book/10.1137/1.9780898717761).

Generative questions: Can we decouple *how an equilibrium or subproblem is solved*
from *how outer parameters are updated*? What happens when the forward solver stops
with an inexact residual `||F(z_hat, theta)|| > 0`, when `F_z` becomes ill-conditioned
near a bifurcation, or when active constraints change non-smoothly?

## Exploit concentration or dimension-free projections

For `n` points in an arbitrary Euclidean space, the Johnson–Lindenstrauss lemma
guarantees a linear map into `k = O(epsilon^(-2) log n)` dimensions that preserves
all pairwise squared distances within `(1 ± epsilon)`. The target dimension depends
on the number of preserved relations rather than the ambient dimension.
[Johnson and Lindenstrauss, 1984](https://www.ams.org/books/conm/026/).

Generative questions: Is our bottleneck governed by the nominal ambient dimension
or by intrinsic structure (number of objects, effective rank, manifold dimension,
or covering number)? Can sketching, random projection, or compressed sensing
preserve the needed comparison before expensive processing? Note the boundary:
oblivious random projections preserve fixed sets of vectors with high probability,
but an adaptive adversary or subsequent optimization over the full ambient space
can align with the projection's null space.

## Decompose an interaction field into potential and cyclic components

On a graph or manifold, a pairwise flow or comparison field `Y_(ij) = -Y_(ji)` can
be decomposed orthogonally (combinatorial Hodge decomposition) into a gradient flow
`grad(phi)` derived from a scalar node potential `phi`, a curl flow around local
triangles, and a harmonic flow around global topological holes.
[Jiang et al., 2011](https://link.springer.com/article/10.1007/s10107-010-0419-x).

Generative questions: When pairwise preferences, multi-agent dynamics, or vector
fields resist a single scalar ranking or energy function, is the residual random
noise or systematic cyclic non-transitivity? Separating the transitive potential
from the curl/harmonic component changes the research question from forcing a
scalar score to identifying which regimes or interactions generate the cycles.
