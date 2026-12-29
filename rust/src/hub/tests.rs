//! Unit tests for the hub engine (pure temporary directories only).

use super::*;
use crate::hub_types::{HubContext, TargetSpec};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    library: PathBuf,
    workspace: PathBuf,
    home: PathBuf,
}

fn fixture() -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_path_buf();
    let library = root.join("library");
    let workspace = root.join("workspace");
    let home = root.join("home");
    fs::create_dir_all(&library).unwrap();
    fs::create_dir_all(&workspace).unwrap();
    fs::create_dir_all(&home).unwrap();
    Fixture {
        _temp: temp,
        root,
        library,
        workspace,
        home,
    }
}

fn write_skill(root: &Path, name: &str, description: &str) -> PathBuf {
    write_skill_full(
        root,
        name,
        description,
        "# skill\n\nUse this skill carefully.\n",
        &[],
    )
}

fn write_skill_full(
    root: &Path,
    name: &str,
    description: &str,
    body: &str,
    extra: &[(&str, &str)],
) -> PathBuf {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: \"{description}\"\n---\n\n{body}"),
    )
    .unwrap();
    fs::write(dir.join("LICENSE"), "MIT License\n").unwrap();
    for (relative, content) in extra {
        let path = dir.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }
    dir
}

fn target_spec(id: &str, dir: &Path) -> TargetSpec {
    TargetSpec {
        id: id.to_string(),
        label: id.to_string(),
        kind: "custom".to_string(),
        skills_dir: dir.to_path_buf(),
        instructions_file: None,
        mcp_file: None,
        cloud: false,
    }
}

fn ctx_for(fx: &Fixture, targets: Vec<TargetSpec>) -> HubContext {
    HubContext::new(fx.library.clone(), fx.workspace.clone(), targets)
}

fn copy_skill(library: &Path, name: &str, target_dir: &Path) {
    links::copy_dir_filtered(&library.join(name), &target_dir.join(name)).unwrap();
}

fn make_link(original: &Path, link: &Path) {
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(original, link).unwrap();
    }
    #[cfg(windows)]
    {
        // Normalize separators so `cmd mklink` never interprets a `/` as a switch.
        let link_norm: PathBuf = link.components().collect();
        let original_norm: PathBuf = original.components().collect();
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link_norm)
            .arg(&original_norm)
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");
    }
}

fn row<'a>(matrix: &'a Value, name: &str) -> &'a Value {
    matrix["matrix_rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == name)
        .unwrap()
}

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

#[test]
fn discover_targets_finds_only_existing_conventional_dirs() {
    let fx = fixture();
    let home = fx.home.clone();
    assert!(discover_targets(&home).is_empty());
    for relative in [
        ".claude/skills",
        ".codex/skills",
        ".agents/skills",
        ".config/opencode/skills",
        ".gemini/skills",
        ".cursor/skills",
    ] {
        fs::create_dir_all(home.join(relative)).unwrap();
    }
    let found = discover_targets(&home);
    let ids: Vec<&str> = found.iter().map(|target| target.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["claude", "codex", "agents", "opencode", "gemini", "cursor"]
    );
    assert!(found.iter().all(|target| !target.cloud));
    assert_eq!(found[0].label, "Claude Code");
    assert_eq!(found[0].kind, "claude");
    assert_eq!(found[0].skills_dir, home.join(".claude").join("skills"));
    assert!(found[0].instructions_file.is_none());

    // Gemini prefers .gemini/config/skills when present.
    fs::create_dir_all(home.join(".gemini/config/skills")).unwrap();
    let found = discover_targets(&home);
    let gemini = found.iter().find(|target| target.id == "gemini").unwrap();
    assert_eq!(gemini.skills_dir, home.join(".gemini/config/skills"));

    // .claude/skills is kept as its own target even when it links to .agents/skills.
    fs::remove_dir(home.join(".claude/skills")).unwrap();
    make_link(&home.join(".agents/skills"), &home.join(".claude/skills"));
    let found = discover_targets(&home);
    let ids: Vec<&str> = found.iter().map(|target| target.id.as_str()).collect();
    assert!(ids.contains(&"claude"));
    assert!(ids.contains(&"agents"));
}

// ---------------------------------------------------------------------------
// Matrix
// ---------------------------------------------------------------------------

#[test]
fn matrix_reports_synced_missing_and_drifted_cells() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    let t1 = fx.workspace.join("t1");
    let t2 = fx.workspace.join("t2");
    copy_skill(&fx.library, "alpha", &t1);
    fs::create_dir_all(&t2).unwrap();
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1), target_spec("t2", &t2)]);
    let m = matrix(&ctx).unwrap();
    assert_eq!(m["summary"]["library_count"], 1);
    assert_eq!(m["summary"]["target_count"], 2);
    assert_eq!(m["summary"]["updates_pending"], 0);
    let alpha = row(&m, "alpha");
    assert_eq!(alpha["in_library"], true);
    assert_eq!(alpha["per_target"]["t1"]["status"], "synced");
    assert_eq!(alpha["per_target"]["t1"]["glyph"], "●");
    assert_eq!(alpha["per_target"]["t1"]["in_selection"], true);
    assert_eq!(alpha["per_target"]["t2"]["status"], "missing");
    assert_eq!(alpha["per_target"]["t2"]["glyph"], "○");
    assert_eq!(alpha["per_target"]["t2"]["in_selection"], false);
    assert_eq!(m["library"][0]["audit"]["status"], "ok");
    assert_eq!(
        m["library"][0]["est_tokens_basis"],
        "SKILL.md bytes / 4 (rough heuristic)"
    );
    let md_len = fs::metadata(fx.library.join("alpha/SKILL.md"))
        .unwrap()
        .len();
    assert_eq!(m["library"][0]["est_tokens"], json!(md_len.div_ceil(4)));
    assert_eq!(m["library"][0]["tree_sha256"].as_str().unwrap().len(), 64);
    let t1_json = &m["targets"][0];
    assert_eq!(t1_json["mounted_count"], 1);
    assert_eq!(t1_json["token_budget_est"], 32000);
    assert_eq!(t1_json["skills"][0]["entry_kind"], "copy");
    assert_eq!(t1_json["skills"][0]["managed_by_organon"], false);

    // Modify the installed copy -> drifted.
    fs::write(
        t1.join("alpha/SKILL.md"),
        "---\nname: alpha\ndescription: \"Changed\"\n---\n\nModified.\n",
    )
    .unwrap();
    let m = matrix(&ctx).unwrap();
    let alpha = row(&m, "alpha");
    assert_eq!(alpha["per_target"]["t1"]["status"], "drifted");
    assert_eq!(alpha["per_target"]["t1"]["glyph"], "◐");
    assert_eq!(m["summary"]["updates_pending"], 1);
    assert_eq!(m["summary"]["drifted"], 1);
}

#[test]
fn matrix_reports_links_broken_links_and_non_library_skills() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    let t1 = fx.workspace.join("t1");
    fs::create_dir_all(&t1).unwrap();
    make_link(&fx.library.join("alpha"), &t1.join("alpha"));
    write_skill(
        &t1,
        "user-local",
        "A user skill that is not in the library.",
    );
    make_link(&fx.workspace.join("nowhere"), &t1.join("ghost"));
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);
    let m = matrix(&ctx).unwrap();
    let names: Vec<&str> = m["matrix_rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["alpha", "ghost", "user-local"]);
    assert_eq!(
        row(&m, "alpha")["per_target"]["t1"]["status"],
        "linked_shared"
    );
    assert_eq!(row(&m, "alpha")["per_target"]["t1"]["glyph"], "⛓");
    assert!(row(&m, "alpha")["per_target"]["t1"]["detail"]
        .as_str()
        .unwrap()
        .contains("shared source"));
    assert_eq!(
        row(&m, "ghost")["per_target"]["t1"]["status"],
        "broken_link"
    );
    assert_eq!(row(&m, "ghost")["per_target"]["t1"]["glyph"], "!");
    assert_eq!(row(&m, "user-local")["in_library"], false);
    assert_eq!(
        row(&m, "user-local")["per_target"]["t1"]["status"],
        "not_in_library"
    );
    assert_eq!(row(&m, "user-local")["per_target"]["t1"]["glyph"], "•");
    assert_eq!(m["summary"]["broken_links"], 1);
    assert_eq!(m["summary"]["drifted"], 1);
    assert_eq!(m["summary"]["updates_pending"], 0);

    let skills = m["targets"][0]["skills"].as_array().unwrap();
    let ghost = skills.iter().find(|s| s["name"] == "ghost").unwrap();
    assert_eq!(ghost["broken_link"], true);
    assert_eq!(ghost["is_link"], true);
    assert_eq!(ghost["tree_sha256"], Value::Null);
    let alpha = skills.iter().find(|s| s["name"] == "alpha").unwrap();
    assert_eq!(alpha["is_link"], true);
    assert_eq!(alpha["entry_kind"], "symlink");
    assert!(alpha["source_path"].as_str().unwrap().contains("alpha"));
}

#[test]
fn matrix_groups_shared_directories_and_shared_link_sources() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    let real = fx.workspace.join("real-skills");
    copy_skill(&fx.library, "alpha", &real);
    let alias = fx.workspace.join("alias-skills");
    make_link(&real, &alias);
    let t3 = fx.workspace.join("t3");
    let t4 = fx.workspace.join("t4");
    fs::create_dir_all(&t3).unwrap();
    fs::create_dir_all(&t4).unwrap();
    make_link(&fx.library.join("alpha"), &t3.join("alpha"));
    make_link(&fx.library.join("alpha"), &t4.join("alpha"));
    let ctx = ctx_for(
        &fx,
        vec![
            target_spec("alias", &alias),
            target_spec("real", &real),
            target_spec("t3", &t3),
            target_spec("t4", &t4),
        ],
    );
    let m = matrix(&ctx).unwrap();
    let shared = m["shared_directories"].as_array().unwrap();
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0]["targets"], json!(["alias", "real"]));
    assert!(shared[0]["note"]
        .as_str()
        .unwrap()
        .contains("affects the other"));
    assert_eq!(m["targets"][0]["shared_directories_with"], json!(["real"]));
    assert_eq!(m["targets"][1]["shared_directories_with"], json!(["alias"]));
    let alpha = row(&m, "alpha");
    assert_eq!(alpha["per_target"]["alias"]["status"], "linked_shared");
    assert_eq!(alpha["per_target"]["real"]["status"], "linked_shared");
    assert!(alpha["per_target"]["alias"]["detail"]
        .as_str()
        .unwrap()
        .contains("Shared directory"));
    assert_eq!(alpha["per_target"]["t3"]["status"], "linked_shared");
    let t3_detail = alpha["per_target"]["t3"]["detail"].as_str().unwrap();
    let t4_detail = alpha["per_target"]["t4"]["detail"].as_str().unwrap();
    assert!(t3_detail.contains("shared source"));
    assert!(t3_detail.contains("t4"));
    assert!(t4_detail.contains("t3"));
}

#[test]
fn matrix_handles_missing_library_and_reports_static_conflicts() {
    let fx = fixture();
    let missing_library = fx.root.join("no-such-library");
    let ctx = HubContext::new(missing_library, fx.workspace.clone(), vec![]);
    let m = matrix(&ctx).unwrap();
    assert_eq!(m["summary"]["library_count"], 0);
    assert_eq!(m["targets"], json!([]));

    let fx2 = fixture();
    write_skill(
        &fx2.library,
        "alpha",
        "Summarize research notes carefully with citations and limits.",
    );
    write_skill(
        &fx2.library,
        "beta",
        "Summarize research notes carefully with citations and limits.",
    );
    write_skill_full(
        &fx2.library,
        "folder-name",
        "placeholder",
        "# x\n\nBody.\n",
        &[],
    );
    fs::write(
        fx2.library.join("folder-name/SKILL.md"),
        "---\nname: other-name\ndescription: \"Unique topic words zebra quartz.\"\n---\n\n# x\n",
    )
    .unwrap();
    let ctx2 = ctx_for(&fx2, vec![]);
    let m2 = matrix(&ctx2).unwrap();
    let conflicts = m2["conflicts"].as_array().unwrap();
    assert!(conflicts
        .iter()
        .any(|conflict| conflict["type"] == "description_overlap"
            && conflict["skills"] == json!(["alpha", "beta"])));
    assert!(conflicts
        .iter()
        .any(|conflict| conflict["type"] == "name_mismatch"
            && conflict["skills"] == json!(["folder-name"])));
    assert_eq!(m2["summary"]["conflicts_count"], json!(conflicts.len()));
    assert_eq!(m2["library"][2]["audit"]["status"], "error");
}

// ---------------------------------------------------------------------------
// Skill detail
// ---------------------------------------------------------------------------

#[test]
fn skill_detail_reports_capabilities_audit_and_targets() {
    let fx = fixture();
    let home_like = ["/", "home", "/data/notes.txt"].concat();
    let script = format!("PATH = \"{home_like}\"\nprint(PATH)\n");
    write_skill_full(
        &fx.library,
        "summarizer",
        "Summarize notes with citations.",
        "# summarizer\n\nSummarize the input.\n",
        &[
            ("scripts/summarize.py", &script),
            ("references/guide.md", "Guide\n"),
        ],
    );
    write_skill_full(
        &fx.library,
        "plain",
        "Plain skill without scripts.",
        "# plain\n\nNo scripts here.\n",
        &[],
    );
    let t1 = fx.workspace.join("t1");
    fs::create_dir_all(&t1).unwrap();
    make_link(&fx.library.join("summarizer"), &t1.join("summarizer"));
    let ctx = ctx_for(
        &fx,
        vec![
            target_spec("t1", &t1),
            target_spec("t2", &fx.workspace.join("t2")),
        ],
    );
    let detail = skill_detail(&ctx, "summarizer").unwrap();
    assert_eq!(detail["name"], "summarizer");
    assert_eq!(detail["description"], "Summarize notes with citations.");
    assert_eq!(detail["capabilities"]["has_scripts"], true);
    assert_eq!(
        detail["capabilities"]["scripts"],
        json!(["scripts/summarize.py"])
    );
    assert_eq!(detail["capabilities"]["has_references"], true);
    assert_eq!(
        detail["capabilities"]["reference_files"],
        json!(["references/guide.md"])
    );
    assert_eq!(detail["capabilities"]["has_local_paths"], true);
    assert_eq!(
        detail["compatibility_note"],
        "Static capability check only — not a model performance claim."
    );
    assert!(detail["compatibility"]["local_harness"].is_string());
    assert!(detail["compatibility"]["cloud_code_execution"].is_string());
    assert!(detail["compatibility"]["chat_only"].is_string());
    assert!(detail["compatibility"]["degradations"].is_array());
    assert_eq!(detail["est_tokens"], detail["params_tokens"]);
    assert_eq!(detail["tree_sha256"].as_str().unwrap().len(), 64);
    let targets = detail["targets"].as_array().unwrap();
    let t1_info = targets.iter().find(|item| item["id"] == "t1").unwrap();
    assert_eq!(t1_info["status"], "linked_shared");
    assert_eq!(t1_info["state_label"], "Active · Shared");
    assert_eq!(t1_info["entry_kind"], "symlink");
    let t2_info = targets.iter().find(|item| item["id"] == "t2").unwrap();
    assert_eq!(t2_info["status"], "missing");
    assert_eq!(t2_info["state_label"], "Not installed");
    assert_eq!(detail["audit"]["status"], "ok");

    let plain = skill_detail(&ctx, "plain").unwrap();
    assert_eq!(plain["capabilities"]["has_scripts"], false);
    assert_eq!(plain["capabilities"]["has_local_paths"], false);
    assert_eq!(
        skill_detail(&ctx, "missing-skill").unwrap_err().code,
        "not_found"
    );
    assert_eq!(
        skill_detail(&ctx, "../alpha").unwrap_err().code,
        "invalid_input"
    );
}

#[test]
fn local_path_detection_ignores_urls_and_detects_drive_and_home_paths() {
    let drive_text = format!("open {}:/data/file.txt", 'C');
    assert!(text_has_local_path(&drive_text));
    let tilde = ["~", "/notes"].concat();
    assert!(text_has_local_path(&format!("see {tilde}")));
    let home_like = ["/", "home", "/x"].concat();
    assert!(text_has_local_path(&format!("p = \"{home_like}\"")));
    assert!(!text_has_local_path("url = \"https://example.com/a/b\""));
    assert!(!text_has_local_path("relative/path and plain words"));
}

// ---------------------------------------------------------------------------
// Plan / apply roundtrip and optimistic concurrency
// ---------------------------------------------------------------------------

#[test]
fn plan_apply_copy_roundtrip_and_managed_manifest() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    write_skill(&fx.library, "beta", "Beta fixture skill for matrix tests.");
    let t1 = fx.workspace.join("t1");
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);
    let req = json!({"target_id": "t1", "skills": ["beta", "alpha", "alpha"], "link_mode": "copy"});
    let p1 = plan(&ctx, &req).unwrap();
    assert_eq!(
        p1["summary"],
        json!({"add": 2, "update": 0, "unchanged": 0, "remove": 0})
    );
    assert_eq!(
        p1["selection"]["changes"][0]["skills"],
        json!(["alpha", "beta"])
    );
    assert_eq!(p1["selection"]["changes"][0]["remove_skills"], json!([]));
    assert_eq!(p1["selection"]["changes"][0]["prune_managed"], false);
    assert_eq!(p1["selection"]["changes"][0]["link_mode"], "copy");
    assert_eq!(
        p1["safety"],
        json!({"backup_on_apply": true, "link_only_unlink": true, "snapshot_pinned": true})
    );
    let plan_id = p1["plan_id"].as_str().unwrap().to_string();
    assert_eq!(plan_id.len(), 64);
    assert!(!t1.join("alpha").exists());
    assert_eq!(plan(&ctx, &req).unwrap()["plan_id"], p1["plan_id"]);
    let p_link = plan(
        &ctx,
        &json!({"target_id": "t1", "skills": ["alpha", "beta"], "link_mode": "link"}),
    )
    .unwrap();
    assert_ne!(p_link["plan_id"], p1["plan_id"]);

    // Wrong plan id -> stale_plan with no writes.
    let stale = apply(
        &ctx,
        &json!({"selection": p1["selection"], "expected_plan_id": "0".repeat(64)}),
    )
    .unwrap_err();
    assert_eq!(stale.code, "stale_plan");
    assert!(!t1.join("alpha").exists());

    let applied = apply(
        &ctx,
        &json!({"selection": p1["selection"], "expected_plan_id": plan_id.clone()}),
    )
    .unwrap();
    assert!(applied["txn_id"].as_str().unwrap().starts_with("txn_"));
    assert_eq!(applied["applied"]["add"], 2);
    assert_eq!(applied["applied"]["update"], 0);
    assert_eq!(applied["receipt_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(
        applied["matrix"]["matrix_rows"][0]["per_target"]["t1"]["status"],
        "synced"
    );
    assert_eq!(
        fs::read_to_string(t1.join("alpha/SKILL.md")).unwrap(),
        fs::read_to_string(fx.library.join("alpha/SKILL.md")).unwrap()
    );
    let managed = read_managed(&t1);
    assert!(managed.contains("alpha") && managed.contains("beta"));

    // Old plan id is stale after the state changed.
    let stale_again = apply(
        &ctx,
        &json!({"selection": p1["selection"], "expected_plan_id": p1["plan_id"]}),
    )
    .unwrap_err();
    assert_eq!(stale_again.code, "stale_plan");

    // Fresh plan reports unchanged.
    let p4 = plan(&ctx, &req).unwrap();
    assert_eq!(p4["summary"]["unchanged"], 2);
    let applied2 = apply(
        &ctx,
        &json!({"selection": p4["selection"], "expected_plan_id": p4["plan_id"]}),
    )
    .unwrap();
    assert_eq!(applied2["applied"]["unchanged"], 2);
    assert_eq!(applied2["applied"]["add"], 0);

    let history_value = history(&ctx).unwrap();
    let transactions = history_value["transactions"].as_array().unwrap();
    assert_eq!(transactions.len(), 2);
    let first_txn = transactions
        .iter()
        .find(|txn| txn["txn_id"] == applied["txn_id"])
        .unwrap();
    assert_eq!(first_txn["status"], "applied");
    assert_eq!(first_txn["can_undo"], true);
    assert_eq!(first_txn["target_id"], "t1");
    assert_eq!(first_txn["add"], 2);
}

#[test]
fn apply_update_moves_old_dir_to_backup_and_undo_restores_bytes() {
    let fx = fixture();
    write_skill_full(
        &fx.library,
        "alpha",
        "Updated description.",
        "# alpha\n\nNew body line.\n",
        &[("references/new.md", "new\n")],
    );
    let t1 = fx.workspace.join("t1");
    write_skill_full(
        &t1,
        "alpha",
        "Old description.",
        "# alpha\n\nOld body line.\n",
        &[("references/old.md", "old\n")],
    );
    let old_md = fs::read(t1.join("alpha/SKILL.md")).unwrap();
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);
    let p = plan(
        &ctx,
        &json!({"target_id": "t1", "skills": ["alpha"], "link_mode": "copy"}),
    )
    .unwrap();
    assert_eq!(p["summary"]["update"], 1);
    let action = &p["actions"][0];
    assert_eq!(action["op"], "update");
    assert_eq!(action["entry_kind_before"], "copy");
    assert_eq!(action["entry_kind_after"], "copy");
    let reason = action["reason"].as_str().unwrap();
    assert!(reason.contains("changed: SKILL.md"));
    assert!(reason.contains("added: references/new.md"));
    assert!(reason.contains("removed: references/old.md"));
    let diff = action["diff"].as_array().unwrap();
    assert!(diff
        .iter()
        .any(|line| line["kind"] == "-" && line["text"] == "Old body line."));
    assert!(diff
        .iter()
        .any(|line| line["kind"] == "+" && line["text"] == "New body line."));

    // Target changed after preview -> stale_plan and nothing written.
    fs::write(t1.join("alpha/extra.txt"), "extra").unwrap();
    let err = apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap_err();
    assert_eq!(err.code, "stale_plan");
    assert!(t1.join("alpha/extra.txt").is_file());

    let p2 = plan(
        &ctx,
        &json!({"target_id": "t1", "skills": ["alpha"], "link_mode": "copy"}),
    )
    .unwrap();
    let applied = apply(
        &ctx,
        &json!({"selection": p2["selection"], "expected_plan_id": p2["plan_id"]}),
    )
    .unwrap();
    assert_eq!(applied["applied"]["update"], 1);
    assert_eq!(
        fs::read_to_string(t1.join("alpha/SKILL.md")).unwrap(),
        fs::read_to_string(fx.library.join("alpha/SKILL.md")).unwrap()
    );
    assert!(t1.join("alpha/references/new.md").is_file());
    assert!(!t1.join("alpha/references/old.md").exists());

    let txn_id = applied["txn_id"].as_str().unwrap().to_string();
    let backup_skill = fx
        .workspace
        .join(".organon/backups")
        .join(&txn_id)
        .join("items/t1/alpha");
    assert_eq!(fs::read(backup_skill.join("SKILL.md")).unwrap(), old_md);

    let undone = undo(&ctx, &txn_id).unwrap();
    assert_eq!(undone["undone"], true);
    assert_eq!(undone["restored"], 1);
    assert_eq!(undone["skipped_external_changes"], json!([]));
    assert_eq!(fs::read(t1.join("alpha/SKILL.md")).unwrap(), old_md);
    assert!(t1.join("alpha/references/old.md").is_file());
    assert!(!t1.join("alpha/references/new.md").exists());

    let history_value = history(&ctx).unwrap();
    let txn = history_value["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["txn_id"] == txn_id.as_str())
        .unwrap();
    assert_eq!(txn["status"], "undone");
    assert_eq!(txn["can_undo"], false);
}

#[test]
fn removing_one_linked_target_preserves_source_and_other_target_link() {
    let fx = fixture();
    let lib_alpha = write_skill_full(
        &fx.library,
        "alpha",
        "Alpha shared source skill.",
        "# alpha\n\nBody.\n",
        &[("references/proof.txt", "proof-content\n")],
    );
    let t1 = fx.workspace.join("t1");
    let t2 = fx.workspace.join("t2");
    fs::create_dir_all(&t1).unwrap();
    fs::create_dir_all(&t2).unwrap();
    make_link(&lib_alpha, &t1.join("alpha"));
    make_link(&lib_alpha, &t2.join("alpha"));
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1), target_spec("t2", &t2)]);
    let p = plan(
        &ctx,
        &json!({"target_id": "t1", "remove_skills": ["alpha"]}),
    )
    .unwrap();
    assert_eq!(p["summary"]["remove"], 1);
    assert_eq!(p["actions"][0]["op"], "remove");
    assert!(p["actions"][0]["diff"]
        .as_array()
        .unwrap()
        .iter()
        .all(|line| line["kind"] == "-"));
    let applied = apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap();
    assert_eq!(applied["applied"]["remove"], 1);
    assert!(links::path_is_absent(&t1.join("alpha")));
    assert!(fs::read_to_string(lib_alpha.join("SKILL.md"))
        .unwrap()
        .contains("Body."));
    assert_eq!(
        fs::read_to_string(lib_alpha.join("references/proof.txt")).unwrap(),
        "proof-content\n"
    );
    assert!(fs::read_to_string(t2.join("alpha/SKILL.md"))
        .unwrap()
        .contains("Body."));
    let m = matrix(&ctx).unwrap();
    assert_eq!(row(&m, "alpha")["per_target"]["t1"]["status"], "missing");
    assert_eq!(
        row(&m, "alpha")["per_target"]["t2"]["status"],
        "linked_shared"
    );
    assert_eq!(m["summary"]["broken_links"], 0);

    let txn_id = applied["txn_id"].as_str().unwrap();
    let undone = undo(&ctx, txn_id).unwrap();
    assert_eq!(undone["undone"], true);
    assert!(fs::read_to_string(t1.join("alpha/SKILL.md"))
        .unwrap()
        .contains("Body."));
    assert_eq!(
        fs::read_to_string(lib_alpha.join("references/proof.txt")).unwrap(),
        "proof-content\n"
    );
    assert!(fs::read_to_string(t2.join("alpha/SKILL.md"))
        .unwrap()
        .contains("Body."));
}

#[test]
fn prune_managed_keeps_unmanaged_and_remove_skills_turns_off_non_library() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    let t1 = fx.workspace.join("t1");
    copy_skill(&fx.library, "alpha", &t1);
    write_skill(&t1, "user-tool", "A skill owned by the user, not managed.");
    write_skill(
        &t1,
        "legacy-tool",
        "A managed skill no longer in the library.",
    );
    fs::write(
        t1.join(".organon-managed.json"),
        json!({"schema": "organon.managed.v1", "skills": ["alpha", "legacy-tool"]}).to_string(),
    )
    .unwrap();
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);
    let p = plan(
        &ctx,
        &json!({"target_id": "t1", "skills": ["alpha"], "prune_managed": true}),
    )
    .unwrap();
    assert_eq!(
        p["summary"],
        json!({"add": 0, "update": 0, "unchanged": 1, "remove": 1})
    );
    let remove_action = p["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["op"] == "remove")
        .unwrap();
    assert_eq!(remove_action["skill"], "legacy-tool");
    assert!(remove_action["reason"]
        .as_str()
        .unwrap()
        .contains("prune_managed"));
    let applied = apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap();
    assert_eq!(applied["applied"]["remove"], 1);
    assert!(!t1.join("legacy-tool").exists());
    assert!(t1.join("alpha").is_dir());
    assert!(t1.join("user-tool/SKILL.md").is_file());
    let backup = fx
        .workspace
        .join(".organon/backups")
        .join(applied["txn_id"].as_str().unwrap())
        .join("items/t1/legacy-tool/SKILL.md");
    assert!(backup.is_file());

    // Incremental mode: remove_skills turns off a non-library skill; library skills stay on
    // on disk and produce no unrelated unchanged rows (pure toggle semantics).
    let p2 = plan(
        &ctx,
        &json!({"target_id": "t1", "remove_skills": ["user-tool"]}),
    )
    .unwrap();
    assert_eq!(
        p2["summary"],
        json!({"add": 0, "update": 0, "unchanged": 0, "remove": 1})
    );
    apply(
        &ctx,
        &json!({"selection": p2["selection"], "expected_plan_id": p2["plan_id"]}),
    )
    .unwrap();
    assert!(!t1.join("user-tool").exists());
    assert!(t1.join("alpha").is_dir());

    // Explicit empty skills list removes library skills but keeps non-library unmanaged skills.
    write_skill(&t1, "another-user", "Another user skill.");
    let p3 = plan(&ctx, &json!({"target_id": "t1", "skills": []})).unwrap();
    assert_eq!(p3["summary"]["remove"], 1);
    assert_eq!(p3["actions"][0]["skill"], "alpha");
    apply(
        &ctx,
        &json!({"selection": p3["selection"], "expected_plan_id": p3["plan_id"]}),
    )
    .unwrap();
    assert!(!t1.join("alpha").exists());
    assert!(t1.join("another-user/SKILL.md").is_file());
}

#[test]
fn plan_relinks_broken_link_via_update() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    let t1 = fx.workspace.join("t1");
    fs::create_dir_all(&t1).unwrap();
    make_link(&fx.workspace.join("nowhere"), &t1.join("alpha"));
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);
    let m = matrix(&ctx).unwrap();
    assert_eq!(
        row(&m, "alpha")["per_target"]["t1"]["status"],
        "broken_link"
    );
    let p = plan(
        &ctx,
        &json!({"target_id": "t1", "skills": ["alpha"], "link_mode": "copy"}),
    )
    .unwrap();
    assert_eq!(p["summary"]["update"], 1);
    assert_eq!(p["actions"][0]["entry_kind_before"], "broken_link");
    assert_eq!(p["actions"][0]["entry_kind_after"], "copy");
    assert!(p["warnings"].as_array().unwrap().iter().any(|warning| {
        warning
            .as_str()
            .unwrap()
            .contains("Existing link will be unlinked (source left untouched)")
    }));
    let applied = apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap();
    assert_eq!(applied["applied"]["update"], 1);
    assert_eq!(
        applied["matrix"]["matrix_rows"][0]["per_target"]["t1"]["status"],
        "synced"
    );
    let undone = undo(&ctx, applied["txn_id"].as_str().unwrap()).unwrap();
    if undone["undone"].as_bool().unwrap_or(false) {
        assert_eq!(
            undone["matrix"]["matrix_rows"][0]["per_target"]["t1"]["status"],
            "broken_link"
        );
    } else {
        // Without link privileges a dangling junction cannot be recreated; reported honestly.
        assert!(!undone["skipped_external_changes"]
            .as_array()
            .unwrap()
            .is_empty());
    }
}

#[test]
fn undo_skips_externally_modified_added_skill_and_reports_partial() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    let t1 = fx.workspace.join("t1");
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);
    let p = plan(&ctx, &json!({"target_id": "t1", "skills": ["alpha"]})).unwrap();
    let applied = apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap();
    let txn_id = applied["txn_id"].as_str().unwrap();
    fs::write(t1.join("alpha/SKILL.md"), "external edit\n").unwrap();
    let undone = undo(&ctx, txn_id).unwrap();
    assert_eq!(undone["undone"], false);
    assert_eq!(undone["restored"], 0);
    let skipped = undone["skipped_external_changes"].as_array().unwrap();
    assert_eq!(skipped.len(), 1);
    assert!(skipped[0].as_str().unwrap().contains("alpha"));
    assert_eq!(
        fs::read_to_string(t1.join("alpha/SKILL.md")).unwrap(),
        "external edit\n"
    );
    let history_value = history(&ctx).unwrap();
    let txn = history_value["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["txn_id"] == txn_id)
        .unwrap();
    assert_eq!(txn["status"], "partially_modified");
    assert_eq!(txn["can_undo"], false);
}

#[test]
fn undo_skips_entry_added_externally_after_remove() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    let t1 = fx.workspace.join("t1");
    copy_skill(&fx.library, "alpha", &t1);
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);
    let p = plan(
        &ctx,
        &json!({"target_id": "t1", "remove_skills": ["alpha"]}),
    )
    .unwrap();
    let applied = apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap();
    write_skill(&t1, "alpha", "Externally recreated skill.");
    let undone = undo(&ctx, applied["txn_id"].as_str().unwrap()).unwrap();
    assert_eq!(undone["undone"], false);
    assert_eq!(undone["restored"], 0);
    assert!(!undone["skipped_external_changes"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(fs::read_to_string(t1.join("alpha/SKILL.md"))
        .unwrap()
        .contains("Externally recreated"));
}

#[test]
fn undo_of_add_moves_new_directory_to_lossless_archive_and_is_idempotent() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    let t1 = fx.workspace.join("t1");
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);
    let p = plan(&ctx, &json!({"target_id": "t1", "skills": ["alpha"]})).unwrap();
    let applied = apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap();
    let txn_id = applied["txn_id"].as_str().unwrap().to_string();
    let undone = undo(&ctx, &txn_id).unwrap();
    assert_eq!(undone["undone"], true);
    assert_eq!(undone["restored"], 1);
    assert!(links::path_is_absent(&t1.join("alpha")));
    let archived = fx
        .workspace
        .join(".organon/backups")
        .join(&txn_id)
        .join("undone_new/t1/alpha/SKILL.md");
    assert!(archived.is_file());
    let again = undo(&ctx, &txn_id).unwrap();
    assert_eq!(again["restored"], 0);
    assert_eq!(again["undone"], true);
    assert_eq!(undo(&ctx, "txn_missing").unwrap_err().code, "not_found");
    assert_eq!(undo(&ctx, "../bad").unwrap_err().code, "invalid_input");
}

#[test]
fn multi_target_changes_plan_apply_roundtrip() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    write_skill(&fx.library, "beta", "Beta fixture skill for matrix tests.");
    let t1 = fx.workspace.join("t1");
    let t2 = fx.workspace.join("t2");
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1), target_spec("t2", &t2)]);
    let req = json!({"changes": [
        {"target_id": "t2", "skills": ["beta"], "link_mode": "copy"},
        {"target_id": "t1", "skills": ["alpha", "beta"], "remove_skills": ["ghost"], "prune_managed": true},
    ]});
    let p = plan(&ctx, &req).unwrap();
    assert_eq!(
        p["summary"],
        json!({"add": 3, "update": 0, "unchanged": 0, "remove": 0})
    );
    assert_eq!(p["changes_summary"].as_array().unwrap().len(), 2);
    assert_eq!(p["changes_summary"][0]["target_id"], "t1");
    assert_eq!(p["changes_summary"][0]["summary"]["add"], 2);
    assert_eq!(p["changes_summary"][1]["target_id"], "t2");
    assert_eq!(p["selection"]["changes"][0]["target_id"], "t1");
    assert_eq!(p["selection"]["changes"][1]["target_id"], "t2");
    assert_eq!(p["target_id"], "t1,t2");
    assert!(p["actions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|action| action["target_id"] == "t2" && action["skill"] == "beta"));
    let applied = apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap();
    assert_eq!(applied["applied"]["add"], 3);
    assert!(t1.join("alpha/SKILL.md").is_file());
    assert!(t1.join("beta/SKILL.md").is_file());
    assert!(t2.join("beta/SKILL.md").is_file());
    assert!(!t2.join("alpha").exists());
    let rows = applied["matrix"]["matrix_rows"].as_array().unwrap();
    let alpha_row = rows.iter().find(|item| item["name"] == "alpha").unwrap();
    assert_eq!(alpha_row["per_target"]["t1"]["status"], "synced");
    assert_eq!(alpha_row["per_target"]["t2"]["status"], "missing");
    let txn = history(&ctx).unwrap()["transactions"][0].clone();
    assert_eq!(txn["target_id"], "t1,t2");
}

#[test]
fn link_mode_link_creates_symlink_or_falls_back_to_copy_with_warning() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    let t1 = fx.workspace.join("t1");
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);
    let p = plan(
        &ctx,
        &json!({"target_id": "t1", "skills": ["alpha"], "link_mode": "link"}),
    )
    .unwrap();
    assert_eq!(p["actions"][0]["entry_kind_after"], "symlink");
    let applied = apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap();
    let warnings = applied["applied"]["warnings"].as_array().unwrap();
    assert!(warnings.iter().all(|w| w.is_string()));
    let info = links::inspect_entry(&t1.join("alpha"));
    assert!(info.exists);
    if info.is_link {
        assert_eq!(
            applied["matrix"]["matrix_rows"][0]["per_target"]["t1"]["status"],
            "linked_shared"
        );
        assert_eq!(
            applied["matrix"]["matrix_rows"][0]["per_target"]["t1"]["glyph"],
            "⛓"
        );
    } else {
        #[cfg(windows)]
        {
            assert!(warnings.iter().any(|warning| warning
                .as_str()
                .unwrap()
                .contains("Symlink privilege unavailable; installed as copy")));
            assert_eq!(
                applied["matrix"]["matrix_rows"][0]["per_target"]["t1"]["status"],
                "synced"
            );
        }
        #[cfg(unix)]
        panic!("symlink creation unexpectedly failed on Unix");
    }
    assert_eq!(
        fs::read_to_string(t1.join("alpha/SKILL.md")).unwrap(),
        fs::read_to_string(fx.library.join("alpha/SKILL.md")).unwrap()
    );
    // Requesting copy mode later relinks/updates a linked entry even when content matches.
    let p2 = plan(
        &ctx,
        &json!({"target_id": "t1", "skills": ["alpha"], "link_mode": "copy"}),
    )
    .unwrap();
    if info.is_link {
        assert_eq!(p2["summary"]["update"], 1);
        assert!(p2["actions"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("Link mode changed"));
        assert!(p2["warnings"].as_array().unwrap().iter().any(|warning| {
            warning
                .as_str()
                .unwrap()
                .contains("Existing link will be unlinked (source left untouched)")
        }));
    } else {
        assert_eq!(p2["summary"]["unchanged"], 1);
    }
}

#[test]
fn update_of_existing_link_unlinks_only_and_leaves_link_source_untouched() {
    let fx = fixture();
    write_skill_full(
        &fx.library,
        "alpha",
        "Library alpha skill.",
        "# alpha\n\nLibrary body.\n",
        &[],
    );
    let other = fx.workspace.join("other-source");
    write_skill_full(
        &other,
        "alpha",
        "Other alpha skill.",
        "# alpha\n\nOther body.\n",
        &[],
    );
    let other_md = fs::read(other.join("alpha/SKILL.md")).unwrap();
    let t1 = fx.workspace.join("t1");
    fs::create_dir_all(&t1).unwrap();
    make_link(&other.join("alpha"), &t1.join("alpha"));
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);
    let p = plan(
        &ctx,
        &json!({"target_id": "t1", "skills": ["alpha"], "link_mode": "copy"}),
    )
    .unwrap();
    assert_eq!(p["summary"]["update"], 1);
    assert_eq!(p["actions"][0]["entry_kind_before"], "symlink");
    assert!(p["warnings"].as_array().unwrap().iter().any(|warning| {
        warning
            .as_str()
            .unwrap()
            .contains("Existing link will be unlinked (source left untouched)")
    }));
    let applied = apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap();
    assert_eq!(applied["applied"]["update"], 1);
    assert_eq!(fs::read(other.join("alpha/SKILL.md")).unwrap(), other_md);
    let info = links::inspect_entry(&t1.join("alpha"));
    assert!(!info.is_link && info.is_dir);
    assert_eq!(
        fs::read_to_string(t1.join("alpha/SKILL.md")).unwrap(),
        fs::read_to_string(fx.library.join("alpha/SKILL.md")).unwrap()
    );
    let undone = undo(&ctx, applied["txn_id"].as_str().unwrap()).unwrap();
    assert_eq!(undone["undone"], true);
    assert_eq!(fs::read(t1.join("alpha/SKILL.md")).unwrap(), other_md);
    assert_eq!(fs::read(other.join("alpha/SKILL.md")).unwrap(), other_md);
}

#[test]
fn cloud_target_staging_reports_exported_unverified_and_apply_uses_copy() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    let ctx = ctx_for(&fx, vec![]);
    let state = save_target(
        &ctx,
        &json!({"id": "cloud-claude", "label": "Cloud Claude", "kind": "cloud_claude"}),
    )
    .unwrap();
    let target_json = &state["targets"][0];
    assert_eq!(target_json["cloud"], true);
    assert_eq!(target_json["kind"], "cloud_claude");
    let staging = fx
        .workspace
        .join(".organon/cloud-exports/cloud-claude/skills");
    assert_eq!(
        links::canonical_key(Path::new(target_json["skills_dir"].as_str().unwrap())),
        links::canonical_key(&staging)
    );
    assert!(!staging.exists());
    let p = plan(
        &ctx,
        &json!({"target_id": "cloud-claude", "skills": ["alpha"], "link_mode": "link"}),
    )
    .unwrap();
    assert_eq!(p["actions"][0]["entry_kind_after"], "copy");
    let applied = apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap();
    assert_eq!(applied["applied"]["add"], 1);
    assert_eq!(
        applied["matrix"]["matrix_rows"][0]["per_target"]["cloud-claude"]["status"],
        "exported_unverified"
    );
    assert_eq!(
        applied["matrix"]["matrix_rows"][0]["per_target"]["cloud-claude"]["glyph"],
        "↗"
    );
    assert!(staging.join("alpha/SKILL.md").is_file());
    assert!(staging.join(".organon-export-meta.json").is_file());
    assert_eq!(
        applied["matrix"]["targets"][0]["skills"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(applied["matrix"]["summary"]["updates_pending"], 0);
}

// ---------------------------------------------------------------------------
// Validation, sandbox, targets, collections, create_skill
// ---------------------------------------------------------------------------

#[test]
fn plan_validates_targets_skills_and_modes_and_apply_enforces_sandbox() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    let outside = fx.root.join("outside-target");
    fs::create_dir_all(&outside).unwrap();
    let ctx = ctx_for(&fx, vec![target_spec("outside", &outside)]);
    assert_eq!(
        plan(&ctx, &json!({"target_id": "nope", "skills": []}))
            .unwrap_err()
            .code,
        "not_found"
    );
    assert_eq!(
        plan(
            &ctx,
            &json!({"target_id": "outside", "skills": ["missing-skill"]})
        )
        .unwrap_err()
        .code,
        "invalid_input"
    );
    assert_eq!(
        plan(
            &ctx,
            &json!({"target_id": "outside", "skills": ["alpha"], "link_mode": "magic"})
        )
        .unwrap_err()
        .code,
        "invalid_input"
    );
    assert_eq!(
        plan(&ctx, &json!({"skills": ["alpha"]})).unwrap_err().code,
        "invalid_input"
    );
    assert_eq!(
        plan(
            &ctx,
            &json!({"target_id": "outside", "collection": "No Such"})
        )
        .unwrap_err()
        .code,
        "not_found"
    );
    // Read-only views work for targets outside allowed_roots.
    assert_eq!(matrix(&ctx).unwrap()["summary"]["target_count"], 1);
    let p = plan(
        &ctx,
        &json!({"target_id": "outside", "skills": ["alpha"], "link_mode": "copy"}),
    )
    .unwrap();
    assert_eq!(p["summary"]["add"], 1);
    // Apply enforces allowed_roots before writing anything.
    let err = apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap_err();
    assert_eq!(err.code, "sandbox_violation");
    assert!(!outside.join("alpha").exists());
    assert_eq!(
        apply(&ctx, &json!({"target_id": "outside", "skills": ["alpha"]}))
            .unwrap_err()
            .code,
        "invalid_input"
    );
}

#[test]
fn plan_resolves_collection_and_selection_roundtrip() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    write_skill(&fx.library, "beta", "Beta fixture skill for matrix tests.");
    write_skill(
        &fx.library,
        "gamma",
        "Gamma fixture skill for matrix tests.",
    );
    let t1 = fx.workspace.join("t1");
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);
    let p = plan(&ctx, &json!({"target_id": "t1", "collection": "Minimal"})).unwrap();
    assert_eq!(
        p["selection"]["changes"][0]["skills"],
        json!(["alpha", "beta"])
    );
    assert_eq!(p["summary"]["add"], 2);
    save_collection(&ctx, &json!({"name": "Only Gamma", "skills": ["gamma"]})).unwrap();
    let p2 = plan(
        &ctx,
        &json!({"target_id": "t1", "collection": "Only Gamma"}),
    )
    .unwrap();
    assert_eq!(p2["summary"]["add"], 1);
    assert_eq!(p2["actions"][0]["skill"], "gamma");
    let p3 = plan(&ctx, &json!({"selection": p2["selection"]})).unwrap();
    assert_eq!(p3["plan_id"], p2["plan_id"]);
}

#[test]
fn collections_defaults_save_upsert_delete_and_validation() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    write_skill(&fx.library, "beta", "Beta fixture skill for matrix tests.");
    write_skill(
        &fx.library,
        "gamma",
        "Gamma fixture skill for matrix tests.",
    );
    let ctx = ctx_for(&fx, vec![]);
    let defaults = list_collections(&ctx).unwrap();
    let list = defaults["collections"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["name"], "Full Library");
    assert_eq!(list[0]["skills"], json!(["alpha", "beta", "gamma"]));
    assert_eq!(list[1]["name"], "Minimal");
    assert_eq!(list[1]["skills"], json!(["alpha", "beta"]));
    for bad in ["", "bad/name", "bad\\name", "..", "bad@name"] {
        let err = save_collection(&ctx, &json!({"name": bad, "skills": ["alpha"]})).unwrap_err();
        assert_eq!(err.code, "invalid_input");
    }
    let too_long = "a".repeat(51);
    assert_eq!(
        save_collection(&ctx, &json!({"name": too_long, "skills": ["alpha"]}))
            .unwrap_err()
            .code,
        "invalid_input"
    );
    let saved = save_collection(
        &ctx,
        &json!({"name": "Research Bundle", "description": "Two skills", "skills": ["alpha", "gamma", "alpha"]}),
    )
    .unwrap();
    let list = saved["collections"].as_array().unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[2]["name"], "Research Bundle");
    assert_eq!(list[2]["skills"], json!(["alpha", "gamma"]));
    assert!(ctx.collections_file().is_file());
    let updated = save_collection(
        &ctx,
        &json!({"name": "Research Bundle", "description": "Updated", "skills": ["beta"]}),
    )
    .unwrap();
    let list = updated["collections"].as_array().unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[2]["skills"], json!(["beta"]));
    let reloaded = list_collections(&ctx).unwrap();
    assert_eq!(reloaded["collections"][2]["description"], "Updated");
    let deleted = delete_collection(&ctx, "Research Bundle").unwrap();
    assert_eq!(deleted["collections"].as_array().unwrap().len(), 2);
    assert_eq!(
        delete_collection(&ctx, "No Such").unwrap_err().code,
        "not_found"
    );
}

#[test]
fn save_target_validates_sandbox_and_delete_never_touches_files() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for matrix tests.",
    );
    let ctx = ctx_for(&fx, vec![]);
    let state = save_target(
        &ctx,
        &json!({"id": "local-claude", "label": "Local Claude", "kind": "claude", "skills_dir": ".claude/skills"}),
    )
    .unwrap();
    let info = &state["targets"][0];
    assert_eq!(info["id"], "local-claude");
    assert_eq!(
        links::canonical_key(Path::new(info["skills_dir"].as_str().unwrap())),
        links::canonical_key(&fx.workspace.join(".claude/skills"))
    );
    assert_eq!(state["workspace_label"], "workspace");
    assert_eq!(state["library_label"], "library");
    let saved: Value =
        serde_json::from_str(&fs::read_to_string(ctx.targets_file()).unwrap()).unwrap();
    assert_eq!(saved["targets"][0]["id"], "local-claude");
    assert_eq!(
        save_target(&ctx, &json!({"id": "Bad Id", "skills_dir": "x"}))
            .unwrap_err()
            .code,
        "invalid_input"
    );
    assert_eq!(
        save_target(
            &ctx,
            &json!({"id": "ok-id", "kind": "alien", "skills_dir": "x"})
        )
        .unwrap_err()
        .code,
        "invalid_input"
    );
    assert_eq!(
        save_target(&ctx, &json!({"id": "no-dir", "kind": "custom"}))
            .unwrap_err()
            .code,
        "invalid_input"
    );
    let outside = tempfile::tempdir().unwrap();
    let outside_dir = outside.path().join("skills");
    let err = save_target(
        &ctx,
        &json!({"id": "outside", "kind": "custom", "skills_dir": outside_dir.to_string_lossy()}),
    )
    .unwrap_err();
    assert_eq!(err.code, "sandbox_violation");
    fs::create_dir_all(fx.workspace.join("not-a-dir")).unwrap();
    fs::write(fx.workspace.join("not-a-dir/file"), "x").unwrap();
    let err = save_target(
        &ctx,
        &json!({"id": "file-target", "kind": "custom", "skills_dir": "not-a-dir/file"}),
    )
    .unwrap_err();
    assert_eq!(err.code, "invalid_input");
    let target_dir = fx.workspace.join(".claude/skills");
    copy_skill(&fx.library, "alpha", &target_dir);
    let state = delete_target(&ctx, "local-claude").unwrap();
    assert_eq!(state["targets"].as_array().unwrap().len(), 0);
    assert!(target_dir.join("alpha/SKILL.md").is_file());
}

#[test]
fn merge_discovered_targets_dedupes_by_canonical_skills_dir() {
    let fx = fixture();
    let home = fx.home.clone();
    fs::create_dir_all(home.join(".agents/skills")).unwrap();
    fs::create_dir_all(home.join(".cursor/skills")).unwrap();
    make_link(&home.join(".agents/skills"), &home.join(".claude/skills"));
    let ctx = ctx_for(&fx, vec![]);
    let state = merge_discovered_targets(&ctx, &home).unwrap();
    let ids: Vec<&str> = state["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|target| target["id"].as_str().unwrap())
        .collect();
    // claude comes first and resolves to .agents/skills, so the shared alias is merged once.
    assert_eq!(ids, vec!["claude", "cursor"]);
    let state2 = merge_discovered_targets(&ctx, &home).unwrap();
    assert_eq!(state2["targets"].as_array().unwrap().len(), 2);
    let ctx2 = ctx_for(
        &fx,
        vec![target_spec("agents", &home.join(".agents/skills"))],
    );
    let state3 = merge_discovered_targets(&ctx2, &home).unwrap();
    assert_eq!(state3["targets"].as_array().unwrap().len(), 2);
    let ids3: Vec<&str> = state3["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|target| target["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids3, vec!["agents", "cursor"]);
}

#[test]
fn create_skill_creates_audit_clean_template_and_rejects_invalid_input() {
    let fx = fixture();
    fs::write(fx.workspace.join("LICENSE"), "Custom MIT License\n").unwrap();
    let ctx = ctx_for(&fx, vec![]);
    let created = create_skill(
        &ctx,
        &json!({"name": "note-digest", "description": "Summarize \"notes\" cleanly.", "instructions": "Read the notes and list key points."}),
    )
    .unwrap();
    assert_eq!(created, json!({"created": true, "name": "note-digest"}));
    let dir = fx.library.join("note-digest");
    let skill_md = fs::read_to_string(dir.join("SKILL.md")).unwrap();
    assert!(skill_md.contains("name: note-digest"));
    assert!(skill_md.contains("# Note Digest"));
    assert!(skill_md.contains("Read the notes and list key points."));
    assert_eq!(
        fs::read_to_string(dir.join("LICENSE")).unwrap(),
        "Custom MIT License\n"
    );
    let m = matrix(&ctx).unwrap();
    assert_eq!(m["library"][0]["audit"]["status"], "ok");
    assert_eq!(
        m["library"][0]["description"],
        "Summarize \"notes\" cleanly."
    );
    let dup = create_skill(
        &ctx,
        &json!({"name": "note-digest", "description": "Again."}),
    )
    .unwrap_err();
    assert_eq!(dup.code, "invalid_input");
    for bad in [
        "Bad-Name",
        "-lead",
        "trail-",
        "double--hyphen",
        "has space",
        "../escape",
        "",
    ] {
        let err = create_skill(&ctx, &json!({"name": bad, "description": "x"})).unwrap_err();
        assert_eq!(err.code, "invalid_input");
    }
    let err = create_skill(&ctx, &json!({"name": "no-desc", "description": "   "})).unwrap_err();
    assert_eq!(err.code, "invalid_input");
    assert!(!fx.library.join("no-desc").exists());
    fs::remove_file(fx.workspace.join("LICENSE")).unwrap();
    create_skill(
        &ctx,
        &json!({"name": "plain-template", "description": "Plain template skill."}),
    )
    .unwrap();
    let license = fs::read_to_string(fx.library.join("plain-template/LICENSE")).unwrap();
    assert!(license.starts_with("MIT License"));
    assert_eq!(state_value(&ctx).unwrap()["targets"], json!([]));
}

#[test]
fn home_shortened_label_shortens_user_home_prefix() {
    if let Some(h) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let home_str = std::path::PathBuf::from(h)
            .to_string_lossy()
            .replace('\\', "/");
        let joined = format!("{home_str}/skills/demo");
        let label = super::home_shortened_label(&joined);
        assert_eq!(label, "~/skills/demo");
        assert!(label.starts_with('~'));
        assert!(!label.contains(":/"));
    }
    let other = "relative/only/path";
    assert_eq!(super::home_shortened_label(other), other);
}

#[test]
fn collections_accept_unicode_names_and_reject_traversal() {
    let fx = fixture();
    write_skill(
        &fx.library,
        "alpha",
        "Alpha fixture skill for unicode collections.",
    );
    let ctx = ctx_for(&fx, vec![]);
    let saved = save_collection(
        &ctx,
        &json!({"name": "科研 与 日常-分组", "description": "Unicode 分组名", "skills": ["alpha"]}),
    )
    .unwrap();
    let list = saved["collections"].as_array().unwrap();
    assert!(list
        .iter()
        .any(|c| c["name"] == "科研 与 日常-分组" && c["skills"] == json!(["alpha"])));
    let bad = save_collection(&ctx, &json!({"name": "../escape", "skills": []}));
    assert!(bad.is_err());
    let bad2 = save_collection(&ctx, &json!({"name": "bad\nname", "skills": []}));
    assert!(bad2.is_err());
}

// ---------------------------------------------------------------------------
// Pure toggle semantics, layered library, Skill Studio editor and import
// ---------------------------------------------------------------------------

fn assert_summary_matches_actions(plan_value: &Value) {
    let actions = plan_value["actions"].as_array().unwrap();
    let mut counts = BTreeMap::from([
        ("add", 0usize),
        ("update", 0usize),
        ("unchanged", 0usize),
        ("remove", 0usize),
    ]);
    for action in actions {
        let op = action["op"].as_str().unwrap();
        *counts.get_mut(op).unwrap() += 1;
    }
    for (key, expected) in &counts {
        assert_eq!(
            plan_value["summary"][*key],
            json!(*expected),
            "summary mismatch for {key}"
        );
    }
    let cs = plan_value["changes_summary"].as_array().unwrap();
    let cs_total: u64 = cs
        .iter()
        .map(|item| {
            let s = &item["summary"];
            s["add"].as_u64().unwrap_or(0)
                + s["update"].as_u64().unwrap_or(0)
                + s["unchanged"].as_u64().unwrap_or(0)
                + s["remove"].as_u64().unwrap_or(0)
        })
        .sum();
    assert_eq!(cs_total as usize, actions.len());
}

#[test]
fn toggle_incremental_never_touches_unrelated_or_drifted_skills() {
    let fx = fixture();
    write_skill(&fx.library, "alpha", "Alpha toggle source description.");
    write_skill(&fx.library, "beta", "Beta toggle source description.");
    write_skill(&fx.library, "gamma", "Gamma toggle source description.");
    let t1 = fx.workspace.join("t1");
    copy_skill(&fx.library, "alpha", &t1);
    copy_skill(&fx.library, "beta", &t1);
    let drifted_md = "---\nname: alpha\ndescription: \"Local drift\"\n---\n\nLOCAL-DRIFT-BYTES\n";
    fs::write(t1.join("alpha/SKILL.md"), drifted_md).unwrap();
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);

    // 1. Toggle remove beta: only beta appears in actions, drifted alpha untouched on disk.
    let p1 = plan(
        &ctx,
        &json!({"target_id": "t1", "add_skills": [], "remove_skills": ["beta"], "link_mode": "auto", "prune_managed": false}),
    )
    .unwrap();
    assert_eq!(
        p1["summary"],
        json!({"add": 0, "update": 0, "unchanged": 0, "remove": 1})
    );
    assert_summary_matches_actions(&p1);
    assert_eq!(p1["actions"].as_array().unwrap().len(), 1);
    assert_eq!(p1["actions"][0]["skill"], "beta");
    assert_eq!(p1["actions"][0]["op"], "remove");
    let change0 = &p1["selection"]["changes"][0];
    assert!(change0.get("skills").map(|v| v.is_null()).unwrap_or(true));
    assert!(
        change0.get("add_skills").is_none(),
        "empty add_skills omitted"
    );
    assert!(
        change0.get("update_skills").is_none(),
        "empty update_skills omitted"
    );

    let a1 = apply(
        &ctx,
        &json!({"selection": p1["selection"], "expected_plan_id": p1["plan_id"]}),
    )
    .unwrap();
    assert_eq!(a1["applied"]["remove"], 1);
    assert!(!t1.join("beta").exists());
    assert_eq!(
        fs::read_to_string(t1.join("alpha/SKILL.md")).unwrap(),
        drifted_md
    );
    let backup_beta = ctx
        .backups_dir()
        .join(a1["txn_id"].as_str().unwrap())
        .join("items/t1/beta/SKILL.md");
    assert!(backup_beta.is_file());

    // 2. Incremental add gamma: adds ONLY gamma, leaves alpha drifted and beta off.
    let p2 = plan(
        &ctx,
        &json!({"target_id": "t1", "add_skills": ["gamma"], "link_mode": "auto"}),
    )
    .unwrap();
    assert_eq!(
        p2["summary"],
        json!({"add": 1, "update": 0, "unchanged": 0, "remove": 0})
    );
    assert_summary_matches_actions(&p2);
    assert_eq!(p2["actions"].as_array().unwrap().len(), 1);
    apply(
        &ctx,
        &json!({"selection": p2["selection"], "expected_plan_id": p2["plan_id"]}),
    )
    .unwrap();
    assert!(t1.join("gamma/SKILL.md").is_file());
    assert_eq!(
        fs::read_to_string(t1.join("alpha/SKILL.md")).unwrap(),
        drifted_md
    );
    assert!(!t1.join("beta").exists());

    // 3. add_skills on already-mounted drifted alpha: unchanged only, never overwrites.
    let p3 = plan(
        &ctx,
        &json!({"target_id": "t1", "add_skills": ["alpha"], "link_mode": "link"}),
    )
    .unwrap();
    assert_eq!(
        p3["summary"],
        json!({"add": 0, "update": 0, "unchanged": 1, "remove": 0})
    );
    assert_summary_matches_actions(&p3);
    assert_eq!(p3["actions"].as_array().unwrap().len(), 1);
    assert_eq!(p3["actions"][0]["op"], "unchanged");
    assert_eq!(p3["actions"][0]["reason"], "Already enabled on target");
    assert_eq!(p3["actions"][0]["skill"], "alpha");

    // Broken link in add_skills -> relink update.
    let t_broken = fx.workspace.join("t-broken");
    fs::create_dir_all(&t_broken).unwrap();
    make_link(&fx.workspace.join("nowhere"), &t_broken.join("alpha"));
    let ctx_broken = ctx_for(&fx, vec![target_spec("tb", &t_broken)]);
    let pb = plan(
        &ctx_broken,
        &json!({"target_id": "tb", "add_skills": ["alpha"], "link_mode": "copy"}),
    )
    .unwrap();
    assert_eq!(pb["summary"]["update"], 1);
    assert_eq!(pb["actions"][0]["op"], "update");
    assert_eq!(pb["actions"][0]["entry_kind_before"], "broken_link");
    assert_summary_matches_actions(&pb);

    // remove_skills on unmounted skill -> no actions at all (not even unchanged).
    let p_not_mounted = plan(&ctx, &json!({"target_id": "t1", "remove_skills": ["beta"]})).unwrap();
    assert_eq!(
        p_not_mounted["summary"],
        json!({"add": 0, "update": 0, "unchanged": 0, "remove": 0})
    );
    assert!(p_not_mounted["actions"].as_array().unwrap().is_empty());

    // Unknown skill names in add_skills / update_skills rejected with invalid_input.
    assert_eq!(
        plan(
            &ctx,
            &json!({"target_id": "t1", "add_skills": ["missing-skill"]})
        )
        .unwrap_err()
        .code,
        "invalid_input"
    );
    assert_eq!(
        plan(
            &ctx,
            &json!({"target_id": "t1", "update_skills": ["missing-skill"]})
        )
        .unwrap_err()
        .code,
        "invalid_input"
    );

    // 4. Explicit update_skills DOES update drifted alpha to library version; gamma untouched.
    let p4 = plan(
        &ctx,
        &json!({"target_id": "t1", "update_skills": ["alpha"], "link_mode": "copy"}),
    )
    .unwrap();
    assert_eq!(
        p4["summary"],
        json!({"add": 0, "update": 1, "unchanged": 0, "remove": 0})
    );
    assert_summary_matches_actions(&p4);
    apply(
        &ctx,
        &json!({"selection": p4["selection"], "expected_plan_id": p4["plan_id"]}),
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(t1.join("alpha/SKILL.md")).unwrap(),
        fs::read_to_string(fx.library.join("alpha/SKILL.md")).unwrap()
    );
    assert!(t1.join("gamma/SKILL.md").is_file());
    assert!(!t1.join("beta").exists());

    // update_skills on matching skill obeys link_mode compatibility (copy now).
    let p5 = plan(
        &ctx,
        &json!({"target_id": "t1", "update_skills": ["alpha"], "link_mode": "copy"}),
    )
    .unwrap();
    assert_eq!(p5["summary"]["unchanged"], 1);
    assert_eq!(p5["summary"]["update"], 0);
    assert_summary_matches_actions(&p5);

    // Legacy full-set skills array still updates drifted alpha and removes unselected library skills.
    fs::write(t1.join("alpha/SKILL.md"), drifted_md).unwrap();
    let legacy = plan(
        &ctx,
        &json!({"target_id": "t1", "skills": ["alpha"], "link_mode": "copy"}),
    )
    .unwrap();
    assert_eq!(
        legacy["summary"],
        json!({"add": 0, "update": 1, "unchanged": 0, "remove": 1})
    );
    assert!(legacy["selection"]["changes"][0]
        .get("add_skills")
        .is_none());
    assert!(legacy["selection"]["changes"][0]
        .get("update_skills")
        .is_none());
    assert_summary_matches_actions(&legacy);
}

#[test]
fn layered_library_scan_respects_depth_hidden_cache_and_dedupes_names() {
    let fx = fixture();
    write_skill(
        &fx.library.join("packs/group-a"),
        "nested-skill",
        "Nested skill description.",
    );
    write_skill(
        &fx.library.join("zzz-pack"),
        "nested-skill",
        "Duplicate leaf.",
    );
    write_skill(&fx.library, "flat-skill", "Flat skill description.");
    write_skill(&fx.library.join("packs/sub"), "depth-three", "Depth three.");
    write_skill(
        &fx.library.join("a/b/c"),
        "too-deep",
        "Depth four not found.",
    );
    write_skill(&fx.library.join(".hidden"), "secret-skill", "Hidden.");
    write_skill(&fx.library.join("node_modules"), "dep-skill", "Dependency.");
    write_skill(&fx.library.join("__pycache__"), "cache-skill", "Cache.");
    write_skill(
        &fx.library.join("flat-skill/references"),
        "example-skill",
        "Nested example inside skill not discovered.",
    );
    fs::write(fx.library.join("packs/packs.yaml"), "groups: []\n").unwrap();

    // Symlink/junction entry at library root pointing to a real skill outside root.
    let external = write_skill(
        &fx.root.join("external"),
        "linked-skill",
        "External linked.",
    );
    make_link(&external, &fx.library.join("linked-skill"));
    make_link(
        &fx.workspace.join("missing-target"),
        &fx.library.join("broken-alias"),
    );

    let found = scan_library(&fx.library);
    let dir_names: Vec<&str> = found.iter().map(|s| s.dir_name.as_str()).collect();
    assert_eq!(
        dir_names,
        vec![
            "flat-skill",
            "linked-skill",
            "packs/group-a/nested-skill",
            "packs/sub/depth-three",
        ]
    );
    let names: Vec<&str> = found.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["flat-skill", "linked-skill", "nested-skill", "depth-three"]
    );
    for lib in &found {
        assert!(fx.library.join(&lib.dir_name).join("SKILL.md").is_file());
        assert_eq!(lib.est_desc_tokens, lib.description.len().div_ceil(4));
    }

    // Non-ASCII description byte length drives est_desc_tokens.
    write_skill(&fx.library, "unicode-desc", "触发词描述");
    let found2 = scan_library(&fx.library);
    let uni = found2.iter().find(|s| s.name == "unicode-desc").unwrap();
    assert_eq!(uni.description.len(), 15);
    assert_eq!(uni.est_desc_tokens, 4);
    let ctx = ctx_for(&fx, vec![]);
    let m = matrix(&ctx).unwrap();
    assert_eq!(m["summary"]["library_count"], json!(found2.len()));
    let uni_json = m["library"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "unicode-desc")
        .unwrap();
    assert_eq!(uni_json["est_desc_tokens"], json!(4));
    let linked_json = m["library"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["dir_name"] == "linked-skill")
        .unwrap();
    assert_eq!(linked_json["audit"]["status"], "ok");
    assert!(!m["conflicts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["type"] == "name_mismatch"));
}

#[test]
fn nested_library_skill_plan_apply_installs_from_actual_lib_dir() {
    let fx = fixture();
    let nested_dir = write_skill_full(
        &fx.library.join("packs"),
        "nested-skill",
        "Nested pack skill.",
        "# nested\n\nNested body.\n",
        &[],
    );
    let t1 = fx.workspace.join("t1");
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1)]);
    let p = plan(
        &ctx,
        &json!({"target_id": "t1", "skills": ["nested-skill"], "link_mode": "copy"}),
    )
    .unwrap();
    assert_eq!(p["summary"]["add"], 1);
    apply(
        &ctx,
        &json!({"selection": p["selection"], "expected_plan_id": p["plan_id"]}),
    )
    .unwrap();
    assert!(t1.join("nested-skill/SKILL.md").is_file());
    assert!(!fx.library.join("nested-skill").exists());
    assert_eq!(
        fs::read_to_string(t1.join("nested-skill/SKILL.md")).unwrap(),
        fs::read_to_string(nested_dir.join("SKILL.md")).unwrap()
    );
    let m = matrix(&ctx).unwrap();
    assert_eq!(
        row(&m, "nested-skill")["per_target"]["t1"]["status"],
        "synced"
    );
}

#[test]
fn skill_edit_roundtrip_stale_undo_restore_and_traversal_guards() {
    let fx = fixture();
    let skill_dir = write_skill_full(
        &fx.library,
        "alpha",
        "Original description.",
        "# Alpha\n\nOriginal body with [guide](references/guide.md).\n",
        &[
            ("references/guide.md", "# Guide\n"),
            ("references/old.md", "old note\n"),
        ],
    );
    let custom_md = "---\nname: alpha\ndescription: \"Original description.\"\nlicense: MIT\nmetadata: sample\n---\n\n# Alpha\n\nOriginal body with [guide](references/guide.md).\n";
    fs::write(skill_dir.join("SKILL.md"), custom_md).unwrap();
    fs::create_dir_all(skill_dir.join("assets")).unwrap();
    fs::write(skill_dir.join("assets/logo.png"), [0u8, 159, 146, 150]).unwrap();
    let original_md = fs::read(skill_dir.join("SKILL.md")).unwrap();

    let ctx = ctx_for(&fx, vec![]);
    let pkg = skill_edit::read_package(&ctx, &json!({"name": "alpha"})).unwrap();
    assert_eq!(pkg["name"], "alpha");
    assert_eq!(pkg["dir_name"], "alpha");
    assert_eq!(pkg["description"], "Original description.");
    assert!(pkg["body"].as_str().unwrap().starts_with("# Alpha"));
    let extras = pkg["extra_frontmatter"].as_array().unwrap();
    assert!(extras.iter().any(|line| line == "license: MIT"));
    assert!(extras.iter().any(|line| line == "metadata: sample"));
    assert!(pkg["frontmatter_raw"]
        .as_str()
        .unwrap()
        .contains("license: MIT"));
    assert!(!pkg["frontmatter_raw"].as_str().unwrap().contains("---"));
    assert_eq!(pkg["snapshot"].as_str().unwrap().len(), 64);
    assert_eq!(pkg["audit"]["status"], "ok");
    assert_eq!(pkg["backups"].as_array().unwrap().len(), 0);
    assert!(pkg["description_note"].is_string());
    assert_eq!(
        pkg["est_desc_tokens"],
        json!("Original description.".len().div_ceil(4))
    );
    let files = pkg["files"].as_array().unwrap();
    let paths: Vec<&str> = files.iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(
        paths,
        vec![
            "LICENSE",
            "SKILL.md",
            "assets/logo.png",
            "references/guide.md",
            "references/old.md"
        ]
    );
    assert_eq!(files[1]["kind"], "skill_md");
    assert_eq!(files[1]["editable"], true);
    assert_eq!(files[1]["binary"], false);
    assert_eq!(files[1]["text"].as_str().unwrap(), custom_md);
    assert_eq!(files[2]["kind"], "binary");
    assert_eq!(files[2]["binary"], true);
    assert_eq!(files[2]["editable"], false);
    assert_eq!(files[2]["text"], Value::Null);

    // Unknown or unsafe skill names on read.
    assert_eq!(
        skill_edit::read_package(&ctx, &json!({"name": "nope-skill"}))
            .unwrap_err()
            .code,
        "not_found"
    );
    assert_eq!(
        skill_edit::read_package(&ctx, &json!({"name": "../alpha"}))
            .unwrap_err()
            .code,
        "invalid_input"
    );

    // Save 1: edit description, body, add + edit + remove reference files.
    let save1 = skill_edit::save_package(
        &ctx,
        &json!({
            "name": "alpha",
            "expected_snapshot": pkg["snapshot"],
            "description": "New \"quoted\" and \\ path description",
            "body": "# Alpha v2\n\nSee [guide](references/guide.md).\n",
            "file_edits": [
                {"path": "references/new-note.md", "content": "brand new\n"},
                {"path": "references/guide.md", "content": "# Guide v2\n"}
            ],
            "remove_files": ["references/old.md"]
        }),
    )
    .unwrap();
    assert_eq!(save1["saved"], true);
    assert_eq!(save1["audit"]["status"], "ok");
    let snap1 = save1["snapshot"].as_str().unwrap().to_string();
    assert_ne!(snap1, pkg["snapshot"].as_str().unwrap());
    let bak1 = save1["backup_id"].as_str().unwrap().to_string();
    assert!(bak1.starts_with("bak_") && bak1.len() == 16);
    assert_eq!(save1["package"]["backups"].as_array().unwrap().len(), 1);
    let bsummary = &save1["package"]["backups"][0];
    assert!(bsummary.get("backup_rel").is_none());
    assert_eq!(bsummary["snapshot_after"], json!(snap1));
    assert!(save1["matrix"]["library"].as_array().unwrap()[0]["est_desc_tokens"].is_number());
    assert!(!skill_dir.join("references/old.md").exists());
    assert_eq!(
        fs::read_to_string(skill_dir.join("references/new-note.md")).unwrap(),
        "brand new\n"
    );
    let md_after1 = fs::read_to_string(skill_dir.join("SKILL.md")).unwrap();
    assert!(md_after1.contains("description: \"New \\\"quoted\\\" and \\\\ path description\""));
    assert!(md_after1.contains("license: MIT"));
    assert!(md_after1.contains("metadata: sample"));
    assert!(md_after1.contains("\n---\n\n# Alpha v2\n"));

    // Backup copy holds exact original SKILL.md and journal has relative backup_rel only.
    let backup_md = ctx
        .backups_dir()
        .join(format!("skill-edits/{bak1}/alpha/SKILL.md"));
    assert_eq!(fs::read(backup_md).unwrap(), original_md);
    let journal_raw = fs::read_to_string(ctx.organon_dir().join("skill-backups.json")).unwrap();
    let journal: Value = serde_json::from_str(&journal_raw).unwrap();
    assert_eq!(journal["schema"], "organon.skill-backups.v1");
    let jentry = &journal["entries"][0];
    let rel = jentry["backup_rel"].as_str().unwrap();
    assert!(!Path::new(rel).is_absolute());
    assert!(!rel.contains("..") && !rel.contains('\\'));
    assert!(jentry.get("files_changed").is_some());

    // Stale save with old snapshot -> stale_plan and disk unchanged.
    let stale = skill_edit::save_package(
        &ctx,
        &json!({"name": "alpha", "expected_snapshot": pkg["snapshot"], "description": "x", "body": "y"}),
    )
    .unwrap_err();
    assert_eq!(stale.code, "stale_plan");
    assert_eq!(
        fs::read_to_string(skill_dir.join("SKILL.md")).unwrap(),
        md_after1
    );

    // Invalid inputs all rejected with disk unchanged.
    let snap_now = snap1.clone();
    let mut bad_requests = vec![
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "   ", "body": "ok"}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "a\nb", "body": "ok"}),
        json!({"name": "alpha", "description": "ok", "body": "ok"}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "file_edits": [{"path": "../evil.md", "content": "bad"}]}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "file_edits": [{"path": "/abs.md", "content": "bad"}]}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "file_edits": [{"path": ".hidden/x.md", "content": "bad"}]}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "file_edits": [{"path": "SKILL.md", "content": "bad"}]}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "file_edits": [{"path": format!("{}:/evil.md", 'C'), "content": "bad"}]}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "file_edits": [{"path": "a/b/c/d.md", "content": "bad"}]}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "file_edits": [{"path": "scripts/run.exe", "content": "bad"}]}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "remove_files": ["SKILL.md"]}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "remove_files": ["references/missing.md"]}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "extra_frontmatter": ["name: other"]}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "extra_frontmatter": ["no colon"]}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "extra_frontmatter": ["---"]}),
        json!({"name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok", "file_edits": [{"path": "references/dup.md", "content": "a"}], "remove_files": ["references/dup.md"]}),
    ];
    for req in bad_requests.drain(..) {
        let err = skill_edit::save_package(&ctx, &req).unwrap_err();
        assert!(
            err.code == "invalid_input" || err.code == "sandbox_violation",
            "unexpected code {} for {req}",
            err.code
        );
        assert_eq!(
            fs::read_to_string(skill_dir.join("SKILL.md")).unwrap(),
            md_after1
        );
    }
    assert!(!fx.root.join("evil.md").exists());
    assert!(!skill_dir.join("evil.md").exists());

    // Symlink/junction directory escape inside references -> sandbox_violation.
    let outside_dir = fx.root.join("outside-junction-target");
    fs::create_dir_all(&outside_dir).unwrap();
    make_link(&outside_dir, &skill_dir.join("references/junc-escape"));
    let err_escape = skill_edit::save_package(
        &ctx,
        &json!({
            "name": "alpha", "expected_snapshot": snap_now, "description": "ok", "body": "ok",
            "file_edits": [{"path": "references/junc-escape/evil.md", "content": "bad"}]
        }),
    )
    .unwrap_err();
    assert_eq!(err_escape.code, "sandbox_violation");
    assert!(!outside_dir.join("evil.md").exists());

    // Undo save1 restores exact original SKILL.md bytes and old file, removes new file.
    let undone1 =
        skill_edit::undo_save(&ctx, &json!({"backup_id": bak1, "name": "alpha"})).unwrap();
    assert_eq!(undone1["restored"], true);
    assert_eq!(undone1["snapshot"], pkg["snapshot"]);
    assert_eq!(fs::read(skill_dir.join("SKILL.md")).unwrap(), original_md);
    assert!(skill_dir.join("references/old.md").is_file());
    assert!(!skill_dir.join("references/new-note.md").exists());

    // Second undo of same backup_id now fails stale_plan (current == snapshot_before).
    let again =
        skill_edit::undo_save(&ctx, &json!({"backup_id": bak1, "name": "alpha"})).unwrap_err();
    assert_eq!(again.code, "stale_plan");

    // Save 2 and save 3 chain to test restore_backup + undo_save(pre_restore_backup_id).
    let s2 = skill_edit::save_package(
        &ctx,
        &json!({"name": "alpha", "expected_snapshot": pkg["snapshot"], "description": "Version two", "body": "# V2\n"}),
    )
    .unwrap();
    let bak2 = s2["backup_id"].as_str().unwrap().to_string();
    let s3 = skill_edit::save_package(
        &ctx,
        &json!({"name": "alpha", "expected_snapshot": s2["snapshot"], "description": "Version three", "body": "# V3\n"}),
    )
    .unwrap();
    let snap3 = s3["snapshot"].clone();

    // Tampered disk edit after save3 -> undo_save refuses with stale_plan and preserves edit.
    fs::write(skill_dir.join("references/external.txt"), "external\n").unwrap();
    // references/external.txt changes tree hash -> stale_plan.
    let tamper_err = skill_edit::undo_save(
        &ctx,
        &json!({"backup_id": s3["backup_id"], "name": "alpha"}),
    )
    .unwrap_err();
    assert_eq!(tamper_err.code, "stale_plan");
    assert!(skill_dir.join("references/external.txt").is_file());
    fs::remove_file(skill_dir.join("references/external.txt")).unwrap();

    // Restore older version (bak2 holds V1 original state).
    let restored =
        skill_edit::restore_backup(&ctx, &json!({"name": "alpha", "backup_id": bak2})).unwrap();
    assert_eq!(restored["restored"], true);
    assert_eq!(restored["snapshot"], pkg["snapshot"]);
    assert_eq!(fs::read(skill_dir.join("SKILL.md")).unwrap(), original_md);
    let pre_restore_id = restored["pre_restore_backup_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(pre_restore_id, bak2);

    // Undo on pre_restore_backup_id reverts back to V3 (state before restore)!
    let undone_restore =
        skill_edit::undo_save(&ctx, &json!({"backup_id": pre_restore_id, "name": "alpha"}))
            .unwrap();
    assert_eq!(undone_restore["snapshot"], snap3);
    assert!(fs::read_to_string(skill_dir.join("SKILL.md"))
        .unwrap()
        .contains("Version three"));
    assert!(
        skill_edit::read_package(&ctx, &json!({"name": "alpha"})).unwrap()["backups"]
            .as_array()
            .unwrap()
            .len()
            > 1
    );
}

#[test]
fn skill_edit_preserves_symlinked_library_entry_on_undo_and_restore() {
    let fx = fixture();
    let external = write_skill_full(
        &fx.root.join("real-skills"),
        "alpha",
        "Symlinked skill.",
        "# alpha\n\nBody.\n",
        &[],
    );
    let original_external_md = fs::read(external.join("SKILL.md")).unwrap();
    let lib_link = fx.library.join("alpha");
    make_link(&external, &lib_link);
    assert!(links::inspect_entry(&lib_link).is_link);

    let ctx = ctx_for(&fx, vec![]);
    let pkg = skill_edit::read_package(&ctx, &json!({"name": "alpha"})).unwrap();
    assert_eq!(pkg["audit"]["status"], "ok");
    let saved = skill_edit::save_package(
        &ctx,
        &json!({"name": "alpha", "expected_snapshot": pkg["snapshot"], "description": "Edited desc", "body": "# edited\n"}),
    )
    .unwrap();
    assert_ne!(saved["snapshot"], pkg["snapshot"]);
    let undone = skill_edit::undo_save(
        &ctx,
        &json!({"backup_id": saved["backup_id"], "name": "alpha"}),
    )
    .unwrap();
    assert_eq!(undone["snapshot"], pkg["snapshot"]);
    assert!(links::inspect_entry(&lib_link).is_link);
    assert_eq!(
        fs::read(external.join("SKILL.md")).unwrap(),
        original_external_md
    );
}

#[test]
fn import_skill_validates_sources_and_rewrites_frontmatter_name() {
    let fx = fixture();
    fs::write(fx.workspace.join("LICENSE"), "MIT License\n").unwrap();
    let incoming = fx.workspace.join("incoming/MyFolder");
    fs::create_dir_all(incoming.join("__pycache__")).unwrap();
    fs::write(
        incoming.join("SKILL.md"),
        "---\nname: wrong-name\ndescription: \"Imported description\"\n---\n\n# Imported\n\nBody.\n",
    )
    .unwrap();
    fs::write(incoming.join("__pycache__/x.pyc"), b"junk").unwrap();

    let outside_skill = write_skill(&fx.root.join("outside-src"), "outside-skill", "Outside.");
    let non_skill = fx.workspace.join("empty-folder");
    fs::create_dir_all(&non_skill).unwrap();

    let ctx = ctx_for(&fx, vec![]);
    // Relative `..` escaping allowed_roots -> sandbox_violation.
    let escape_rel = format!(
        "../outside-src/{}",
        outside_skill.file_name().unwrap().to_str().unwrap()
    );
    let err = skill_edit::import_skill(&ctx, &json!({"source_dir": escape_rel})).unwrap_err();
    assert_eq!(err.code, "sandbox_violation");

    // Non-skill folder -> invalid_input.
    assert_eq!(
        skill_edit::import_skill(&ctx, &json!({"source_dir": non_skill.to_string_lossy()}))
            .unwrap_err()
            .code,
        "invalid_input"
    );
    // Bad explicit kebab name -> invalid_input.
    assert_eq!(
        skill_edit::import_skill(
            &ctx,
            &json!({"source_dir": incoming.to_string_lossy(), "name": "Bad_Name"})
        )
        .unwrap_err()
        .code,
        "invalid_input"
    );

    // Import without override: non-kebab leaf falls back to frontmatter name? Frontmatter
    // name is wrong-name (kebab) -> folder_name wrong-name; pass explicit override instead.
    let imported = skill_edit::import_skill(
        &ctx,
        &json!({"source_dir": incoming.to_string_lossy(), "name": "imported-skill"}),
    )
    .unwrap();
    assert_eq!(imported["imported"], true);
    assert_eq!(imported["name"], "imported-skill");
    let dest = fx.library.join("imported-skill");
    assert!(dest.join("SKILL.md").is_file());
    assert!(dest.join("LICENSE").is_file());
    assert!(!dest.join("__pycache__").exists());
    assert_eq!(imported["package"]["audit"]["status"], "ok");
    assert_eq!(imported["package"]["description"], "Imported description");
    assert_eq!(imported["matrix"]["library"].as_array().unwrap().len(), 1);

    // Duplicate refused.
    assert_eq!(
        skill_edit::import_skill(
            &ctx,
            &json!({"source_dir": incoming.to_string_lossy(), "name": "imported-skill"})
        )
        .unwrap_err()
        .code,
        "invalid_input"
    );

    // Explicit absolute local path outside allowed_roots IS allowed for user-initiated import.
    let outside_import = skill_edit::import_skill(
        &ctx,
        &json!({"source_dir": outside_skill.to_string_lossy(), "name": "absolute-imported"}),
    )
    .unwrap();
    assert_eq!(outside_import["name"], "absolute-imported");
    assert!(fx.library.join("absolute-imported/SKILL.md").is_file());
}

#[test]
fn opencode_singular_skill_dirs_discovered_with_unique_ids() {
    let fx = fixture();
    let home = fx.home.clone();
    fs::create_dir_all(home.join(".opencode/skill")).unwrap();
    let found = discover_targets(&home);
    let oc: Vec<&TargetSpec> = found.iter().filter(|t| t.kind == "opencode").collect();
    assert_eq!(oc.len(), 1);
    assert_eq!(oc[0].id, "opencode");
    assert_eq!(oc[0].skills_dir, home.join(".opencode/skill"));

    fs::create_dir_all(home.join(".config/opencode/skill")).unwrap();
    let found2 = discover_targets(&home);
    let oc2: Vec<&TargetSpec> = found2.iter().filter(|t| t.kind == "opencode").collect();
    assert_eq!(oc2.len(), 2);
    assert_ne!(oc2[0].id, oc2[1].id);
    assert_eq!(oc2[0].id, "opencode");

    fs::create_dir_all(home.join(".opencode/skills")).unwrap();
    fs::create_dir_all(home.join(".config/opencode/skills")).unwrap();
    let found3 = discover_targets(&home);
    let ids: BTreeSet<&str> = found3.iter().map(|t| t.id.as_str()).collect();
    let oc3: Vec<&TargetSpec> = found3.iter().filter(|t| t.kind == "opencode").collect();
    assert_eq!(oc3.len(), 4);
    assert_eq!(ids.len(), found3.len());
}

#[test]
fn single_skill_lookups_and_target_probe_match_full_scans() {
    let fx = fixture();
    write_skill(&fx.library, "alpha", "Alpha skill for lookup tests.");
    write_skill(&fx.library, "beta", "Beta skill for lookup tests.");
    let gamma_dir = fx.library.join("packs/sub/gamma");
    fs::create_dir_all(&gamma_dir).unwrap();
    fs::write(
        gamma_dir.join("SKILL.md"),
        "---\nname: gamma\ndescription: \"Nested gamma skill.\"\n---\n\nGamma body.\n",
    )
    .unwrap();
    write_skill(
        &fx.library.join("pack-a"),
        "dup-skill",
        "First duplicate description.",
    );
    write_skill(
        &fx.library.join("pack-b"),
        "dup-skill",
        "Second duplicate description.",
    );

    let full_lib = scan_library(&fx.library);
    let mut cache = TreeScanCache::new();
    let cached_lib = scan_library_with_cache(&fx.library, &mut cache);
    assert_eq!(full_lib.len(), cached_lib.len());
    for (a, b) in full_lib.iter().zip(cached_lib.iter()) {
        assert_eq!(a.name, b.name);
        assert_eq!(a.dir_name, b.dir_name);
        assert_eq!(a.tree_sha256, b.tree_sha256);
        assert_eq!(a.description, b.description);
        assert_eq!(a.est_desc_tokens, b.est_desc_tokens);
        assert_eq!(a.manifest, b.manifest);
        assert_eq!(a.skill_md, b.skill_md);
    }
    assert!(
        !full_lib.iter().any(|s| s.dir_name == "pack-b/dup-skill"),
        "duplicate leaf must be deduped"
    );

    for query in [
        "alpha",
        "gamma",
        "packs/sub/gamma",
        "dup-skill",
        "pack-b/dup-skill",
        "missing-skill",
    ] {
        let from_full = if query.contains('/') {
            full_lib.iter().find(|s| s.dir_name == query).cloned()
        } else {
            full_lib
                .iter()
                .find(|s| s.name == query)
                .or_else(|| full_lib.iter().find(|s| s.dir_name == query))
                .cloned()
        };
        let got = find_library_skill_for_edit(&fx.library, query, &mut TreeScanCache::new());
        match (from_full, got) {
            (None, None) => {}
            (Some(expected), Some(actual)) => {
                assert_eq!(expected.name, actual.name, "query={query}");
                assert_eq!(expected.dir_name, actual.dir_name, "query={query}");
                assert_eq!(expected.description, actual.description);
                assert_eq!(expected.tree_sha256, actual.tree_sha256);
                assert_eq!(expected.manifest, actual.manifest);
            }
            (e, g) => panic!(
                "lookup mismatch for {query}: full={} got={}",
                e.is_some(),
                g.is_some()
            ),
        }
    }
    assert_eq!(
        find_library_skill_by_leaf(&fx.library, "dup-skill", &mut TreeScanCache::new())
            .unwrap()
            .dir_name,
        "pack-a/dup-skill"
    );

    let t1 = fx.root.join("targets/t1");
    fs::create_dir_all(&t1).unwrap();
    copy_skill(&fx.library, "alpha", &t1);
    make_link(&fx.library.join("beta"), &t1.join("beta"));
    make_link(&fx.root.join("nonexistent-src"), &t1.join("broken-one"));
    fs::create_dir_all(t1.join("plain-dir")).unwrap();
    fs::create_dir_all(t1.join(".dot-skill")).unwrap();
    fs::write(t1.join(".dot-skill/SKILL.md"), "hidden").unwrap();
    fs::write(t1.join("a-file.md"), "not a dir").unwrap();

    let full_scan = scan_target_dir_with_cache(&t1, &mut TreeScanCache::new());
    let expected_names: Vec<&str> = full_scan.skills.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(expected_names, vec!["alpha", "beta", "broken-one"]);

    for entry in &full_scan.skills {
        let probed = inspect_target_entry(&t1, &entry.name, &mut TreeScanCache::new()).unwrap();
        assert_eq!(probed.name, entry.name);
        assert_eq!(probed.path, entry.path);
        assert_eq!(probed.entry_kind, entry.entry_kind);
        assert_eq!(probed.is_link, entry.is_link);
        assert_eq!(probed.broken_link, entry.broken_link);
        assert_eq!(probed.tree_sha256, entry.tree_sha256);
        assert_eq!(probed.est_tokens, entry.est_tokens);
        assert_eq!(probed.skill_md, entry.skill_md);
        assert_eq!(probed.manifest, entry.manifest);
        assert_eq!(probed.source_path, entry.source_path);
    }
    for skipped in ["plain-dir", ".dot-skill", "a-file.md", "absent"] {
        assert!(
            inspect_target_entry(&t1, skipped, &mut TreeScanCache::new()).is_none(),
            "{skipped} must not be probed as installed skill"
        );
    }
}

#[test]
fn shared_tree_cache_never_mixes_target_paths_and_audit_matches_receipt() {
    let fx = fixture();
    write_skill(&fx.library, "alpha", "Alpha with extra files.");
    let alpha_dir = fx.library.join("alpha");
    fs::create_dir_all(alpha_dir.join("__pycache__")).unwrap();
    fs::write(
        alpha_dir.join(".hidden-note"),
        "hidden file included in audit digest but not tree manifest",
    )
    .unwrap();
    fs::write(alpha_dir.join("__pycache__/m.pyc"), "bytecode").unwrap();
    let linked_extra = fx.root.join("external-ref-dir");
    fs::create_dir_all(&linked_extra).unwrap();
    fs::write(linked_extra.join("note.md"), "linked dir inside skill").unwrap();
    make_link(&linked_extra, &alpha_dir.join("references-inner"));

    let t1 = fx.root.join("targets/t1");
    let t2 = fx.root.join("targets/t2");
    fs::create_dir_all(&t1).unwrap();
    fs::create_dir_all(&t2).unwrap();
    make_link(&alpha_dir, &t1.join("alpha"));
    make_link(&alpha_dir, &t2.join("alpha"));
    let ctx = ctx_for(&fx, vec![target_spec("t1", &t1), target_spec("t2", &t2)]);

    let m = matrix(&ctx).unwrap();
    let lib_row = m["library"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == json!("alpha"))
        .unwrap();
    assert!(!lib_row["audit"]["findings"].as_array().unwrap().is_empty());

    let mut cache = TreeScanCache::new();
    let lib = scan_library_with_cache(&ctx.library_dir, &mut cache);
    let s1 = scan_target_dir_with_cache(&t1, &mut cache);
    let s2 = scan_target_dir_with_cache(&t2, &mut cache);
    assert_eq!(
        lib[0].tree_sha256,
        s1.skills[0].tree_sha256.as_deref().unwrap_or("")
    );
    assert_eq!(s1.skills[0].tree_sha256, s2.skills[0].tree_sha256);
    assert_eq!(s1.skills[0].path, t1.join("alpha"));
    assert_eq!(s2.skills[0].path, t2.join("alpha"));

    let receipt_env = crate::skill_audit::audit_with_receipt(&fx.library, "alpha").unwrap();
    let raw_findings = receipt_env["result"]["findings"].as_array().unwrap();
    assert!(
        raw_findings
            .iter()
            .any(|f| f["code"] == json!("symlink_entry")),
        "internal junction must be detected by audit"
    );
    let uncached = audit_object(&fx.library, "alpha", None);
    let mut cached_again = TreeScanCache::new();
    let cached = cached_again.audit_cached(&fx.library, "alpha", None);
    assert_eq!(uncached, cached);
    let mut errors = 0usize;
    let mut warns = 0usize;
    for f in raw_findings {
        let code = f["code"].as_str().unwrap_or("");
        if is_error_finding(code) {
            errors += 1;
        } else {
            warns += 1;
        }
    }
    assert_eq!(uncached["errors"], json!(errors));
    assert_eq!(uncached["warnings"], json!(warns));
    assert_eq!(
        uncached["findings"].as_array().unwrap().len(),
        raw_findings.len()
    );
}
