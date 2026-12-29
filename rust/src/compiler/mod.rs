//! Skill Compiler: cross-environment capability analysis, degradation reports, exporters and git publish.

pub mod compat;
pub mod exporters;
pub mod github;
pub mod zip_store;

use crate::hub_types::HubContext;
use crate::ToolError;
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Default byte cap for `get_skill_content` (`max_bytes == 0`).
pub const DEFAULT_SKILL_CONTENT_BYTES: usize = 65_536;
/// Upper bound for `get_skill_content` regardless of the requested cap.
pub const MAX_SKILL_CONTENT_BYTES: usize = 262_144;
/// Heuristic token estimate basis shared by search and compatibility reports.
pub const EST_TOKENS_BASIS: &str = "SKILL.md bytes / 4 (rough heuristic)";
/// Fixed disclaimer for static compatibility output.
pub const COMPAT_NOTE: &str = "Static capability analysis — does not measure model performance.";
/// Largest skill tree (bytes) accepted by the exporter.
const MAX_SKILL_TREE_BYTES: u64 = 256 * 1024 * 1024;

/// Rough token estimate: SKILL.md bytes divided by four, rounded up.
pub(crate) fn est_tokens_from_bytes(bytes: usize) -> usize {
    bytes.div_ceil(4)
}

/// A skill directory discovered inside `library_dir`.
#[derive(Debug, Clone)]
pub(crate) struct LibrarySkill {
    /// Directory name on disk.
    pub dir_name: String,
    /// Canonical skill name: frontmatter `name` when it is valid kebab-case, otherwise `dir_name`.
    pub name: String,
    pub description: String,
    pub dir: PathBuf,
    pub skill_md: String,
    pub skill_md_bytes: Vec<u8>,
}

impl LibrarySkill {
    pub(crate) fn est_tokens(&self) -> usize {
        est_tokens_from_bytes(self.skill_md_bytes.len())
    }
}

/// Minimal frontmatter fields relevant to the compiler.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FrontmatterFields {
    pub name: Option<String>,
    pub description: Option<String>,
}

fn unquote_scalar(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 {
        let bytes = trimmed.as_bytes();
        let first = bytes[0];
        let last = bytes[trimmed.len() - 1];
        if first == b'"' && last == b'"' {
            let inner = &trimmed[1..trimmed.len() - 1];
            let mut out = String::with_capacity(inner.len());
            let mut chars = inner.chars();
            while let Some(ch) = chars.next() {
                if ch == '\\' {
                    match chars.next() {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some('"') => out.push('"'),
                        Some('\\') => out.push('\\'),
                        Some(other) => {
                            out.push('\\');
                            out.push(other);
                        }
                        None => out.push('\\'),
                    }
                } else {
                    out.push(ch);
                }
            }
            return out;
        }
        if first == b'\'' && last == b'\'' {
            let inner = &trimmed[1..trimmed.len() - 1];
            return inner.replace("''", "'");
        }
    }
    trimmed.to_string()
}

/// Split `text` into `(frontmatter_text, body)` when it starts with a closed `---` block.
pub(crate) fn split_frontmatter(text: &str) -> Option<(String, &str)> {
    let bytes = text.as_bytes();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut start = 0usize;
    while start < bytes.len() {
        match text[start..].find('\n') {
            Some(relative) => {
                let newline = start + relative;
                let mut end = newline;
                if end > start && bytes[end - 1] == b'\r' {
                    end -= 1;
                }
                spans.push((start, end));
                start = newline + 1;
            }
            None => {
                spans.push((start, bytes.len()));
                break;
            }
        }
    }
    let first = spans.first()?;
    if &text[first.0..first.1] != "---" {
        return None;
    }
    let close_index = spans
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, (line_start, line_end))| &text[*line_start..*line_end] == "---")
        .map(|(index, _)| index)?;
    let frontmatter_text = text[spans[1].0..spans[close_index].0].to_string();
    let body_start = if close_index + 1 < spans.len() {
        spans[close_index + 1].0
    } else {
        text.len()
    };
    Some((frontmatter_text, &text[body_start..]))
}

/// Parse top-level `key: value` lines of the frontmatter block.
pub(crate) fn parse_frontmatter_fields(text: &str) -> Option<FrontmatterFields> {
    let (frontmatter, _) = split_frontmatter(text)?;
    let mut fields = FrontmatterFields::default();
    for raw_line in frontmatter.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let first = line.chars().next().unwrap_or(' ');
        if matches!(first, ' ' | '\t' | '#') {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = unquote_scalar(value);
        match key {
            "name" if fields.name.is_none() => fields.name = Some(value),
            "description" if fields.description.is_none() => fields.description = Some(value),
            _ => {}
        }
    }
    Some(fields)
}

/// Markdown body with a leading frontmatter block removed.
pub(crate) fn body_text(text: &str) -> String {
    match split_frontmatter(text) {
        Some((_, body)) => body.trim_start_matches(['\r', '\n']).to_string(),
        None => text.to_string(),
    }
}

/// Kebab-case rule: lowercase ASCII letters, digits and single inner hyphens.
pub(crate) fn is_kebab_case(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || name.contains("--") {
        return false;
    }
    let alphanumeric = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    if !alphanumeric(bytes[0]) || !alphanumeric(bytes[bytes.len() - 1]) {
        return false;
    }
    bytes.iter().all(|&byte| alphanumeric(byte) || byte == b'-')
}

/// Canonicalize the library directory, rejecting missing or non-directory paths.
pub(crate) fn canonical_library_dir(library_dir: &Path) -> Result<PathBuf, ToolError> {
    let canonical = fs::canonicalize(library_dir).map_err(|_| {
        ToolError::not_found("library directory does not exist or is not accessible")
    })?;
    let metadata = fs::metadata(&canonical).map_err(|_| {
        ToolError::not_found("library directory does not exist or is not accessible")
    })?;
    if !metadata.is_dir() {
        return Err(ToolError::not_found("library path is not a directory"));
    }
    Ok(canonical)
}

fn scan_skills_in(directory: &Path) -> Result<Vec<LibrarySkill>, ToolError> {
    let entries = fs::read_dir(directory)
        .map_err(|_| ToolError::not_found("library directory is not readable"))?;
    let mut skills: Vec<LibrarySkill> = Vec::new();
    for entry in entries.flatten() {
        let dir_name = entry.file_name().to_string_lossy().into_owned();
        if dir_name.starts_with('.') {
            continue;
        }
        let dir = entry.path();
        let Ok(dir_meta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if !dir_meta.is_dir() || dir_meta.file_type().is_symlink() {
            continue;
        }
        let skill_md_path = dir.join("SKILL.md");
        let Ok(card_meta) = fs::symlink_metadata(&skill_md_path) else {
            continue;
        };
        if !card_meta.file_type().is_file() || card_meta.file_type().is_symlink() {
            continue;
        }
        let Ok(skill_md_bytes) = fs::read(&skill_md_path) else {
            continue;
        };
        let skill_md = String::from_utf8_lossy(&skill_md_bytes).into_owned();
        let fields = parse_frontmatter_fields(&skill_md).unwrap_or_default();
        let frontmatter_name = fields
            .name
            .as_deref()
            .map(str::trim)
            .filter(|candidate| is_kebab_case(candidate))
            .map(str::to_string);
        let name = frontmatter_name.unwrap_or_else(|| dir_name.clone());
        let description = fields
            .description
            .map(|value| value.trim().to_string())
            .unwrap_or_default();
        skills.push(LibrarySkill {
            dir_name,
            name,
            description,
            dir,
            skill_md,
            skill_md_bytes,
        });
    }
    skills.sort_by(|left, right| {
        left.name
            .as_bytes()
            .cmp(right.name.as_bytes())
            .then_with(|| left.dir_name.as_bytes().cmp(right.dir_name.as_bytes()))
    });
    Ok(skills)
}

/// Scan the library directory for skill folders. When no skill lives directly
/// in `library_dir` but a conventional `examples/` subfolder holds skills, that
/// subfolder is used so a repository root works as an MCP library root.
pub(crate) fn library_skills(ctx: &HubContext) -> Result<Vec<LibrarySkill>, ToolError> {
    let canonical = canonical_library_dir(&ctx.library_dir)?;
    let mut skills = scan_skills_in(&canonical)?;
    if skills.is_empty() {
        let examples = canonical.join("examples");
        if examples.is_dir() {
            skills = scan_skills_in(&examples)?;
        }
    }
    Ok(skills)
}

/// Find a library skill by directory name first, then by canonical skill name.
pub(crate) fn find_skill<'a>(
    skills: &'a [LibrarySkill],
    requested: &str,
) -> Option<&'a LibrarySkill> {
    skills
        .iter()
        .find(|skill| skill.dir_name == requested)
        .or_else(|| skills.iter().find(|skill| skill.name == requested))
}

fn collection_skills(ctx: &HubContext, name: &str) -> Result<Vec<String>, ToolError> {
    let path = ctx.collections_file();
    if !path.is_file() {
        return Err(ToolError::not_found(format!(
            "collection not found: {name}"
        )));
    }
    let text = fs::read_to_string(&path)
        .map_err(|e| ToolError::io(format!("cannot read collections file: {e}")))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|_| ToolError::invalid("collections file is not valid JSON"))?;
    let entries = value
        .get("collections")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default();
    let lowered = name.to_lowercase();
    let collection = entries
        .iter()
        .find(|entry| entry.get("name").and_then(Value::as_str) == Some(name))
        .or_else(|| {
            entries.iter().find(|entry| {
                entry
                    .get("name")
                    .and_then(Value::as_str)
                    .map(|candidate| candidate.to_lowercase() == lowered)
                    .unwrap_or(false)
            })
        })
        .ok_or_else(|| ToolError::not_found(format!("collection not found: {name}")))?;
    let mut names: Vec<String> = Vec::new();
    if let Some(array) = collection.get("skills").and_then(Value::as_array) {
        for item in array {
            if let Some(skill) = item.as_str() {
                let skill = skill.trim();
                if !skill.is_empty() && !names.iter().any(|existing| existing == skill) {
                    names.push(skill.to_string());
                }
            }
        }
    }
    Ok(names)
}

/// Resolve a `skills` array or a `collection` name from a request body.
pub(crate) fn resolve_skill_names(
    ctx: &HubContext,
    body: &Value,
) -> Result<Vec<String>, ToolError> {
    let object = body
        .as_object()
        .ok_or_else(|| ToolError::invalid("request body must be a JSON object"))?;
    if let Some(value) = object.get("skills") {
        if !value.is_null() {
            let array = value
                .as_array()
                .ok_or_else(|| ToolError::invalid("skills must be an array of skill names"))?;
            let mut names: Vec<String> = Vec::new();
            for item in array {
                let name = item
                    .as_str()
                    .ok_or_else(|| ToolError::invalid("skills must contain only strings"))?
                    .trim();
                if name.is_empty() {
                    return Err(ToolError::invalid("skill names must not be empty"));
                }
                if !names.iter().any(|existing| existing == name) {
                    names.push(name.to_string());
                }
            }
            if names.is_empty() {
                return Err(ToolError::invalid("skills must not be empty"));
            }
            return Ok(names);
        }
    }
    if let Some(collection) = object.get("collection") {
        let collection = collection
            .as_str()
            .ok_or_else(|| ToolError::invalid("collection must be a string"))?
            .trim();
        if collection.is_empty() {
            return Err(ToolError::invalid("collection must not be empty"));
        }
        let names = collection_skills(ctx, collection)?;
        if names.is_empty() {
            return Err(ToolError::invalid(format!(
                "collection '{collection}' has no skills"
            )));
        }
        return Ok(names);
    }
    Err(ToolError::invalid(
        "provide skills (array) or collection (name)",
    ))
}

/// True for names that must never be packed, hashed or indexed.
pub(crate) fn is_ignored_file_name(name: &str) -> bool {
    if name.is_empty() || name.starts_with('.') || name == "__pycache__" {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".pyc") || lower.ends_with(".pyo")
}

pub(crate) fn relative_posix(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn walk_skill_files(
    base: &Path,
    directory: &Path,
    files: &mut Vec<(String, PathBuf)>,
    total: &mut u64,
) -> Result<(), ToolError> {
    let entries = fs::read_dir(directory)
        .map_err(|e| ToolError::io(format!("cannot read skill directory: {e}")))?;
    for entry in entries {
        let entry =
            entry.map_err(|e| ToolError::io(format!("cannot read skill directory: {e}")))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_ignored_file_name(&name) {
            continue;
        }
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|e| ToolError::io(format!("cannot inspect skill entry: {e}")))?;
        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            walk_skill_files(base, &path, files, total)?;
        } else if file_type.is_file() {
            *total = total.saturating_add(metadata.len());
            if *total > MAX_SKILL_TREE_BYTES {
                return Err(ToolError::limit(
                    "skill directory exceeds the 256 MiB export limit",
                ));
            }
            files.push((relative_posix(base, &path), path));
        }
    }
    Ok(())
}

/// Collect regular files inside a skill directory as sorted `(relative_posix, path)`.
pub(crate) fn collect_skill_files(skill_dir: &Path) -> Result<Vec<(String, PathBuf)>, ToolError> {
    let mut files = Vec::new();
    let mut total = 0u64;
    walk_skill_files(skill_dir, skill_dir, &mut files, &mut total)?;
    files.sort_by(|left, right| left.0.as_bytes().cmp(right.0.as_bytes()));
    Ok(files)
}

/// Read at most 1 MiB from a file as lossy UTF-8 for static script scans.
pub(crate) fn read_text_prefix(path: &Path, max_bytes: u64) -> String {
    let Ok(file) = fs::File::open(path) else {
        return String::new();
    };
    let mut buffer = Vec::new();
    let _ = file.take(max_bytes).read_to_end(&mut buffer);
    String::from_utf8_lossy(&buffer).into_owned()
}

fn validate_skill_name_token(name: &str) -> Result<(), ToolError> {
    if name == "."
        || name.contains("..")
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
        || name.contains(':')
    {
        return Err(ToolError::sandbox(
            "skill name must be a plain library skill name",
        ));
    }
    if name.starts_with('.') {
        return Err(ToolError::sandbox(
            "hidden entries are not addressable skill names",
        ));
    }
    Ok(())
}

/// Cross-environment compatibility + degradation preview for selected skills (no writes).
pub fn compat_report(ctx: &HubContext, skills: &[String]) -> Result<Value, ToolError> {
    if skills.is_empty() {
        return Err(ToolError::invalid("skills must not be empty"));
    }
    let library = library_skills(ctx)?;
    let mut seen: Vec<&LibrarySkill> = Vec::new();
    for requested in skills {
        let requested = requested.trim();
        if requested.is_empty() {
            return Err(ToolError::invalid("skill names must not be empty"));
        }
        let skill = find_skill(&library, requested).ok_or_else(|| {
            ToolError::not_found(format!("skill not found in library: {requested}"))
        })?;
        if !seen
            .iter()
            .any(|existing| existing.dir_name == skill.dir_name)
        {
            seen.push(skill);
        }
    }
    let mut analyses = Vec::with_capacity(seen.len());
    for skill in &seen {
        analyses.push(compat::analyze_skill(skill)?);
    }
    compat::report_from_analyses(&analyses)
}

/// Export artifacts (`skill_zip`, `plugin_zip`, `marketplace`, `markdown`) to `req["out_dir"]` (or default under workspace `.organon/exports`).
pub fn export(ctx: &HubContext, req: &Value) -> Result<Value, ToolError> {
    exporters::export(ctx, req)
}

/// Export marketplace/plugin tree into a local git repository directory, optionally commit and optionally push.
pub fn publish_git(ctx: &HubContext, req: &Value) -> Result<Value, ToolError> {
    github::publish_git(ctx, req)
}

/// Search library skills by query over name/description/body (MCP `search_skills` and UI search).
pub fn search_skills(ctx: &HubContext, query: &str, limit: usize) -> Result<Value, ToolError> {
    let limit = if limit == 0 { 10 } else { limit.clamp(1, 50) };
    let skills = library_skills(ctx)?;
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let mut scored: Vec<(usize, LibrarySkill)> = Vec::new();
    for skill in skills {
        let score = if words.is_empty() {
            0
        } else {
            let name_lower = skill.name.to_lowercase();
            let dir_lower = skill.dir_name.to_lowercase();
            let description_lower = skill.description.to_lowercase();
            let body_lower = skill.skill_md.to_lowercase();
            let mut total = 0usize;
            for word in &words {
                if name_lower.contains(word.as_str()) || dir_lower.contains(word.as_str()) {
                    total += 3;
                }
                if description_lower.contains(word.as_str()) {
                    total += 2;
                }
                if body_lower.contains(word.as_str()) {
                    total += 1;
                }
            }
            total
        };
        if words.is_empty() || score > 0 {
            scored.push((score, skill));
        }
    }
    scored.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| left.1.name.as_bytes().cmp(right.1.name.as_bytes()))
            .then_with(|| left.1.dir_name.as_bytes().cmp(right.1.dir_name.as_bytes()))
    });
    scored.truncate(limit);
    let results: Vec<Value> = scored
        .iter()
        .map(|(score, skill)| {
            json!({
                "name": skill.name,
                "description": skill.description,
                "est_tokens": skill.est_tokens(),
                "score": score,
            })
        })
        .collect();
    let count = results.len();
    Ok(json!({
        "query": query,
        "results": results,
        "count": count,
    }))
}

/// Fetch SKILL.md content and reference list for one skill by name (MCP `get_skill`).
pub fn get_skill_content(
    ctx: &HubContext,
    name: &str,
    max_bytes: usize,
) -> Result<Value, ToolError> {
    let requested = name.trim();
    if requested.is_empty() {
        return Err(ToolError::invalid("skill name must not be empty"));
    }
    validate_skill_name_token(requested)?;
    let library_canon = canonical_library_dir(&ctx.library_dir)?;
    let skills = library_skills(ctx)?;
    let skill = find_skill(&skills, requested)
        .ok_or_else(|| ToolError::not_found(format!("skill not found in library: {requested}")))?;
    let canonical_dir = fs::canonicalize(&skill.dir)
        .map_err(|_| ToolError::not_found(format!("skill not found in library: {requested}")))?;
    if !canonical_dir.starts_with(&library_canon) {
        return Err(ToolError::sandbox(
            "skill directory escapes the library root",
        ));
    }
    let cap = if max_bytes == 0 {
        DEFAULT_SKILL_CONTENT_BYTES
    } else {
        max_bytes.min(MAX_SKILL_CONTENT_BYTES)
    };
    let bytes = &skill.skill_md_bytes;
    let full_bytes = bytes.len();
    let mut cut = cap.min(full_bytes);
    while cut > 0 && cut < full_bytes && (bytes[cut] & 0xC0) == 0x80 {
        cut -= 1;
    }
    let content = String::from_utf8_lossy(&bytes[..cut]).into_owned();
    let references: Vec<String> = collect_skill_files(&canonical_dir)?
        .into_iter()
        .map(|(relative, _)| relative)
        .filter(|relative| relative.starts_with("references/"))
        .collect();
    Ok(json!({
        "name": skill.name,
        "description": skill.description,
        "content": content,
        "bytes": full_bytes,
        "returned_bytes": cut,
        "truncated": cut < full_bytes,
        "references": references,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_helpers_strip_block_and_parse_fields() {
        let text = "---\r\nname: demo-skill\r\ndescription: \"Quoted: value\"\r\n---\r\n\r\n# Title\r\nBody\r\n";
        let (frontmatter, body) = split_frontmatter(text).unwrap();
        assert!(frontmatter.contains("name: demo-skill"));
        assert_eq!(body, "\r\n# Title\r\nBody\r\n");
        let fields = parse_frontmatter_fields(text).unwrap();
        assert_eq!(fields.name.as_deref(), Some("demo-skill"));
        assert_eq!(fields.description.as_deref(), Some("Quoted: value"));
        assert_eq!(body_text(text), "# Title\r\nBody\r\n");
        assert!(split_frontmatter("# no frontmatter").is_none());
        assert!(is_kebab_case("good-name-2"));
        assert!(!is_kebab_case("Bad_Name"));
        assert!(!is_kebab_case("-leading"));
    }
}
