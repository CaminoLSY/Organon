//! Organon desktop shell (Tauri 2).
//!
//! Builds the shared [`HubContext`] once at startup and exposes a single IPC
//! command, `api_request`, that mirrors the HTTP API contract exactly:
//!
//! - success -> `{"status": 200, "data": <payload>}`
//! - failure -> `{"status": <code>, "error": "<code>", "message": "<text>"}`
//!   with `stale_plan` -> 409, `not_found` -> 404, `sandbox_violation` -> 403,
//!   everything else -> 400.

use organon_core::hub_types::{HubContext, TargetSpec};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tauri::Manager;

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

fn canonical_or_self(path: PathBuf) -> PathBuf {
    path.canonicalize().unwrap_or(path)
}

fn home_dir() -> PathBuf {
    if cfg!(windows) {
        env_path("USERPROFILE")
    } else {
        env_path("HOME")
    }
    .or_else(|| env_path("HOME"))
    .or_else(|| env_path("USERPROFILE"))
    .unwrap_or_else(|| PathBuf::from("."))
}

/// Load persisted targets from `<workspace>/.organon/targets.json` if present.
///
/// Accepts the `{"targets": [...]}` shape written by the hub as well as a bare
/// array. Relative `skills_dir` entries are resolved against the workspace so
/// the desktop shell behaves the same no matter which directory launched it.
fn load_saved_targets(workspace: &Path) -> Option<Vec<TargetSpec>> {
    let file = workspace.join(".organon").join("targets.json");
    if !file.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&file).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let raw = match value {
        Value::Array(items) => Value::Array(items),
        other => other.get("targets").cloned()?,
    };
    let mut targets: Vec<TargetSpec> = serde_json::from_value(raw).ok()?;
    for target in &mut targets {
        if target.skills_dir.is_relative() {
            target.skills_dir = workspace.join(&target.skills_dir);
        }
    }
    Some(targets)
}

/// Build the launch-time hub context for the desktop process.
///
/// Resolution order (mirrors the cross-track contract):
/// - `ORGANON_LIBRARY_DIR` env override, else `<cwd>/examples` when it exists,
///   else `<cwd>`.
/// - `ORGANON_WORKSPACE_DIR` env override, else `<cwd>`.
/// - targets from `<workspace>/.organon/targets.json` when present, else
///   `organon_core::hub::discover_targets(home)`.
/// - the user home directory is appended to `allowed_roots` so harness targets
///   discovered under home can receive switches; every other disk path stays
///   rejected by the sandbox.
pub fn build_hub_context() -> HubContext {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let cwd = canonical_or_self(cwd);

    let library_dir = match env_path("ORGANON_LIBRARY_DIR") {
        Some(dir) => canonical_or_self(dir),
        None => {
            let examples = cwd.join("examples");
            if examples.is_dir() {
                canonical_or_self(examples)
            } else {
                cwd.clone()
            }
        }
    };

    let workspace_dir = match env_path("ORGANON_WORKSPACE_DIR") {
        Some(dir) => canonical_or_self(dir),
        None => cwd.clone(),
    };

    let home = home_dir();
    let targets = match load_saved_targets(&workspace_dir) {
        Some(list) => list,
        None => organon_core::hub::discover_targets(&home),
    };

    let mut ctx = HubContext::new(library_dir, workspace_dir, targets);
    if let Ok(canon_home) = home.canonicalize() {
        if !ctx.allowed_roots.iter().any(|root| root == &canon_home) {
            ctx.allowed_roots.push(canon_home);
        }
    }
    ctx
}

fn status_for_error(code: &str) -> u16 {
    match code {
        "stale_plan" => 409,
        "not_found" => 404,
        "sandbox_violation" => 403,
        _ => 400,
    }
}

#[tauri::command]
fn api_request(
    ctx: tauri::State<'_, HubContext>,
    method: String,
    path: String,
    body: Option<Value>,
) -> Value {
    let payload = body.unwrap_or_else(|| json!({}));
    match organon_core::api::dispatch(&ctx, &method, &path, &payload) {
        Ok(data) => json!({ "status": 200, "data": data }),
        Err(err) => json!({
            "status": status_for_error(&err.code),
            "error": err.code,
            "message": err.message,
        }),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let ctx = build_hub_context();
            app.manage(ctx);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![api_request])
        .run(tauri::generate_context!())
        .expect("error while running Organon desktop");
}
