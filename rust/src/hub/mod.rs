//! Cross-harness skill library discovery, link topology, matrix, switching and rollback.
//!
//! Read-only views (`matrix`, `skill_detail`, `plan`, `history`) never require
//! targets to live inside `allowed_roots` and never fail the whole call because
//! of one broken target entry. Write operations (`apply`, `save_target`,
//! `undo`) enforce `HubContext::ensure_allowed` before touching the filesystem.

pub mod links;
pub mod plan;
pub mod skill_edit;
pub mod store;

#[cfg(test)]
mod tests;

pub use plan::{apply, plan};
pub use store::{history, undo};

use crate::hub_types::{HubContext, TargetSpec};
use crate::ToolError;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const TOKEN_BUDGET_EST: u64 = 32_000;
const EST_TOKENS_NOTE: &str =
    "tokens estimated as SKILL.md bytes / 4 (heuristic, not model tokenizer)";
const COMPATIBILITY_NOTE: &str = "Static capability check only — not a model performance claim.";

pub(crate) const MIT_LICENSE: &str = "MIT License\n\nCopyright (c) 2026 Organon contributors\n\nPermission is hereby granted, free of charge, to any person obtaining a copy\nof this software and associated documentation files (the \"Software\"), to deal\nin the Software without restriction, including without limitation the rights\nto use, copy, modify, merge, publish, distribute, sublicense, and/or sell\ncopies of the Software, and to permit persons to whom the Software is\nfurnished to do so, subject to the following conditions:\n\nThe above copyright notice and this permission notice shall be included in all\ncopies or substantial portions of the Software.\n\nTHE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR\nIMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,\nFITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE\nAUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER\nLIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,\nOUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE\nSOFTWARE.\n";

// ---------------------------------------------------------------------------
// Frontmatter + skill tree scanning
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub(crate) struct FrontmatterInfo {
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

/// Minimal top-level `key: value` frontmatter parser (mirrors `skill_audit`).
pub(crate) fn parse_frontmatter_info(text: &str) -> FrontmatterInfo {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    if lines.first().copied() != Some("---") {
        return FrontmatterInfo::default();
    }
    let Some(end) = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| **line == "---")
        .map(|(index, _)| index)
    else {
        return FrontmatterInfo::default();
    };
    let mut name: Option<String> = None;
    let mut description: Option<String> = None;
    for line in lines.iter().take(end).skip(1) {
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
            "name" if name.is_none() => name = Some(value),
            "description" if description.is_none() => description = Some(value),
            _ => {}
        }
    }
    FrontmatterInfo {
        name: name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        description: description
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
    }
}

#[derive(Debug, Clone)]
pub(crate) struct LibrarySkill {
    pub name: String,
    pub dir_name: String,
    pub dir: PathBuf,
    pub description: String,
    pub frontmatter_name: Option<String>,
    pub tree_sha256: String,
    pub files_count: usize,
    pub size_bytes: u64,
    pub est_tokens: usize,
    pub est_desc_tokens: usize,
    pub skill_md: Option<String>,
    pub manifest: BTreeMap<String, (String, u64)>,
    pub digest_error: Option<String>,
}

pub(crate) fn has_skill_md(dir: &Path) -> bool {
    let md_path = dir.join("SKILL.md");
    match fs::symlink_metadata(&md_path) {
        Ok(meta) => {
            let ft = meta.file_type();
            ft.is_file() || (ft.is_symlink() && md_path.is_file())
        }
        Err(_) => false,
    }
}

fn relative_posix_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Collect `(dir_name, path)` for directories containing `SKILL.md` up to depth 3
/// (root child directories are depth 1). Never recurses into a skill directory.
fn collect_library_candidates(
    root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut Vec<(String, PathBuf)>,
) {
    if depth > 3 {
        return;
    }
    let Ok(iter) = fs::read_dir(dir) else {
        return;
    };
    for entry in iter.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "node_modules" || name == "__pycache__" {
            continue;
        }
        let path = entry.path();
        let info = links::inspect_entry(&path);
        if !info.is_dir || info.broken {
            continue;
        }
        if has_skill_md(&path) {
            out.push((relative_posix_path(root, &path), path));
        } else if depth < 3 {
            collect_library_candidates(root, &path, depth + 1, out);
        }
    }
}

/// Ordered, leaf-name-deduplicated library candidates without hashing or reading
/// file contents (pure directory metadata walk). Order and deduplication match
/// `scan_library` exactly.
fn library_candidates_deduped(root: &Path) -> Vec<(String, PathBuf, String)> {
    let mut candidates = Vec::new();
    collect_library_candidates(root, root, 1, &mut candidates);
    candidates.sort_by(|left, right| left.0.cmp(&right.0));
    let mut seen_names: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::new();
    for (dir_name, dir) in candidates {
        let leaf_name = dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| dir_name.clone());
        if seen_names.insert(leaf_name.clone()) {
            out.push((dir_name, dir, leaf_name));
        }
    }
    out
}

/// Content-derived facts about one physical skill directory, computed once per
/// canonical directory within a single operation and shared across library and
/// target scans. Path- and target-specific fields are never cached.
pub(crate) struct CachedTreeScan {
    pub manifest: BTreeMap<String, (String, u64)>,
    pub tree_sha256: String,
    pub files_count: usize,
    pub size_bytes: u64,
    pub digest_error: Option<String>,
    pub md_text: Option<String>,
    pub est_tokens: usize,
}

/// Per-operation cache for skill tree manifests and static audit findings.
#[derive(Default)]
pub(crate) struct TreeScanCache {
    trees: HashMap<String, Arc<CachedTreeScan>>,
    audits: HashMap<String, Value>,
}

fn key_for_canonical(canon: &Path) -> String {
    let display = links::strip_verbatim_prefix_str(&canon.to_string_lossy());
    if cfg!(windows) {
        display.to_lowercase()
    } else {
        display
    }
}

impl TreeScanCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn scan_tree(
        &mut self,
        dir: &Path,
        canonical_hint: Option<&Path>,
    ) -> Arc<CachedTreeScan> {
        let key = match canonical_hint {
            Some(canon) => key_for_canonical(canon),
            None => links::canonical_key(dir),
        };
        if let Some(hit) = self.trees.get(&key) {
            return Arc::clone(hit);
        }
        let md_bytes = fs::read(dir.join("SKILL.md")).ok();
        let est_tokens = md_bytes.as_ref().map(|b| b.len().div_ceil(4)).unwrap_or(0);
        let md_text = md_bytes
            .as_ref()
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned());
        let (manifest, tree_sha256, files_count, size_bytes, digest_error) =
            match links::skill_tree_manifest(dir) {
                Ok(manifest) => {
                    let (hash, count, size) = links::digest_from_manifest(&manifest);
                    (manifest, hash, count, size, None)
                }
                Err(err) => (
                    BTreeMap::new(),
                    crate::receipt::sha256_hex(b""),
                    0,
                    0,
                    Some(err.message),
                ),
            };
        let entry = Arc::new(CachedTreeScan {
            manifest,
            tree_sha256,
            files_count,
            size_bytes,
            digest_error,
            md_text,
            est_tokens,
        });
        self.trees.insert(key, Arc::clone(&entry));
        entry
    }

    /// `audit_object` findings are a pure function of the canonical resolved
    /// directory (its canonical leaf name, files and internal symlink entries),
    /// so memoizing by that canonical directory key within one operation is exact.
    pub(crate) fn audit_cached(
        &mut self,
        root: &Path,
        dir_name: &str,
        digest_error: Option<&String>,
    ) -> Value {
        let key = format!(
            "{}\u{1}{}",
            links::canonical_key(&root.join(dir_name)),
            digest_error.map(String::as_str).unwrap_or("")
        );
        if let Some(hit) = self.audits.get(&key) {
            return hit.clone();
        }
        let value = audit_object(root, dir_name, digest_error);
        self.audits.insert(key, value.clone());
        value
    }
}

fn library_skill_from_cached(
    dir_name: &str,
    dir: &Path,
    leaf_name: &str,
    cached: &CachedTreeScan,
) -> LibrarySkill {
    let fm = cached
        .md_text
        .as_deref()
        .map(parse_frontmatter_info)
        .unwrap_or_default();
    let description = fm.description.unwrap_or_default();
    let est_desc_tokens = description.len().div_ceil(4);
    LibrarySkill {
        name: leaf_name.to_string(),
        dir_name: dir_name.to_string(),
        dir: dir.to_path_buf(),
        description,
        frontmatter_name: fm.name,
        tree_sha256: cached.tree_sha256.clone(),
        files_count: cached.files_count,
        size_bytes: cached.size_bytes,
        est_tokens: cached.est_tokens,
        est_desc_tokens,
        skill_md: cached.md_text.clone(),
        manifest: cached.manifest.clone(),
        digest_error: cached.digest_error.clone(),
    }
}

/// Resolve one library skill for editing by relative `dir_name` (when `query`
/// contains `/`) or leaf `name`, hashing ONLY the matched skill directory.
pub(crate) fn find_library_skill_for_edit(
    root: &Path,
    query: &str,
    cache: &mut TreeScanCache,
) -> Option<LibrarySkill> {
    let candidates = library_candidates_deduped(root);
    let found = if query.contains('/') {
        candidates.iter().find(|(dir_name, _, _)| dir_name == query)
    } else {
        candidates
            .iter()
            .find(|(_, _, leaf)| leaf == query)
            .or_else(|| candidates.iter().find(|(dir_name, _, _)| dir_name == query))
    };
    found.map(|(dir_name, dir, leaf_name)| {
        let cached = cache.scan_tree(dir, None);
        library_skill_from_cached(dir_name, dir, leaf_name, &cached)
    })
}

/// Resolve one library skill strictly by leaf skill `name` (first sorted
/// candidate wins, matching `scan_library` leaf-name deduplication).
pub(crate) fn find_library_skill_by_leaf(
    root: &Path,
    leaf: &str,
    cache: &mut TreeScanCache,
) -> Option<LibrarySkill> {
    let candidates = library_candidates_deduped(root);
    candidates
        .iter()
        .find(|(_, _, leaf_name)| leaf_name == leaf)
        .map(|(dir_name, dir, leaf_name)| {
            let cached = cache.scan_tree(dir, None);
            library_skill_from_cached(dir_name, dir, leaf_name, &cached)
        })
}

pub(crate) fn scan_library_with_cache(root: &Path, cache: &mut TreeScanCache) -> Vec<LibrarySkill> {
    library_candidates_deduped(root)
        .into_iter()
        .map(|(dir_name, dir, leaf_name)| {
            let cached = cache.scan_tree(&dir, None);
            library_skill_from_cached(&dir_name, &dir, &leaf_name, &cached)
        })
        .collect()
}

/// Scan the library directory recursively up to depth 3 for skill directories
/// (subdirectories containing `SKILL.md`), ordered by relative POSIX path and
/// deduplicated by leaf skill name (first relative path wins). Read-only and
/// tolerant of a missing library.
#[cfg(test)]
pub(crate) fn scan_library(root: &Path) -> Vec<LibrarySkill> {
    scan_library_with_cache(root, &mut TreeScanCache::new())
}

#[derive(Debug, Clone)]
pub(crate) struct InstalledSkill {
    pub name: String,
    pub path: PathBuf,
    pub entry_kind: String,
    pub is_link: bool,
    pub broken_link: bool,
    pub tree_sha256: Option<String>,
    pub est_tokens: usize,
    pub source_path: Option<String>,
    pub canonical_source: Option<PathBuf>,
    pub managed_by_organon: bool,
    pub skill_md: Option<String>,
    pub manifest: BTreeMap<String, (String, u64)>,
}

pub(crate) struct TargetScan {
    pub skills: Vec<InstalledSkill>,
    pub managed: BTreeSet<String>,
    pub read_error: Option<String>,
    pub dir_exists: bool,
    pub canonical_key: String,
    pub canonical_display: String,
}

/// Read `<skills_dir>/.organon-managed.json` (`{"schema":"organon.managed.v1","skills":[...]}`).
pub(crate) fn read_managed(skills_dir: &Path) -> BTreeSet<String> {
    let path = skills_dir.join(".organon-managed.json");
    let Ok(text) = fs::read_to_string(&path) else {
        return BTreeSet::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return BTreeSet::new();
    };
    let mut set = BTreeSet::new();
    if let Some(array) = value.get("skills").and_then(Value::as_array) {
        for item in array {
            if let Some(name) = item.as_str() {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    set.insert(trimmed.to_string());
                }
            }
        }
    }
    set
}

fn build_installed_entry(
    name: &str,
    path: PathBuf,
    info: &links::EntryInfo,
    managed_by_organon: bool,
    cache: &mut TreeScanCache,
) -> InstalledSkill {
    if info.broken {
        return InstalledSkill {
            name: name.to_string(),
            path,
            entry_kind: "broken_link".to_string(),
            is_link: true,
            broken_link: true,
            tree_sha256: None,
            est_tokens: 0,
            source_path: info.raw_link.clone(),
            canonical_source: None,
            managed_by_organon,
            skill_md: None,
            manifest: BTreeMap::new(),
        };
    }
    let cached = cache.scan_tree(&path, info.canonical.as_deref());
    let source_path = if info.is_link {
        info.canonical
            .as_ref()
            .map(|c| links::strip_verbatim_prefix_str(&c.to_string_lossy()))
            .or_else(|| info.raw_link.clone())
    } else {
        None
    };
    InstalledSkill {
        name: name.to_string(),
        path,
        entry_kind: info.entry_kind.clone(),
        is_link: info.is_link,
        broken_link: false,
        tree_sha256: Some(cached.tree_sha256.clone()),
        est_tokens: cached.est_tokens,
        source_path,
        canonical_source: if info.is_link {
            info.canonical.clone()
        } else {
            None
        },
        managed_by_organon,
        skill_md: cached.md_text.clone(),
        manifest: cached.manifest.clone(),
    }
}

pub(crate) fn scan_target_dir_with_cache(
    skills_dir: &Path,
    cache: &mut TreeScanCache,
) -> TargetScan {
    let canonical = crate::hub_types::canonicalize_lenient(skills_dir)
        .unwrap_or_else(|_| skills_dir.to_path_buf());
    let canonical_display = links::strip_verbatim_prefix_str(&canonical.to_string_lossy());
    let canonical_key = if cfg!(windows) {
        canonical_display.to_lowercase()
    } else {
        canonical_display.clone()
    };
    let managed = read_managed(skills_dir);
    let mut scan = TargetScan {
        skills: Vec::new(),
        managed,
        read_error: None,
        dir_exists: false,
        canonical_key,
        canonical_display,
    };
    let meta = match fs::symlink_metadata(skills_dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return scan,
        Err(e) => {
            scan.read_error = Some(format!(
                "unable to inspect target skills directory: {}",
                e.kind()
            ));
            return scan;
        }
    };
    let is_dir = meta.is_dir() || (meta.file_type().is_symlink() && skills_dir.is_dir());
    if !is_dir {
        return scan;
    }
    scan.dir_exists = true;
    let iter = match fs::read_dir(skills_dir) {
        Ok(iter) => iter,
        Err(e) => {
            scan.read_error = Some(format!(
                "unable to read target skills directory: {}",
                e.kind()
            ));
            return scan;
        }
    };
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    for entry in iter {
        match entry {
            Ok(entry) => {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                entries.push((name, entry.path()));
            }
            Err(e) => {
                scan.read_error = Some(format!("unable to read directory entry: {}", e.kind()));
            }
        }
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    for (name, path) in entries {
        let info = links::inspect_entry(&path);
        if info.broken {
            let managed_flag = scan.managed.contains(&name);
            scan.skills.push(build_installed_entry(
                &name,
                path,
                &info,
                managed_flag,
                cache,
            ));
            continue;
        }
        if !info.is_dir || !has_skill_md(&path) {
            continue;
        }
        let managed_flag = scan.managed.contains(&name);
        scan.skills.push(build_installed_entry(
            &name,
            path,
            &info,
            managed_flag,
            cache,
        ));
    }
    scan
}

/// Inspect at most one skill name inside `skills_dir` using the exact filter and
/// construction rules of `scan_target_dir`, without scanning sibling entries.
pub(crate) fn inspect_target_entry(
    skills_dir: &Path,
    name: &str,
    cache: &mut TreeScanCache,
) -> Option<InstalledSkill> {
    if name.starts_with('.') {
        return None;
    }
    let path = skills_dir.join(name);
    let info = links::inspect_entry(&path);
    if !info.exists {
        return None;
    }
    if !info.broken && (!info.is_dir || !has_skill_md(&path)) {
        return None;
    }
    let managed_flag = read_managed(skills_dir).contains(name);
    Some(build_installed_entry(
        name,
        path,
        &info,
        managed_flag,
        cache,
    ))
}

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

fn instruction_path(home: &Path, relative: &str) -> Option<PathBuf> {
    let path = home.join(relative);
    if path.is_file() {
        Some(path)
    } else {
        None
    }
}

/// Read-only discovery of conventional skill directories under `home`.
///
/// Targets are returned only when `skills_dir` currently exists, in a fixed
/// deterministic order. Shared directories (for example `.claude/skills` as a
/// junction to `.agents/skills`) are kept as separate targets so the matrix
/// can display the shared-directory relationship.
pub fn discover_targets(home: &Path) -> Vec<TargetSpec> {
    let mut out = Vec::new();
    let claude_dir = home.join(".claude").join("skills");
    if claude_dir.exists() {
        out.push(TargetSpec {
            id: "claude".to_string(),
            label: "Claude Code".to_string(),
            kind: "claude".to_string(),
            skills_dir: claude_dir,
            instructions_file: instruction_path(home, ".claude/CLAUDE.md"),
            mcp_file: None,
            cloud: false,
        });
    }
    let codex_dir = home.join(".codex").join("skills");
    if codex_dir.exists() {
        out.push(TargetSpec {
            id: "codex".to_string(),
            label: "Codex".to_string(),
            kind: "codex".to_string(),
            skills_dir: codex_dir,
            instructions_file: instruction_path(home, ".codex/AGENTS.md"),
            mcp_file: None,
            cloud: false,
        });
    }
    let agents_dir = home.join(".agents").join("skills");
    if agents_dir.exists() {
        out.push(TargetSpec {
            id: "agents".to_string(),
            label: ".agents".to_string(),
            kind: "agents".to_string(),
            skills_dir: agents_dir,
            instructions_file: None,
            mcp_file: None,
            cloud: false,
        });
    }
    let opencode_candidates = [
        (".opencode/skills", "opencode-skills"),
        (".config/opencode/skills", "opencode-config"),
        (".opencode/skill", "opencode-skill"),
        (".config/opencode/skill", "opencode-config-skill"),
    ];
    let mut opencode_seen_keys: BTreeSet<String> = BTreeSet::new();
    let mut opencode_count = 0usize;
    for (relative, extra_slug) in opencode_candidates {
        let dir = home.join(relative);
        if !dir.exists() {
            continue;
        }
        let key = links::canonical_key(&dir);
        if !opencode_seen_keys.insert(key) {
            continue;
        }
        let id = if opencode_count == 0 {
            "opencode".to_string()
        } else {
            let mut candidate_id = extra_slug.to_string();
            let mut suffix = 2usize;
            while out
                .iter()
                .any(|target: &TargetSpec| target.id == candidate_id)
            {
                candidate_id = format!("{extra_slug}-{suffix}");
                suffix += 1;
            }
            candidate_id
        };
        opencode_count += 1;
        out.push(TargetSpec {
            id,
            label: "OpenCode".to_string(),
            kind: "opencode".to_string(),
            skills_dir: dir,
            instructions_file: None,
            mcp_file: None,
            cloud: false,
        });
    }
    let gemini_config = home.join(".gemini").join("config").join("skills");
    let gemini_plain = home.join(".gemini").join("skills");
    let gemini_dir = if gemini_config.exists() {
        Some(gemini_config)
    } else if gemini_plain.exists() {
        Some(gemini_plain)
    } else {
        None
    };
    if let Some(dir) = gemini_dir {
        out.push(TargetSpec {
            id: "gemini".to_string(),
            label: "Gemini CLI".to_string(),
            kind: "gemini".to_string(),
            skills_dir: dir,
            instructions_file: None,
            mcp_file: None,
            cloud: false,
        });
    }
    let cursor_dir = home.join(".cursor").join("skills");
    if cursor_dir.exists() {
        out.push(TargetSpec {
            id: "cursor".to_string(),
            label: "Cursor".to_string(),
            kind: "cursor".to_string(),
            skills_dir: cursor_dir,
            instructions_file: None,
            mcp_file: None,
            cloud: false,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Library audit + matrix
// ---------------------------------------------------------------------------

fn is_error_finding(code: &str) -> bool {
    matches!(
        code,
        "skill_md_missing"
            | "skill_md_unreadable"
            | "invalid_utf8"
            | "frontmatter_missing"
            | "frontmatter_unterminated"
            | "name_missing"
            | "invalid_name"
            | "name_mismatch"
            | "description_missing"
            | "license_missing"
            | "link_escapes"
            | "link_not_portable"
            | "digest_error"
            | "audit_unavailable"
    )
}

pub(crate) fn audit_object(
    root: &Path,
    skill_dir_name: &str,
    digest_error: Option<&String>,
) -> Value {
    let mut errors = 0usize;
    let mut warnings = 0usize;
    let mut findings_json: Vec<Value> = Vec::new();
    if let Some(err) = digest_error {
        errors += 1;
        findings_json.push(json!({"code": "digest_error", "level": "error", "message": err}));
    }
    let audit_result =
        crate::skill_audit::audit_findings_only(root, skill_dir_name).or_else(|err| {
            if err.code != "sandbox_violation" {
                return Err(err);
            }
            // Symlinked library entries may resolve outside `root`; audit them via
            // their canonical parent directory so `name == folder` checks still work.
            let resolved = root
                .join(skill_dir_name)
                .canonicalize()
                .map_err(|_| err.clone())?;
            let parent = resolved.parent().ok_or_else(|| err.clone())?;
            let leaf = resolved
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| err.clone())?;
            crate::skill_audit::audit_findings_only(parent, leaf)
        });
    match audit_result {
        Ok(envelope) => {
            if let Some(array) = envelope.get("findings").and_then(Value::as_array) {
                for finding in array {
                    let code = finding
                        .get("code")
                        .and_then(Value::as_str)
                        .unwrap_or("finding");
                    let detail = finding.get("detail").and_then(Value::as_str).unwrap_or("");
                    let line = finding.get("line").and_then(Value::as_u64);
                    let level = if is_error_finding(code) {
                        errors += 1;
                        "error"
                    } else {
                        warnings += 1;
                        "warn"
                    };
                    let message = match line {
                        Some(number) => format!("line {number}: {detail}"),
                        None => detail.to_string(),
                    };
                    findings_json.push(json!({
                        "code": code,
                        "level": level,
                        "message": message,
                    }));
                }
            }
        }
        Err(err) => {
            errors += 1;
            findings_json.push(json!({
                "code": "audit_unavailable",
                "level": "error",
                "message": err.message,
            }));
        }
    }
    let status = if errors > 0 {
        "error"
    } else if warnings > 0 {
        "warn"
    } else {
        "ok"
    };
    json!({
        "status": status,
        "errors": errors,
        "warnings": warnings,
        "findings": findings_json,
    })
}

fn tokenize_description(text: &str) -> BTreeSet<String> {
    const STOPWORDS: [&str; 34] = [
        "with", "from", "that", "this", "skill", "skills", "agent", "agents", "into", "your",
        "have", "will", "used", "using", "when", "then", "they", "them", "their", "about", "also",
        "only", "some", "such", "more", "most", "each", "other", "than", "been", "being", "were",
        "what", "which",
    ];
    let mut tokens = BTreeSet::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            current.extend(ch.to_lowercase());
        } else if !current.is_empty() {
            if current.chars().count() >= 4 && !STOPWORDS.contains(&current.as_str()) {
                tokens.insert(current.clone());
            }
            current.clear();
        }
    }
    if !current.is_empty() && current.chars().count() >= 4 && !STOPWORDS.contains(&current.as_str())
    {
        tokens.insert(current);
    }
    tokens
}

fn build_conflicts(library: &[LibrarySkill]) -> Vec<Value> {
    let mut conflicts: Vec<Value> = Vec::new();
    for skill in library {
        if let Some(frontmatter_name) = &skill.frontmatter_name {
            if frontmatter_name != &skill.name {
                conflicts.push(json!({
                    "type": "name_mismatch",
                    "skills": [skill.name],
                    "detail": format!(
                        "Frontmatter name '{}' differs from folder name '{}' — static heuristic only",
                        frontmatter_name, skill.name
                    ),
                }));
            }
        }
    }
    let token_sets: Vec<(&str, BTreeSet<String>)> = library
        .iter()
        .filter_map(|skill| {
            let tokens = tokenize_description(&skill.description);
            if tokens.is_empty() {
                None
            } else {
                Some((skill.name.as_str(), tokens))
            }
        })
        .collect();
    for left in 0..token_sets.len() {
        for right in (left + 1)..token_sets.len() {
            let (left_name, left_tokens) = &token_sets[left];
            let (right_name, right_tokens) = &token_sets[right];
            let intersection = left_tokens.intersection(right_tokens).count();
            let union = left_tokens.len() + right_tokens.len() - intersection;
            if union == 0 {
                continue;
            }
            let jaccard = intersection as f64 / union as f64;
            if jaccard >= 0.45 {
                conflicts.push(json!({
                    "type": "description_overlap",
                    "skills": [left_name, right_name],
                    "detail": format!(
                        "Static description keyword overlap (Jaccard {jaccard:.2}) — heuristic only, not model behavior"
                    ),
                }));
            }
        }
    }
    conflicts
}

fn matrix_cell(
    target: &TargetSpec,
    skill: &InstalledSkill,
    scan_index: usize,
    library: Option<&LibrarySkill>,
    shared_with: &[String],
    source_shared: &BTreeMap<(usize, String), Vec<String>>,
) -> Value {
    let shared_source = source_shared.get(&(scan_index, skill.name.clone()));
    let (status, glyph, detail): (&str, &str, String) = if target.cloud {
        if skill.broken_link {
            (
                "broken_link",
                "!",
                "Broken link — target missing".to_string(),
            )
        } else {
            (
                "exported_unverified",
                "↗",
                "Exported to staging mirror · Not verified in cloud app".to_string(),
            )
        }
    } else if skill.broken_link {
        (
            "broken_link",
            "!",
            "Broken link — target missing".to_string(),
        )
    } else if let Some(lib) = library {
        if skill.tree_sha256.as_deref() == Some(lib.tree_sha256.as_str()) {
            if skill.is_link {
                let mut detail = "Active · Link to shared source".to_string();
                if let Some(others) = shared_source {
                    if !others.is_empty() {
                        detail =
                            format!("Active · Linked (shared source with {})", others.join(", "));
                    }
                }
                if !shared_with.is_empty() {
                    detail = format!(
                        "{detail} · Shared directory with {}",
                        shared_with.join(", ")
                    );
                }
                ("linked_shared", "⛓", detail)
            } else if !shared_with.is_empty() {
                (
                    "linked_shared",
                    "⛓",
                    format!("Active · Shared directory with {}", shared_with.join(", ")),
                )
            } else {
                ("synced", "●", "Active · Matches library".to_string())
            }
        } else if skill.is_link {
            ("drifted", "◐", "Linked to different content".to_string())
        } else {
            (
                "drifted",
                "◐",
                "Outdated / modified vs. library version".to_string(),
            )
        }
    } else {
        (
            "not_in_library",
            "•",
            "Installed on target · Not in current library".to_string(),
        )
    };
    let entry_kind = if skill.broken_link {
        json!("broken_link")
    } else {
        json!(skill.entry_kind)
    };
    json!({
        "status": status,
        "glyph": glyph,
        "entry_kind": entry_kind,
        "detail": detail,
        "in_selection": true,
    })
}

/// Matrix across library skills and target harnesses, including link topology
/// and token estimates. Read-only: never writes and never requires targets to
/// live inside `allowed_roots`.
pub fn matrix(ctx: &HubContext) -> Result<Value, ToolError> {
    let mut cache = TreeScanCache::new();
    let library = scan_library_with_cache(&ctx.library_dir, &mut cache);
    let lib_map: BTreeMap<String, &LibrarySkill> = library
        .iter()
        .map(|skill| (skill.name.clone(), skill))
        .collect();
    let targets = ctx.targets();
    let scans: Vec<TargetScan> = targets
        .iter()
        .map(|target| scan_target_dir_with_cache(&target.skills_dir, &mut cache))
        .collect();

    // Shared skills_dir groups (canonical directory aliases, e.g. junction to .agents/skills).
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, scan) in scans.iter().enumerate() {
        groups
            .entry(scan.canonical_key.clone())
            .or_default()
            .push(index);
    }
    let mut shared_with: Vec<Vec<String>> = vec![Vec::new(); scans.len()];
    let mut shared_directories: Vec<Value> = Vec::new();
    for (index, scan) in scans.iter().enumerate() {
        let members = &groups[&scan.canonical_key];
        if members.len() >= 2 && members[0] == index {
            let ids: Vec<String> = members.iter().map(|&i| targets[i].id.clone()).collect();
            for &member in members {
                shared_with[member] = ids
                    .iter()
                    .filter(|id| **id != targets[member].id)
                    .cloned()
                    .collect();
            }
            shared_directories.push(json!({
                "canonical": scan.canonical_display,
                "targets": ids,
                "note": "Editing or removing in one affects the other.",
            }));
        }
    }

    // Shared source groups: linked skill entries in different non-aliased
    // target skills_dirs resolving to the same canonical source directory.
    let mut source_groups: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    for (index, scan) in scans.iter().enumerate() {
        for skill in &scan.skills {
            if skill.is_link && !skill.broken_link {
                if let Some(canonical) = &skill.canonical_source {
                    let display = links::strip_verbatim_prefix_str(&canonical.to_string_lossy());
                    let key = if cfg!(windows) {
                        display.to_lowercase()
                    } else {
                        display
                    };
                    source_groups
                        .entry(key)
                        .or_default()
                        .push((index, skill.name.clone()));
                }
            }
        }
    }
    let mut source_shared: BTreeMap<(usize, String), Vec<String>> = BTreeMap::new();
    for entries in source_groups.values() {
        if entries.len() < 2 {
            continue;
        }
        for (index, name) in entries {
            let others: BTreeSet<String> = entries
                .iter()
                .filter(|(other_index, _)| {
                    scans[*other_index].canonical_key != scans[*index].canonical_key
                })
                .map(|(other_index, _)| targets[*other_index].id.clone())
                .collect();
            if !others.is_empty() {
                source_shared.insert(
                    (*index, name.clone()),
                    others.into_iter().collect::<Vec<String>>(),
                );
            }
        }
    }

    let mut library_json: Vec<Value> = Vec::new();
    let mut static_audit_warnings: usize = 0;
    for skill in &library {
        let audit = cache.audit_cached(
            &ctx.library_dir,
            &skill.dir_name,
            skill.digest_error.as_ref(),
        );
        static_audit_warnings +=
            audit.get("warnings").and_then(Value::as_u64).unwrap_or(0) as usize;
        library_json.push(json!({
            "name": skill.name,
            "dir_name": skill.dir_name,
            "description": skill.description,
            "tree_sha256": skill.tree_sha256,
            "files_count": skill.files_count,
            "size_bytes": skill.size_bytes,
            "est_tokens": skill.est_tokens,
            "est_desc_tokens": skill.est_desc_tokens,
            "audit": audit,
            "est_tokens_basis": "SKILL.md bytes / 4 (rough heuristic)",
        }));
    }

    let mut all_names: BTreeSet<String> = lib_map.keys().cloned().collect();
    let mut targets_json: Vec<Value> = Vec::new();
    let mut cells: Vec<BTreeMap<String, Value>> = Vec::new();
    for (index, (target, scan)) in targets.iter().zip(scans.iter()).enumerate() {
        let mut skill_jsons: Vec<Value> = Vec::new();
        let mut tokens_total: u64 = 0;
        let mut cell_map: BTreeMap<String, Value> = BTreeMap::new();
        for skill in &scan.skills {
            all_names.insert(skill.name.clone());
            tokens_total += skill.est_tokens as u64;
            skill_jsons.push(json!({
                "name": skill.name,
                "tree_sha256": skill.tree_sha256,
                "entry_kind": skill.entry_kind,
                "is_link": skill.is_link,
                "source_path": skill.source_path,
                "broken_link": skill.broken_link,
                "managed_by_organon": skill.managed_by_organon,
            }));
            let library_skill = lib_map.get(&skill.name).copied();
            let cell = matrix_cell(
                target,
                skill,
                index,
                library_skill,
                &shared_with[index],
                &source_shared,
            );
            cell_map.insert(skill.name.clone(), cell);
        }
        let mut target_json = Map::new();
        target_json.insert("id".to_string(), json!(target.id));
        target_json.insert("label".to_string(), json!(target.label));
        target_json.insert("kind".to_string(), json!(target.kind));
        target_json.insert("cloud".to_string(), json!(target.cloud));
        target_json.insert("mounted_count".to_string(), json!(scan.skills.len()));
        target_json.insert("est_tokens_total".to_string(), json!(tokens_total));
        target_json.insert("token_budget_est".to_string(), json!(TOKEN_BUDGET_EST));
        target_json.insert(
            "install_dir_label".to_string(),
            json!(links::strip_verbatim_prefix_str(
                &target.skills_dir.to_string_lossy()
            )),
        );
        target_json.insert("skills".to_string(), Value::Array(skill_jsons));
        target_json.insert(
            "shared_directories_with".to_string(),
            json!(shared_with[index]),
        );
        if let Some(error) = &scan.read_error {
            target_json.insert("read_error".to_string(), json!(error));
        }
        targets_json.push(Value::Object(target_json));
        cells.push(cell_map);
    }

    let mut matrix_rows: Vec<Value> = Vec::new();
    let mut updates_pending: usize = 0;
    let mut drifted_rows: usize = 0;
    let mut broken_links: usize = 0;
    for name in &all_names {
        let in_library = lib_map.contains_key(name);
        let mut per_target = Map::new();
        let mut row_drifted = false;
        let mut row_broken = false;
        for (index, target) in targets.iter().enumerate() {
            let cell = cells[index].get(name).cloned().unwrap_or_else(|| {
                json!({
                    "status": "missing",
                    "glyph": "○",
                    "entry_kind": Value::Null,
                    "detail": "Not installed",
                    "in_selection": false,
                })
            });
            let status = cell
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("missing");
            if status == "drifted" {
                row_drifted = true;
            }
            if status == "broken_link" {
                row_broken = true;
                broken_links += 1;
            }
            per_target.insert(target.id.clone(), cell);
        }
        if row_drifted {
            updates_pending += 1;
        }
        if row_drifted || row_broken {
            drifted_rows += 1;
        }
        matrix_rows.push(json!({
            "name": name,
            "in_library": in_library,
            "per_target": Value::Object(per_target),
        }));
    }

    let conflicts = build_conflicts(&library);
    let conflicts_count = conflicts.len();
    let summary = json!({
        "library_count": library.len(),
        "target_count": scans.len(),
        "updates_pending": updates_pending,
        "drifted": drifted_rows,
        "broken_links": broken_links,
        "conflicts_count": conflicts_count,
        "static_audit_warnings": static_audit_warnings,
        "est_tokens_note": EST_TOKENS_NOTE,
    });

    Ok(json!({
        "library": library_json,
        "targets": targets_json,
        "matrix_rows": matrix_rows,
        "shared_directories": shared_directories,
        "conflicts": conflicts,
        "summary": summary,
    }))
}

// ---------------------------------------------------------------------------
// Skill detail
// ---------------------------------------------------------------------------

/// Detect local absolute-path dependencies in script text without returning
/// any matched path string.
pub(crate) fn text_has_local_path(text: &str) -> bool {
    for pattern in [
        concat!("/", "Users", "/"),
        concat!("/", "home", "/"),
        concat!("~", "/"),
        "$HOME",
        "%USERPROFILE%",
    ] {
        if text.contains(pattern) {
            return true;
        }
    }
    let bytes = text.as_bytes();
    if bytes.len() < 3 {
        return false;
    }
    for index in 1..bytes.len() - 1 {
        if bytes[index] == b':' && (bytes[index + 1] == b'\\' || bytes[index + 1] == b'/') {
            let prev = bytes[index - 1];
            if prev.is_ascii_alphabetic() {
                let before = if index >= 2 { bytes[index - 2] } else { b' ' };
                if !before.is_ascii_alphanumeric() {
                    return true;
                }
            }
        }
    }
    false
}

fn extract_compat_report(report: &Value, name: &str) -> Option<Value> {
    let per_skill = report.get("per_skill").and_then(Value::as_array)?;
    let entry = per_skill
        .iter()
        .find(|item| item.get("name").and_then(Value::as_str) == Some(name))
        .or_else(|| per_skill.first())?;
    let targets = entry.get("targets")?.as_object()?;
    let local = targets
        .get("local_harness")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let cloud = targets
        .get("cloud_code_execution")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let chat = targets
        .get("chat_only")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let mut degradations: Vec<Value> = Vec::new();
    if let Some(array) = report.get("degradations").and_then(Value::as_array) {
        for item in array {
            if let Some(skill) = item.get("skill").and_then(Value::as_str) {
                if skill != name {
                    continue;
                }
            }
            degradations.push(json!({
                "target_class": item.get("target_class").cloned().unwrap_or(json!("chat_only")),
                "item": item.get("item").cloned().unwrap_or(Value::Null),
                "reason_code": item.get("reason_code").cloned().unwrap_or(json!("degraded")),
                "detail": item.get("detail").cloned().unwrap_or(json!("")),
            }));
        }
    }
    Some(json!({
        "local_harness": local,
        "cloud_code_execution": cloud,
        "chat_only": chat,
        "degradations": degradations,
    }))
}

fn compatibility_fallback(scripts: &[String], reference_files: &[String]) -> Value {
    let has_scripts = !scripts.is_empty();
    let cloud = if has_scripts { "partial" } else { "full" };
    let chat = if has_scripts || !reference_files.is_empty() {
        "partial"
    } else {
        "full"
    };
    let mut degradations: Vec<Value> = Vec::new();
    if let Some(first_script) = scripts.first() {
        degradations.push(json!({
            "target_class": "cloud_code_execution",
            "item": first_script,
            "reason_code": "scripts_may_be_unavailable",
            "detail": "Uploaded cloud skills may not execute local scripts.",
        }));
        degradations.push(json!({
            "target_class": "chat_only",
            "item": first_script,
            "reason_code": "scripts_not_executable",
            "detail": "Chat-only surfaces cannot execute bundled scripts.",
        }));
    }
    if let Some(first_reference) = reference_files.first() {
        if !has_scripts {
            degradations.push(json!({
                "target_class": "chat_only",
                "item": first_reference,
                "reason_code": "references_not_inlined",
                "detail": "Reference files are not automatically inlined in chat-only surfaces.",
            }));
        }
    }
    json!({
        "local_harness": "full",
        "cloud_code_execution": cloud,
        "chat_only": chat,
        "degradations": degradations,
    })
}

fn compatibility_for(
    ctx: &HubContext,
    name: &str,
    scripts: &[String],
    reference_files: &[String],
) -> Value {
    if let Ok(report) = crate::compiler::compat_report(ctx, &[name.to_string()]) {
        if let Some(value) = extract_compat_report(&report, name) {
            return value;
        }
    }
    compatibility_fallback(scripts, reference_files)
}

/// Detailed inspector payload for one library or installed skill.
pub fn skill_detail(ctx: &HubContext, name: &str) -> Result<Value, ToolError> {
    let name = name.trim();
    if !links::is_safe_component(name) {
        return Err(ToolError::invalid("invalid skill name"));
    }
    let mut cache = TreeScanCache::new();
    let lib_skill = find_library_skill_by_leaf(&ctx.library_dir, name, &mut cache);
    let targets = ctx.targets();
    // Only inspect the requested skill entry on each target rather than hashing
    // every installed skill directory in every harness.
    let target_canonical_keys: Vec<String> = targets
        .iter()
        .map(|target| links::canonical_key(&target.skills_dir))
        .collect();
    let entries_per_target: Vec<Option<InstalledSkill>> = targets
        .iter()
        .map(|target| inspect_target_entry(&target.skills_dir, name, &mut cache))
        .collect();
    let mut source_dir: Option<PathBuf> = lib_skill.as_ref().map(|skill| skill.dir.clone());
    if source_dir.is_none() {
        for entry in entries_per_target.iter().flatten() {
            if !entry.broken_link {
                source_dir = Some(entry.path.clone());
                break;
            }
        }
    }
    let Some(source_dir) = source_dir else {
        return Err(ToolError::not_found(format!("skill not found: {name}")));
    };
    let (manifest, tree_sha256, files_count, est_tokens, md_text) = match &lib_skill {
        Some(lib) => (
            lib.manifest.clone(),
            lib.tree_sha256.clone(),
            lib.files_count,
            lib.est_tokens,
            lib.skill_md.clone().unwrap_or_default(),
        ),
        None => {
            let cached = cache.scan_tree(&source_dir, None);
            (
                cached.manifest.clone(),
                cached.tree_sha256.clone(),
                cached.files_count,
                cached.est_tokens,
                cached.md_text.clone().unwrap_or_default(),
            )
        }
    };
    let frontmatter = parse_frontmatter_info(&md_text);
    let description = frontmatter.description.unwrap_or_default();
    let scripts: Vec<String> = manifest
        .keys()
        .filter(|relative| relative.starts_with("scripts/"))
        .cloned()
        .collect();
    let reference_files: Vec<String> = manifest
        .keys()
        .filter(|relative| relative.starts_with("references/"))
        .cloned()
        .collect();
    let has_local_paths = scripts.iter().any(|relative| {
        fs::read(source_dir.join(relative))
            .map(|bytes| text_has_local_path(&String::from_utf8_lossy(&bytes)))
            .unwrap_or(false)
    });
    let capabilities = json!({
        "has_scripts": !scripts.is_empty(),
        "scripts": scripts,
        "has_references": !reference_files.is_empty(),
        "reference_files": reference_files,
        "has_local_paths": has_local_paths,
    });
    let compatibility = compatibility_for(ctx, name, &scripts, &reference_files);

    // Shared directory groups + shared link source for this skill.
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, key) in target_canonical_keys.iter().enumerate() {
        groups.entry(key.clone()).or_default().push(index);
    }
    let mut shared_with: Vec<Vec<String>> = vec![Vec::new(); targets.len()];
    for (index, key) in target_canonical_keys.iter().enumerate() {
        let members = &groups[key];
        if members.len() >= 2 {
            shared_with[index] = members
                .iter()
                .filter(|&&member| member != index)
                .map(|&member| targets[member].id.clone())
                .collect();
        }
    }
    let mut source_groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, entry_opt) in entries_per_target.iter().enumerate() {
        if let Some(entry) = entry_opt
            .as_ref()
            .filter(|entry| entry.is_link && !entry.broken_link)
        {
            if let Some(canonical) = &entry.canonical_source {
                let display = links::strip_verbatim_prefix_str(&canonical.to_string_lossy());
                let key = if cfg!(windows) {
                    display.to_lowercase()
                } else {
                    display
                };
                source_groups.entry(key).or_default().push(index);
            }
        }
    }
    let mut source_shared: Vec<Vec<String>> = vec![Vec::new(); targets.len()];
    for members in source_groups.values() {
        if members.len() < 2 {
            continue;
        }
        for &index in members {
            let others: BTreeSet<String> = members
                .iter()
                .filter(|&&other| target_canonical_keys[other] != target_canonical_keys[index])
                .map(|&other| targets[other].id.clone())
                .collect();
            source_shared[index] = others.into_iter().collect();
        }
    }

    let mut target_infos: Vec<Value> = Vec::new();
    for (index, target) in targets.iter().enumerate() {
        let entry = entries_per_target[index].as_ref();
        let (status, state_label, entry_kind, source_path): (&str, &str, Value, Value) = match entry
        {
            None => ("missing", "Not installed", Value::Null, Value::Null),
            Some(entry) if entry.broken_link => (
                "broken_link",
                "Broken link",
                json!("broken_link"),
                json!(entry.source_path),
            ),
            Some(entry) if target.cloud => (
                "exported_unverified",
                "Exported · Unverified",
                json!(entry.entry_kind),
                json!(entry.source_path),
            ),
            Some(entry) if lib_skill.is_none() => (
                "not_in_library",
                "Installed · Not in library",
                json!(entry.entry_kind),
                json!(entry.source_path),
            ),
            Some(entry) => {
                let hash_matches = lib_skill
                    .as_ref()
                    .map(|skill| entry.tree_sha256.as_deref() == Some(skill.tree_sha256.as_str()))
                    .unwrap_or(false);
                if !hash_matches {
                    (
                        "drifted",
                        "Outdated",
                        json!(entry.entry_kind),
                        json!(entry.source_path),
                    )
                } else if entry.is_link
                    || !shared_with[index].is_empty()
                    || !source_shared[index].is_empty()
                {
                    (
                        "linked_shared",
                        "Active · Shared",
                        json!(entry.entry_kind),
                        json!(entry.source_path),
                    )
                } else {
                    (
                        "synced",
                        "Active",
                        json!(entry.entry_kind),
                        json!(entry.source_path),
                    )
                }
            }
        };
        let source_label: Value = source_path
            .as_str()
            .map(|s| Value::String(home_shortened_label(s)))
            .unwrap_or(Value::Null);
        target_infos.push(json!({
            "id": target.id,
            "label": target.label,
            "status": status,
            "state_label": state_label,
            "entry_kind": entry_kind,
            "source_path": source_path,
            "source_label": source_label,
        }));
    }

    let audit = match &lib_skill {
        Some(skill) => audit_object(
            &ctx.library_dir,
            &skill.dir_name,
            skill.digest_error.as_ref(),
        ),
        None => {
            let mut value = json!({"status": "ok", "errors": 0, "warnings": 0, "findings": []});
            for (index, target) in targets.iter().enumerate() {
                let has_entry = entries_per_target[index]
                    .as_ref()
                    .map(|entry| entry.name == name && !entry.broken_link)
                    .unwrap_or(false);
                if has_entry && target.skills_dir.is_dir() {
                    value = audit_object(&target.skills_dir, name, None);
                    break;
                }
            }
            value
        }
    };

    Ok(json!({
        "name": name,
        "description": description,
        "tree_sha256": tree_sha256,
        "params_tokens": est_tokens,
        "est_tokens": est_tokens,
        "files_count": files_count,
        "capabilities": capabilities,
        "compatibility": compatibility,
        "targets": target_infos,
        "audit": audit,
        "compatibility_note": COMPATIBILITY_NOTE,
    }))
}

// ---------------------------------------------------------------------------
// Collections
// ---------------------------------------------------------------------------

fn validate_collection_name(name: &str) -> Result<String, ToolError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 50 {
        return Err(ToolError::invalid(
            "collection name must be 1..=50 characters",
        ));
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
        return Err(ToolError::invalid(
            "collection name must not contain path separators or '..'",
        ));
    }
    let valid = trimmed
        .chars()
        .all(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_'));
    if !valid {
        return Err(ToolError::invalid(
            "collection name may contain letters, digits, spaces, hyphens and underscores only",
        ));
    }
    Ok(trimmed.to_string())
}

fn default_collections(ctx: &HubContext) -> Vec<Value> {
    let all: Vec<String> = library_candidates_deduped(&ctx.library_dir)
        .into_iter()
        .map(|(_, _, leaf_name)| leaf_name)
        .collect();
    let mut list = vec![json!({
        "name": "Full Library",
        "description": "All skills in the library",
        "skills": all,
    })];
    if all.len() >= 2 {
        list.push(json!({
            "name": "Minimal",
            "description": "Small context bundle (first two skills)",
            "skills": all[..2].to_vec(),
        }));
    }
    list
}

fn read_collections_file(ctx: &HubContext) -> Result<Option<Vec<Value>>, ToolError> {
    let path = ctx.collections_file();
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(ToolError::io(format!(
                "unable to read collections file: {}",
                e.kind()
            )))
        }
    };
    let value: Value = serde_json::from_str(&text)
        .map_err(|_| ToolError::io("collections file is not valid JSON"))?;
    let raw = value
        .get("collections")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())
        .ok_or_else(|| ToolError::io("collections file must contain a 'collections' array"))?;
    let mut out: Vec<Value> = Vec::new();
    for item in raw {
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        let description = item
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut skills: Vec<String> = Vec::new();
        if let Some(array) = item.get("skills").and_then(Value::as_array) {
            for skill in array {
                if let Some(text) = skill.as_str() {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        skills.push(trimmed.to_string());
                    }
                }
            }
        }
        out.push(json!({"name": name, "description": description, "skills": skills}));
    }
    Ok(Some(out))
}

fn current_collections(ctx: &HubContext) -> Result<Vec<Value>, ToolError> {
    match read_collections_file(ctx)? {
        Some(list) => Ok(list),
        None => Ok(default_collections(ctx)),
    }
}

fn write_collections(ctx: &HubContext, list: &[Value]) -> Result<(), ToolError> {
    let value = json!({"collections": list});
    let mut bytes = serde_json::to_vec_pretty(&value)
        .map_err(|e| ToolError::io(format!("unable to serialize collections: {e}")))?;
    bytes.push(b'\n');
    crate::hub_types::atomic_write_bytes(&ctx.collections_file(), &bytes)
}

/// Collections / profiles. Falls back to deterministic defaults computed from
/// current library skill names when `.organon/collections.json` is absent.
pub fn list_collections(ctx: &HubContext) -> Result<Value, ToolError> {
    let list = current_collections(ctx)?;
    Ok(json!({"collections": list}))
}

/// Upsert a collection and persist `.organon/collections.json`.
pub fn save_collection(ctx: &HubContext, body: &Value) -> Result<Value, ToolError> {
    let object = body
        .as_object()
        .ok_or_else(|| ToolError::invalid("collection body must be a JSON object"))?;
    let raw_name = object
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::invalid("collection 'name' is required"))?;
    let name = validate_collection_name(raw_name)?;
    let description = object
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let raw_skills = object
        .get("skills")
        .and_then(Value::as_array)
        .ok_or_else(|| ToolError::invalid("collection 'skills' must be an array of strings"))?;
    let mut skills: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for item in raw_skills {
        let text = item
            .as_str()
            .ok_or_else(|| ToolError::invalid("collection 'skills' must be an array of strings"))?
            .trim();
        if text.is_empty() {
            continue;
        }
        if seen.insert(text.to_string()) {
            skills.push(text.to_string());
        }
    }
    let mut list = current_collections(ctx)?;
    let entry = json!({"name": name, "description": description, "skills": skills});
    if let Some(existing) = list
        .iter_mut()
        .find(|item| item.get("name").and_then(Value::as_str) == Some(name.as_str()))
    {
        *existing = entry;
    } else {
        list.push(entry);
    }
    write_collections(ctx, &list)?;
    Ok(json!({"collections": list}))
}

/// Remove a collection by name and persist the remaining list.
pub fn delete_collection(ctx: &HubContext, name: &str) -> Result<Value, ToolError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ToolError::invalid("collection 'name' is required"));
    }
    let mut list = current_collections(ctx)?;
    let before = list.len();
    list.retain(|item| item.get("name").and_then(Value::as_str) != Some(name));
    if list.len() == before {
        return Err(ToolError::not_found(format!(
            "collection not found: {name}"
        )));
    }
    write_collections(ctx, &list)?;
    Ok(json!({"collections": list}))
}

// ---------------------------------------------------------------------------
// Targets
// ---------------------------------------------------------------------------

/// Persist `list` to `<workspace>/.organon/targets.json` and update the
/// in-memory target list. (Avoids `HubContext::set_targets`, whose write guard
/// would be held while re-reading the lock.)
pub fn update_targets(ctx: &HubContext, list: Vec<TargetSpec>) -> Result<(), ToolError> {
    let value = json!({ "targets": &list });
    let mut bytes = serde_json::to_vec_pretty(&value)
        .map_err(|e| ToolError::io(format!("unable to serialize targets: {e}")))?;
    bytes.push(b'\n');
    crate::hub_types::atomic_write_bytes(&ctx.targets_file(), &bytes)?;
    let mut guard = ctx
        .targets
        .write()
        .map_err(|_| ToolError::new("lock_poisoned", "target list lock poisoned"))?;
    *guard = list;
    Ok(())
}

fn path_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// Shared state payload returned by `/api/state` and target mutations.
pub fn state_value(ctx: &HubContext) -> Result<Value, ToolError> {
    let collections = list_collections(ctx)?;
    let collections_array = collections
        .get("collections")
        .cloned()
        .unwrap_or_else(|| json!([]));
    Ok(json!({
        "workspace_label": path_label(&ctx.workspace_dir),
        "library_label": path_label(&ctx.library_dir),
        "targets": ctx.targets(),
        "collections": collections_array,
    }))
}

const KNOWN_TARGET_KINDS: [&str; 9] = [
    "claude",
    "codex",
    "opencode",
    "gemini",
    "cursor",
    "agents",
    "custom",
    "cloud_claude",
    "chatgpt",
];

fn optional_path_field(
    value: Option<&Value>,
    workspace: &Path,
    field: &str,
) -> Result<Option<PathBuf>, ToolError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let path = PathBuf::from(trimmed);
            Ok(Some(if path.is_absolute() {
                path
            } else {
                workspace.join(path)
            }))
        }
        Some(_) => Err(ToolError::invalid(format!(
            "'{field}' must be a string path"
        ))),
    }
}

/// Create or update a target configuration. `skills_dir` must resolve inside
/// `ctx.allowed_roots`; relative paths resolve against `ctx.workspace_dir`.
/// Never creates or modifies target directories on disk.
pub fn save_target(ctx: &HubContext, body: &Value) -> Result<Value, ToolError> {
    let object = body
        .as_object()
        .ok_or_else(|| ToolError::invalid("target body must be a JSON object"))?;
    let id = object
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !links::is_target_slug(id) {
        return Err(ToolError::invalid(
            "target 'id' must match [a-z0-9][a-z0-9-]* (max 50 characters)",
        ));
    }
    let label = object
        .get("label")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(id)
        .to_string();
    let kind = object
        .get("kind")
        .and_then(Value::as_str)
        .map(|text| text.trim().to_ascii_lowercase())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "custom".to_string());
    if !KNOWN_TARGET_KINDS.contains(&kind.as_str()) {
        return Err(ToolError::invalid(format!("unknown target kind '{kind}'")));
    }
    let default_cloud = kind == "cloud_claude" || kind == "chatgpt";
    let cloud = match object.get("cloud") {
        None | Some(Value::Null) => default_cloud,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err(ToolError::invalid("'cloud' must be a boolean")),
    };
    let raw_dir = object
        .get("skills_dir")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let skills_path = if raw_dir.is_empty() {
        if cloud {
            ctx.workspace_dir
                .join(".organon")
                .join("cloud-exports")
                .join(id)
                .join("skills")
        } else {
            return Err(ToolError::invalid(
                "'skills_dir' is required for local targets",
            ));
        }
    } else {
        let path = PathBuf::from(raw_dir);
        if path.is_absolute() {
            path
        } else {
            ctx.workspace_dir.join(path)
        }
    };
    if let Ok(meta) = fs::metadata(&skills_path) {
        if !meta.is_dir() {
            return Err(ToolError::invalid(
                "'skills_dir' must be a directory, not a file",
            ));
        }
    }
    let canonical = ctx.ensure_allowed(&skills_path)?;
    let skills_dir = links::strip_verbatim_prefix(&canonical);
    let instructions_file = optional_path_field(
        object.get("instructions_file"),
        &ctx.workspace_dir,
        "instructions_file",
    )?;
    let mcp_file = optional_path_field(object.get("mcp_file"), &ctx.workspace_dir, "mcp_file")?;
    let spec = TargetSpec {
        id: id.to_string(),
        label,
        kind,
        skills_dir,
        instructions_file,
        mcp_file,
        cloud,
    };
    let mut list = ctx.targets();
    if let Some(existing) = list.iter_mut().find(|target| target.id == spec.id) {
        *existing = spec;
    } else {
        list.push(spec);
    }
    update_targets(ctx, list)?;
    state_value(ctx)
}

/// Remove a target from the configuration list. Never deletes files in
/// `skills_dir` on disk.
pub fn delete_target(ctx: &HubContext, id: &str) -> Result<Value, ToolError> {
    let id = id.trim();
    if id.is_empty() {
        return Err(ToolError::invalid("target 'id' is required"));
    }
    let list = ctx.targets();
    let filtered: Vec<TargetSpec> = list.into_iter().filter(|target| target.id != id).collect();
    update_targets(ctx, filtered)?;
    state_value(ctx)
}

/// Discover harness directories under `home` and merge targets whose canonical
/// `skills_dir` is not already present. Persists `targets.json` and returns the
/// state payload.
pub fn merge_discovered_targets(ctx: &HubContext, home: &Path) -> Result<Value, ToolError> {
    let mut list = ctx.targets();
    let mut seen: BTreeSet<String> = list
        .iter()
        .map(|target| links::canonical_key(&target.skills_dir))
        .collect();
    for discovered in discover_targets(home) {
        let key = links::canonical_key(&discovered.skills_dir);
        if !seen.insert(key) {
            continue;
        }
        let mut id = discovered.id.clone();
        let mut suffix = 2usize;
        while list.iter().any(|target| target.id == id) {
            id = format!("{}-{suffix}", discovered.id);
            suffix += 1;
        }
        let mut spec = discovered;
        spec.id = id;
        list.push(spec);
    }
    update_targets(ctx, list)?;
    state_value(ctx)
}

// ---------------------------------------------------------------------------
// Pure toggle apply
// ---------------------------------------------------------------------------

/// Plan a toggle request and apply only non-noop plans (`POST /api/toggle`).
/// When there is nothing to add, update or remove, no empty transaction is written.
pub fn toggle_apply(ctx: &HubContext, req: &Value) -> Result<Value, ToolError> {
    let planned = plan(ctx, req)?;
    let summary = planned.get("summary").cloned().unwrap_or_else(|| json!({}));
    let effective: u64 = ["add", "update", "remove"]
        .iter()
        .map(|key| summary.get(key).and_then(Value::as_u64).unwrap_or(0))
        .sum();
    if effective == 0 {
        return Ok(json!({
            "noop": true,
            "txn_id": Value::Null,
            "applied": summary,
            "matrix": matrix(ctx)?,
            "plan_id": planned.get("plan_id").cloned().unwrap_or(Value::Null),
        }));
    }
    let apply_req = json!({
        "selection": planned.get("selection").cloned().unwrap_or(Value::Null),
        "expected_plan_id": planned.get("plan_id").cloned().unwrap_or(Value::Null),
    });
    let mut applied = apply(ctx, &apply_req)?;
    if let Some(object) = applied.as_object_mut() {
        object.insert("noop".to_string(), Value::Bool(false));
    }
    Ok(applied)
}

// ---------------------------------------------------------------------------
// Skill template creation
// ---------------------------------------------------------------------------

fn title_case(name: &str) -> String {
    name.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn escape_yaml_double(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

/// Create a new canonical skill directory inside `ctx.library_dir`
/// (`SKILL.md` + `LICENSE`) from `name`, `description` and optional
/// `instructions`.
pub fn create_skill(ctx: &HubContext, body: &Value) -> Result<Value, ToolError> {
    let object = body
        .as_object()
        .ok_or_else(|| ToolError::invalid("skill body must be a JSON object"))?;
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !links::is_kebab_case(name) {
        return Err(ToolError::invalid(
            "skill 'name' must be kebab-case (lowercase a-z, 0-9, single hyphens, alphanumeric ends)",
        ));
    }
    let description = object
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if description.is_empty() {
        return Err(ToolError::invalid(
            "skill 'description' must be a non-empty string",
        ));
    }
    if description.chars().count() > 1024 {
        return Err(ToolError::invalid(
            "skill 'description' must be at most 1024 characters",
        ));
    }
    let dir = ctx.library_dir.join(name);
    if fs::symlink_metadata(&dir).is_ok() {
        return Err(ToolError::invalid(format!(
            "skill '{name}' already exists in the library"
        )));
    }
    let instructions = object
        .get("instructions")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let body_text = if instructions.is_empty() {
        "Describe when to use this skill, the workflow steps and the expected output.".to_string()
    } else {
        instructions.to_string()
    };
    let title = title_case(name);
    let escaped = escape_yaml_double(description);
    let content =
        format!("---\nname: {name}\ndescription: \"{escaped}\"\n---\n\n# {title}\n\n{body_text}\n");
    fs::create_dir_all(&dir)
        .map_err(|e| ToolError::io(format!("unable to create skill directory: {}", e.kind())))?;
    let write_result = (|| -> Result<(), ToolError> {
        crate::hub_types::atomic_write_bytes(&dir.join("SKILL.md"), content.as_bytes())?;
        let license = fs::read(ctx.workspace_dir.join("LICENSE"))
            .ok()
            .filter(|bytes| !bytes.is_empty())
            .unwrap_or_else(|| MIT_LICENSE.as_bytes().to_vec());
        crate::hub_types::atomic_write_bytes(&dir.join("LICENSE"), &license)?;
        Ok(())
    })();
    if let Err(err) = write_result {
        // The directory was created by this call; clean up the partial skill.
        let _ = fs::remove_dir_all(&dir);
        return Err(err);
    }
    Ok(json!({"created": true, "name": name}))
}

/// Shorten the OS user home prefix to `~` for compact inspector display (never alters link targets on disk).
pub(crate) fn home_shortened_label(path: &str) -> String {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    if let Some(h) = home {
        let hs = h.to_string_lossy().replace('\\', "/");
        let ps = path.replace('\\', "/");
        if ps.eq_ignore_ascii_case(&hs) {
            return "~".to_string();
        }
        let prefix = format!("{hs}/");
        if ps.len() > prefix.len() && ps[..prefix.len()].eq_ignore_ascii_case(&prefix) {
            return format!("~/{}", &ps[prefix.len()..]);
        }
    }
    path.to_string()
}
