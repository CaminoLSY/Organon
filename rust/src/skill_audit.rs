//! Mechanical, stdlib-only audit of a published agent skill directory.
//!
//! The audit is intentionally strict and predictable:
//!
//! * `SKILL.md` exists, is a regular file and starts with a `---` frontmatter
//!   block closed by a line `---`.
//! * Frontmatter `name` is non-empty kebab-case (`a-z`, `0-9`, single
//!   hyphens, alphanumeric ends) and equals the skill directory name.
//! * Frontmatter `description` is present and non-empty (quotes stripped).
//! * `LICENSE` is a regular file at the skill root.
//! * Top-level entries are restricted to `SKILL.md`, `LICENSE`, `references/`,
//!   `scripts/` and `assets/`. `evals/` is reported with the distinct
//!   `publish_boundary_evals` finding; anything else is `unexpected_entry`.
//! * Inline Markdown links in `SKILL.md` outside fenced code blocks are
//!   checked: external schemes and pure `#anchors` are ignored, local targets
//!   must resolve (after percent-decoding and fragment stripping) to an
//!   existing path inside the canonical skill directory.
//!
//! The result also carries `skill_tree_sha256`, a content-addressed digest of
//! the directory: SHA-256 over sorted lines `"{file_sha256}  {relative_posix_path}\n"`
//! for every regular file. No absolute paths appear in the result.

use crate::receipt::{finish, sha256_file_hex, Sha256Stream};
use crate::table_probe::{canonical_root, resolve_dir_in_canonical_root};
use crate::ToolError;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

const ALLOWED_DIRS: [&str; 3] = ["references", "scripts", "assets"];
const MAX_TREE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Finding {
    code: &'static str,
    line: Option<usize>,
    detail: String,
}

impl Finding {
    fn new(code: &'static str, line: Option<usize>, detail: impl Into<String>) -> Self {
        Self {
            code,
            line,
            detail: detail.into(),
        }
    }
}

#[derive(Debug, Default)]
struct Checks {
    skill_md_present: bool,
    frontmatter_present: bool,
    name_format_valid: bool,
    name_matches_directory: bool,
    description_present: bool,
    license_present: bool,
    top_level_entries_allowed: bool,
    links_resolved: bool,
    no_symlink_entries: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FrontmatterError {
    Missing,
    Unterminated,
}

#[derive(Debug, Default)]
struct Frontmatter {
    entries: Vec<(String, String, usize)>,
}

impl Frontmatter {
    fn get(&self, key: &str) -> Option<(&str, usize)> {
        self.entries
            .iter()
            .find(|(entry_key, _, _)| entry_key == key)
            .map(|(_, value, line)| (value.as_str(), *line))
    }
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

/// Minimal frontmatter parser: only top-level `key: value` lines are read;
/// indented continuation lines and `#` comment lines are ignored.
fn parse_frontmatter(text: &str) -> Result<Frontmatter, FrontmatterError> {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let first = lines.first().ok_or(FrontmatterError::Missing)?;
    if *first != "---" {
        return Err(FrontmatterError::Missing);
    }
    let end = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| **line == "---")
        .map(|(index, _)| index)
        .ok_or(FrontmatterError::Unterminated)?;
    let mut entries = Vec::new();
    for (index, line) in lines.iter().enumerate().take(end).skip(1) {
        if line.is_empty() {
            continue;
        }
        let first_char = line.chars().next().unwrap_or(' ');
        if matches!(first_char, ' ' | '\t' | '#') {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        entries.push((key.to_string(), unquote_scalar(value), index + 1));
    }
    Ok(Frontmatter { entries })
}

/// Kebab-case rule: non-empty, ASCII lowercase letters, digits and single
/// hyphens only; starts and ends with a lowercase letter or digit; no `--`.
fn is_kebab_case(name: &str) -> bool {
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

fn fence_marker(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|ch| *ch == first).count();
    if count >= 3 {
        Some((first, count))
    } else {
        None
    }
}

/// Replace inline code spans (matching backtick runs) with spaces so code
/// samples are never mistaken for links.
fn mask_inline_code(chars: &[char]) -> Vec<char> {
    let mut out = chars.to_vec();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '`' {
            let mut run_end = index;
            while run_end < chars.len() && chars[run_end] == '`' {
                run_end += 1;
            }
            let run = run_end - index;
            let mut cursor = run_end;
            let mut closing = None;
            while cursor < chars.len() {
                if chars[cursor] == '`' {
                    let mut end = cursor;
                    while end < chars.len() && chars[end] == '`' {
                        end += 1;
                    }
                    if end - cursor == run {
                        closing = Some(end);
                        break;
                    }
                    cursor = end;
                } else {
                    cursor += 1;
                }
            }
            match closing {
                Some(end) => {
                    for slot in out.iter_mut().take(end).skip(index) {
                        *slot = ' ';
                    }
                    index = end;
                }
                None => index = run_end,
            }
        } else {
            index += 1;
        }
    }
    out
}

fn destination(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('<') {
        if let Some(end) = rest.find('>') {
            return rest[..end].to_string();
        }
    }
    trimmed.split_whitespace().next().unwrap_or("").to_string()
}

/// Return raw destinations of inline Markdown links/images on one line.
fn scan_line_links(chars: &[char]) -> Vec<String> {
    let masked = mask_inline_code(chars);
    let mut targets = Vec::new();
    let mut index = 0usize;
    while index + 1 < masked.len() {
        if masked[index] == ']' && masked[index + 1] == '(' {
            // A link needs an opening '[' before `](` on the same line.
            let mut cursor = index;
            let mut has_label = false;
            while cursor > 0 {
                cursor -= 1;
                if masked[cursor] == '[' && (cursor == 0 || masked[cursor - 1] != '\\') {
                    has_label = true;
                    break;
                }
            }
            if !has_label {
                index += 2;
                continue;
            }
            let mut depth = 1usize;
            let mut cursor = index + 2;
            while cursor < masked.len() {
                match masked[cursor] {
                    '\\' => {
                        cursor += 2;
                        continue;
                    }
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    break;
                }
                cursor += 1;
            }
            if depth != 0 {
                index += 2;
                continue;
            }
            let raw: String = masked[index + 2..cursor].iter().collect();
            let target = destination(&raw);
            if !target.is_empty() {
                targets.push(target);
            }
            index = cursor + 1;
        } else {
            index += 1;
        }
    }
    targets
}

fn extract_links(text: &str) -> Vec<(usize, String)> {
    let mut links = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for (index, raw_line) in text.split('\n').enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some((marker, count)) = fence_marker(line) {
            match fence {
                None => {
                    fence = Some((marker, count));
                }
                Some((open_marker, open_count)) if marker == open_marker && count >= open_count => {
                    fence = None;
                }
                Some(_) => {}
            }
            continue;
        }
        if fence.is_some() {
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        for target in scan_line_links(&chars) {
            links.push((index + 1, target));
        }
    }
    links
}

fn percent_decode(text: &str) -> String {
    fn hex_value(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                out.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_windows_drive_path(target: &str) -> bool {
    let bytes = target.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'/' || bytes[2] == b'\\')
}

fn has_url_scheme(target: &str) -> bool {
    let bytes = target.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    for &byte in &bytes[1..] {
        if byte == b':' {
            return true;
        }
        if !(byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'-' || byte == b'.') {
            return false;
        }
    }
    false
}

fn check_links(text: &str, canonical_dir: &Path, findings: &mut Vec<Finding>) {
    for (line, raw_target) in extract_links(text) {
        let target = raw_target.trim();
        if target.is_empty() || target.starts_with('#') || target.starts_with("//") {
            continue;
        }
        if is_windows_drive_path(target) {
            findings.push(Finding::new(
                "link_escapes",
                Some(line),
                "link uses an absolute drive path",
            ));
            continue;
        }
        if has_url_scheme(target) {
            // http:, https:, mailto: and other external schemes are not local links.
            continue;
        }
        if target.contains('\\') {
            findings.push(Finding::new(
                "link_not_portable",
                Some(line),
                format!("link target contains backslashes: {target}"),
            ));
            continue;
        }
        let path_part = target.split('#').next().unwrap_or("");
        if path_part.is_empty() {
            continue;
        }
        let decoded = percent_decode(path_part);
        if decoded.starts_with('/') {
            findings.push(Finding::new(
                "link_escapes",
                Some(line),
                "absolute link target is not portable and must be relative to the skill directory",
            ));
            continue;
        }
        match fs::canonicalize(canonical_dir.join(&decoded)) {
            Ok(resolved) => {
                if !resolved.starts_with(canonical_dir) {
                    findings.push(Finding::new(
                        "link_escapes",
                        Some(line),
                        format!("link resolves outside the skill directory: {target}"),
                    ));
                }
            }
            Err(_) => findings.push(Finding::new(
                "broken_link",
                Some(line),
                format!("link target does not exist: {target}"),
            )),
        }
    }
}

fn relative_posix(base: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(base).unwrap_or(path);
    relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn walk_tree(
    directory: &Path,
    base: &Path,
    files: &mut Vec<(String, PathBuf)>,
    symlinks: &mut Vec<String>,
    specials: &mut Vec<String>,
    total_bytes: &mut u64,
) -> Result<(), ToolError> {
    let entries = fs::read_dir(directory)
        .map_err(|err| ToolError::io(format!("unable to read skill directory: {err}")))?;
    for entry in entries {
        let entry = entry
            .map_err(|err| ToolError::io(format!("unable to read skill directory entry: {err}")))?;
        let path = entry.path();
        let relative = relative_posix(base, &path);
        let metadata = fs::symlink_metadata(&path)
            .map_err(|err| ToolError::io(format!("unable to inspect skill entry: {err}")))?;
        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            symlinks.push(relative);
        } else if file_type.is_dir() {
            walk_tree(&path, base, files, symlinks, specials, total_bytes)?;
        } else if file_type.is_file() {
            *total_bytes = total_bytes.saturating_add(metadata.len());
            if *total_bytes > MAX_TREE_BYTES {
                return Err(ToolError::limit(format!(
                    "skill directory exceeds the {MAX_TREE_BYTES}-byte audit limit"
                )));
            }
            files.push((relative, path));
        } else {
            specials.push(relative);
        }
    }
    Ok(())
}

struct TreeScan {
    digest: String,
    symlinks: Vec<String>,
    specials: Vec<String>,
}

/// Content-addressed digest of a skill tree (sorted relative POSIX paths).
fn scan_tree(canonical_dir: &Path, hash_files: bool) -> Result<TreeScan, ToolError> {
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    let mut symlinks: Vec<String> = Vec::new();
    let mut specials: Vec<String> = Vec::new();
    let mut total_bytes: u64 = 0;
    walk_tree(
        canonical_dir,
        canonical_dir,
        &mut files,
        &mut symlinks,
        &mut specials,
        &mut total_bytes,
    )?;
    files.sort_by(|left, right| left.0.cmp(&right.0));
    let digest = if hash_files {
        let mut stream = Sha256Stream::new();
        for (relative, path) in &files {
            let digest = sha256_file_hex(path)?;
            stream.update(format!("{digest}  {relative}\n").as_bytes());
        }
        stream.finalize_hex()
    } else {
        String::new()
    };
    Ok(TreeScan {
        digest,
        symlinks,
        specials,
    })
}

/// Audit one skill directory inside the sandbox `root` and wrap the result in
/// the standard receipt envelope.
pub fn audit_with_receipt(root: &Path, skill_dir: &str) -> Result<Value, ToolError> {
    audit_inner(root, skill_dir, true)
}

/// Run the exact same audit checks without hashing files for a receipt, for
/// callers (`hub::audit_object`) that only consume `findings`.
pub(crate) fn audit_findings_only(root: &Path, skill_dir: &str) -> Result<Value, ToolError> {
    audit_inner(root, skill_dir, false)
}

fn audit_inner(root: &Path, skill_dir: &str, with_receipt: bool) -> Result<Value, ToolError> {
    let canonical_root = canonical_root(root)?;
    let canonical_dir = resolve_dir_in_canonical_root(&canonical_root, Path::new(skill_dir))?;
    let dir_name = canonical_dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();

    let scan = scan_tree(&canonical_dir, with_receipt)?;
    let mut findings: Vec<Finding> = Vec::new();
    let mut checks = Checks {
        links_resolved: true,
        ..Checks::default()
    };
    for relative in &scan.symlinks {
        findings.push(Finding::new(
            "symlink_entry",
            None,
            format!("symbolic link inside the skill directory is not followed: {relative}"),
        ));
    }
    for relative in &scan.specials {
        findings.push(Finding::new(
            "unexpected_entry",
            None,
            format!("special filesystem entry is not allowed: {relative}"),
        ));
    }
    checks.no_symlink_entries = scan.symlinks.is_empty();

    let mut entries: Vec<(String, fs::FileType)> = Vec::new();
    let directory_iter = fs::read_dir(&canonical_dir)
        .map_err(|err| ToolError::io(format!("unable to read skill directory: {err}")))?;
    for entry in directory_iter {
        let entry = entry
            .map_err(|err| ToolError::io(format!("unable to read skill directory entry: {err}")))?;
        let file_type = entry
            .file_type()
            .map_err(|err| ToolError::io(format!("unable to inspect skill entry: {err}")))?;
        entries.push((entry.file_name().to_string_lossy().into_owned(), file_type));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));

    let mut allowed_ok = true;
    for (name, file_type) in &entries {
        let is_symlink = file_type.is_symlink();
        match name.as_str() {
            "SKILL.md" | "LICENSE" => {
                if !is_symlink && file_type.is_file() {
                    if name == "SKILL.md" {
                        checks.skill_md_present = true;
                    } else {
                        checks.license_present = true;
                    }
                } else {
                    allowed_ok = false;
                    if !is_symlink {
                        findings.push(Finding::new(
                            "unexpected_entry",
                            None,
                            format!("{name} must be a regular file"),
                        ));
                    }
                }
            }
            "references" | "scripts" | "assets" => {
                if !ALLOWED_DIRS.contains(&name.as_str()) || is_symlink || !file_type.is_dir() {
                    allowed_ok = false;
                    if !is_symlink {
                        findings.push(Finding::new(
                            "unexpected_entry",
                            None,
                            format!("{name} must be a directory"),
                        ));
                    }
                }
            }
            "evals" => {
                allowed_ok = false;
                findings.push(Finding::new(
                    "publish_boundary_evals",
                    None,
                    "evals/ is outside the publish boundary: remove it before publishing a skill",
                ));
            }
            other => {
                allowed_ok = false;
                let hint = if other == "__pycache__" {
                    " (bytecode cache is not publishable)"
                } else {
                    ""
                };
                findings.push(Finding::new(
                    "unexpected_entry",
                    None,
                    format!(
                        "top-level entry is not in the allowed set (SKILL.md, LICENSE, references/, scripts/, assets/): {other}{hint}"
                    ),
                ));
            }
        }
    }
    checks.top_level_entries_allowed = allowed_ok;

    if !checks.skill_md_present {
        findings.push(Finding::new(
            "skill_md_missing",
            None,
            "SKILL.md is required at the skill root",
        ));
    } else {
        let skill_md_path = canonical_dir.join("SKILL.md");
        match fs::read(&skill_md_path) {
            Err(err) => findings.push(Finding::new(
                "skill_md_unreadable",
                None,
                format!("unable to read SKILL.md: {err}"),
            )),
            Ok(bytes) => match String::from_utf8(bytes) {
                Err(_) => findings.push(Finding::new(
                    "invalid_utf8",
                    None,
                    "SKILL.md is not valid UTF-8",
                )),
                Ok(text) => {
                    let before = findings.len();
                    check_links(&text, &canonical_dir, &mut findings);
                    checks.links_resolved = !findings[before..].iter().any(|finding| {
                        matches!(
                            finding.code,
                            "broken_link" | "link_escapes" | "link_not_portable"
                        )
                    });

                    match parse_frontmatter(&text) {
                        Err(FrontmatterError::Missing) => findings.push(Finding::new(
                            "frontmatter_missing",
                            Some(1),
                            "SKILL.md must start with a '---' frontmatter block",
                        )),
                        Err(FrontmatterError::Unterminated) => findings.push(Finding::new(
                            "frontmatter_unterminated",
                            None,
                            "frontmatter opened with '---' has no closing '---' line",
                        )),
                        Ok(frontmatter) => {
                            checks.frontmatter_present = true;
                            match frontmatter.get("name") {
                                None => findings.push(Finding::new(
                                    "name_missing",
                                    None,
                                    "frontmatter must define name",
                                )),
                                Some((raw_name, line)) => {
                                    let name = raw_name.trim();
                                    if name.is_empty() {
                                        findings.push(Finding::new(
                                            "name_missing",
                                            Some(line),
                                            "frontmatter name must not be empty",
                                        ));
                                    } else {
                                        let format_ok = is_kebab_case(name);
                                        let matches = name == dir_name;
                                        checks.name_format_valid = format_ok;
                                        checks.name_matches_directory = matches;
                                        if !format_ok {
                                            findings.push(Finding::new(
                                                "invalid_name",
                                                Some(line),
                                                format!("name must be kebab-case (lowercase a-z, 0-9, single hyphens, alphanumeric ends): {name}"),
                                            ));
                                        }
                                        if !matches {
                                            findings.push(Finding::new(
                                                "name_mismatch",
                                                Some(line),
                                                format!("frontmatter name '{name}' does not match directory '{dir_name}'"),
                                            ));
                                        }
                                    }
                                }
                            }
                            match frontmatter.get("description") {
                                Some((value, _line)) if !value.trim().is_empty() => {
                                    checks.description_present = true;
                                }
                                Some((_, line)) => findings.push(Finding::new(
                                    "description_missing",
                                    Some(line),
                                    "frontmatter description must not be empty",
                                )),
                                None => findings.push(Finding::new(
                                    "description_missing",
                                    None,
                                    "frontmatter must define description",
                                )),
                            }
                        }
                    }
                }
            },
        }
    }
    if !checks.license_present {
        findings.push(Finding::new(
            "license_missing",
            None,
            "LICENSE file is required at the skill root",
        ));
    }

    findings.sort_by(|left, right| {
        (
            left.line.unwrap_or(usize::MAX),
            left.code,
            left.detail.as_str(),
        )
            .cmp(&(
                right.line.unwrap_or(usize::MAX),
                right.code,
                right.detail.as_str(),
            ))
    });
    let ok = findings.is_empty();
    let findings_json: Vec<Value> = findings
        .iter()
        .map(
            |finding| json!({"code": finding.code, "line": finding.line, "detail": finding.detail}),
        )
        .collect();
    if !with_receipt {
        return Ok(json!({ "findings": findings_json }));
    }
    let result = json!({
        "skill_dir_name": dir_name.clone(),
        "ok": ok,
        "skill_tree_sha256": scan.digest,
        "checks": {
            "skill_md_present": checks.skill_md_present,
            "frontmatter_present": checks.frontmatter_present,
            "name_format_valid": checks.name_format_valid,
            "name_matches_directory": checks.name_matches_directory,
            "description_present": checks.description_present,
            "license_present": checks.license_present,
            "top_level_entries_allowed": checks.top_level_entries_allowed,
            "links_resolved": checks.links_resolved,
            "no_symlink_entries": checks.no_symlink_entries,
        },
        "findings": findings_json,
    });
    let input = json!({"skill_dir_name": dir_name, "skill_tree_sha256": scan.digest});
    Ok(finish("skill-audit", &input, result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt::is_sha256_hex;

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    fn make_skill(root: &Path, folder: &str, display_name: &str) -> PathBuf {
        let dir = root.join("skills").join(folder);
        write(
            &dir.join("SKILL.md"),
            &format!(
                "---\nname: {display_name}\ndescription: \"Demo skill for tests\"\n---\n\n# Demo\n\nSee [guide](references/guide.md#start) and [script](scripts/run.py).\n"
            ),
        );
        write(&dir.join("LICENSE"), "MIT License\n");
        write(&dir.join("references/guide.md"), "# Guide\n");
        write(&dir.join("scripts/run.py"), "print('ok')\n");
        fs::create_dir_all(dir.join("assets")).unwrap();
        dir
    }

    fn codes(result: &Value) -> Vec<String> {
        result["result"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| finding["code"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn valid_minimal_skill_passes_with_content_addressed_receipt() {
        let root = tempfile::tempdir().unwrap();
        make_skill(root.path(), "demo", "demo");
        let envelope = audit_with_receipt(root.path(), "skills/demo").unwrap();
        let result = &envelope["result"];
        assert_eq!(envelope["tool"], "skill-audit");
        assert_eq!(result["skill_dir_name"], "demo");
        assert_eq!(result["ok"], true);
        assert_eq!(result["findings"], json!([]));
        for check in [
            "skill_md_present",
            "frontmatter_present",
            "name_format_valid",
            "name_matches_directory",
            "description_present",
            "license_present",
            "top_level_entries_allowed",
            "links_resolved",
            "no_symlink_entries",
        ] {
            assert_eq!(result["checks"][check], true, "check {check}");
        }
        assert!(is_sha256_hex(result["skill_tree_sha256"].as_str().unwrap()));
        assert!(is_sha256_hex(
            envelope["receipt"]["input_sha256"].as_str().unwrap()
        ));
        assert!(is_sha256_hex(
            envelope["receipt"]["result_sha256"].as_str().unwrap()
        ));
        // No absolute local path leaks into the serialized output.
        let serialized = envelope.to_string();
        assert!(!serialized.contains(&root.path().to_string_lossy().to_string()));
    }

    #[test]
    fn name_mismatch_and_invalid_names_fail() {
        let root = tempfile::tempdir().unwrap();
        make_skill(root.path(), "demo", "other-name");
        let mismatch = audit_with_receipt(root.path(), "skills/demo").unwrap();
        assert_eq!(mismatch["result"]["ok"], false);
        assert_eq!(
            mismatch["result"]["checks"]["name_matches_directory"],
            false
        );
        assert_eq!(codes(&mismatch), vec!["name_mismatch"]);
        let finding = &mismatch["result"]["findings"][0];
        assert_eq!(finding["line"], 2);

        let root = tempfile::tempdir().unwrap();
        make_skill(root.path(), "demo", "Bad_Name");
        let invalid = audit_with_receipt(root.path(), "skills/demo").unwrap();
        assert_eq!(invalid["result"]["ok"], false);
        assert_eq!(invalid["result"]["checks"]["name_format_valid"], false);
        assert!(codes(&invalid).contains(&"invalid_name".to_string()));
        assert!(codes(&invalid).contains(&"name_mismatch".to_string()));
        assert!(!is_kebab_case("demo--x"));
        assert!(!is_kebab_case("-demo"));
        assert!(!is_kebab_case("demo-"));
        assert!(is_kebab_case("research-analyze-2"));
    }

    #[test]
    fn broken_links_report_exact_line_numbers() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("skills/broken");
        write(
            &dir.join("SKILL.md"),
            "---\nname: broken\ndescription: Broken links\n---\n\n# Broken\n\nBody line with [missing guide](references/missing.md#part) here.\nNext [fine](references/ok.md) and [site](https://example.org/x).\n",
        );
        write(&dir.join("LICENSE"), "MIT\n");
        write(&dir.join("references/ok.md"), "# Ok\n");
        let envelope = audit_with_receipt(root.path(), "skills/broken").unwrap();
        assert_eq!(envelope["result"]["ok"], false);
        assert_eq!(envelope["result"]["checks"]["links_resolved"], false);
        let findings = envelope["result"]["findings"].as_array().unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0]["code"], "broken_link");
        assert_eq!(findings[0]["line"], 8);
        assert!(findings[0]["detail"]
            .as_str()
            .unwrap()
            .contains("references/missing.md#part"));
    }

    #[test]
    fn escaping_links_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        // One level above the skill directory, but still inside the sandbox root.
        write(&root.path().join("skills/outside.md"), "# Outside\n");
        let dir = root.path().join("skills/escape");
        // Build the drive-letter literal at runtime so no absolute local path
        // pattern appears verbatim in this source file.
        let drive_link = format!("[drive]({drive}:/tmp/x.md)", drive = 'c');
        write(
            &dir.join("SKILL.md"),
            &format!(
                "---\nname: escape\ndescription: Escaping links\n---\n\n[up](../outside.md)\n[abs](/etc/hosts)\n[encoded](..%2Foutside.md)\n{drive_link}\n"
            ),
        );
        write(&dir.join("LICENSE"), "MIT\n");
        let envelope = audit_with_receipt(root.path(), "skills/escape").unwrap();
        let findings = envelope["result"]["findings"].as_array().unwrap();
        let escapes: Vec<&Value> = findings
            .iter()
            .filter(|finding| finding["code"] == "link_escapes")
            .collect();
        assert_eq!(escapes.len(), 4);
        let lines: Vec<i64> = escapes
            .iter()
            .map(|finding| finding["line"].as_i64().unwrap())
            .collect();
        assert_eq!(lines, vec![6, 7, 8, 9]);
        assert_eq!(envelope["result"]["checks"]["links_resolved"], false);
    }

    #[test]
    fn evals_pycache_and_unexpected_entries_are_flagged() {
        let root = tempfile::tempdir().unwrap();
        let dir = make_skill(root.path(), "demo", "demo");
        fs::create_dir_all(dir.join("evals")).unwrap();
        fs::create_dir_all(dir.join("__pycache__")).unwrap();
        write(&dir.join("notes.txt"), "scratch\n");
        let envelope = audit_with_receipt(root.path(), "skills/demo").unwrap();
        let result = &envelope["result"];
        assert_eq!(result["ok"], false);
        assert_eq!(result["checks"]["top_level_entries_allowed"], false);
        let found = codes(&envelope);
        assert!(found.contains(&"publish_boundary_evals".to_string()));
        assert_eq!(
            found
                .iter()
                .filter(|code| *code == "unexpected_entry")
                .count(),
            2
        );
        let eval_finding = result["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|finding| finding["code"] == "publish_boundary_evals")
            .unwrap();
        assert_eq!(eval_finding["line"], Value::Null);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_reported_and_not_followed() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let dir = make_skill(root.path(), "demo", "demo");
        write(&root.path().join("secret.txt"), "secret\n");
        symlink(
            root.path().join("secret.txt"),
            dir.join("references/leak.md"),
        )
        .unwrap();
        let envelope = audit_with_receipt(root.path(), "skills/demo").unwrap();
        assert_eq!(envelope["result"]["ok"], false);
        assert_eq!(envelope["result"]["checks"]["no_symlink_entries"], false);
        let finding = envelope["result"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|finding| finding["code"] == "symlink_entry")
            .unwrap();
        assert_eq!(
            finding["detail"],
            "symbolic link inside the skill directory is not followed: references/leak.md"
        );
    }

    #[test]
    fn missing_frontmatter_description_license_and_code_fences() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("skills/bare");
        write(&dir.join("SKILL.md"), "# No frontmatter\n");
        let envelope = audit_with_receipt(root.path(), "skills/bare").unwrap();
        let found = codes(&envelope);
        assert!(found.contains(&"frontmatter_missing".to_string()));
        assert!(found.contains(&"license_missing".to_string()));

        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("skills/fenced");
        write(
            &dir.join("SKILL.md"),
            "---\nname: fenced\ndescription: 'Quoted description'\n---\n\n```md\n[fake](missing-in-fence.md)\n```\n\nInline `[fake](missing-inline.md)` is code.\n![diagram](assets/diagram.svg)\n",
        );
        write(&dir.join("LICENSE"), "MIT\n");
        write(&dir.join("assets/diagram.svg"), "<svg/>\n");
        let envelope = audit_with_receipt(root.path(), "skills/fenced").unwrap();
        assert_eq!(
            envelope["result"]["ok"], true,
            "{}",
            envelope["result"]["findings"]
        );
        assert_eq!(envelope["result"]["checks"]["links_resolved"], true);

        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("skills/unterminated");
        write(
            &dir.join("SKILL.md"),
            "---\nname: unterminated\ndescription: x\n",
        );
        write(&dir.join("LICENSE"), "MIT\n");
        let envelope = audit_with_receipt(root.path(), "skills/unterminated").unwrap();
        assert!(codes(&envelope).contains(&"frontmatter_unterminated".to_string()));

        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("skills/empty-desc");
        write(
            &dir.join("SKILL.md"),
            "---\nname: empty-desc\ndescription: \"\"\n---\n",
        );
        write(&dir.join("LICENSE"), "MIT\n");
        let envelope = audit_with_receipt(root.path(), "skills/empty-desc").unwrap();
        assert!(codes(&envelope).contains(&"description_missing".to_string()));
    }

    #[test]
    fn tree_digest_and_receipts_are_path_independent() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        make_skill(first.path(), "demo", "demo");
        make_skill(second.path(), "demo", "demo");
        let one = audit_with_receipt(first.path(), "skills/demo").unwrap();
        let two = audit_with_receipt(second.path(), "skills/demo").unwrap();
        assert_eq!(one["receipt"], two["receipt"]);
        assert_eq!(one["result"], two["result"]);

        // Same content in a differently named folder: digest stays the same,
        // the audit result (name mismatch) and receipts change.
        let third = tempfile::tempdir().unwrap();
        make_skill(third.path(), "renamed", "demo");
        let three = audit_with_receipt(third.path(), "skills/renamed").unwrap();
        assert_eq!(
            three["result"]["skill_tree_sha256"],
            one["result"]["skill_tree_sha256"]
        );
        assert_eq!(three["result"]["ok"], false);
        assert_ne!(
            three["receipt"]["input_sha256"],
            one["receipt"]["input_sha256"]
        );

        // Changing file content changes the tree digest and input hash.
        write(
            &second.path().join("skills/demo/references/guide.md"),
            "# Guide v2\n",
        );
        let changed = audit_with_receipt(second.path(), "skills/demo").unwrap();
        assert_ne!(
            changed["result"]["skill_tree_sha256"],
            one["result"]["skill_tree_sha256"]
        );
        assert_ne!(
            changed["receipt"]["input_sha256"],
            one["receipt"]["input_sha256"]
        );
    }

    #[test]
    fn sandbox_blocks_skill_directories_outside_root() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("sandbox");
        fs::create_dir_all(&root).unwrap();
        make_skill(outer.path(), "outside-skill", "outside-skill");
        let error = audit_with_receipt(&root, "../skills/outside-skill").unwrap_err();
        assert_eq!(error.code, "sandbox_violation");
        let missing = audit_with_receipt(&root, "skills/nope").unwrap_err();
        assert_eq!(missing.code, "not_found");
    }
}
