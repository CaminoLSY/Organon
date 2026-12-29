# Organon Hub: cross-harness skill library, switching and rollback

Organon Hub treats a skill library as the single source of truth and lets you
preview, apply and undo installations across local harness skill directories
(Claude Code, Codex, OpenCode, Gemini CLI, Cursor, the shared `.agents`
directory and custom targets) plus cloud export staging mirrors.

The binding JSON API is in the [API contract](API_CONTRACT.md). The engine lives
in [rust/src/hub/mod.rs](../rust/src/hub/mod.rs), with link-safe filesystem
primitives in [links.rs](../rust/src/hub/links.rs), planning and apply in
[plan.rs](../rust/src/hub/plan.rs) and transactions, history and undo in
[store.rs](../rust/src/hub/store.rs). General CLI flags (`--out`, `--force`,
`--json`) are documented in the [CLI reference](CLI.md); a tiny library for
trying commands locally is the [examples directory](../examples/sample-alpha/SKILL.md).

## Concepts

* **Library**: a directory of skill folders, each containing `SKILL.md` (and
  typically `LICENSE`, `scripts/`, `references/`, `assets/`). Skills are keyed
  by folder name; frontmatter `name` mismatches are reported as audit findings.
* **Workspace**: the directory that holds Organon state under `.organon/`:
  * `targets.json` — saved target configurations (`{"targets": [...]}`),
  * `collections.json` — saved collections (`{"collections": [...]}`),
  * `transactions/<txn_id>.json` — applied transaction records,
  * `backups/<txn_id>/` — `items/` (originals moved aside by apply),
    `undone_new/` (freshly added directories moved aside by undo),
    `replaced_new/` (newer directories moved aside while restoring originals).
* **Target**: one harness skill directory (`skills_dir`) or cloud staging
  mirror (`cloud: true`). Relative `skills_dir` values resolve against the
  workspace directory.

All views (`matrix`, `skill_detail`, `plan`, `history`) are read-only and work
for any configured target path. Writes (`apply`, `save_target`, `undo`) require
the target `skills_dir` to resolve inside the launch-time allowed roots.

## Matrix statuses and glyphs

| Status | Glyph | Meaning |
| --- | --- | --- |
| `synced` | `●` | Installed copy matches the library tree hash. |
| `linked_shared` | `⛓` | Entry is a link to a shared source, or the target shares its `skills_dir` with another target, and content matches the library. |
| `drifted` | `◐` | Installed content differs from the library version, or a link points at different content. |
| `exported_unverified` | `↗` | Staged export exists for a cloud target. It has **not** been verified inside the cloud app. |
| `broken_link` | `!` | Link or junction whose target is missing. |
| `missing` | `○` | Not installed on that target. |
| `not_in_library` | `•` | Installed on a target but absent from the current library. |

Matrix fields worth knowing:

* Every library skill carries `tree_sha256`, `files_count`, `size_bytes`,
  `est_tokens` and a static `audit` object. `est_tokens` is
  `ceil(SKILL.md bytes / 4)` — a rough context-budget heuristic, not a model
  tokenizer. The same heuristic is exposed as `est_tokens_note` in `summary`.
* `tree_sha256` is SHA-256 over sorted lines `"<file_sha256>  <rel_posix>\n"`.
  Both library and target skills use the exact same helper, which ignores
  hidden dot entries (`.DS_Store`, `.organon-*`, `.git`), `__pycache__/`,
  `*.pyc` and symlinks inside a skill tree, so running a helper script never
  creates false drift.
* `summary.updates_pending` counts matrix rows with at least one `drifted`
  cell. `summary.drifted` counts rows with any `drifted` or `broken_link` cell.
  `summary.broken_links` counts `broken_link` cells. `summary.conflicts_count`
  equals `conflicts.length`. `summary.static_audit_warnings` sums library audit
  warnings (informational findings such as unexpected top-level entries).
* `conflicts` contains static heuristics only: `description_overlap`
  (lowercased description words of length >= 4 minus a small stopword list,
  Jaccard >= 0.45) and `name_mismatch` (frontmatter `name` differs from the
  folder name). Neither is a model-behaviour claim.
* Unreadable targets are reported in the target's `read_error` field instead of
  failing the whole matrix call.

## Link topology

Two link patterns are common in the wild and both are first-class in Organon:

1. **Shared `skills_dir`** — for example `.claude/skills` is a junction or
   symlink to `.agents/skills`. Discovery keeps **both** targets. The matrix
   lists the group in `shared_directories` with the note that editing or
   removing in one affects the other, and sets `shared_directories_with` on each
   member. Cells in a shared directory show `linked_shared` (`⛓`) even when the
   entry itself is a plain copy.
2. **Per-skill links** — a target entry such as `.codex/skills/sample-alpha` is
   a symlink/junction to a library skill folder. Combined with (1) this forms a
   two-level chain: harness `skills_dir` junction → shared `.agents` directory
   → per-skill symlink → library source. When two different non-aliased targets
   link the same source folder, the inspector/matrix detail marks them as a
   shared source.

`entry_kind` values are `copy`, `symlink` and `broken_link` (removed plan
actions use `entry_kind_after: "removed"`). Windows junctions are reported as
`"symlink"`: pure safe Rust standard-library metadata cannot distinguish a
junction from a directory symlink. `is_link` is `true` for both.

**Link safety:** links are never deleted through. Removing or updating a link
first unlinks only the link entry itself (`remove_file`, then `remove_dir` as a
fallback for directory links); the source folder and any other target's link to
it are untouched.

## Planning and applying changes

### Selection semantics

`plan` and `apply` accept either single-target fields (`target_id`, `skills`,
`remove_skills`, `prune_managed`, `link_mode`, optional `collection`) or a
multi-target `changes` array, or a `selection` object echoed by a previous
`plan`. The normalized selection is always returned as `plan["selection"]`
(sorted by `target_id`, skill lists sorted and de-duplicated) so apply can send
exactly `{"selection": <selection>, "expected_plan_id": <plan_id>}`.

Per target:

* **`skills` present** (including an empty list): the complete desired library
  skill set. Mounted library skills not listed are turned off. Every listed
  skill must exist in the library (`invalid_input` otherwise).
* **`skills` omitted or null**: incremental toggle mode. Currently mounted
  library skills stay on; nothing is added automatically.
* **`remove_skills`**: explicit off switches (library or non-library entries).
  Removal wins if a skill appears in both `skills` and `remove_skills`.
* **`prune_managed`**: additionally turns off entries recorded in the target's
  `.organon-managed.json` that are not in the desired set.
* Non-library entries are **never** removed unless listed in `remove_skills`
  or recorded in `.organon-managed.json` and `prune_managed` is set.

Each change records the managed manifest
`<skills_dir>/.organon-managed.json` with shape
`{"schema":"organon.managed.v1","skills":["..."]}`. Hidden dot entries are
ignored by skill scanning.

### Plan ids and optimistic concurrency

`plan` never writes to targets. `plan_id` is the SHA-256 of canonical JSON
covering the normalized selection, a full snapshot of each affected target
(entries with tree hash, kind, link flag, broken flag and managed list) and the
current library digests. Changing `link_mode`, target content, the managed
manifest or library content changes `plan_id`.

`apply` requires `expected_plan_id`, re-runs the plan against current disk
state and returns `stale_plan` (HTTP 409) before writing anything if the id
differs. Pass the plan through the UI or use the same selection fields.

### Placement modes

* `copy` (default) — filtered copy (hidden files, `__pycache__`, `*.pyc` and
  inner symlinks excluded) staged in a hidden `.organon-stage-*` sibling and
  renamed into place.
* `link` — directory symlink to the canonical library skill folder.
* `auto` — links on Unix, copies on Windows.

Cloud targets (`cloud: true`, kinds `cloud_claude` and `chatgpt`) are local
staging mirrors: they always receive copies, and apply writes
`<skills_dir>/.organon-export-meta.json`. Matrix cells for cloud targets show
`exported_unverified` (`↗`) and never claim the skill is active in the cloud
app.

On Windows, creating directory symlinks needs Developer Mode or elevation.
When link creation fails, apply falls back to a filtered copy and records
`"<target>/<skill>: Symlink privilege unavailable; installed as copy"` in
`applied.warnings` instead of failing the batch.

### Lossless edits

* `add` / `update` of real folders: the existing folder is **moved** (renamed)
  into `backups/<txn_id>/items/<target>/<skill>` before the staged copy is put
  in place.
* `remove` of real folders: moved to the same backup location — never deleted.
* `update` / `remove` of links: unlink only; the recorded link target allows
  undo to recreate it.
* If any step fails mid-batch, completed operations are rolled back from the
  backups and the error is returned.

## Undo and history

`undo(txn_id)` walks the transaction in reverse and compares each entry's live
fingerprint (`absent`, `copy|<hash>`, `link|<canonical_source>|<hash>`,
`broken_link|<raw_target>`) with the fingerprint recorded right after apply.

* Matching entries are restored: `add` moves the new folder to
  `undone_new/`; `update` / `remove` move any newer folder to `replaced_new/`
  and move the backup back (or recreate the original link).
* Entries changed outside Organon are **skipped** and listed in
  `skipped_external_changes` as `"<target>/<skill>: <reason>"`. `undone` is
  `true` only when nothing was skipped. External edits are never overwritten.
* Undo is idempotent: already-restored entries are skipped silently. It
  enforces the same allowed-root check as apply.

`history` returns the latest 50 transactions, newest first. `status` and
`can_undo` are computed live: `applied` (all fingerprints still match),
`partially_modified` (at least one entry changed or missing), or `undone`.

## Collections, targets and skill templates

* `list_collections` reads `.organon/collections.json` when present; otherwise
  it returns deterministic defaults computed from the current library:
  `Full Library` (all skills) and, when at least two skills exist, `Minimal`
  (the first two sorted names).
* `save_collection` upserts a collection; names are 1–50 characters of
  letters, digits, spaces, hyphens or underscores (no path separators or
  `..`). `delete_collection` removes one by name and persists the rest.
* `save_target` validates the id slug (`[a-z0-9][a-z0-9-]*`), kind
  (`claude`, `codex`, `opencode`, `gemini`, `cursor`, `agents`, `custom`,
  `cloud_claude`, `chatgpt`), resolves relative `skills_dir` against the
  workspace and rejects paths outside allowed roots (`sandbox_violation`). It
  never creates or touches target directories. Cloud kinds default their
  `skills_dir` to `<workspace>/.organon/cloud-exports/<id>/skills`.
* `delete_target` only edits configuration; files on disk are never touched.
  Discovery merge de-duplicates targets by canonical `skills_dir`.
* `create_skill` requires a kebab-case name (lowercase `a-z`, digits, single
  hyphens, alphanumeric ends) and a non-empty description, refuses duplicates,
  and writes `SKILL.md` plus `LICENSE` (copied from `<workspace>/LICENSE` when
  present, otherwise standard MIT text).

## CLI examples

All paths below are relative. `--library` defaults to the current directory and
`--workspace` defaults to the library directory.

```text
organon hub discover --home ./home-fixture

organon hub matrix --library ./examples --workspace ./workspace --home ./home-fixture \
  --target-dirs ./workspace/claude --target-dirs ./workspace/codex

organon hub plan --target claude --skills sample-alpha,sample-gamma --link-mode copy \
  --library ./examples --workspace ./workspace --home ./home-fixture --target-dirs ./workspace/claude

organon hub apply --target claude --skills sample-alpha,sample-gamma --link-mode copy \
  --expected-plan-id <PLAN_ID> --allow-dir ./workspace \
  --library ./examples --workspace ./workspace --home ./home-fixture --target-dirs ./workspace/claude

organon hub undo --txn <TXN_ID> --allow-dir ./workspace \
  --library ./examples --workspace ./workspace --home ./home-fixture --target-dirs ./workspace/claude

organon hub history --library ./examples --workspace ./workspace --home ./home-fixture \
  --target-dirs ./workspace/claude
```

Notes:

* `--skills` takes a comma-separated complete desired library set; use
  `--collection <name>` instead of `--skills` to resolve a collection. Omit
  both for incremental mode, and use `--remove-skills a,b` to toggle entries
  off (including target-only skills). `--prune-managed` cleans managed entries
  absent from the desired list.
* `--target-dirs` is repeatable and makes the invocation stateless: only those
  directories are scanned as targets, with ids slugified from their folder
  names (duplicates get `-2`, `-3`, ...). Without `--target-dirs`, targets come
  from `<workspace>/.organon/targets.json` when present, otherwise from
  discovery under `--home` (default: user home).
* Allowed roots for `apply`/`undo` are the library, the workspace and any
  `--allow-dir` path. When targets come from discovery or a saved targets file,
  the discovery home directory is also allowed; with `--target-dirs`, add
  `--allow-dir` explicitly for directories outside the workspace.
* `hub` subcommands print plain JSON and honor the global `--out <file>` and
  `--force` flags described in the [CLI reference](CLI.md). `organon export`,
  `organon publish-github` and `organon ui` share the same `--library` /
  `--workspace` / `--allow-dir` context flags.

## Limitations and notes

* Pure safe Rust: no `unsafe` blocks. Windows junctions are classified as
  `"symlink"`; link creation falls back to copy with a recorded warning when
  the OS refuses the privilege.
* If undo needs to recreate an original dangling link and the OS refuses link
  creation for a missing target, the item is skipped and reported rather than
  silently dropped.
* Moving folders to backups uses `rename`; across volumes it falls back to a
  complete copy followed by removal of the source directory. Links are never
  moved across volumes — they are unlinked and recorded by target.
* Token counts are `bytes / 4` heuristics. Conflict detection and
  compatibility summaries are static capability checks, not model performance
  claims. Cloud targets are local export staging mirrors only.
