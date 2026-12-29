//! Deterministic switch planning and atomic, rollback-safe apply.

use crate::hub_types::{HubContext, TargetSpec};
use crate::ToolError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::links;
use super::store::{save_transaction, Transaction, TxnChange};
use super::{
    scan_library_with_cache, scan_target_dir_with_cache, InstalledSkill, LibrarySkill, TargetScan,
    TreeScanCache,
};

/// Canonical per-target change specification stored inside `selection`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct ChangeSpec {
    pub target_id: String,
    /// Complete desired library skill set, or `None` for incremental toggle
    /// mode (keep currently mounted library skills on).
    pub skills: Option<Vec<String>>,
    pub remove_skills: Vec<String>,
    pub prune_managed: bool,
    pub link_mode: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_skills: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub update_skills: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct SummaryCounts {
    add: usize,
    update: usize,
    unchanged: usize,
    remove: usize,
}

impl SummaryCounts {
    fn to_json(&self) -> Value {
        json!({
            "add": self.add,
            "update": self.update,
            "unchanged": self.unchanged,
            "remove": self.remove,
        })
    }
}

/// One effective (non-unchanged) operation handed from plan to apply.
#[derive(Debug, Clone)]
struct PlannedOp {
    target_id: String,
    op: String,
    skill: String,
    /// Desired kind after a successful apply (`copy` | `symlink` | `removed`).
    entry_kind_after: String,
}

struct PlanBuild {
    response: Value,
    plan_id: String,
    changes: Vec<ChangeSpec>,
    summary: SummaryCounts,
    ops: Vec<PlannedOp>,
    lib_dirs: BTreeMap<String, PathBuf>,
}

fn parse_string_array(value: &Value, field: &str) -> Result<Vec<String>, ToolError> {
    let array = value
        .as_array()
        .ok_or_else(|| ToolError::invalid(format!("'{field}' must be an array of strings")))?;
    let mut set = BTreeSet::new();
    for item in array {
        let text = item
            .as_str()
            .ok_or_else(|| ToolError::invalid(format!("'{field}' must be an array of strings")))?;
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            set.insert(trimmed.to_string());
        }
    }
    Ok(set.into_iter().collect())
}

fn parse_change(value: &Value) -> Result<ChangeSpec, ToolError> {
    let object = value
        .as_object()
        .ok_or_else(|| ToolError::invalid("each change must be a JSON object"))?;
    let target_id = object
        .get("target_id")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ToolError::invalid("each change requires a non-empty string 'target_id'"))?;
    let skills = match object.get("skills") {
        None | Some(Value::Null) => None,
        Some(value) => Some(parse_string_array(value, "skills")?),
    };
    let remove_skills = match object.get("remove_skills") {
        None | Some(Value::Null) => Vec::new(),
        Some(value) => parse_string_array(value, "remove_skills")?,
    };
    let add_skills = match object.get("add_skills") {
        None | Some(Value::Null) => Vec::new(),
        Some(value) => parse_string_array(value, "add_skills")?,
    };
    let update_skills = match object.get("update_skills") {
        None | Some(Value::Null) => Vec::new(),
        Some(value) => parse_string_array(value, "update_skills")?,
    };
    let prune_managed = object
        .get("prune_managed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let link_mode = match object.get("link_mode") {
        None | Some(Value::Null) => "copy".to_string(),
        Some(Value::String(text)) => text.trim().to_ascii_lowercase(),
        Some(_) => {
            return Err(ToolError::invalid(
                "'link_mode' must be a string: copy, link or auto",
            ))
        }
    };
    if !matches!(link_mode.as_str(), "copy" | "link" | "auto") {
        return Err(ToolError::invalid(format!(
            "unsupported link_mode '{link_mode}' (expected copy, link or auto)"
        )));
    }
    Ok(ChangeSpec {
        target_id,
        skills,
        remove_skills,
        prune_managed,
        link_mode,
        add_skills,
        update_skills,
    })
}

/// Resolve a collection name to its skill list.
fn collection_skills(ctx: &HubContext, name: &str) -> Result<Vec<String>, ToolError> {
    let collections = super::list_collections(ctx)?;
    let found = collections
        .get("collections")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .find(|item| item.get("name").and_then(Value::as_str) == Some(name))
        })
        .cloned();
    let Some(entry) = found else {
        return Err(ToolError::not_found(format!(
            "collection not found: {name}"
        )));
    };
    match entry.get("skills") {
        Some(Value::Array(items)) => {
            let mut set = BTreeSet::new();
            for item in items {
                if let Some(text) = item.as_str() {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        set.insert(trimmed.to_string());
                    }
                }
            }
            Ok(set.into_iter().collect())
        }
        _ => Ok(Vec::new()),
    }
}

fn normalize_selection(
    ctx: &HubContext,
    req: &Value,
) -> Result<(Value, Vec<ChangeSpec>), ToolError> {
    let root = req
        .as_object()
        .ok_or_else(|| ToolError::invalid("request body must be a JSON object"))?;
    let mut changes: Vec<ChangeSpec> = Vec::new();
    if let Some(selection) = root.get("selection") {
        if !selection.is_null() {
            let selection_obj = selection
                .as_object()
                .ok_or_else(|| ToolError::invalid("'selection' must be an object"))?;
            let raw_changes = selection_obj
                .get("changes")
                .and_then(Value::as_array)
                .ok_or_else(|| ToolError::invalid("'selection.changes' must be an array"))?;
            for item in raw_changes {
                changes.push(parse_change(item)?);
            }
        }
    }
    if changes.is_empty() && !root.contains_key("selection") {
        if let Some(raw_changes) = root.get("changes") {
            let array = raw_changes
                .as_array()
                .ok_or_else(|| ToolError::invalid("'changes' must be an array"))?;
            for item in array {
                changes.push(parse_change(item)?);
            }
        } else {
            let target_id = root
                .get("target_id")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    ToolError::invalid("request requires 'target_id' or 'changes' or 'selection'")
                })?;
            let mut change_map = Map::new();
            change_map.insert("target_id".to_string(), json!(target_id));
            let top_skills = root.get("skills").filter(|value| !value.is_null());
            if let Some(skills) = top_skills {
                change_map.insert("skills".to_string(), skills.clone());
            } else if let Some(collection) = root.get("collection").filter(|value| !value.is_null())
            {
                let name = collection
                    .as_str()
                    .ok_or_else(|| ToolError::invalid("'collection' must be a string"))?;
                let skills = collection_skills(ctx, name)?;
                change_map.insert("skills".to_string(), json!(skills));
            }
            for key in [
                "remove_skills",
                "add_skills",
                "update_skills",
                "prune_managed",
                "link_mode",
            ] {
                if let Some(value) = root.get(key) {
                    if !value.is_null() {
                        change_map.insert(key.to_string(), value.clone());
                    }
                }
            }
            changes.push(parse_change(&Value::Object(change_map))?);
        }
    }
    let mut seen = BTreeSet::new();
    for change in &changes {
        if !seen.insert(change.target_id.clone()) {
            return Err(ToolError::invalid(format!(
                "duplicate target_id '{}' in changes",
                change.target_id
            )));
        }
    }
    changes.sort_by(|left, right| left.target_id.cmp(&right.target_id));
    let selection = json!({ "changes": changes });
    Ok((selection, changes))
}

fn add_warning(warnings: &mut Vec<String>, seen: &mut BTreeSet<String>, text: String) {
    if seen.insert(text.clone()) {
        warnings.push(text);
    }
}

fn cap_list(items: &[String]) -> String {
    const MAX_NAMES: usize = 5;
    if items.len() <= MAX_NAMES {
        items.join(", ")
    } else {
        format!(
            "{}, +{} more",
            items[..MAX_NAMES].join(", "),
            items.len() - MAX_NAMES
        )
    }
}

fn describe_manifest_diff(
    old: &BTreeMap<String, (String, u64)>,
    new: &BTreeMap<String, (String, u64)>,
) -> String {
    let mut changed = Vec::new();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    for (relative, (hash, _)) in new {
        match old.get(relative) {
            None => added.push(relative.clone()),
            Some((old_hash, _)) if old_hash != hash => changed.push(relative.clone()),
            _ => {}
        }
    }
    for relative in old.keys() {
        if !new.contains_key(relative) {
            removed.push(relative.clone());
        }
    }
    let mut parts = Vec::new();
    if !changed.is_empty() {
        parts.push(format!("changed: {}", cap_list(&changed)));
    }
    if !added.is_empty() {
        parts.push(format!("added: {}", cap_list(&added)));
    }
    if !removed.is_empty() {
        parts.push(format!("removed: {}", cap_list(&removed)));
    }
    parts.join("; ")
}

fn desired_kind_for_new(target: &TargetSpec, link_mode: &str) -> &'static str {
    if target.cloud {
        "copy"
    } else {
        match link_mode {
            "link" => "symlink",
            "copy" => "copy",
            // `auto`: links on Unix, copies on Windows.
            _ => {
                if cfg!(unix) {
                    "symlink"
                } else {
                    "copy"
                }
            }
        }
    }
}

fn kind_compatible(entry: &InstalledSkill, target: &TargetSpec, link_mode: &str) -> bool {
    if target.cloud {
        !entry.is_link
    } else {
        match link_mode {
            "copy" => !entry.is_link,
            "link" => entry.is_link,
            // `auto` keeps an existing compatible entry kind when content matches.
            _ => true,
        }
    }
}

/// Build the deterministic plan for `req` against current disk state.
fn build_plan(ctx: &HubContext, req: &Value) -> Result<PlanBuild, ToolError> {
    let mut tree_cache = TreeScanCache::new();
    let library = scan_library_with_cache(&ctx.library_dir, &mut tree_cache);
    let lib_map: BTreeMap<String, LibrarySkill> = library
        .iter()
        .map(|s| (s.name.clone(), s.clone()))
        .collect();
    let (selection, changes) = normalize_selection(ctx, req)?;
    let targets = ctx.targets();
    for change in &changes {
        if !targets.iter().any(|t| t.id == change.target_id) {
            return Err(ToolError::not_found(format!(
                "unknown target '{}'",
                change.target_id
            )));
        }
        if let Some(skills) = &change.skills {
            for skill in skills {
                if !lib_map.contains_key(skill) {
                    return Err(ToolError::invalid(format!(
                        "unknown library skill '{skill}'"
                    )));
                }
            }
        }
        for skill in change.add_skills.iter().chain(change.update_skills.iter()) {
            if !lib_map.contains_key(skill) {
                return Err(ToolError::invalid(format!(
                    "unknown library skill '{skill}'"
                )));
            }
        }
    }

    let mut warnings: Vec<String> = Vec::new();
    let mut warning_keys: BTreeSet<String> = BTreeSet::new();
    if cfg!(windows)
        && changes.iter().any(|change| {
            change.link_mode == "link"
                && targets.iter().any(|t| t.id == change.target_id && !t.cloud)
        })
    {
        add_warning(
            &mut warnings,
            &mut warning_keys,
            "Directory symlinks on Windows may require Developer Mode or elevation; apply falls back to copy and records a warning if unavailable".to_string(),
        );
    }

    let mut total = SummaryCounts::default();
    let mut all_actions: Vec<Value> = Vec::new();
    let mut changes_summary: Vec<Value> = Vec::new();
    let mut internal_ops: Vec<PlannedOp> = Vec::new();
    let mut snapshot_targets: Vec<Value> = Vec::new();

    // Share scans across repeated or junction-aliased target entries in this
    // single plan build; all downstream reads use content, canonical_display and
    // target.id (never InstalledSkill.path), so sharing is exact.
    let mut target_scan_memo: HashMap<String, Arc<TargetScan>> = HashMap::new();
    let mut scans_by_change: Vec<Arc<TargetScan>> = Vec::with_capacity(changes.len());
    for change in &changes {
        let target = targets
            .iter()
            .find(|t| t.id == change.target_id)
            .ok_or_else(|| {
                ToolError::not_found(format!("unknown target '{}'", change.target_id))
            })?;
        let key = links::canonical_key(&target.skills_dir);
        if let Some(hit) = target_scan_memo.get(&key) {
            scans_by_change.push(Arc::clone(hit));
        } else {
            let arc = Arc::new(scan_target_dir_with_cache(
                &target.skills_dir,
                &mut tree_cache,
            ));
            target_scan_memo.insert(key, Arc::clone(&arc));
            scans_by_change.push(arc);
        }
    }

    for (change, scan) in changes.iter().zip(scans_by_change.iter()) {
        let target = targets
            .iter()
            .find(|t| t.id == change.target_id)
            .ok_or_else(|| {
                ToolError::not_found(format!("unknown target '{}'", change.target_id))
            })?;
        let installed: BTreeMap<&str, &InstalledSkill> =
            scan.skills.iter().map(|s| (s.name.as_str(), s)).collect();
        let remove_set: BTreeSet<&str> = change.remove_skills.iter().map(String::as_str).collect();
        let add_set: BTreeSet<&str> = change.add_skills.iter().map(String::as_str).collect();
        let update_set: BTreeSet<&str> = change.update_skills.iter().map(String::as_str).collect();
        let desired_explicit: Option<BTreeSet<&str>> = change
            .skills
            .as_ref()
            .map(|list| list.iter().map(String::as_str).collect());
        let mut desired_on: BTreeSet<String> = match &desired_explicit {
            Some(set) => set
                .iter()
                .filter(|name| !remove_set.contains(**name) && lib_map.contains_key(**name))
                .map(|name| (*name).to_string())
                .collect(),
            None => installed
                .iter()
                .filter(|(name, entry)| {
                    !entry.broken_link
                        && !remove_set.contains(**name)
                        && lib_map.contains_key(**name)
                })
                .map(|(name, _)| (**name).to_string())
                .collect(),
        };
        // Explicit library skills listed in `skills` but explicitly removed stay off.
        for removed in &remove_set {
            desired_on.remove(*removed);
        }

        let mut remove_reasons: BTreeMap<String, &'static str> = BTreeMap::new();
        for entry in &scan.skills {
            let name = entry.name.as_str();
            if remove_set.contains(name) {
                remove_reasons.insert(entry.name.clone(), "explicit_remove");
            } else if desired_explicit.is_some()
                && lib_map.contains_key(name)
                && !desired_on.contains(name)
            {
                remove_reasons.insert(entry.name.clone(), "not_selected");
            } else if change.prune_managed
                && scan.managed.contains(name)
                && !desired_on.contains(name)
            {
                remove_reasons.insert(entry.name.clone(), "pruned_managed");
            }
        }

        // In incremental (toggle) mode (`skills: None`), only skills explicitly named in
        // `add_skills` or `update_skills` (minus `remove_skills`) may produce add/update/unchanged rows.
        let incremental = desired_explicit.is_none();
        let toggle_targets: BTreeSet<String> = if incremental {
            add_set
                .iter()
                .chain(update_set.iter())
                .filter(|name| !remove_set.contains(**name))
                .map(|name| (*name).to_string())
                .collect()
        } else {
            desired_on.iter().cloned().collect()
        };

        let mut counts = SummaryCounts::default();
        for (skill_name, reason) in &remove_reasons {
            let Some(entry) = installed.get(skill_name.as_str()).copied() else {
                continue;
            };
            let entry_kind_before = if entry.broken_link {
                "broken_link".to_string()
            } else {
                entry.entry_kind.clone()
            };
            let old_md = entry.skill_md.clone().unwrap_or_default();
            let diff = if old_md.is_empty() {
                Vec::new()
            } else {
                links::diff_lines(&old_md, "", 400)
            };
            let reason_text = match *reason {
                "explicit_remove" => "Explicitly removed (remove_skills)",
                "not_selected" => "Not in desired library selection",
                "pruned_managed" => "Managed skill pruned (prune_managed)",
                _ => "Removed",
            };
            let path_label = format!("{}/{}", target.id, skill_name);
            if entry.is_link {
                add_warning(
                    &mut warnings,
                    &mut warning_keys,
                    format!("{path_label}: Existing link will be unlinked (source left untouched)"),
                );
            }
            all_actions.push(json!({
                "target_id": target.id,
                "op": "remove",
                "skill": skill_name,
                "path": path_label,
                "entry_kind_before": entry_kind_before,
                "entry_kind_after": "removed",
                "reason": reason_text,
                "diff": diff,
            }));
            counts.remove += 1;
            internal_ops.push(PlannedOp {
                target_id: target.id.clone(),
                op: "remove".to_string(),
                skill: skill_name.clone(),
                entry_kind_after: "removed".to_string(),
            });
        }

        for skill_name in &toggle_targets {
            let Some(lib) = lib_map.get(skill_name) else {
                continue;
            };
            let entry = installed.get(skill_name.as_str()).copied();
            let new_kind = desired_kind_for_new(target, &change.link_mode);
            let path_label = format!("{}/{}", target.id, skill_name);
            let pure_add_only = incremental && add_set.contains(skill_name.as_str());
            let (op, entry_kind_before, entry_kind_after, reason, diff): (
                &str,
                String,
                String,
                String,
                Vec<Value>,
            ) = if pure_add_only {
                match entry {
                    None => {
                        let diff = lib
                            .skill_md
                            .as_deref()
                            .map(|md| links::diff_lines("", md, 400))
                            .unwrap_or_default();
                        (
                            "add",
                            "absent".to_string(),
                            new_kind.to_string(),
                            "Not installed on target".to_string(),
                            diff,
                        )
                    }
                    Some(entry) if entry.broken_link => {
                        let diff = lib
                            .skill_md
                            .as_deref()
                            .map(|md| links::diff_lines("", md, 400))
                            .unwrap_or_default();
                        add_warning(
                            &mut warnings,
                            &mut warning_keys,
                            format!(
                                "{path_label}: Existing link will be unlinked (source left untouched)"
                            ),
                        );
                        (
                            "update",
                            "broken_link".to_string(),
                            new_kind.to_string(),
                            "Already enabled (broken link replaced)".to_string(),
                            diff,
                        )
                    }
                    Some(entry) => {
                        let before_kind = entry.entry_kind.clone();
                        let after_kind = if entry.is_link { "symlink" } else { "copy" };
                        (
                            "unchanged",
                            before_kind,
                            after_kind.to_string(),
                            "Already enabled on target".to_string(),
                            Vec::new(),
                        )
                    }
                }
            } else {
                match entry {
                    None => {
                        let diff = lib
                            .skill_md
                            .as_deref()
                            .map(|md| links::diff_lines("", md, 400))
                            .unwrap_or_default();
                        (
                            "add",
                            "absent".to_string(),
                            new_kind.to_string(),
                            "Not installed on target".to_string(),
                            diff,
                        )
                    }
                    Some(entry) if entry.broken_link => {
                        let diff = lib
                            .skill_md
                            .as_deref()
                            .map(|md| links::diff_lines("", md, 400))
                            .unwrap_or_default();
                        add_warning(
                            &mut warnings,
                            &mut warning_keys,
                            format!(
                            "{path_label}: Existing link will be unlinked (source left untouched)"
                        ),
                        );
                        (
                            "update",
                            "broken_link".to_string(),
                            new_kind.to_string(),
                            "Replacing broken link".to_string(),
                            diff,
                        )
                    }
                    Some(entry) => {
                        let before_kind = entry.entry_kind.clone();
                        let hash_matches =
                            entry.tree_sha256.as_deref() == Some(lib.tree_sha256.as_str());
                        let compatible = kind_compatible(entry, target, &change.link_mode);
                        if hash_matches && compatible {
                            let after_kind = if entry.is_link { "symlink" } else { "copy" };
                            (
                                "unchanged",
                                before_kind,
                                after_kind.to_string(),
                                "Already matches library".to_string(),
                                Vec::new(),
                            )
                        } else {
                            let mut reasons: Vec<String> = Vec::new();
                            if !hash_matches {
                                let summary =
                                    describe_manifest_diff(&entry.manifest, &lib.manifest);
                                if summary.is_empty() {
                                    reasons.push("Content differs from library".to_string());
                                } else {
                                    reasons
                                        .push(format!("Content differs from library ({summary})"));
                                }
                            }
                            if !compatible {
                                if target.cloud && entry.is_link {
                                    reasons.push(
                                        "Cloud staging mirror stores copies (link -> copy)"
                                            .to_string(),
                                    );
                                } else if entry.is_link && change.link_mode == "copy" {
                                    reasons.push("Link mode changed (link -> copy)".to_string());
                                } else if !entry.is_link && change.link_mode == "link" {
                                    reasons.push("Link mode changed (copy -> link)".to_string());
                                } else if target.cloud {
                                    reasons.push("Cloud staging mirror stores copies".to_string());
                                }
                            }
                            if reasons.is_empty() {
                                reasons.push("Updating target entry".to_string());
                            }
                            if entry.is_link {
                                add_warning(
                                &mut warnings,
                                &mut warning_keys,
                                format!(
                                    "{path_label}: Existing link will be unlinked (source left untouched)"
                                ),
                            );
                            }
                            let old_md = entry.skill_md.clone().unwrap_or_default();
                            let new_md = lib.skill_md.clone().unwrap_or_default();
                            let diff = if old_md != new_md {
                                if old_md.is_empty() {
                                    links::diff_lines("", &new_md, 400)
                                } else {
                                    links::diff_lines(&old_md, &new_md, 400)
                                }
                            } else {
                                Vec::new()
                            };
                            (
                                "update",
                                before_kind,
                                new_kind.to_string(),
                                reasons.join("; "),
                                diff,
                            )
                        }
                    }
                }
            };
            match op {
                "add" => counts.add += 1,
                "update" => counts.update += 1,
                "unchanged" => counts.unchanged += 1,
                _ => {}
            }
            all_actions.push(json!({
                "target_id": target.id,
                "op": op,
                "skill": skill_name,
                "path": path_label,
                "entry_kind_before": entry_kind_before,
                "entry_kind_after": entry_kind_after,
                "reason": reason,
                "diff": diff,
            }));
            if op != "unchanged" {
                internal_ops.push(PlannedOp {
                    target_id: target.id.clone(),
                    op: op.to_string(),
                    skill: skill_name.clone(),
                    entry_kind_after,
                });
            }
        }

        total.add += counts.add;
        total.update += counts.update;
        total.unchanged += counts.unchanged;
        total.remove += counts.remove;
        changes_summary.push(json!({
            "target_id": target.id,
            "summary": counts.to_json(),
        }));

        let entries: Vec<Value> = scan
            .skills
            .iter()
            .map(|skill| {
                json!({
                    "name": skill.name,
                    "tree_sha256": skill.tree_sha256,
                    "entry_kind": skill.entry_kind,
                    "is_link": skill.is_link,
                    "broken_link": skill.broken_link,
                })
            })
            .collect();
        snapshot_targets.push(json!({
            "target_id": target.id,
            "cloud": target.cloud,
            "skills_dir": scan.canonical_display,
            "managed": scan.managed.iter().cloned().collect::<Vec<_>>(),
            "entries": entries,
        }));
    }

    let library_snapshot: Vec<Value> = lib_map
        .values()
        .map(|skill| json!({"name": skill.name, "tree_sha256": skill.tree_sha256}))
        .collect();
    let snapshot = json!({
        "selection": selection,
        "pre_state": snapshot_targets,
        "library": library_snapshot,
    });
    let plan_id = crate::receipt::canonical_sha256(&snapshot);
    let top_target_id = match changes.len() {
        1 => changes[0].target_id.clone(),
        _ => changes
            .iter()
            .map(|change| change.target_id.clone())
            .collect::<Vec<_>>()
            .join(","),
    };
    let response = json!({
        "plan_id": plan_id,
        "target_id": top_target_id,
        "summary": total.to_json(),
        "changes_summary": changes_summary,
        "actions": all_actions,
        "warnings": warnings,
        "safety": {
            "backup_on_apply": true,
            "link_only_unlink": true,
            "snapshot_pinned": true,
        },
        "selection": selection,
    });
    let lib_dirs: BTreeMap<String, PathBuf> = lib_map
        .iter()
        .map(|(name, skill)| (name.clone(), skill.dir.clone()))
        .collect();
    Ok(PlanBuild {
        response,
        plan_id,
        changes,
        summary: total,
        ops: internal_ops,
        lib_dirs,
    })
}

/// Compute a deterministic plan without touching target filesystems.
pub fn plan(ctx: &HubContext, req: &Value) -> Result<Value, ToolError> {
    Ok(build_plan(ctx, req)?.response)
}

fn generate_txn_id(ctx: &HubContext) -> String {
    for _ in 0..8 {
        let candidate = format!("txn_{}", links::random_hex(6));
        if !ctx
            .transactions_dir()
            .join(format!("{candidate}.json"))
            .exists()
        {
            return candidate;
        }
    }
    format!("txn_{}", links::random_hex(8))
}

/// Stage a filtered copy of the library skill in a sibling hidden directory,
/// then atomically rename it into `target_path`.
fn place_copy(lib_dir: &Path, skills_dir: &Path, target_path: &Path) -> Result<(), ToolError> {
    let stage = skills_dir.join(format!(
        ".organon-stage-{}-{}",
        std::process::id(),
        links::random_hex(4)
    ));
    if stage.exists() {
        let _ = fs::remove_dir_all(&stage);
    }
    let outcome = (|| -> Result<(), ToolError> {
        links::copy_dir_filtered(lib_dir, &stage)?;
        fs::rename(&stage, target_path).map_err(|e| {
            ToolError::io(format!("cannot move staged skill into place: {}", e.kind()))
        })
    })();
    if outcome.is_err() && stage.exists() {
        let _ = fs::remove_dir_all(&stage);
    }
    outcome
}

fn normalize_link_target(
    raw: Option<&String>,
    canonical: Option<&PathBuf>,
    skills_dir: &Path,
) -> Option<String> {
    if let Some(text) = raw {
        let candidate = PathBuf::from(text);
        if candidate.is_absolute() {
            return Some(links::strip_verbatim_prefix_str(text));
        }
        return Some(skills_dir.join(candidate).to_string_lossy().into_owned());
    }
    canonical.map(|path| links::strip_verbatim_prefix_str(&path.to_string_lossy()))
}

fn restore_local(
    target_path: &Path,
    prev_link: &Option<String>,
    backup_dest: &Path,
    moved_backup: bool,
    before_kind: &str,
) {
    if let Ok(meta) = fs::symlink_metadata(target_path) {
        if meta.file_type().is_symlink() {
            let _ = links::remove_entry_unlink_only(target_path);
        } else {
            // Only our freshly placed copy can be here at this point.
            let _ = fs::remove_dir_all(target_path);
        }
    }
    if moved_backup {
        if let Some(parent) = target_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = links::move_dir_lossless(backup_dest, target_path);
    } else if before_kind == "link" {
        if let Some(link_target) = prev_link {
            let _ = links::create_dir_link(Path::new(link_target), target_path);
        }
    }
}

fn apply_one(
    ctx: &HubContext,
    txn_id: &str,
    target: &TargetSpec,
    op: &PlannedOp,
    lib_dirs: &BTreeMap<String, PathBuf>,
    warnings: &mut Vec<String>,
) -> Result<TxnChange, ToolError> {
    let skills_dir = &target.skills_dir;
    let skill = &op.skill;
    if !links::is_safe_component(skill) {
        return Err(ToolError::invalid("unsafe skill entry name"));
    }
    let target_path = skills_dir.join(skill);
    let backup_root = ctx.backups_dir().join(txn_id);
    let safe_target = links::sanitize_component(&target.id);
    let rel_backup = format!("items/{safe_target}/{skill}");
    let backup_dest = backup_root.join(&rel_backup);
    fs::create_dir_all(skills_dir).map_err(|e| {
        ToolError::io(format!(
            "cannot create target skills directory: {}",
            e.kind()
        ))
    })?;

    let info = links::inspect_entry(&target_path);
    let before_kind = if !info.exists {
        "absent".to_string()
    } else if info.is_link {
        "link".to_string()
    } else if info.is_dir {
        "copy".to_string()
    } else {
        return Err(ToolError::invalid(
            "target entry is neither a directory nor a link",
        ));
    };
    let before_link_target = if info.is_link {
        normalize_link_target(info.raw_link.as_ref(), info.canonical.as_ref(), skills_dir)
    } else {
        None
    };

    match op.op.as_str() {
        "remove" => {
            let mut before_backup_rel = None;
            if info.is_link {
                links::remove_entry_unlink_only(&target_path)?;
            } else if info.is_dir {
                links::move_dir_lossless(&target_path, &backup_dest)?;
                before_backup_rel = Some(rel_backup);
            } else {
                return Err(ToolError::not_found("target skill entry disappeared"));
            }
            Ok(TxnChange {
                target_id: target.id.clone(),
                target_skills_dir: skills_dir.to_string_lossy().into_owned(),
                skill: skill.clone(),
                op: "remove".to_string(),
                before_kind,
                before_link_target,
                before_backup_rel,
                after_fingerprint: None,
                link_sha256_source: None,
                restored: false,
            })
        }
        "add" | "update" => {
            let lib_dir = lib_dirs
                .get(skill)
                .cloned()
                .unwrap_or_else(|| ctx.library_dir.join(skill));
            if !lib_dir.join("SKILL.md").is_file() {
                return Err(ToolError::not_found(format!(
                    "library skill '{skill}' is missing SKILL.md"
                )));
            }
            let (lib_hash, _, _) = links::skill_tree_digest(&lib_dir)?;
            let lib_canon = crate::hub_types::canonicalize_lenient(&lib_dir)?;
            let want_link = op.entry_kind_after == "symlink" && !target.cloud;

            let mut moved_backup = false;
            let mut prev_link: Option<String> = None;
            let mut before_backup_rel: Option<String> = None;
            if info.is_link {
                links::remove_entry_unlink_only(&target_path)?;
                prev_link = before_link_target.clone();
            } else if info.is_dir {
                links::move_dir_lossless(&target_path, &backup_dest)?;
                moved_backup = true;
                before_backup_rel = Some(rel_backup);
            } else if info.exists {
                return Err(ToolError::invalid(
                    "target entry is neither a directory nor a link",
                ));
            }

            let placement: Result<(), ToolError> = if want_link {
                let link_target = links::strip_verbatim_prefix(&lib_canon);
                match links::create_dir_link(&link_target, &target_path) {
                    Ok(()) => Ok(()),
                    Err(_) => {
                        warnings.push(format!(
                            "{}/{}: Symlink privilege unavailable; installed as copy",
                            target.id, skill
                        ));
                        place_copy(&lib_dir, skills_dir, &target_path)
                    }
                }
            } else {
                place_copy(&lib_dir, skills_dir, &target_path)
            };
            match placement {
                Ok(()) => {
                    let after_fingerprint = Some(links::entry_fingerprint(&target_path));
                    Ok(TxnChange {
                        target_id: target.id.clone(),
                        target_skills_dir: skills_dir.to_string_lossy().into_owned(),
                        skill: skill.clone(),
                        op: op.op.clone(),
                        before_kind: before_kind.clone(),
                        before_link_target: prev_link.or(before_link_target),
                        before_backup_rel,
                        after_fingerprint,
                        link_sha256_source: Some(lib_hash),
                        restored: false,
                    })
                }
                Err(err) => {
                    restore_local(
                        &target_path,
                        &prev_link,
                        &backup_dest,
                        moved_backup,
                        before_kind.as_str(),
                    );
                    Err(err)
                }
            }
        }
        other => Err(ToolError::invalid(format!("unsupported op '{other}'"))),
    }
}

fn remove_for_rollback(target_path: &Path, stash: &Path) -> Result<(), ToolError> {
    let meta = match fs::symlink_metadata(target_path) {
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
        links::remove_entry_unlink_only(target_path)
    } else if meta.is_dir() {
        links::move_dir_lossless(target_path, stash)
    } else {
        Err(ToolError::invalid(
            "unexpected non-directory entry during rollback",
        ))
    }
}

fn rollback_one(ctx: &HubContext, txn_id: &str, change: &TxnChange) -> Result<(), ToolError> {
    let skills_dir = PathBuf::from(&change.target_skills_dir);
    let target_path = skills_dir.join(&change.skill);
    let backup_root = ctx.backups_dir().join(txn_id);
    let safe_target = links::sanitize_component(&change.target_id);
    let _ = remove_for_rollback(
        &target_path,
        &backup_root
            .join("rolled_back")
            .join(&safe_target)
            .join(&change.skill),
    );
    match change.before_kind.as_str() {
        "absent" => Ok(()),
        "link" => {
            if let Some(link_target) = &change.before_link_target {
                let original = PathBuf::from(link_target);
                if links::create_dir_link(&original, &target_path).is_err() && original.is_dir() {
                    if let Some(parent) = target_path.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let _ = links::copy_dir_filtered(&original, &target_path);
                }
            }
            Ok(())
        }
        "copy" => {
            if let Some(rel) = &change.before_backup_rel {
                let backup_path = backup_root.join(rel);
                if backup_path.exists() {
                    if let Some(parent) = target_path.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let _ = links::move_dir_lossless(&backup_path, &target_path);
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Apply a plan after re-planning against current disk state and verifying
/// `expected_plan_id`. Backs up before overwriting/removing, unlinks links
/// only, records a transaction and returns the fresh matrix.
pub fn apply(ctx: &HubContext, req: &Value) -> Result<Value, ToolError> {
    let expected = req
        .get("expected_plan_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| ToolError::invalid("missing required 'expected_plan_id' (run plan first)"))?
        .to_string();
    let built = build_plan(ctx, req)?;
    if built.plan_id != expected {
        return Err(ToolError::new(
            "stale_plan",
            "Target state changed since preview; re-plan before applying",
        ));
    }
    let targets = ctx.targets();
    let ops: Vec<PlannedOp> = built.ops.clone();

    // Sandbox enforcement before any writes: only targets with effective actions.
    let mut checked: BTreeSet<String> = BTreeSet::new();
    for op in &ops {
        if checked.insert(op.target_id.clone()) {
            let target = targets
                .iter()
                .find(|t| t.id == op.target_id)
                .ok_or_else(|| {
                    ToolError::not_found(format!("unknown target '{}'", op.target_id))
                })?;
            ctx.ensure_allowed(&target.skills_dir)?;
        }
    }

    let txn_id = generate_txn_id(ctx);
    let time_utc = links::utc_now_iso();
    let txn_backup_root = ctx.backups_dir().join(&txn_id);
    let mut applied_changes: Vec<TxnChange> = Vec::new();
    let mut extra_warnings: Vec<String> = Vec::new();
    let mut failure: Option<ToolError> = None;

    for op in &ops {
        let Some(target) = targets.iter().find(|t| t.id == op.target_id) else {
            failure = Some(ToolError::not_found(format!(
                "unknown target '{}'",
                op.target_id
            )));
            break;
        };
        match apply_one(
            ctx,
            &txn_id,
            target,
            op,
            &built.lib_dirs,
            &mut extra_warnings,
        ) {
            Ok(change) => applied_changes.push(change),
            Err(err) => {
                failure = Some(err);
                break;
            }
        }
    }

    if let Some(err) = failure {
        for change in applied_changes.iter().rev() {
            let _ = rollback_one(ctx, &txn_id, change);
        }
        let _ = fs::remove_dir_all(&txn_backup_root);
        return Err(err);
    }

    // Update managed manifests and cloud export metadata per affected target.
    let affected_ids: BTreeSet<String> = ops.iter().map(|op| op.target_id.clone()).collect();
    let manifest_outcome = (|| -> Result<(), ToolError> {
        for target_id in &affected_ids {
            let Some(target) = targets.iter().find(|t| &t.id == target_id) else {
                continue;
            };
            let skills_dir = &target.skills_dir;
            fs::create_dir_all(skills_dir).map_err(|e| {
                ToolError::io(format!(
                    "cannot create target skills directory: {}",
                    e.kind()
                ))
            })?;
            let mut managed = super::read_managed(skills_dir);
            for op in ops.iter().filter(|op| &op.target_id == target_id) {
                match op.op.as_str() {
                    "add" | "update" => {
                        managed.insert(op.skill.clone());
                    }
                    "remove" => {
                        managed.remove(&op.skill);
                    }
                    _ => {}
                }
            }
            let manifest = json!({
                "schema": "organon.managed.v1",
                "skills": managed.iter().cloned().collect::<Vec<_>>(),
            });
            let mut bytes = serde_json::to_vec_pretty(&manifest)
                .map_err(|e| ToolError::io(format!("cannot serialize managed manifest: {e}")))?;
            bytes.push(b'\n');
            crate::hub_types::atomic_write_bytes(
                &skills_dir.join(".organon-managed.json"),
                &bytes,
            )?;
            if target.cloud {
                let mut names: Vec<String> = Vec::new();
                if let Ok(iter) = fs::read_dir(skills_dir) {
                    for entry in iter.flatten() {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        if !name.starts_with('.') && entry.path().is_dir() {
                            names.push(name);
                        }
                    }
                }
                names.sort();
                let meta = json!({
                    "schema": "organon.export.v1",
                    "updated_utc": links::utc_now_iso(),
                    "exported_skills": names,
                    "note": "Local staging mirror only — not verified active in cloud app",
                });
                let mut bytes = serde_json::to_vec_pretty(&meta)
                    .map_err(|e| ToolError::io(format!("cannot serialize export metadata: {e}")))?;
                bytes.push(b'\n');
                crate::hub_types::atomic_write_bytes(
                    &skills_dir.join(".organon-export-meta.json"),
                    &bytes,
                )?;
            }
        }
        Ok(())
    })();
    if let Err(err) = manifest_outcome {
        for change in applied_changes.iter().rev() {
            let _ = rollback_one(ctx, &txn_id, change);
        }
        let _ = fs::remove_dir_all(&txn_backup_root);
        return Err(err);
    }

    let target_ids: Vec<String> = built.changes.iter().map(|c| c.target_id.clone()).collect();
    let mut txn = Transaction {
        schema: "organon.txn.v1".to_string(),
        txn_id: txn_id.clone(),
        time_utc,
        created_ms: links::now_unix_millis(),
        target_ids,
        add: built.summary.add,
        update: built.summary.update,
        unchanged: built.summary.unchanged,
        remove: built.summary.remove,
        changes: applied_changes.clone(),
        undone: false,
        undone_time_utc: None,
        undo_summary: None,
        receipt_sha256: None,
    };
    let receipt = match save_transaction(ctx, &mut txn) {
        Ok(receipt) => receipt,
        Err(err) => {
            for change in applied_changes.iter().rev() {
                let _ = rollback_one(ctx, &txn_id, change);
            }
            let _ = fs::remove_dir_all(&txn_backup_root);
            return Err(err);
        }
    };
    let fresh = super::matrix(ctx)?;
    let applied_json = json!({
        "add": built.summary.add,
        "update": built.summary.update,
        "unchanged": built.summary.unchanged,
        "remove": built.summary.remove,
        "warnings": extra_warnings,
    });
    Ok(json!({
        "txn_id": txn_id,
        "applied": applied_json,
        "receipt_sha256": receipt,
        "matrix": fresh,
    }))
}
