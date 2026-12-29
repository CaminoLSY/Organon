//! Git publishing for marketplace trees.
//!
//! Safety model: the repository must live inside `allowed_roots`, be a clean
//! Git work tree (unless `allow_dirty: true`), only the exact marketplace
//! paths written by this call are staged, commits are local unless `push` is
//! explicitly `true`, and every Git subprocess runs with
//! `GIT_TERMINAL_PROMPT=0` and a null stdin so it can never block on a
//! credential prompt.

use super::compat::{analyze_skill, degradations_for, Degradation, SkillCompat, TARGET_CLOUD_CODE};
use super::exporters::{
    build_marketplace_bundle, load_skill_payloads, parse_plugin_options, select_skills,
    CLAUDE_PLUGINS_URL, CLAUDE_PLUGIN_USAGE_URL, OPENAI_MARKETPLACE_SCHEMA_URL,
    OPENAI_MARKETPLACE_URL,
};
use crate::hub_types::{atomic_write_bytes, HubContext};
use crate::ToolError;
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

struct GitOutput {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_git<S: AsRef<OsStr>>(repo: &Path, args: &[S]) -> Result<GitOutput, ToolError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                ToolError::new("git_unavailable", "git executable was not found on PATH")
            } else {
                ToolError::io(format!("cannot run git: {err}"))
            }
        })?;
    Ok(GitOutput {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

fn sanitize_git_message(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let mut cleaned: Vec<String> = Vec::new();
    for token in line.split_whitespace() {
        let bytes = token.as_bytes();
        let looks_like_path = token.starts_with('/')
            || token.starts_with('\\')
            || token.contains("\\\\")
            || token.contains(":/")
            || token.contains(":\\")
            || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':');
        if looks_like_path {
            cleaned.push("[path]".to_string());
        } else {
            cleaned.push(token.to_string());
        }
    }
    let joined = cleaned.join(" ");
    if joined.is_empty() {
        return "git command failed".to_string();
    }
    joined.chars().take(200).collect()
}

fn commit_failure_message(stderr: &str) -> String {
    let lower = stderr.to_lowercase();
    if lower.contains("author identity unknown")
        || lower.contains("please tell me who you are")
        || lower.contains("unable to auto-detect email")
        || lower.contains("empty ident name")
    {
        return "git commit failed: author identity is not configured (set git user.name and user.email)"
            .to_string();
    }
    format!("git commit failed: {}", sanitize_git_message(stderr))
}

fn parse_subdir(raw: &str) -> Result<String, ToolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains('\\')
        || trimmed.contains(':')
    {
        return Err(ToolError::invalid(
            "subdir must be a relative POSIX path inside the repository",
        ));
    }
    let mut parts: Vec<String> = Vec::new();
    for component in Path::new(trimmed).components() {
        match component {
            Component::Normal(part) => {
                let text = part.to_string_lossy().into_owned();
                if text.is_empty() || text == "." || text == ".." {
                    return Err(ToolError::invalid(
                        "subdir must not contain traversal components",
                    ));
                }
                parts.push(text);
            }
            Component::CurDir => {}
            _ => {
                return Err(ToolError::invalid(
                    "subdir must be a relative path inside the repository",
                ))
            }
        }
    }
    Ok(parts.join("/"))
}

fn join_relative(base: &Path, relative: &str) -> PathBuf {
    let mut path = base.to_path_buf();
    for segment in relative.split('/') {
        path.push(segment);
    }
    path
}

fn head_sha(repo: &Path) -> String {
    match run_git(repo, &["rev-parse", "HEAD"]) {
        Ok(output) if output.code == 0 => output.stdout.trim().to_string(),
        _ => String::new(),
    }
}

fn publish_instructions(
    marketplace_format: &str,
    manifest_rel: &str,
    subdir: &str,
    pushed: bool,
) -> String {
    let openai_path = if subdir.is_empty() {
        "leave Path empty (the marketplace manifest is at the repository root)".to_string()
    } else {
        format!("Path: {subdir} (the folder containing {manifest_rel})")
    };
    let claude_subdir = if subdir.is_empty() {
        "use the repository root".to_string()
    } else {
        format!("enter the subdirectory '{subdir}'")
    };
    let format_note = if marketplace_format == "claude" {
        "The .claude-plugin/marketplace.json manifest is accepted by Claude plugin marketplaces and by OpenAI workspace GitHub marketplace import."
    } else {
        "The .agents/plugins/marketplace.json manifest uses the native OpenAI Codex layout; the claude marketplace format emits the cross-vendor .claude-plugin layout."
    };
    let push_note = if pushed {
        "The latest commit was pushed to the configured remote."
    } else {
        "Only a local commit or export was made; run git push yourself or re-call with push=true to publish."
    };
    format!(
        "Claude: open {CLAUDE_PLUGINS_URL} (see {CLAUDE_PLUGIN_USAGE_URL}), choose Add marketplace -> Add from Git repository, and enter the repository URL of this repo; if the marketplace files live in a subdirectory, {claude_subdir}. OpenAI ChatGPT workspace (Business/Enterprise workspace admins only): open Admin Console -> Plugins -> Add -> Import marketplace (see {OPENAI_MARKETPLACE_URL} and {OPENAI_MARKETPLACE_SCHEMA_URL}), enter the repository URL and {openai_path}; initial import can take up to an hour, later syncs run daily or via Sync now, and syncing does not grant app authorization. {push_note} {format_note}"
    )
}

/// Write a marketplace tree into `repo_dir`, optionally commit only those paths and optionally push.
pub(crate) fn publish_git(ctx: &HubContext, req: &Value) -> Result<Value, ToolError> {
    let object = req
        .as_object()
        .ok_or_else(|| ToolError::invalid("request body must be a JSON object"))?;
    let repo_raw = object
        .get("repo_dir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ToolError::invalid("missing required field: repo_dir"))?;
    let candidate = Path::new(repo_raw);
    let candidate = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        ctx.workspace_dir.join(candidate)
    };
    let repo = ctx.ensure_allowed(&candidate)?;
    if !repo.is_dir() {
        return Err(ToolError::invalid("repo_dir must be an existing directory"));
    }
    let subdir = match object.get("subdir") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(raw)) => parse_subdir(raw)?,
        Some(_) => return Err(ToolError::invalid("subdir must be a string")),
    };
    let commit = object
        .get("commit")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let push = object.get("push").and_then(Value::as_bool).unwrap_or(false);
    let allow_dirty = object
        .get("allow_dirty")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let allow_partial = object
        .get("allow_partial")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let commit_message = match object.get("commit_message") {
        None | Some(Value::Null) => "Update skill marketplace via Organon".to_string(),
        Some(Value::String(raw)) if !raw.trim().is_empty() => raw.trim().to_string(),
        Some(_) => {
            return Err(ToolError::invalid(
                "commit_message must be a non-empty string",
            ))
        }
    };
    let format_value = match object.get("format") {
        None | Some(Value::Null) => object
            .get("marketplace_format")
            .cloned()
            .unwrap_or(Value::Null),
        Some(value) => value.clone(),
    };
    let marketplace_format = match &format_value {
        Value::Null => "claude",
        Value::String(raw) => match raw.trim() {
            "claude" => "claude",
            "codex" => "codex",
            other => {
                return Err(ToolError::invalid(format!(
                    "format must be claude or codex (got '{other}')"
                )))
            }
        },
        _ => {
            return Err(ToolError::invalid(
                "format must be a string (claude or codex)",
            ))
        }
    };

    let (_, selected) = select_skills(ctx, req)?;
    let (payloads, mut warnings) = load_skill_payloads(&selected)?;
    let plugin = parse_plugin_options(req, payloads.len())?;
    let analyses: Vec<SkillCompat> = selected
        .iter()
        .map(analyze_skill)
        .collect::<Result<_, _>>()?;
    let cloud_degradations = degradations_for(&analyses, TARGET_CLOUD_CODE);
    let mut tree_request = object.clone();
    tree_request.insert("marketplace_format".to_string(), json!(marketplace_format));
    let bundle = build_marketplace_bundle(
        ctx,
        &Value::Object(tree_request),
        &plugin,
        &payloads,
        &cloud_degradations,
        &mut warnings,
    )?;
    let instructions =
        publish_instructions(marketplace_format, bundle.manifest_rel, &subdir, false);
    if !bundle.blocking.is_empty() && !allow_partial {
        let summary = json!({
            "skill_count": payloads.len(),
            "degradation_count": bundle.degradations.len(),
        });
        return Ok(json!({
            "needs_confirmation": true,
            "format": "marketplace",
            "degradations": bundle.degradations.iter().map(Degradation::to_json).collect::<Vec<_>>(),
            "summary": summary,
            "preview": summary,
            "import_instructions": instructions,
        }));
    }

    let not_a_repo = || {
        ToolError::invalid("repo_dir is not a Git work tree root (it is not a repository or is a subdirectory of another repository)")
    };
    let inside = run_git(&repo, &["rev-parse", "--is-inside-work-tree"])?;
    if inside.code != 0 || inside.stdout.trim() != "true" {
        return Err(not_a_repo());
    }
    // Require `repo_dir` to be the top-level of its own work tree: Git searches
    // parent directories, and a stray ancestor repository (for example a `git
    // init` in a user home directory) must never be staged or committed into.
    let toplevel = run_git(&repo, &["rev-parse", "--show-toplevel"])?;
    if toplevel.code != 0 {
        return Err(not_a_repo());
    }
    let toplevel_path = PathBuf::from(toplevel.stdout.trim());
    match fs::canonicalize(&toplevel_path) {
        Ok(canonical_toplevel) if canonical_toplevel == repo => {}
        _ => return Err(not_a_repo()),
    }
    let status = run_git(&repo, &["status", "--porcelain"])?;
    if status.code != 0 {
        return Err(ToolError::new(
            "git_unavailable",
            format!(
                "git status failed: {}",
                sanitize_git_message(&status.stderr)
            ),
        ));
    }
    if !status.stdout.trim().is_empty() && !allow_dirty {
        return Err(ToolError::invalid(
            "Repository has uncommitted changes; commit/stash them or pass allow_dirty=true",
        ));
    }

    let target_root = if subdir.is_empty() {
        repo.clone()
    } else {
        join_relative(&repo, &subdir)
    };
    for (relative, data) in &bundle.entries {
        let destination = join_relative(&target_root, relative);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                ToolError::io(format!("cannot create marketplace directory: {err}"))
            })?;
        }
        atomic_write_bytes(&destination, data)?;
    }
    let written: Vec<String> = bundle
        .entries
        .iter()
        .map(|(relative, _)| {
            if subdir.is_empty() {
                relative.clone()
            } else {
                format!("{subdir}/{relative}")
            }
        })
        .collect();

    let mut committed = false;
    let mut pushed = false;
    let mut status_label = "exported_only";
    let mut commit_sha = String::new();
    if commit {
        let mut add_args: Vec<String> = vec!["add".to_string(), "--".to_string()];
        add_args.extend(written.iter().cloned());
        let add = run_git(&repo, &add_args)?;
        if add.code != 0 {
            return Err(ToolError::new(
                "git_add_failed",
                format!("git add failed: {}", sanitize_git_message(&add.stderr)),
            ));
        }
        let diff = run_git(&repo, &["diff", "--cached", "--quiet"])?;
        match diff.code {
            0 => {
                status_label = "nothing_to_commit";
                commit_sha = head_sha(&repo);
            }
            1 => {
                let commit_result = run_git(&repo, &["commit", "-m", commit_message.as_str()])?;
                if commit_result.code != 0 {
                    return Err(ToolError::new(
                        "git_commit_failed",
                        commit_failure_message(&commit_result.stderr),
                    ));
                }
                committed = true;
                status_label = "committed";
                commit_sha = head_sha(&repo);
                if push {
                    let push_result = run_git(&repo, &["push"])?;
                    if push_result.code == 0 {
                        pushed = true;
                        status_label = "pushed";
                    } else {
                        let sha_label = if commit_sha.is_empty() {
                            "(unknown)".to_string()
                        } else {
                            commit_sha.clone()
                        };
                        return Err(ToolError::new(
                            "git_push_failed",
                            format!(
                                "commit {sha_label} created locally but git push failed: {}",
                                sanitize_git_message(&push_result.stderr)
                            ),
                        ));
                    }
                }
            }
            _ => {
                return Err(ToolError::new(
                    "git_commit_failed",
                    format!(
                        "git diff --cached failed: {}",
                        sanitize_git_message(&diff.stderr)
                    ),
                ))
            }
        }
    }
    let instructions =
        publish_instructions(marketplace_format, bundle.manifest_rel, &subdir, pushed);
    let repo_label = repo
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(json!({
        "needs_confirmation": false,
        "repo_dir_label": repo_label,
        "written": written,
        "committed": committed,
        "commit_sha": commit_sha,
        "pushed": pushed,
        "status": status_label,
        "marketplace_manifest_rel": bundle.manifest_rel,
        "warnings": bundle.warnings,
        "compatibility_notes": bundle.compatibility_notes,
        "degradations": bundle.degradations.iter().map(Degradation::to_json).collect::<Vec<_>>(),
        "import_instructions": instructions,
    }))
}
