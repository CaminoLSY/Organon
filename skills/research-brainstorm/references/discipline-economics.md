# Economics: behavior, identification, and rules

Use when choices respond to information, incentives, prices, constraints, or
institutions. Keep individual response, joint outcomes, and the welfare objective
distinct.

| Move | Question |
| --- | --- |
| Equilibrium | Who adjusts after an intervention: prices, entry, exit, migration, competitors, or another market? |
| Policy change | Does an estimated relationship embed behavior that the proposed policy would change? |
| Revealed preference | What can choices reveal under their actual feasible set and information? |
| Identification strategy | Which assignment rule, cutoff, timing, or instrument supplies variation? What justifies IV, DiD, RD, or another design here? |
| Whose effect | Does the design identify compliers, units near a cutoff, treated cohorts, or the target population? |
| Hidden information | Could screening, signaling, or adverse selection explain a contract or missing transaction? |
| Mechanism design | Which allocation and payment rules implement an aim under private information and strategic response? |
| Comparative statics | Which parameter change gives rival models different sign or qualitative predictions? |
| Incidence | Who ultimately gains, loses, or bears the risk after adjustment? |
| Behavioral deviation | Does the anomaly arise from preferences, beliefs, attention, constraints, or measurement? |
| New measurement | What becomes observable, and how does the measurement process affect its interpretation? |
| Extrapolation | Which assumptions carry a counterfactual beyond the observed variation? |
| Scale | Does a pilot's effect change when other actors and markets respond? |
| Frictions | Could search, congestion, matching, or timing explain the outcome instead of changed preferences? |
| Bunching and kinks | Do choices cluster at a kink, notch, or threshold in a way that separates elasticity from adjustment frictions or manipulation? |
| Commitment and time consistency | Does an optimal plan today become suboptimal after others act, and what commitment device or reputation mechanism alters the equilibrium? |
| Spillovers and interference | Does treating one unit affect untreated units through prices, congestion, or information networks (violating no-interference assumptions)? |

## Worked bridge: the identification device changes the target

In the binary-treatment setting, an instrument may identify a local effect for
units whose treatment changes with it, rather than the population average.
The conclusion depends on assignment, exclusion, relevance, and monotonicity
conditions; inspect the precise formulation.
[Imbens–Angrist, local average treatment effects](https://www.nber.org/papers/t0118).

This opens different questions: characterize the responsive population; seek a
different source of variation; derive bounds for the desired population; or
develop a model that makes extrapolation explicit. A better numerical estimator
alone does not change which population is identified.

Instrument strength is another issue. Bound, Jaeger, and Baker distinguish
finite-sample bias from inconsistency caused by instrument–error dependence;
large datasets do not automatically remove these problems.
[Original article, abstract](https://doi.org/10.1080/01621459.1995.10476536).

## Deployment can change the distribution

Perdomo et al. distinguish a predictor's optimum on the distribution it induces
from a fixed point of retraining.
[Performative Prediction, sections 2.1–2.2](https://proceedings.mlr.press/v119/perdomo20a/perdomo20a.pdf).
The transferable question is which action changes whose subsequent behavior or
observations. Stability, predictive performance, and welfare are different aims.

In a wage-floor thought experiment, downward-sloping labor demand and employer
market power can motivate different employment responses; hours, prices, entry,
and turnover offer further margins. Specify the model and regime before treating
a sign as a discriminating prediction. An observed sign alone does not identify
the mechanism.

For transfer, identify actual choice rules and information access. Software
components can optimize an objective without possessing human preferences or
beliefs.
