//! Link topology inspection and safe filesystem primitives for the skill hub.
//!
//! Every operation here is pure safe Rust (`#![forbid(unsafe_code)]`). Links
//! (Unix symbolic links, Windows directory symlinks and Windows junctions) are
//! detected with `symlink_metadata`. Removing a link always unlinks only the
//! link itself and never touches the link target.

use crate::hub_types::canonicalize_lenient;
use crate::receipt::{sha256_file_hex, Sha256Stream};
use crate::ToolError;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Result of inspecting one filesystem entry without following links for the
/// entry itself.
#[derive(Debug, Clone)]
pub struct EntryInfo {
    /// `symlink_metadata` succeeded (true for broken links as well).
    pub exists: bool,
    /// True for Unix symlinks, Windows symlinks and Windows junctions.
    pub is_link: bool,
    /// True when the entry resolves to a directory (follows links).
    pub is_dir: bool,
    /// True when the entry resolves to a regular file (follows links).
    pub is_file: bool,
    /// True when the entry is a link whose target is missing.
    pub broken: bool,
    /// `copy` | `symlink` | `broken_link` | `other` | `absent`.
    pub entry_kind: String,
    /// Raw link target string when the entry is a link.
    pub raw_link: Option<String>,
    /// Canonical resolved target path when the entry exists and resolves.
    pub canonical: Option<PathBuf>,
}

/// Inspect `path` with `symlink_metadata` (never fails; missing entries yield
/// `exists == false`).
pub fn inspect_entry(path: &Path) -> EntryInfo {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(_) => {
            return EntryInfo {
                exists: false,
                is_link: false,
                is_dir: false,
                is_file: false,
                broken: false,
                entry_kind: "absent".to_string(),
                raw_link: None,
                canonical: None,
            };
        }
    };
    let file_type = meta.file_type();
    if file_type.is_symlink() {
        let raw_link = fs::read_link(path)
            .ok()
            .map(|p| p.to_string_lossy().into_owned());
        match fs::metadata(path) {
            Ok(target_meta) => EntryInfo {
                exists: true,
                is_link: true,
                is_dir: target_meta.is_dir(),
                is_file: target_meta.is_file(),
                broken: false,
                entry_kind: "symlink".to_string(),
                raw_link,
                canonical: path.canonicalize().ok(),
            },
            Err(_) => EntryInfo {
                exists: true,
                is_link: true,
                is_dir: false,
                is_file: false,
                broken: true,
                entry_kind: "broken_link".to_string(),
                raw_link,
                canonical: None,
            },
        }
    } else if file_type.is_dir() {
        EntryInfo {
            exists: true,
            is_link: false,
            is_dir: true,
            is_file: false,
            broken: false,
            entry_kind: "copy".to_string(),
            raw_link: None,
            canonical: path.canonicalize().ok(),
        }
    } else if file_type.is_file() {
        EntryInfo {
            exists: true,
            is_link: false,
            is_dir: false,
            is_file: true,
            broken: false,
            entry_kind: "copy".to_string(),
            raw_link: None,
            canonical: path.canonicalize().ok(),
        }
    } else {
        EntryInfo {
            exists: true,
            is_link: false,
            is_dir: false,
            is_file: false,
            broken: false,
            entry_kind: "other".to_string(),
            raw_link: None,
            canonical: None,
        }
    }
}

/// Remove a symbolic link or junction itself (never its target).
///
/// Refuses any path whose `symlink_metadata().file_type().is_symlink()` is
/// false, so this function can never delete real directory contents.
pub fn remove_entry_unlink_only(path: &Path) -> Result<(), ToolError> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| ToolError::io(format!("unable to inspect link entry: {}", e.kind())))?;
    if !meta.file_type().is_symlink() {
        return Err(ToolError::invalid(
            "refusing to unlink an entry that is not a symbolic link or junction",
        ));
    }
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(first) => match fs::remove_dir(path) {
            Ok(()) => Ok(()),
            Err(second) => Err(ToolError::io(format!(
                "unable to unlink link entry ({}; {})",
                first.kind(),
                second.kind()
            ))),
        },
    }
}

/// Remove an entry safely: links are unlinked only, real directories are
/// deleted recursively (callers that need rollback should move real
/// directories into a backup directory instead of calling this).
pub fn remove_entry_safe(path: &Path) -> Result<String, ToolError> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| ToolError::io(format!("unable to inspect entry: {}", e.kind())))?;
    if meta.file_type().is_symlink() {
        remove_entry_unlink_only(path)?;
        Ok("link".to_string())
    } else if meta.is_dir() {
        fs::remove_dir_all(path)
            .map_err(|e| ToolError::io(format!("unable to remove directory: {}", e.kind())))?;
        Ok("copy".to_string())
    } else {
        Err(ToolError::invalid(
            "entry is neither a directory nor a link",
        ))
    }
}

/// Create a directory symbolic link at `link` pointing to `original`.
///
/// On Windows this needs Developer Mode or elevation; callers must fall back
/// to a copy when this returns an error.
pub fn create_dir_link(original: &Path, link: &Path) -> Result<(), ToolError> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(original, link).map_err(|e| {
            ToolError::new(
                "link_failed",
                format!("unable to create symlink: {}", e.kind()),
            )
        })
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_dir(original, link).map_err(|e| {
            ToolError::new(
                "link_failed",
                format!("unable to create directory symlink: {}", e.kind()),
            )
        })
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (original, link);
        Err(ToolError::new(
            "link_failed",
            "directory links are not supported on this platform",
        ))
    }
}

/// Strip a Windows verbatim path prefix (`\\?\` / `\\?\UNC\`) for display and
/// storage. Harmless on other platforms.
pub fn strip_verbatim_prefix_str(text: &str) -> String {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text.to_string()
    }
}

/// Strip a Windows verbatim path prefix from a `Path`.
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    PathBuf::from(strip_verbatim_prefix_str(&path.to_string_lossy()))
}

/// Stable comparison key for a directory path (canonicalized, verbatim prefix
/// stripped, case-folded on Windows so junctions and their targets match).
pub fn canonical_key(path: &Path) -> String {
    let canon = canonicalize_lenient(path).unwrap_or_else(|_| path.to_path_buf());
    let display = strip_verbatim_prefix_str(&canon.to_string_lossy());
    if cfg!(windows) {
        display.to_lowercase()
    } else {
        display
    }
}

/// Names ignored by tree hashing and copying: hidden dot entries (`.DS_Store`,
/// `.organon-*`, `.git`), `__pycache__` and `*.pyc` bytecode.
pub fn should_ignore_name(name: &str) -> bool {
    name.starts_with('.') || name == "__pycache__" || name.ends_with(".pyc")
}

fn relative_posix(base: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(base).unwrap_or(path);
    relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn collect_manifest(
    directory: &Path,
    base: &Path,
    out: &mut BTreeMap<String, (String, u64)>,
) -> Result<(), ToolError> {
    let iter = fs::read_dir(directory)
        .map_err(|e| ToolError::io(format!("unable to read skill directory: {}", e.kind())))?;
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    for entry in iter {
        let entry = entry.map_err(|e| {
            ToolError::io(format!(
                "unable to read skill directory entry: {}",
                e.kind()
            ))
        })?;
        entries.push((
            entry.file_name().to_string_lossy().into_owned(),
            entry.path(),
        ));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    for (name, path) in entries {
        if should_ignore_name(&name) {
            continue;
        }
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| ToolError::io(format!("unable to inspect skill entry: {}", e.kind())))?;
        let file_type = meta.file_type();
        if file_type.is_symlink() {
            // Symlinks inside a skill tree are not followed and not hashed.
            continue;
        }
        if file_type.is_dir() {
            collect_manifest(&path, base, out)?;
        } else if file_type.is_file() {
            let relative = relative_posix(base, &path);
            let digest = sha256_file_hex(&path)?;
            out.insert(relative, (digest, meta.len()));
        }
    }
    Ok(())
}

/// Manifest of regular files in a skill directory: relative POSIX path ->
/// `(sha256_hex, size_bytes)`. Ignores hidden dot entries, `__pycache__`,
/// `*.pyc` and symlinks inside the tree; never follows symlinks.
pub fn skill_tree_manifest(directory: &Path) -> Result<BTreeMap<String, (String, u64)>, ToolError> {
    let mut out = BTreeMap::new();
    collect_manifest(directory, directory, &mut out)?;
    Ok(out)
}

/// Reduce a manifest to `(tree_sha256, files_count, size_bytes)` where
/// `tree_sha256` is SHA-256 over sorted lines `"<file_sha256>  <rel_posix>\n"`.
pub fn digest_from_manifest(manifest: &BTreeMap<String, (String, u64)>) -> (String, usize, u64) {
    let mut stream = Sha256Stream::new();
    let mut size_bytes: u64 = 0;
    for (relative, (digest, len)) in manifest {
        stream.update(format!("{digest}  {relative}\n").as_bytes());
        size_bytes = size_bytes.saturating_add(*len);
    }
    (stream.finalize_hex(), manifest.len(), size_bytes)
}

/// Content-addressed digest of a skill directory tree:
/// `(tree_sha256, files_count, size_bytes)`.
///
/// The exact same helper is used for library skill directories and installed
/// target skill directories so identical trees produce identical hashes.
pub fn skill_tree_digest(directory: &Path) -> Result<(String, usize, u64), ToolError> {
    let manifest = skill_tree_manifest(directory)?;
    Ok(digest_from_manifest(&manifest))
}

/// Copy a skill directory, excluding hidden dot entries, `__pycache__`,
/// `*.pyc` and symlinks inside the tree. Entry order is deterministic.
pub fn copy_dir_filtered(src: &Path, dst: &Path) -> Result<(), ToolError> {
    fs::create_dir_all(dst)
        .map_err(|e| ToolError::io(format!("cannot create copy directory: {}", e.kind())))?;
    let iter = fs::read_dir(src)
        .map_err(|e| ToolError::io(format!("cannot read source directory: {}", e.kind())))?;
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    for entry in iter {
        let entry =
            entry.map_err(|e| ToolError::io(format!("cannot read source entry: {}", e.kind())))?;
        entries.push((
            entry.file_name().to_string_lossy().into_owned(),
            entry.path(),
        ));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    for (name, path) in entries {
        if should_ignore_name(&name) {
            continue;
        }
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| ToolError::io(format!("cannot inspect source entry: {}", e.kind())))?;
        let file_type = meta.file_type();
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            copy_dir_filtered(&path, &dst.join(&name))?;
        } else if file_type.is_file() {
            fs::copy(&path, dst.join(&name))
                .map_err(|e| ToolError::io(format!("cannot copy file: {}", e.kind())))?;
        }
    }
    Ok(())
}

/// Copy every regular file and directory (including hidden files) for
/// cross-volume backup moves. Links inside the tree are skipped.
pub fn copy_dir_complete(src: &Path, dst: &Path) -> Result<(), ToolError> {
    fs::create_dir_all(dst)
        .map_err(|e| ToolError::io(format!("cannot create backup directory: {}", e.kind())))?;
    let iter = fs::read_dir(src)
        .map_err(|e| ToolError::io(format!("cannot read source directory: {}", e.kind())))?;
    for entry in iter {
        let entry =
            entry.map_err(|e| ToolError::io(format!("cannot read source entry: {}", e.kind())))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| ToolError::io(format!("cannot inspect source entry: {}", e.kind())))?;
        let file_type = meta.file_type();
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            copy_dir_complete(&path, &dst.join(entry.file_name()))?;
        } else if file_type.is_file() {
            fs::copy(&path, dst.join(entry.file_name()))
                .map_err(|e| ToolError::io(format!("cannot copy file: {}", e.kind())))?;
        }
    }
    Ok(())
}

/// Move a real directory losslessly. Uses an atomic `rename` when possible and
/// falls back to copy-then-remove across volumes. Links are never moved
/// through this helper.
pub fn move_dir_lossless(src: &Path, dst: &Path) -> Result<(), ToolError> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| ToolError::io(format!("cannot create backup directory: {}", e.kind())))?;
    }
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            let meta = fs::symlink_metadata(src)
                .map_err(|e| ToolError::io(format!("cannot inspect directory: {}", e.kind())))?;
            if meta.file_type().is_symlink() {
                return Err(ToolError::io(
                    "cannot move a link across volumes; unlink it instead",
                ));
            }
            if dst.exists() {
                let _ = fs::remove_dir_all(dst);
            }
            copy_dir_complete(src, dst)?;
            fs::remove_dir_all(src)
                .map_err(|e| ToolError::io(format!("cannot remove moved source: {}", e.kind())))?;
            Ok(())
        }
    }
}

/// Fingerprint of a target entry used for optimistic concurrency (`stale_plan`)
/// and undo safety. Deterministic string:
/// * `absent`
/// * `copy|<tree_sha256>`
/// * `link|<canonical_source>|<tree_sha256>`
/// * `broken_link|<raw_target>`
pub fn entry_fingerprint(path: &Path) -> String {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(_) => return "absent".to_string(),
    };
    let file_type = meta.file_type();
    if file_type.is_symlink() {
        let raw = fs::read_link(path)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        match path.canonicalize() {
            Ok(canonical) => {
                let display = strip_verbatim_prefix_str(&canonical.to_string_lossy());
                match skill_tree_digest(path) {
                    Ok((hash, _, _)) => format!("link|{display}|{hash}"),
                    Err(_) => format!("broken_link|{raw}"),
                }
            }
            Err(_) => format!("broken_link|{raw}"),
        }
    } else if meta.is_dir() {
        match skill_tree_digest(path) {
            Ok((hash, _, _)) => format!("copy|{hash}"),
            Err(_) => "copy|<unreadable>".to_string(),
        }
    } else {
        "other".to_string()
    }
}

/// Lowercase hexadecimal random string of `bytes` random bytes (`2 * bytes`
/// hex characters) from the OS CSPRNG.
pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    if getrandom::getrandom(&mut buf).is_err() {
        // Extremely unlikely; fall back to a time-based nonce rather than panic.
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        for (index, slot) in buf.iter_mut().enumerate() {
            *slot = ((nanos >> ((index % 8) * 8)) & 0xff) as u8;
        }
    }
    let mut out = String::with_capacity(bytes * 2);
    for byte in buf {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Current Unix time in milliseconds (used only to order history entries that
/// share the same one-second `time_utc` value).
pub fn now_unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

/// Current UTC time formatted as `YYYY-MM-DDTHH:MM:SSZ` (std-only civil date
/// conversion from the Unix epoch).
pub fn utc_now_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    format_utc_secs(secs)
}

/// Format Unix seconds as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn format_utc_secs(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// Split text into lines without trailing `\r`.
fn text_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    text.lines().collect()
}

/// Simple line-level LCS diff (capped inputs, capped output).
///
/// Each entry is `{"kind": "+" | "-" | " ", "text": "..."}`. When the output
/// exceeds `cap` entries a final informational context line is appended.
pub fn diff_lines(old: &str, new: &str, cap: usize) -> Vec<Value> {
    let old_lines = text_lines(old);
    let new_lines = text_lines(new);
    let cap = cap.max(1);
    let mut ops: Vec<(char, String)> = Vec::new();
    let total_input = old_lines.len() + new_lines.len();
    if old_lines.len() <= 400 && new_lines.len() <= 400 && total_input <= 20_000 {
        let n = old_lines.len();
        let m = new_lines.len();
        let width = m + 1;
        let mut dp = vec![0u32; (n + 1) * width];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                dp[i * width + j] = if old_lines[i] == new_lines[j] {
                    dp[(i + 1) * width + j + 1] + 1
                } else {
                    dp[(i + 1) * width + j].max(dp[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0usize, 0usize);
        while i < n && j < m {
            if old_lines[i] == new_lines[j] {
                ops.push((' ', old_lines[i].to_string()));
                i += 1;
                j += 1;
            } else if dp[(i + 1) * width + j] >= dp[i * width + j + 1] {
                ops.push(('-', old_lines[i].to_string()));
                i += 1;
            } else {
                ops.push(('+', new_lines[j].to_string()));
                j += 1;
            }
        }
        while i < n {
            ops.push(('-', old_lines[i].to_string()));
            i += 1;
        }
        while j < m {
            ops.push(('+', new_lines[j].to_string()));
            j += 1;
        }
    } else {
        for line in &old_lines {
            ops.push(('-', (*line).to_string()));
        }
        for line in &new_lines {
            ops.push(('+', (*line).to_string()));
        }
    }
    let truncated = ops.len() > cap;
    ops.truncate(cap);
    let mut out: Vec<Value> = ops
        .into_iter()
        .map(|(kind, text)| json!({"kind": kind.to_string(), "text": text}))
        .collect();
    if truncated {
        out.push(json!({"kind": " ", "text": "[diff truncated]"}));
    }
    out
}

/// Validate a skill folder-name component against path traversal.
pub fn is_safe_component(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && !name.contains(':')
}

/// Turn an arbitrary label into a safe single path component for backup
/// directories (lowercase alphanumeric and hyphens).
pub fn sanitize_component(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "item".to_string()
    } else {
        trimmed
    }
}

/// Validate a transaction id (letters, digits, underscore only).
pub fn is_safe_txn_id(txn_id: &str) -> bool {
    !txn_id.is_empty()
        && txn_id.len() <= 80
        && txn_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Kebab-case skill name rule: ASCII lowercase letters, digits and single
/// hyphens; starts/ends alphanumeric; no `--`.
pub fn is_kebab_case(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || name.contains("--") {
        return false;
    }
    let alnum = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    if !alnum(bytes[0]) || !alnum(bytes[bytes.len() - 1]) {
        return false;
    }
    bytes.iter().all(|&byte| alnum(byte) || byte == b'-')
}

/// Target id slug rule: `[a-z0-9][a-z0-9-]*`, 1..=50 chars.
pub fn is_target_slug(id: &str) -> bool {
    if id.is_empty() || id.len() > 50 {
        return false;
    }
    let bytes = id.as_bytes();
    (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.ends_with('-')
}

/// Best-effort check that `path` is empty or absent (used by tests).
pub fn path_is_absent(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    #[test]
    fn utc_format_matches_known_epoch_vectors() {
        assert_eq!(format_utc_secs(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc_secs(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(format_utc_secs(1_709_164_800), "2024-02-29T00:00:00Z");
        let now = utc_now_iso();
        assert_eq!(now.len(), 20);
        assert!(now.ends_with('Z'));
    }

    #[test]
    fn identifiers_and_slugs_validate() {
        assert!(is_kebab_case("sample-alpha"));
        assert!(is_kebab_case("a1-b2"));
        assert!(!is_kebab_case("Sample"));
        assert!(!is_kebab_case("-a"));
        assert!(!is_kebab_case("a--b"));
        assert!(!is_kebab_case("a b"));
        assert!(is_target_slug("claude"));
        assert!(is_target_slug("my-target-2"));
        assert!(!is_target_slug("-bad"));
        assert!(!is_target_slug("Upper"));
        assert!(!is_target_slug("with space"));
        assert!(is_safe_txn_id("txn_abc123"));
        assert!(!is_safe_txn_id("txn/../x"));
        assert!(!is_safe_txn_id(""));
        assert!(!is_safe_component("../x"));
        assert!(is_safe_component("sample-alpha"));
    }

    #[test]
    fn diff_lines_marks_added_removed_and_context() {
        let added = diff_lines("", "a\nb\n", 100);
        assert_eq!(added.len(), 2);
        assert_eq!(added[0]["kind"], "+");
        assert_eq!(added[0]["text"], "a");
        let removed = diff_lines("a\nb\n", "", 100);
        assert_eq!(removed.len(), 2);
        assert_eq!(removed[1]["kind"], "-");
        let changed = diff_lines("a\nb\nc\n", "a\nB\nc\n", 100);
        assert!(changed.iter().any(|e| e["kind"] == "-" && e["text"] == "b"));
        assert!(changed.iter().any(|e| e["kind"] == "+" && e["text"] == "B"));
        assert!(changed.iter().any(|e| e["kind"] == " " && e["text"] == "a"));
        let capped = diff_lines("", "1\n2\n3\n4\n5\n", 2);
        assert_eq!(capped.len(), 3);
        assert_eq!(capped[2]["text"], "[diff truncated]");
    }

    #[test]
    fn skill_digest_ignores_caches_and_hidden_files_and_tracks_changes() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let first = base.join("first");
        let second = base.join("second");
        let body = "---\nname: demo\ndescription: demo skill\n---\n\n# demo\n";
        write(&first.join("SKILL.md"), body);
        write(&first.join("LICENSE"), "MIT\n");
        write(&first.join("scripts/run.py"), "print('hi')\n");
        write(&second.join("SKILL.md"), body);
        write(&second.join("LICENSE"), "MIT\n");
        write(&second.join("scripts/run.py"), "print('hi')\n");
        // Ignored entries differ between the two trees.
        write(&first.join("__pycache__/run.cpython.pyc"), "junk");
        write(&first.join("scripts/run.pyc"), "junk");
        write(&first.join(".DS_Store"), "junk");
        write(&first.join(".organon-tmp"), "junk");
        let first_digest = skill_tree_digest(&first).unwrap();
        let second_digest = skill_tree_digest(&second).unwrap();
        assert_eq!(first_digest, second_digest);
        assert_eq!(first_digest.1, 3);
        let manifest = skill_tree_manifest(&first).unwrap();
        assert!(manifest.contains_key("SKILL.md"));
        assert!(manifest.contains_key("scripts/run.py"));
        assert!(!manifest.keys().any(|k| k.contains("__pycache__")));
        assert!(!manifest.keys().any(|k| k.ends_with(".pyc")));
        assert!(!manifest.keys().any(|k| k.starts_with('.')));

        write(&second.join("scripts/run.py"), "print('changed')\n");
        let changed = skill_tree_digest(&second).unwrap();
        assert_ne!(changed.0, first_digest.0);
    }

    #[test]
    fn filtered_copy_skips_caches_and_matches_digest() {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("src");
        let dst = temp.path().join("dst");
        write(&src.join("SKILL.md"), "body");
        write(&src.join("__pycache__/x.pyc"), "junk");
        write(&src.join(".DS_Store"), "junk");
        write(&src.join("scripts/a.py"), "print(1)\n");
        copy_dir_filtered(&src, &dst).unwrap();
        assert!(dst.join("SKILL.md").is_file());
        assert!(dst.join("scripts/a.py").is_file());
        assert!(!dst.join("__pycache__").exists());
        assert!(!dst.join(".DS_Store").exists());
        let (src_hash, _, _) = skill_tree_digest(&src).unwrap();
        let (dst_hash, _, _) = skill_tree_digest(&dst).unwrap();
        assert_eq!(src_hash, dst_hash);
    }

    #[test]
    fn unlink_only_refuses_real_directories_and_preserves_contents() {
        let temp = tempfile::tempdir().unwrap();
        let real = temp.path().join("real");
        write(&real.join("keep.txt"), "keep");
        let err = remove_entry_unlink_only(&real).unwrap_err();
        assert_eq!(err.code, "invalid_input");
        assert_eq!(fs::read_to_string(real.join("keep.txt")).unwrap(), "keep");
    }

    #[cfg(windows)]
    fn make_junction(link: &Path, target: &Path) {
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");
    }

    #[cfg(windows)]
    #[test]
    fn junction_inspection_and_unlink_only_leave_target_intact() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let real = base.join("real");
        write(&real.join("SKILL.md"), "original");
        write(&real.join("proof.txt"), "proof");
        let link = base.join("junc");
        make_junction(&link, &real);
        let info = inspect_entry(&link);
        assert!(info.exists);
        assert!(info.is_link);
        assert!(!info.broken);
        assert!(info.is_dir);
        assert_eq!(info.entry_kind, "symlink");
        assert!(fs::symlink_metadata(&link).is_ok());
        remove_entry_unlink_only(&link).unwrap();
        assert!(path_is_absent(&link));
        assert_eq!(
            fs::read_to_string(real.join("SKILL.md")).unwrap(),
            "original"
        );
        assert_eq!(fs::read_to_string(real.join("proof.txt")).unwrap(), "proof");

        // Broken junction: symlink_metadata succeeds but target is missing.
        let missing = base.join("missing_target");
        let broken = base.join("broken_junc");
        make_junction(&broken, &missing);
        let binfo = inspect_entry(&broken);
        assert!(binfo.exists);
        assert!(binfo.is_link);
        assert!(binfo.broken);
        assert_eq!(binfo.entry_kind, "broken_link");
        assert!(binfo.canonical.is_none());
        assert!(binfo.raw_link.is_some());
        remove_entry_unlink_only(&broken).unwrap();
        assert!(path_is_absent(&broken));
    }

    #[cfg(unix)]
    #[test]
    fn unix_symlink_inspection_and_unlink_only_leave_target_intact() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let real = base.join("real");
        write(&real.join("SKILL.md"), "original");
        write(&real.join("proof.txt"), "proof");
        let link = base.join("sym");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let info = inspect_entry(&link);
        assert!(info.exists && info.is_link && info.is_dir && !info.broken);
        assert_eq!(info.entry_kind, "symlink");
        remove_entry_unlink_only(&link).unwrap();
        assert!(path_is_absent(&link));
        assert_eq!(fs::read_to_string(real.join("proof.txt")).unwrap(), "proof");

        let broken = base.join("broken_sym");
        std::os::unix::fs::symlink(base.join("nowhere"), &broken).unwrap();
        let binfo = inspect_entry(&broken);
        assert!(binfo.exists && binfo.is_link && binfo.broken);
        assert_eq!(binfo.entry_kind, "broken_link");
        remove_entry_unlink_only(&broken).unwrap();
        assert!(path_is_absent(&broken));
    }

    #[cfg(unix)]
    #[test]
    fn create_dir_link_roundtrip_on_unix() {
        let temp = tempfile::tempdir().unwrap();
        let real = temp.path().join("real");
        write(&real.join("a.txt"), "a");
        let link = temp.path().join("link");
        create_dir_link(&real, &link).unwrap();
        let info = inspect_entry(&link);
        assert!(info.is_link && info.is_dir);
        let (src_hash, _, _) = skill_tree_digest(&real).unwrap();
        let (link_hash, _, _) = skill_tree_digest(&link).unwrap();
        assert_eq!(src_hash, link_hash);
        assert!(entry_fingerprint(&link).starts_with("link|"));
        remove_entry_unlink_only(&link).unwrap();
        assert!(path_is_absent(&link));
        assert!(real.join("a.txt").is_file());
    }
}
