# Exploration scope and moves

Use when choosing how to open or continue a research search. Scope describes what
the user needs; reasoning, observation, construction, reading, and transfer are
ways to pursue it. Cross-domain transfer can serve any scope.

## Choose a scope, then adapt

| Scope | Useful result | A reason to change the next move |
| --- | --- | --- |
| Broaden a landscape | Distinct questions, explanations, mechanisms, or limits | Branches share one premise, a neglected relation appears, or a seed needs depth |
| Reopen a stuck problem | A changed framing, assumption, information path, or intervention | The actual obstruction becomes clearer, or the proposed relaxation changes the scientific target |
| Deepen one branch | A sharper relation, small construction, conditional argument, or consequential unknown | A revealing example redirects it, needed evidence is absent, or more detail no longer changes the understanding |

Choose the entry point the task needs; a deepened seed can reopen the landscape.

## Start from a capability

With an existing method, dataset, instrument, or theorem, name what it actually
makes accessible: a resolution, intervention, comparison, computation, or guarantee.
Ask which scientific distinction now becomes possible and who needs that distinction.
Trace its input requirements, coverage, and remaining blind spots before proposing
applications. Seek the question the capability opens, beyond a list of applications.

## Start from an existing method

- **Repair a failure.** Reproduce the smallest case where a well-tuned method
  breaks. What property of its operation predicts both failure and recovery?
  If fixing the implementation removes the symptom, revisit the research question.
- **Change the setting.** Identify the observation, constraint or decision cost
  that changes. Predict where the original method should work again. A new
  dataset can test this distinction if it varies the condition that matters.
- **Remove an operation.** What is the simplest mechanism that could retain the
  effect? Compare at the required quality and count any cost moved into data
  collection, training, search or serving. A case that still needs the removed
  operation can reveal precisely what it contributes.

## Change the question generator

- **Contrast familiar answers:** When ideas remain conventional, sketch the
  natural first responses and identify their shared assumption. Explore a changed
  relation relative to that baseline, while retaining simple ideas with scientific
  value. Use this selectively: naming a baseline can itself anchor the search.
- **Reopen the route:** When past investment makes an approach feel mandatory,
  ask: keeping today's evidence, reusable results, and hard constraints, what
  questions would we pursue if preserving this route were no longer a goal?
  Separate the scientific aim from the inherited route.
- **Change research perspective:** Ask what a theorist would need to explain,
  an experimentalist would need to distinguish, an instrument builder would need
  to expose, or a practitioner would find missing. Use the resulting questions,
  rather than staging personas or voting among them.
- **Make expectations prospective:** Before a proposed observation, state what
  each account predicts and which result would most change the framing. A poorly
  understood prediction may itself identify a new question. Keep hypothetical
  outcomes separate from observations that actually occurred.

## Redraw the whole problem

Sketch the path from the scientific aim to the claimed result: observation,
representation, transformation, feedback, and evaluation. Include environment,
actors, instruments, or resources where they affect that path. A theoretical
problem may instead need objects, definitions, assumptions, proof obligations,
and counterexamples.

Mark which parts are fixed by the question and which were inherited from the
current solution. Locate lost information, restricted interfaces, unsupported
assumptions, or a proxy replacing the desired property. A leverage point may sit
outside the component currently being improved.

Try an ideal-component counterfactual: if that component were perfect or free,
what would still block the result? Which peripheral limitation would become
decisive? Distinguish runtime limits from information or scientific limits.
Name the information an imagined oracle supplies, then identify how a proposed
real mechanism would obtain it or which question remains answerable without it.

Work backward from a desired consequence. Which intermediate relation or observation
would make it possible? If a change to one component needs a matching change to its
interface, explain the dependency.

Try separating choices that prior work bundles together. Suppose coarse measurements
were always taken frequently and fine measurements only once. What could fine,
frequent measurements distinguish about a brief local event? If a fixed acquisition
budget rules out that combination, the budget opens a different question. Can a
coarse trigger direct fine sampling soon enough, or is the transient already over?
An untried combination earns a branch when it changes what can be learned.

## Respond to a plateau

Locate what repeats: the question, operation, information, or governing assumption.
Choose a move that changes that relation. For a missing fact, read for the fact;
for a missing relation, try a small case, limit, or dependency trace. Use a relevant
[atlas](association-atlas.md) section when the neglected relation is unclear.

Ask what would make two branches differ scientifically: information needed,
attainable behavior, scaling, explanatory reach, or proof obligations. The absence
of a discriminating observation may open an identification or measurement question;
it does not prove equivalence. Similar wording can hide a real difference.

For greater ambition, change the inquiry's unit, system boundary, or a supposed
impossibility's assumptions. Preserve the missing bridge and restore actual
constraints before claiming feasibility. A newly exposed dependency or precise
boundary can advance the exploration without another branch.

## Borrow and stress a relation

For a discovery or method, recover the previous restriction, changed operation,
enabling conditions, and evidence. Map that operation into the target; identify
missing information or structure and a condition under which the mapping fails.
Inspect whichever point matters now, rather than filling every field for every seed.

Check composition as well as components: can selection discard the rare evidence
a verifier needs, or compression remove the residual needed for correction?
Include selection, acquisition, coordination, and maintenance costs when they
could reverse an apparent benefit.

Use [worked explorations](worked-transfers.md) for failure-driven questions,
[historical cases](historical-discoveries.md) for discoveries and researchers'
accounts, [breakthrough cases](breakthrough-cases.md) for architectural changes,
and [experimental discoveries](experimental-discoveries.md) for observation and intervention.
Search other eras or fields when the actual problem warrants them.

## Reconstruct and invert

Reconstruct the difficulty using what was knowable before the result. Which
observation could have justified a different framing, and which accounts were
still indistinguishable? A successful paper's motivation does not establish the
whole historical cause of its success.

Invert the mechanism: when would its advantage become a liability? A near neighbor
or changed regime may reveal a boundary worth studying. Return to the current
problem with a changed question or relation; keep history where it helps that
connection, not as a substitute for it.

## A compact broad exploration

**User:** We have a camera that can follow deformation throughout a loading cycle.
What new materials questions could this open beyond predicting final strength?

**One possible answer:** The new access is to how deformation develops, not just
where the specimen ends up. That opens several questions:

- **History as state:** Could equal present shapes respond differently because
  loading paths created different internal states? The unknown is whether visible
  trajectories contain enough information about that history.
- **Where failure begins:** Could a local redistribution precede a global failure
  indicator? This changes the research unit from specimen averages to interacting
  regions; hidden internal damage could still escape the camera.
- **Separate competing explanations:** Could loading paths that end at the same
  state distinguish rate dependence from accumulated damage? Predictions under
  changed histories would matter more than a better endpoint fit.

The camera's resolution determines which of these distinctions can be observed;
use that constraint to develop the branch that interests you.

This illustration uses bullets because the user asked for breadth. A continuation
can instead develop one relation in prose; see the
[continuation example](evidence-and-iteration.md#a-small-continuation-example).
