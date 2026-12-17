# What the available records can establish

Find out what the available records can actually establish for the proposed use
before designing experiments or writing analysis code. Start with the release,
codebook, and relevant fields; for a broad check, sketch observation units and
coverage first and follow the live uncertainty.

- **Entity identity and joins:** Identify what one row represents and where
  entities repeat. For linked files, check key cardinality, duplicate keys, and
  unmatched units on each side—multiplication and loss can cancel in the row
  total. Use the metadata or schema version in force at the observation time.
- **Definitions, missingness, and bounds:** Interpret units, sentinels, silent
  missingness, censoring, and eligibility against the source definition. Count
  affected groups whenever the distinction changes a denominator or conclusion;
  a detection limit can still yield a valid bound when exact readings are absent.
- **Split validity and temporal leakage:** Test validation separation at the
  unit the claim must generalize to. For prospective prediction, verify when
  each input became observable (including timestamp/timezone and release-version
  drift) and explain what the supplied split actually measures if its scope
  differs.

For a CSV or TSV, use the optional [table probe](../scripts/table_probe.py) for exact
row counts, missing markers, key multiplicity, join size, or ISO time ranges.
For a join, pass `left.csv --key id --right right.csv`. A field-specific code
like `--column-missing score=-999` preserves valid keys with the same value.
To check reuse across tuning and confirmation, join on the unit the claim
generalizes to. Different row IDs can still point to the same subject or site.
Check when each list was first used for selection, even if the observed units differ.
The probe uses memory per distinct join key.
For larger-than-memory keys or other formats use the project's native reader.

Inspect raw inputs read-only through the project's configured paths using a
reader suited to the actual format. State exactly what was inspected, including
sampling or unreadable partitions. Keep shared source files intact and place
any requested derived artifacts in the owning project.

Answer the feasibility question with the decisive count, example, or bound, and
name the smallest missing measurement, key, or definition that would change the
answer.
