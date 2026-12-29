# Organon Desktop — React + TypeScript + Tauri 2

**One library. Every agent.** Calm, warm, local-first interface shared by both Organon clients:

- **HTTP mode (`organon ui`)**: the Rust web server embeds the Vite build (`dist/index.html`, `dist/app.js`, `dist/app.css`) and serves it at `http://127.0.0.1:<port>/?token=<token>`.
- **Native desktop mode (Tauri 2)**: `src-tauri/` wraps the same bundle in a native window. The frontend calls one IPC command, `api_request(method, path, body)`, which returns `{status, data}` on success or `{status, error, message}` on failure with the same status mapping as HTTP (`stale_plan` -> 409, `not_found` -> 404, `sandbox_violation` -> 403, anything else -> 400).

- Shared API contract: [../docs/API_CONTRACT.md](../docs/API_CONTRACT.md).
- Visual system and ten design principles: [../docs/DESIGN.md](../docs/DESIGN.md).
- Product model (Library ≠ Apps ≠ Environments, toggle semantics, staged vision): [../docs/PRODUCT_MODEL.md](../docs/PRODUCT_MODEL.md).

## Design at a glance

- **List view is the default home (`技能库`) — no misleading global enable tabs**: each row shows skill icon, name, one-line description and how many physical local storage directories contain it (`N 个应用` / `未安装`). Warm neutral palette (`#FFFEFA` paper, `#F6F5F0` sidebar, `#A04B31` terracotta accent used only for favorite stars, focus rings and attention notes) with equal care given to dark mode (`#222220` / `#1B1B19`). An anomaly bar appears only when skills drifted from library versions; `已启用 / 未启用` tabs appear only inside a specific app's scope.
- **Apps page (`应用`)**: one row per physical storage group (shared directories like `claude/skills` junctioned to `.agents/skills` are merged via union-find in `model.ts`, written once, with sharing impact explained). Cloud staging targets (`Claude.ai`, `ChatGPT`) are listed separately and never counted as verified active.
- **Pure, risk-proportional toggles**: single switches (app page or detail drawer) apply immediately through `/api/toggle` with `add_skills` / `remove_skills` (never touching unrelated drifted skills) and show one-click `撤销`. Batch matrix edits (`⊞`) stage into a bottom dock (`预览变更` -> `应用更改`); explicit version refreshes (`update_skills`, e.g. post-save `同步到这些应用`) always preview. Snapshot-pinned `plan_id` rejects stale applies (`409`).
- **Skill Studio editor (`EditorPage.tsx`)**: full-page editor (not a modal) for `description`, Markdown body (`编辑 / 分栏 / 预览`, formatting toolbar, safe React-only `markdown.tsx` preview with zero `innerHTML`) and package text files (`references/`, `scripts/`, new-file allowlist, staged removable files). `Ctrl+S` save (backed up server-side, snapshot-checked `409` conflict resolution), `版本记录` restore (itself undoable), local display-name aliases in `localStorage` (never touching upstream folder/frontmatter `name`), unsaved-leave navigation guard (`继续编辑` / `放弃修改` / `保存并离开`).
- **Right detail drawer on demand**: non-modal right drawer with one switch per storage group, local alias field, collapsible cloud-export staging, dependencies/compatibility, version history and technical metadata; `Esc` closes and restores focus.
- **Progressive settings & history**: `设置` (`Ctrl+,`, `SettingsDialog.tsx`) with settings search, `浅色 / 深色 / 跟随系统` theme, `简洁展示 / 开发者详情` progressive disclosure switch, shortcut reference and copyable MCP config. Sidebar `最近变更` (`HistoryDialogs.tsx`) lists real backend transactions with safe undo.
- **Spatial chrome**: sticky top bar inside `.wrap` with sidebar toggle, current crumb, and quiet `导出` / theme icon buttons; sidebar `+ 添加技能` (`新建技能` default, or `导入本地文件夹`), `技能库`, `应用`, `我的收藏`, `分组` (Collections, Unicode names allowed), footer `最近变更` and `设置` and one identity row.

## Layout

```text
desktop/
  index.html            Vite entry document
  vite.config.ts        emits exactly dist/index.html + dist/app.js + dist/app.css
  tsconfig.json         strict TypeScript, no emit (Vite transpiles)
  package.json          react 19, @tauri-apps/api 2, vite 7, @tauri-apps/cli 2
  src/
    main.tsx            React root
    App.tsx             shell state, sections, favorites, pure toggles + batch staging, shortcuts, unsaved guard
    model.ts            storage-group union-find, scoped filtering/sorting, local aliases, UiPrefs persistence
    markdown.tsx        safe offline Markdown -> React element renderer (no dangerouslySetInnerHTML)
    visuals.tsx         visual grammar: HelpDot tooltips, CoverageBar, ShareDiagram, EnvPills, matrix glyphs & legend, DiffStat
    EditorPage.tsx      full-page Skill Studio editor (tabs, toolbar, split/preview, Ctrl+S, 409 conflict UI)
    SettingsDialog.tsx  settings center with search, theme mode, developer details, shortcuts & MCP config
    HistoryDialogs.tsx  Recent-changes history dialog (undo transactions) & per-skill version-backup dialog
    api.ts              unified transport (Tauri IPC + browser fetch, session token handling)
    types.ts            TypeScript JSON shapes mirroring the API contract
    components.tsx      native <dialog> wrapper, Switch, byte formatting, clipboard helper
    DetailDrawer.tsx    non-modal right skill detail drawer (merged storage switches, alias, <details>)
    PreviewDialog.tsx   change preview dialog (plain summary, expandable diffs, apply)
    Dialogs.tsx         AddSkill (create/import), NewCollection, Export & Git publish, Targets, Search (Ctrl K)
    icons.tsx           monochrome 1.65px stroke SVG icon set, brand mark, deterministic icon mapping
    styles.css          calm token-based CSS system (~36 KB, light + dark + system theme, responsive breakpoints)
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
npm run tauri -- build --no-bundle         # native release binary (note the single `--` before `build`)
npx tauri build --bundles nsis             # optional installer bundles (nsis / dmg / deb)
```

- The Tauri CLI runs `beforeBuildCommand` (`npm run build`) automatically, then compiles `organon-desktop` against `organon-tools` in `../rust`.
- Default binary output: `src-tauri/target/release/organon-desktop` (`organon-desktop.exe` on Windows). Set `CARGO_TARGET_DIR` to relocate it.
- Never commit `dist/` or `node_modules/` (ignored by `.gitignore`); `Cargo.lock` and `package-lock.json` are committed.

### Build output contract

`vite.config.ts` uses `base: './'`, fixed entry/asset names, one inlined chunk and a post-plugin that writes `./app.js?v=<sha256-prefix>` and `./app.css?v=<sha256-prefix>` references into `dist/index.html`. `dist/` still contains only `index.html`, `app.js` and `app.css` (`rust/build.rs` embeds exactly those three files for `organon ui`). The `?v=` query is ignored by both Tauri's asset protocol and `web.rs` file lookup, but is part of WebView2's HTTP cache key — so upgrading the desktop binary never serves a stale cached `app.js` from WebView2's disk cache, without clearing `localStorage` (theme/favorites stay intact). Always run `npm run build` before `cargo build --manifest-path ../rust/Cargo.toml`.

### Platform requirements for the native shell

| Platform | Requirements |
| --- | --- |
| Windows 10/11 | WebView2 Runtime (preinstalled on current Windows 11), MSVC Build Tools with the C++ workload and a Windows SDK |
| macOS | Xcode Command Line Tools (WebKit ships with the OS) |
| Linux | `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`, `pkg-config`, `build-essential` |

## Native shell context (`src-tauri/src/lib.rs`)

At startup `build_hub_context()` constructs the shared `HubContext` once and registers it with `app.manage(ctx)`; `api_request` receives it as `tauri::State<'_, HubContext>` and forwards to `organon_core::api::dispatch`.

| Setting | Resolution |
| --- | --- |
| `library_dir` | `ORGANON_LIBRARY_DIR` when set; else `<cwd>/examples` if that folder exists; else `<cwd>` |
| `workspace_dir` | `ORGANON_WORKSPACE_DIR` when set; else `<cwd>` |
| `targets` | `<workspace>/.organon/targets.json` when present; else `organon_core::hub::discover_targets(home)` |
| `allowed_roots` | `library_dir` and `workspace_dir` plus the canonical user home directory (so home harness targets can be switched); other write paths return `sandbox_violation` |

`USERPROFILE` (Windows) or `HOME` (Unix) locates the home directory. Relative `skills_dir` entries in `targets.json` are resolved against `workspace_dir`. No Tauri plugins are used; `capabilities/default.json` grants only `core:default` for the main window.

## Frontend transport (`src/api.ts`)

- Browser mode reads `?token=` once, stores it in `sessionStorage` under `organon_token`, then removes the query via `history.replaceState`. Every `/api/*` request sends `X-Organon-Token`.
- Tauri mode is detected with `'__TAURI_INTERNALS__' in window` and routed through `invoke('api_request', { method, path, body })`. `@tauri-apps/api/core` is safe to import in a plain browser because `invoke` only touches `window.__TAURI_INTERNALS__` when called.
- Both paths throw `ApiError { status, code, message }`, so views handle HTTP and IPC errors identically.

## Verification

```bash
npm run typecheck
npm run build
node -e "const fs=require('fs');const f=fs.readdirSync('dist').sort();if(JSON.stringify(f)!==JSON.stringify(['app.css','app.js','index.html']))process.exit(1)"
npm run tauri -- build --no-bundle
```
