//! Lossless Skill Studio package editor, version history and local skill import.
//!
//! All writes are guarded by optimistic snapshot checks (`stale_plan` on
//! mismatch), canonical path containment inside the skill directory, refusal to
//! follow symlinked files, and full pre-save backups in `<backups>/skill-edits/`.

use crate::hub_types::{atomic_write_bytes, canonicalize_lenient, HubContext};
use crate::receipt::sha256_file_hex;
use crate::ToolError;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::{audit_object, has_skill_md, links, matrix, scan_library, LibrarySkill};

const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
const MAX_PREVIEW_BYTES: u64 = 512 * 1024;
const MAX_FILES_PER_SAVE: usize = 50;
const MAX_DESCRIPTION_CHARS: usize = 2000;
const MAX_PATH_CHARS: usize = 160;
const JOURNAL_MAX_ENTRIES: usize = 200;

const ALLOWED_EXTS: &[&str] = &[
    "md", "markdown", "txt", "py", "js", "mjs", "cjs", "sh", "ps1", "json", "toml", "yaml", "yml",
    "csv", "rs",
];

const DESCRIPTION_NOTE: &str =
    "The description tells the model when to trigger this skill; keep it specific about task and context.";
const SKILL_NAME_NOTE: &str =
    "Frontmatter name is set to the skill folder leaf name so folder name and frontmatter name match.";

// ---------------------------------------------------------------------------
// Shared parsing and safety helpers
// ---------------------------------------------------------------------------

struct SkillParts {
    fm_lines: Vec<String>,
    has_frontmatter: bool,
    body: String,
}

fn split_skill_parts(text: &str) -> SkillParts {
    let clean = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines: Vec<&str> = clean
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    if lines.first().copied() != Some("---") {
        return SkillParts {
            fm_lines: Vec::new(),
            has_frontmatter: false,
            body: clean.to_string(),
        };
    }
    let close = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| **line == "---")
        .map(|(index, _)| index);
    let Some(end) = close else {
        return SkillParts {
            fm_lines: Vec::new(),
            has_frontmatter: false,
            body: clean.to_string(),
        };
    };
    let fm_lines: Vec<String> = lines[1..end]
        .iter()
        .map(|line| (*line).to_string())
        .collect();
    let body_raw = if end + 1 < lines.len() {
        lines[end + 1..].join("\n")
    } else {
        String::new()
    };
    let body = body_raw.trim_start_matches(['\r', '\n']).to_string();
    SkillParts {
        fm_lines,
        has_frontmatter: true,
        body,
    }
}

fn frontmatter_key(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    if matches!(
        trimmed.chars().next(),
        None | Some(' ') | Some('\t') | Some('#')
    ) {
        return None;
    }
    trimmed
        .split_once(':')
        .map(|(key, _)| key.trim())
        .filter(|key| !key.is_empty())
}

fn is_name_or_desc_line(line: &str) -> bool {
    matches!(frontmatter_key(line), Some("name" | "description"))
}

fn extra_from_lines(fm_lines: &[String]) -> Vec<String> {
    fm_lines
        .iter()
        .map(|line| line.trim_end())
        .filter(|line| !line.trim().is_empty() && !is_name_or_desc_line(line))
        .map(str::to_string)
        .collect()
}

fn resolve_library_skill(ctx: &HubContext, req: &Value) -> Result<LibrarySkill, ToolError> {
    let raw = req
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::invalid("missing required string field 'name'"))?;
    let name = raw.trim();
    if name.is_empty()
        || name.contains("..")
        || name.contains('\\')
        || name.contains('\0')
        || name.chars().any(char::is_control)
    {
        return Err(ToolError::invalid("skill 'name' is not a valid skill name"));
    }
    let library = scan_library(&ctx.library_dir);
    let found = if name.contains('/') {
        library.iter().find(|skill| skill.dir_name == name)
    } else {
        library
            .iter()
            .find(|skill| skill.name == name)
            .or_else(|| library.iter().find(|skill| skill.dir_name == name))
    };
    found
        .cloned()
        .ok_or_else(|| ToolError::not_found("skill not found in library"))
}

fn find_library_skill_by_name(ctx: &HubContext, skill_name: &str) -> Option<LibrarySkill> {
    scan_library(&ctx.library_dir)
        .into_iter()
        .find(|skill| skill.name == skill_name)
}

fn canonical_skill_dir(lib: &LibrarySkill) -> Result<PathBuf, ToolError> {
    lib.dir
        .canonicalize()
        .map_err(|_| ToolError::not_found("skill directory is not accessible"))
}

fn validate_rel_path(raw: &str) -> Result<String, ToolError> {
    if raw.is_empty() || raw.contains('\0') || raw.contains('\\') || raw.starts_with('/') {
        return Err(ToolError::sandbox(
            "file path must be a relative POSIX path inside the skill",
        ));
    }
    if raw.chars().count() > MAX_PATH_CHARS {
        return Err(ToolError::invalid(
            "file path must be at most 160 characters",
        ));
    }
    let bytes = raw.as_bytes();
    if (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':') || raw.contains(':')
    {
        return Err(ToolError::invalid("file path must not contain ':'"));
    }
    let segments: Vec<&str> = raw.split('/').collect();
    if segments.is_empty() || segments.len() > 3 {
        return Err(ToolError::invalid(
            "file path must have between 1 and 3 segments",
        ));
    }
    for segment in &segments {
        if segment.is_empty() || *segment == "." || *segment == ".." || segment.starts_with('.') {
            return Err(ToolError::invalid(
                "file path segments must not be empty, '.'/'..' or start with '.'",
            ));
        }
    }
    if raw == "SKILL.md" {
        return Err(ToolError::invalid(
            "SKILL.md cannot be edited or removed via file lists; use description and body",
        ));
    }
    let ext = raw
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    if !ALLOWED_EXTS.contains(&ext.as_str()) {
        return Err(ToolError::invalid(format!(
            "file extension '{ext}' is not allowed for Skill Studio edits"
        )));
    }
    Ok(raw.to_string())
}

/// Resolve `rel` under canonical `skill_dir`, requiring canonical parent inside
/// `skill_dir` and refusing symlinked or non-regular targets.
fn resolve_safe_target(skill_dir: &Path, rel: &str) -> Result<PathBuf, ToolError> {
    let lexical = skill_dir.join(rel);
    let parent = lexical
        .parent()
        .ok_or_else(|| ToolError::invalid("target file has no parent directory"))?;
    let canon_parent = canonicalize_lenient(parent)?;
    if !canon_parent.starts_with(skill_dir) {
        return Err(ToolError::sandbox(
            "file path resolves outside the skill directory",
        ));
    }
    if let Ok(meta) = fs::symlink_metadata(&lexical) {
        if meta.file_type().is_symlink() {
            return Err(ToolError::sandbox(
                "refusing to write or remove a symlinked file inside the skill",
            ));
        }
        if !meta.is_file() {
            return Err(ToolError::invalid(
                "target file path exists and is not a regular file",
            ));
        }
    }
    let leaf = lexical
        .file_name()
        .ok_or_else(|| ToolError::invalid("target file has no file name"))?;
    let resolved = canon_parent.join(leaf);
    if !resolved.starts_with(skill_dir) {
        return Err(ToolError::sandbox(
            "file path resolves outside the skill directory",
        ));
    }
    Ok(resolved)
}

fn escape_yaml_double(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_control() {
            continue;
        }
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    out
}

fn with_trailing_newline(text: &str) -> String {
    let trimmed = text.trim_start_matches(['\r', '\n']);
    let mut out = trimmed.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn build_skill_md(yaml_name: &str, escaped_desc: &str, extras: &[String], body: &str) -> String {
    let mut content = format!("---\nname: {yaml_name}\ndescription: \"{escaped_desc}\"\n");
    for line in extras {
        content.push_str(line);
        content.push('\n');
    }
    content.push_str("---\n\n");
    content.push_str(&with_trailing_newline(body));
    content
}

fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_valid_backup_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

// ---------------------------------------------------------------------------
// Journal helpers
// ---------------------------------------------------------------------------

fn journal_path(ctx: &HubContext) -> PathBuf {
    ctx.organon_dir().join("skill-backups.json")
}

fn load_journal(ctx: &HubContext) -> Vec<Value> {
    let Ok(text) = fs::read_to_string(journal_path(ctx)) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    value
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn write_journal(ctx: &HubContext, entries: &[Value]) -> Result<(), ToolError> {
    let value = json!({
        "schema": "organon.skill-backups.v1",
        "entries": entries,
    });
    let mut bytes = serde_json::to_vec_pretty(&value)
        .map_err(|err| ToolError::io(format!("cannot serialize skill backups journal: {err}")))?;
    bytes.push(b'\n');
    atomic_write_bytes(&journal_path(ctx), &bytes)
}

fn append_journal_entry(ctx: &HubContext, entry: Value) -> Result<(), ToolError> {
    let mut entries = load_journal(ctx);
    entries.push(entry);
    if entries.len() > JOURNAL_MAX_ENTRIES {
        let excess = entries.len() - JOURNAL_MAX_ENTRIES;
        entries.drain(..excess);
    }
    write_journal(ctx, &entries)
}

fn update_journal_entry_after(
    ctx: &HubContext,
    backup_id: &str,
    snapshot_after: &str,
    files_changed: usize,
) -> Result<(), ToolError> {
    let mut entries = load_journal(ctx);
    for entry in &mut entries {
        if entry.get("backup_id").and_then(Value::as_str) == Some(backup_id) {
            if let Some(object) = entry.as_object_mut() {
                object.insert("snapshot_after".to_string(), json!(snapshot_after));
                object.insert("files_changed".to_string(), json!(files_changed));
            }
        }
    }
    write_journal(ctx, &entries)
}

fn is_safe_backup_rel(rel: &str) -> bool {
    if rel.is_empty() || rel.contains('\\') || rel.contains('\0') || rel.starts_with('/') {
        return false;
    }
    let bytes = rel.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    rel.split('/')
        .all(|seg| !seg.is_empty() && seg != "." && seg != ".." && !seg.starts_with('.'))
}

fn resolve_backup_dir_from_entry(ctx: &HubContext, entry: &Value) -> Result<PathBuf, ToolError> {
    let rel = entry
        .get("backup_rel")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::not_found("backup entry has no stored folder"))?;
    if !is_safe_backup_rel(rel) {
        return Err(ToolError::sandbox("invalid backup folder path in journal"));
    }
    let backups_root = ctx
        .backups_dir()
        .canonicalize()
        .map_err(|_| ToolError::not_found("backups directory does not exist"))?;
    let canon = backups_root
        .join(rel)
        .canonicalize()
        .map_err(|_| ToolError::not_found("backup folder no longer exists on disk"))?;
    if !canon.starts_with(&backups_root) || !canon.is_dir() {
        return Err(ToolError::sandbox(
            "backup folder is outside the backups directory",
        ));
    }
    Ok(canon)
}

fn find_journal_entry(ctx: &HubContext, backup_id: &str) -> Result<Value, ToolError> {
    load_journal(ctx)
        .into_iter()
        .find(|entry| entry.get("backup_id").and_then(Value::as_str) == Some(backup_id))
        .ok_or_else(|| ToolError::not_found("backup_id was not found in skill backups"))
}

fn new_backup_id(ctx: &HubContext) -> String {
    for _ in 0..8 {
        let candidate = format!("bak_{}", links::random_hex(6));
        if !ctx
            .backups_dir()
            .join("skill-edits")
            .join(&candidate)
            .exists()
        {
            return candidate;
        }
    }
    format!("bak_{}", links::random_hex(10))
}

fn leaf_folder_name(dir: &Path) -> Result<String, ToolError> {
    dir.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| ToolError::invalid("skill directory has no folder name"))
}

fn copy_backup(skill_dir: &Path, backup_skill_dir: &Path) -> Result<String, ToolError> {
    let current_hash = links::skill_tree_digest(skill_dir)?.0;
    fs::create_dir_all(backup_skill_dir)
        .map_err(|err| ToolError::io(format!("cannot create backup folder: {}", err.kind())))?;
    links::copy_dir_filtered(skill_dir, backup_skill_dir)?;
    if !backup_skill_dir.join("SKILL.md").is_file() {
        return Err(ToolError::io(
            "backup verification failed: SKILL.md missing in backup",
        ));
    }
    let copied_hash = links::skill_tree_digest(backup_skill_dir)?.0;
    if copied_hash != current_hash {
        return Err(ToolError::io(
            "backup verification failed: backup tree digest differs",
        ));
    }
    Ok(current_hash)
}

// ---------------------------------------------------------------------------
// Package reading
// ---------------------------------------------------------------------------

fn package_file_entry(path: &Path, rel: &str, size_bytes: u64) -> Result<Value, ToolError> {
    let sha256 = sha256_file_hex(path)?;
    if rel == "SKILL.md" {
        let bytes = fs::read(path)
            .map_err(|err| ToolError::io(format!("cannot read SKILL.md: {}", err.kind())))?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        return Ok(json!({
            "path": rel,
            "size_bytes": size_bytes,
            "sha256": sha256,
            "kind": "skill_md",
            "editable": true,
            "text": text,
            "binary": false,
        }));
    }
    let text: Option<String> = if size_bytes <= MAX_PREVIEW_BYTES {
        fs::read(path).ok().and_then(|bytes| {
            if bytes.contains(&0) {
                None
            } else {
                String::from_utf8(bytes).ok()
            }
        })
    } else {
        None
    };
    match text {
        Some(content) => {
            let ext = rel
                .rsplit_once('.')
                .map(|(_, ext)| ext.to_ascii_lowercase())
                .unwrap_or_default();
            let editable = ALLOWED_EXTS.contains(&ext.as_str());
            Ok(json!({
                "path": rel,
                "size_bytes": size_bytes,
                "sha256": sha256,
                "kind": "text",
                "editable": editable,
                "text": content,
                "binary": false,
            }))
        }
        None => Ok(json!({
            "path": rel,
            "size_bytes": size_bytes,
            "sha256": sha256,
            "kind": "binary",
            "editable": false,
            "text": Value::Null,
            "binary": true,
        })),
    }
}

fn collect_package_files(dir: &Path, base: &Path, out: &mut Vec<Value>) -> Result<(), ToolError> {
    let iter = fs::read_dir(dir)
        .map_err(|err| ToolError::io(format!("unable to read skill directory: {}", err.kind())))?;
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    for entry in iter {
        let entry = entry
            .map_err(|err| ToolError::io(format!("unable to read skill entry: {}", err.kind())))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if links::should_ignore_name(&name) {
            continue;
        }
        entries.push((name, entry.path()));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    for (_, path) in entries {
        let meta = fs::symlink_metadata(&path).map_err(|err| {
            ToolError::io(format!("unable to inspect skill entry: {}", err.kind()))
        })?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_package_files(&path, base, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(base)
                .unwrap_or(&path)
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push(package_file_entry(&path, &rel, meta.len())?);
        }
    }
    Ok(())
}

fn read_package_inner(ctx: &HubContext, lib: &LibrarySkill) -> Result<Value, ToolError> {
    let skill_dir = canonical_skill_dir(lib)?;
    let md_bytes = fs::read(skill_dir.join("SKILL.md"))
        .map_err(|err| ToolError::io(format!("cannot read SKILL.md: {}", err.kind())))?;
    let md_text = String::from_utf8_lossy(&md_bytes).into_owned();
    let est_tokens = md_bytes.len().div_ceil(4);
    let parts = split_skill_parts(&md_text);
    let description = super::parse_frontmatter_info(&md_text)
        .description
        .unwrap_or_default();
    let est_desc_tokens = description.len().div_ceil(4);
    let snapshot = links::skill_tree_digest(&skill_dir)?.0;

    let mut files = Vec::new();
    collect_package_files(&skill_dir, &skill_dir, &mut files)?;
    if !files
        .iter()
        .any(|item| item.get("path").and_then(Value::as_str) == Some("SKILL.md"))
    {
        files.push(package_file_entry(
            &skill_dir.join("SKILL.md"),
            "SKILL.md",
            md_bytes.len() as u64,
        )?);
    }
    files.sort_by(|left, right| {
        left.get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .cmp(right.get("path").and_then(Value::as_str).unwrap_or(""))
    });

    let mut backup_entries: Vec<(String, usize, Value)> = Vec::new();
    for (index, entry) in load_journal(ctx).into_iter().enumerate() {
        if entry.get("skill_name").and_then(Value::as_str) != Some(lib.name.as_str()) {
            continue;
        }
        let Ok(folder) = resolve_backup_dir_from_entry(ctx, &entry) else {
            continue;
        };
        if !folder.join("SKILL.md").is_file() {
            continue;
        }
        let time_utc = entry
            .get("time_utc")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let summary = json!({
            "backup_id": entry.get("backup_id").and_then(Value::as_str).unwrap_or(""),
            "time_utc": time_utc,
            "note": entry.get("note").and_then(Value::as_str).unwrap_or(""),
            "snapshot_after": entry.get("snapshot_after").and_then(Value::as_str).unwrap_or(""),
        });
        backup_entries.push((time_utc, index, summary));
    }
    backup_entries.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)).reverse());
    let backups: Vec<Value> = backup_entries
        .into_iter()
        .map(|(_, _, value)| value)
        .collect();

    Ok(json!({
        "name": lib.name,
        "dir_name": lib.dir_name,
        "description": description,
        "body": parts.body,
        "extra_frontmatter": extra_from_lines(&parts.fm_lines),
        "frontmatter_raw": parts.fm_lines.join("\n"),
        "snapshot": snapshot,
        "est_tokens": est_tokens,
        "est_desc_tokens": est_desc_tokens,
        "audit": audit_object(&ctx.library_dir, &lib.dir_name, lib.digest_error.as_ref()),
        "files": files,
        "backups": backups,
        "description_note": DESCRIPTION_NOTE,
    }))
}

/// `POST /api/skills/read` — read a library skill package for editing.
pub fn read_package(ctx: &HubContext, req: &Value) -> Result<Value, ToolError> {
    let lib = resolve_library_skill(ctx, req)?;
    read_package_inner(ctx, &lib)
}

// ---------------------------------------------------------------------------
// Save + rollback
// ---------------------------------------------------------------------------

fn restore_from_backup_copy(
    skill_dir: &Path,
    backup_skill_dir: &Path,
    expected_hash: &str,
) -> bool {
    let Ok(backup_manifest) = links::skill_tree_manifest(backup_skill_dir) else {
        return false;
    };
    for rel in backup_manifest.keys() {
        let Ok(dest) = resolve_safe_target(skill_dir, rel) else {
            return false;
        };
        if let Some(parent) = dest.parent() {
            if fs::create_dir_all(parent).is_err() {
                return false;
            }
        }
        if fs::copy(backup_skill_dir.join(rel), &dest).is_err() {
            return false;
        }
    }
    if let Ok(current_manifest) = links::skill_tree_manifest(skill_dir) {
        for rel in current_manifest.keys() {
            if !backup_manifest.contains_key(rel) {
                if let Ok(dest) = resolve_safe_target(skill_dir, rel) {
                    let _ = fs::remove_file(&dest);
                }
            }
        }
    }
    links::skill_tree_digest(skill_dir)
        .map(|(hash, _, _)| hash == expected_hash)
        .unwrap_or(false)
}

fn validate_extra_frontmatter(
    req: &Value,
    fallback: Vec<String>,
) -> Result<Vec<String>, ToolError> {
    match req.get("extra_frontmatter") {
        None | Some(Value::Null) => Ok(fallback),
        Some(Value::Array(items)) => {
            let mut out = Vec::new();
            for item in items {
                let raw = item.as_str().ok_or_else(|| {
                    ToolError::invalid("'extra_frontmatter' must be an array of strings")
                })?;
                let trimmed_start = raw.trim_start();
                if raw.contains('\n')
                    || raw.contains('\r')
                    || raw.contains('\0')
                    || trimmed_start.starts_with("---")
                    || trimmed_start.starts_with("name:")
                    || trimmed_start.starts_with("description:")
                    || is_name_or_desc_line(raw)
                    || !raw.contains(':')
                {
                    return Err(ToolError::invalid(
                        "each extra_frontmatter line must be a non-name/description 'key: value' line without '---'",
                    ));
                }
                out.push(raw.trim_end().to_string());
            }
            Ok(out)
        }
        Some(_) => Err(ToolError::invalid(
            "'extra_frontmatter' must be an array of strings",
        )),
    }
}

fn count_manifest_changes(
    old: &BTreeMap<String, (String, u64)>,
    new: &BTreeMap<String, (String, u64)>,
) -> usize {
    let keys: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    keys.into_iter()
        .filter(|key| old.get(*key) != new.get(*key))
        .count()
}

fn clean_note(raw: Option<&Value>, default: &str) -> String {
    raw.and_then(Value::as_str)
        .map(|text| {
            let mapped: String = text
                .chars()
                .map(|ch| if ch.is_control() { ' ' } else { ch })
                .collect();
            mapped.trim().chars().take(200).collect::<String>()
        })
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| default.to_string())
}

/// `POST /api/skills/save` — validated, backed-up package save.
pub fn save_package(ctx: &HubContext, req: &Value) -> Result<Value, ToolError> {
    // 1. Resolve skill and verify expected snapshot before anything else.
    let lib = resolve_library_skill(ctx, req)?;
    let skill_dir = canonical_skill_dir(&lib)?;
    let expected = req
        .get("expected_snapshot")
        .and_then(Value::as_str)
        .filter(|text| is_sha256_hex(text))
        .ok_or_else(|| {
            ToolError::invalid("'expected_snapshot' is required and must be a 64-hex string")
        })?;
    let snapshot_before = links::skill_tree_digest(&skill_dir)?.0;
    if snapshot_before != expected {
        return Err(ToolError::new(
            "stale_plan",
            "Skill package changed on disk since it was loaded; reload before saving",
        ));
    }

    let md_path = skill_dir.join("SKILL.md");
    let md_meta = fs::symlink_metadata(&md_path)
        .map_err(|err| ToolError::io(format!("cannot inspect SKILL.md: {}", err.kind())))?;
    if md_meta.file_type().is_symlink() || !md_meta.is_file() {
        return Err(ToolError::sandbox(
            "SKILL.md must be a regular non-symlink file",
        ));
    }
    let old_md_text = fs::read_to_string(&md_path)
        .map_err(|err| ToolError::io(format!("cannot read SKILL.md: {}", err.kind())))?;
    let old_parts = split_skill_parts(&old_md_text);

    // 2. Validate description, body and extra frontmatter.
    let raw_desc = req
        .get("description")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::invalid("'description' is required and must be a string"))?;
    if raw_desc.contains('\n') || raw_desc.contains('\r') {
        return Err(ToolError::invalid(
            "'description' must be a single line without embedded newlines",
        ));
    }
    let desc = raw_desc.trim();
    if desc.is_empty() {
        return Err(ToolError::invalid("'description' must be non-empty"));
    }
    if desc.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(ToolError::invalid(
            "'description' must be at most 2000 characters",
        ));
    }
    let escaped_desc = escape_yaml_double(desc);

    let body = match req.get("body") {
        None | Some(Value::Null) => old_parts.body.clone(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => return Err(ToolError::invalid("'body' must be a string")),
    };
    if body.len() > MAX_FILE_BYTES {
        return Err(ToolError::invalid("'body' exceeds the 2 MiB size limit"));
    }
    let extras = validate_extra_frontmatter(req, extra_from_lines(&old_parts.fm_lines))?;

    // 3. Validate all file_edits and remove_files before any write.
    let mut edits: Vec<(String, PathBuf, String)> = Vec::new();
    let mut edit_paths: BTreeSet<String> = BTreeSet::new();
    match req.get("file_edits") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            if items.len() > MAX_FILES_PER_SAVE {
                return Err(ToolError::invalid(
                    "at most 50 files can be edited per save call",
                ));
            }
            for item in items {
                let path = item.get("path").and_then(Value::as_str).ok_or_else(|| {
                    ToolError::invalid("each file_edits item requires string 'path'")
                })?;
                let content = item.get("content").and_then(Value::as_str).ok_or_else(|| {
                    ToolError::invalid("each file_edits item requires string 'content'")
                })?;
                let rel = validate_rel_path(path)?;
                if content.len() > MAX_FILE_BYTES {
                    return Err(ToolError::invalid(format!(
                        "edited file '{rel}' exceeds the 2 MiB size limit"
                    )));
                }
                if !edit_paths.insert(rel.clone()) {
                    return Err(ToolError::invalid("duplicate file path in 'file_edits'"));
                }
                let dest = resolve_safe_target(&skill_dir, &rel)?;
                edits.push((rel, dest, content.to_string()));
            }
        }
        Some(_) => {
            return Err(ToolError::invalid(
                "'file_edits' must be an array of {path, content} objects",
            ))
        }
    }

    let mut removes: Vec<(String, PathBuf)> = Vec::new();
    let mut remove_paths: BTreeSet<String> = BTreeSet::new();
    match req.get("remove_files") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            if items.len() > MAX_FILES_PER_SAVE {
                return Err(ToolError::invalid(
                    "at most 50 files can be removed per save call",
                ));
            }
            for item in items {
                let raw_rel = item.as_str().ok_or_else(|| {
                    ToolError::invalid("'remove_files' must be an array of strings")
                })?;
                let rel = validate_rel_path(raw_rel)?;
                if edit_paths.contains(&rel) {
                    return Err(ToolError::invalid(format!(
                        "'{rel}' cannot appear in both file_edits and remove_files"
                    )));
                }
                if !remove_paths.insert(rel.clone()) {
                    return Err(ToolError::invalid("duplicate file path in 'remove_files'"));
                }
                let dest = resolve_safe_target(&skill_dir, &rel)?;
                let meta = fs::symlink_metadata(&dest).map_err(|_| {
                    ToolError::invalid(format!("remove_files target does not exist: '{rel}'"))
                })?;
                if meta.file_type().is_symlink() || !meta.is_file() {
                    return Err(ToolError::sandbox(
                        "remove_files target must be a regular non-symlink file",
                    ));
                }
                removes.push((rel, dest));
            }
        }
        Some(_) => {
            return Err(ToolError::invalid(
                "'remove_files' must be an array of strings",
            ))
        }
    }

    let yaml_name = leaf_folder_name(&skill_dir)?;
    let new_md = build_skill_md(&yaml_name, &escaped_desc, &extras, &body);
    let old_manifest = links::skill_tree_manifest(&skill_dir)?;

    // 4. Lossless pre-save backup before any write.
    let backup_id = new_backup_id(ctx);
    let backups_root = ctx.backups_dir();
    let backup_skill_dir = backups_root
        .join("skill-edits")
        .join(&backup_id)
        .join(&yaml_name);
    if let Err(err) = copy_backup(&skill_dir, &backup_skill_dir) {
        let _ = fs::remove_dir_all(backups_root.join("skill-edits").join(&backup_id));
        return Err(err);
    }

    // 5. Write SKILL.md, apply file edits, remove backed-up files; roll back on failure.
    let write_outcome = (|| -> Result<(), ToolError> {
        atomic_write_bytes(&md_path, new_md.as_bytes())?;
        for (rel, dest, content) in &edits {
            let parent = dest
                .parent()
                .ok_or_else(|| ToolError::invalid("edited file has no parent"))?;
            let canon_parent = canonicalize_lenient(parent)?;
            if !canon_parent.starts_with(&skill_dir) {
                return Err(ToolError::sandbox(
                    "file edit parent escaped the skill directory",
                ));
            }
            fs::create_dir_all(&canon_parent).map_err(|err| {
                ToolError::io(format!("cannot create parent for '{rel}': {}", err.kind()))
            })?;
            atomic_write_bytes(dest, content.as_bytes())?;
        }
        for (rel, dest) in &removes {
            if !backup_skill_dir.join(rel).is_file() {
                return Err(ToolError::io(format!(
                    "refusing to remove '{rel}': verified backup copy missing"
                )));
            }
            let meta = fs::symlink_metadata(dest).map_err(|err| {
                ToolError::io(format!(
                    "cannot inspect '{rel}' before removal: {}",
                    err.kind()
                ))
            })?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(ToolError::sandbox(
                    "remove_files target changed type before removal",
                ));
            }
            fs::remove_file(dest).map_err(|err| {
                ToolError::io(format!("cannot remove file '{rel}': {}", err.kind()))
            })?;
        }
        Ok(())
    })();

    if let Err(err) = write_outcome {
        let rolled_back = restore_from_backup_copy(&skill_dir, &backup_skill_dir, &snapshot_before);
        let status = if rolled_back {
            "previous content restored from backup".to_string()
        } else {
            format!("automatic rollback incomplete; pre-save copy preserved under backup_id {backup_id}")
        };
        return Err(ToolError::new(
            &err.code,
            format!("Save failed ({}) — {status}", err.message),
        ));
    }

    let new_snapshot = links::skill_tree_digest(&skill_dir)?.0;
    let new_manifest = links::skill_tree_manifest(&skill_dir).unwrap_or_default();
    let files_changed = count_manifest_changes(&old_manifest, &new_manifest);

    // 7. Record journal entry (relative backup path only, never absolute paths).
    let backup_rel = format!("skill-edits/{backup_id}/{yaml_name}");
    let entry = json!({
        "backup_id": backup_id,
        "skill_name": lib.name,
        "folder_name": yaml_name,
        "backup_rel": backup_rel,
        "time_utc": links::utc_now_iso(),
        "note": clean_note(req.get("note"), "Saved from Skill Studio"),
        "snapshot_before": snapshot_before,
        "snapshot_after": new_snapshot,
        "files_changed": files_changed,
    });
    append_journal_entry(ctx, entry)?;

    // 8. Fresh read_package, audit and matrix.
    let package = read_package_inner(ctx, &lib)?;
    let audit = package.get("audit").cloned().unwrap_or_else(|| {
        audit_object(&ctx.library_dir, &lib.dir_name, lib.digest_error.as_ref())
    });
    Ok(json!({
        "saved": true,
        "name": lib.name,
        "snapshot": new_snapshot,
        "backup_id": backup_id,
        "note": SKILL_NAME_NOTE,
        "audit": audit,
        "matrix": matrix(ctx)?,
        "package": package,
    }))
}

// ---------------------------------------------------------------------------
// Exact directory restore (used by undo_save and restore_backup)
// ---------------------------------------------------------------------------

fn restore_dir_exact(
    skill_dir: &Path,
    backup_dir: &Path,
    pre_restore_safety_dir: &Path,
) -> Result<String, ToolError> {
    if !backup_dir.join("SKILL.md").is_file() {
        return Err(ToolError::not_found(
            "backup folder does not contain SKILL.md",
        ));
    }
    let expected_hash = links::skill_tree_digest(backup_dir)?.0;
    let parent = skill_dir
        .parent()
        .ok_or_else(|| ToolError::invalid("skill directory has no parent"))?;

    let staged = parent.join(format!(
        ".organon-restore-stage-{}-{}",
        std::process::id(),
        links::random_hex(6)
    ));
    if let Err(err) = links::copy_dir_filtered(backup_dir, &staged) {
        let _ = fs::remove_dir_all(&staged);
        return Err(err);
    }
    match links::skill_tree_digest(&staged) {
        Ok((hash, _, _)) if hash == expected_hash => {}
        _ => {
            let _ = fs::remove_dir_all(&staged);
            return Err(ToolError::io(
                "staged restore directory failed digest verification; skill left untouched",
            ));
        }
    }

    // Keep an untracked full safety copy in the backups area as well.
    let _ = copy_backup(skill_dir, pre_restore_safety_dir);

    let old_aside = parent.join(format!(
        ".organon-restore-old-{}-{}",
        std::process::id(),
        links::random_hex(6)
    ));
    if let Err(err) = fs::rename(skill_dir, &old_aside) {
        let _ = fs::remove_dir_all(&staged);
        return Err(ToolError::io(format!(
            "cannot move current skill aside for restore: {}",
            err.kind()
        )));
    }

    if let Err(err) = fs::rename(&staged, skill_dir) {
        let rollback = fs::rename(&old_aside, skill_dir).is_ok();
        let _ = fs::remove_dir_all(&staged);
        return Err(ToolError::io(format!(
            "restore rename failed ({}) — rollback {}",
            err.kind(),
            if rollback { "succeeded" } else { "FAILED" }
        )));
    }

    let verified = links::skill_tree_digest(skill_dir)
        .map(|(hash, _, _)| hash == expected_hash)
        .unwrap_or(false);
    if !verified {
        let failed_dir = parent.join(format!(
            ".organon-restore-failed-{}-{}",
            std::process::id(),
            links::random_hex(6)
        ));
        let moved = fs::rename(skill_dir, &failed_dir).is_ok();
        let restored_old = moved && links::move_dir_lossless(&old_aside, skill_dir).is_ok();
        if moved && !restored_old {
            let _ = links::move_dir_lossless(&failed_dir, skill_dir);
        }
        return Err(ToolError::io(format!(
            "restored directory failed digest verification — rollback {}",
            if restored_old { "succeeded" } else { "FAILED" }
        )));
    }

    let _ = fs::remove_dir_all(&old_aside);
    Ok(expected_hash)
}

fn pre_restore_untracked_dir(ctx: &HubContext, leaf: &str) -> PathBuf {
    ctx.backups_dir()
        .join("skill-edits")
        .join(format!("pre-restore-{}", links::random_hex(8)))
        .join(leaf)
}

fn resolve_entry_for_skill(
    ctx: &HubContext,
    req: &Value,
) -> Result<(LibrarySkill, PathBuf, Value), ToolError> {
    let raw_id = req
        .get("backup_id")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::invalid("missing required string field 'backup_id'"))?;
    if !is_valid_backup_id(raw_id) {
        return Err(ToolError::invalid(
            "'backup_id' may contain only lowercase a-z, 0-9 and '_'",
        ));
    }
    let entry = find_journal_entry(ctx, raw_id)?;
    let entry_skill = entry
        .get("skill_name")
        .and_then(Value::as_str)
        .unwrap_or("");

    let lib = if req.get("name").map(|v| !v.is_null()).unwrap_or(false) {
        let lib = resolve_library_skill(ctx, req)?;
        if !entry_skill.is_empty() && entry_skill != lib.name {
            return Err(ToolError::invalid("backup belongs to a different skill"));
        }
        lib
    } else {
        find_library_skill_by_name(ctx, entry_skill)
            .ok_or_else(|| ToolError::not_found("skill for this backup is not in the library"))?
    };
    let backup_dir = resolve_backup_dir_from_entry(ctx, &entry)?;
    if !backup_dir.join("SKILL.md").is_file() {
        return Err(ToolError::not_found("backup folder is incomplete"));
    }
    Ok((lib, backup_dir, entry))
}

/// `POST /api/skills/undo-save` — strict guard: current snapshot must equal the
/// entry's `snapshot_after`; restores the exact state in that backup folder.
pub fn undo_save(ctx: &HubContext, req: &Value) -> Result<Value, ToolError> {
    let (lib, backup_dir, entry) = resolve_entry_for_skill(ctx, req)?;
    let skill_dir = canonical_skill_dir(&lib)?;
    let current_hash = links::skill_tree_digest(&skill_dir)?.0;
    let expected_current = entry
        .get("snapshot_after")
        .and_then(Value::as_str)
        .unwrap_or("");
    if current_hash != expected_current {
        return Err(ToolError::new(
            "stale_plan",
            "Skill package changed after this save; undo_save refused to protect newer edits",
        ));
    }
    let leaf = leaf_folder_name(&skill_dir)?;
    let safety_dir = pre_restore_untracked_dir(ctx, &leaf);
    let new_snapshot = restore_dir_exact(&skill_dir, &backup_dir, &safety_dir)?;
    let backup_id = entry.get("backup_id").and_then(Value::as_str).unwrap_or("");
    Ok(json!({
        "restored": true,
        "backup_id": backup_id,
        "snapshot": new_snapshot,
        "matrix": matrix(ctx)?,
        "package": read_package_inner(ctx, &lib)?,
    }))
}

/// `POST /api/skills/restore` — explicit version restore with an automatic
/// pre-restore backup whose journal `snapshot_after` is set to the post-restore
/// hash, so `undo_save(pre_restore_backup_id)` reverts this restore directly.
pub fn restore_backup(ctx: &HubContext, req: &Value) -> Result<Value, ToolError> {
    let (lib, backup_dir, entry) = resolve_entry_for_skill(ctx, req)?;
    let target_backup_id = entry
        .get("backup_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let skill_dir = canonical_skill_dir(&lib)?;
    let current_hash = links::skill_tree_digest(&skill_dir)?.0;
    let pre_manifest = links::skill_tree_manifest(&skill_dir).unwrap_or_default();
    let leaf = leaf_folder_name(&skill_dir)?;

    let pre_backup_id = new_backup_id(ctx);
    let pre_rel = format!("skill-edits/{pre_backup_id}/{leaf}");
    let pre_backup_dir = ctx.backups_dir().join(&pre_rel);
    if let Err(err) = copy_backup(&skill_dir, &pre_backup_dir) {
        let _ = fs::remove_dir_all(ctx.backups_dir().join("skill-edits").join(&pre_backup_id));
        return Err(err);
    }
    let safety_entry = json!({
        "backup_id": pre_backup_id,
        "skill_name": lib.name,
        "folder_name": leaf,
        "backup_rel": pre_rel,
        "time_utc": links::utc_now_iso(),
        "note": format!("Auto-backup before restoring version {target_backup_id}"),
        "snapshot_before": current_hash,
        "snapshot_after": current_hash,
        "files_changed": 0,
    });
    if let Err(err) = append_journal_entry(ctx, safety_entry) {
        let _ = fs::remove_dir_all(ctx.backups_dir().join("skill-edits").join(&pre_backup_id));
        return Err(err);
    }

    let untracked_dir = pre_restore_untracked_dir(ctx, &leaf);
    restore_dir_exact(&skill_dir, &backup_dir, &untracked_dir)?;
    let post_hash = links::skill_tree_digest(&skill_dir)?.0;
    let post_manifest = links::skill_tree_manifest(&skill_dir).unwrap_or_default();
    let files_changed = count_manifest_changes(&pre_manifest, &post_manifest);
    update_journal_entry_after(ctx, &pre_backup_id, &post_hash, files_changed)?;

    Ok(json!({
        "restored": true,
        "backup_id": target_backup_id,
        "pre_restore_backup_id": pre_backup_id,
        "snapshot": post_hash,
        "matrix": matrix(ctx)?,
        "package": read_package_inner(ctx, &lib)?,
    }))
}

// ---------------------------------------------------------------------------
// Import skill from a local folder
// ---------------------------------------------------------------------------

fn rewrite_frontmatter_name(md_text: &str, folder_name: &str) -> String {
    let parts = split_skill_parts(md_text);
    let body = with_trailing_newline(&parts.body);
    if !parts.has_frontmatter {
        return format!("---\nname: {folder_name}\n---\n\n{body}");
    }
    let mut out_lines: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in &parts.fm_lines {
        if frontmatter_key(line) == Some("name") {
            if !replaced {
                out_lines.push(format!("name: {folder_name}"));
                replaced = true;
            }
        } else {
            out_lines.push(line.clone());
        }
    }
    if !replaced {
        out_lines.insert(0, format!("name: {folder_name}"));
    }
    let mut content = String::from("---\n");
    for line in &out_lines {
        content.push_str(line);
        content.push('\n');
    }
    content.push_str("---\n\n");
    content.push_str(&body);
    content
}

/// `POST /api/skills/import` — copy a user-chosen local skill folder into library.
pub fn import_skill(ctx: &HubContext, req: &Value) -> Result<Value, ToolError> {
    let raw_source = req
        .get("source_dir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| ToolError::invalid("missing required string field 'source_dir'"))?;
    let source_path = PathBuf::from(raw_source);
    let is_absolute = source_path.is_absolute();
    let candidate = if is_absolute {
        source_path
    } else {
        ctx.workspace_dir.join(&source_path)
    };
    let canon_source = candidate
        .canonicalize()
        .map_err(|_| ToolError::not_found("source_dir does not exist or is not accessible"))?;
    if !canon_source.is_dir() {
        return Err(ToolError::invalid("source_dir must be a directory"));
    }
    // Relative paths (including `..`) must stay inside launch-time allowed roots;
    // explicit absolute paths are allowed because the user typed them directly.
    if !is_absolute {
        ctx.ensure_allowed(&canon_source)?;
    }
    if !has_skill_md(&canon_source) {
        return Err(ToolError::invalid(
            "source_dir must be the skill folder itself and contain SKILL.md",
        ));
    }
    if let Ok(canon_lib) = ctx.library_dir.canonicalize() {
        if canon_source == canon_lib || canon_source.starts_with(&canon_lib) {
            return Err(ToolError::invalid(
                "source_dir is already inside the library",
            ));
        }
    }

    let explicit_name = match req.get("name") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if text.trim().is_empty() => None,
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if !links::is_kebab_case(trimmed) {
                return Err(ToolError::invalid(
                    "skill 'name' must be kebab-case (lowercase a-z, 0-9, single hyphens)",
                ));
            }
            Some(trimmed.to_string())
        }
        Some(_) => return Err(ToolError::invalid("'name' must be a kebab-case string")),
    };

    let leaf_source = canon_source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let fm_name = fs::read_to_string(canon_source.join("SKILL.md"))
        .ok()
        .and_then(|text| super::parse_frontmatter_info(&text).name)
        .unwrap_or_default();
    let folder_name = if let Some(name) = explicit_name {
        name
    } else if links::is_kebab_case(&leaf_source) {
        leaf_source
    } else if links::is_kebab_case(&fm_name) {
        fm_name
    } else {
        return Err(ToolError::invalid(
            "could not derive a kebab-case folder name; pass a kebab-case 'name'",
        ));
    };

    if !links::is_kebab_case(&folder_name) {
        return Err(ToolError::invalid("folder name must be kebab-case"));
    }
    let dest = ctx.library_dir.join(&folder_name);
    if !dest.starts_with(&ctx.library_dir) {
        return Err(ToolError::sandbox(
            "import destination escapes the library directory",
        ));
    }
    if fs::symlink_metadata(&dest).is_ok()
        || find_library_skill_by_name(ctx, &folder_name).is_some()
    {
        return Err(ToolError::invalid("skill already exists in library"));
    }

    fs::create_dir_all(&ctx.library_dir)
        .map_err(|err| ToolError::io(format!("cannot create library directory: {}", err.kind())))?;
    let stage = ctx.library_dir.join(format!(
        ".organon-stage-import-{}-{}",
        std::process::id(),
        links::random_hex(6)
    ));
    let outcome = (|| -> Result<(), ToolError> {
        links::copy_dir_filtered(&canon_source, &stage)?;
        if !stage.join("LICENSE").is_file() {
            let workspace_license = ctx.workspace_dir.join("LICENSE");
            let license_bytes = fs::read(&workspace_license)
                .ok()
                .filter(|bytes| !bytes.is_empty())
                .unwrap_or_else(|| super::MIT_LICENSE.as_bytes().to_vec());
            atomic_write_bytes(&stage.join("LICENSE"), &license_bytes)?;
        }
        let staged_md_path = stage.join("SKILL.md");
        let md_text = fs::read_to_string(&staged_md_path)
            .map_err(|err| ToolError::io(format!("cannot read staged SKILL.md: {}", err.kind())))?;
        let rewritten = rewrite_frontmatter_name(&md_text, &folder_name);
        atomic_write_bytes(&staged_md_path, rewritten.as_bytes())?;
        fs::rename(&stage, &dest).map_err(|err| {
            ToolError::io(format!("cannot finalize imported skill: {}", err.kind()))
        })?;
        Ok(())
    })();
    if let Err(err) = outcome {
        let _ = fs::remove_dir_all(&stage);
        return Err(err);
    }

    Ok(json!({
        "imported": true,
        "name": folder_name,
        "matrix": matrix(ctx)?,
        "package": read_package(ctx, &json!({"name": folder_name}))?,
    }))
}
