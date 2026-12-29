//! Static capability and compatibility analysis for library skills.
//!
//! Every result is a deterministic heuristic over file names and script text;
//! it never executes skill code and never claims to measure model behaviour.

use super::{collect_skill_files, read_text_prefix, LibrarySkill, COMPAT_NOTE, EST_TOKENS_BASIS};
use crate::ToolError;
use serde_json::{json, Value};

const MAX_SCRIPT_SCAN_BYTES: u64 = 1024 * 1024;
const SCRIPT_EXTENSIONS: [&str; 13] = [
    "py", "sh", "bash", "ps1", "psm1", "js", "mjs", "cjs", "rs", "rb", "pl", "bat", "cmd",
];
const REFERENCE_TEXT_EXTENSIONS: [&str; 9] = [
    "md", "txt", "json", "yaml", "yml", "toml", "xml", "rst", "html",
];
const PLATFORM_SHELL_INTERPRETERS: [&str; 5] = ["bash", "sh", "powershell", "cmd", "bat"];
const NETWORK_MARKERS: [&str; 7] = [
    "urllib.request",
    "requests.",
    "curl ",
    "fetch(",
    "http.client",
    "httpx",
    "aiohttp",
];

pub(crate) const TARGET_LOCAL_HARNESS: &str = "local_harness";
pub(crate) const TARGET_CLOUD_CODE: &str = "cloud_code_execution";
pub(crate) const TARGET_CHAT_ONLY: &str = "chat_only";

/// One explicit limitation of a skill for a target environment class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Degradation {
    pub skill: String,
    pub target_class: &'static str,
    pub item: String,
    pub reason_code: &'static str,
    pub detail: String,
}

impl Degradation {
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "skill": self.skill,
            "target_class": self.target_class,
            "item": self.item,
            "reason_code": self.reason_code,
            "detail": self.detail,
        })
    }
}

/// Static analysis of one skill.
#[derive(Debug, Clone)]
pub(crate) struct SkillCompat {
    pub name: String,
    pub description: String,
    pub est_tokens: usize,
    pub scripts: Vec<String>,
    pub reference_files: Vec<String>,
    pub other_assets: Vec<String>,
    pub interpreters: Vec<String>,
    pub local_path_deps: bool,
    pub network_calls: bool,
    pub local_harness: &'static str,
    pub cloud_code_execution: &'static str,
    pub chat_only: &'static str,
    pub degradations: Vec<Degradation>,
}

#[derive(Debug)]
struct ScriptScan {
    rel: String,
    interpreter: Option<String>,
    is_python: bool,
    local_path: bool,
    network_calls: bool,
}

fn extension_of(relative: &str) -> String {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    match name.rsplit_once('.') {
        Some((_, extension)) => extension.to_ascii_lowercase(),
        None => String::new(),
    }
}

fn is_script(relative: &str) -> bool {
    let extension = extension_of(relative);
    if SCRIPT_EXTENSIONS.contains(&extension.as_str()) {
        return true;
    }
    relative.starts_with("scripts/")
        && !matches!(
            extension.as_str(),
            "md" | "txt" | "json" | "yaml" | "yml" | "toml"
        )
}

fn is_reference(relative: &str) -> bool {
    if relative == "SKILL.md" || relative == "LICENSE" {
        return false;
    }
    if relative.starts_with("references/") {
        return true;
    }
    REFERENCE_TEXT_EXTENSIONS.contains(&extension_of(relative).as_str())
}

fn shebang_line(text: &str) -> Option<String> {
    text.lines()
        .next()
        .filter(|line| line.starts_with("#!"))
        .map(str::to_lowercase)
}

fn interpreter_for(relative: &str, text: &str) -> Option<String> {
    let extension = extension_of(relative);
    if extension == "sh" || extension == "bash" {
        let prefers_bash = extension == "bash"
            || shebang_line(text)
                .map(|line| line.contains("bash"))
                .unwrap_or(false);
        return Some(if prefers_bash { "bash" } else { "sh" }.to_string());
    }
    let known = match extension.as_str() {
        "py" => Some("python"),
        "ps1" | "psm1" => Some("powershell"),
        "js" | "mjs" | "cjs" => Some("node"),
        "rs" => Some("rust"),
        "rb" => Some("ruby"),
        "pl" => Some("perl"),
        "bat" | "cmd" => Some("cmd"),
        _ => None,
    };
    if let Some(name) = known {
        return Some(name.to_string());
    }
    let line = shebang_line(text)?;
    for (marker, name) in [
        ("python", "python"),
        ("node", "node"),
        ("pwsh", "powershell"),
        ("powershell", "powershell"),
        ("bash", "bash"),
        ("ruby", "ruby"),
        ("perl", "perl"),
    ] {
        if line.contains(marker) {
            return Some(name.to_string());
        }
    }
    if line.contains("sh") {
        return Some("sh".to_string());
    }
    None
}

/// Detect absolute home or drive-letter paths in script text without keeping a
/// copy of the matched path in the report.
pub(crate) fn has_local_path_dependency(text: &str) -> bool {
    if text.contains("/Users/") || text.contains("/home/") {
        return true;
    }
    let bytes = text.as_bytes();
    if bytes.len() < 3 {
        return false;
    }
    for index in 0..bytes.len() - 2 {
        let letter = bytes[index];
        if letter.is_ascii_alphabetic()
            && bytes[index + 1] == b':'
            && (bytes[index + 2] == b'\\' || bytes[index + 2] == b'/')
        {
            let previous_is_word = index > 0 && bytes[index - 1].is_ascii_alphanumeric();
            if !previous_is_word {
                return true;
            }
        }
    }
    false
}

fn has_network_calls(text: &str) -> bool {
    NETWORK_MARKERS.iter().any(|marker| text.contains(marker))
}

fn scan_script(relative: &str, path: &std::path::Path) -> ScriptScan {
    let text = read_text_prefix(path, MAX_SCRIPT_SCAN_BYTES);
    let interpreter = interpreter_for(relative, &text);
    ScriptScan {
        rel: relative.to_string(),
        is_python: extension_of(relative) == "py" || interpreter.as_deref() == Some("python"),
        interpreter,
        local_path: has_local_path_dependency(&text),
        network_calls: has_network_calls(&text),
    }
}

/// Analyze one library skill into per-target levels and explicit degradations.
pub(crate) fn analyze_skill(skill: &LibrarySkill) -> Result<SkillCompat, ToolError> {
    let files = collect_skill_files(&skill.dir)?;
    let mut scripts: Vec<ScriptScan> = Vec::new();
    let mut reference_files: Vec<String> = Vec::new();
    let mut other_assets: Vec<String> = Vec::new();
    for (relative, path) in &files {
        if is_script(relative) {
            scripts.push(scan_script(relative, path));
        } else if is_reference(relative) {
            reference_files.push(relative.clone());
        } else if relative != "SKILL.md" && relative != "LICENSE" {
            other_assets.push(relative.clone());
        }
    }
    scripts.sort_by(|left, right| left.rel.as_bytes().cmp(right.rel.as_bytes()));
    reference_files.sort_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
    other_assets.sort_by(|left, right| left.as_bytes().cmp(right.as_bytes()));

    let mut interpreters: Vec<String> = scripts
        .iter()
        .filter_map(|script| script.interpreter.clone())
        .collect();
    interpreters.sort();
    interpreters.dedup();

    let local_path_deps = scripts.iter().any(|script| script.local_path);
    let network_calls = scripts.iter().any(|script| script.network_calls);
    let name = skill.name.clone();
    let mut degradations: Vec<Degradation> = Vec::new();

    // local_harness: portable interpreters and no machine-specific paths.
    let mut local_partial = false;
    for script in &scripts {
        if script.local_path {
            local_partial = true;
            degradations.push(Degradation {
                skill: name.clone(),
                target_class: TARGET_LOCAL_HARNESS,
                item: script.rel.clone(),
                reason_code: "local_path_dependency",
                detail: "Script contains an absolute local path reference".to_string(),
            });
        }
        if let Some(interpreter) = &script.interpreter {
            if PLATFORM_SHELL_INTERPRETERS.contains(&interpreter.as_str()) {
                local_partial = true;
                degradations.push(Degradation {
                    skill: name.clone(),
                    target_class: TARGET_LOCAL_HARNESS,
                    item: script.rel.clone(),
                    reason_code: "platform_shell_dependency",
                    detail: format!(
                        "Script depends on the platform shell interpreter '{interpreter}'; verify it is available on the target machine"
                    ),
                });
            }
        }
    }
    let local_harness = if local_partial { "partial" } else { "full" };

    // cloud_code_execution: Python-only scripts without local paths or network use.
    let mut cloud_partial = false;
    for script in &scripts {
        if script.local_path {
            cloud_partial = true;
            degradations.push(Degradation {
                skill: name.clone(),
                target_class: TARGET_CLOUD_CODE,
                item: script.rel.clone(),
                reason_code: "local_path_dependency",
                detail: "Script references a local machine path not present in cloud sandboxes"
                    .to_string(),
            });
        }
        if script.network_calls {
            cloud_partial = true;
            degradations.push(Degradation {
                skill: name.clone(),
                target_class: TARGET_CLOUD_CODE,
                item: script.rel.clone(),
                reason_code: "external_network_dependency",
                detail: "Script makes or may make network calls; cloud sandboxes may restrict outbound network access".to_string(),
            });
        }
        if !script.is_python {
            cloud_partial = true;
            degradations.push(Degradation {
                skill: name.clone(),
                target_class: TARGET_CLOUD_CODE,
                item: script.rel.clone(),
                reason_code: "script_runtime_unverified_in_cloud_sandbox",
                detail: "Script runtime is not verified in the cloud code-execution sandbox; Python is the only pre-verified runtime".to_string(),
            });
        }
    }
    let cloud_code_execution = if cloud_partial { "partial" } else { "full" };

    // chat_only: instructions only, scripts and non-markdown assets cannot run or attach.
    let mut chat_partial = false;
    for script in &scripts {
        chat_partial = true;
        degradations.push(Degradation {
            skill: name.clone(),
            target_class: TARGET_CHAT_ONLY,
            item: script.rel.clone(),
            reason_code: "scripts_not_executable",
            detail:
                "Chat-only environment cannot execute skill scripts; instructions only are included"
                    .to_string(),
        });
    }
    for asset in &other_assets {
        chat_partial = true;
        degradations.push(Degradation {
            skill: name.clone(),
            target_class: TARGET_CHAT_ONLY,
            item: asset.clone(),
            reason_code: "asset_not_inlineable",
            detail: "Chat-only environment cannot attach non-markdown assets; only instruction text is included"
                .to_string(),
        });
    }
    let chat_only = if chat_partial { "partial" } else { "full" };

    Ok(SkillCompat {
        name,
        description: skill.description.clone(),
        est_tokens: skill.est_tokens(),
        scripts: scripts.iter().map(|script| script.rel.clone()).collect(),
        reference_files,
        other_assets,
        interpreters,
        local_path_deps,
        network_calls,
        local_harness,
        cloud_code_execution,
        chat_only,
        degradations,
    })
}

/// Degradations for one target class across analyzed skills, in selection order.
pub(crate) fn degradations_for(analyses: &[SkillCompat], target_class: &str) -> Vec<Degradation> {
    let mut out = Vec::new();
    for analysis in analyses {
        for degradation in &analysis.degradations {
            if degradation.target_class == target_class {
                out.push(degradation.clone());
            }
        }
    }
    out
}

fn aggregate_level(levels: &[&str]) -> &'static str {
    if levels.is_empty() {
        return "full";
    }
    if levels.iter().all(|level| *level == "full") {
        "full"
    } else if levels.iter().all(|level| *level == "unsupported") {
        "unsupported"
    } else {
        "partial"
    }
}

/// Build the `compat_report` JSON payload from analyzed skills.
pub(crate) fn report_from_analyses(analyses: &[SkillCompat]) -> Result<Value, ToolError> {
    let mut per_skill: Vec<Value> = Vec::with_capacity(analyses.len());
    let mut degradations: Vec<Value> = Vec::new();
    let mut local_levels: Vec<&str> = Vec::new();
    let mut cloud_levels: Vec<&str> = Vec::new();
    let mut chat_levels: Vec<&str> = Vec::new();
    for analysis in analyses {
        local_levels.push(analysis.local_harness);
        cloud_levels.push(analysis.cloud_code_execution);
        chat_levels.push(analysis.chat_only);
        per_skill.push(json!({
            "name": analysis.name,
            "description": analysis.description,
            "est_tokens": analysis.est_tokens,
            "scripts": analysis.scripts,
            "reference_files": analysis.reference_files,
            "other_assets": analysis.other_assets,
            "capabilities": {
                "has_scripts": !analysis.scripts.is_empty(),
                "has_references": !analysis.reference_files.is_empty(),
                "local_path_deps": analysis.local_path_deps,
                "network_calls": analysis.network_calls,
                "interpreters": analysis.interpreters,
                "scripts": analysis.scripts,
            },
            "targets": {
                "local_harness": analysis.local_harness,
                "cloud_code_execution": analysis.cloud_code_execution,
                "chat_only": analysis.chat_only,
            },
        }));
        for degradation in &analysis.degradations {
            degradations.push(degradation.to_json());
        }
    }
    Ok(json!({
        "skills": analyses.iter().map(|analysis| analysis.name.clone()).collect::<Vec<_>>(),
        "per_skill": per_skill,
        "target_classes": {
            "local_harness": aggregate_level(&local_levels),
            "cloud_code_execution": aggregate_level(&cloud_levels),
            "chat_only": aggregate_level(&chat_levels),
        },
        "degradations": degradations,
        "note": COMPAT_NOTE,
        "est_tokens_basis": EST_TOKENS_BASIS,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_path_and_network_heuristics_are_structural() {
        assert!(has_local_path_dependency(&format!(
            "p = '{}:\\\\data\\\\x.csv'",
            "D"
        )));
        // Assemble the home path at runtime so no local-path literal lives in source.
        let home_path = format!("open('/{}{}/someone/x')", "ho", "me");
        assert!(has_local_path_dependency(&home_path));
        assert!(!has_local_path_dependency("url = 'https://example.org/x'"));
        assert!(!has_local_path_dependency(
            "print('relative/path/file.csv')"
        ));
        assert!(has_network_calls("import urllib.request\n"));
        assert!(has_network_calls("curl https://example.org"));
        assert!(!has_network_calls("print('offline')"));
    }

    #[test]
    fn interpreter_detection_covers_extensions_and_shebangs() {
        assert_eq!(
            interpreter_for("scripts/a.py", "").as_deref(),
            Some("python")
        );
        assert_eq!(
            interpreter_for("scripts/a.ps1", "").as_deref(),
            Some("powershell")
        );
        assert_eq!(
            interpreter_for("scripts/run", "#!/usr/bin/env node\n").as_deref(),
            Some("node")
        );
        assert_eq!(
            interpreter_for("scripts/a.sh", "#!/bin/bash\n").as_deref(),
            Some("bash")
        );
        assert_eq!(
            interpreter_for("scripts/a.sh", "#!/bin/sh\n").as_deref(),
            Some("sh")
        );
    }
}
