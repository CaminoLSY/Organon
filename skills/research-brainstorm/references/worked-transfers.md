# Worked explorations: from puzzles and analogies to branches

Read a relevant toy model when the missing step is how to turn a mechanism into
concrete alternatives. Derivations hold under the stated assumptions; proposed
research questions illustrate directions to investigate.

## Expensive checking: from rollout length to a new representation problem

**Starting question.** How could a system make long plans or construct programs
when reliable intermediate checks are costly?

**Source structure.** PETS retains uncertainty in model predictions; MBPO uses
short rollouts anchored in real data; iLQR improves a trajectory through local
approximations. Their distinct roles are summarized with sources in
[algorithm-inspiration.md](algorithm-inspiration.md).

**Possible target map.** A candidate state might be a program plus explicit
constraints; an edit is an action; a solver result or executed test is an
observation. Generated reasoning text is a proposal about that state, not an
independent observation of correctness. A passing test only anchors the properties
it actually checks.

The conditional error relation
`e_(t+1) <= L_t e_t + delta_t` separates amplification from new model error; its
assumptions are in [mathematical-transfers.md](mathematical-transfers.md).

That distinction opens different questions:
- **Observation timing:** can evidence about model error guide when to re-check,
  rather than checking at a fixed interval?
- **Representation:** can construction preserve some invariants by design, so
  uncertainty accumulates only in the remaining obligations?
- **Correction:** can a failed check supply a localized residual that supports a
  structured edit, instead of restarting the whole proposal?
- **Fundamental limit:** which important properties remain indistinguishable
  without an expensive observation, however good the proposal mechanism becomes?

**Productive failure.** If text states have no meaningful distance or observable
error, the control analogy does not yet provide a bound. This exposes a different,
potentially ambitious question: what representation makes partial correctness and
correction observable? Keep it alongside the checking-schedule idea instead of
shrinking every branch to a convenient engineering change.

## Correlated evaluators: from more votes to missing corrective information

**Starting question.** Why might repeated evaluation or redundant memory copies
continue to agree on a wrong answer?

**A deliberately simple model.** Let evaluator `i` report
`q_i=q+b+epsilon_i`, with common fixed bias `b` and independent zero-mean
`epsilon_i` of variance `sigma^2`. Then

`E[(mean(q_i)-q)^2] = b^2 + sigma^2/m`.

Under this model, more votes reduce the independent-noise term but leave common
bias. Different role prompts do not establish the independence the identity uses.

**Source connections.** TD3 motivates examining error exploited by optimization;
redundancy and error correction motivate asking what constraints make corruption
detectable. Neither implies that taking a minimum, a vote, or a consensus will
recover truth in the target. See the source and mapping discussions in
[algorithm-inspiration.md](algorithm-inspiration.md) and
[mathematical-transfers.md](mathematical-transfers.md).

The model opens several different branches:
- change the **information source**, such as an independently obtained measurement
  or executable constraint;
- change the **object evaluated**, such as differences where a demonstrably shared
  nuisance term cancels;
- change the **research question** to when disagreement or agreement is informative
  about error, including regimes where neither is;
- seek the **minimum extra information** required to distinguish shared error from
  a correct consensus.

**Productive failure.** If no observation separates `q` from `b`, the issue is
identification, not insufficient debate. A useful next question can be a lower
bound or a new measurement channel rather than another evaluator architecture.
If bias changes across candidates, cancellation may fail; that becomes a question
about when the comparison is valid.

## Learning a system: from passive fitting to informative intervention

**Starting question.** Could an accurate predictor still leave us unable to
understand how a system would respond to a different policy?

**Toy system.** Suppose
`y_(t+1)=a y_t+b u_t+epsilon_t` and the observed controller always uses
`u_t=k y_t` for known fixed `k`, with the same parameter-independent disturbance
distribution across candidate models. These observations depend on the dynamics through
`a+b k`. Under this observation model, they do not separately identify `a` and `b`.

**Source connection.** Dual control considers how actions affect both system
behavior and what future observations teach the controller.
[Klenske and Hennig](https://jmlr.org/papers/v17/15-162.html).

The toy model suggests different branches:
- introduce a justified probing component `u_t=k y_t+d_t` to explore when the data
  contain enough independent variation to distinguish the parameters;
- infer the identifiable combination rather than parameters that current evidence
  cannot separate, if the scientific target permits it;
- add another measurement channel instead of changing the control policy;
- characterize which policy changes require identifying more than `a+b k`.

A nonzero perturbation alone does not prove identification: excitation, noise,
model specification, and the observation process still matter. Information about
irrelevant parameters can be less useful than a smaller observation that changes
the decision.

**Productive failure.** With intervention unavailable, characterize predictions
shared by models with the same `a+b k`, or the weakest additional observation
needed to separate them. This turns the information limit into a different question.

## Aggregation with changing populations

**Constructed observation.** Two groups improve while their aggregate declines.

| Time | Group A mean | Group B mean | A/B weights | Aggregate |
| --- | --- | --- | --- | --- |
| 0 | 0.2 | 0.8 | 0.1 / 0.9 | 0.74 |
| 1 | 0.3 | 0.9 | 0.9 / 0.1 | 0.36 |

The weighted sums explain this example: composition dominates within-group change.
They do not establish the cause of a real trend. Several questions follow:

- **Target:** should the quantity reflect today's population or change under a
  fixed population mix? The scientific purpose determines which is relevant.
- **Decomposition:** how should outcome, composition, and interaction terms be
  separated, and what interpretation does that choice support?
- **Observation:** can the available data distinguish a sampling change from a
  real population change?

An apparently contradictory result can therefore open a measurement, explanation,
or identification problem without importing a named algorithm.

## Incomplete records can redirect the question

Suppose only completed attempts are logged. A decline in recorded completion time
could reflect faster processing, selective abandonment, or a changed task mix.
These are rival hypotheses, not established explanations.

Branches include modeling unobserved attempts, characterizing what the existing
logs identify, changing the measurement process, or studying a defensible quantity
conditional on completion. More optimization of the observed score does not
resolve missing information about abandoned attempts. A contrast must distinguish
the proposed explanations rather than simply repeat the same summary statistic.

## Same answer, different research question

In exact arithmetic, storing all observations and maintaining a running sum and
count can produce the same mean. Agreement of outputs does not make their
information access, storage, or update requirements identical. Conversely,
changing the accumulator's name does not create a new mechanism.

Ask which properties survive a representation change: exactness, update access, retained history,
resource scaling, or support for later queries. Finite-precision arithmetic and
different update orders require their own analysis.

## A composition can destroy its own correction signal

Suppose a proposed pipeline first retains only a batch mean and then tries to
localize an anomalous item from that summary. The pairs (0, 2) and (1, 1) share
the same mean, so that summary alone cannot distinguish their item-level patterns.
A stronger downstream generator does not restore the missing distinction.

The failed combination opens questions about sufficient retained information,
selective preservation of exceptions, or a different question answerable from
the aggregate. Changing representation and changing the requested inference are
different branches. Additional statistics need justification for the specific
property; retaining one more number is not a general recovery guarantee.

## Account for the operation around an apparent saving

A cheap selector followed by expensive checking can save work only under conditions
on selection overhead, recall of important cases, and the cost of missed cases.
A selector that needs the expensive answer first has moved the difficulty, not
resolved it.

Possible questions concern accessible selection signals, a useful bound despite
selection error, or a regime where preparation cost is amortized. Include data
acquisition, verification, and maintenance when they could change the conclusion.
See the [DSA case](breakthrough-cases.md) for a sourced example that distinguishes
the selection cost from the sparse main operation.

## Optimizing a proxy under a coupled constraint

Suppose the proxy is `S = X`, value is `V = X + Y`, and `X² + Y² <= 2`.
In passive observations with `Y = 0.8` and `X` varying near 0.8, each small change
in `S` produces an equal change in `V`. At the baseline, `V = 1.6`. Maximizing
`S` over the disk selects `(sqrt(2), 0)`, where `V = sqrt(2) < 1.6`.
The change of regime breaks the observed proxy relation.

The model opens several distinct branches:
- **Measure the orthogonal slack:** identify and monitor the unmeasured quantity `Y`
  or the shared resource boundary that couples it to `X`;
- **Constrain the optimization regime:** bound how far updates may travel from the
  regime where the proxy relation was calibrated (compare [PPO](algorithm-inspiration.md#ppo-shape-an-update-when-its-improvement-estimate-is-imperfect));
- **Worst-case certification:** characterize `min_Y V(X, Y)` over all feasible states
  achieving a given proxy level `S >= s_0`.

At the same `S = 1`, feasible points `(1, 1)` and `(1, -1)` have values 2 and
0. Any rule using only this score treats them alike. Could a lower bound on
the hidden contribution certify value where measuring it directly is costly?

## Delayed feedback in a corrective loop: when a stabilizing rule creates oscillation

**Starting question.** Why does increasing the gain or responsiveness of a corrective
update cause the system to oscillate or diverge?

**Toy system.** Suppose error `e_t` is corrected using an observation delayed by one
step:

`e_(t+1) = e_t - eta * e_(t-1)`, with `eta > 0`.

Without delay (`e_(t+1) = (1 - eta) e_t`), any `0 < eta < 1` yields monotone decay.
With the one-step delay, the characteristic equation `lambda^2 - lambda + eta = 0`
has complex roots whenever `eta > 1/4` (oscillation) and root magnitude
`|lambda| = sqrt(eta) > 1` whenever `eta > 1` (growing instability).

This separates three research directions:
- **State prediction across the lag:** predict `e_t` from `e_(t-1)` and intermediate
  actions before applying the correction;
- **Timescale separation:** lower the gain `eta` relative to the delay horizon, or
  gate updates until previous interventions have settled;
- **Phase-sensitive correction:** include the finite difference `e_(t-1) - e_(t-2)`
  to damp velocity rather than reacting only to delayed amplitude.

**Productive failure.** If the delay `tau` is unknown and variable, fixed linear
compensation can itself destabilize the loop; the problem shifts to event-timestamped
state estimation or passivity-preserving updates.

## Nominal interface width versus effective rank: hidden bottlenecks in wide vectors

**Starting question.** Why can passing a high-dimensional vector between two
components still lose critical distinctions?

For a noiseless square interface `z = Wx` in exact arithmetic, take
`W = diag(1, ε)` with `0 < ε < 1`. The second coordinate is exactly recoverable
as `z₂/ε`. Its amplifier also multiplies any additive readout error by `1/ε`.
With unit input covariance, the participation ratio tends to one as ε shrinks,
although W still has rank two. For singular values `s_i`, the participation ratio
`(sum s_i²)² / sum s_i⁴` measures how concentrated the signal energy is.

Which distinction does the downstream task need? If readout noise masks that
direction, a separate channel could protect it. If quantization maps two inputs
to one code, measure the collision at the quantizer. If the direction survives
but the downstream model ignores it, change the decoder or learning signal.
[Multiscale correction](mathematical-transfers.md#move-correction-between-scales)
may help when a residual actually survives the interface.

## Non-transitive interactions: when pairwise superiority has no scalar winner

**Starting question.** Why do tournament evaluations or preference comparisons cycle
instead of converging to a single best method?

Three equally weighted regimes have within-regime orders `A>B>C`, `B>C>A`,
and `C>A>B`. Each majority edge wins 2–1, giving `A>B>C>A`. A single scalar
ranking cannot satisfy all three edges. Here the cycle arises from aggregation.
For observed comparisons, sampling error and matchup effects are rival accounts.

This opens different questions:
- **Decompose transitive and cyclic parts:** apply a [Hodge decomposition](mathematical-transfers.md#decompose-an-interaction-field-into-potential-and-cyclic-components)
  to quantify how much of the comparison table is explained by a scalar potential
  versus cyclic curl;
- **Uncover the hidden regime variable:** ask which unobserved task attribute makes
  the ordering transitive once conditioned upon;
- **Portfolio or equilibrium solution:** replace single-winner selection with a
  covering portfolio ([MAP-Elites](algorithm-inspiration.md#map-elites-preserve-qualitatively-different-promising-solutions))
  or a game-theoretic mixture ([no-regret play](algorithm-inspiration.md#counterfactual-regret-and-no-regret-play-stabilize-interaction-through-historical-averaging)).
