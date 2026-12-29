//! Single shared JSON API dispatcher used by both the HTTP web server and Tauri desktop commands.

use crate::hub_types::{canonicalize_lenient, HubContext};
use crate::ToolError;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

fn label_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn extract_collections(value: Value) -> Vec<Value> {
    match value {
        Value::Array(items) => items,
        Value::Object(map) => map
            .get("collections")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Build the exact `/api/state` payload (`workspace_label`, `library_label`, `targets`, `collections`).
pub fn state_value(ctx: &HubContext) -> Result<Value, ToolError> {
    let targets = serde_json::to_value(ctx.targets())
        .map_err(|err| ToolError::io(format!("cannot serialize targets: {err}")))?;
    let collections = match crate::hub::list_collections(ctx) {
        Ok(value) => extract_collections(value),
        // The hub module may still be under construction; a state request must
        // never hang the UI. Real I/O failures are still reported.
        Err(error) if error.code == "not_implemented" => Vec::new(),
        Err(error) => return Err(error),
    };
    Ok(json!({
        "workspace_label": label_of(&ctx.workspace_dir),
        "library_label": label_of(&ctx.library_dir),
        "targets": targets,
        "collections": collections,
    }))
}

fn default_home_dir() -> Result<PathBuf, ToolError> {
    for key in ["USERPROFILE", "HOME"] {
        if let Some(value) = std::env::var_os(key) {
            if !value.is_empty() {
                return Ok(PathBuf::from(value));
            }
        }
    }
    Err(ToolError::invalid(
        "home directory could not be determined; pass home explicitly",
    ))
}

fn required_string<'a>(body: &'a Value, field: &str) -> Result<&'a str, ToolError> {
    body.get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ToolError::invalid(format!("missing required field: {field}")))
}

fn discover_targets_for(ctx: &HubContext, body: &Value) -> Result<Value, ToolError> {
    let home: PathBuf = match body.get("home") {
        None | Some(Value::Null) => default_home_dir()?,
        Some(Value::String(raw)) if !raw.trim().is_empty() => {
            let path = Path::new(raw.trim());
            let candidate = if path.is_absolute() {
                path.to_path_buf()
            } else {
                ctx.workspace_dir.join(path)
            };
            ctx.ensure_allowed(&candidate)?
        }
        Some(_) => return Err(ToolError::invalid("home must be a non-empty path string")),
    };
    let discovered = crate::hub::discover_targets(&home);
    let mut merged = ctx.targets();
    let mut known_dirs: Vec<PathBuf> = merged
        .iter()
        .map(|target| {
            canonicalize_lenient(&target.skills_dir).unwrap_or_else(|_| target.skills_dir.clone())
        })
        .collect();
    for spec in discovered {
        let canonical =
            canonicalize_lenient(&spec.skills_dir).unwrap_or_else(|_| spec.skills_dir.clone());
        if !known_dirs.contains(&canonical) {
            known_dirs.push(canonical);
            merged.push(spec);
        }
    }
    ctx.set_targets(merged)?;
    state_value(ctx)
}

/// Dispatch an API call `method` (`GET`/`POST`), `route` (e.g. `/api/matrix`) and JSON `body`.
/// Returns the JSON payload directly on success (`200` semantics) or `ToolError` on failure.
pub fn dispatch(
    ctx: &HubContext,
    method: &str,
    route: &str,
    body: &Value,
) -> Result<Value, ToolError> {
    let method_upper = method.trim().to_ascii_uppercase();
    if method_upper != "GET" && method_upper != "POST" {
        return Err(ToolError::new(
            "method_not_allowed",
            format!("method not allowed: {method}"),
        ));
    }
    let without_query = route.split('?').next().unwrap_or(route);
    let trimmed = without_query.trim_end_matches('/');
    let normalized = if trimmed.is_empty() { "/" } else { trimmed };
    let empty = Value::Object(Map::new());
    let body = if body.is_null() { &empty } else { body };
    if !body.is_object() {
        return Err(ToolError::invalid("request body must be a JSON object"));
    }
    match normalized {
        "/api/state" => state_value(ctx),
        "/api/matrix" => crate::hub::matrix(ctx),
        "/api/skill-detail" => {
            let name = required_string(body, "name")?;
            crate::hub::skill_detail(ctx, name)
        }
        "/api/plan" => crate::hub::plan(ctx, body),
        "/api/apply" => crate::hub::apply(ctx, body),
        "/api/undo" => {
            let txn_id = required_string(body, "txn_id")?;
            crate::hub::undo(ctx, txn_id)
        }
        "/api/history" => crate::hub::history(ctx),
        "/api/collections" => crate::hub::list_collections(ctx),
        "/api/collections/save" => crate::hub::save_collection(ctx, body),
        "/api/collections/delete" => {
            let name = required_string(body, "name")?;
            crate::hub::delete_collection(ctx, name)
        }
        "/api/targets" | "/api/targets/save" => crate::hub::save_target(ctx, body),
        "/api/targets/delete" => {
            let id = required_string(body, "id")?;
            crate::hub::delete_target(ctx, id)
        }
        "/api/targets/discover" => discover_targets_for(ctx, body),
        "/api/compat" => {
            let skills = crate::compiler::resolve_skill_names(ctx, body)?;
            crate::compiler::compat_report(ctx, &skills)
        }
        "/api/export" => crate::compiler::export(ctx, body),
        "/api/export/github" => crate::compiler::publish_git(ctx, body),
        "/api/skills/create" => crate::hub::create_skill(ctx, body),
        "/api/skills/read" => crate::hub::skill_edit::read_package(ctx, body),
        "/api/skills/save" => crate::hub::skill_edit::save_package(ctx, body),
        "/api/skills/undo-save" => crate::hub::skill_edit::undo_save(ctx, body),
        "/api/skills/restore" => crate::hub::skill_edit::restore_backup(ctx, body),
        "/api/skills/import" => crate::hub::skill_edit::import_skill(ctx, body),
        "/api/toggle" => crate::hub::toggle_apply(ctx, body),
        other => Err(ToolError::not_found(format!("unknown API route: {other}"))),
    }
}
