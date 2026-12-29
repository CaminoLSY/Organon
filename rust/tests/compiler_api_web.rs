//! Integration tests for the compiler, shared API dispatcher and loopback web server:
//! compatibility analysis, exporters, Git publish, API dispatcher and loopback
//! HTTP server. These tests exercise `organon_core` directly and do not depend
//! on the CLI binary.

use organon_core::compiler::{self, zip_store};
use organon_core::hub_types::HubContext;
use organon_core::{api, web};
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

const MIT_LICENSE: &str = "MIT License\n\nPermission is hereby granted, free of charge, to any person obtaining a copy of this software.\n";

fn write(path: &Path, content: impl AsRef<[u8]>) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn skill_md(name: &str, description: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: \"{description}\"\n---\n\n{body}\n")
}

struct Fixture {
    _temp: tempfile::TempDir,
    workspace: PathBuf,
    library: PathBuf,
    ctx: HubContext,
}

fn build_fixture() -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let workspace = temp.path().join("workspace");
    let library = workspace.join("examples");
    fs::create_dir_all(&library).unwrap();

    // Markdown-only skill with a reference file and LICENSE.
    write(
        &library.join("plain-skill/SKILL.md"),
        skill_md(
            "plain-skill",
            "Plain markdown skill with a guide",
            "Follow the guide closely.\n\nSee [guide](references/guide.md).",
        ),
    );
    write(&library.join("plain-skill/LICENSE"), MIT_LICENSE);
    write(
        &library.join("plain-skill/references/guide.md"),
        "# Guide\n\nStep one: read the notes.\n",
    );

    // Stdlib Python helper only.
    write(
        &library.join("script-skill/SKILL.md"),
        skill_md(
            "script-skill",
            "Skill with a Python helper",
            "Run `python scripts/tool.py`.",
        ),
    );
    write(&library.join("script-skill/LICENSE"), MIT_LICENSE);
    write(
        &library.join("script-skill/scripts/tool.py"),
        "import json\nprint(json.dumps({\"ok\": True}))\n",
    );
    // Junk that must never be exported.
    write(
        &library.join("script-skill/__pycache__/tool.cpython-312.pyc"),
        [0u8, 1, 2],
    );
    write(&library.join("script-skill/scripts/tool.pyc"), [0u8, 1, 2]);
    write(&library.join("script-skill/.DS_Store"), [0u8, 1, 2]);

    // Python script containing an absolute local drive path (built at runtime
    // so no literal drive-letter path appears in this source file).
    write(
        &library.join("local-path-skill/SKILL.md"),
        skill_md(
            "local-path-skill",
            "Skill reading a local file",
            "Reads local data.",
        ),
    );
    write(&library.join("local-path-skill/LICENSE"), MIT_LICENSE);
    let local_script = format!(
        "DATA = r\"{}:\\data\\notes.csv\"\nprint(open(DATA).read())\n",
        "D"
    );
    write(
        &library.join("local-path-skill/scripts/read_data.py"),
        local_script,
    );

    // Python script that calls the network.
    write(
        &library.join("net-skill/SKILL.md"),
        skill_md("net-skill", "Skill fetching a URL", "Fetches data."),
    );
    write(&library.join("net-skill/LICENSE"), MIT_LICENSE);
    write(
        &library.join("net-skill/scripts/fetch.py"),
        "import urllib.request\nprint(urllib.request.urlopen('https://example.org').status)\n",
    );

    // Shell script.
    write(
        &library.join("bash-skill/SKILL.md"),
        skill_md("bash-skill", "Skill with a shell script", "Runs bash."),
    );
    write(&library.join("bash-skill/LICENSE"), MIT_LICENSE);
    write(
        &library.join("bash-skill/scripts/run.sh"),
        "#!/bin/sh\necho hello\n",
    );

    // Binary asset.
    write(
        &library.join("asset-skill/SKILL.md"),
        skill_md("asset-skill", "Skill with binary asset", "See asset."),
    );
    write(&library.join("asset-skill/LICENSE"), MIT_LICENSE);
    write(
        &library.join("asset-skill/assets/diagram.bin"),
        [0u8, 1, 2, 3, 255],
    );

    // Directory name differs from the frontmatter name.
    write(
        &library.join("folder-name/SKILL.md"),
        skill_md("frontmatter-name", "Renamed skill", "Body."),
    );
    write(&library.join("folder-name/LICENSE"), MIT_LICENSE);

    let ctx = HubContext::new(library.clone(), workspace.clone(), Vec::new());
    Fixture {
        _temp: temp,
        workspace,
        library,
        ctx,
    }
}

#[test]
fn zip_store_is_deterministic_and_writes_expected_headers() {
    assert_eq!(zip_store::crc32(b"123456789"), 0xCBF4_3926);
    let entries = vec![
        (
            "skills/demo/references/\u{53c2}\u{8003}.md".to_string(),
            b"unicode reference".to_vec(),
        ),
        ("skills/demo/SKILL.md".to_string(), b"# Demo\n".to_vec()),
        ("skills/demo/LICENSE".to_string(), b"MIT\n".to_vec()),
    ];
    let first = zip_store::build_zip(&entries).unwrap();
    let mut reordered = entries.clone();
    reordered.reverse();
    let second = zip_store::build_zip(&reordered).unwrap();
    assert_eq!(first, second);
    assert_eq!(
        &first[0..4],
        &zip_store::LOCAL_FILE_HEADER_SIGNATURE.to_le_bytes()
    );
    assert_eq!(
        u16::from_le_bytes([first[6], first[7]]),
        zip_store::UTF8_FLAG
    );
    assert_eq!(u16::from_le_bytes([first[8], first[9]]), 0);
    assert_eq!(
        u16::from_le_bytes([first[10], first[11]]),
        zip_store::DOS_TIME_MIDNIGHT
    );
    assert_eq!(
        u16::from_le_bytes([first[12], first[13]]),
        zip_store::DOS_DATE_1980_01_01
    );
    assert_eq!(zip_store::DOS_DATE_1980_01_01, 33);
    let parsed = zip_store::read_zip_entries(&first).unwrap();
    let names: Vec<&str> = parsed.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "skills/demo/LICENSE",
            "skills/demo/SKILL.md",
            "skills/demo/references/\u{53c2}\u{8003}.md"
        ]
    );
    assert_eq!(parsed[2].1, b"unicode reference");

    let eocd_offset = first.len() - 22;
    assert_eq!(
        u32::from_le_bytes(first[eocd_offset..eocd_offset + 4].try_into().unwrap()),
        zip_store::END_OF_CENTRAL_DIRECTORY_SIGNATURE
    );
    assert_eq!(
        u16::from_le_bytes(
            first[eocd_offset + 10..eocd_offset + 12]
                .try_into()
                .unwrap()
        ),
        3
    );
    let central_offset = u32::from_le_bytes(
        first[eocd_offset + 16..eocd_offset + 20]
            .try_into()
            .unwrap(),
    ) as usize;
    assert_eq!(
        u32::from_le_bytes(
            first[central_offset..central_offset + 4]
                .try_into()
                .unwrap()
        ),
        zip_store::CENTRAL_DIRECTORY_SIGNATURE
    );
    assert_eq!(
        u16::from_le_bytes(
            first[central_offset + 4..central_offset + 6]
                .try_into()
                .unwrap()
        ),
        zip_store::VERSION_MADE_BY_UNIX
    );
    assert_eq!(
        u32::from_le_bytes(
            first[central_offset + 38..central_offset + 42]
                .try_into()
                .unwrap()
        ),
        zip_store::EXTERNAL_ATTRIBUTES_UNIX_FILE
    );

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("demo.zip");
    let artifact = zip_store::write_zip_file(&path, &entries).unwrap();
    assert_eq!(fs::read(&path).unwrap(), first);
    assert_eq!(artifact.sha256, organon_core::receipt::sha256_hex(&first));
    assert_eq!(artifact.size_bytes, first.len());

    assert_eq!(
        zip_store::build_zip(&[("../escape.txt".to_string(), Vec::new())])
            .unwrap_err()
            .code,
        "invalid_input"
    );
    assert_eq!(
        zip_store::build_zip(&[
            ("a.txt".to_string(), Vec::new()),
            ("a.txt".to_string(), b"b".to_vec())
        ])
        .unwrap_err()
        .code,
        "invalid_input"
    );
}

#[test]
fn compat_report_classifies_skills_and_sanitizes_details() {
    let fixture = build_fixture();
    let report = compiler::compat_report(
        &fixture.ctx,
        &["plain-skill".to_string(), "script-skill".to_string()],
    )
    .unwrap();
    assert_eq!(
        report["note"],
        "Static capability analysis — does not measure model performance."
    );
    assert_eq!(report["skills"], json!(["plain-skill", "script-skill"]));
    assert_eq!(report["target_classes"]["local_harness"], "full");
    assert_eq!(report["target_classes"]["cloud_code_execution"], "full");
    assert_eq!(report["target_classes"]["chat_only"], "partial");
    let degradations = report["degradations"].as_array().unwrap();
    assert_eq!(degradations.len(), 1);
    assert_eq!(degradations[0]["skill"], "script-skill");
    assert_eq!(degradations[0]["target_class"], "chat_only");
    assert_eq!(degradations[0]["item"], "scripts/tool.py");
    assert_eq!(degradations[0]["reason_code"], "scripts_not_executable");
    assert_eq!(
        degradations[0]["detail"],
        "Chat-only environment cannot execute skill scripts; instructions only are included"
    );
    let plain = &report["per_skill"][0];
    assert_eq!(plain["scripts"], json!([]));
    assert_eq!(plain["reference_files"], json!(["references/guide.md"]));
    assert_eq!(
        plain["targets"],
        json!({"local_harness": "full", "cloud_code_execution": "full", "chat_only": "full"})
    );
    let script = &report["per_skill"][1];
    assert_eq!(script["scripts"], json!(["scripts/tool.py"]));
    assert_eq!(script["capabilities"]["has_scripts"], true);
    assert_eq!(script["capabilities"]["local_path_deps"], false);
    assert_eq!(script["targets"]["cloud_code_execution"], "full");
    assert_eq!(script["targets"]["chat_only"], "partial");

    let plain_only = compiler::compat_report(&fixture.ctx, &["plain-skill".to_string()]).unwrap();
    assert_eq!(
        plain_only["target_classes"],
        json!({"local_harness": "full", "cloud_code_execution": "full", "chat_only": "full"})
    );
    assert_eq!(plain_only["degradations"], json!([]));

    let local = compiler::compat_report(&fixture.ctx, &["local-path-skill".to_string()]).unwrap();
    let serialized = serde_json::to_string(&local).unwrap();
    assert!(!serialized.contains("notes.csv"));
    assert!(!serialized.contains("D:"));
    assert_eq!(local["target_classes"]["local_harness"], "partial");
    assert_eq!(local["target_classes"]["cloud_code_execution"], "partial");
    assert_eq!(local["target_classes"]["chat_only"], "partial");
    let local_codes: Vec<&str> = local["degradations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["reason_code"].as_str().unwrap())
        .collect();
    assert!(local_codes.contains(&"local_path_dependency"));
    assert!(local_codes.contains(&"scripts_not_executable"));
    let cloud_entry = local["degradations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["target_class"] == "cloud_code_execution")
        .unwrap();
    assert_eq!(
        cloud_entry["detail"],
        "Script references a local machine path not present in cloud sandboxes"
    );

    let net = compiler::compat_report(&fixture.ctx, &["net-skill".to_string()]).unwrap();
    assert_eq!(net["per_skill"][0]["capabilities"]["network_calls"], true);
    assert_eq!(
        net["per_skill"][0]["targets"]["cloud_code_execution"],
        "partial"
    );
    assert!(net["degradations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["reason_code"] == "external_network_dependency"));

    let shell = compiler::compat_report(&fixture.ctx, &["bash-skill".to_string()]).unwrap();
    assert_eq!(shell["per_skill"][0]["targets"]["local_harness"], "partial");
    let shell_codes: Vec<String> = shell["degradations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["reason_code"].as_str().unwrap().to_string())
        .collect();
    assert!(shell_codes.contains(&"platform_shell_dependency".to_string()));
    assert!(shell_codes.contains(&"script_runtime_unverified_in_cloud_sandbox".to_string()));

    let asset = compiler::compat_report(&fixture.ctx, &["asset-skill".to_string()]).unwrap();
    assert_eq!(asset["target_classes"]["chat_only"], "partial");
    assert!(asset["degradations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["reason_code"] == "asset_not_inlineable"
            && entry["item"] == "assets/diagram.bin"));

    assert_eq!(
        compiler::compat_report(&fixture.ctx, &["missing".to_string()])
            .unwrap_err()
            .code,
        "not_found"
    );
    assert_eq!(
        compiler::compat_report(&fixture.ctx, &[]).unwrap_err().code,
        "invalid_input"
    );
}

#[test]
fn skill_and_plugin_zip_exports_respect_confirmation_gate_and_manifest_rules() {
    let fixture = build_fixture();
    let ws = &fixture.workspace;
    let out_skill = ws.join("exports-skill");

    // bash-skill degrades cloud_code_execution -> skill_zip needs confirmation.
    let bash_req = json!({
        "format": "skill_zip",
        "skills": ["bash-skill"],
        "out_dir": out_skill.to_string_lossy(),
    });
    let preview = compiler::export(&fixture.ctx, &bash_req).unwrap();
    assert_eq!(preview["needs_confirmation"], true);
    assert_eq!(preview["format"], "skill_zip");
    assert_eq!(preview["summary"]["skill_count"], 1);
    assert!(preview["summary"]["degradation_count"].as_u64().unwrap() >= 1);
    assert!(preview["degradations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["reason_code"] == "script_runtime_unverified_in_cloud_sandbox"));
    assert!(
        !out_skill.exists(),
        "confirmation preview must not write anything"
    );

    let mut allowed = bash_req.clone();
    allowed["allow_partial"] = json!(true);
    let exported = compiler::export(&fixture.ctx, &allowed).unwrap();
    assert_eq!(exported["needs_confirmation"], false);
    let files = exported["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["name"], "bash-skill.zip");
    let zip_path = PathBuf::from(files[0]["path"].as_str().unwrap());
    assert!(zip_path.is_file());
    let bytes = fs::read(&zip_path).unwrap();
    assert_eq!(
        files[0]["sha256"].as_str().unwrap(),
        organon_core::receipt::sha256_hex(&bytes)
    );
    assert_eq!(
        files[0]["size_bytes"].as_u64().unwrap() as usize,
        bytes.len()
    );
    let entries = zip_store::read_zip_entries(&bytes).unwrap();
    let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "bash-skill/LICENSE",
            "bash-skill/SKILL.md",
            "bash-skill/scripts/run.sh"
        ]
    );

    // Deterministic across a second output directory.
    let out_skill_b = ws.join("exports-skill-b");
    let mut second_req = allowed.clone();
    second_req["out_dir"] = json!(out_skill_b.to_string_lossy());
    let second = compiler::export(&fixture.ctx, &second_req).unwrap();
    let second_bytes = fs::read(second["files"][0]["path"].as_str().unwrap()).unwrap();
    assert_eq!(bytes, second_bytes);
    assert_eq!(second["files"][0]["sha256"], exported["files"][0]["sha256"]);

    // Markdown-only skill exports without confirmation and keeps references + LICENSE.
    let out_plain = ws.join("exports-plain");
    let plain = compiler::export(
        &fixture.ctx,
        &json!({"format": "skill_zip", "skills": ["plain-skill"], "out_dir": out_plain.to_string_lossy()}),
    )
    .unwrap();
    assert_eq!(plain["needs_confirmation"], false);
    assert_eq!(plain["degradations"], json!([]));
    let plain_bytes = fs::read(plain["files"][0]["path"].as_str().unwrap()).unwrap();
    let plain_entries = zip_store::read_zip_entries(&plain_bytes).unwrap();
    let plain_names: Vec<&str> = plain_entries
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        plain_names,
        vec![
            "plain-skill/LICENSE",
            "plain-skill/SKILL.md",
            "plain-skill/references/guide.md"
        ]
    );
    let instructions = plain["import_instructions"].as_str().unwrap();
    assert!(instructions.contains("https://claude.ai/plugins"));
    assert!(instructions.contains("https://chatgpt.com/plugins"));
    assert!(instructions.contains("https://claude.ai/settings/capabilities"));
    assert_eq!(plain["import_url"], "https://claude.ai/plugins");

    // Renamed skill folder follows the frontmatter name and reports a warning.
    let renamed = compiler::export(
        &fixture.ctx,
        &json!({"format": "skill_zip", "skills": ["folder-name"], "out_dir": ws.join("exports-renamed").to_string_lossy()}),
    )
    .unwrap();
    assert_eq!(renamed["files"][0]["name"], "frontmatter-name.zip");
    assert!(renamed["warnings"][0]
        .as_str()
        .unwrap()
        .contains("Folder name normalized to frontmatter skill name 'frontmatter-name'"));
    let renamed_bytes = fs::read(renamed["files"][0]["path"].as_str().unwrap()).unwrap();
    let renamed_entries = zip_store::read_zip_entries(&renamed_bytes).unwrap();
    assert_eq!(renamed_entries[0].0, "frontmatter-name/LICENSE");

    // out_dir must stay inside allowed roots.
    let escape = compiler::export(
        &fixture.ctx,
        &json!({"format": "skill_zip", "skills": ["plain-skill"], "out_dir": "../outside"}),
    )
    .unwrap_err();
    assert_eq!(escape.code, "sandbox_violation");

    // Plugin zip: manifest, README (>= 40 words), LICENSE at root, only plugin.json in .claude-plugin/.
    let out_plugin = ws.join("exports-plugin");
    let plugin_req = json!({
        "format": "plugin_zip",
        "plugin_name": "demo-bundle",
        "display_name": "Demo Bundle",
        "skills": ["plain-skill", "script-skill"],
        "out_dir": out_plugin.to_string_lossy(),
    });
    let plugin = compiler::export(&fixture.ctx, &plugin_req).unwrap();
    assert_eq!(plugin["needs_confirmation"], false);
    assert_eq!(plugin["files"][0]["name"], "demo-bundle.zip");
    let plugin_bytes = fs::read(plugin["files"][0]["path"].as_str().unwrap()).unwrap();
    let plugin_entries = zip_store::read_zip_entries(&plugin_bytes).unwrap();
    let plugin_names: Vec<&str> = plugin_entries
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert!(plugin_names.contains(&".claude-plugin/plugin.json"));
    assert!(plugin_names.contains(&"README.md"));
    assert!(plugin_names.contains(&"LICENSE"));
    assert!(plugin_names.contains(&"skills/plain-skill/SKILL.md"));
    assert!(plugin_names.contains(&"skills/script-skill/scripts/tool.py"));
    assert!(plugin_names.iter().all(|name| !name.starts_with("bin/")));
    let dot_claude: Vec<&&str> = plugin_names
        .iter()
        .filter(|name| name.starts_with(".claude-plugin/"))
        .collect();
    assert_eq!(dot_claude, vec![&".claude-plugin/plugin.json"]);
    assert!(plugin_names
        .iter()
        .all(|name| *name != "skills/script-skill/scripts/tool.pyc"
            && !name.contains("__pycache__")
            && !name.contains(".DS_Store")));
    let manifest_entry = plugin_entries
        .iter()
        .find(|(name, _)| name == ".claude-plugin/plugin.json")
        .unwrap();
    let manifest: Value = serde_json::from_slice(&manifest_entry.1).unwrap();
    assert_eq!(manifest["name"], "demo-bundle");
    assert_eq!(manifest["displayName"], "Demo Bundle");
    assert_eq!(manifest["version"], "0.1.0");
    assert_eq!(
        manifest["description"],
        "Bundle of 2 skills exported by Organon"
    );
    assert_eq!(manifest["license"], "MIT");
    let readme_entry = plugin_entries
        .iter()
        .find(|(name, _)| name == "README.md")
        .unwrap();
    let readme = String::from_utf8(readme_entry.1.clone()).unwrap();
    assert!(
        readme.split_whitespace().count() >= 40,
        "README too short: {readme}"
    );
    assert!(readme.contains("plain-skill"));
    assert!(plugin["import_instructions"]
        .as_str()
        .unwrap()
        .contains("https://claude.ai/plugins"));

    // Invalid plugin names and versions are rejected.
    let bad_name = compiler::export(
        &fixture.ctx,
        &json!({"format": "plugin_zip", "plugin_name": "Bad_Name", "skills": ["plain-skill"]}),
    )
    .unwrap_err();
    assert_eq!(bad_name.code, "invalid_input");
    let bad_version = compiler::export(
        &fixture.ctx,
        &json!({"format": "plugin_zip", "plugin_name": "ok-name", "version": "1.0", "skills": ["plain-skill"]}),
    )
    .unwrap_err();
    assert_eq!(bad_version.code, "invalid_input");

    // Local command MCP servers: explicit degradation, gated, never echoed in the summary.
    let out_mcp = ws.join("exports-mcp");
    let local_mcp_req = json!({
        "format": "plugin_zip",
        "plugin_name": "mcp-bundle",
        "skills": ["plain-skill"],
        "out_dir": out_mcp.to_string_lossy(),
        "mcp_servers": {
            "local-tool": {
                "command": "npx",
                "args": ["-y", "example-mcp"],
                "env": {"API_TOKEN": "super-secret-value"}
            }
        }
    });
    let mcp_preview = compiler::export(&fixture.ctx, &local_mcp_req).unwrap();
    assert_eq!(mcp_preview["needs_confirmation"], true);
    assert!(mcp_preview["degradations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["reason_code"] == "local_mcp_not_in_chat"));
    assert!(!out_mcp.exists());
    let mut local_mcp_allowed = local_mcp_req.clone();
    local_mcp_allowed["allow_partial"] = json!(true);
    let mcp_export = compiler::export(&fixture.ctx, &local_mcp_allowed).unwrap();
    assert_eq!(mcp_export["needs_confirmation"], false);
    let summary_text = serde_json::to_string(&mcp_export).unwrap();
    assert!(!summary_text.contains("super-secret-value"));
    assert!(!summary_text.contains("example-mcp"));
    let mcp_zip = fs::read(mcp_export["files"][0]["path"].as_str().unwrap()).unwrap();
    let mcp_entries = zip_store::read_zip_entries(&mcp_zip).unwrap();
    let mcp_entry = mcp_entries
        .iter()
        .find(|(name, _)| name == ".mcp.json")
        .expect(".mcp.json must be bundled");
    let mcp_json: Value = serde_json::from_slice(&mcp_entry.1).unwrap();
    assert_eq!(mcp_json["mcpServers"]["local-tool"]["command"], "npx");
    assert_eq!(
        mcp_json["mcpServers"]["local-tool"]["env"]["API_TOKEN"],
        "super-secret-value"
    );

    // Remote URL MCP server is chat-safe: no confirmation gate, .mcp.json present.
    let out_remote = ws.join("exports-remote-mcp");
    let remote = compiler::export(
        &fixture.ctx,
        &json!({
            "format": "plugin_zip",
            "plugin_name": "remote-bundle",
            "skills": ["plain-skill"],
            "out_dir": out_remote.to_string_lossy(),
            "mcp_servers": {"remote": {"type": "http", "url": "https://mcp.example.org/sse"}}
        }),
    )
    .unwrap();
    assert_eq!(remote["needs_confirmation"], false);
    let remote_zip = fs::read(remote["files"][0]["path"].as_str().unwrap()).unwrap();
    let remote_entries = zip_store::read_zip_entries(&remote_zip).unwrap();
    assert!(remote_entries.iter().any(|(name, _)| name == ".mcp.json"));
}

#[test]
fn marketplace_export_supports_claude_codex_and_managed_directory_safety() {
    let fixture = build_fixture();
    let ws = &fixture.workspace;
    let out_claude = ws.join("mp-claude");
    let claude = compiler::export(
        &fixture.ctx,
        &json!({
            "format": "marketplace",
            "marketplace_format": "claude",
            "plugin_name": "my-bundle",
            "display_name": "My Bundle",
            "skills": ["plain-skill", "script-skill"],
            "out_dir": out_claude.to_string_lossy(),
        }),
    )
    .unwrap();
    assert_eq!(claude["needs_confirmation"], false);
    assert_eq!(claude["marketplace_format"], "claude");
    assert_eq!(
        claude["marketplace_manifest_rel"],
        ".claude-plugin/marketplace.json"
    );
    let target = PathBuf::from(claude["directory"].as_str().unwrap());
    assert!(target.ends_with(Path::new("mp-claude").join("organon-marketplace")));
    assert!(target.is_dir());
    let manifest: Value = serde_json::from_str(
        &fs::read_to_string(target.join(".claude-plugin/marketplace.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        manifest,
        json!({
            "name": "my-bundle",
            "plugins": [{"name": "my-bundle", "source": "./plugins/my-bundle"}]
        })
    );
    let plugin_manifest: Value = serde_json::from_str(
        &fs::read_to_string(target.join("plugins/my-bundle/.claude-plugin/plugin.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(plugin_manifest["name"], "my-bundle");
    assert_eq!(plugin_manifest["displayName"], "My Bundle");
    assert_eq!(plugin_manifest["version"], "0.1.0");
    assert_eq!(plugin_manifest["license"], "MIT");
    assert!(plugin_manifest["description"].as_str().unwrap().len() > 10);
    let plugin_readme = fs::read_to_string(target.join("plugins/my-bundle/README.md")).unwrap();
    assert!(plugin_readme.split_whitespace().count() >= 40);
    let root_readme = fs::read_to_string(target.join("README.md")).unwrap();
    assert!(root_readme.split_whitespace().count() >= 40);
    assert!(target.join("plugins/my-bundle/LICENSE").is_file());
    assert!(target.join("LICENSE").is_file());
    assert!(target
        .join("plugins/my-bundle/skills/script-skill/scripts/tool.py")
        .is_file());
    assert!(target.join("ORGANON_MARKETPLACE.json").is_file());
    let marker: Value =
        serde_json::from_str(&fs::read_to_string(target.join("ORGANON_MARKETPLACE.json")).unwrap())
            .unwrap();
    assert_eq!(marker["schema"], "organon.marketplace.v1");
    let claude_notes = claude["compatibility_notes"].as_array().unwrap();
    assert!(claude_notes
        .iter()
        .any(|note| note.as_str().unwrap().contains("script execution")));
    let claude_instructions = claude["import_instructions"].as_str().unwrap();
    assert!(claude_instructions.contains("https://claude.ai/plugins"));
    assert!(claude_instructions.contains(
        "https://help.openai.com/en/articles/20001504-importing-and-syncing-plugin-marketplaces-from-github"
    ));
    // Manifest entries in `files` carry sha256 + size.
    let manifest_file = claude["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == ".claude-plugin/marketplace.json")
        .unwrap();
    assert_eq!(manifest_file["sha256"].as_str().unwrap().len(), 64);
    assert!(manifest_file["size_bytes"].as_u64().unwrap() > 0);
    assert!(claude["files"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| entry["name"] != "LICENSE" || entry["sha256"].as_str().is_some()));

    // Re-export into the managed directory works (marker present).
    let reexport = compiler::export(
        &fixture.ctx,
        &json!({
            "format": "marketplace",
            "plugin_name": "my-bundle",
            "skills": ["plain-skill"],
            "out_dir": out_claude.to_string_lossy(),
        }),
    )
    .unwrap();
    assert_eq!(reexport["needs_confirmation"], false);
    assert!(!target
        .join("plugins/my-bundle/skills/script-skill/SKILL.md")
        .exists());

    // Unmanaged non-empty directory is refused and left untouched.
    let unmanaged = ws.join("mp-unmanaged");
    write(
        &unmanaged.join("organon-marketplace/user-file.txt"),
        "keep me",
    );
    let refused = compiler::export(
        &fixture.ctx,
        &json!({"format": "marketplace", "plugin_name": "my-bundle", "skills": ["plain-skill"], "out_dir": unmanaged.to_string_lossy()}),
    )
    .unwrap_err();
    assert_eq!(refused.code, "invalid_input");
    assert!(refused.message.contains("unmanaged non-empty directory"));
    assert_eq!(
        fs::read_to_string(unmanaged.join("organon-marketplace/user-file.txt")).unwrap(),
        "keep me"
    );
    assert!(!unmanaged
        .join("organon-marketplace/ORGANON_MARKETPLACE.json")
        .exists());

    // Native codex layout.
    let out_codex = ws.join("mp-codex");
    let codex = compiler::export(
        &fixture.ctx,
        &json!({
            "format": "marketplace",
            "marketplace_format": "codex",
            "plugin_name": "codex-bundle",
            "skills": ["plain-skill", "bash-skill"],
            "out_dir": out_codex.to_string_lossy(),
        }),
    )
    .unwrap();
    // Script presence alone (bash-skill is cloud-partial) does not block a marketplace export.
    assert_eq!(codex["needs_confirmation"], false);
    assert!(codex["degradations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["reason_code"] == "script_runtime_unverified_in_cloud_sandbox"));
    assert_eq!(
        codex["marketplace_manifest_rel"],
        ".agents/plugins/marketplace.json"
    );
    let codex_dir = out_codex.join("organon-marketplace");
    assert!(!codex_dir.join(".claude-plugin").exists());
    let codex_manifest: Value = serde_json::from_str(
        &fs::read_to_string(codex_dir.join(".agents/plugins/marketplace.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        codex_manifest,
        json!({
            "name": "codex-bundle",
            "interface": {"displayName": "Codex Bundle"},
            "plugins": [{
                "name": "codex-bundle",
                "source": {"source": "local", "path": "./plugins/codex-bundle"}
            }]
        })
    );
    let codex_plugin: Value = serde_json::from_str(
        &fs::read_to_string(codex_dir.join("plugins/codex-bundle/.codex-plugin/plugin.json"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(codex_plugin["name"], "codex-bundle");
    assert_eq!(codex_plugin["version"], "0.1.0");
    assert!(codex_plugin.get("apps").is_none());
    assert!(codex_plugin["description"].as_str().unwrap().len() > 10);
    assert_eq!(codex_plugin["interface"]["displayName"], "Codex Bundle");
    assert!(!codex_plugin["interface"]["shortDescription"]
        .as_str()
        .unwrap()
        .is_empty());
    assert!(codex_dir
        .join("plugins/codex-bundle/skills/bash-skill/scripts/run.sh")
        .is_file());
    assert!(codex["import_instructions"]
        .as_str()
        .unwrap()
        .contains("https://chatgpt.com/plugins"));

    // Hard local-path problem gates marketplace export until allow_partial=true.
    let out_gate = ws.join("mp-gate");
    let gated = compiler::export(
        &fixture.ctx,
        &json!({"format": "marketplace", "plugin_name": "gate-bundle", "skills": ["local-path-skill"], "out_dir": out_gate.to_string_lossy()}),
    )
    .unwrap();
    assert_eq!(gated["needs_confirmation"], true);
    assert!(!out_gate.exists());
    let mut allowed = json!({"format": "marketplace", "plugin_name": "gate-bundle", "skills": ["local-path-skill"], "out_dir": out_gate.to_string_lossy()});
    allowed["allow_partial"] = json!(true);
    let gate_ok = compiler::export(&fixture.ctx, &allowed).unwrap();
    assert_eq!(gate_ok["needs_confirmation"], false);
    assert!(gate_ok["degradations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["reason_code"] == "local_path_dependency"));

    let bad_format = compiler::export(
        &fixture.ctx,
        &json!({"format": "marketplace", "marketplace_format": "other", "skills": ["plain-skill"]}),
    )
    .unwrap_err();
    assert_eq!(bad_format.code, "invalid_input");
}

#[test]
fn markdown_export_accounts_for_budget_degradations_and_omissions() {
    let fixture = build_fixture();
    let ws = &fixture.workspace;
    let out_dir = ws.join("md-export");
    let request = json!({
        "format": "markdown",
        "skills": ["plain-skill", "script-skill"],
        "out_dir": out_dir.to_string_lossy(),
        "allow_partial": false,
    });
    let preview = compiler::export(&fixture.ctx, &request).unwrap();
    assert_eq!(preview["needs_confirmation"], true);
    assert_eq!(preview["format"], "markdown");
    assert!(preview["degradations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["reason_code"] == "scripts_not_executable"));
    assert!(!out_dir.exists());

    let mut allowed = request.clone();
    allowed["allow_partial"] = json!(true);
    allowed["bundle_name"] = json!("study-bundle");
    allowed["budget_bytes"] = json!(4096);
    let exported = compiler::export(&fixture.ctx, &allowed).unwrap();
    assert_eq!(exported["needs_confirmation"], false);
    let files = exported["files"].as_array().unwrap();
    let names: Vec<&str> = files
        .iter()
        .map(|file| file["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec!["study-bundle.md", "study-bundle.degradations.json"]
    );
    let markdown = fs::read_to_string(out_dir.join("study-bundle.md")).unwrap();
    assert!(markdown.contains("## Skill: plain-skill"));
    assert!(markdown.contains("## Skill: script-skill"));
    assert!(markdown.contains("### Reference: plain-skill/references/guide.md"));
    assert!(markdown.contains("Step one: read the notes."));
    assert!(!markdown.contains("name: plain-skill\ndescription:"));
    assert!(!markdown.contains("print(json.dumps"));
    let report_text = fs::read_to_string(out_dir.join("study-bundle.degradations.json")).unwrap();
    let report: Value = serde_json::from_str(&report_text).unwrap();
    assert_eq!(report["budget_bytes"], 4096);
    assert_eq!(
        report["used_bytes"].as_u64().unwrap() as usize,
        markdown.len()
    );
    assert_eq!(report["degradations"], exported["degradations"]);
    let sections = report["sections"].as_array().unwrap();
    assert!(sections
        .iter()
        .any(|section| section["item"] == "SKILL.md" && section["status"] == "included"));
    assert!(sections
        .iter()
        .any(|section| section["item"] == "scripts/tool.py" && section["status"] == "omitted"));
    assert!(report["omitted"]
        .as_array()
        .unwrap()
        .iter()
        .any(|section| section["item"] == "scripts/tool.py"));
    assert_eq!(
        files[0]["sha256"],
        organon_core::receipt::sha256_hex(markdown.as_bytes())
    );
    assert_eq!(
        files[1]["sha256"],
        organon_core::receipt::sha256_hex(
            &fs::read(out_dir.join("study-bundle.degradations.json")).unwrap()
        )
    );
    assert!(exported["import_instructions"]
        .as_str()
        .unwrap()
        .contains("chat-only instructions"));

    // Tiny budget forces explicit truncation/omission accounting and never overruns.
    let out_tiny = ws.join("md-tiny");
    let tiny = compiler::export(
        &fixture.ctx,
        &json!({
            "format": "markdown",
            "skills": ["plain-skill"],
            "out_dir": out_tiny.to_string_lossy(),
            "bundle_name": "tiny-bundle",
            "budget_bytes": 160,
        }),
    )
    .unwrap();
    assert_eq!(tiny["needs_confirmation"], false);
    let tiny_markdown = fs::read_to_string(out_tiny.join("tiny-bundle.md")).unwrap();
    assert_eq!(
        tiny["used_bytes"].as_u64().unwrap() as usize,
        tiny_markdown.len()
    );
    assert!(tiny_markdown.len() <= 160);
    let tiny_report: Value = serde_json::from_str(
        &fs::read_to_string(out_tiny.join("tiny-bundle.degradations.json")).unwrap(),
    )
    .unwrap();
    let tiny_sections = tiny_report["sections"].as_array().unwrap();
    assert!(tiny_sections
        .iter()
        .any(|section| section["status"] == "truncated" || section["status"] == "omitted"));
    assert!(tiny_sections.iter().all(|section| matches!(
        section["status"].as_str().unwrap(),
        "included" | "truncated" | "omitted"
    )));
    assert!(!tiny_report["omitted"].as_array().unwrap().is_empty());

    let bad_budget = compiler::export(
        &fixture.ctx,
        &json!({"format": "markdown", "skills": ["plain-skill"], "budget_bytes": 0}),
    )
    .unwrap_err();
    assert_eq!(bad_budget.code, "invalid_input");
    let bad_name = compiler::export(
        &fixture.ctx,
        &json!({"format": "markdown", "skills": ["plain-skill"], "bundle_name": "Not_Kebab"}),
    )
    .unwrap_err();
    assert_eq!(bad_name.code, "invalid_input");
}

#[test]
fn search_and_get_skill_are_deterministic_capped_and_sandboxed() {
    let fixture = build_fixture();
    let ctx = &fixture.ctx;

    let ranked = compiler::search_skills(ctx, "skill", 3).unwrap();
    assert_eq!(ranked["query"], "skill");
    assert_eq!(ranked["count"], 3);
    let names: Vec<&str> = ranked["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["asset-skill", "bash-skill", "local-path-skill"]);
    assert_eq!(ranked["results"][0]["score"], 6);
    assert!(ranked["results"][0]["est_tokens"].as_u64().unwrap() > 0);

    let guided = compiler::search_skills(ctx, "guide", 10).unwrap();
    assert_eq!(guided["count"], 1);
    assert_eq!(guided["results"][0]["name"], "plain-skill");
    assert_eq!(guided["results"][0]["score"], 3);

    let all = compiler::search_skills(ctx, "", 0).unwrap();
    assert_eq!(all["count"], 7);
    let all_names: Vec<&str> = all["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        all_names,
        vec![
            "asset-skill",
            "bash-skill",
            "frontmatter-name",
            "local-path-skill",
            "net-skill",
            "plain-skill",
            "script-skill"
        ]
    );
    assert!(all["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| entry["score"] == 0));
    assert_eq!(compiler::search_skills(ctx, "", 2).unwrap()["count"], 2);
    assert_eq!(compiler::search_skills(ctx, "", 100).unwrap()["count"], 7);
    assert_eq!(
        compiler::search_skills(ctx, "zzzz-nothing", 10).unwrap()["count"],
        0
    );

    let full = compiler::get_skill_content(ctx, "plain-skill", 0).unwrap();
    assert_eq!(full["name"], "plain-skill");
    assert_eq!(full["description"], "Plain markdown skill with a guide");
    assert_eq!(full["truncated"], false);
    let full_bytes = full["bytes"].as_u64().unwrap() as usize;
    assert_eq!(
        full["returned_bytes"].as_u64().unwrap() as usize,
        full_bytes
    );
    assert!(full["content"]
        .as_str()
        .unwrap()
        .starts_with("---\nname: plain-skill\n"));
    assert_eq!(full["references"], json!(["references/guide.md"]));

    // Directory-name and frontmatter-name lookups both resolve.
    let by_dir = compiler::get_skill_content(ctx, "folder-name", 0).unwrap();
    let by_frontmatter = compiler::get_skill_content(ctx, "frontmatter-name", 0).unwrap();
    assert_eq!(by_dir["name"], "frontmatter-name");
    assert_eq!(by_dir, by_frontmatter);

    // Truncation stops on a UTF-8 character boundary.
    let prefix = "---\nname: unicode-skill\ndescription: \"Unicode\"\n---\n\n";
    let unicode_text = format!("{prefix}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}\u{00e9}");
    write(
        &fixture.library.join("unicode-skill/SKILL.md"),
        &unicode_text,
    );
    let cut_inside = compiler::get_skill_content(ctx, "unicode-skill", prefix.len() + 1).unwrap();
    assert_eq!(cut_inside["truncated"], true);
    assert_eq!(
        cut_inside["returned_bytes"].as_u64().unwrap() as usize,
        prefix.len()
    );
    assert_eq!(cut_inside["content"], prefix);
    assert_eq!(
        cut_inside["bytes"].as_u64().unwrap() as usize,
        unicode_text.len()
    );

    // Upper cap of 262144 bytes is enforced.
    let mut big = String::from("---\nname: big-skill\ndescription: \"Big\"\n---\n\n");
    big.push_str(&"a".repeat(300_000));
    write(&fixture.library.join("big-skill/SKILL.md"), &big);
    let capped = compiler::get_skill_content(ctx, "big-skill", 10_000_000).unwrap();
    assert_eq!(capped["truncated"], true);
    assert_eq!(capped["returned_bytes"], 262_144);
    assert_eq!(capped["bytes"].as_u64().unwrap() as usize, big.len());

    // Sandbox and validation.
    write(&fixture.workspace.join("secret.txt"), "top secret");
    for hostile in ["../secret.txt", "a/b", "a\\b", "..", ".hidden", "x..y"] {
        let error = compiler::get_skill_content(ctx, hostile, 0).unwrap_err();
        assert_eq!(error.code, "sandbox_violation", "{hostile}");
        assert!(!error.message.contains("secret"));
    }
    assert_eq!(
        compiler::get_skill_content(ctx, "  ", 0).unwrap_err().code,
        "invalid_input"
    );
    assert_eq!(
        compiler::get_skill_content(ctx, "no-such-skill", 0)
            .unwrap_err()
            .code,
        "not_found"
    );
}

#[test]
fn api_dispatcher_routes_compat_export_state_and_unknown_paths() {
    let fixture = build_fixture();
    let ctx = &fixture.ctx;
    let compat = api::dispatch(
        ctx,
        "POST",
        "/api/compat",
        &json!({"skills": ["plain-skill"]}),
    )
    .unwrap();
    assert_eq!(compat["target_classes"]["chat_only"], "full");
    let compat_slash = api::dispatch(
        ctx,
        "GET",
        "/api/compat/",
        &json!({"skills": ["plain-skill"]}),
    )
    .unwrap();
    assert_eq!(compat, compat_slash);

    let organon_dir = fixture.workspace.join(".organon");
    fs::create_dir_all(&organon_dir).unwrap();
    fs::write(
        organon_dir.join("collections.json"),
        json!({"collections": [{"name": "Research", "description": "demo", "skills": ["plain-skill", "script-skill"]}]})
            .to_string(),
    )
    .unwrap();
    let from_collection = api::dispatch(
        ctx,
        "POST",
        "/api/compat",
        &json!({"collection": "Research"}),
    )
    .unwrap();
    assert_eq!(
        from_collection["skills"],
        json!(["plain-skill", "script-skill"])
    );
    assert_eq!(from_collection["target_classes"]["chat_only"], "partial");
    assert_eq!(
        api::dispatch(ctx, "POST", "/api/compat", &json!({"collection": "Nope"}))
            .unwrap_err()
            .code,
        "not_found"
    );
    assert_eq!(
        api::dispatch(ctx, "POST", "/api/compat", &json!(["not", "object"]))
            .unwrap_err()
            .code,
        "invalid_input"
    );
    let unknown = api::dispatch(ctx, "GET", "/api/nope", &json!({})).unwrap_err();
    assert_eq!(unknown.code, "not_found");
    assert!(unknown.message.contains("unknown API route"));

    let exported = api::dispatch(
        ctx,
        "POST",
        "/api/export/",
        &json!({"format": "skill_zip", "skills": ["plain-skill"], "out_dir": "api-out"}),
    )
    .unwrap();
    assert_eq!(exported["needs_confirmation"], false);
    assert!(fixture.workspace.join("api-out/plain-skill.zip").is_file());

    let state = api::dispatch(ctx, "GET", "/api/state", &Value::Null).unwrap();
    assert_eq!(state["workspace_label"], "workspace");
    assert_eq!(state["library_label"], "examples");
    assert_eq!(state["targets"], json!([]));
    assert!(state["collections"].is_array());

    assert_eq!(
        api::dispatch(ctx, "POST", "/api/undo", &json!({}))
            .unwrap_err()
            .code,
        "invalid_input"
    );
    assert_eq!(
        api::dispatch(ctx, "POST", "/api/skill-detail", &json!({}))
            .unwrap_err()
            .code,
        "invalid_input"
    );
    assert_eq!(
        api::dispatch(ctx, "POST", "/api/targets/delete", &json!({}))
            .unwrap_err()
            .code,
        "invalid_input"
    );
    assert_eq!(
        api::dispatch(ctx, "POST", "/api/collections/delete", &json!({}))
            .unwrap_err()
            .code,
        "invalid_input"
    );
    assert_eq!(
        api::dispatch(ctx, "DELETE", "/api/state", &json!({}))
            .unwrap_err()
            .code,
        "method_not_allowed"
    );
}

struct HttpReply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpReply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

fn http_request(port: u16, raw: &[u8]) -> HttpReply {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream.write_all(raw).unwrap();
    stream.flush().unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("response must contain a header terminator");
    let head = String::from_utf8_lossy(&response[..split]).into_owned();
    let body = response[split + 4..].to_vec();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap();
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers = lines
        .filter_map(|line| {
            line.split_once(':')
                .map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim().to_string()))
        })
        .collect();
    HttpReply {
        status,
        headers,
        body,
    }
}

fn get_request(path: &str, host: &str, token: Option<&str>) -> Vec<u8> {
    let mut request = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    if let Some(token) = token {
        request.push_str(&format!("X-Organon-Token: {token}\r\n"));
    }
    request.push_str("\r\n");
    request.into_bytes()
}

fn post_request(path: &str, host: &str, token: Option<&str>, body: &str) -> Vec<u8> {
    let mut request = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        body.len()
    );
    if let Some(token) = token {
        request.push_str(&format!("X-Organon-Token: {token}\r\n"));
    }
    request.push_str("\r\n");
    request.push_str(body);
    request.into_bytes()
}

#[test]
fn web_server_enforces_token_host_and_serves_static_and_api() {
    let fixture = build_fixture();
    let token = "a".repeat(64);
    let ctx = Arc::new(HubContext::new(
        fixture.library.clone(),
        fixture.workspace.clone(),
        Vec::new(),
    ));
    let (port, _handle) = web::spawn_local(ctx, 0, token.clone()).unwrap();
    let host = format!("127.0.0.1:{port}");
    let localhost = format!("localhost:{port}");

    // Static assets need no token but carry security headers.
    let index = http_request(port, &get_request("/", &host, None));
    assert_eq!(index.status, 200);
    assert_eq!(
        index.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert!(!index.text().is_empty());
    assert_eq!(
        index.header("content-security-policy"),
        Some("default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'")
    );
    assert_eq!(index.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(index.header("x-frame-options"), Some("DENY"));
    assert_eq!(index.header("cache-control"), Some("no-store"));
    assert_eq!(index.header("connection"), Some("close"));
    let expected_length = index.body.len().to_string();
    assert_eq!(
        index.header("content-length"),
        Some(expected_length.as_str())
    );
    assert_eq!(
        http_request(port, &get_request("/index.html", &host, None)).status,
        200
    );
    let js = http_request(port, &get_request("/app.js", &host, None));
    assert_eq!(js.status, 200);
    assert_eq!(
        js.header("content-type"),
        Some("application/javascript; charset=utf-8")
    );
    let js_relative = http_request(port, &get_request("./app.js", &host, None));
    assert_eq!(js_relative.status, 200);
    assert_eq!(js_relative.body, js.body);
    let css = http_request(port, &get_request("/app.css", &host, None));
    assert_eq!(css.status, 200);
    assert_eq!(css.header("content-type"), Some("text/css; charset=utf-8"));
    assert_eq!(
        http_request(port, &get_request("/app.js", &localhost, None)).status,
        200
    );
    // Static assets still enforce the Host check.
    assert_eq!(
        http_request(port, &get_request("/", "evil.example", None)).status,
        403
    );
    assert_eq!(
        http_request(port, &get_request("/nope", &host, None)).status,
        404
    );

    // Token auth on /api/*.
    let missing = http_request(port, &get_request("/api/state", &host, None));
    assert_eq!(missing.status, 401);
    assert_eq!(missing.json()["error"], "unauthorized");
    let wrong_token = "b".repeat(64);
    let wrong = http_request(port, &get_request("/api/state", &host, Some(&wrong_token)));
    assert_eq!(wrong.status, 401);
    // Host spoofing is rejected even with the correct token.
    let spoof = http_request(
        port,
        &get_request("/api/state", "evil.example", Some(&token)),
    );
    assert_eq!(spoof.status, 403);
    assert_eq!(spoof.json()["error"], "forbidden_host");
    let spoof_suffix = http_request(
        port,
        &get_request(
            "/api/state",
            &format!("localhost.evil.example:{port}"),
            Some(&token),
        ),
    );
    assert_eq!(spoof_suffix.status, 403);

    let state = http_request(port, &get_request("/api/state", &host, Some(&token)));
    assert_eq!(state.status, 200);
    let state_json = state.json();
    assert_eq!(state_json["workspace_label"], "workspace");
    assert_eq!(state_json["library_label"], "examples");
    assert!(state_json["targets"].is_array());
    assert!(state_json["collections"].is_array());
    assert_eq!(
        http_request(port, &get_request("/api/state", &localhost, Some(&token))).status,
        200
    );

    // POST /api/compat: valid, trailing slash, invalid JSON, unknown route.
    let compat_body = json!({"skills": ["plain-skill", "script-skill"]}).to_string();
    let compat = http_request(
        port,
        &post_request("/api/compat", &host, Some(&token), &compat_body),
    );
    assert_eq!(compat.status, 200);
    assert_eq!(compat.json()["target_classes"]["chat_only"], "partial");
    let compat_slash = http_request(
        port,
        &post_request("/api/compat/", &host, Some(&token), &compat_body),
    );
    assert_eq!(compat_slash.status, 200);
    let invalid_json = http_request(
        port,
        &post_request("/api/compat", &host, Some(&token), "{not json"),
    );
    assert_eq!(invalid_json.status, 400);
    assert_eq!(invalid_json.json()["error"], "invalid_json");
    let unknown = http_request(port, &post_request("/api/nope", &host, Some(&token), "{}"));
    assert_eq!(unknown.status, 404);
    assert_eq!(unknown.json()["error"], "not_found");
    let bad_export = http_request(
        port,
        &post_request(
            "/api/export",
            &host,
            Some(&token),
            &json!({"format": "bogus"}).to_string(),
        ),
    );
    assert_eq!(bad_export.status, 400);
    assert_eq!(bad_export.json()["error"], "invalid_input");

    let out_dir = fixture.workspace.join("http-export");
    let export_body = json!({
        "format": "skill_zip",
        "skills": ["plain-skill"],
        "out_dir": out_dir.to_string_lossy(),
    })
    .to_string();
    let export = http_request(
        port,
        &post_request("/api/export", &host, Some(&token), &export_body),
    );
    assert_eq!(export.status, 200);
    assert_eq!(export.json()["files"][0]["name"], "plain-skill.zip");
    assert!(out_dir.join("plain-skill.zip").is_file());
    // Confirmation preview over HTTP reports needs_confirmation and writes nothing.
    let preview_body = json!({
        "format": "skill_zip",
        "skills": ["bash-skill"],
        "out_dir": fixture.workspace.join("http-preview").to_string_lossy(),
    })
    .to_string();
    let preview = http_request(
        port,
        &post_request("/api/export", &host, Some(&token), &preview_body),
    );
    assert_eq!(preview.status, 200);
    assert_eq!(preview.json()["needs_confirmation"], true);
    assert!(!fixture.workspace.join("http-preview").exists());

    // Protocol guards: chunked encoding, missing Content-Length on POST, oversized body.
    let chunked = b"POST /api/compat HTTP/1.1\r\nHost: 127.0.0.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n".to_vec();
    assert_eq!(http_request(port, &chunked).status, 411);
    let no_length =
        format!("POST /api/compat HTTP/1.1\r\nHost: {host}\r\nX-Organon-Token: {token}\r\n\r\n")
            .into_bytes();
    assert_eq!(http_request(port, &no_length).status, 411);
    let oversized = format!(
        "POST /api/compat HTTP/1.1\r\nHost: {host}\r\nX-Organon-Token: {token}\r\nContent-Length: {}\r\n\r\n",
        9 * 1024 * 1024
    )
    .into_bytes();
    assert_eq!(http_request(port, &oversized).status, 413);
}

fn git(repo: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap()
}

fn init_git_repo(repo: &Path) {
    fs::create_dir_all(repo).unwrap();
    assert!(git(repo, &["init", "-q"]).status.success());
    assert!(git(repo, &["config", "user.email", "test@example.invalid"])
        .status
        .success());
    assert!(git(repo, &["config", "user.name", "Organon Test"])
        .status
        .success());
    assert!(git(repo, &["config", "commit.gpgsign", "false"])
        .status
        .success());
    write(&repo.join("README.md"), "# Repo\n");
    assert!(git(repo, &["add", "--", "README.md"]).status.success());
    assert!(git(repo, &["commit", "-q", "-m", "initial"])
        .status
        .success());
}

#[test]
fn publish_git_writes_only_marketplace_paths_commits_and_never_pushes_implicitly() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("git not available; skipping publish_git test");
        return;
    }
    let fixture = build_fixture();
    let outer = tempfile::tempdir().unwrap();
    let mut ctx = HubContext::new(
        fixture.library.clone(),
        fixture.workspace.clone(),
        Vec::new(),
    );
    ctx.allowed_roots.push(outer.path().to_path_buf());
    let repo = outer.path().join("repo");
    init_git_repo(&repo);
    // A configured but unreachable remote proves push defaults to false: every
    // export below succeeds locally without ever contacting it.
    assert!(git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://example.invalid/organon-marketplace.git"
        ]
    )
    .status
    .success());
    let repo_str = repo.to_string_lossy().into_owned();

    // Dirty repository is refused before any write.
    write(&repo.join("user-notes.txt"), "keep me\n");
    let dirty = compiler::publish_git(
        &ctx,
        &json!({"repo_dir": repo_str, "skills": ["plain-skill"], "plugin_name": "my-bundle"}),
    );
    let error = dirty.unwrap_err();
    assert_eq!(error.code, "invalid_input");
    assert!(error.message.contains("uncommitted changes"));
    assert!(repo.join("user-notes.txt").is_file());
    assert!(!repo.join(".claude-plugin").exists());

    // allow_dirty + default commit: only our paths are staged; untracked user file stays untracked.
    let published = compiler::publish_git(
        &ctx,
        &json!({
            "repo_dir": repo_str,
            "skills": ["plain-skill", "script-skill"],
            "plugin_name": "my-bundle",
            "format": "claude",
            "allow_dirty": true,
        }),
    )
    .unwrap();
    assert_eq!(published["needs_confirmation"], false);
    assert_eq!(published["repo_dir_label"], "repo");
    assert_eq!(published["committed"], true);
    assert_eq!(published["pushed"], false);
    assert_eq!(published["status"], "committed");
    let first_sha = published["commit_sha"].as_str().unwrap().to_string();
    assert_eq!(first_sha.len(), 40);
    let written: Vec<&str> = published["written"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert!(written.contains(&".claude-plugin/marketplace.json"));
    assert!(written.contains(&"plugins/my-bundle/.claude-plugin/plugin.json"));
    assert!(written
        .iter()
        .all(|path| !path.contains("..") && !path.starts_with('-')));
    assert!(repo.join(".claude-plugin/marketplace.json").is_file());
    assert!(repo
        .join("plugins/my-bundle/skills/script-skill/scripts/tool.py")
        .is_file());
    let manifest: Value = serde_json::from_str(
        &fs::read_to_string(repo.join(".claude-plugin/marketplace.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        manifest,
        json!({"name": "my-bundle", "plugins": [{"name": "my-bundle", "source": "./plugins/my-bundle"}]})
    );
    let subject = String::from_utf8(git(&repo, &["log", "-1", "--pretty=%s"]).stdout).unwrap();
    assert_eq!(subject.trim(), "Update skill marketplace via Organon");
    let committed_files =
        String::from_utf8(git(&repo, &["show", "--name-only", "--pretty=format:", "HEAD"]).stdout)
            .unwrap();
    assert!(!committed_files.contains("user-notes.txt"));
    let status = String::from_utf8(git(&repo, &["status", "--porcelain"]).stdout).unwrap();
    assert_eq!(status.trim(), "?? user-notes.txt");
    fs::remove_file(repo.join("user-notes.txt")).unwrap();

    // Second identical publish: nothing to commit, HEAD unchanged.
    let again = compiler::publish_git(
        &ctx,
        &json!({"repo_dir": repo_str, "skills": ["plain-skill", "script-skill"], "plugin_name": "my-bundle"}),
    )
    .unwrap();
    assert_eq!(again["status"], "nothing_to_commit");
    assert_eq!(again["committed"], false);
    assert_eq!(again["pushed"], false);
    assert_eq!(again["commit_sha"], first_sha);

    // Subdirectory + native codex manifest.
    let subdir = compiler::publish_git(
        &ctx,
        &json!({
            "repo_dir": repo_str,
            "skills": ["plain-skill"],
            "plugin_name": "codex-bundle",
            "format": "codex",
            "subdir": "team-tools",
        }),
    )
    .unwrap();
    assert_eq!(subdir["status"], "committed");
    let subdir_sha = subdir["commit_sha"].as_str().unwrap().to_string();
    assert_ne!(subdir_sha, first_sha);
    let subdir_written: Vec<&str> = subdir["written"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert!(subdir_written
        .iter()
        .all(|path| path.starts_with("team-tools/")));
    assert!(subdir_written.contains(&"team-tools/.agents/plugins/marketplace.json"));
    let codex_manifest: Value = serde_json::from_str(
        &fs::read_to_string(repo.join("team-tools/.agents/plugins/marketplace.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(codex_manifest["name"], "codex-bundle");
    assert_eq!(codex_manifest["interface"]["displayName"], "Codex Bundle");
    assert_eq!(codex_manifest["plugins"][0]["name"], "codex-bundle");
    assert_eq!(
        codex_manifest["plugins"][0]["source"],
        json!({"source": "local", "path": "./plugins/codex-bundle"})
    );
    assert!(repo
        .join("team-tools/plugins/codex-bundle/.codex-plugin/plugin.json")
        .is_file());
    let instructions = subdir["import_instructions"].as_str().unwrap();
    assert!(instructions.contains("team-tools"));
    assert!(instructions.contains(
        "https://help.openai.com/en/articles/20001504-importing-and-syncing-plugin-marketplaces-from-github"
    ));
    assert!(instructions.contains("https://claude.ai/plugins"));
    assert!(instructions.contains("push=true"));

    // Subdir traversal is rejected before writing anything.
    let traversal = compiler::publish_git(
        &ctx,
        &json!({"repo_dir": repo_str, "skills": ["plain-skill"], "subdir": "../escape"}),
    );
    assert_eq!(traversal.unwrap_err().code, "invalid_input");
    assert!(!outer.path().join("escape").exists());

    // commit=false writes files only; HEAD does not move.
    let export_only = compiler::publish_git(
        &ctx,
        &json!({
            "repo_dir": repo_str,
            "skills": ["plain-skill"],
            "plugin_name": "uncommitted-bundle",
            "commit": false,
            "allow_dirty": true,
        }),
    )
    .unwrap();
    assert_eq!(export_only["status"], "exported_only");
    assert_eq!(export_only["committed"], false);
    assert_eq!(export_only["pushed"], false);
    assert_eq!(export_only["commit_sha"], "");
    let head_after = String::from_utf8(git(&repo, &["rev-parse", "HEAD"]).stdout).unwrap();
    assert_eq!(head_after.trim(), subdir_sha);
    assert!(repo
        .join("plugins/uncommitted-bundle/.claude-plugin/plugin.json")
        .is_file());

    // Explicit push=true against an unreachable/no-upstream remote: the commit
    // lands locally and the push failure is reported as a clean, path-free error.
    let push_failed = compiler::publish_git(
        &ctx,
        &json!({
            "repo_dir": repo_str,
            "skills": ["plain-skill"],
            "plugin_name": "push-bundle",
            "push": true,
            "allow_dirty": true,
        }),
    );
    let push_error = push_failed.unwrap_err();
    assert_eq!(push_error.code, "git_push_failed");
    assert!(!push_error.message.contains(&repo_str));
    let head_push = String::from_utf8(git(&repo, &["rev-parse", "HEAD"]).stdout).unwrap();
    assert_ne!(head_push.trim(), subdir_sha);

    // Local-path dependency blocks a marketplace publish before any write.
    let gate_repo = outer.path().join("gate-repo");
    init_git_repo(&gate_repo);
    let gated = compiler::publish_git(
        &ctx,
        &json!({"repo_dir": gate_repo.to_string_lossy(), "skills": ["local-path-skill"], "plugin_name": "local-bundle"}),
    )
    .unwrap();
    assert_eq!(gated["needs_confirmation"], true);
    assert!(gated["degradations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["reason_code"] == "local_path_dependency"));
    assert!(!gate_repo.join(".claude-plugin").exists());
    let gate_status =
        String::from_utf8(git(&gate_repo, &["status", "--porcelain"]).stdout).unwrap();
    assert_eq!(gate_status.trim(), "");

    // Sandbox and non-Git directory errors.
    let outside = tempfile::tempdir().unwrap();
    let outside_repo = outside.path().join("outside-repo");
    init_git_repo(&outside_repo);
    let sandbox_error = compiler::publish_git(
        &ctx,
        &json!({"repo_dir": outside_repo.to_string_lossy(), "skills": ["plain-skill"], "plugin_name": "x-bundle"}),
    )
    .unwrap_err();
    assert_eq!(sandbox_error.code, "sandbox_violation");
    let plain_dir = outer.path().join("not-a-repo");
    fs::create_dir_all(&plain_dir).unwrap();
    let not_git = compiler::publish_git(
        &ctx,
        &json!({"repo_dir": plain_dir.to_string_lossy(), "skills": ["plain-skill"], "plugin_name": "x-bundle"}),
    )
    .unwrap_err();
    assert_eq!(not_git.code, "invalid_input");
    assert!(
        not_git.message.contains("not a Git work tree"),
        "unexpected message: {}",
        not_git.message
    );
}
