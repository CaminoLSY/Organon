//! Shared hub context and harness target definitions (pure safe Rust).

use crate::ToolError;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// One target harness (local filesystem directory or cloud export mirror).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetSpec {
    pub id: String,
    pub label: String,
    /// `claude` | `codex` | `opencode` | `gemini` | `cursor` | `agents` | `custom` | `cloud_claude` | `chatgpt`
    pub kind: String,
    pub skills_dir: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions_file: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_file: Option<PathBuf>,
    /// Cloud targets track an export staging mirror: status is `exported_unverified`, never verified-active.
    #[serde(default)]
    pub cloud: bool,
}

/// Shared session context used by CLI, HTTP web server and Tauri desktop commands.
pub struct HubContext {
    pub library_dir: PathBuf,
    pub workspace_dir: PathBuf,
    pub targets: RwLock<Vec<TargetSpec>>,
    /// Launch-time roots inside which target `skills_dir` paths may live. Library writes only in `library_dir`.
    pub allowed_roots: Vec<PathBuf>,
}

impl HubContext {
    pub fn new(library_dir: PathBuf, workspace_dir: PathBuf, targets: Vec<TargetSpec>) -> Self {
        let allowed_roots = vec![library_dir.clone(), workspace_dir.clone()];
        Self {
            library_dir,
            workspace_dir,
            targets: RwLock::new(targets),
            allowed_roots,
        }
    }

    pub fn with_allowed_roots(mut self, roots: Vec<PathBuf>) -> Self {
        self.allowed_roots = roots;
        self
    }

    pub fn targets(&self) -> Vec<TargetSpec> {
        self.targets.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_targets(&self, list: Vec<TargetSpec>) -> Result<(), ToolError> {
        {
            let mut guard = self
                .targets
                .write()
                .map_err(|_| ToolError::new("lock_poisoned", "target list lock poisoned"))?;
            *guard = list;
        }
        self.save_targets_file()
    }

    pub fn organon_dir(&self) -> PathBuf {
        self.workspace_dir.join(".organon")
    }

    pub fn targets_file(&self) -> PathBuf {
        self.organon_dir().join("targets.json")
    }

    pub fn collections_file(&self) -> PathBuf {
        self.organon_dir().join("collections.json")
    }

    pub fn transactions_dir(&self) -> PathBuf {
        self.organon_dir().join("transactions")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.organon_dir().join("backups")
    }

    pub fn save_targets_file(&self) -> Result<(), ToolError> {
        let path = self.targets_file();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| ToolError::io(format!("cannot create .organon dir: {e}")))?;
        }
        let value = serde_json::json!({ "targets": self.targets() });
        let bytes = serde_json::to_vec_pretty(&value)
            .map_err(|e| ToolError::io(format!("serialize targets: {e}")))?;
        atomic_write_bytes(&path, &bytes)
    }

    /// Check that `candidate` (already canonicalized if it exists) lies inside one of `allowed_roots`.
    pub fn ensure_allowed(&self, candidate: &Path) -> Result<PathBuf, ToolError> {
        let canon = canonicalize_lenient(candidate)?;
        for root in &self.allowed_roots {
            if let Ok(rcanon) = canonicalize_lenient(root) {
                if canon == rcanon || canon.starts_with(&rcanon) {
                    return Ok(canon);
                }
            }
        }
        Err(ToolError::sandbox(
            "path is outside launch-time allowed roots",
        ))
    }
}

/// Canonicalize a path that may not exist yet by canonicalizing its nearest existing ancestor.
pub fn canonicalize_lenient(path: &Path) -> Result<PathBuf, ToolError> {
    if path.exists() {
        return path
            .canonicalize()
            .map_err(|e| ToolError::io(format!("cannot canonicalize path: {e}")));
    }
    let mut missing = Vec::new();
    let mut cur = path.to_path_buf();
    loop {
        if cur.exists() {
            let mut base = cur
                .canonicalize()
                .map_err(|e| ToolError::io(format!("cannot canonicalize parent: {e}")))?;
            for comp in missing.iter().rev() {
                base.push(comp);
            }
            return Ok(base);
        }
        match cur.file_name() {
            Some(name) => {
                missing.push(name.to_os_string());
                cur.pop();
            }
            None => {
                return Err(ToolError::invalid("cannot resolve path"));
            }
        }
    }
}

/// Crash-safe atomic write via sibling temp file + sync_all + rename (refuses non-atomic overwrite fallback safely).
pub fn atomic_write_bytes(dest: &Path, data: &[u8]) -> Result<(), ToolError> {
    let parent = dest
        .parent()
        .ok_or_else(|| ToolError::invalid("destination has no parent directory"))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| ToolError::io(format!("cannot create parent directory: {e}")))?;
    let tmp = parent.join(format!(
        ".organon-tmp-{}-{}.part",
        std::process::id(),
        nanos_nonce()
    ));
    let write_res = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        std::io::Write::write_all(&mut f, data)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(ToolError::io(format!("atomic temp write failed: {e}")));
    }
    // On Windows rename fails if dest exists: remove destination right before rename.
    if dest.exists() {
        let _ = std::fs::remove_file(dest);
    }
    match std::fs::rename(&tmp, dest) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(ToolError::io(format!("atomic rename failed: {e}")))
        }
    }
}

pub fn nanos_nonce() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_targets_persists_without_deadlock_and_supports_concurrent_reads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ctx = std::sync::Arc::new(HubContext::new(
            dir.path().join("library"),
            dir.path().join("workspace"),
            Vec::new(),
        ));
        let ctx_reader = std::sync::Arc::clone(&ctx);
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_reader = std::sync::Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            while !stop_reader.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = ctx_reader.targets();
            }
        });

        let targets: Vec<TargetSpec> = (0..10)
            .map(|i| TargetSpec {
                id: format!("t{i}"),
                label: format!("Target {i}"),
                kind: "custom".to_string(),
                skills_dir: dir.path().join(format!("skills-{i}")),
                instructions_file: None,
                mcp_file: None,
                cloud: false,
            })
            .collect();
        ctx.set_targets(targets.clone())
            .expect("set_targets succeeds");
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        handle.join().expect("reader thread joins");

        assert_eq!(ctx.targets().len(), targets.len());
        let raw = std::fs::read_to_string(ctx.targets_file()).expect("targets file written");
        let parsed: serde_json::Value = serde_json::from_str(&raw).expect("valid JSON");
        assert_eq!(parsed["targets"].as_array().map(Vec::len), Some(10));
    }
}
