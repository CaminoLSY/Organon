# Metamorphic testing and numerical stability checks

Use when refactoring scientific, simulation, optimization, or ML code where no
exact ground-truth oracle exists, or when speedups and numeric changes risk
silent scientific drift.

## Solve the oracle problem with metamorphic relations

When you cannot hardcode the "correct" output for complex inputs, test known
mathematical relationships between a source input `x` and a transformed
follow-up input `x'`:

| Metamorphic relation | Input transform (`x -> x'`) | Required output relation (`f(x)` vs. `f(x')`) |
| --- | --- | --- |
| **Permutation / batch invariance** | Reorder rows, batch items, graph nodes, or worker partitions | Aggregate outputs and per-item predictions match within stated tolerance |
| **Scale / unit equivariance** | Rescale units, weights, or temperatures by known factor `c > 0` | Output scales predictably (`c * f(x)`, `f(x) + log c`, or invariant) |
| **Monotonicity** | Strengthen a monotone signal, regularization penalty, or constraint | Target quantity moves only in the analytically required direction |
| **Conservation / normalization** | Any valid state or probability input | Conserved quantities (mass, energy, sum-to-one, simplex bounds, PSD) hold |
| **Inverse / round-trip** | Apply forward transform followed by inverse (codec, FFT, coordinate map) | Recovers original input within justified epsilon |
| **Zero-effect / null identity** | Add zero-weight samples, duplicate features with zero weight, or zero step size | Output remains strictly unchanged |
| **Gradient / derivative consistency** | Perturb differentiable parameters by `+/- eps` (central finite difference) | Analytical gradient matches numerical Jacobian within step-size tolerance |

Prefer checking at least two complementary metamorphic relations over a single
fixed smoke input that can pass by coincidence.

## Property-based edge-case fuzzing

Exercise refactored scientific kernels across adversarial boundary inputs that
routine fixtures miss:

- Empty, singleton (`n = 1`), and degenerate (`d = 1`, `K = 1`) shapes;
- Zero vectors, constant arrays, tied ranks, and all-identical labels;
- Rank-deficient, singular, nearly collinear, or badly conditioned matrices;
- Extreme scales (`1e-300`, `1e-12`, `1e12`, `1e300`), negative zeros, and
  explicit `NaN` / `Inf` propagation rules (fail loudly rather than silently
  dropping or coercing to zero);
- Unbalanced groups or missing cells in aggregations and joins.

## Numerical stability and reproducibility discipline

- **Prevent silent precision loss:** Replace naive `log(sum(exp(x)))` with
  shifted `log-sum-exp`; replace single-pass `E[X^2] - E[X]^2` variance with
  centered/Welford updates; avoid subtracting nearly equal large quantities
  (catastrophic cancellation) or forming normal equations `X^T X` when QR/SVD
  conditioning is required.
- **Separate mixed-precision speedups from exactness:** When moving from `fp64`
  to `fp32`/`bf16`/`fp16`, check accumulation precision (keep reductions,
  losses, and running moments in higher precision) and declare tolerance
  thresholds *before* inspecting output discrepancies.
- **Decouple RNG streams from parallelism:** Key random draws to stable unit or
  task identifiers (counter-based / per-unit seeded generators) rather than
  global mutable RNG order so changing batch size, thread count, or checkpoint
  resume preserves exact per-unit draws.
- **Pin nondeterministic accelerator kernels:** Document whether GPU atomics,
  cuDNN autotuning, or parallel reduction order introduce run-to-run jitter;
  distinguish intentional nondeterministic jitter from a behavioral regression
  by comparing against pre-refactor baseline variance on identical hardware.
