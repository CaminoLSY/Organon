//! Content-addressed research handoffs and drift-checked resumption.
//!
//! A handoff separates verified findings (each with an evidence pointer) from
//! open questions and next actions, pins workspace artifacts by SHA-256, and
//! links to a parent handoff by id. Its core object is:
//!
//! ```json
//! {
//!   "schema": "organon.handoff.v1",
//!   "goal": "...",
//!   "constraints": ["..."],
//!   "verified_findings": [{"claim": "...", "evidence": "..."}],
//!   "open_questions": ["..."],
//!   "next_actions": ["..."],
//!   "artifacts": [{"path": "relative/posix", "sha256": "...", "size_bytes": 0}],
//!   "parent_handoff_id": null
//! }
//! ```
//!
//! `handoff_id = SHA-256(canonical_json(core))` with recursively sorted keys,
//! compact separators and UTF-8 JSON (see `receipt.rs`). The `markdown`
//! briefing and `handoff_id` itself are not part of `core`.
//!
//! `resume` recomputes the digest over every field except `handoff_id` and
//! `markdown`; any mismatch is a `handoff_tampered` error. It then streams
//! each pinned artifact under the canonical `--root` and reports `unchanged`,
//! `changed`, `missing` or `blocked` (a path that lexically escapes the root
//! or resolves outside it through a symlink/junction is never read).

use crate::receipt::{canonical_sha256, finish, is_sha256_hex, sha256_file_hex};
use crate::table_probe::{
    canonical_root, escapes_root_lexically, is_absolute_like, resolve_file_in_canonical_root,
    resolve_relative_file_in_canonical_root,
};
use crate::ToolError;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub const HANDOFF_SCHEMA: &str = "organon.handoff.v1";
pub const RESUME_SCHEMA: &str = "organon.resume.v1";
pub const MAX_GOAL_CHARS: usize = 4_000;
pub const MAX_STRING_CHARS: usize = 4_000;
pub const MAX_PATH_CHARS: usize = 4_096;
pub const MAX_LIST_ITEMS: usize = 200;
/// Largest artifact file that `handoff-create` will pin (64 MiB, streamed).
pub const MAX_ARTIFACT_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Largest handoff JSON document read from disk by the CLI (8 MiB).
pub const MAX_HANDOFF_FILE_BYTES: u64 = 8 * 1024 * 1024;

pub const RESUME_CLEAN_GUIDANCE: &str = "All pinned artifacts match handoff digests. Verified findings and open questions can be resumed as recorded.";
pub const RESUME_DRIFTED_GUIDANCE: &str = "One or more pinned artifacts changed, are missing, or were blocked. Re-verify affected evidence and revise dependent claims and next actions before continuing.";

const CREATE_KEYS: [&str; 7] = [
    "goal",
    "constraints",
    "verified_findings",
    "open_questions",
    "next_actions",
    "artifacts",
    "parent_handoff_id",
];
const CORE_KEYS: [&str; 8] = [
    "schema",
    "goal",
    "constraints",
    "verified_findings",
    "open_questions",
    "next_actions",
    "artifacts",
    "parent_handoff_id",
];
fn clean_string(raw: &str, label: &str, max_chars: usize) -> Result<String, ToolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ToolError::invalid(format!("{label} must be non-blank")));
    }
    if trimmed.chars().count() > max_chars {
        return Err(ToolError::invalid(format!(
            "{label} exceeds {max_chars} characters"
        )));
    }
    Ok(trimmed.to_string())
}

fn parse_string_list_arg(map: &Map<String, Value>, key: &str) -> Result<Vec<String>, ToolError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            if items.len() > MAX_LIST_ITEMS {
                return Err(ToolError::invalid(format!(
                    "{key} exceeds {MAX_LIST_ITEMS} items"
                )));
            }
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let text = item.as_str().ok_or_else(|| {
                    ToolError::invalid(format!("{key} must be an array of strings"))
                })?;
                out.push(clean_string(text, key, MAX_STRING_CHARS)?);
            }
            Ok(out)
        }
        Some(_) => Err(ToolError::invalid(format!(
            "{key} must be an array of strings"
        ))),
    }
}

fn parse_findings_arg(map: &Map<String, Value>) -> Result<Vec<Value>, ToolError> {
    match map.get("verified_findings") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            if items.len() > MAX_LIST_ITEMS {
                return Err(ToolError::invalid(format!(
                    "verified_findings exceeds {MAX_LIST_ITEMS} items"
                )));
            }
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let entry = item
                    .as_object()
                    .ok_or_else(|| ToolError::invalid("each verified finding must be an object"))?;
                if entry.len() != 2
                    || !entry.contains_key("claim")
                    || !entry.contains_key("evidence")
                {
                    return Err(ToolError::invalid(
                        "each verified finding must have exactly claim and evidence",
                    ));
                }
                let claim = entry
                    .get("claim")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ToolError::invalid("verified finding claim must be a string"))?;
                let evidence = entry
                    .get("evidence")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        ToolError::invalid("verified finding evidence must be a string")
                    })?;
                let claim = clean_string(claim, "verified finding claim", MAX_STRING_CHARS)?;
                let evidence =
                    clean_string(evidence, "verified finding evidence", MAX_STRING_CHARS)?;
                out.push(json!({"claim": claim, "evidence": evidence}));
            }
            Ok(out)
        }
        Some(_) => Err(ToolError::invalid(
            "verified_findings must be an array of objects",
        )),
    }
}

fn parse_artifact_paths_arg(map: &Map<String, Value>) -> Result<Vec<String>, ToolError> {
    match map.get("artifacts") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            if items.len() > MAX_LIST_ITEMS {
                return Err(ToolError::invalid(format!(
                    "artifacts exceeds {MAX_LIST_ITEMS} items"
                )));
            }
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let text = item
                    .as_str()
                    .ok_or_else(|| ToolError::invalid("artifacts must be an array of strings"))?;
                if text.trim().is_empty() || text.chars().count() > MAX_PATH_CHARS {
                    return Err(ToolError::invalid(
                        "artifact paths must be non-empty and at most 4096 characters",
                    ));
                }
                out.push(text.to_string());
            }
            Ok(out)
        }
        Some(_) => Err(ToolError::invalid("artifacts must be an array of strings")),
    }
}

fn parse_parent_arg(map: &Map<String, Value>) -> Result<Value, ToolError> {
    match map.get("parent_handoff_id") {
        None | Some(Value::Null) => Ok(Value::Null),
        Some(Value::String(text)) if is_sha256_hex(text) => Ok(json!(text)),
        Some(_) => Err(ToolError::invalid(
            "parent_handoff_id must be null or 64 lowercase hex characters",
        )),
    }
}

fn resolve_artifacts(canonical_root: &Path, raw_paths: &[String]) -> Result<Vec<Value>, ToolError> {
    let mut pinned: BTreeMap<String, Value> = BTreeMap::new();
    for raw in raw_paths {
        let (canonical, relative, size) =
            resolve_relative_file_in_canonical_root(canonical_root, raw)?;
        if size > MAX_ARTIFACT_FILE_BYTES {
            return Err(ToolError::limit(format!(
                "artifact exceeds the {MAX_ARTIFACT_FILE_BYTES}-byte per-file cap"
            )));
        }
        if pinned.contains_key(&relative) {
            return Err(ToolError::invalid(format!(
                "duplicate artifact path: {relative}"
            )));
        }
        let sha256 = sha256_file_hex(&canonical)?;
        pinned.insert(
            relative.clone(),
            json!({"path": relative, "sha256": sha256, "size_bytes": size}),
        );
    }
    Ok(pinned.into_values().collect())
}

fn escape_markdown_cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn flatten_line(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
}

fn render_markdown(core: &Value, handoff_id: &str) -> String {
    let goal = core["goal"].as_str().unwrap_or("");
    let parent = core["parent_handoff_id"].as_str().unwrap_or("none");
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("# Handoff: {}", flatten_line(goal)));
    lines.push(String::new());
    lines.push(format!("handoff_id: {handoff_id}"));
    lines.push(format!("parent_handoff_id: {parent}"));
    lines.push(String::new());

    lines.push("## Verified findings".to_string());
    let findings = core["verified_findings"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if findings.is_empty() {
        lines.push("_None recorded._".to_string());
    } else {
        for finding in findings {
            lines.push(format!(
                "- {} — evidence: {}",
                flatten_line(finding["claim"].as_str().unwrap_or("")),
                flatten_line(finding["evidence"].as_str().unwrap_or(""))
            ));
        }
    }
    lines.push(String::new());

    let sections: [(&str, &str); 3] = [
        ("Open questions", "open_questions"),
        ("Next actions", "next_actions"),
        ("Constraints", "constraints"),
    ];
    for (title, key) in sections {
        lines.push(format!("## {title}"));
        let items = core[key].as_array().cloned().unwrap_or_default();
        if items.is_empty() {
            lines.push("_None recorded._".to_string());
        } else {
            for item in items {
                lines.push(format!("- {}", flatten_line(item.as_str().unwrap_or(""))));
            }
        }
        lines.push(String::new());
    }

    lines.push("## Pinned artifacts (SHA-256)".to_string());
    let artifacts = core["artifacts"].as_array().cloned().unwrap_or_default();
    if artifacts.is_empty() {
        lines.push("_None pinned._".to_string());
    } else {
        lines.push("| Path | Size (bytes) | SHA-256 |".to_string());
        lines.push("|---|---|---|".to_string());
        for artifact in artifacts {
            lines.push(format!(
                "| `{}` | {} | `{}` |",
                escape_markdown_cell(artifact["path"].as_str().unwrap_or("")),
                artifact["size_bytes"].as_u64().unwrap_or(0),
                artifact["sha256"].as_str().unwrap_or("")
            ));
        }
    }
    lines.push(String::new());
    lines.push("---".to_string());
    lines.push(format!("handoff_id: {handoff_id}"));
    lines.join("\n")
}

/// Create a handoff from validated JSON arguments and seal it with a receipt.
///
/// Accepted argument keys: `goal` (required), `constraints`,
/// `verified_findings`, `open_questions`, `next_actions`, `artifacts`
/// (relative paths under `root`) and `parent_handoff_id`.
pub fn create_with_receipt(root: &Path, args: &Value) -> Result<Value, ToolError> {
    let map = args
        .as_object()
        .ok_or_else(|| ToolError::invalid("arguments must be a JSON object"))?;
    for key in map.keys() {
        if !CREATE_KEYS.contains(&key.as_str()) {
            return Err(ToolError::invalid(format!("unknown argument: {key}")));
        }
    }
    let goal_raw = map
        .get("goal")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::invalid("goal is required and must be a string"))?;
    let goal = clean_string(goal_raw, "goal", MAX_GOAL_CHARS)?;
    let constraints = parse_string_list_arg(map, "constraints")?;
    let verified_findings = parse_findings_arg(map)?;
    let open_questions = parse_string_list_arg(map, "open_questions")?;
    let next_actions = parse_string_list_arg(map, "next_actions")?;
    let parent_handoff_id = parse_parent_arg(map)?;
    let artifact_paths = parse_artifact_paths_arg(map)?;

    let canonical_root = canonical_root(root)?;
    let artifacts = resolve_artifacts(&canonical_root, &artifact_paths)?;

    let core = json!({
        "schema": HANDOFF_SCHEMA,
        "goal": goal,
        "constraints": constraints,
        "verified_findings": verified_findings,
        "open_questions": open_questions,
        "next_actions": next_actions,
        "artifacts": artifacts,
        "parent_handoff_id": parent_handoff_id,
    });
    let handoff_id = canonical_sha256(&core);
    let markdown = render_markdown(&core, &handoff_id);
    let mut result = core.clone();
    if let Some(result_map) = result.as_object_mut() {
        result_map.insert("handoff_id".to_string(), json!(handoff_id));
        result_map.insert("markdown".to_string(), json!(markdown));
    }
    Ok(finish("handoff-create", &core, result))
}

/// A handoff whose `handoff_id` matches its canonical core.
#[derive(Debug, Clone)]
pub struct VerifiedHandoff {
    pub core: Value,
    pub handoff_id: String,
}

fn extract_handoff_object(value: &Value) -> Result<&Map<String, Value>, ToolError> {
    let map = value
        .as_object()
        .ok_or_else(|| ToolError::invalid("handoff must be a JSON object"))?;
    if map.contains_key("handoff_id") {
        return Ok(map);
    }
    if let Some(inner) = map.get("result").and_then(Value::as_object) {
        return Ok(inner);
    }
    Err(ToolError::invalid(
        "handoff object is missing handoff_id (pass the result object or a full envelope)",
    ))
}

fn validate_non_blank_field(
    value: Option<&Value>,
    label: &str,
    max_chars: usize,
) -> Result<(), ToolError> {
    let text = value
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::invalid(format!("{label} must be a string")))?;
    if text.trim().is_empty() {
        return Err(ToolError::invalid(format!("{label} must be non-blank")));
    }
    if text.chars().count() > max_chars {
        return Err(ToolError::invalid(format!(
            "{label} exceeds {max_chars} characters"
        )));
    }
    Ok(())
}

fn validate_string_array_field(value: Option<&Value>, label: &str) -> Result<(), ToolError> {
    let items = value
        .and_then(Value::as_array)
        .ok_or_else(|| ToolError::invalid(format!("{label} must be an array of strings")))?;
    if items.len() > MAX_LIST_ITEMS {
        return Err(ToolError::invalid(format!(
            "{label} exceeds {MAX_LIST_ITEMS} items"
        )));
    }
    for item in items {
        match item {
            Value::String(text) => {
                if text.trim().is_empty() {
                    return Err(ToolError::invalid(format!(
                        "{label} entries must be non-blank"
                    )));
                }
                if text.chars().count() > MAX_STRING_CHARS {
                    return Err(ToolError::invalid(format!(
                        "{label} entries exceed {MAX_STRING_CHARS} characters"
                    )));
                }
            }
            _ => {
                return Err(ToolError::invalid(format!(
                    "{label} must be an array of strings"
                )))
            }
        }
    }
    Ok(())
}

fn validate_findings_field(value: Option<&Value>) -> Result<(), ToolError> {
    let items = value
        .and_then(Value::as_array)
        .ok_or_else(|| ToolError::invalid("verified_findings must be an array of objects"))?;
    if items.len() > MAX_LIST_ITEMS {
        return Err(ToolError::invalid(format!(
            "verified_findings exceeds {MAX_LIST_ITEMS} items"
        )));
    }
    for item in items {
        let entry = item
            .as_object()
            .ok_or_else(|| ToolError::invalid("each verified finding must be an object"))?;
        if entry.len() != 2 || !entry.contains_key("claim") || !entry.contains_key("evidence") {
            return Err(ToolError::invalid(
                "each verified finding must have exactly claim and evidence",
            ));
        }
        validate_non_blank_field(
            entry.get("claim"),
            "verified finding claim",
            MAX_STRING_CHARS,
        )?;
        validate_non_blank_field(
            entry.get("evidence"),
            "verified finding evidence",
            MAX_STRING_CHARS,
        )?;
    }
    Ok(())
}

fn validate_parent_field(value: Option<&Value>) -> Result<(), ToolError> {
    match value {
        Some(Value::Null) => Ok(()),
        Some(Value::String(text)) if is_sha256_hex(text) => Ok(()),
        _ => Err(ToolError::invalid(
            "parent_handoff_id must be null or 64 lowercase hex characters",
        )),
    }
}

fn validate_artifacts_field(value: Option<&Value>) -> Result<(), ToolError> {
    let items = value
        .and_then(Value::as_array)
        .ok_or_else(|| ToolError::invalid("artifacts must be an array"))?;
    if items.len() > MAX_LIST_ITEMS {
        return Err(ToolError::invalid(format!(
            "artifacts exceeds {MAX_LIST_ITEMS} items"
        )));
    }
    for item in items {
        let entry = item
            .as_object()
            .ok_or_else(|| ToolError::invalid("each artifact must be an object"))?;
        if entry.len() != 3
            || !entry.contains_key("path")
            || !entry.contains_key("sha256")
            || !entry.contains_key("size_bytes")
        {
            return Err(ToolError::invalid(
                "each artifact must have exactly path, sha256 and size_bytes",
            ));
        }
        let path = entry
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::invalid("artifact path must be a string"))?;
        if path.is_empty()
            || path.chars().count() > MAX_PATH_CHARS
            || path.contains('\0')
            || path.contains('\\')
            || is_absolute_like(path)
        {
            return Err(ToolError::invalid(
                "artifact path must be a relative POSIX path",
            ));
        }
        let sha256 = entry
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::invalid("artifact sha256 must be a string"))?;
        if !is_sha256_hex(sha256) {
            return Err(ToolError::invalid(
                "artifact sha256 must be 64 lowercase hex characters",
            ));
        }
        match entry.get("size_bytes") {
            Some(Value::Number(number)) if number.as_u64().is_some() => {}
            _ => {
                return Err(ToolError::invalid(
                    "artifact size_bytes must be a non-negative integer",
                ))
            }
        }
    }
    Ok(())
}

fn validate_core_schema(core: &Map<String, Value>) -> Result<(), ToolError> {
    for key in core.keys() {
        if !CORE_KEYS.contains(&key.as_str()) {
            return Err(ToolError::invalid(format!("unknown handoff field: {key}")));
        }
    }
    for key in CORE_KEYS {
        if !core.contains_key(key) {
            return Err(ToolError::invalid(format!("missing handoff field: {key}")));
        }
    }
    if core.get("schema").and_then(Value::as_str) != Some(HANDOFF_SCHEMA) {
        return Err(ToolError::invalid(format!(
            "unsupported handoff schema; expected {HANDOFF_SCHEMA}"
        )));
    }
    validate_non_blank_field(core.get("goal"), "goal", MAX_GOAL_CHARS)?;
    validate_string_array_field(core.get("constraints"), "constraints")?;
    validate_findings_field(core.get("verified_findings"))?;
    validate_string_array_field(core.get("open_questions"), "open_questions")?;
    validate_string_array_field(core.get("next_actions"), "next_actions")?;
    validate_parent_field(core.get("parent_handoff_id"))?;
    validate_artifacts_field(core.get("artifacts"))?;
    Ok(())
}

/// Verify a handoff document (raw result, core plus `handoff_id`, or a full
/// `{result: {...}}` envelope): check `handoff_id` integrity first, then the
/// schema and field shapes.
///
/// Returns `handoff_tampered` whenever the recomputed digest of the core does
/// not equal the supplied `handoff_id`.
pub fn verify_handoff_document(value: &Value) -> Result<VerifiedHandoff, ToolError> {
    let map = extract_handoff_object(value)?;
    let handoff_id = map
        .get("handoff_id")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::invalid("handoff_id is required and must be a string"))?;
    if !is_sha256_hex(handoff_id) {
        return Err(ToolError::invalid(
            "handoff_id must be 64 lowercase hex characters",
        ));
    }
    let mut core = Map::new();
    for (key, item) in map {
        if key == "handoff_id" || key == "markdown" {
            continue;
        }
        // Unknown fields stay in the digest candidate so tampering is reported
        // as tampering; a self-consistent unknown field fails schema validation.
        core.insert(key.clone(), item.clone());
    }
    let recomputed = canonical_sha256(&Value::Object(core.clone()));
    if recomputed != handoff_id {
        return Err(ToolError::new(
            "handoff_tampered",
            "handoff_id does not match the canonical handoff content",
        ));
    }
    validate_core_schema(&core)?;
    Ok(VerifiedHandoff {
        core: Value::Object(core),
        handoff_id: handoff_id.to_string(),
    })
}

/// Read a handoff JSON document from a file inside the `root` sandbox.
///
/// The path may be relative to `root` or absolute inside it; traversal and
/// symlink escapes outside the canonical root are rejected. Documents larger
/// than 8 MiB are refused before reading.
pub fn read_handoff_file_in_root(root: &Path, raw_path: &str) -> Result<Value, ToolError> {
    if raw_path.trim().is_empty() {
        return Err(ToolError::invalid("handoff path must be non-empty"));
    }
    let canonical_root = canonical_root(root)?;
    let (path, size) = resolve_file_in_canonical_root(&canonical_root, Path::new(raw_path))?;
    if size > MAX_HANDOFF_FILE_BYTES {
        return Err(ToolError::limit(format!(
            "handoff document exceeds the {MAX_HANDOFF_FILE_BYTES}-byte cap"
        )));
    }
    let bytes = fs::read(&path)
        .map_err(|err| ToolError::io(format!("unable to read handoff file: {err}")))?;
    serde_json::from_slice(&bytes).map_err(|_| ToolError::invalid("handoff file is not valid JSON"))
}

/// Read and verify a parent handoff file inside `root` and return its id.
pub fn verify_parent_handoff_file(root: &Path, raw_path: &str) -> Result<String, ToolError> {
    let value = read_handoff_file_in_root(root, raw_path)?;
    Ok(verify_handoff_document(&value)?.handoff_id)
}

enum ArtifactCheck {
    Unchanged,
    Changed {
        pinned_sha256: String,
        current_sha256: String,
    },
    Missing,
    Blocked(&'static str),
}

fn check_artifact(canonical_root: &Path, relative: &str, pinned_sha256: &str) -> ArtifactCheck {
    if escapes_root_lexically(relative) {
        return ArtifactCheck::Blocked("sandbox_escape");
    }
    let candidate = canonical_root.join(relative);
    match fs::symlink_metadata(&candidate) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return ArtifactCheck::Missing,
        Err(_) => return ArtifactCheck::Blocked("unreadable"),
        Ok(_) => {}
    }
    let canonical = match fs::canonicalize(&candidate) {
        Ok(path) => path,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return ArtifactCheck::Missing,
        Err(_) => return ArtifactCheck::Blocked("unreadable"),
    };
    if !canonical.starts_with(canonical_root) {
        return ArtifactCheck::Blocked("sandbox_escape");
    }
    let metadata = match fs::metadata(&canonical) {
        Ok(metadata) => metadata,
        Err(_) => return ArtifactCheck::Blocked("unreadable"),
    };
    if !metadata.is_file() {
        return ArtifactCheck::Blocked("not_regular_file");
    }
    match sha256_file_hex(&canonical) {
        Ok(current_sha256) if current_sha256 == pinned_sha256 => ArtifactCheck::Unchanged,
        Ok(current_sha256) => ArtifactCheck::Changed {
            pinned_sha256: pinned_sha256.to_string(),
            current_sha256,
        },
        Err(_) => ArtifactCheck::Blocked("unreadable"),
    }
}

/// Verify a handoff, check every pinned artifact under `root` and seal the
/// resume report with a receipt.
///
/// `handoff` may be the result object (core plus `handoff_id`, optionally
/// `markdown`) or a full `{result: {...}}` envelope.
pub fn resume_with_receipt(root: &Path, handoff: &Value) -> Result<Value, ToolError> {
    let verified = verify_handoff_document(handoff)?;
    let canonical_root = canonical_root(root)?;
    let core_map = verified
        .core
        .as_object()
        .expect("verified core is always an object");
    let artifacts = core_map
        .get("artifacts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut unchanged: u64 = 0;
    let mut changed: Vec<Value> = Vec::new();
    let mut missing: Vec<Value> = Vec::new();
    let mut blocked: Vec<Value> = Vec::new();
    for artifact in &artifacts {
        let path = artifact["path"].as_str().unwrap_or("");
        let pinned_sha256 = artifact["sha256"].as_str().unwrap_or("");
        match check_artifact(&canonical_root, path, pinned_sha256) {
            ArtifactCheck::Unchanged => unchanged += 1,
            ArtifactCheck::Changed {
                pinned_sha256,
                current_sha256,
            } => changed.push(json!({
                "path": path,
                "pinned_sha256": pinned_sha256,
                "current_sha256": current_sha256,
            })),
            ArtifactCheck::Missing => missing.push(json!(path)),
            ArtifactCheck::Blocked(reason) => blocked.push(json!({
                "path": path,
                "reason": reason,
            })),
        }
    }
    let clean = changed.is_empty() && missing.is_empty() && blocked.is_empty();
    let status = if clean { "clean" } else { "drifted" };
    let guidance = if clean {
        RESUME_CLEAN_GUIDANCE
    } else {
        RESUME_DRIFTED_GUIDANCE
    };
    let result = json!({
        "schema": RESUME_SCHEMA,
        "handoff_id": verified.handoff_id,
        "status": status,
        "counts": {
            "pinned": artifacts.len(),
            "unchanged": unchanged,
            "changed": changed.len(),
            "missing": missing.len(),
            "blocked": blocked.len(),
        },
        "changed": changed,
        "missing": missing,
        "blocked": blocked,
        "goal": core_map.get("goal").cloned().unwrap_or(Value::Null),
        "next_actions": core_map.get("next_actions").cloned().unwrap_or(json!([])),
        "guidance": guidance,
    });
    let mut input = core_map.clone();
    input.insert("handoff_id".to_string(), json!(verified.handoff_id));
    Ok(finish("resume", &Value::Object(input), result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt::sha256_hex;

    fn write(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn create(root: &Path, args: Value) -> Value {
        create_with_receipt(root, &args).unwrap()
    }

    fn basic_args() -> Value {
        json!({
            "goal": "  Validate the table-probe benchmark receipts  ",
            "constraints": ["no network", "local only"],
            "verified_findings": [
                {"claim": "Rust equals Python on the oracle", "evidence": "exact_result_match all trials"}
            ],
            "open_questions": ["Does a larger right table change speedup?"],
            "next_actions": ["Re-run the benchmark on a quiet machine"],
            "artifacts": []
        })
    }

    #[test]
    fn create_is_deterministic_sorted_and_links_parent() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("a.txt"), b"alpha\n");
        write(&dir.path().join("sub/b.txt"), b"beta\n");
        let mut args = basic_args();
        args["artifacts"] = json!(["sub/b.txt", "a.txt"]);
        let first = create(dir.path(), args.clone());
        let second = create(dir.path(), args);
        assert_eq!(
            first["result"]["handoff_id"],
            second["result"]["handoff_id"]
        );
        assert_eq!(first["result"]["handoff_id"].as_str().unwrap().len(), 64);
        assert_eq!(
            first["result"]["goal"],
            "Validate the table-probe benchmark receipts"
        );
        assert_eq!(first["result"]["parent_handoff_id"], Value::Null);
        let artifacts = first["result"]["artifacts"].as_array().unwrap();
        assert_eq!(artifacts.len(), 2);
        assert_eq!(artifacts[0]["path"], "a.txt");
        assert_eq!(artifacts[0]["sha256"], sha256_hex(b"alpha\n"));
        assert_eq!(artifacts[0]["size_bytes"], 6);
        assert_eq!(artifacts[1]["path"], "sub/b.txt");
        assert_eq!(artifacts[1]["sha256"], sha256_hex(b"beta\n"));
        assert_eq!(artifacts[1]["size_bytes"], 5);
        // Duplicate normalized artifact paths are rejected.
        let duplicate = create_with_receipt(
            dir.path(),
            &json!({"goal": "g", "artifacts": ["a.txt", "sub/../a.txt"]}),
        )
        .unwrap_err();
        assert_eq!(duplicate.code, "invalid_input");

        let markdown = first["result"]["markdown"].as_str().unwrap();
        assert!(markdown.starts_with("# Handoff: Validate the table-probe benchmark receipts"));
        for section in [
            "## Verified findings",
            "## Open questions",
            "## Next actions",
            "## Constraints",
            "## Pinned artifacts (SHA-256)",
        ] {
            assert!(markdown.contains(section), "missing section {section}");
        }
        let id = first["result"]["handoff_id"].as_str().unwrap();
        assert!(markdown.contains(&format!("handoff_id: {id}")));
        assert!(markdown.contains(&format!(
            "| `sub/b.txt` | 5 | `{}` |",
            sha256_hex(b"beta\n")
        )));

        // The result verifies cleanly and its core hash equals handoff_id.
        let verified = verify_handoff_document(&first).unwrap();
        assert_eq!(verified.handoff_id, id);
        let core = first["result"].as_object().unwrap().clone();
        let mut core_only = core.clone();
        core_only.remove("handoff_id");
        core_only.remove("markdown");
        assert_eq!(canonical_sha256(&Value::Object(core_only)), id);

        // A child handoff can reference the parent id.
        let mut child_args = basic_args();
        child_args["goal"] = json!("Continue from the parent handoff");
        child_args["parent_handoff_id"] = json!(id);
        let child = create(dir.path(), child_args);
        assert_eq!(child["result"]["parent_handoff_id"], id);
        assert!(child["result"]["markdown"]
            .as_str()
            .unwrap()
            .contains(&format!("parent_handoff_id: {id}")));

        // Bad parent ids are rejected.
        let mut bad_parent = basic_args();
        bad_parent["parent_handoff_id"] = json!("ABC");
        assert_eq!(
            create_with_receipt(dir.path(), &bad_parent)
                .unwrap_err()
                .code,
            "invalid_input"
        );
        let mut upper_parent = basic_args();
        upper_parent["parent_handoff_id"] = json!("A".repeat(64));
        assert_eq!(
            create_with_receipt(dir.path(), &upper_parent)
                .unwrap_err()
                .code,
            "invalid_input"
        );
    }

    #[test]
    fn create_rejects_malformed_arguments_and_escaping_artifacts() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("root");
        fs::create_dir_all(&root).unwrap();
        write(&outer.path().join("outside.txt"), b"secret");
        write(&root.join("ok.txt"), b"ok");
        let err = |args: Value| create_with_receipt(&root, &args).unwrap_err().code;

        assert_eq!(err(json!({})), "invalid_input");
        assert_eq!(err(json!({"goal": "   "})), "invalid_input");
        assert_eq!(
            err(json!({"goal": "x".repeat(MAX_GOAL_CHARS + 1)})),
            "invalid_input"
        );
        assert_eq!(err(json!({"goal": "g", "bogus": 1})), "invalid_input");
        assert_eq!(
            err(json!({"goal": "g", "constraints": [""]})),
            "invalid_input"
        );
        assert_eq!(
            err(json!({"goal": "g", "next_actions": ["ok", 3]})),
            "invalid_input"
        );
        assert_eq!(
            err(json!({"goal": "g", "verified_findings": [{"claim": "c"}]})),
            "invalid_input"
        );
        assert_eq!(
            err(json!({"goal": "g", "verified_findings": [{"claim": " ", "evidence": "e"}]})),
            "invalid_input"
        );
        let too_many: Vec<String> = (0..(MAX_LIST_ITEMS + 1)).map(|i| format!("c{i}")).collect();
        assert_eq!(
            err(json!({"goal": "g", "constraints": too_many})),
            "invalid_input"
        );
        // Artifact sandbox: traversal, absolute path, drive path, missing, directory.
        assert_eq!(
            err(json!({"goal": "g", "artifacts": ["../outside.txt"]})),
            "sandbox_violation"
        );
        assert_eq!(
            err(
                json!({"goal": "g", "artifacts": [outer.path().join("outside.txt").to_string_lossy()]})
            ),
            "sandbox_violation"
        );
        assert_eq!(
            err(json!({"goal": "g", "artifacts": [format!("C:{}", "/Windows/win.ini")]})),
            "sandbox_violation"
        );
        assert_eq!(
            err(json!({"goal": "g", "artifacts": ["missing.txt"]})),
            "not_found"
        );
        fs::create_dir_all(root.join("folder")).unwrap();
        assert_eq!(
            err(json!({"goal": "g", "artifacts": ["folder"]})),
            "invalid_input"
        );
    }

    #[test]
    fn resume_reports_clean_then_changed_and_missing() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("a.txt"), b"alpha\n");
        write(&dir.path().join("sub/b.txt"), b"beta\n");
        let mut args = basic_args();
        args["artifacts"] = json!(["a.txt", "sub/b.txt"]);
        let handoff = create(dir.path(), args);
        let result = &handoff["result"];

        let clean = resume_with_receipt(dir.path(), result).unwrap();
        assert_eq!(clean["tool"], "resume");
        assert_eq!(clean["result"]["schema"], "organon.resume.v1");
        assert_eq!(clean["result"]["status"], "clean");
        assert_eq!(clean["result"]["handoff_id"], result["handoff_id"]);
        assert_eq!(clean["result"]["goal"], result["goal"]);
        assert_eq!(clean["result"]["next_actions"], result["next_actions"]);
        assert_eq!(
            clean["result"]["counts"],
            json!({"pinned": 2, "unchanged": 2, "changed": 0, "missing": 0, "blocked": 0})
        );
        assert_eq!(clean["result"]["changed"], json!([]));
        assert_eq!(clean["result"]["missing"], json!([]));
        assert_eq!(clean["result"]["blocked"], json!([]));
        assert_eq!(clean["result"]["guidance"], RESUME_CLEAN_GUIDANCE);

        // Full envelope wrapper produces the identical receipt as the raw result.
        let wrapped = resume_with_receipt(dir.path(), &handoff).unwrap();
        assert_eq!(wrapped, clean);

        // Mutate one artifact and delete another.
        write(&dir.path().join("sub/b.txt"), b"beta changed\n");
        fs::remove_file(dir.path().join("a.txt")).unwrap();
        let drifted = resume_with_receipt(dir.path(), result).unwrap();
        assert_eq!(drifted["result"]["status"], "drifted");
        assert_eq!(
            drifted["result"]["counts"],
            json!({"pinned": 2, "unchanged": 0, "changed": 1, "missing": 1, "blocked": 0})
        );
        assert_eq!(
            drifted["result"]["changed"],
            json!([{
                "path": "sub/b.txt",
                "pinned_sha256": sha256_hex(b"beta\n"),
                "current_sha256": sha256_hex(b"beta changed\n"),
            }])
        );
        assert_eq!(drifted["result"]["missing"], json!(["a.txt"]));
        assert_eq!(drifted["result"]["blocked"], json!([]));
        assert_eq!(drifted["result"]["guidance"], RESUME_DRIFTED_GUIDANCE);
        // Artifact digests changed but the handoff receipt itself is unchanged.
        assert_eq!(
            drifted["receipt"]["input_sha256"],
            clean["receipt"]["input_sha256"]
        );
        assert_ne!(
            drifted["receipt"]["result_sha256"],
            clean["receipt"]["result_sha256"]
        );
    }

    #[test]
    fn resume_detects_tampering_before_trusting_handoff() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("a.txt"), b"alpha\n");
        let mut args = basic_args();
        args["artifacts"] = json!(["a.txt"]);
        let mut handoff = create(dir.path(), args);

        let mut goal_tampered = handoff.clone();
        goal_tampered["result"]["goal"] = json!("Injected goal");
        let error = resume_with_receipt(dir.path(), &goal_tampered).unwrap_err();
        assert_eq!(error.code, "handoff_tampered");

        let mut artifact_tampered = handoff.clone();
        artifact_tampered["result"]["artifacts"][0]["sha256"] = json!("0".repeat(64));
        let error = resume_with_receipt(dir.path(), &artifact_tampered).unwrap_err();
        assert_eq!(error.code, "handoff_tampered");

        let mut finding_tampered = handoff.clone();
        finding_tampered["result"]["verified_findings"][0]["evidence"] = json!("forged");
        assert_eq!(
            resume_with_receipt(dir.path(), &finding_tampered)
                .unwrap_err()
                .code,
            "handoff_tampered"
        );

        // Recomputing the id after dropping schema is self-consistent but invalid.
        let mut bad_schema = handoff["result"].as_object().unwrap().clone();
        bad_schema.remove("markdown");
        bad_schema.remove("handoff_id");
        bad_schema.insert("schema".to_string(), json!("organon.handoff.v0"));
        let bad_id = canonical_sha256(&Value::Object(bad_schema.clone()));
        bad_schema.insert("handoff_id".to_string(), json!(bad_id));
        let error = resume_with_receipt(dir.path(), &Value::Object(bad_schema)).unwrap_err();
        assert_eq!(error.code, "invalid_input");

        // Missing / malformed handoff_id is an input error, not a clean resume.
        let mut missing_id = handoff["result"].as_object().unwrap().clone();
        missing_id.remove("handoff_id");
        assert_eq!(
            resume_with_receipt(dir.path(), &Value::Object(missing_id))
                .unwrap_err()
                .code,
            "invalid_input"
        );
        handoff["result"]["handoff_id"] = json!("not-hex");
        assert_eq!(
            resume_with_receipt(dir.path(), &handoff).unwrap_err().code,
            "invalid_input"
        );
    }

    fn resign(mut core: Map<String, Value>) -> Value {
        let id = canonical_sha256(&Value::Object(core.clone()));
        core.insert("handoff_id".to_string(), json!(id));
        Value::Object(core)
    }

    #[test]
    fn resume_blocks_traversal_and_escaping_artifact_paths() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("root");
        fs::create_dir_all(&root).unwrap();
        write(&outer.path().join("outside.txt"), b"secret");
        let outside_sha = sha256_hex(b"secret");

        let base_core = json!({
            "schema": HANDOFF_SCHEMA,
            "goal": "probe escapes",
            "constraints": [],
            "verified_findings": [],
            "open_questions": [],
            "next_actions": [],
            "parent_handoff_id": null,
        });
        for path in ["../outside.txt", "sub/../../outside.txt", ".."] {
            let mut core = base_core.as_object().unwrap().clone();
            core.insert(
                "artifacts".to_string(),
                json!([{"path": path, "sha256": outside_sha, "size_bytes": 6}]),
            );
            let handoff = resign(core);
            let report = resume_with_receipt(&root, &handoff).unwrap();
            assert_eq!(report["result"]["status"], "drifted", "path {path}");
            assert_eq!(
                report["result"]["blocked"],
                json!([{"path": path, "reason": "sandbox_escape"}]),
                "path {path}"
            );
            assert_eq!(
                report["result"]["counts"],
                json!({"pinned": 1, "unchanged": 0, "changed": 0, "missing": 0, "blocked": 1})
            );
            assert!(report["result"]["missing"].as_array().unwrap().is_empty());
        }

        // Absolute paths and backslashes are rejected by the schema.
        let drive_path = format!("C:{}", "/Windows/win.ini");
        for path in [drive_path.as_str(), "/etc/passwd", "sub\\outside.txt"] {
            let mut core = base_core.as_object().unwrap().clone();
            core.insert(
                "artifacts".to_string(),
                json!([{"path": path, "sha256": outside_sha, "size_bytes": 6}]),
            );
            let handoff = resign(core);
            let error = resume_with_receipt(&root, &handoff).unwrap_err();
            assert_eq!(error.code, "invalid_input", "path {path}");
        }

        // A directory at a pinned path is blocked, not hashed.
        fs::create_dir_all(root.join("dir.txt")).unwrap();
        let mut core = base_core.as_object().unwrap().clone();
        core.insert(
            "artifacts".to_string(),
            json!([{"path": "dir.txt", "sha256": outside_sha, "size_bytes": 0}]),
        );
        let report = resume_with_receipt(&root, &resign(core)).unwrap();
        assert_eq!(
            report["result"]["blocked"],
            json!([{"path": "dir.txt", "reason": "not_regular_file"}])
        );
    }

    #[cfg(unix)]
    #[test]
    fn resume_blocks_symlink_escaping_root() {
        use std::os::unix::fs::symlink;
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("root");
        fs::create_dir_all(&root).unwrap();
        write(&outer.path().join("outside.txt"), b"secret");
        let outside_sha = sha256_hex(b"secret");
        symlink(outer.path().join("outside.txt"), root.join("escape.txt")).unwrap();

        let mut core = json!({
            "schema": HANDOFF_SCHEMA,
            "goal": "symlink escape",
            "constraints": [],
            "verified_findings": [],
            "open_questions": [],
            "next_actions": [],
            "parent_handoff_id": null,
            "artifacts": [{"path": "escape.txt", "sha256": outside_sha, "size_bytes": 6}],
        })
        .as_object()
        .unwrap()
        .clone();
        let id = canonical_sha256(&Value::Object(core.clone()));
        core.insert("handoff_id".to_string(), json!(id));
        let report = resume_with_receipt(&root, &Value::Object(core)).unwrap();
        assert_eq!(report["result"]["status"], "drifted");
        assert_eq!(
            report["result"]["blocked"],
            json!([{"path": "escape.txt", "reason": "sandbox_escape"}])
        );
    }

    #[test]
    fn parent_handoff_files_are_verified_inside_the_root() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("root");
        fs::create_dir_all(&root).unwrap();
        let parent = create(&root, basic_args());
        write(
            &root.join("parent.json"),
            serde_json::to_string_pretty(&parent).unwrap().as_bytes(),
        );
        let parent_id = parent["result"]["handoff_id"].as_str().unwrap();
        assert_eq!(
            verify_parent_handoff_file(&root, "parent.json").unwrap(),
            parent_id
        );

        // Wrapper persisted as compact JSON still verifies.
        write(
            &root.join("wrapped.json"),
            serde_json::to_string(&parent).unwrap().as_bytes(),
        );
        assert_eq!(
            verify_parent_handoff_file(&root, "wrapped.json").unwrap(),
            parent_id
        );

        // A tampered parent file is refused with handoff_tampered.
        let mut tampered = parent.clone();
        tampered["result"]["goal"] = json!("tampered");
        write(
            &root.join("tampered.json"),
            serde_json::to_string(&tampered).unwrap().as_bytes(),
        );
        assert_eq!(
            verify_parent_handoff_file(&root, "tampered.json")
                .unwrap_err()
                .code,
            "handoff_tampered"
        );

        // Parent files outside the root or escaping it are rejected.
        write(&outer.path().join("outside.json"), b"{}");
        assert_eq!(
            verify_parent_handoff_file(&root, "../outside.json")
                .unwrap_err()
                .code,
            "sandbox_violation"
        );
        assert_eq!(
            verify_parent_handoff_file(&root, "missing.json")
                .unwrap_err()
                .code,
            "not_found"
        );
    }
}
