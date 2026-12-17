# Algorithmic ideas for research brainstorming

Read only relevant entries. The linked primary works anchor source mechanisms;
the transfer questions propose unvalidated uses in another setting.

## Find an operation before choosing a name

| Current question | Entries worth opening |
| --- | --- |
| An optimizer exploits an unreliable improvement signal | PPO, TD3, Multiplicative weights and pessimism |
| A costly intermediate model might be removable | DPO |
| Predictions become unreliable over time | PETS, MBPO |
| A difficult trajectory admits useful local structure | iLQR |
| A prediction should be corrected by new evidence | Kalman filtering |
| Actions can reveal information needed later | Dual control |
| Subproblems must coordinate on meaningful constraints | ADMM |
| One ranking hides qualitatively different possibilities | MAP-Elites, novelty search |
| Fixed observation intervals waste work or miss changes | Event-based sampling |
| A heuristic score needs a finite-sample error guarantee | Conformal calibration |
| Best-response updates cycle against an adaptive counterpart | Counterfactual regret and no-regret play |
| Failed search branches repeat the same underlying conflict | CDCL and nogood learning |
| Failed trajectories still reach informative states | Hindsight relabeling |

For residual estimators, dual bounds, identifiability, continuation, multiscale
corrections, symmetry quotients, lifting, potential functions, and implicit
differentiation, use [mathematical-transfers.md](mathematical-transfers.md). For
complexity, systems, languages, and security, use
[discipline-computer-science.md](discipline-computer-science.md).
This index suggests entry points, not required matches or an exhaustive search.

## PPO: shape an update when its improvement estimate is imperfect

PPO's clipped surrogate removes some incentives for excessive probability-ratio
changes. It is not a hard guarantee that KL divergence or every update is bounded.
[Original paper, section 3](https://arxiv.org/abs/1707.06347).

Transfer questions: Can an unreliable improvement signal be used locally? Can
evidence strength determine the region where a proposed correction is trusted?
Identify the target's update, reference state, and surrogate error before importing
the mathematical form.

## TD3: correct optimism and separate update timescales

TD3 combines a minimum over two critic targets, delayed policy updates, and target
policy smoothing to address approximation error.
[Original paper, sections 4–5](https://proceedings.mlr.press/v80/fujimoto18a.html).

Transfer questions: Does optimizing a noisy estimate favor its errors? Should the
evaluator settle before the proposal mechanism adapts? Could local smoothing reduce
exploitation of narrow spurious peaks? Two correlated evaluators are not independent
evidence, and their minimum is not automatically a calibrated confidence bound.

## DPO: eliminate an intermediate quantity through reparameterization

DPO uses the relation between the KL-regularized optimal policy and reward, together
with a preference model, to optimize directly over policy likelihood ratios without
fitting a separate explicit reward model.
[Original paper, section 4 and appendix A](https://arxiv.org/abs/2305.18290).

Transfer questions: Is a difficult intermediate model needed, or can observable
comparisons and optimality relations eliminate it? Which terms cancel, and under
which assumptions? An analogous derivation must be checked in the new setting;
DPO does not justify removing an arbitrary evaluator.

## PETS: propagate uncertainty through predictions

PETS combines probabilistic dynamics ensembles with trajectory sampling, representing
both system stochasticity and uncertainty about the learned dynamics.
[Original paper, sections 3–4](https://arxiv.org/abs/1805.12114).

Transfer questions: What changes if predictions retain distributions and alternative
models instead of only a mean trajectory? Is uncertainty reducible with information,
or inherent in the process? Ensemble disagreement is a modeling signal, not a
guarantee of calibrated uncertainty. Directed exploration is an extension to examine,
not a result to attribute automatically to PETS.

## MBPO: use an imperfect model within a useful prediction horizon

MBPO uses short model rollouts branching from real data, limiting accumulated model
error while benefiting from generated experience.
[Original paper](https://arxiv.org/abs/1906.08253).

Transfer questions: Can a surrogate be useful locally without being reliable
globally? Where can a prediction chain reconnect to observations or verified states?
For reasoning or program synthesis, generated intermediate text is not equivalent
to a real environmental state; define what anchors the chain.

## iLQR: solve a tractable local approximation and improve the trajectory

iLQR iteratively linearizes dynamics around a nominal trajectory and uses a modified
LQR calculation to improve it.
[Li and Todorov, 2004](https://www.scitepress.org/Papers/2004/11439/pdf/index.html).

Transfer questions: Can a hard global design problem admit useful local models,
sensitivity estimates, or structured corrections? What plays the role of state,
action, dynamics, and cost? Discrete or nonsmooth domains need an appropriate
surrogate or another derivation; smooth-control results do not transfer by naming.

## ADMM: split coupled decisions while enforcing consistency

ADMM separates parts of a constrained optimization problem and coordinates their
agreement through augmented-Lagrangian updates.
[Boyd et al.](https://stanford.edu/~boyd/papers/admm_distr_stats.html).

Transfer questions: Can different representations or specialist solvers handle
different constraints while exchanging a meaningful residual? What is the shared
quantity and what would consistency mean? Convergence claims require the relevant
assumptions; arbitrary agents agreeing is not equivalent to convex optimization.

## MAP-Elites: preserve qualitatively different promising solutions

MAP-Elites keeps high-performing solutions across user-defined behavioral or
phenotypic regions of a search space.
[Mouret and Clune](https://arxiv.org/abs/1504.04909).

Transfer questions: Would a portfolio organized by mechanisms, information
requirements, or regimes reveal alternatives hidden by a single ranking?
For brainstorming, these descriptors organize diversity; do not invent objective
fitness measurements or replace the user's scientific judgment with a leaderboard.

## Novelty search: retain useful stepping stones outside the current score

Novelty search selects for behavioral difference rather than objective performance.
[Lehman and Stanley, method and section 6.3](https://gwern.net/doc/reinforcement-learning/exploration/2011-lehman.pdf).
Unlike MAP-Elites, its selection need not optimize quality within behavioral cells.
Could an apparently unproductive construction enable a later operation or reveal
a family the current surrogate misses? What descriptor captures that capability?
The unenclosed-maze example also shows how novel but unhelpful behavior can absorb
search. Behavioral novelty is different from scholarly novelty or usefulness;
retain the research goal and account for retention cost.

## Event-based sampling: make timing a design variable

Åström and Bernhardsson compare periodic and event-based sampling, reporting
advantages for some simple systems.
[2002 paper, abstract](https://lup.lub.lu.se/record/537765).
Could an informative change trigger storage, communication, or correction?
Specify an available event signal and its monitoring cost. A schedule based on
an unavailable future error has replaced the problem with an oracle.

## Kalman filtering: correct a prediction using an observed residual

For a linear Gaussian state-space model with the specified noise assumptions,
the filter combines a prediction with the measurement residual:
`x_hat_plus = x_hat_minus + K * (y - H * x_hat_minus)`.
The gain follows the modeled uncertainty; the measurement contributes information
that the prediction alone lacks.
[Kalman, 1960, original paper transcription](https://www.unitedthc.com/DSP/Kalman1960.pdf).

Transfer questions: What is actually observed rather than generated? Which
residual indicates a correctable discrepancy, and how much should it change the
current estimate? A second explanation produced from the same evidence is not
automatically a new measurement. Unknown common bias or correlated errors require
a corresponding model, not blind averaging.

## Dual control: act partly to learn what future decisions need

Dual-control methods account for how actions influence both the system and future
observations about uncertain dynamics.
[Klenske and Hennig, 2016](https://jmlr.org/papers/v17/15-162.html).

Transfer questions: Can a proposed action reveal which model is wrong while also
advancing the task? Which uncertainty affects later decisions, and which is merely
easy to measure? A generic curiosity bonus is not equivalent to accounting for the
downstream value of information. A simulator's response only informs the real
system to the extent that their relationship is justified.

## Conformal calibration: attach finite-sample coverage to an arbitrary score

Split conformal prediction uses rank statistics of a nonconformity score on held-out
calibration data to construct prediction sets with finite-sample marginal coverage
`P(Y_(n+1) in C(X_(n+1))) >= 1 - alpha` under exchangeability, without requiring the
underlying model to be well-specified.
[Vovk, Gammerman, and Shafer, 2005](https://link.springer.com/book/10.1007/b106715);
[Lei et al., 2018](https://www.tandfonline.com/doi/full/10.1080/01621459.2017.1307116).

Which error should a threshold control? Choose a score and calibration protocol
for that event. The split-conformal guarantee averages over calibration and a new
exchangeable case. Rare groups can have poor coverage. Ask how drift or feedback
could change the rank of the next score.

## Counterfactual regret and no-regret play: stabilize interaction through historical averaging

Best responses can cycle. In a finite two-player zero-sum game, if both players'
average external regret vanishes, the exploitability of their average strategies
vanishes too. In extensive-form games with perfect recall, CFR forms the average
behavioral strategy using the player's own reach probabilities.
[Zinkevich et al., 2007](https://proceedings.neurips.cc/paper/2007/file/08d98638c6fcd194a4b1e6992063e944-Paper.pdf).

Would a deployable mixture perform well against past opponents even if the
latest strategy cycles? Distinguish the object being averaged. In a finite
general-sum game, vanishing external regret for every player constrains the
empirical **joint** play distribution. Recombining the marginal strategies
independently can destroy those correlations.

## CDCL and nogood learning: reuse a conflict across search branches

A first-UIP conflict analysis derives a clause implied by the formula. It blocks
every assignment that falsifies that clause and becomes unit after backjumping.
Further minimization can remove redundant literals.
[Sörensson and Biere, 2009, Fig. 1](https://cca.informatik.uni-freiburg.de/papers/SoerenssonBiere-SAT09.pdf).

Which part of a failed construction suffices to rule out a family of variants?
Keep the assumptions used in the deduction. With noisy failures, the same pattern
suggests a comparison to try before pruning the family.

## Multiplicative weights and pessimism/optimism envelopes: flip the sign of uncertainty by regime

Multiplicative weights shifts mass toward experts with lower cumulative loss.
A separate choice concerns uncertainty. An online learner may favor an uncertain
action it can test. An offline learner can penalize actions with weak support
in the logged data.
[Arora, Hazan, and Kale, 2012](https://theoryofcomputing.org/articles/v008a006/);
[Jin, Yang, and Wang, 2021](https://proceedings.mlr.press/v139/jin21e.html).

Transfer questions: Does our setting allow corrective observations when an optimistic
choice is wrong (online probing), or is the policy committed against a fixed dataset
or uncheckable deployment (offline selection)? Reversing the sign of the uncertainty
term when moving between interactive exploration and offline selection changes the
mechanism; either bound is only as meaningful as the uncertainty set it measures.

## Hindsight relabeling: turn a failed trajectory for one goal into valid evidence for another

Hindsight Experience Replay (HER) reuses transitions with a different goal and
recomputes rewards. An achieved state can supply that goal when the recorded
state and action still describe valid dynamics under the new goal.
[Andrychowicz et al., 2017](https://arxiv.org/abs/1707.01495).

Transfer questions: When an expensive simulation, theorem search, or experiment
misses the target specification, what well-posed question *does* its outcome answer?
Can achieved intermediate states populate a verified inverse index or reusable
lemma library? Be careful of survivorship and selection bias: the distribution of
easily reached states `g'` need not cover the boundary structure of the hard target `g`,
and side effects on the environment can invalidate naive relabeling.

## Combine operations around a question

A hypothetical combination might retain multiple predictive models (PETS), use
short anchored predictions (MBPO), and make cautious local corrections (PPO/iLQR).
Ask whether each operation addresses a different failure and whether their
assumptions fit together. This is a family of candidate mechanisms, not a claim
that concatenating algorithms creates a new or effective method.

For a combination, identify what each operation receives and what it contributes:
a model distribution, an observation, an update, or a certificate. Two ingredients
may duplicate one role or invalidate each other's assumptions. Their interaction
can itself generate a new question.

Also search outside this collection. See [mathematical-transfers.md](mathematical-transfers.md)
for other structures and [worked-transfers.md](worked-transfers.md) for illustrative
bridges, including cases where a failed analogy opens a different problem.
