# Shared API reference (HTTP and Tauri IPC)

Desktop (`desktop/`) and browser (`organon ui`) frontends call one dispatcher:

```rust
organon_core::api::dispatch(
    ctx: &HubContext,
    method: &str,               // "GET" or "POST"
    route: &str,                // e.g. "/api/matrix"
    body: &serde_json::Value,   // JSON object; null is treated as {}
) -> Result<serde_json::Value, ToolError>
```

Both transports expose identical payloads and error mapping:

| Error `code` | HTTP status (`organon ui`) | Tauri `api_request` `status` |
|---|---|---|
| `stale_plan` | `409` | `409` |
| `not_found` | `404` | `404` |
| `sandbox_violation` | `403` | `403` |
| any other `ToolError` | `400` | `400` |

- HTTP error body: `{"error": "<code>", "message": "<message>"}`.
- Tauri command (`desktop/src-tauri/src/lib.rs`):
  `api_request(ctx: tauri::State<'_, HubContext>, method: String, path: String, body: Option<serde_json::Value>) -> serde_json::Value`
  - Success: `{"status": 200, "data": <payload>}`
  - Failure: `{"status": <status>, "error": "<code>", "message": "<message>"}`

## Transports and security

### `organon ui` (loopback HTTP)

- Binds `127.0.0.1` only. Prints `ORGANON_UI_URL=http://127.0.0.1:<port>/?token=<token>` to stderr on startup.
- Static routes (no token required; HTML/JS/CSS contain no user data):
  - `GET /` or `/index.html` -> `text/html; charset=utf-8`
  - `GET /app.js` (also normalized from `./app.js`; query strings such as `?v=<content-hash>` are stripped before route matching) -> `application/javascript; charset=utf-8`
  - `GET /app.css` (also normalized from `./app.css`; query strings stripped) -> `text/css; charset=utf-8`
  - Assets are embedded at compile time from `desktop/dist/` via `rust/build.rs` (a small placeholder page is embedded when `desktop/dist/` has not been built yet).
- All `/api/*` requests require header `X-Organon-Token: <token>` (constant-time comparison). Missing or wrong token -> `401`.
- Every request checks `Host` is `127.0.0.1[:port]` or `localhost[:port]`; otherwise `403` (DNS-rebinding defense).
- POST bodies require `Content-Length` and are capped at 8 MiB; socket read/write timeouts are 10s.
- All responses carry:
  - `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'`
  - `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Cache-Control: no-store`
- Frontend transport selection (`desktop/src/api.ts`):
  - If `'__TAURI_INTERNALS__' in window`: invokes `api_request` with `{ method, path, body }`.
  - Otherwise: `fetch(route, ...)` with `X-Organon-Token`. Token comes from `?token=` in the URL (moved to `sessionStorage` and stripped from the URL via `history.replaceState`).

### Filesystem write sandbox

- `HubContext.allowed_roots` defaults to canonical `library_dir` and `workspace_dir`.
- `organon ui` and the Tauri shell also include the user's home directory and any `--allow-dir` entries in `allowed_roots`, so harness folders under the home directory can be switched directly.
- Read-only routes (`matrix`, `skill_detail`, `plan`, `history`) never write target directories and never require target paths inside `allowed_roots`.
- Write operations enforce `ctx.ensure_allowed(...)` (`sandbox_violation` outside `allowed_roots`): `apply` (affected target `skills_dir`), `save_target` (target `skills_dir`), `export` (`out_dir`), `publish_git` (`repo_dir`, which must also be a top-level git work tree).
- `delete_target` removes only the entry from `.organon/targets.json` and **never deletes files** in `skills_dir`.

## Routes

`GET` and `POST` are both accepted on read routes; routes also accept a trailing slash. Paths are relative to the endpoint.

### State, targets and discovery

- `GET /api/state` -> `{"workspace_label", "library_label", "targets": [TargetSpec...], "collections": [...]}` (`*_label` are directory basenames).
- `POST /api/targets` (alias `/api/targets/save`): body `{"id": "slug", "label": "...", "kind": "claude|codex|opencode|gemini|cursor|agents|custom|cloud_claude|chatgpt", "skills_dir": "relative to workspace or absolute path inside allowed_roots", "cloud": false}`. `cloud` defaults to `true` for `cloud_claude`/`chatgpt`; cloud targets default `skills_dir` to `<workspace>/.organon/cloud-exports/<id>/skills`. Does not create directories on disk. Returns `state`.
- `POST /api/targets/delete` body `{"id": "..."}` -> `state` (files on disk untouched).
- `POST /api/targets/discover` body `{}` or `{"home": "<path inside allowed_roots>"}` -> merges `discover_targets(home)` with configured targets (deduplicated by canonical `skills_dir`), persists `.organon/targets.json`, returns `state`.

### Matrix and skills

- `GET /api/matrix` -> full matrix:

```json
{
  "library": [
    {
      "name": "sample-alpha", "dir_name": "sample-alpha", "description": "...",
      "tree_sha256": "<64hex>", "files_count": 3, "size_bytes": 1234, "est_tokens": 300,
      "audit": {"status": "ok", "errors": 0, "warnings": 0, "findings": []},
      "est_tokens_basis": "SKILL.md bytes / 4 (heuristic)"
    }
  ],
  "targets": [
    {
      "id": "claude", "label": "Claude Code", "kind": "claude", "cloud": false,
      "mounted_count": 2, "est_tokens_total": 500, "token_budget_est": 32000,
      "shared_directories_with": [],
      "skills": [
        {"name": "sample-alpha", "tree_sha256": "<64hex>", "entry_kind": "symlink", "is_link": true, "broken_link": false, "managed_by_organon": true}
      ]
    }
  ],
  "matrix_rows": [
    {
      "name": "sample-alpha", "in_library": true,
      "per_target": {
        "claude": {"status": "linked_shared", "glyph": "⛓", "entry_kind": "symlink", "detail": "...", "in_selection": true}
      }
    }
  ],
  "shared_directories": [{"canonical": "<path>", "targets": ["claude", "agents"], "note": "..."}],
  "conflicts": [{"type": "description_overlap|name_mismatch", "skills": ["a"], "detail": "..."}],
  "summary": {
    "library_count": 1, "target_count": 1, "updates_pending": 0, "drifted": 0, "broken_links": 0,
    "conflicts_count": 0, "static_audit_warnings": 0, "est_tokens_note": "..."
  }
}
```

  - `entry_kind` is `copy`, `symlink` or `broken_link` (`is_link` is `true` for symlinks and Windows junctions; removed plan actions report `entry_kind_after: "removed"`).
  - Per-cell `status` / `glyph`: `synced` (`●`), `linked_shared` (`⛓`), `drifted` (`◐`), `missing` (`○`), `broken_link` (`!`), `exported_unverified` (`↗`, cloud targets only), `not_in_library` (`•`). See [HUB.md](HUB.md).

- `POST /api/skill-detail` body `{"name": "..."}` -> `{"name", "description", "tree_sha256", "est_tokens", "params_tokens", "files_count", "capabilities", "compatibility", "targets": [{"id", "label", "status", "state_label", "entry_kind", "source_path"}], "audit", "compatibility_note"}`.
- `POST /api/skills/create` body `{"name": "kebab-case", "description": "...", "instructions": "optional"}` -> creates `<library>/<name>/SKILL.md` and `LICENSE` -> `{"created": true, "name": "..."}`.

### Switching, rollback and history

- `POST /api/plan`:
  - Single target: `{"target_id": "claude", "skills": [...], "remove_skills": [...], "prune_managed": false, "link_mode": "copy", "collection": "optional"}`
  - Multi-target: `{"changes": [{"target_id": "...", "skills": [...], "remove_skills": [...], "prune_managed": false, "link_mode": "copy"}], "link_mode": "copy"}`
  - Returns `{"plan_id": "<64hex>", "target_id": "...", "summary": {"add", "update", "unchanged", "remove"}, "changes_summary": [...], "actions": [{"target_id", "op", "skill", "path", "entry_kind_before", "entry_kind_after", "reason", "diff": [{"kind": "+|-| ", "text": "..."}]}], "warnings": [...], "safety": {...}, "selection": <normalized selection>}`.
- `POST /api/apply` body `{"selection": <plan.selection>, "expected_plan_id": "<plan.plan_id>"}` (or same selection fields as `plan`):
  - Recomputes `plan` on current disk state; mismatch -> `stale_plan` (`409`), nothing written.
  - Returns `{"txn_id", "applied": {"add", "update", "unchanged", "remove", "warnings": [...]}, "receipt_sha256", "matrix": <fresh matrix>}`.
- `POST /api/undo` body `{"txn_id": "..."}` -> `{"undone": bool, "txn_id", "restored": n, "skipped_external_changes": ["<target>/<skill>: modified after apply"], "matrix": <fresh matrix>}`.
- `GET /api/history` -> `{"transactions": [{"txn_id", "time_utc", "target_id", "add", "update", "remove", "status", "can_undo"}]}`.

### Collections

- `GET /api/collections` -> `{"collections": [{"name", "description", "skills": [...]}]}`
- `POST /api/collections/save` body `{"name", "description"?, "skills": [...]}` -> `{"collections": [...]}`
- `POST /api/collections/delete` body `{"name"}` -> `{"collections": [...]}`

### Compiler, export and publish

- `POST /api/compat` body `{"skills": [...]}` or `{"collection": "..."}` -> `compiler::compat_report` (`per_skill`, `target_classes`, `degradations`, `note`). Schemas: [EXPORTS.md](EXPORTS.md).
- `POST /api/export` body `{"format": "skill_zip|plugin_zip|marketplace|markdown", "skills": [...], ...}` -> `compiler::export`. When capability degradations apply and `allow_partial` is not `true`, writes nothing and returns `{"needs_confirmation": true, "degradations": [...], ...}`.
- `POST /api/export/github` body `{"repo_dir", "format": "claude|codex" (or "marketplace_format"), "plugin_name", "skills": [...], "subdir"?, "commit": true, "push": false, "allow_dirty": false, "commit_message"?}` -> `compiler::publish_git`. `git push` runs only when `push` is `true`.
