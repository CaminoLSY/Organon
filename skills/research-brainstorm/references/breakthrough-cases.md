# Breakthrough cases: extract the changed relation

Use a case whose changed relation addresses the current question. Source claims
concern the cited work and version. Verify the exact version, mechanism, and
evidence when using a new or changing model.

## Transformer (2017): remove a sequential dependency

**Source:** Attention-based sequence transduction replaces position-aligned
recurrence; the paper analyzes training parallelism and dependency path length.
Attention itself predates this work.
[Introduction, §2 and §4](https://arxiv.org/html/1706.03762v7).

**Question:** Which serial dependency is necessary to the problem, and which
belongs to the implementation? Can interaction be expressed directly while
preserving order or other required structure? Distinguish representation,
optimization, and hardware effects when explaining a gain. Parallel training
does not make autoregressive generation fully parallel, and the paper alone
does not establish every reason for later ecosystem success.

## FlashAttention (2022): optimize where the cost actually occurs

**Source:** The method computes exact attention with an IO-aware tiled algorithm
that reduces transfers between GPU memory levels.
[Original paper, abstract](https://arxiv.org/abs/2205.14135).

**Question:** Is time dominated by arithmetic, movement, synchronization, or repeated
materialization? Can the same mathematical operation be scheduled or represented
differently? This can generate research on execution rather than another model
component. Hardware conditions and numerical behavior belong in the comparison;
fewer nominal operations need not predict lower wall-clock time.

## SSD / Mamba-2 (2024): connect formulations through an algebraic object

**Source:** Structured state space duality connects state space models and certain
attention forms through semiseparable matrix structure.
[Original paper, abstract](https://arxiv.org/abs/2405.21060).

**Question:** Can two apparently competing methods be represented by one operator
family, revealing interchangeable algorithms or a previously hidden restriction?
Find the exact subclass, mapping, and assumptions. The opportunity may be a
unification theorem, an implementation, or a boundary result. This does not
identify every SSM with unrestricted softmax attention.

## DeepSeek Sparse Attention (2025): separate selection from expensive interaction

**Source:** A lightning indexer scores preceding tokens, selects top-k entries,
and main attention processes the selected subset. Training includes adaptation
of the selection mechanism.
[DeepSeek-V3.2, §2](https://arxiv.org/html/2512.02556v1).

**Question:** Could a cheaper relevance operation allocate a more expensive
computation? What information lets the selector preserve rare but essential
interactions, and how can selection errors be corrected? Count the selector's
cost too: in this design its scoring is still quadratic in sequence length;
the sparse main-attention term is proportional to sequence length times k.

## Qwen3-Next (2025): assign different roles to complementary operators

**Source:** The released model combines Gated DeltaNet and gated attention in
a hybrid layout alongside sparse MoE.
[Official model card, model overview](https://huggingface.co/Qwen/Qwen3-Next-80B-A3B-Instruct).

**Question:** Could frequent inexpensive updates handle one kind of dependency
while occasional richer interaction handles another? Ask what each operation
retains, loses, and repairs, and whether their schedule should depend on the
state. The disclosed layout establishes a design, not a causal ablation proving
that any hybrid or any particular ratio must work.

## AlphaGeometry (2024): combine proposal with checkable deduction

**Source:** A neural model proposes auxiliary geometric constructions; a symbolic
engine deduces consequences. Synthetic data are generated through symbolic
reasoning over constructed premises.
[Paper, abstract and method](https://www.nature.com/articles/s41586-023-06747-5).

**Question:** Is the obstacle proposing a useful intermediate object rather than
performing the final deduction? Can a sound or otherwise independently justified
checker turn proposals into a more reliable search? Could generated problems
teach the missing proposal operation? Specify the checker and coverage: this
geometry setting is not a verifier for arbitrary scientific claims.

## AlphaFold 3 (2024): change what is modeled jointly

**Source:** A diffusion-based approach predicts structures for assemblies spanning
proteins, nucleic acids, small molecules, ions, and modified residues.
[Original paper, abstract](https://www.nature.com/articles/s41586-024-07487-w).

**Question:** Does separating interacting objects discard the relation the task
requires? Could a shared representation or joint inference expose it? Identify
which interactions and observations become available and which ambiguity remains.
Predicting a structure is not equivalent to predicting every dynamic, causal,
or functional property of the system.

## Sparse MRI (2007): design acquisition and inference together

**Source:** The method combines sparse representations, suitably incoherent
undersampling, and nonlinear reconstruction with data consistency.
[Original paper, introduction and theory](https://people.eecs.berkeley.edu/~mlustig/CS/SparseMRI.pdf).

**Question:** Instead of only improving a solver for fixed data, can the measurement
process produce data the solver can use more effectively? What prior structure
makes missing information recoverable? This applies to instruments and sampling
as well as algorithms. Reconstruction depends on the signal and sampling
assumptions; it does not recover arbitrary unobserved facts.

## Speculative Decoding (2023): accelerate serial generation without changing the target distribution

**Source:** A fast draft model proposes multiple continuation tokens serially,
the target model scores the drafted prefix in one parallel forward pass, and a
modified rejection-sampling scheme accepts or resamples tokens so the output
distribution matches exact sampling from the target model.
[Leviathan, Kalman, and Matias, 2023](https://arxiv.org/abs/2211.17192).

**Question:** Where is a serial bottleneck caused by step-by-step proposal rather
than verification? When parallel verification is cheaper per step than serial
generation, can an inexpensive heuristic draft trajectories that an exact operator
audits in bulk without sacrificing the target guarantee? Net speedup requires
sufficient draft acceptance and unused parallel verification capacity; under high
rejection or compute-bound batching, drafting can increase total work.

## ResNet (2015): parameterize transformations as residuals around the identity

**Source:** Deep residual networks reformulate layers to learn residual mappings
`F(x) := H(x) - x` added to an identity shortcut, resolving training degradation
as depth increases even when unconstrained networks already possess the nominal
representational capacity.
[Original paper, §3](https://arxiv.org/abs/1512.03385).

**Question:** Does a method fail because the hypothesis class is too small, or
because its parameterization makes preserving a baseline, conservation law, or
identity map difficult to reach during optimization? Centering an update around a
known reference transformation changes the conditioning and default behavior without
requiring a stronger search algorithm.

## Score-Based Diffusion (2019–2021): bridge an intractable distribution through a continuum of local steps

**Source:** Forward noise injection smoothly transforms a complex data distribution
into a simple prior, while a learned score function or reverse transition inverts
the corruption across scales through stochastic or probability-flow differential
equations.
[Song et al., 2021](https://arxiv.org/abs/2011.13456).

**Question:** When direct one-shot construction or likelihood evaluation fails on a
thin, multimodal, or constrained set, can we define a forward smoothing family that
spreads support across the space and learn local restorative steps? Ask what
corruption operator respects the domain's geometry (discrete graphs, permutations,
manifold constraints) and when the multi-step bridge can later be distilled or
straightened into fewer steps.

## NeRF and Differentiable Forward Inversion (2020): fit an implicit object through a known forward operator

**Source:** Neural Radiance Fields represent a continuous 3D scene as a coordinate
function optimized by passing rays through a differentiable volume-rendering
integral and comparing synthesized views against 2D images.
[Mildenhall et al., 2020](https://arxiv.org/abs/2003.08934).

**Question:** When ground-truth latent states are unavailable to train a direct
inverse predictor, can we represent the unknown state continuously and optimize it
through a known physical or structural forward operator (projection, PDE solver,
measurement model)? Separate what the forward operator constrains from what remains
ill-posed: without sufficient view diversity or structural priors, forward consistency
alone permits degenerate solutions that fit the observed projections while failing
on new queries.

## Move beyond the exemplar

These cases suggest dependency removal, cost relocation, structural unification,
selective computation, complementary roles, proposal–verification, joint modeling,
acquisition–inference co-design, lossless draft-and-audit, identity-centered
reparameterization, continuum homotopy bridging, and forward-operator inversion.
They are overlapping operations, not a fixed taxonomy or a quota. Combine them
only when the interaction has a reason to help.

Search for near misses, ablations, and regime changes when the explanation of
success matters; look for the condition that changes the outcome.
