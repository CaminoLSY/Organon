# Comparing research results

Use the checks relevant to the design; do not turn every table into a full study.

## Define what is estimated

Identify the metric direction, unit, population, split, aggregation rule, and
independent sampling unit. Separate variation across training seeds from variation
across evaluation examples. Repeated episodes from one trained model estimate
conditional evaluation variability, not variation across independently trained models.

## Paired and hierarchical comparisons

- Pair by the actual shared seed, subject, split, or problem instance, not row order.
  Matching a label alone does not establish a useful paired design.
- Inspect per-pair differences as well as marginal means. Preserve pairing when
  constructing an interval or resampling.
- For nested observations, resample or model dependence at the level appropriate
  to the estimand; do not treat all episodes/patches/tokens as independent replicates.
- For very few independent units, show the observations and describe instability;
  thousands of bootstrap draws cannot create more independent experimental units.

## When two changes share a bottleneck

On an additive outcome scale, compare the effect of A with B present to the
effect of A with B absent, `(y11 - y01) - (y10 - y00)`. Align units, eligible
observations, budgets and pairing first. A ratio-scale question calls for a
different contrast. With a missing cell, show what the observed contrasts or
bounds imply. Quantify uncertainty at the independent unit when the records
support it. The contrast describes effect modification on the chosen scale.
Attributing it to a mechanism also depends on how the factors were varied.

## Calculate from two-by-two tables

Use the optional [calculator](../scripts/two_by_two.py) when arithmetic determines
the conclusion. It accepts counts or measured outcomes from a local table or
explicit cells, and uses only the Python standard library.

- For binary events on the **same units**, run
  `python scripts/two_by_two.py events --total 12 --a 7 --b 6`.
  If `x` is the overlap, the four cells are `x, a-x, b-x, n-a-b+x`.
  Their nonnegativity gives the attainable interval. Add `--either` for the
  count positive on at least one, or `--discordant` for the count positive on
  exactly one. Substitute the resulting overlap back into the four cells.
- For **outcomes** at two actual resource levels, run
  `python scripts/two_by_two.py effects --first 12 15 --second 18 22`.
  In each pair the baseline comes first. The method gains are 3 and 4. The
  overall change of 10 can be traced as 6 then 4, or 3 then 7. The difference
  between the method gains is the interaction on this scale. Use `?` for each
  unobserved cell. If the second level recorded only completion, pass
  `--second ? ?`. The first gain is still +3. The second gain and the
  interaction are `null`.

When the four outcomes come from a CSV or TSV, read the original rows directly:

```sh
python scripts/two_by_two.py effects-file results.tsv --level budget low high --method model base revised --outcome score --where split heldout
```

After the column name, `--level` takes the first and second conditions and
`--method` takes the baseline and changed arms. Each method contrast is changed
minus baseline. Use the file's actual labels. A second `--where` can select
another recorded field. The response names the source and ending line of each
selected record. A missing row and a row with a blank or `?` outcome both yield
`null`; the latter still has a line number. Duplicate cells require an explicit
selection or scientifically justified aggregation. A status or a value from a
different cohort supplies no numerical outcome for this comparison.

Align population, unit, metric and treatment before interpreting differences.
A table of event counts cannot establish unobserved histories through time.
Exact arithmetic settles these summaries; statistical uncertainty and a causal
interpretation depend on the study design.

## Missing results and selection

- Reconcile planned, attempted, completed, and included runs.
- Distinguish infrastructure failure from model failure and record both.
- Do not replace missing values with zero or silently remove failed seeds.
- A complete-pair comparison may be useful, but state which pairs are missing and
  that its population is conditional on completion.
- Reconstruct selection across seeds, checkpoints, researchers and windows. If
  several choices used feedback from the same evaluation units, rerunning the
  winner on those units can reproduce its observed score. Confirmation of
  performance on new units calls for an independent evaluation after freezing
  the choice, or an analysis valid for the actual selection procedure.
- A frozen comparison on genuinely untouched units supplies that confirmation
  at the measured scope. Distinguish the observed effect, its sampling
  uncertainty and a claim about the mechanism.
- Check tuning budgets, metric changes, multiplicity and exclusions.

## Quantities that are easily confused

For accuracy rising from 80% to 84%:
- absolute change: +4 percentage points;
- relative accuracy increase: 4/80 = 5%;
- relative error reduction: (20-16)/20 = 20%.

State the baseline and denominator. Aggregate unrounded values before rounding;
a mean of subgroup means need not equal the pooled mean.

## Resolve disagreement before collecting more results

Trace a disagreement through measurement definition, population/split, weighting,
and conditioning. Re-express both claims on a common estimand when the records
allow it; otherwise state the incompatible scopes. Opposite pooled and subgroup
patterns can reflect changing composition rather than a contradictory calculation.
If the relevant weights are missing, compute feasible bounds or identify the exact
missing aggregate instead of asserting a unique answer.

### Counting from partial records

Use these short calculations after establishing the unit and how the records
were made. In the middle calculation the rows form a partition, and the labels
on each row are observed memberships.

```python
def possible_members(required, undecided):
    return required, required + undecided


def observed_members(rows, target):
    return sum(count for labels, count in rows if target in labels)


def common_members(population, count_a, count_b):
    return max(0, count_a + count_b - population), min(count_a, count_b)
```

For the common count, the lower endpoint puts as many members as possible in
separate groups. At the upper endpoint the smaller group fits inside the larger.

For a partially labeled population, a group of weight w that can contribute
either zero or its full weight adds at most w to the upper endpoint. Add separate
extremes only when they can occur together. Margins, shared IDs, or a common
capacity can couple groups. Construct feasible assignments at both extremes,
or call the range an outer bound. Name the missing observation that would narrow
it. A larger sample of the same summaries can leave this ambiguity intact.

Compare rival explanations where they predict different existing observations. A
model fits one pattern only conditionally on its assumptions; fitting does not
make those assumptions observed. Once a local calculation resolves the apparent
contradiction, advance to the remaining scientific question rather than reopening
the settled arithmetic.

## From a result to a mechanism

Check three links: the intended configuration actually ran; its measurement captures
the stated quantity; the comparison separates the proposed mechanism from a rival.
Locate the broken link before recommending another experiment. A valid measurement
of lower loss can coexist with no evidence of the claimed capability.

For a negative result, inspect what effect sizes or mechanisms the design could
have detected. An interval spanning both negligible and important effects leaves
that distinction open. A successful manipulation with precise bounds can constrain
a claim; a failed manipulation tests the implementation more directly. Base this
classification on observed checks, not a convenient explanation for disappointment.

If an apparent improvement appears only after choosing a subgroup, checkpoint,
metric, or stopping time from the same outcomes, disclose that selection. Use
appropriate selection-aware inference or independent confirmation before treating
an exploratory pattern as confirmed. Preserve the observation even when its
mechanistic interpretation remains open.

## Minimal useful conclusion

State the observed difference, uncertainty at the appropriate unit, and the scope
supported by the design. Separate numerical improvement, practical importance, and
evidence for the proposed mechanism. A non-significant result alone establishes
neither equivalence nor absence of a meaningful effect.
