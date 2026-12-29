# Organon Desktop 鈥?React + TypeScript + Tauri 2

**One library. Every agent.** This folder holds the single web UI used by both of Organon's clients:

- **HTTP mode (`organon ui`)** 鈥?the Rust web server embeds the Vite build (`dist/index.html`, `dist/app.js`, `dist/app.css`) and serves it at `http://127.0.0.1:<port>/?token=<token>`.
- **Native desktop mode (Tauri 2)** 鈥?`src-tauri/` wraps the same bundle in a native window. The frontend calls one IPC command, `api_request(method, path, body)`, which returns `{status, data}` on success or `{status, error, message}` on failure with the same status mapping as the HTTP server (`stale_plan` 鈫?409, `not_found` 鈫?404, `sandbox_violation` 鈫?403, anything else 鈫?400).

The binding API contract lives in `../docs/API_CONTRACT.md`.

## Layout

```
desktop/
  index.html            Vite entry document
  vite.config.ts        emits exactly dist/index.html + dist/app.js + dist/app.css
  tsconfig.json         strict TypeScript, no emit (Vite transpiles)
  package.json          react 19, @tauri-apps/api 2, vite 7, @tauri-apps/cli 2
  src/
    main.tsx            React root
    App.tsx             shell state, staging, plan/apply/undo, shortcuts, palette items
    api.ts              unified transport (Tauri IPC + browser fetch, token handling)
    types.ts            JSON shapes mirroring the API contract
    format.ts           status glyphs/labels, staging math, formatters
    hooks.ts            Escape overlay stack, clipboard, ids
    icons.tsx           inline SVG icon set
    styles.css          bespoke design system (light + dark themes, all components)
    components/         Sidebar, TopBar, MatrixTable, SkillInspector, StagingBar,
                        PlanDrawer, CommandPalette, Modal/ConfirmModal, ToastHost,
                        NewSkillModal, NewCollectionModal
    pages/              SkillsPage, ExportPage, TargetsPage
  src-tauri/
    Cargo.toml          organon-desktop crate (lib + bin), depends on ../../rust
    Cargo.lock          committed lockfile for reproducible desktop builds
    build.rs            tauri-build
    tauri.conf.json     product name "Organon", window 1360x900 (min 1040x700)
    capabilities/       default capability (core:default only, no plugins)
    icons/              32x32.png, 128x128.png, icon.png (512), icon.ico (multi-size)
    src/main.rs         thin binary entry (windows_subsystem = "windows" in release)
    src/lib.rs          HubContext setup + api_request command + run()
```

## Build & run

Prerequisites: Node.js 20.19+ (tested on Node 24) and npm; Rust stable with Cargo (MSVC toolchain on Windows).

```bash
npm ci
npm run typecheck
npm run build                              # -> dist/{index.html,app.js,app.css}
npm run tauri -- build --no-bundle      # native release binary, skips installer bundling
```

- The Tauri CLI runs `beforeBuildCommand` (`npm run build`) automatically, then compiles `organon-desktop` against the `organon-tools` crate in `../rust`.
- Default binary output: `src-tauri/target/release/organon-desktop` (`organon-desktop.exe` on Windows). Set `CARGO_TARGET_DIR` to relocate it.
- `npm run dev` starts Vite on `http://localhost:1420` for UI-only iteration; API calls are same-origin, so use `organon ui` or a Tauri build when you need live data.
- The native shell reads `ORGANON_LIBRARY_DIR` and `ORGANON_WORKSPACE_DIR` (see below), so you can point a built binary at any workspace.

### Build output contract

`vite.config.ts` uses `base: './'`, fixed entry/asset names, a single inlined chunk and a tiny post-plugin that guarantees `dist/index.html` references `./app.js` and `./app.css`. `rust/build.rs` embeds exactly those three files with `include_str!`, so `desktop/dist/` must contain **only**:

```
dist/index.html
dist/app.js
dist/app.css
```

Never commit `dist/` or `node_modules/` (see `.gitignore`); both are rebuilt from `package-lock.json`.

### Platform requirements for the native shell

| Platform | Requirements |
| --- | --- |
| Windows 10/11 | WebView2 Runtime (preinstalled on current Windows 11), MSVC Build Tools with the C++ workload and a Windows SDK |
| macOS | Xcode Command Line Tools (WebKit ships with the OS) |
| Linux | `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev`, `patchelf`, `pkg-config`, `build-essential` |

### CI notes

- **Web checks (any runner):** inside `desktop/` run `npm ci`, `npm run typecheck`, `npm run build`; assert `dist/` has exactly the three files above.
- **Desktop binaries:** matrix on `windows-latest`, `macos-latest`, `ubuntu-22.04` (install the Linux packages above first). Inside `desktop/` run `npm ci` then `npm run tauri -- build --no-bundle` for a raw binary, or `npm run tauri -- build` for installers. Tauri CLI is already a devDependency 鈥?no global `cargo install tauri-cli` needed.
- Cache Cargo (`~/.cargo`) and `desktop/src-tauri/target` keyed on `desktop/src-tauri/Cargo.lock` plus `rust/Cargo.lock`.
- The release binary embeds `desktop/dist` at compile time, so the frontend must be built before `cargo build` (Tauri's `beforeBuildCommand` handles this).

## Native shell context (`src-tauri/src/lib.rs`)

At startup `build_hub_context()` constructs the shared `HubContext` once and registers it with `app.manage(ctx)`; `api_request` receives it as `tauri::State<'_, HubContext>` and forwards to `organon_core::api::dispatch`.

| Setting | Resolution |
| --- | --- |
| `library_dir` | `ORGANON_LIBRARY_DIR` when set; else `<cwd>/examples` if that folder exists; else `<cwd>` |
| `workspace_dir` | `ORGANON_WORKSPACE_DIR` when set; else `<cwd>` |
| `targets` | `<workspace>/.organon/targets.json` when present; else `organon_core::hub::discover_targets(home)` |
| `allowed_roots` | `library_dir` and `workspace_dir` (via `HubContext::new`) plus the canonical user home directory, so harness targets discovered under home can receive switches; any other path is rejected with `sandbox_violation` |

`USERPROFILE` (Windows) or `HOME` (Unix) locates the home directory. Relative `skills_dir` entries in `targets.json` are resolved against `workspace_dir`. `api_request` returns `{"status": 200, "data": ...}` on success and `{"status": <code>, "error": "<code>", "message": "..."}` on failure using the status mapping above.

No Tauri plugins are used; `capabilities/default.json` grants only `core:default` for the main window.

## Frontend notes

### Transport (`src/api.ts`)

- Browser mode reads `?token=` once, stores it in `sessionStorage` under `organon_token`, then removes the query via `history.replaceState` (path preserved). Every `/api/*` request sends `X-Organon-Token`.
- Tauri mode is detected with `'__TAURI_INTERNALS__' in window` and routed through `invoke('api_request', { method, path, body })`. `@tauri-apps/api/core` is safe to import in a plain browser: `invoke` only touches `window.__TAURI_INTERNALS__` when called.
- Both paths throw `ApiError { status, code, message }`, so views treat HTTP and IPC failures identically.

### Screens

- **Skills** 鈥?filter pills (All / Updates / Conflicts / Broken links), local text filter (`/` shortcut), cloud-column toggle, collection loader, and a matrix of skills 脳 targets rendered from `matrix_rows[].per_target[targetId]` objects (`status`, `glyph`, `entry_kind`, `detail`, `in_selection`).
  - Clicking a cell only stages a toggle. Staged cells show a dashed ring and a `+ Add` / `鈭?Off` preview; nothing is written until you review and apply.
  - `Preview changes` converts staged cells into a multi-target `{changes: [{target_id, skills, remove_skills, prune_managed, link_mode}], link_mode}` request and opens the plan drawer: per-target actions, diff blocks, warnings, safety flags and the `plan_id`.
  - `Apply changes` sends `{selection: plan.selection, expected_plan_id: plan.plan_id}`. A `409 / stale_plan` response triggers a warning toast and an automatic re-plan (never an automatic apply); success shows an `Undo` action in the toast that calls `/api/undo`.
  - The inspector loads `/api/skill-detail` for the selected skill: context-cost estimate (SKILL.md bytes / 4 heuristic), targets, compatibility per target class with collapsible degradations, static conflicts and audit findings, and quick staging actions.
- **Export & Cloud** 鈥?Skill ZIPs, Claude plugin ZIP, GitHub marketplace folder (Claude + OpenAI compatible, or native Codex), Markdown instructions pack, and Git publish (commit on by default, push explicitly opt-in with a warning, `allow_dirty` opt-in). Any response with `needs_confirmation: true` shows every degradation and requires an explicit acknowledgement before re-sending with `allow_partial: true`. Results list files, sizes, SHA-256 hashes, import instructions and copyable official URLs (`https://claude.ai/plugins`, `https://chatgpt.com/plugins`); URLs are copied rather than navigated so the Tauri webview never leaves the app.
- **Targets** 鈥?auto-discovery (`/api/targets/discover`), project-scoped presets, shared-directory topology panel, per-target context-budget bars, custom target form, and removal with a confirm modal that states skill files are never deleted.
- **Global** 鈥?command palette (`Ctrl/鈱?K`, arrows + Enter, `Esc`), toast stack (max 4, auto-dismiss), custom confirm modals (never `window.confirm`), light/dark theme persisted in `localStorage`, loading skeletons and a retryable error view that explains the session-token case on HTTP 401.

## Verification

```bash
npm run typecheck
npm run build
node -e "const fs=require('fs');const f=fs.readdirSync('dist').sort();console.log(f);if(JSON.stringify(f)!==JSON.stringify(['app.css','app.js','index.html']))process.exit(1)"
npm run tauri -- build --no-bundle
```

For a live check without the desktop shell, build the Rust binary with the `ui` subcommand and run `organon ui --no-open` from a workspace, then open the URL it prints.
