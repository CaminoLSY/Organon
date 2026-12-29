# Organon · Agents

**One library. Every agent.** A calm, local-first Skill Hub and Skill Compiler in pure safe Rust — native desktop app, loopback web console, CLI and read-only MCP tools. 一套技能库，安静整洁地同步到每个 Agent harness：先预览、可回滚、能力损失说清楚。

![Organon — calm skill library list view](assets/screenshots/hub-library.png)

Organon is a **tool**, not a bundled skill pack: point it at **your** skill library (a folder of `<skill>/SKILL.md` packages) and your agent harness directories. `examples/` holds small public fixtures for tests; `scripts/make_demo_workspace.py` builds a public demo workspace (only generic fixture skills) with real junctions, per-skill links, drifted copies and cloud staging mirrors.

- **List first, matrix when you need it.** The home view answers three questions per skill — what it is, what it does, how many local apps use it. Click `⊞` for the professional `✓` / `–` matrix. Token counts, hashes, paths and link types live inside detail dialogs, never on the front page.
- **Local harnesses are verified on disk.** Claude Code, `.agents` (shared), Codex, OpenCode, Gemini CLI — real content hashes and link resolution, not guesses.
- **Cloud apps are never claimed active before they are.** Claude.ai and ChatGPT export targets are staging mirrors, kept separate from verified local switches until confirmed inside the app.
- **Capability loss is explicit.** Incompatible scripts or runtimes stop export before any file is written until you explicitly confirm what gets omitted.

![Organon Skill Hub architecture](assets/organon-skills-hub.svg)

## Design principles

Calm, warm, precise — complex underneath, simple on the surface. Both light and dark themes are designed with equal care (`#FFFEFA` paper, `#A04B31` restrained terracotta accent; `#222220` dark paper, Georgia serif brand mark, system sans body so everything works offline under a strict CSP).

![Organon dark theme](assets/screenshots/dark-mode.png)

The ten design principles and Organon visual tokens are documented in [docs/DESIGN.md](docs/DESIGN.md). Opening a skill slides out a non-modal detail drawer on the right (closing with `Esc` returns to the clean single column); staged edits gather in a quiet bottom dock with `预览变更` and one-click undo. The two home views:

| 列表视图（默认首页） | 专业矩阵视图（`⊞` 一键切换） |
|---|---|
| 回答「这是什么、有什么用、启用在哪几个应用」；收藏、分组（Collections）与 `Ctrl K` 搜索都在这里。 | 干净的 `✓` / `–` 勾选矩阵，适合批量开关；共享目录、版本差异与云端暂存如实标注、按需查看。 |

| 专业矩阵（批量勾选） | 右侧非模态详情抽屉（按需展开、Esc 回到单栏） |
|---|---|
| ![Professional matrix view](assets/screenshots/hub-matrix.png) | ![Skill detail drawer](assets/screenshots/detail-drawer.png) |

## What it does (backend & safety guarantees)

| Capability | What the core and desktop app do |
|---|---|
| **Safe switching** | Toggle switches in a skill's detail dialog or cells in the matrix — nothing touches disk yet. **预览变更** shows plain-language changes (diffs one click away) → **应用更改**. Snapshot-pinned `plan_id` rejects stale applies (`stale_plan` / HTTP `409`) and refreshes the preview instead of silently applying |
| **Lossless rollback** | Link removal unlinks **only the link** (never follows into a shared source); real directories are moved to `.organon/backups/<txn_id>/` rather than deleted; **撤销** (`undo`) skips files modified after apply. Backups are moves, not copies plus deletes |
| **Link topology** | Detects symlinks and Windows directory junctions, shared physical directories (`claude/skills` junctioned to `.agents/skills`), per-skill links to a common source, and broken links — and explains shared folders in plain language in the UI |
| **Skill Compiler** | Cross-environment capability check (`local_harness`, `cloud_code_execution`, `chat_only`) with item-level reason codes — static capability checks, never model performance claims |
| **Exporters** | Per-skill `.zip` (folder name == `name`), Claude plugin `.zip` (`.claude-plugin/plugin.json` + `skills/<name>/` + `README` ≥40 words + `LICENSE`), GitHub marketplace folder (one `.claude-plugin` tree works for both Claude and OpenAI Workspace import, plus native `.agents` Codex format), chat-only Markdown pack — deterministic store-mode ZIPs written in pure safe Rust |
| **GitHub publish** | Writes a marketplace into an existing top-level local git repo, stages **only** the files it wrote (`git add -- <paths>`), refuses dirty repos unless allowed, `GIT_TERMINAL_PROMPT=0`, and runs `git push` **only** when explicitly opted in (uses your local git credentials; no tokens stored) |

CLI/MCP matrix responses expose machine statuses (`synced`, `linked_shared`, `drifted`, `missing`, `broken_link`, `exported_unverified`, `not_in_library`); full glyph/status mapping is in [docs/HUB.md](docs/HUB.md).

## Quick start (CLI and web console)

Prebuilt `organon` binaries and desktop installers are attached to [GitHub Releases](https://github.com/CaminoLSY/Organon-Agents/releases), or build from source with Rust stable:

```bash
cargo build --release --manifest-path rust/Cargo.toml --locked

# 1) Inspect the matrix JSON against any local skill directory (ad-hoc target id = folder slug).
./rust/target/release/organon hub matrix --library ./examples --target-dirs ./my-skills-claude

# 2) Preview a switch plan (read-only; target id matches the folder slug `my-skills-claude`).
./rust/target/release/organon hub plan --library ./examples --target my-skills-claude \
  --target-dirs ./my-skills-claude --skills sample-alpha,sample-gamma

# 3) Apply by passing the printed `plan_id` (and `--allow-dir` permitting writes to that folder).
./rust/target/release/organon hub apply --library ./examples --target my-skills-claude \
  --target-dirs ./my-skills-claude --skills sample-alpha,sample-gamma \
  --expected-plan-id <64-hex-plan_id> --allow-dir ./my-skills-claude
```

For an end-to-end playground with junctions, links, drift and cloud mirrors, generate the public demo workspace in a scratch folder and launch the web console against it:

```bash
python scripts/make_demo_workspace.py --out ./demo-workspace
./rust/target/release/organon ui \
  --library ./demo-workspace/library \
  --workspace ./demo-workspace \
  --allow-dir ./demo-workspace
# Prints ORGANON_UI_URL=http://127.0.0.1:<port>/?token=<token> and opens the browser.
```

`organon ui` binds **only `127.0.0.1`**, requires a random 256-bit `X-Organon-Token` header on `/api/*`, checks `Host` against loopback names (anti DNS-rebinding), and serves a strict `default-src 'self'` CSP. Every batch change goes through **预览变更** before touching disk:

![Change preview with progressive disclosure diffs](assets/screenshots/plan-preview.png)

CLI subcommands for Skill Hub (full reference: [docs/CLI.md](docs/CLI.md), [docs/HUB.md](docs/HUB.md), [docs/EXPORTS.md](docs/EXPORTS.md)):

- `hub discover | matrix | plan | apply | undo | history`
- `export --format skill_zip|plugin_zip|marketplace|markdown ...`
- `publish-github --repo-dir ... [--push]` (`--push` default `false`)
- `ui [--port N] [--no-open] [--allow-dir DIR]...`

## Desktop app (Tauri 2 + React)

`desktop/` is a Tauri 2 native shell around the exact same `organon_core::api::dispatch` library used by `organon ui`. No separate database — collections, targets and transaction backups live as JSON files under `.organon/` plus live filesystem scans.

```bash
cd desktop
npm ci
npm run build
npm run tauri -- build --no-bundle   # native release binary
npx tauri build --bundles nsis       # installer bundles: nsis (Windows), dmg (macOS), deb (Linux)
```

Details and platform prerequisites: [desktop/README.md](desktop/README.md).

### Exports and official cloud constraints

Organon's exporters implement the documented platform formats (verified against official docs, linked in [docs/EXPORTS.md](docs/EXPORTS.md)):

| Target | What Organon generates | Verified platform behavior to know |
|---|---|---|
| **Claude.ai skills / plugins** | Skill `.zip` (`<name>/SKILL.md`, folder == frontmatter `name`) or plugin `.zip` (`.claude-plugin/plugin.json`, `skills/...`, `README.md` ≥40 words, `LICENSE`) | Upload via Plugins → Add → Upload plugin at `https://claude.ai/plugins`. Common official rejection is folder name ≠ skill name — prevented by construction. Local MCP servers in plugins do not run in Claude chat. Account plugins also sync one-way to Claude Code (v2.1.273+). |
| **Claude + OpenAI GitHub Marketplace** | One folder with `.claude-plugin/marketplace.json` + `plugins/<name>/.claude-plugin/plugin.json` + `plugins/<name>/skills/...` | OpenAI officially supports `.claude-plugin/marketplace.json` and `.claude-plugin/plugin.json` alongside `.agents/plugins/marketplace.json`, so one tree imports into both Claude git marketplaces and ChatGPT workspace marketplaces. |
| **OpenAI Workspace Marketplace** | Above `claude` format, or native `codex` format (`.agents/plugins/marketplace.json` with `source: {source: "local", path: "./plugins/..."}` + `.codex-plugin/plugin.json`) | Requires **Workspace Admin**. Supports `Path` subdirectory and branch/tag/commit. Default sync is daily (plus manual sync); initial import can take up to an hour — not instantaneous. Sync does not auto-connect apps. |
| **ChatGPT Skills upload** | Per-skill `.zip` | Official docs list Business / Enterprise / Healthcare / Edu plans. Uploads are scanned into Installed / Needs Review / Blocked — so Organon never labels staged exports as Active. |

If an export would omit incompatible scripts, Organon refuses to write files until you confirm explicitly:

![Explicit export degradation confirmation](assets/screenshots/export-degradation.png)

## MCP server (10 tools — writes never exposed)

```json
{"mcpServers": {"organon": {"command": "organon", "args": ["mcp", "--root", ".", "--library", "./my-skill-library"]}}}
```

- **Read-only Skill Hub additions (3)**: `organon_search_skills`, `organon_get_skill` (`SKILL.md` + reference list with byte cap and `..` sandbox), `organon_hub_matrix` (read-only matrix snapshot). Library root is `--library` or defaults to `--root`.
- **Original audited tools (7)**: `organon_eval_stats`, `organon_two_by_two`, `organon_table_probe`, `organon_skill_audit`, `organon_context_pack`, `organon_handoff_create`, `organon_resume`.
- Applying switches, exporting files and pushing git are **intentionally not MCP tools** — a model connected over MCP can read skills and receipts, never rewrite harness directories or push to GitHub.

## Context, runtime and exact tools (secondary)

The original receipt-verified execution layer ships in the same binary and MCP server ([docs/CLI.md](docs/CLI.md)):

| Area | What it does |
|---|---|
| **Cross-harness handoff** | `context-pack` (byte-budgeted bundles with explicit omission accounting and `packet_id`); `handoff-create` / `resume` (`organon.handoff.v1` content-addressed handoffs separating verified findings from open questions, SHA-256-pinned artifacts, drift check `clean` vs `drifted`) |
| **Policy-gated runtime** | `runtime run` / `runtime session` execute only built-in tools under `allowed_tools`, quotas, path prefixes and byte budgets (no shell, no network); `runtime-verify` checks hash-chained traces with `--re-execute` replay |
| **Exact & streaming tools** | `BigRational` reliability / Holm / BH / e-values, two-by-two bounds, `O(distinct keys)` streaming CSV join audit (`table-probe`) — every computational result sealed with a SHA-256 receipt (`input_sha256`, `result_sha256`) |

`table-probe` on `500,000` CSV rows (`7` receipt-verified trials; Rust and Python `result_sha256` asserted identical — [summary.json](benchmarks/results/summary.json), [trials.csv](benchmarks/results/trials.csv)): median Python reference `1.737s` vs. Rust CLI subprocess `0.423s` (`4.11×`, subprocess start-up included in Rust figure).

![Table-probe benchmark](benchmarks/results/table_probe_speedup.png)

## Prebuilt binaries and checksums

`release-binaries.yml` builds on tags and attaches deterministic CLI archives + sidecars + `SHA256SUMS.txt`, plus desktop installers with `SHA256SUMS-desktop.txt`:

| Artifact | Target / platform |
|---|---|
| `organon-x86_64-unknown-linux-gnu.tar.gz` | Linux CLI (`ubuntu-latest`) |
| `organon-x86_64-pc-windows-msvc.zip` | Windows CLI (`windows-latest`) |
| `organon-aarch64-apple-darwin.tar.gz` / `organon-x86_64-apple-darwin.tar.gz` | macOS CLI (Apple Silicon native and Intel cross-build; native smoke test where runner arch matches, `lipo`/`file` verified on all) |
| Desktop installers (`Organon_*.exe` NSIS, `Organon_*.dmg`, `Organon_*.deb`) | Windows x64, macOS Apple Silicon, Linux x86_64 — checksums in `SHA256SUMS-desktop.txt` |

```bash
sha256sum -c SHA256SUMS.txt        # Linux
shasum -a 256 -c SHA256SUMS.txt    # macOS
```

On Windows verify with `Get-FileHash <file> -Algorithm SHA256`.

## Skill Hub & Compiler benchmark

Measured on a release binary (`v0.3.0`, Windows 11 x86_64, 7 trials, median; **subprocess wall times including process start-up**) on a fresh public demo workspace per trial (14 library skills, 7 targets — 5 local, 2 cloud). `undo` is asserted to restore the exact pre-apply target tree digest on every trial, and exported ZIPs must be byte-identical across all 7 trials and pass `zipfile.testzip()` ([skill_hub_summary.json](benchmarks/results/skill_hub_summary.json), [bench_skill_hub.py](benchmarks/bench_skill_hub.py)):

| Operation (end-to-end CLI subprocess wall time) | Median | Min–Max |
|---|---:|---:|
| `hub matrix` (14 skills × 7 targets: SHA-256, link topology, static audit) | 132.2 ms | 110.3–196.7 ms |
| `hub plan` (5-skill switch on 1 target) | 40.8 ms | 34.1–1043.6 ms |
| `hub apply` (backup + atomic switch of 5 skills) | 116.1 ms | 109.1–137.6 ms |
| `hub undo` (restores pre-apply tree byte-for-byte: verified 7/7) | 162.6 ms | 148.5–194.5 ms |
| `export` `skill_zip` (4 skills; deterministic across 7/7 trials) | 45.8 ms | 42.4–47.4 ms |
| `export` `plugin_zip` (4 skills; deterministic across 7/7 trials) | 36.3 ms | 31.8–39.4 ms |

Reproduce with `python benchmarks/bench_skill_hub.py --trials 7` (`ORGANON_BIN` or `--binary` selects the binary).

## CI and tests

GitHub Actions (`ci.yml`, SHA-pinned actions):

- `check` (Ubuntu): `ruff check .`, Python repository/link/audit/packaging tests.
- `rust` (Ubuntu, Windows, macOS): `cargo fmt --check` and `clippy -D warnings` on Ubuntu, `cargo test --locked`, release binary build, then MCP + Hub CLI + export + loopback web integration tests against the release binary on all three OSes.
- `desktop` (Ubuntu, Windows, macOS): `npm ci`, `tsc --noEmit` typecheck, and real Tauri 2 native binary compilation (`tauri build --no-bundle`) linking `organon_core`.

MIT License ([LICENSE](LICENSE)).
