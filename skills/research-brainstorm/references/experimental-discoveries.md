# Measurement, intervention, and natural records

Use when progress may come from changing access to a phenomenon, the object of
study, or the available comparison. The source summaries describe demonstrated
operations; the questions below propose new uses. They are not laboratory protocols
or complete accounts of how the discoveries happened.

## PCR: amplify the target before reading it

**Source and changed relation:** Saiki and colleagues (1985) amplified a specific
beta-globin DNA segment before analyzing it. Target material became more abundant
through repeated copying, changing the relation between initial abundance and
detectability. This was more specific than amplifying an arbitrary instrument
signal. [Original paper, pp. 1350–1351, Fig. 1](https://www.mun.ca/biology/scarr/Saiki,_Mullis_et_al_1985_Science_230,1250.pdf).

**Generative question:** When a phenomenon is hard to observe, could the target
leave reproducible copies, accumulated marks, or a persistent trace before readout?
Which property must survive that transformation? A new question might concern
what can be detected at all, rather than a more accurate estimate from fixed data.

**Boundary:** Detection of an amplified target and faithful quantification of its
original abundance are different claims; specificity and amplification behavior
need support. Copies of one target are not independent samples of a population.

## GFP: make a biological process observable

**Source and changed relation:** Chalfie and colleagues (1994) expressed GFP in
bacteria and nematodes, demonstrating fluorescence outside its original organism.
Expression under a selected promoter made a cellular pattern visible in living
animals. The observation channel could be genetically associated with the process
under study. [Original paper, pp. 802–803, Figs. 1–3](https://bio.davidson.edu/molecular/restricted/02GFPwow/1994_Chalfie.pdf).

**Generative question:** Could a system expose a state or transition through a
reporter coupled to it? What questions become reachable when the unit is a cell,
location, or trajectory instead of a pooled endpoint? Instrumentation itself can
be a research contribution, with calibration and perturbation as scientific questions.

**Boundary:** A reporter measures its own response; relating it to the target
requires a model or calibration. Visibility does not establish causality or that
the reporting system leaves the process unchanged.

## Optogenetics: add a selective intervention channel

**Source and changed relation:** Boyden and colleagues (2005) used the light-gated
channel ChR2 to control neuronal spiking on a millisecond timescale. Genetic
expression and optical input connected a chosen population to a timed intervention.
[Original paper, abstract and Fig. 1](https://doi.org/10.1038/nn1525).

**Generative question:** What would become distinguishable if we could alter a
specified part at a specified time while observing a system-level response? Could
an enabling actuator change the scientific question from correlation to the role
of timing, interaction, or sufficiency? A selective readout and a selective actuator
open different branches even when they use related technology.

**Boundary:** An induced response establishes neither necessity nor the role of
the same activity in ordinary conditions. The intervention's selectivity and its
effects on the rest of the system belong in the causal argument.

## Magnetic stripes: read a process-written record

**Source and changed relation:** Vine and Matthews (1963) combined ocean-floor
spreading with magnetic reversals to model oceanic magnetic anomalies. Material
formation, outward motion, and retained magnetization turned temporal variation
into a spatial pattern. [Original paper, pp. 948–949, Figs. 3–4](https://courses.washington.edu/ess502/Vine_Matthews.pdf).

**Generative question:** Where does a process write its own history into spatial
structure, composition, wear, or layering? Can two mechanisms jointly predict a
pattern neither explains alone? Change the unit from an isolated measurement to
a spatial sequence or a record spanning formation and transport.

**Boundary:** A joint model's agreement with a pattern is not independent proof
of every component. Check alternative recording processes, preservation, and
independent constraints; the original paper itself distinguished schematic patterns
from detailed profile fits.

## Differential interferometry (LIGO): cancel common-mode noise by symmetry

**Source and changed relation:** Laser interferometric gravitational-wave detectors
compare optical path lengths along perpendicular arms so shared laser-frequency
fluctuations cancel at the antisymmetric port while quadrupolar strain adds
constructively, combined with multi-stage isolation and feedback control.
[Abbott et al., 2016](https://journals.aps.org/prl/abstract/10.1103/PhysRevLett.116.061102).

**Generative question:** When a target effect is orders of magnitude smaller than
background fluctuations, can we design a differential observable where the dominant
nuisance acts symmetrically on both arms while the signal acts antisymmetrically?
Instead of modeling background drift directly, subtract it in the measurement
geometry before readout.

**Boundary:** Common-mode rejection only cancels noise that enters both channels
with matched gain and phase. Asymmetric coupling, arm mismatch, or local perturbations
survive subtraction and must be characterized separately.

## Multiplexed barcoded perturbations (Perturb-seq): pool interventions and deconvolve at readout

**Source and changed relation:** Dixit et al. and Adamson et al. (2016) combined
pooled CRISPR perturbations with single-cell RNA sequencing, reading both the
guide identity barcode and the transcriptional state within each cell.
[Dixit et al., 2016](https://www.cell.com/cell/fulltext/S0092-8674(16)31610-5).

**Generative question:** When testing interventions one by one is prohibitively slow,
can each unit carry an identifiable tag of the perturbation it received so thousands
of causal experiments run in a single shared environment and separate at readout?
This also applies to computational or systems experiments where tagged configurations
share infrastructure.

**Boundary:** Pooled screening assumes units respond largely independently (or models
their interaction explicitly). Cross-unit signaling, shared resource competition,
or multiple perturbations entering the same unit can confound the deconvolved attribution.

For other routes, [Mendel](historical-discoveries.md#mendel-design-the-observable-before-fitting-the-explanation)
changes the experimental unit and observable; [Snow](historical-discoveries.md#snow-exploit-a-comparison-already-present-in-the-world)
uses a natural exposure contrast; [Pasteur](historical-discoveries.md#pasteur-unbundle-confounded-causes-through-physical-geometry)
unbundles confounded causes geometrically; [Sparse MRI](breakthrough-cases.md#sparse-mri-2007-design-acquisition-and-inference-together)
co-designs acquisition and reconstruction. Choose the missing operation, not the
most famous discovery.
