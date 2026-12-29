//! Transaction persistence, history and lossless undo for the hub.
//!
//! Backups are created by *moving* real directories into
//! `<workspace>/.organon/backups/<txn_id>/items/...`; links are only ever
//! unlinked. Undo compares the live fingerprint of every entry against the
//! fingerprint recorded right after apply and skips anything modified outside
//! Organon, so external edits are never overwritten.

use crate::hub_types::HubContext;
use crate::receipt::canonical_sha256;
use crate::ToolError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::links;

/// One per-skill change recorded inside a transaction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TxnChange {
    pub target_id: String,
    pub target_skills_dir: String,
    pub skill: String,
    /// `add` | `update` | `remove`
    pub op: String,
    /// `absent` | `copy` | `link`
    pub before_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_link_target: Option<String>,
    /// Backup path relative to `backups/<txn_id>/` (for moved real dirs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_backup_rel: Option<String>,
    /// Fingerprint right after apply; `None` means the entry was removed.
    pub after_fingerprint: Option<String>,
    #[serde(default)]
    pub link_sha256_source: Option<String>,
    /// True once an undo restored this item.
    #[serde(default)]
    pub restored: bool,
}

/// Persistent transaction record stored at
/// `<workspace>/.organon/transactions/<txn_id>.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transaction {
    pub schema: String,
    pub txn_id: String,
    pub time_utc: String,
    #[serde(default)]
    pub created_ms: u64,
    pub target_ids: Vec<String>,
    pub add: usize,
    pub update: usize,
    pub unchanged: usize,
    pub remove: usize,
    pub changes: Vec<TxnChange>,
    #[serde(default)]
    pub undone: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone_time_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_summary: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt_sha256: Option<String>,
}

/// SHA-256 of the canonical JSON of the transaction without `receipt_sha256`.
pub fn txn_receipt_sha256(txn: &Transaction) -> String {
    let mut value = serde_json::to_value(txn).unwrap_or(Value::Null);
    if let Some(object) = value.as_object_mut() {
        object.remove("receipt_sha256");
    }
    canonical_sha256(&value)
}

/// Persist a transaction atomically, refreshing `receipt_sha256`.
pub fn save_transaction(ctx: &HubContext, txn: &mut Transaction) -> Result<String, ToolError> {
    let receipt = txn_receipt_sha256(txn);
    txn.receipt_sha256 = Some(receipt.clone());
    let dir = ctx.transactions_dir();
    fs::create_dir_all(&dir).map_err(|e| {
        ToolError::io(format!(
            "unable to create transactions directory: {}",
            e.kind()
        ))
    })?;
    let path = dir.join(format!("{}.json", txn.txn_id));
    let mut bytes = serde_json::to_vec_pretty(txn)
        .map_err(|e| ToolError::io(format!("unable to serialize transaction: {e}")))?;
    bytes.push(b'\n');
    crate::hub_types::atomic_write_bytes(&path, &bytes)?;
    Ok(receipt)
}

/// Load a transaction by id (validated against path traversal).
pub fn load_transaction(ctx: &HubContext, txn_id: &str) -> Result<Transaction, ToolError> {
    if !links::is_safe_txn_id(txn_id) {
        return Err(ToolError::invalid("invalid transaction id"));
    }
    let path = ctx.transactions_dir().join(format!("{txn_id}.json"));
    let text = fs::read_to_string(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ToolError::not_found("transaction not found")
        } else {
            ToolError::io(format!("unable to read transaction: {}", e.kind()))
        }
    })?;
    serde_json::from_str(&text).map_err(|_| ToolError::io("transaction file is not valid JSON"))
}

/// Remove (or move to a fallback backup folder) whatever currently exists at
/// `path`: links are unlinked only, real directories are moved losslessly.
fn remove_current_lossless(path: &Path, fallback_dest: &Path) -> Result<(), ToolError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => {
            return Err(ToolError::io(format!(
                "unable to inspect entry: {}",
                e.kind()
            )))
        }
    };
    if meta.file_type().is_symlink() {
        links::remove_entry_unlink_only(path)
    } else if meta.is_dir() {
        links::move_dir_lossless(path, fallback_dest)
    } else {
        Err(ToolError::invalid(
            "refusing to modify a non-directory entry during undo",
        ))
    }
}

fn undo_one(ctx: &HubContext, txn_id: &str, change: &TxnChange) -> Result<(), ToolError> {
    let skills_dir = PathBuf::from(&change.target_skills_dir);
    let target_path = skills_dir.join(&change.skill);
    let backup_root = ctx.backups_dir().join(txn_id);
    let safe_target = links::sanitize_component(&change.target_id);
    match change.before_kind.as_str() {
        "absent" => remove_current_lossless(
            &target_path,
            &backup_root
                .join("undone_new")
                .join(&safe_target)
                .join(&change.skill),
        ),
        "link" => {
            remove_current_lossless(
                &target_path,
                &backup_root
                    .join("replaced_new")
                    .join(&safe_target)
                    .join(&change.skill),
            )?;
            let link_target = change.before_link_target.clone().unwrap_or_default();
            if link_target.is_empty() {
                return Err(ToolError::io("missing original link target for restore"));
            }
            let original = PathBuf::from(&link_target);
            if links::create_dir_link(&original, &target_path).is_err() {
                if original.is_dir() {
                    if let Some(parent) = target_path.parent() {
                        fs::create_dir_all(parent).map_err(|e| {
                            ToolError::io(format!(
                                "unable to create target directory: {}",
                                e.kind()
                            ))
                        })?;
                    }
                    links::copy_dir_filtered(&original, &target_path)?;
                } else {
                    return Err(ToolError::io(
                        "unable to restore original link target (link creation failed)",
                    ));
                }
            }
            Ok(())
        }
        "copy" => {
            let rel = change
                .before_backup_rel
                .clone()
                .ok_or_else(|| ToolError::io("missing backup reference for restore"))?;
            let backup_path = backup_root.join(&rel);
            if !backup_path.exists() {
                return Err(ToolError::not_found("backup entry is missing"));
            }
            remove_current_lossless(
                &target_path,
                &backup_root
                    .join("replaced_new")
                    .join(&safe_target)
                    .join(&change.skill),
            )?;
            if let Some(parent) = target_path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    ToolError::io(format!("unable to create target directory: {}", e.kind()))
                })?;
            }
            links::move_dir_lossless(&backup_path, &target_path)?;
            Ok(())
        }
        other => Err(ToolError::invalid(format!(
            "unsupported recorded before_kind '{other}'"
        ))),
    }
}

/// Undo a transaction, skipping entries modified after apply.
pub fn undo(ctx: &HubContext, txn_id: &str) -> Result<Value, ToolError> {
    let mut txn = load_transaction(ctx, txn_id)?;
    let mut restored = 0usize;
    let mut skipped: Vec<String> = Vec::new();
    let mut allowed_cache: BTreeMap<String, bool> = BTreeMap::new();
    let mut changes = txn.changes.clone();
    for index in (0..changes.len()).rev() {
        let change = &mut changes[index];
        if change.restored {
            continue;
        }
        if !links::is_safe_component(&change.skill) {
            skipped.push(format!(
                "{}/{}: unsafe entry name",
                change.target_id, change.skill
            ));
            continue;
        }
        let skills_dir = PathBuf::from(&change.target_skills_dir);
        if !allowed_cache.contains_key(&change.target_skills_dir) {
            let allowed = ctx.ensure_allowed(&skills_dir).is_ok();
            allowed_cache.insert(change.target_skills_dir.clone(), allowed);
        }
        if !allowed_cache[&change.target_skills_dir] {
            return Err(ToolError::sandbox(
                "transaction target is outside launch-time allowed roots",
            ));
        }
        let target_path = skills_dir.join(&change.skill);
        let current_fp = links::entry_fingerprint(&target_path);
        let unchanged_since_apply = match &change.after_fingerprint {
            None => current_fp == "absent",
            Some(expected) => &current_fp == expected,
        };
        if !unchanged_since_apply {
            skipped.push(format!(
                "{}/{}: modified after apply",
                change.target_id, change.skill
            ));
            continue;
        }
        match undo_one(ctx, txn_id, change) {
            Ok(()) => {
                change.restored = true;
                restored += 1;
            }
            Err(err) => {
                skipped.push(format!(
                    "{}/{}: restore failed ({})",
                    change.target_id, change.skill, err.code
                ));
            }
        }
        txn.changes = changes.clone();
        save_transaction(ctx, &mut txn)?;
    }
    txn.changes = changes;
    let undone = skipped.is_empty();
    txn.undone = undone;
    txn.undone_time_utc = Some(links::utc_now_iso());
    txn.undo_summary = Some(json!({"restored": restored, "skipped": skipped.len()}));
    save_transaction(ctx, &mut txn)?;
    let fresh = super::matrix(ctx)?;
    Ok(json!({
        "undone": undone,
        "txn_id": txn_id,
        "restored": restored,
        "skipped_external_changes": skipped,
        "matrix": fresh,
    }))
}

fn history_item(txn: &Transaction) -> Value {
    let mut matched = 0usize;
    let mut remaining = 0usize;
    if !txn.undone {
        for change in &txn.changes {
            if change.restored {
                continue;
            }
            remaining += 1;
            let path = PathBuf::from(&change.target_skills_dir).join(&change.skill);
            let current = links::entry_fingerprint(&path);
            let same = match &change.after_fingerprint {
                None => current == "absent",
                Some(expected) => &current == expected,
            };
            if same {
                matched += 1;
            }
        }
    }
    let (status, can_undo) = if txn.undone || (remaining == 0 && !txn.changes.is_empty()) {
        ("undone", false)
    } else if txn.changes.is_empty() {
        ("applied", false)
    } else if matched == remaining {
        ("applied", true)
    } else {
        ("partially_modified", matched > 0)
    };
    json!({
        "txn_id": txn.txn_id,
        "time_utc": txn.time_utc,
        "target_id": txn.target_ids.join(","),
        "add": txn.add,
        "update": txn.update,
        "remove": txn.remove,
        "status": status,
        "can_undo": can_undo,
    })
}

/// Transaction history sorted newest first, capped at the latest 50 entries.
/// `status` and `can_undo` are computed live from the filesystem.
pub fn history(ctx: &HubContext) -> Result<Value, ToolError> {
    let dir = ctx.transactions_dir();
    let mut items: Vec<(u64, String, String, Value)> = Vec::new();
    if let Ok(iter) = fs::read_dir(&dir) {
        for entry in iter.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".json") {
                continue;
            }
            let Ok(text) = fs::read_to_string(entry.path()) else {
                continue;
            };
            let Ok(txn) = serde_json::from_str::<Transaction>(&text) else {
                continue;
            };
            items.push((
                txn.created_ms,
                txn.time_utc.clone(),
                txn.txn_id.clone(),
                history_item(&txn),
            ));
        }
    }
    items.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| right.1.cmp(&left.1))
            .then_with(|| right.2.cmp(&left.2))
    });
    items.truncate(50);
    let transactions: Vec<Value> = items.into_iter().map(|(_, _, _, value)| value).collect();
    Ok(json!({"transactions": transactions}))
}
