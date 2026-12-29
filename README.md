# Organon · Agents

**One library. Every agent.** Local-first Skill Hub and Skill Compiler in pure safe Rust, with a desktop app, loopback web console, CLI and read-only MCP tools. 一套技能库，同步到每个 Agent harness——带差异预览、回滚和能力损失说明。

![Organon Skill Hub — matrix and inspector](assets/screenshots/hub-matrix.png)

Organon is a **tool**, not a bundled skill pack: you point it at **your** skill library (folder of `<skill>/SKILL.md` packages) and your agent harness directories. `examples/` holds small public fixtures used by tests; `scripts/make_demo_workspace.py` builds a larger public demo workspace with real junctions, per-skill links, drifted copies and cloud staging mirrors.

- **Local harnesses are verified on disk.** Claude Code, `.agents` (shared), Codex, OpenCode, Gemini CLI — real content hashes and link resolution, not guesses.
- **Cloud apps are never claimed active before they are.** Claude.ai and ChatGPT targets are export staging mirrors and show `↗ Exported · Unverified` until verified inside the app.
- **Capability loss is explicit.** Scripts, references and interpreters that a target environment cannot run are listed in a degradation report and gated behind `allow_partial` before writing a bundle.

![Organon Skill Hub architecture](assets/organon-skills-hub.svg)

## What it does

| Surface / capability | What the binary and desktop app do |
|---|---|
| **Skill matrix** | Live scan of library vs. every harness target; per-skill `tree_sha256` drift detection, context cost estimate (`SKILL.md bytes / 4`, labeled heuristic), static `skill-audit` status, description-overlap heuristics |
| **Link topology** | Detects symlinks and Windows directory junctions, shared physical directories (`claude/skills` junctioned to `.agents/skills`), per-skill links to a common source, and broken links — shown separately from real copies |
| **Safe switching** | GitHub-Desktop-style staging: toggle cells or load a collection → **Preview diff** → **Apply**. Snapshot-pinned `plan_id` rejects stale applies (`stale_plan` / HTTP `409`) |
| **Lossless rollback** | Link removal unlinks **only the link** (never follows into a shared source); real directories are moved to `.organon/backups/<txn_id>/` rather than deleted; `undo` skips files modified after apply |
| **Skill Compiler** | Cross-environment capability check (`local_harness`, `cloud_code_execution`, `chat_only`) with item-level reason codes (`scripts_not_executable`, `local_path_dependency`, ...) — static capability checks, never model performance claims |
| **Exporters** | Per-skill `.zip` (folder name == `name`), Claude plugin `.zip` (`.claude-plugin/plugin.json` + `skills/<name>/` + `README` ≥40 words + `LICENSE`), GitHub marketplace folder, chat-only Markdown pack — deterministic store-mode ZIPs written in safe Rust, byte-identical across runs |
| **GitHub publish** | Writes a marketplace into an existing local git repo, stages **only** the files it wrote (`git add -- <paths>`), refuses dirty repos unless allowed, `GIT_TERMINAL_PROMPT=0`, and runs `git push` **only** with explicit `--push` (uses your local git credentials; no tokens stored) |

## Matrix status legend

| Glyph | `status` | Meaning |
|---|---|---|
| `●` | `synced` | Active on target and content hash matches library |
| `⛓` | `linked_shared` | Active via a symlink/junction or inside a directory shared with another harness (hash matches library) |
| `◐` | `drifted` | Mounted copy differs from library, or linked to different content — update available |
| `○` | `missing` | Not installed on this target |
| `!` | `broken_link` | Link exists on target but its target path is missing |
| `↗` | `exported_unverified` | Staged in cloud export mirror; **not verified** in the cloud app |
| `•` | `not_in_library` | Installed on target but not in the selected library — untouched unless explicitly removed |

## Quick start (CLI)

Prebuilt `organon` binaries are attached to [GitHub Releases](https://github.com/CaminoLSY/Organon-Agents/releases) (no Python needed), or build from source with Rust stable:

```bash
cargo build --release --manifest-path rust/Cargo.toml --locked

# 1) Inspect the matrix against any local skill directory (ad-hoc target id = folder slug).
./rust/target/release/organon hub matrix --library ./examples --target-dirs ./my-skills-claude

# 2) Preview a switch plan (read-only; target id matches the folder slug `my-skills-claude`).
./rust/target/release/organon hub plan --library ./examples --target my-skills-claude \
  --target-dirs ./my-skills-claude --skills sample-alpha,sample-gamma

# 3) Apply by passing the printed `plan_id` (and `--allow-dir` permitting writes to that folder).
./rust/target/release/organon hub apply --library ./examples --target my-skills-claude \
  --target-dirs ./my-skills-claude --skills sample-alpha,sample-gamma \
  --expected-plan-id <64-hex-plan_id> --allow-dir ./my-skills-claude
```

For an end-to-end playground with junctions, links, drift, broken links and cloud mirrors, generate the public demo workspace in any scratch folder and launch the web console against it:

```bash
python scripts/make_demo_workspace.py --out ./demo-workspace
./rust/target/release/organon ui \
  --library ./demo-workspace/library \
  --workspace ./demo-workspace \
  --allow-dir ./demo-workspace
# Prints ORGANON_UI_URL=http://127.0.0.1:<port>/?token=<token> and opens the browser.
```

`organon ui` binds **only `127.0.0.1`**, requires a random 256-bit `X-Organon-Token` session header on `/api/*`, checks `Host` against loopback names (anti DNS-rebinding), and serves a strict `default-src 'self'` CSP. In the UI click **Preview changes** to inspect a unified diff before anything touches disk:

![Review changes with unified diff before applying](assets/screenshots/plan-preview.png)

CLI subcommands added for Skill Hub (full reference: [docs/CLI.md](docs/CLI.md), [docs/HUB.md](docs/HUB.md), [docs/EXPORTS.md](docs/EXPORTS.md)):

- `hub discover | matrix | plan | apply | undo | history`
- `export --format skill_zip|plugin_zip|marketplace|markdown ...`
- `publish-github --repo-dir ... [--push]` (commit/push default to local-only and `false` for push)
- `ui [--port N] [--no-open] [--allow-dir DIR]...`

## Desktop app (Tauri 2 + React)

`desktop/` is a Tauri 2 native shell around the exact same `organon_core::api::dispatch` library used by `organon ui`. No separate backend database — state lives as JSON/JSONL transaction and collection files under `.organon/` plus move-to-backup directories, scanned live from disk.

```bash
cd desktop
npm ci
npm run build
# Native unbundled binary:
npm run tauri -- build --no-bundle
# Installer bundles (nsis on Windows, dmg on macOS, deb on Linux):
npx tauri build --bundles nsis   # Windows example
```

Details and platform prerequisites: [desktop/README.md](desktop/README.md).

### Exports and official cloud constraints

Organon's exporters implement the documented platform formats (checked against official docs, linked in [docs/EXPORTS.md](docs/EXPORTS.md)):

| Target | What Organon generates | Verified platform behavior to know |
|---|---|---|
| **Claude.ai skills / plugins** | Skill `.zip` (`<name>/SKILL.md`, folder == frontmatter `name`) or plugin `.zip` (`.claude-plugin/plugin.json`, `skills/...`, `README.md` ≥40 words, `LICENSE`) | Upload via Plugins → Add → Upload plugin at `https://claude.ai/plugins`. Common official rejection is folder name ≠ skill name — prevented by construction. Local MCP servers in plugins do not run in Claude chat. Account plugins also sync one-way to Claude Code (v2.1.273+). |
| **Claude + OpenAI GitHub Marketplace** | One folder with `.claude-plugin/marketplace.json` + `plugins/<name>/.claude-plugin/plugin.json` + `plugins/<name>/skills/...` | OpenAI officially supports `.claude-plugin/marketplace.json` and `.claude-plugin/plugin.json` alongside `.agents/plugins/marketplace.json`, so one tree imports into both Claude git marketplaces and ChatGPT workspace marketplaces. |
| **OpenAI Workspace Marketplace** | Above `claude` format, or native `codex` format (`.agents/plugins/marketplace.json` with `source: {source: "local", path: "./plugins/..."}` + `.codex-plugin/plugin.json`) | Requires **Workspace Admin**. Supports `Path` subdirectory and branch/tag/commit. Default sync is daily (plus manual sync); initial import can take up to an hour — not instantaneous. Sync does not auto-connect apps. |
| **ChatGPT Skills upload** | Per-skill `.zip` | Official docs list Business / Enterprise / Healthcare / Edu plans. Uploads are scanned into Installed / Needs Review / Blocked — so Organon labels staged exports `Exported · Unverified`, never Active. |

Preview of an export with scripts headed to a chat-only environment (nothing is written until `allow_partial: true`):

![Export capability check and explicit degradation gate](assets/screenshots/export-degradation.png)

## MCP server (10 tools — writes never exposed)

```json
{"mcpServers": {"organon": {"command": "organon", "args": ["mcp", "--root", ".", "--library", "./my-skill-library"]}}}
```

- **Read-only Skill Hub additions (3)**: `organon_search_skills` (keyword search over library names/descriptions/bodies), `organon_get_skill` (`SKILL.md` + reference list with byte cap and `..` sandbox), `organon_hub_matrix` (read-only matrix snapshot). Default library = `--root`.
- **Original audited tools (7)**: `organon_eval_stats`, `organon_two_by_two`, `organon_table_probe`, `organon_skill_audit`, `organon_context_pack`, `organon_handoff_create`, `organon_resume`.
- Applying switches, exporting files and pushing git are **intentionally not MCP tools** — a model connected over MCP can read skills and receipts, never rewrite harness directories or push to GitHub.

## Context, runtime and exact tools (secondary)

The original receipt-verified execution layer ships in the same binary and MCP server ([docs/CLI.md](docs/CLI.md)):

| Area | What it does |
|---|---|
| **Cross-harness handoff** | `context-pack` (byte-budgeted bundles with explicit omission accounting and `packet_id`); `handoff-create` / `resume` (`organon.handoff.v1` content-addressed handoffs separating verified findings from open questions, SHA-256-pinned artifacts, drift check `clean` vs `drifted`) |
| **Policy-gated runtime** | `runtime run` / `runtime session` execute only built-in tools under `allowed_tools`, quotas, path prefixes and byte budgets (no shell, no network); `runtime-verify` checks hash-chained traces with `--re-execute` replay |
| **Exact & streaming tools** | `BigRational` reliability / Holm / BH / e-values, two-by-two bounds, `O(distinct keys)` streaming CSV join audit (`table-probe`) — every result sealed with a SHA-256 receipt (`input_sha256`, `result_sha256`) |

`table-probe` on `500,000` CSV rows (`7` receipt-verified trials; Rust and Python `result_sha256` asserted identical — [summary.json](benchmarks/results/summary.json), [trials.csv](benchmarks/results/trials.csv)): median Python reference `1.737s` vs. Rust CLI subprocess `0.423s` (`4.11×`, subprocess start-up included in Rust figure).

![Table-probe benchmark](benchmarks/results/table_probe_speedup.png)

## Prebuilt binaries and checksums

`release-binaries.yml` builds on tags and attaches deterministic archives + sidecars + `SHA256SUMS.txt`:

| Artifact | Target / platform |
|---|---|
| `organon-x86_64-unknown-linux-gnu.tar.gz` | Linux CLI (`ubuntu-latest`) |
| `organon-x86_64-pc-windows-msvc.zip` | Windows CLI (`windows-latest`) |
| `organon-aarch64-apple-darwin.tar.gz` / `organon-x86_64-apple-darwin.tar.gz` | macOS CLI (Apple Silicon and Intel cross-builds; native smoke test where runner arch matches) |
| Desktop installers (`Organon_*.exe` NSIS, `Organon_*.dmg`, `Organon_*.deb`) | Windows x64, macOS Apple Silicon, Linux x86_64 — checksums in `SHA256SUMS-desktop.txt` |

```bash
sha256sum -c SHA256SUMS.txt        # Linux
shasum -a 256 -c SHA256SUMS.txt    # macOS
```

On Windows verify with `Get-FileHash <file> -Algorithm SHA256`.

## Skill Hub & Compiler benchmark

Measured on a release binary (`v0.2.0`, Windows 11 x86_64, 7 trials, median; **subprocess wall times including process start-up**) on a fresh public demo workspace per trial (14 library skills, 7 targets — 5 local, 2 cloud). `undo` is asserted to restore the exact pre-apply target tree digest on every trial, and exported ZIPs must be byte-identical across all 7 trials and pass `zipfile.testzip()` ([skill_hub_summary.json](benchmarks/results/skill_hub_summary.json), [bench_skill_hub.py](benchmarks/bench_skill_hub.py)):

| Operation (end-to-end CLI subprocess wall time) | Median | Min–Max |
|---|---:|---:|
| `hub matrix` (14 skills × 7 targets: SHA-256, link topology, static audit) | 92.0 ms | 89.0–95.2 ms |
| `hub plan` (5-skill switch on 1 target) | 30.2 ms | 28.6–30.8 ms |
| `hub apply` (backup + atomic switch of 5 skills) | 86.6 ms | 84.1–90.7 ms |
| `hub undo` (restores pre-apply tree byte-for-byte: verified 7/7) | 119.7 ms | 113.4–123.0 ms |
| `export` `skill_zip` (4 skills; deterministic across 7/7 trials) | 35.2 ms | 34.3–36.7 ms |
| `export` `plugin_zip` (4 skills; deterministic across 7/7 trials) | 27.9 ms | 27.1–28.5 ms |

Reproduce with `python benchmarks/bench_skill_hub.py --trials 7` (`ORGANON_BIN` or `--binary` selects the binary).

## CI and tests

GitHub Actions (`ci.yml`, SHA-pinned actions):

- `check` (Ubuntu): `ruff check .`, Python repository/link/audit/packaging tests.
- `rust` (Ubuntu, Windows, macOS): `cargo fmt --check` and `clippy -D warnings` on Ubuntu, `cargo test --locked`, release binary build, then MCP + Hub CLI + export + loopback web integration tests against the release binary on all three OSes.
- `desktop` (Ubuntu, Windows, macOS): `npm ci`, `tsc --noEmit` typecheck, and real Tauri 2 native binary compilation (`tauri build --no-bundle`) linking `organon_core`.

MIT License ([LICENSE](LICENSE)).
