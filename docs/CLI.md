# Native CLI and MCP reference

`organon` (crate `organon-tools`, library `organon_core`) is a single pure-Rust binary built with `#![forbid(unsafe_code)]`. It is the execution core behind three surfaces — the **Tauri desktop app** ([desktop/README.md](../desktop/README.md)), the **loopback web console** (`organon ui`) and the **CLI / MCP stdio server** — all calling the same `organon_core` library.

Main-line Skill Hub and compiler docs:

- [HUB.md](HUB.md) — link topology, status codes, `plan`/`apply`/`undo` safety semantics and CLI examples.
- [EXPORTS.md](EXPORTS.md) — export formats, capability-loss confirmation gate and official platform import rules.
- [API_CONTRACT.md](API_CONTRACT.md) — JSON routes shared by HTTP and Tauri IPC (`organon_core::api::dispatch`).

The root [README](../README.md) embeds the Skill Hub architecture diagram ([assets/organon-skills-hub.svg](../assets/organon-skills-hub.svg)). The diagram below shows the sandbox and receipt model shared by the context, statistics and runtime tools (sections [eval-stats](#eval-stats) onward).

![Organon architecture](../assets/organon-infra-architecture.svg)

## Build and install

```bash
cargo build --release --manifest-path rust/Cargo.toml
./rust/target/release/organon --version
```

Prebuilt archives from [GitHub Releases](https://github.com/CaminoLSY/Organon-Agents/releases) contain the `organon` binary (`organon.exe` on Windows), `LICENSE`, `README-BINARY.txt` and `ORGANON_PACKAGE.json`. Verify an archive against its `.sha256` sidecar or the consolidated `SHA256SUMS.txt` before running it. The root [README](../README.md) lists the release targets.

## Global options

| Option | Applies to | Meaning |
|---|---|---|
| `--json` | every command | Accepted for scripting symmetry; output is always JSON. |
| `--out <PATH>` | every command except `mcp` and `runtime session` | Write the JSON envelope atomically to `PATH` instead of stdout. |
| `--force` | with `--out` | Allow replacing an existing file. Without it an existing destination is refused. |

Exit codes: `0` on success (including `--help`, `--version` and a clean `runtime session` EOF or stop command); `2` for usage or tool errors, printed to stderr as `error: <code>: <message>`; `1` is reserved for MCP and `runtime session` stdio transport I/O failure. `runtime-verify` reports integrity failures as exit `2` with a structured code (`trace_tampered`, `trace_invalid`, `replay_mismatch`) and empty stdout.

### Atomic output

`--out` writes to a sibling temporary file, calls `flush` and `sync_all`, then publishes it:

- without `--force`, publication uses an atomic no-clobber hard link, so an existing destination fails with `output_exists` and is never truncated;
- with `--force`, the temporary file is renamed over the destination. On Windows `rename` cannot replace an existing file, so the destination is removed immediately before the rename (a brief non-atomic window).

Temporary files are removed on every failure path. Output JSON is pretty-printed on the CLI for readability; receipts are always computed over compact canonical JSON, so whitespace never affects a hash.

## Input conventions

Every computational subcommand accepts either flags or `--input-json <JSON_OR_PATH>`: a value starting with `{` or `[` is parsed as inline JSON, anything else is read as a file path. Flags and `--input-json` cannot be mixed. The MCP server exposes the same arguments as structured JSON.

Skill Hub and export commands (`hub`, `export`, `publish-github`) print plain JSON result objects (`plan` includes `plan_id`, `apply` includes `txn_id` and `receipt_sha256`). Computational tools below print the SHA-256 receipt envelope described in [Receipts](#receipts):

Tool names used in envelopes:

| Tool name | CLI entry | MCP tool |
|---|---|---|
| `eval-stats.reliability` | `organon eval-stats reliability` | `organon_eval_stats` (`mode: "reliability"`) |
| `eval-stats.judge-calibration` | `organon eval-stats judge-calibration` | `organon_eval_stats` (`mode: "judge-calibration"`) |
| `eval-stats.multiplicity` | `organon eval-stats multiplicity` | `organon_eval_stats` (`mode: "multiplicity"`) |
| `eval-stats.evalue-combine` | `organon eval-stats evalue-combine` | `organon_eval_stats` (`mode: "evalue-combine"`) |
| `two-by-two.event-counts` | `organon two-by-two event-counts` | `organon_two_by_two` (`mode: "event-counts"`) |
| `two-by-two.crossed-effects` | `organon two-by-two crossed-effects` | `organon_two_by_two` (`mode: "crossed-effects"`) |
| `table-probe` | `organon table-probe` | `organon_table_probe` |
| `skill-audit` | `organon skill-audit` | `organon_skill_audit` |
| `context-pack` | `organon context-pack` | `organon_context_pack` |
| `handoff-create` | `organon handoff-create` | `organon_handoff_create` |
| `resume` | `organon resume` | `organon_resume` |

## hub

Cross-harness skill library inspection, previewed switching and rollback. See [HUB.md](HUB.md) for full semantics and status codes.

Common flags:

| Flag | Meaning |
|---|---|
| `--library DIR` | Canonical skill library root (subfolders with `SKILL.md`). Default: current directory. |
| `--workspace DIR` | Where `.organon/` state (`targets.json`, `collections.json`, `transactions/`, `backups/`) is stored. |
| `--allow-dir DIR` | Extra root that `apply` is allowed to write inside (repeatable; user home is included for `ui`). |

Subcommands:

```bash
# Print discovered harness skill directories under a home directory (read-only).
organon hub discover --home <HOME_DIR>

# Print the full matrix JSON across library skills and configured target harnesses.
organon hub matrix --library ./examples --target-dirs ./t1 --target-dirs ./t2

# Compute a snapshot-pinned switch plan on an ad-hoc target directory (target id = folder slug `t1`).
organon hub plan --library ./examples --target t1 --skills code-review,pytest-runner \
  --target-dirs ./t1

# Apply a previously previewed plan; refuses with `stale_plan` if target state changed.
organon hub apply --library ./examples --target t1 --skills code-review,pytest-runner \
  --expected-plan-id <64-hex-plan-id> --allow-dir ./t1 --target-dirs ./t1

# Or use a saved target id from `.organon/targets.json` (e.g. `claude` from `organon hub discover` / `organon ui`).
organon hub plan --library ./examples --workspace . --target claude --skills code-review,pytest-runner

# Roll back a transaction without overwriting files modified after apply.
organon hub undo --txn <TXN_ID> --library ./examples --allow-dir ./t1

# List recent transactions and live rollback status.
organon hub history --library ./examples
```

Selection semantics:

- `--target ID` (or `--target-dirs PATH` for ad-hoc CLI targets) plus `--skills a,b` selects the desired **library** skills on that target; library skills omitted from `--skills` are turned off (`remove`).
- Skills installed on a target but **not** in the library (`not_in_library`) are never removed by `--skills` alone; pass them explicitly via `--remove-skills` or `--prune-managed` (which only prunes names recorded in that target's `.organon-managed.json`).
- When `--skills` is omitted and only `--remove-skills` is given, `plan` runs in **incremental toggle mode**: only named skills appear in `actions` (no unrelated `unchanged` rows, and unrelated locally-drifted skills are never overwritten). Over JSON (`/api/plan`), explicit `add_skills` and `update_skills` arrays support pure incremental turn-on (`add_skills` never overwrites already-mounted skills) and explicit version refresh (`update_skills`) separately from full-set `skills` sync — see [API_CONTRACT.md](API_CONTRACT.md).
- `link-mode` (`copy`, `link` or `auto`; CLI flag `--link-mode` defaults to `copy`, UI staging bar defaults to `auto`): `copy` places real copies; `link` links to the library folder where permitted (on Windows symlink-privilege denial falls back to copy with a warning in `applied.warnings`); `auto` **keeps existing link/copy types unchanged for skills whose content already matches** (so toggling one cell never relinks other skills) and links new skills on Unix / copies on Windows. Explicit `copy`/`link` re-link or convert existing entries when their type differs, with an `Existing link will be unlinked (source left untouched)` warning.
- Multi-target previews (`changes` array in JSON `plan` requests, or staged toggles in the UI) apply atomically after one global `plan_id` check.

Safety invariants:

- **Link-only unlink**: entries that are symlinks or Windows junctions are unlinked as links; Organon never deletes through a link into a shared source folder.
- **Move-to-backup, not delete**: removing or replacing a real skill directory moves it into `.organon/backups/<txn_id>/` rather than deleting it; `undo` moves backups back.
- **Optimistic concurrency**: `apply` re-runs `plan` on current disk state and requires `plan_id == expected_plan_id` (mismatch returns error code `stale_plan` and writes nothing).
- **Rollback respects external edits**: `undo` compares each entry's current fingerprint to the recorded post-apply fingerprint and skips (reporting in `skipped_external_changes`) anything modified since apply.
- **Write sandbox**: `apply` requires every affected target's canonical `skills_dir` inside `allowed_roots` (`sandbox_violation` otherwise). Read-only `matrix`, `plan` and `history` never write target directories.

## export

Compile selected library skills into cloud/upload artifacts. See [EXPORTS.md](EXPORTS.md) for schemas and official platform links.

```bash
# One ZIP per skill (top-level folder equals SKILL.md `name`); for Claude.ai / ChatGPT skill upload.
organon export --format skill_zip --skills sample-alpha,sample-beta --out-dir ./out

# One Claude-compatible plugin ZIP (.claude-plugin/plugin.json + skills/<name>/ + README + LICENSE).
organon export --format plugin_zip --plugin-name research-bundle --skills sample-alpha,sample-beta --out-dir ./out

# GitHub marketplace folder: `claude` (.claude-plugin) works for both Claude and OpenAI Workspace import;
# `codex` emits native .agents/plugins/marketplace.json + .codex-plugin/plugin.json.
organon export --format marketplace --marketplace-format claude --plugin-name research-bundle \
  --skills sample-alpha,sample-beta --out-dir ./out

# Chat-only Markdown instruction pack with explicit omitted/truncated accounting.
organon export --format markdown --skills sample-alpha,sample-beta --budget-bytes 65536 --out-dir ./out
```

Key flags:

| Flag | Meaning |
|---|---|
| `--format` | `skill_zip`, `plugin_zip`, `marketplace` or `markdown`. |
| `--skills a,b` / `--collection NAME` | Skills to include (explicit list or a saved collection from `.organon/collections.json`). |
| `--plugin-name NAME` | Kebab-case plugin / bundle name (`plugin_zip`, `marketplace`, `markdown`). |
| `--marketplace-format` | `claude` (default, cross-compatible with Claude and OpenAI marketplace import) or `codex`. |
| `--out-dir DIR` | Output directory (relative paths resolved against current working directory on CLI, then canonicalized and required inside allowed roots; when omitted defaults to `<workspace>/.organon/exports/...`). If target directory is outside workspace/library/home pass `--allow-dir` |
| `--allow-partial` | Acknowledge capability degradations and write the bundle anyway. Without it, non-empty degradations return `{"needs_confirmation": true, ...}` and write **nothing**. |
| `--open-import-page` | Open the official import page (`https://claude.ai/plugins` or `https://chatgpt.com/plugins`, fixed constant URLs only) after a successful export. |

## publish-github

Export a marketplace tree into a local git repository and optionally commit or push. Pushing is **opt-in** (`--push` required; never implied).

```bash
organon publish-github --repo-dir ./my-marketplace-repo --plugin-name research-bundle \
  --skills sample-alpha,sample-beta --marketplace-format claude --push
```

- `--repo-dir` must be the **top-level directory** of its own existing git work tree (`git rev-parse --show-toplevel` equals `repo_dir`) inside allowed roots — this prevents accidentally staging or committing into an enclosing parent repository. A non-empty `git status --porcelain` is refused unless `--allow-dirty` is set.
- Runs `git add -- <exact written relative paths>` (never `git add -A`), then `git commit` unless `--no-commit` is passed; reports `nothing_to_commit` when staged diff is empty.
- Every git subprocess sets `GIT_TERMINAL_PROMPT=0` so git never blocks on an interactive credential prompt.
- `git push` runs only when `--push` is explicitly given, using your local git credential helper (Organon never reads or stores tokens).

## ui

Run the local web console (same React UI and `api::dispatch` routes as the desktop app). It opens on the calm `技能库` list view by default with `⊞` switching to the professional matrix; visual tokens and design principles are documented in [DESIGN.md](DESIGN.md):

```bash
organon ui --library ./examples --workspace . --port 0
```

Flags:

| Flag | Meaning |
|---|---|
| `--port N` | Loopback port (`0` picks a free port; default `0`). |
| `--token HEX` | Explicit session token (default: 32 random bytes from OS CSPRNG, 64 lowercase hex chars). |
| `--no-open` | Do not open a browser window automatically (useful for tests and headless runs). |
| `--library DIR` / `--workspace DIR` | Library root and `.organon/` workspace root. |
| `--allow-dir DIR` | Additional write-allowed root for `apply` / `save_target` / `export` (repeatable). |

Server security (loopback only, bound to `127.0.0.1`):

- Prints `ORGANON_UI_URL=http://127.0.0.1:<port>/?token=<token>` to stderr once listening. The frontend stores the token in `sessionStorage` and strips `token` from the URL bar via `history.replaceState`.
- All `/api/*` requests require header `X-Organon-Token` matching the session token (constant-time comparison).
- Every request (static and API) checks the `Host` header starts with `127.0.0.1` or `localhost` (DNS-rebinding defense) and returns `403` otherwise.
- Security headers on all responses: `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'`, `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Cache-Control: no-store`.
- POST bodies capped at 8 MiB; socket read/write timeouts 10s. Static assets (`/`, `/app.js`, `/app.css`) are embedded at compile time (`rust/build.rs` embeds `desktop/dist` when built via `npm run build` in `desktop/`).

## eval-stats

Mirrors `tests/oracle/eval_stats.py`. Combinatorial counts are exact `BigRational` values serialized like Python `Fraction` strings (`"3/5"`, `"2"` for integers) alongside binary64 display values. Floating-point steps follow the reference operation order, including the CPython 3.14 AS241 normal quantile.

### eval-stats reliability

```bash
organon eval-stats reliability --n 10 --k 6 --c 1 --alpha 0.05
```

| Flag | Meaning |
|---|---|
| `--n N` (alias `--trials`) | Number of trials, at least 1. |
| `--k K` | Sample size drawn without replacement, `1 <= k <= n`. |
| `--c C` (alias `--successes`) | Successes, `0 <= c <= n`. |
| `--alpha A` | Two-sided level strictly between 0 and 1, default `0.05`. |

Output `result` keys: `trials`, `successes`, `k`, `alpha`, `single_trial_rate` (`exact`, `float`, `wilson_ci`), `pass_at_k_unbiased` (`exact`, `float`), `pass_pow_k_iid`, `all_k_without_replacement` (`exact`, `float`).

- Unbiased pass@k: `1 - C(n - c, k) / C(n, k)` in exact rationals.
- Plug-in pass^k: `(c / n) ** k` in binary64 (reference `pass_pow_k_iid`).
- All-k without replacement: `C(c, k) / C(n, k)` in exact rationals, `0` when `c < k`.
- Wilson score interval uses the two-sided normal critical value from AS241.
- Exact binomial coefficients are limited to 10,000 factors; larger `n`/`k` return `invalid_input`.

JSON input accepts `{n, k, c, alpha?}` or the aliases `trials`/`successes`, or a batch:

```bash
organon eval-stats reliability --input-json '{"cases":[{"n":10,"k":1,"c":6},{"n":10,"k":3,"c":6,"alpha":0.1}]}'
```

Batch output is `{"count": N, "results": [ ... ]}` where each element is a reliability result.

### eval-stats judge-calibration

```bash
organon eval-stats judge-calibration --flagged 50 --total 100 --tp 40 --fn 10 --tn 40 --fp 10 --alpha 0.05
```

Implements Rogan-Gladen bias correction with a delta-method CI. `result` keys: `eval_sample`, `calibration_slice` (`tp`, `fn`, `tn`, `fp`, `sensitivity_q1`, `specificity_q0`, `youden_j`), `corrected_positive_rate` (`raw`, `clamped`, `out_of_bounds_warning`, `delta_method_se`, `alpha`, `ci_raw`, `ci_clamped`, `warnings`, `assumptions`). Equal sensitivity and false-positive rate, inverted judges and negative counts are rejected.

### eval-stats multiplicity

```bash
organon eval-stats multiplicity --pvalues 0.01,0.04,0.03 --alpha 0.05
```

`--pvalues` accepts comma- or space-separated finite values in `[0, 1]`. Output: `m`, `alpha`, `holm_rejected_count`, `bh_rejected_count`, and `results` items `{index, p_raw, p_holm_fwer, reject_holm, q_bh_fdr, reject_bh}` in input order. Holm-Bonferroni is step-down with running maxima; Benjamini-Hochberg is step-up with running minima; ties keep input order (stable sort); rejection is `adjusted <= alpha`.

### eval-stats evalue-combine

```bash
organon eval-stats evalue-combine --evalues 2.0,10.0 --alpha 0.05
```

E-values and `alpha` are parsed as exact decimals (scientific notation allowed, decimal exponent limited to ±10000). Decisions compare exact rationals against `1 / alpha`: `product >= threshold` for `sequential_or_independent_product`, `average >= threshold` for `arbitrary_dependence_average`.

Output keys: `count`, `alpha`, `rejection_threshold`, `precision`, `sequential_or_independent_product` (`e_product`, `anytime_p`, `reject`, `validity_condition`), `arbitrary_dependence_average` (`e_average`, `fixed_sample_p`, `reject`, `validity_condition`).

Displayed numbers use 34 significant digits (round-half-even): a JSON float is emitted only when its shortest round-trip decimal equals that 34-digit value, otherwise the 34-digit decimal is emitted as a string (for example `"1.000000000000000000000000000000000E+400"` or `"0.1666666666666666666666666666666667"`). `anytime_p` and `fixed_sample_p` are `1.0` when the product or average is at most 1.

## two-by-two

Mirrors `tests/oracle/two_by_two.py` with no floating point.

### two-by-two event-counts

```bash
organon two-by-two event-counts --total 100 --a 40 --b 30 --either 55
```

All counts describe the same units and must lie between 0 and `total`. Marginal overlap bounds are `low = max(0, a + b - total)`, `high = min(a, b)`. Optional `either` fixes `both = a + b - either`; optional `discordant` fixes `both = (a + b - discordant) / 2` and requires an even numerator. Contradictory readings, non-integer overlaps and out-of-range counts return `invalid_input`.

Output: `both_range: [low, high]` and `attaining_tables` with one witness `{both, a_only, b_only, neither}` per distinct bound endpoint.

### two-by-two crossed-effects

```bash
organon two-by-two crossed-effects --first "1/2,3/4" --second "1/2,1"
organon two-by-two crossed-effects --input-json '{"first":["1/2","3/4"],"second":["1/2",null]}'
```

Each factor takes two cells `[baseline, changed]` as a fraction (`p/q`), decimal/scientific literal, JSON number, `null`, or the CLI tokens `?`, `null`, `none`. Missing cells propagate as `null`. Output `result` keys: `changed_minus_baseline_at_fixed_level` (`first`, `second`), `second_minus_first_within_arm` (`baseline`, `changed`), `changed_second_minus_baseline_first`, `additive_interaction`. Integer results serialize as JSON numbers; non-integers as `"p/q"` strings, matching the reference `exact_json` convention. All four missing cells is an error.

## table-probe

```bash
organon table-probe --left data/left.csv --left-key id --right data/right.csv --right-key id --root .
```

| Flag | Meaning |
|---|---|
| `--left PATH` | Left table path relative to `--root` (or absolute inside the root). |
| `--left-key COL[,COL]` (alias `--key`) | Left key columns; repeat the flag or comma-separate for composite keys. |
| `--right PATH` | Optional right table. |
| `--right-key COL[,COL]` | Right key columns; defaults to the left key and must have equal length. |
| `--missing VALUE` | Exact cell value treated as missing in both tables (repeatable). Empty cells always count as missing. |
| `--column-missing COL=VALUE` | Left-side column-specific missing marker (repeatable). |
| `--right-column-missing COL=VALUE` | Right-side column-specific marker (repeatable). |
| `--time COLUMN` | Left ISO time column to range-check. |
| `--delimiter comma\|tab` | Override delimiter inference (default: tab for `.tsv`/`.tab`, comma otherwise). |
| `--root DIR` | Sandbox root (default: current directory). |
| `--max-bytes BYTES` | Per-file byte cap (default `268435456`, 256 MiB). |
| `--input-json JSON_OR_PATH` | JSON object with the same fields (snake_case, plus optional `max_bytes`). |

The engine streams records with the `csv` crate and keeps only per-key multiplicities, so memory is `O(distinct complete keys)` rather than `O(rows)`. A UTF-8 BOM is stripped from the first header cell. Inputs must be UTF-8.

Output `result` contains `left` and, when `--right` is given, `right` and `join`:

- table object: `rows`, `missing_by_column_and_marker` (observed markers only, per column), optional `key` (`columns`, `incomplete_rows`, `distinct_complete_keys`, `repeated_keys`, `excess_rows_over_one_per_present_key`), optional `time` (`column`, `invalid_nonmissing`, `iso_ranges` with separate `naive` and UTC `utc` ranges).
- join object: `policy`, `matched_left_rows`, `unmatched_left_rows`, `unmatched_right_rows`, `distinct_many_to_many_keys`, `inner_join_rows`, `left_join_rows`, `inner_rows_per_left_row` (`null` when the left table has no rows), `extra_matches_over_matched_left_rows`.

Supported time literals are the practical ISO 8601 subset: `YYYY-MM-DD`, optionally followed by `T`, `t` or a space and `HH:MM[:SS[.fraction]]`, optionally followed by `Z`/`z` or `±HH:MM[:SS]`. Offset-aware values are converted to UTC; naive values stay separate. Other formats count as `invalid_nonmissing`. Python's `fromisoformat` accepts a wider grammar; use the subset above for exact parity.

## skill-audit

```bash
organon skill-audit --dir research-analyze --root skills
```

Mechanically audits one skill directory inside the sandbox root. Output `result`: `skill_dir_name`, `ok`, `skill_tree_sha256`, `checks`, `findings`.

Checks (all must be `true` for `ok`):

| Check | Rule |
|---|---|
| `skill_md_present` | `SKILL.md` is a regular file at the skill root. |
| `frontmatter_present` | First line is `---` and a later line is exactly `---`. |
| `name_format_valid` | Frontmatter `name` is kebab-case: ASCII `a-z`, `0-9` and single hyphens, starts and ends with a lowercase letter or digit, no `--`. |
| `name_matches_directory` | Frontmatter `name` equals the skill folder name. |
| `description_present` | Frontmatter `description` exists and is non-empty after stripping quotes. |
| `license_present` | `LICENSE` is a regular file at the skill root. |
| `top_level_entries_allowed` | Top-level entries are limited to `SKILL.md`, `LICENSE`, `references/`, `scripts/`, `assets/`. |
| `links_resolved` | Every local Markdown link/image in `SKILL.md` resolves inside the skill directory. |
| `no_symlink_entries` | No symbolic links exist inside the skill tree (links are reported and never followed). |

Findings are objects `{code, line, detail}` with 1-based line numbers where applicable, sorted by line then code. Any finding makes `ok` false. Codes: `skill_md_missing`, `skill_md_unreadable`, `invalid_utf8`, `frontmatter_missing`, `frontmatter_unterminated`, `name_missing`, `invalid_name`, `name_mismatch`, `description_missing`, `license_missing`, `unexpected_entry`, `publish_boundary_evals`, `symlink_entry`, `broken_link`, `link_escapes`, `link_not_portable`.

Notes:

- `evals/` is reported with the distinct `publish_boundary_evals` code because evaluation fixtures are outside the publish boundary; `__pycache__` and any other unexpected top-level entry are reported as `unexpected_entry`.
- Frontmatter parsing is deliberately minimal: top-level `key: value` lines; single or double quotes are stripped; indented continuation lines and `#` comment lines are ignored.
- Link scanning ignores fenced code blocks (backtick or tilde fences), inline code spans, URL schemes (`http:`, `https:`, `mailto:` and similar) and pure `#anchors`. Local targets are percent-decoded, stripped of `#fragment`, resolved against the canonical skill directory, and must stay inside it. Links containing backslashes or drive paths are rejected as non-portable.
- `skill_tree_sha256` is content-addressed and path-independent: SHA-256 over the concatenation of `"{file_sha256}  {relative_posix_path}\n"` lines for every regular file under the skill directory, sorted by relative POSIX path. Absolute paths never appear in results, findings or receipts.

## context-pack

```bash
organon context-pack --files README.md,docs/CLI.md --files rust/Cargo.toml --budget-bytes 4096 --root .
```

| Flag | Meaning |
|---|---|
| `--files PATH[,PATH]` | Candidate files relative to `--root`; repeat the flag or comma-separate. Deduplicated by normalized relative POSIX path and processed in sorted path order. |
| `--budget-bytes N` | Content byte budget in `1..=16777216` (default `65536`). Bounds included content bytes only. |
| `--root DIR` | Sandbox root (default: current directory). |
| `--input-json JSON_OR_PATH` | `{"files": [...], "budget_bytes": N}`; cannot be mixed with `--files` / `--budget-bytes`. |

Input and sandbox rules:

- Candidate count is capped at `512`; larger lists return `limit_exceeded`. Each candidate is read only if its raw size is at most `4 MiB` (`limit_exceeded` otherwise).
- Paths must be relative: leading `/` or `\`, Windows drive prefixes (`C:...`, rejected on every OS), NUL bytes and lexical `..` escapes return `sandbox_violation`. The target is canonicalized and must stay inside the canonical `--root`; symlink/junction escapes return `sandbox_violation`, missing targets `not_found`, and directories or other non-regular files `invalid_input`.
- Each resolved target is normalized to its canonical relative POSIX path (`sub/../a.txt` becomes `a.txt`, a symlink inside the root resolves to its target path). Duplicates collapse to one candidate.
- `budget_bytes` bounds `content_bytes_used`, the sum of `included_bytes` over included entries. JSON keys, metadata, receipt fields and `unpacked` entries are not charged to the budget; `serialized_packet_bytes` reports the actual size of the canonical packet described below.

Packing is deterministic in sorted path order:

| Status | Where it appears | Meaning |
|---|---|---|
| `full` | `files` | Entire valid UTF-8 text fits the remaining budget. |
| `truncated` | `files` | Prefix fits the remaining budget, cut at the largest UTF-8 character boundary `<= remaining`. Never splits a code point. |
| `omitted_budget` | `unpacked` | Remaining budget is `0`, or smaller than the first character; no content is included. |
| `skipped_non_utf8` | `unpacked` | Raw bytes are not valid UTF-8; content is never included or echoed, but `full_bytes` and `full_sha256` are reported. |

Output `result`:

- `schema`: `"organon.context.v1"`.
- `budget_bytes`, `content_bytes_used` (equals the sum of `included_bytes` in `files`), `content_bytes_full_candidates` (sum of `full_bytes` over valid UTF-8 candidates: `full` + `truncated` + `omitted_budget`).
- `counts`: `full`, `truncated`, `omitted_budget`, `skipped_non_utf8`.
- `files`: included entries in sorted path order with `path` (relative POSIX), `status`, `full_bytes`, `included_bytes`, `full_sha256` (SHA-256 of the entire raw file), `included_sha256` (SHA-256 of the included content bytes) and `content` (exact included text).
- `unpacked`: every candidate not in `files` with `path`, `status` (`omitted_budget` or `skipped_non_utf8`), `full_bytes` and `full_sha256`. Every deduplicated candidate appears in exactly one of `files` or `unpacked`.
- `packet_id` and `serialized_packet_bytes`:

```text
core               = result without packet_id and serialized_packet_bytes
packet_id          = SHA-256(canonical_json(core))
serialized_packet_bytes = UTF-8 byte length of canonical_json(core)
```

`packet_id` is non-circular (it never hashes itself). `serialized_packet_bytes` measures the canonical packet JSON, not the surrounding receipt envelope; `receipt.result_sha256` is a different digest because it also includes `tool`, `engine`, `version` and the `packet_id` field. Canonical `input` for the receipt is `{"budget_bytes", "files": [{"path", "sha256", "size_bytes"}, ...]}` over deduplicated candidates in sorted path order.

## handoff-create

```bash
organon handoff-create --goal "Ship v0.1" --finding "tests pass=ci.log" \
  --next-action "Run the benchmark" --artifact docs/CLI.md --root .
organon handoff-create --root . --input-json '{"goal":"Ship v0.1","verified_findings":[{"claim":"tests pass","evidence":"ci.log"}],"next_actions":["Run the benchmark"]}'
```

A handoff separates verified findings (each with an evidence pointer) from open questions, records next actions and pins workspace artifacts by SHA-256. Flags and `--input-json` cannot be mixed; `--parent` / `--parent-id` are the only parent sources in flag mode.

| Flag | Meaning |
|---|---|
| `--goal TEXT` | Required in flag mode. Trimmed, non-blank, at most `4000` characters. |
| `--constraint TEXT` | Repeatable. Constraints bounding the work. |
| `--finding CLAIM=EVIDENCE` | Repeatable. Split at the first `=`; use `--input-json` for claims or evidence containing `=`. Both parts are trimmed and must be non-blank. |
| `--open-question TEXT` | Repeatable. |
| `--next-action TEXT` | Repeatable (zero actions is valid). |
| `--artifact PATH[,PATH]` | Repeatable or comma-separated paths relative to `--root`; pinned as described below. |
| `--parent PATH` | Handoff JSON file inside `--root` (relative, or absolute inside the root; canonicalized, max `8 MiB`). Its `handoff_id` digest is verified and linked as `parent_handoff_id`. |
| `--parent-id HEX` | Explicit parent `handoff_id` (64 lowercase hex), alternative to `--parent`. |
| `--root DIR` | Sandbox root (default: current directory). |
| `--input-json JSON_OR_PATH` | Object with the snake_case fields `goal`, `constraints`, `verified_findings`, `open_questions`, `next_actions`, `artifacts`, `parent_handoff_id`, plus optional `parent` (a path inside `--root`, verified like `--parent`). |

Validation and limits: every string is trimmed and must be non-blank (`goal` and every item at most `4000` characters); each list is capped at `200` items; `verified_findings` entries must be objects with exactly `claim` and `evidence` strings; `constraints`, `open_questions`, `next_actions` and `artifacts` default to `[]`; `parent_handoff_id` is `null` or 64 lowercase hex. Unknown arguments return `invalid_input`. Artifacts go through the relative-path sandbox gate (absolute paths, drive prefixes, `..` escapes and symlink/junction escapes return `sandbox_violation`; missing files `not_found`; non-regular files `invalid_input`), are capped at `64 MiB` each and streamed into SHA-256, are sorted by relative POSIX path, and duplicate normalized paths are rejected.

Core object and digest:

```json
{
  "schema": "organon.handoff.v1",
  "goal": "...",
  "constraints": ["..."],
  "verified_findings": [{"claim": "...", "evidence": "..."}],
  "open_questions": ["..."],
  "next_actions": ["..."],
  "artifacts": [{"path": "relative/posix", "sha256": "<64 hex>", "size_bytes": 0}],
  "parent_handoff_id": null
}
```

```text
handoff_id = SHA-256(canonical_json(core))
```

`result` contains all core fields plus `handoff_id` and `markdown`, a concise briefing for pasting into another agent: `# Handoff: <goal>`, sections `Verified findings` (`- <claim> — evidence: <evidence>`), `Open questions`, `Next actions`, `Constraints`, `Pinned artifacts (SHA-256)` (a table with relative path, byte size and full 64-hex digest) and a footer `handoff_id: <full hex>`. `handoff_id` and `markdown` are outside `core`, so the Markdown presentation can be reformatted without changing the digest; any change to the core fields changes `handoff_id`. Canonical `input` for the receipt is `core`.

## resume

```bash
organon resume --handoff handoff.json --root .
organon resume --input-json handoff-envelope.json --root .
```

| Flag | Meaning |
|---|---|
| `--handoff PATH` | Handoff JSON file resolved through the `--root` sandbox (relative, or absolute inside the canonical root; escapes return `sandbox_violation`, max `8 MiB`). |
| `--input-json JSON_OR_PATH` | Inline JSON (`{...}`) or a file path read as explicit CLI user input (not sandboxed). |
| `--root DIR` | Sandbox root against which pinned artifacts are checked (default: current directory). |

The document may be the raw handoff result (core + `handoff_id`, with or without `markdown`) or a full `{result: {...}}` envelope. Both the CLI and MCP accept both shapes with identical receipts.

Verification steps, in order:

1. Shape: `handoff_id` must be present and 64 lowercase hex.
2. Tamper check: the core is every field except `handoff_id` and `markdown`. Recompute `SHA-256(canonical_json(core))`; if it differs from `handoff_id`, return `handoff_tampered` (MCP `isError: true`, CLI exit `2` with `error: handoff_tampered: ...`). A tampered handoff never resumes cleanly.
3. Schema check (only after the digest matches): `schema == "organon.handoff.v1"`, all core fields present, no unknown fields, field types and limits as for `handoff-create`, each artifact having exactly `path`, `sha256` (`64` lowercase hex) and `size_bytes`. Stored artifact paths must be relative POSIX paths without backslashes, NUL bytes, drive prefixes or a leading `/`.
4. Artifact drift check under the canonical `--root`: each pinned artifact is resolved relative to the root without following anything outside it and stream-hashed:
   - `unchanged` — regular file whose current SHA-256 equals the pinned digest;
   - `changed` — regular file with a different digest (`path`, `pinned_sha256`, `current_sha256`);
   - `missing` — path does not exist;
   - `blocked` — never read: lexical `..` escapes and symlinks/junctions resolving outside the root (`sandbox_escape`), non-regular files (`not_regular_file`) or unreadable paths (`unreadable`).

`result`:

```json
{
  "schema": "organon.resume.v1",
  "handoff_id": "<64 hex>",
  "status": "clean",
  "counts": {"pinned": 2, "unchanged": 2, "changed": 0, "missing": 0, "blocked": 0},
  "changed": [{"path": "sub/b.txt", "pinned_sha256": "<hex>", "current_sha256": "<hex>"}],
  "missing": ["a.txt"],
  "blocked": [{"path": "../outside.txt", "reason": "sandbox_escape"}],
  "goal": "<goal from the handoff>",
  "next_actions": ["..."],
  "guidance": "..."
}
```

`status` is `"clean"` only when `changed`, `missing` and `blocked` are all empty; otherwise `"drifted"`. `guidance` is fixed for each status:

- `clean`: `All pinned artifacts match handoff digests. Verified findings and open questions can be resumed as recorded.`
- `drifted`: `One or more pinned artifacts changed, are missing, or were blocked. Re-verify affected evidence and revise dependent claims and next actions before continuing.`

Canonical `input` for the receipt is the verified core plus `handoff_id`. `resume` reports file drift; it does not re-judge the truth of claims — claims stay anchored to their recorded evidence pointers.

## Local agent runtime

`organon runtime run` and `organon runtime session` let an external agent loop propose calls to Organon's built-in tools step by step while a deterministic capability policy, step and per-tool budgets, and a canonical `--root` sandbox gate every step. The runtime executes only the seven built-in pure-Rust tools in-process through the same dispatch function as the CLI and MCP server: it never spawns a shell, never opens a network connection and needs no API keys. That is deliberate — a runtime that shells out or calls remote models inherits ambient OS permissions, whereas keeping execution inside the pure-safe tool layer makes the allowlist, sandbox root, denial semantics and reproducible receipts actually enforceable and small enough to audit.

The runtime is a host-side harness rather than an MCP tool: `organon mcp` keeps its seven tool definitions, so a model served over MCP cannot recursively invoke the runtime. The agent loop (LLM, script or local policy) drives the runtime through `runtime run` or the `runtime session` JSON-lines protocol.

### Policy schema

`--policy <JSON_OR_PATH>` (or `--policy-json <JSON_OR_PATH>`) accepts one JSON object with schema `organon.runtime.policy.v1`:

| Field | Required | Type and rules | Default |
|---|---|---|---|
| `schema` | yes | Must equal `"organon.runtime.policy.v1"`. | — |
| `allowed_tools` | yes | Non-empty array of unique tool names from `eval-stats`, `two-by-two`, `table-probe`, `skill-audit`, `context-pack`, `handoff-create`, `resume`. Unknown or duplicate names are rejected. | — |
| `max_steps` | no | Integer `1..=1000`. Maximum number of proposed steps processed and recorded (allowed and denied alike). | `32` |
| `max_tool_calls` | no | Object mapping a known tool name to a positive integer quota. Only calls that pass the policy gate and execute (outcome `ok` or `tool_error`) consume quota; denied calls never do. | `{}` |
| `allowed_path_prefixes` | no | Array of normalized relative POSIX prefixes: non-empty, `/`-separated, no leading or trailing `/`, no `//`, no `.` or `..` segments, no `\`, no `:`. `"data"` matches `data/x.csv` but not `database/x.csv`. An empty array denies every path-bearing argument. | omitted: no prefix restriction (the tool's canonical root sandbox still applies) |
| `on_deny` | no | `"continue"` (record the denial and process the next proposed call) or `"stop"` (record the denial and halt with `stop_reason: "denied_policy"`). Applies to policy denials only; tool errors always continue. | `"continue"` |
| `budget_bytes_max` | no | Integer `1..=16777216` upper bound on the effective `context-pack` `budget_bytes`. The effective budget is the explicit integer argument, or the tool default `65536` when absent or null; if it exceeds `budget_bytes_max`, the step is denied with `argument_budget_exceeded`. Invalid explicit budgets (zero, negative, non-integer) are left to the tool, which records a `tool_error` with `invalid_input`. | omitted: no clamp check |

Unknown fields are rejected (`policy: unknown field '<name>'`), so a misspelled policy key fails at load time instead of silently disabling a restriction. Defaults are filled in and the set-like fields (`allowed_tools`, `allowed_path_prefixes`, `max_tool_calls` keys) are sorted, producing the canonical normalized policy:

```json
{
  "schema": "organon.runtime.policy.v1",
  "allowed_tools": ["context-pack", "handoff-create", "resume", "table-probe"],
  "max_steps": 32,
  "max_tool_calls": {"table-probe": 8},
  "allowed_path_prefixes": ["data", "notes", "out"],
  "on_deny": "continue",
  "budget_bytes_max": 65536
}
```

When `allowed_path_prefixes` or `budget_bytes_max` is omitted the normalized object stores `null`; when `max_tool_calls` is omitted it stores `{}`. `policy_sha256 = SHA-256(canonical_json(normalized_policy))` with the same canonical JSON definition used by receipts.

### Policy gate and denial reason codes

Before each proposed call the runtime checks the step budget (`steps_attempted >= max_steps`): no trace entry is appended, remaining planned calls stay unprocessed, and the run stops with `step_budget_exhausted`. Otherwise one step is evaluated in this order:

| Order | Check | Denial code |
|---|---|---|
| 1 | `tool` must be in `allowed_tools` (unknown tool names are denied too). | `tool_not_allowed` |
| 2 | `arguments` must not contain `root` or `--root`; tool arguments can never redirect the sandbox root. | `root_override_forbidden` |
| 3 | For each path-bearing argument in order, lexical normalization as a relative path. Path keys are `left` and `right` (`table-probe`), `files` (`context-pack`), `skill_dir` (`skill-audit`), `artifacts` (`handoff-create`) and the pinned artifact `path` entries inside `handoff_json`/`handoff` (`resume`). NUL bytes, `:`, leading `/` or `\`, absolute/drive forms, `..` climbing above the root and paths naming the root itself are rejected. In-root `.` and `..` segments are normalized (`data/../notes/a.md` becomes `notes/a.md`). | `path_outside_root` |
| 4 | For that normalized path, when `allowed_path_prefixes` is present, it must equal a prefix or sit under it on a `/` boundary. | `path_prefix_denied` |
| 5 | For `context-pack` with `budget_bytes_max` set, the effective budget must not exceed the clamp. | `argument_budget_exceeded` |
| 6 | Per-tool quota: executed calls already counted for `tool` must be below `max_tool_calls[tool]`. | `tool_call_budget_exceeded` |

Path checks are lexical and happen before any file is read; an allowed call is then executed in-process inside the canonical root, where the tool's own canonicalization gate still rejects symlink/junction escapes as a `sandbox_violation` tool error. Denied steps record `decision: "deny"`, `outcome: "policy_denied"`, the reason code above, and `null` input/result digests. When `on_deny` is `"stop"`, the denial entry is appended first, then the run halts with `stop_reason: "denied_policy"`.

Allowed calls execute `tools::execute_named_tool(tool, arguments, canonical_root)` with CLI semantics (for example `table-probe` has no additional server cap beyond its `max_bytes` argument). A tool error (validation, missing file, limit, sandbox escape detected after canonicalization) is still an allowed step: `decision: "allow"`, `outcome: "tool_error"`, `reason_code` set to the tool's sanitized stable error slug (`not_found`, `invalid_input`, `sandbox_violation`, `limit_exceeded`, `io_error`, `handoff_tampered`, or the generic `tool_error` fallback), and both digests `null`. Human-readable error messages are never stored in the trace, so local paths cannot leak through them.

### Trace entries and hash chain

Each trace entry core has exactly eight fields:

| Field | Value |
|---|---|
| `step` | 0-based contiguous index (`0..n-1`). |
| `tool` | The proposed tool string, verbatim (even when denied as unknown). |
| `arguments_sha256` | `SHA-256(canonical_json(arguments))`. |
| `decision` | `"allow"` or `"deny"`. |
| `outcome` | `"ok"`, `"tool_error"` or `"policy_denied"`. |
| `reason_code` | `null` on `ok`; the denial code on `policy_denied`; the sanitized tool error code on `tool_error`. |
| `input_sha256` | Tool receipt `input_sha256` on `ok`, otherwise `null`. |
| `result_sha256` | Tool receipt `result_sha256` on `ok`, otherwise `null`. |

`canonical_json` is the receipt canonicalization: compact RFC 8259 JSON with object keys sorted recursively by byte order, arrays kept in order and non-ASCII characters emitted as UTF-8 (no `\uXXXX` escaping of printable Unicode). The chain concatenates raw 32-byte digests, not hexadecimal text:

```text
h_0     = SHA-256(UTF-8("organon.runtime.trace.v1"))            # 32 raw bytes
h_{i+1} = SHA-256(h_i || UTF-8(canonical_json(entry_core_i)))   # 32 raw bytes
trace_chain_hex[i] = hex(h_{i+1})                               # lowercase hex
trace_head_sha256  = hex(h_n), or hex(h_0) when trace is empty
```

No wall-clock timestamps or durations appear anywhere in `trace` or the `result` object. An independent verifier only needs `trace`, `trace_chain_hex`, `trace_head_sha256`, SHA-256 and canonical JSON; see `tests/test_runtime_cli.py` for a `hashlib` recomputation that matches `trace_chain_hex` byte for byte.

### runtime run

```bash
organon runtime run --policy policy.json --root . --plan plan.json
organon runtime run --root . --input-json '{"policy":{...},"plan":[...]}'
```

| Flag | Meaning |
|---|---|
| `--policy <JSON_OR_PATH>` | Policy JSON file, or inline JSON starting with `{`. |
| `--policy-json <JSON_OR_PATH>` | Alternative spelling for the policy input; cannot be combined with `--policy`. |
| `--plan <JSON_OR_PATH>` | Plan JSON: an array of `{"tool": "<name>", "arguments": {...}}` objects (`arguments` is optional and defaults to `{}`). Unknown keys in a plan item, a non-string `tool` or non-object `arguments` fail with `invalid_input` before any step runs. |
| `--plan-json <JSON_OR_PATH>` | Alternative spelling for the plan input; cannot be combined with `--plan`. |
| `--input-json <JSON_OR_PATH>` | Combined object `{"policy": ..., "plan": ...}` with no other keys; cannot be combined with the per-document flags. |
| `--root <DIR>` | Canonical sandbox root (default: current directory). Tool arguments cannot override it. |

The standard receipt envelope (`tool: "runtime"`) wraps a deterministic result:

```json
{
  "schema": "organon.runtime.run.v1",
  "stop_reason": "plan_completed",
  "proposed_steps": 4,
  "steps_attempted": 4,
  "allowed_steps": 3,
  "denied_steps": 1,
  "tool_error_steps": 0,
  "policy_sha256": "<64 hex>",
  "trace": [],
  "trace_chain_hex": [],
  "trace_head_sha256": "<64 hex>"
}
```

- `proposed_steps` is the plan length; `steps_attempted` is the trace length; `allowed_steps` counts `decision: "allow"` (including `tool_error` outcomes); `denied_steps` counts policy denials; `tool_error_steps` is the subset of allowed steps that failed inside the tool (`steps_attempted = allowed_steps + denied_steps`).
- `stop_reason` is `plan_completed`, `step_budget_exhausted` or `denied_policy` for batch runs (`client_stop` is reserved for interactive sessions).
- Canonical receipt input is `{"policy": <normalized_policy>, "plan": [{"tool": ..., "arguments": {...}}, ...]}`; the outer envelope formulas are the standard `input_sha256` and `result_sha256` from [Receipts](#receipts). Identical policy, plan and sandbox file bytes therefore produce byte-identical `trace`, `trace_head_sha256`, `result` and receipt on every machine and run.

### runtime session

```bash
organon runtime session --policy policy.json --root .
```

The session is a stateful newline-delimited JSON loop on stdin/stdout that shares the exact `RuntimeSession` state machine with `runtime run`: the same calls in the same order produce the same trace entries and the same `trace_head_sha256` regardless of pacing. Only compact response JSON lines are written to stdout; a startup diagnostic (version, `max_steps`, `on_deny`) goes to stderr. `--out` is rejected for this subcommand. `--policy`/`--policy-json` and `--root` are as for `runtime run`.

Input lines:

- A proposed call: `{"tool": "<name>", "arguments": {...}}` (`arguments` optional, defaults to `{}`; unknown keys are rejected as `invalid_request`). It passes through the same step-budget check and policy gate as a batch step.
- `{"command": "stop"}`: ends the session with `stop_reason: "client_stop"` and exit code `0`.
- Blank lines are ignored. Malformed JSON, non-objects, bad proposed-call shapes and unknown commands receive `{"error": "invalid_request", "done": false}` without touching the trace or step counters.
- Clean EOF exits with code `0`.

Response lines for proposed calls:

| Field | Meaning |
|---|---|
| `step` | 0-based trace index of this step. |
| `decision` | `"allow"`, `"deny"`, or `"stop"` for control responses (client stop or step-budget exhaustion). |
| `outcome` | `"ok"`, `"tool_error"`, `"policy_denied"`, or `"stopped"` for control responses. |
| `reason_code` | Same value as the trace entry's `reason_code` (`null` on `ok` and control responses). |
| `result` | Full tool receipt envelope on `ok`, otherwise `null` (tool errors expose only their code, never a message or path). |
| `trace_head_sha256` | Chain head after this step. |
| `done` | `true` once the session has stopped (`on_deny: "stop"` denial, step budget exhausted, or client stop). |
| `stop_reason` | `null` while running, otherwise `denied_policy`, `step_budget_exhausted` or `client_stop`. |

Control responses (`{"command": "stop"}`, or a proposed call arriving when `steps_attempted >= max_steps`) use `decision: "stop"`, `outcome: "stopped"`, `reason_code: null`, `result: null`, `done: true`, `step` equal to the number of recorded entries, and the unchanged `trace_head_sha256`; budget-exhausted control responses append no trace entry. Once `done` is `true`, any further line receives `{"error": "session_already_finished", "done": true}` without mutating the trace (a `{"command": "stop"}` line still closes the loop cleanly). Denials follow `on_deny`: with `"continue"` the denial is recorded and the session keeps accepting calls; with `"stop"` the denial response already carries `done: true` and `stop_reason: "denied_policy"`.

### runtime-verify

```bash
organon runtime-verify --trace-json run.json
organon runtime-verify --trace-json run.json --expected-head <trace_head_sha256>
organon runtime-verify --trace-json run.json --re-execute --policy policy.json --plan plan.json --root .
```

| Flag | Meaning |
|---|---|
| `--trace-json <JSON_OR_PATH>` (alias `--input-json`) | Trace document: a `runtime run` `result` object, a full receipt envelope `{result: {...}}`, or a minimal object `{"trace": [...], "trace_chain_hex": [...], "trace_head_sha256": "..."}`. Inline JSON or a file path. |
| `--expected-head <HEX>` | Optional out-of-band pinned `trace_head_sha256` (64 lowercase hex). Verification fails with `trace_tampered` (`expected head mismatch`) if the recomputed head differs. |
| `--re-execute` | Re-run the plan in-process with the same policy and `--root`, then require every recorded trace entry, the recorded `policy_sha256`, summary fields (`stop_reason`, counts) when present, and `trace_head_sha256` to equal the fresh run. Policy and plan come from `--policy`/`--policy-json` and `--plan`/`--plan-json`, or, when those flags are omitted, from `policy` and `plan` fields carried alongside `trace` in the `--trace-json` document; `--root` defaults to the current directory. |
| `--policy`, `--policy-json`, `--plan`, `--plan-json`, `--root` | Replay inputs for `--re-execute`; rejected when `--re-execute` is absent. |

Verification checks, in order: document shape and schema (`trace_invalid` on malformed input); if a full envelope is given, its `receipt.result_sha256` must match the embedded `result`; every entry must contain exactly the eight canonical fields with consistent `decision`/`outcome`/`reason_code`/digest nullability and contiguous `step` indices; `arguments_sha256` and any non-null digests must be 64 lowercase hex; the chain is recomputed step by step and compared with `trace_chain_hex` (including length); `trace_head_sha256` must equal the recomputed head; when present, `steps_attempted`, `proposed_steps`, `allowed_steps`, `denied_steps`, `tool_error_steps`, `policy_sha256` and `stop_reason` must be internally consistent; finally `--expected-head` is compared with the recomputed head.

On success the standard receipt envelope (`tool: "runtime-verify"`) wraps:

```json
{
  "schema": "organon.runtime.verify.v1",
  "valid": true,
  "steps": 4,
  "trace_head_sha256": "<64 hex>"
}
```

Canonical input for that receipt is `{"trace_head_sha256": <head>, "expected_head": <hex or null>, "re_executed": <bool>}`. Failures exit `2` with nothing on stdout: `trace_invalid` for malformed documents, `invalid_input` for a malformed `--expected-head` or policy/plan, `trace_tampered` with `mismatch_at_step: <i>` in the message for chain, entry, step or count mismatches (`head mismatch` / `expected head mismatch` for head errors), and `replay_mismatch` with `mismatch_at_step: <i>` when `--re-execute` observes changed files, a different policy digest or a different trace. Replay proves the current workspace bytes still reproduce the recorded digests; it cannot prove that the recorded policy was the policy the operator intended.

Trust boundary: the chain detects tampering relative to a trusted head, but it is not a signature. An attacker who edits a trace and recomputes `trace_chain_hex`, `trace_head_sha256` and even the envelope receipt produces a self-consistent document that verifies without an anchor, so pin `trace_head_sha256` out of band (for example in a prior handoff, external log or release note) and pass it to `--expected-head`.

## Receipts

Every envelope has the same shape:

```json
{
  "engine": "organon-rust",
  "receipt": {
    "input_sha256": "<64 lowercase hex characters>",
    "result_sha256": "<64 lowercase hex characters>"
  },
  "result": {},
  "tool": "eval-stats.reliability",
  "version": "0.3.0"
}
```

Formula:

```text
canonical(x)  = compact JSON with object keys sorted recursively (byte order); array order preserved
input_sha256  = SHA-256(canonical({"tool": tool, "input": input}))
result_sha256 = SHA-256(canonical({"tool": tool, "engine": "organon-rust", "version": "0.3.0", "result": result}))
```

Canonical `input` per tool:

| Tool | `input` object |
|---|---|
| `eval-stats.reliability` | `{"n", "k", "c", "alpha"}`; batch: `{"cases": [ ... ]}` (aliases normalised to `n`/`c`) |
| `eval-stats.judge-calibration` | `{"flagged", "total", "tp", "fn", "tn", "fp", "alpha"}` |
| `eval-stats.multiplicity` | `{"pvalues": [...], "alpha"}` |
| `eval-stats.evalue-combine` | `{"evalues": ["..."], "alpha": "0.05"}` (exact decimal strings) |
| `two-by-two.event-counts` | `{"total", "a", "b", "either", "discordant"}` (`null` when omitted) |
| `two-by-two.crossed-effects` | `{"first": ["p/q" or null, ...], "second": [...]}` (decimals normalised to reduced fractions) |
| `table-probe` | file SHA-256 digests and byte sizes, normalized key/marker/time/delimiter/max_bytes parameters; never paths |
| `skill-audit` | `{"skill_dir_name", "skill_tree_sha256"}` |
| `context-pack` | `{"budget_bytes", "files": [{"path", "sha256", "size_bytes"}]}` over deduplicated candidates in sorted relative-POSIX path order; never absolute paths |
| `handoff-create` | the handoff core object (goal, constraints, verified findings, open questions, next actions, pinned artifacts, parent_handoff_id) |
| `resume` | the verified handoff core plus `handoff_id` |

Content addressing: for `table-probe` the canonical input hashes the raw bytes of each input file (streamed SHA-256) plus parameters, and marker lists are sorted/deduplicated. Moving a CSV to another folder or machine therefore leaves `input_sha256` unchanged as long as the bytes and parameters match. For `skill-audit` the input commits to the folder name and the tree digest, so copying a skill folder to another location with the same folder name yields identical receipts. For `context-pack` the input commits to relative workspace paths, file digests/sizes and the budget; the ordering of `--files` never affects the receipt. For `handoff-create` and `resume` the input is the handoff core itself, so the same handoff JSON produces the same `input_sha256` on every machine. Because the CLI and MCP server share the same canonicalisation layer, identical inputs give identical receipts through either entry point.

Content-addressed ids beyond the envelope receipt:

```text
packet_id  = SHA-256(canonical_json(context core))     # context-pack result without packet_id, serialized_packet_bytes
handoff_id = SHA-256(canonical_json(handoff core))     # handoff-create result without handoff_id, markdown
```

The receipt `result_sha256` still wraps `{"tool", "engine", "version", "result"}`, so it differs from `packet_id` / `handoff_id`; those ids identify the portable content itself and can be shared or compared independently of the engine version.

## MCP server

```bash
organon mcp --root <project-dir> --max-bytes 268435456 [--library <skills-dir>]
```

The server speaks newline-delimited JSON-RPC 2.0 on stdin/stdout (one compact JSON message per line, UTF-8). Only protocol messages are written to stdout; diagnostics go to stderr. Client configuration:

```json
{
  "mcpServers": {
    "organon": {
      "command": "organon",
      "args": ["mcp", "--root", "<project-dir>"]
    }
  }
}
```

`--root` is the server-level sandbox root for every file-touching tool (`organon_table_probe`, `organon_skill_audit`, `organon_context_pack`, `organon_handoff_create` artifacts and `organon_resume` artifact checks; default: current directory). It also serves as the default skill library root for the read-only Skill Hub tools (`organon_search_skills`, `organon_get_skill`, `organon_hub_matrix`), which read `<root>/.organon/targets.json` when present. Pass `--library <skills-dir>` to point those three Skill Hub tools at a dedicated canonical skill library while keeping `--root` scoped to a project workspace. It is deliberately not a per-call argument, so a client cannot widen the sandbox. `--max-bytes` sets the server-side ceiling for `table_probe`; callers may pass a smaller `max_bytes` but a larger one is rejected. All paths passed to `organon_context_pack` and `organon_handoff_create` must be relative to the server root: absolute paths, leading `/` or `\`, Windows drive prefixes such as `C:` (rejected on every OS) and `..` escapes return `sandbox_violation`.

Protocol behaviour:

| Message | Behaviour |
|---|---|
| `initialize` | Echoes the requested `protocolVersion` when it is one of `2024-11-05`, `2025-03-26`, `2025-06-18`, `2025-11-25`; otherwise answers `2025-06-18`. Reports `capabilities.tools.listChanged = false` and `serverInfo = {name: "organon-mcp", version: "0.3.0"}`. |
| Any message without `id` (e.g. `notifications/initialized`) | No response is written. |
| `ping` | `result: {}`. |
| `tools/list` | Returns the ten tool definitions with `inputSchema` objects (`additionalProperties: false`). |
| `tools/call` | Success: `result: {content: [{type: "text", text: <compact envelope JSON>}], isError: false}`. Tool errors: `isError: true` with text `{"error":{"code":"...","message":"..."}}`. Unknown tool: JSON-RPC `-32602`. |
| Unknown method with `id` | JSON-RPC error `-32601`. |
| Malformed JSON line | JSON-RPC error `-32700`, `id: null`; the loop continues with the next line. |

Tools:

| Tool | Required arguments | Optional arguments |
|---|---|---|
| `organon_eval_stats` | `mode` plus the mode's fields (`reliability`: `n`, `k`, `c` or `cases`; `judge-calibration`: `flagged`, `total`, `tp`, `fn`, `tn`, `fp`; `multiplicity`: `pvalues`; `evalue-combine`: `evalues`) | `alpha` |
| `organon_two_by_two` | `mode` (`event-counts`: `total`, `a`, `b`; `crossed-effects`: `first`, `second`) | `either`, `discordant` |
| `organon_table_probe` | `left` | `left_key`, `right`, `right_key`, `missing`, `column_missing`, `right_column_missing`, `time`, `delimiter`, `max_bytes` |
| `organon_skill_audit` | `skill_dir` | none |
| `organon_context_pack` | `files` (non-empty array of relative paths) | `budget_bytes` (`1..=16777216`, default `65536`) |
| `organon_handoff_create` | `goal` | `constraints`, `verified_findings` (array of `{claim, evidence}`), `open_questions`, `next_actions`, `artifacts` (relative paths under the server root), `parent_handoff_id` (64 lowercase hex or `null`) |
| `organon_resume` | `handoff_json` (handoff result object or full `{result: {...}}` envelope) | none |
| `organon_search_skills` | none | `query` (default `""`), `limit` (`1..=50`, default `10`) |
| `organon_get_skill` | `name` (skill name inside library) | `max_bytes` (default `65536`) |
| `organon_hub_matrix` | none | none |

Mode aliases using underscores (`evalue_combine`, `judge_calibration`, `event_counts`, `crossed_effects`) are accepted. Unknown arguments are rejected as `invalid_input`.

The three Skill Hub MCP tools (`organon_search_skills`, `organon_get_skill`, `organon_hub_matrix`) are **strictly read-only**. Applying switches, writing exports and pushing to git are deliberately **not** exposed over MCP — they require explicit CLI/UI user action. Likewise the [local agent runtime](#local-agent-runtime) is a host-side CLI/session harness over the same dispatch layer, not an MCP tool, so a model served over MCP cannot recursively invoke the runtime or rewrite harness skill folders.

## Sandbox and threat model

`table-probe`, `skill-audit`, `context-pack`, `handoff-create` artifacts and `resume` artifact checks resolve inputs through the same gate:

1. The root is canonicalized (`fs::canonicalize`), which resolves `..`, symlinks and Windows junctions, and must be a directory.
2. Relative target paths are joined to the canonical root; absolute targets are used as given for `table-probe` and `skill-audit`, and for the CLI `--handoff` / `--parent` handoff files (which must resolve inside the root). `context-pack --files`, `handoff-create` artifacts and stored handoff artifact paths are relative-only on every OS: leading `/` or `\`, Windows drive prefixes (`C:...`), NUL bytes and lexical `..` escapes are rejected (or, for stored handoff paths, reported `blocked` with `sandbox_escape` on `resume`). Every resolved target is canonicalized and rejected unless it remains inside the canonical root.
3. Targets must be regular files (`table_probe`, `context-pack`, handoff artifacts) or directories (`skill_audit`); devices, pipes and directories passed as files are refused. Within a skill tree, symlinks are reported as `symlink_entry` findings and never followed; `resume` never reads an artifact whose canonical path leaves the root.
4. The byte cap is checked against file metadata before reading and enforced again by a bounded reader that errors if a file grows past the cap while being read. `table_probe` rejects oversized files with `limit_exceeded` before parsing any record; `context-pack` caps candidates at `4 MiB` each, `handoff-create` caps pinned artifacts at `64 MiB` each (streamed SHA-256) and handoff JSON documents at `8 MiB`. `resume` stream-hashes pinned artifacts without loading them into memory.

Skill Hub write operations use a separate explicit `allowed_roots` gate (`HubContext::ensure_allowed`):

- `matrix`, `skill_detail` and `plan` are read-only over configured targets and never modify harness folders.
- `apply`, `save_target`, `export` (`out_dir`) and `publish-github` (`repo_dir`) require their canonical target directory to lie inside the launch-time `allowed_roots` (library dir, workspace dir, user home for desktop/`ui` convenience, and explicit `--allow-dir` entries); anything outside returns `sandbox_violation`.
- `apply` never follows symlinks or Windows junctions during removal (`unlink` on links only; moves real directories to `.organon/backups/`); `undo` never overwrites files modified after apply.

Error messages and envelopes of the computational sandbox tools never include resolved absolute paths. Inside the computational sandbox the tools perform no writes, spawn no processes and make no network calls. The crate is `#![forbid(unsafe_code)]` in both the library and the binary. The [local agent runtime](#local-agent-runtime) executes these same tools in-process; its policy gate (`allowed_tools`, step and tool quotas, `allowed_path_prefixes`, root lock and `budget_bytes_max`) is an additional layer in front of this sandbox, not a replacement for it.

Threat model: SHA-256 digests (`handoff_id`, `packet_id`, artifact digests and receipt hashes) prove content identity and detect tampering or file drift relative to a trusted digest. They are not signatures — an attacker who replaces both the content and its `handoff_id` or `packet_id` produces a self-consistent document, so trust in a handoff or packet comes from receiving its id out of band, not from the document alone.

Limits and known gaps:

- Pass a narrow `--root` (for example a project's data directory), not a home directory; the sandbox confines reads but does not redact file contents that a permitted tool legitimately reads.
- CSV parsing uses the `csv` crate with strict field-count checking; a few malformed-quoting cases that Python's `strict=True` rejects may be accepted, and inputs must be UTF-8.
- ISO timestamps follow the subset documented under `table-probe`, not the full `datetime.fromisoformat` grammar.
- Resource guards: binomial factors capped at 10,000, decimal exponent limited to ±10000 and decimal literals to 20,000 characters, skill trees capped at 256 MiB, context packs at 512 candidates / 4 MiB per candidate / 16 MiB budget, handoff lists at 200 items with 4000-character strings and 64 MiB per pinned artifact, handoff documents at 8 MiB. `resume` streams artifacts without a size cap so a changed large file can still be reported as `changed`.
- `context-pack` bounds included content bytes only. JSON metadata, `unpacked` entries and the receipt envelope are not charged to `budget_bytes`; `serialized_packet_bytes` reports the canonical packet core size. Non-UTF-8 candidates are skipped and reported by size and digest; their bytes are never included.
- A handoff's `markdown` field is presentation only and is excluded from `handoff_id`; `resume` never reads it. `resume` reports artifact drift and digest status, not the semantic truth of claims or the trustworthiness of the evidence itself; statements about a tampered artifact come from re-checking evidence, not from `resume`.
- The CLI reads `--input-json` files (including the `resume --input-json` handoff document) from the user's own filesystem without sandboxing (explicit user input); `--handoff` and `--parent` are confined to `--root`. Only the MCP server and the sandboxed tools are exposed to untrusted callers.

## Benchmarks

```bash
# Skill Hub matrix scan, switch plan/apply/undo cycle and deterministic ZIP export benchmark.
python benchmarks/bench_skill_hub.py --trials 7

# table-probe CSV join audit benchmark.
python benchmarks/bench_table_probe.py --rows 500000 --right-rows 50000 --csv-out benchmarks/results/trials.csv
python benchmarks/summarize_table_probe.py
```

`benchmarks/bench_skill_hub.py` builds fresh public demo workspaces in a system temp directory per trial (via `scripts/make_demo_workspace.py`, so every timed trial starts from identical on-disk content). It measures end-to-end `organon` CLI subprocess wall time (process start-up included) for `hub matrix`, `hub plan`, `hub apply`, `hub undo`, `export --format skill_zip` and `export --format plugin_zip`. Before writing `benchmarks/results/skill_hub_summary.json` it asserts `undo` restores the exact pre-apply target tree digest on every trial, and that exported `.zip` files are byte-identical across trials, pass `zipfile.testzip()`, and contain `<skill-name>/SKILL.md` (or `.claude-plugin/plugin.json` + `README.md` for plugin bundles). On any failed check it writes nothing. Recorded `code_pin` entries bind the summary to the benchmark, demo generator and Hub/compiler source files.

`benchmarks/bench_table_probe.py` generates paired CSV files in a temporary directory (outside the repository), times the Python reference in-process and `organon table-probe` as a subprocess, checks that both produce the same result object, and prints JSON (optional `--json-out` and `--csv-out`). Each CSV row records `input_sha256` and `result_sha256` from the Rust envelope receipt plus `python_result_sha256`: the same `result_sha256` formula recomputed in Python over the Python reference result with compact sorted-key UTF-8 JSON (`sort_keys=True`, `separators=(",", ":")`, `ensure_ascii=False`). On matching results `python_result_sha256 == result_sha256`, so the CSV carries direct evidence of both cross-engine agreement and identical receipts. `--csv-out` only appends when the existing header matches the current columns; a stale header is refused unless `--overwrite` is passed. The Rust figure is subprocess wall time and therefore includes process start-up (typically a few milliseconds); the Python figure excludes interpreter start-up. By default the binary is `rust/target/release/organon` (`organon.exe` on Windows); override with `--binary` or `ORGANON_BIN`.

`benchmarks/summarize_table_probe.py [--trials-csv PATH] [--out-dir DIR] [--no-plot]` verifies `trials.csv` before writing anything: at least two trials, every `exact_result_match` equal to `True`, every digest a well-formed 64-character lowercase hex value, a single identical `input_sha256`, a single identical Rust `result_sha256`, a single identical `python_result_sha256` that equals the Rust `result_sha256`, and consistent workload / join row counts. If any check fails it raises/reports an error and writes no `summary.json`, `summary.csv` or figure. On success it atomically writes the three artifacts to `--out-dir`, records `receipts_identical: true`, `input_sha256`, `result_sha256`, `python_result_sha256` and `receipt_verification` in `summary.json`, pins repository-relative SHA-256 digests (`code_pin`) of both benchmark scripts, the Python oracle, `rust/Cargo.lock` and `rust/src/table_probe.rs`, and titles the figure with the first 12 hex characters of the verified `result_sha256`.

## Development checks

```bash
cargo fmt --manifest-path rust/Cargo.toml --check
cargo clippy --manifest-path rust/Cargo.toml --all-targets --locked -- -D warnings
cargo test --manifest-path rust/Cargo.toml --locked
cargo build --release --manifest-path rust/Cargo.toml --locked
python -m pytest -q

# Desktop frontend + native Tauri shell checks (requires Node/npm).
cd desktop && npm ci && npm run typecheck && npm run build
```

- `tests/test_rust_mcp.py` drives the release binary through the official Python `mcp` SDK and compares every tool against the reference scripts, including the ten-tool listing (`7` original + `3` read-only Skill Hub tools), the full `organon_handoff_create` → `organon_resume` lifecycle (clean, changed, missing, tampered), context-pack budget accounting and sandbox rejection; it skips cleanly when `mcp` is not installed or the binary has not been built.
- `tests/test_hub_cli.py` exercises `hub matrix`, `plan` → `apply` → `undo` and stale-plan rejection through the built CLI against temporary directories.
- `tests/test_compiler_export.py` verifies exported skill/plugin/marketplace/Markdown bundles with Python `zipfile`, explicit degradation confirmation gating and local git publish safety (no network push by default).
- `tests/test_web_api.py` drives `organon ui` over HTTP verifying session token auth, `Host` anti-rebinding checks, CSP headers and API round-trips.
- `tests/test_demo_workspace.py` verifies the public demo workspace generator creates real links where supported and never mutates library sources during unlink or rebuild.
- `tests/test_runtime_cli.py` exercises `runtime run`, the interactive `runtime session` loop, denial reason codes, batch-versus-session trace-head parity, `runtime-verify` tampering and `--expected-head` anchoring, `--re-execute` replay drift, and an independent Python `hashlib` recomputation of the trace chain (standard library only; skips when the release binary has not been built). `tests/test_benchmark_summary.py` tests benchmark trial recording and receipt verification on synthetic CSV rows (no timed benchmark needed). `tests/test_release_packaging.py` covers deterministic archives, refusal to overwrite unmanaged archives and `SHA256SUMS.txt` generation using only the standard library.
