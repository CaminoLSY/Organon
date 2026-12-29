//! Exporters: deterministic skill ZIP, Claude/Codex plugin ZIP, cross-vendor
//! marketplace directory and Markdown instruction bundle.
//!
//! Export targets are validated against `HubContext::allowed_roots`, writes are
//! atomic, and partial/degraded bundles require `allow_partial: true` before
//! anything is written to disk.

use super::compat::{
    degradations_for, Degradation, SkillCompat, TARGET_CHAT_ONLY, TARGET_CLOUD_CODE,
};
use super::zip_store;
use super::{
    body_text, find_skill, is_kebab_case, library_skills, resolve_skill_names, LibrarySkill,
};
use crate::hub_types::{atomic_write_bytes, canonicalize_lenient, nanos_nonce, HubContext};
use crate::receipt::sha256_hex;
use crate::ToolError;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const CLAUDE_PLUGINS_URL: &str = "https://claude.ai/plugins";
pub const CLAUDE_CAPABILITIES_URL: &str = "https://claude.ai/settings/capabilities";
pub const CHATGPT_PLUGINS_URL: &str = "https://chatgpt.com/plugins";
pub const CLAUDE_PLUGIN_DOCS_URL: &str = "https://claude.com/docs/plugins/build";
pub const CLAUDE_SKILLS_DOCS_URL: &str =
    "https://support.claude.com/en/articles/12512180-use-skills-in-claude";
pub const CLAUDE_PLUGIN_USAGE_URL: &str =
    "https://support.claude.com/en/articles/13837440-use-plugins-in-claude";
pub const OPENAI_SKILLS_URL: &str =
    "https://help.openai.com/en/articles/20001066-skills-in-chatgpt";
pub const OPENAI_MARKETPLACE_URL: &str =
    "https://help.openai.com/en/articles/20001504-importing-and-syncing-plugin-marketplaces-from-github";
pub const OPENAI_MARKETPLACE_SCHEMA_URL: &str =
    "https://learn.chatgpt.com/docs/enterprise/plugin-management";

pub(crate) const DEFAULT_PLUGIN_NAME: &str = "organon-skill-bundle";
pub(crate) const DEFAULT_MARKDOWN_BUDGET: usize = 65_536;
pub(crate) const MAX_MARKDOWN_BUDGET: usize = 1_048_576;
const MARKDOWN_INSTRUCTIONS: &str = "Paste the exported Markdown into project or custom instructions of the target AI app (chat-only instructions; scripts listed in degradations are not executed).";
const MCP_CHAT_WARNING: &str = "Local command MCP servers in .mcp.json run only in Claude Code and Cowork desktop, not in claude.ai chat";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportFormat {
    SkillZip,
    PluginZip,
    Marketplace,
    Markdown,
}

impl ExportFormat {
    fn parse(raw: &str) -> Result<Self, ToolError> {
        match raw {
            "skill_zip" => Ok(Self::SkillZip),
            "plugin_zip" => Ok(Self::PluginZip),
            "marketplace" => Ok(Self::Marketplace),
            "markdown" => Ok(Self::Markdown),
            other => Err(ToolError::invalid(format!(
                "format must be one of skill_zip, plugin_zip, marketplace, markdown (got '{other}')"
            ))),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::SkillZip => "skill_zip",
            Self::PluginZip => "plugin_zip",
            Self::Marketplace => "marketplace",
            Self::Markdown => "markdown",
        }
    }
}

/// Validated bytes of one skill ready to pack.
#[derive(Debug, Clone)]
pub(crate) struct SkillPayload {
    /// Archive folder name: frontmatter `name` when valid kebab-case, else directory name.
    pub folder: String,
    /// Sorted `(relative_posix_path, bytes)` for every packaged file (including LICENSE).
    pub files: Vec<(String, Vec<u8>)>,
    pub description: String,
}

#[derive(Debug, Clone)]
pub(crate) struct PluginOptions {
    pub plugin_name: String,
    pub display_name: String,
    pub version: String,
    pub description: String,
}

pub(crate) struct BuiltMarketplace {
    pub entries: Vec<(String, Vec<u8>)>,
    pub manifest_rel: &'static str,
    pub warnings: Vec<String>,
    pub degradations: Vec<Degradation>,
    pub blocking: Vec<Degradation>,
    pub compatibility_notes: Vec<String>,
    pub marketplace_format: &'static str,
}

fn validate_kebab_field(field: &str, raw: &str) -> Result<String, ToolError> {
    let trimmed = raw.trim();
    if !is_kebab_case(trimmed) {
        return Err(ToolError::invalid(format!(
            "{field} must be kebab-case ([a-z0-9-]+)"
        )));
    }
    Ok(trimmed.to_string())
}

fn is_basic_semver(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

fn humanize_plugin_name(name: &str) -> String {
    name.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn default_description(skill_count: usize) -> String {
    format!(
        "Bundle of {skill_count} skill{} exported by Organon",
        if skill_count == 1 { "" } else { "s" }
    )
}

pub(crate) fn parse_plugin_options(
    req: &Value,
    skill_count: usize,
) -> Result<PluginOptions, ToolError> {
    let plugin_name = match req.get("plugin_name") {
        None | Some(Value::Null) => DEFAULT_PLUGIN_NAME.to_string(),
        Some(Value::String(raw)) => validate_kebab_field("plugin_name", raw)?,
        Some(_) => return Err(ToolError::invalid("plugin_name must be a string")),
    };
    let display_name = match req.get("display_name") {
        None | Some(Value::Null) => humanize_plugin_name(&plugin_name),
        Some(Value::String(raw)) if !raw.trim().is_empty() => raw.trim().to_string(),
        Some(_) => {
            return Err(ToolError::invalid(
                "display_name must be a non-empty string",
            ))
        }
    };
    let version = match req.get("version") {
        None | Some(Value::Null) => "0.1.0".to_string(),
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if !is_basic_semver(trimmed) {
                return Err(ToolError::invalid("version must use X.Y.Z numeric form"));
            }
            trimmed.to_string()
        }
        Some(_) => return Err(ToolError::invalid("version must be a string")),
    };
    let description = match req.get("description") {
        None | Some(Value::Null) => default_description(skill_count),
        Some(Value::String(raw)) if !raw.trim().is_empty() => raw.trim().to_string(),
        Some(_) => return Err(ToolError::invalid("description must be a non-empty string")),
    };
    Ok(PluginOptions {
        plugin_name,
        display_name,
        version,
        description,
    })
}

pub(crate) fn parse_marketplace_format(req: &Value) -> Result<&'static str, ToolError> {
    match req.get("marketplace_format") {
        None | Some(Value::Null) => Ok("claude"),
        Some(Value::String(raw)) => match raw.trim() {
            "claude" => Ok("claude"),
            "codex" => Ok("codex"),
            other => Err(ToolError::invalid(format!(
                "marketplace_format must be claude or codex (got '{other}')"
            ))),
        },
        Some(_) => Err(ToolError::invalid("marketplace_format must be a string")),
    }
}

fn parse_marketplace_identity(
    req: &Value,
    plugin: &PluginOptions,
) -> Result<(String, String), ToolError> {
    let name = match req.get("marketplace_name") {
        None | Some(Value::Null) => plugin.plugin_name.clone(),
        Some(Value::String(raw)) => validate_kebab_field("marketplace_name", raw)?,
        Some(_) => return Err(ToolError::invalid("marketplace_name must be a string")),
    };
    let display = match req.get("marketplace_display_name") {
        None | Some(Value::Null) => {
            if name == plugin.plugin_name {
                plugin.display_name.clone()
            } else {
                humanize_plugin_name(&name)
            }
        }
        Some(Value::String(raw)) if !raw.trim().is_empty() => raw.trim().to_string(),
        Some(_) => {
            return Err(ToolError::invalid(
                "marketplace_display_name must be a non-empty string",
            ))
        }
    };
    Ok((name, display))
}

pub(crate) fn select_mcp_servers(req: &Value) -> Result<Option<Map<String, Value>>, ToolError> {
    match req.get("mcp_servers") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(map)) => {
            let disabled = req.get("include_mcp").and_then(Value::as_bool) == Some(false);
            if map.is_empty() || disabled {
                Ok(None)
            } else {
                Ok(Some(map.clone()))
            }
        }
        Some(_) => Err(ToolError::invalid(
            "mcp_servers must be a JSON object keyed by server name",
        )),
    }
}

fn has_local_command_mcp(servers: &Map<String, Value>) -> bool {
    servers.values().any(|entry| {
        let Some(object) = entry.as_object() else {
            return false;
        };
        if object.get("command").is_some_and(|value| !value.is_null()) {
            return true;
        }
        object
            .get("type")
            .and_then(Value::as_str)
            .map(|kind| kind.eq_ignore_ascii_case("stdio"))
            .unwrap_or(false)
    })
}

pub(crate) fn pretty_json_bytes(value: &Value) -> Result<Vec<u8>, ToolError> {
    let mut bytes = serde_json::to_vec_pretty(value)
        .map_err(|err| ToolError::io(format!("cannot serialize JSON: {err}")))?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(crate) fn find_license_bytes(ctx: &HubContext, payloads: &[SkillPayload]) -> Option<Vec<u8>> {
    for payload in payloads {
        if let Some((_, data)) = payload
            .files
            .iter()
            .find(|(relative, _)| relative == "LICENSE")
        {
            if !data.is_empty() {
                return Some(data.clone());
            }
        }
    }
    let mut candidates = vec![
        ctx.workspace_dir.join("LICENSE"),
        ctx.library_dir.join("LICENSE"),
    ];
    if let Some(parent) = ctx.library_dir.parent() {
        candidates.push(parent.join("LICENSE"));
    }
    for candidate in candidates {
        let Ok(metadata) = fs::symlink_metadata(&candidate) else {
            continue;
        };
        if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
            continue;
        }
        if let Ok(data) = fs::read(&candidate) {
            if !data.is_empty() {
                return Some(data);
            }
        }
    }
    None
}

/// Load the requested skill names (array or collection) from the library.
pub(crate) fn select_skills(
    ctx: &HubContext,
    req: &Value,
) -> Result<(Vec<String>, Vec<LibrarySkill>), ToolError> {
    let requested = resolve_skill_names(ctx, req)?;
    let library = library_skills(ctx)?;
    let mut canonical_names: Vec<String> = Vec::new();
    let mut selected: Vec<LibrarySkill> = Vec::new();
    for name in &requested {
        let skill = find_skill(&library, name)
            .ok_or_else(|| ToolError::not_found(format!("skill not found in library: {name}")))?;
        if !selected
            .iter()
            .any(|existing| existing.dir_name == skill.dir_name)
        {
            canonical_names.push(skill.name.clone());
            selected.push(skill.clone());
        }
    }
    Ok((canonical_names, selected))
}

/// Read every packaged file of the selected skills and normalize archive folder names.
pub(crate) fn load_skill_payloads(
    skills: &[LibrarySkill],
) -> Result<(Vec<SkillPayload>, Vec<String>), ToolError> {
    let mut payloads: Vec<SkillPayload> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for skill in skills {
        if !is_kebab_case(&skill.name) {
            return Err(ToolError::invalid(format!(
                "skill '{}' does not have a valid kebab-case name for export",
                skill.dir_name
            )));
        }
        if skill.name != skill.dir_name {
            warnings.push(format!(
                "Folder name normalized to frontmatter skill name '{}' (directory '{}')",
                skill.name, skill.dir_name
            ));
        }
        if payloads.iter().any(|payload| payload.folder == skill.name) {
            return Err(ToolError::invalid(format!(
                "duplicate skill name in export selection: {}",
                skill.name
            )));
        }
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        for (relative, path) in super::collect_skill_files(&skill.dir)? {
            let data = fs::read(&path).map_err(|err| {
                ToolError::io(format!("cannot read skill file '{relative}': {err}"))
            })?;
            files.push((relative, data));
        }
        payloads.push(SkillPayload {
            folder: skill.name.clone(),
            files,
            description: skill.description.clone(),
        });
    }
    Ok((payloads, warnings))
}

fn build_plugin_readme(
    plugin: &PluginOptions,
    payloads: &[SkillPayload],
    has_license: bool,
) -> String {
    let mut out = String::new();
    out.push_str(&format!("# {}\n\n", plugin.display_name));
    out.push_str(&format!("{}\n\n", plugin.description));
    out.push_str("## Included skills\n\n");
    for payload in payloads {
        let description = payload.description.trim();
        let description = if description.is_empty() {
            "No description provided."
        } else {
            description
        };
        out.push_str(&format!("- `{}`: {}\n", payload.folder, description));
    }
    out.push_str("\n## Usage\n\n");
    out.push_str("Install this plugin through your AI app's plugin directory or upload the bundle archive, then reference a bundled skill by name in your conversation. Each skill folder contains a SKILL.md with instructions plus any bundled references, scripts or assets. Skills are instructions for the model; scripts run only where the host app supports code execution.\n\n");
    out.push_str("## License\n\n");
    if has_license {
        out.push_str("This bundle includes a LICENSE file at the plugin root. Review it before redistribution.\n");
    } else {
        out.push_str(
            "No LICENSE file was bundled with this export. Add one before redistribution.\n",
        );
    }
    out
}

fn build_marketplace_readme(
    marketplace_display: &str,
    plugin: &PluginOptions,
    payloads: &[SkillPayload],
    format_label: &str,
    manifest_rel: &str,
) -> String {
    let skills_line = payloads
        .iter()
        .map(|payload| format!("`{}`", payload.folder))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "# {marketplace_display} marketplace\n\nThis repository is a plugin marketplace generated by Organon using the {format_label} manifest `{manifest_rel}`. It bundles one plugin, `{plugin_name}` (version {version}), containing these skills: {skills_line}.\n\n## Install\n\n- Claude: open the plugins directory, choose Add marketplace and add this Git repository, then install and enable the `{plugin_name}` plugin.\n- ChatGPT workspaces: a workspace admin can import this Git repository as a plugin marketplace from the admin console (Admin Console -> Plugins -> Add -> Import marketplace).\n\n## Contents\n\n- `plugins/{plugin_name}`: plugin bundle with skills, `README.md` and its manifest.\n- `{manifest_rel}`: marketplace manifest listing the plugin above.\n\nThe bundled skills are instruction packages. Scripts inside them run only in hosts that support code execution; review each skill's LICENSE and scripts before installing.\n",
        marketplace_display = marketplace_display,
        format_label = format_label,
        manifest_rel = manifest_rel,
        plugin_name = plugin.plugin_name,
        version = plugin.version,
        skills_line = skills_line,
    )
}

fn short_description(description: &str) -> String {
    if description.chars().count() <= 120 {
        return description.to_string();
    }
    let mut short: String = description.chars().take(117).collect();
    short.push_str("...");
    short
}

fn build_plugin_tree(
    plugin: &PluginOptions,
    payloads: &[SkillPayload],
    codex: bool,
    mcp_servers: Option<&Map<String, Value>>,
    license_bytes: Option<&[u8]>,
) -> Result<(BTreeMap<String, Vec<u8>>, bool), ToolError> {
    let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let has_license = license_bytes.is_some_and(|bytes| !bytes.is_empty());
    let manifest_key = if codex {
        ".codex-plugin/plugin.json"
    } else {
        ".claude-plugin/plugin.json"
    };
    let manifest = if codex {
        json!({
            "name": plugin.plugin_name,
            "version": plugin.version,
            "description": plugin.description,
            "interface": {
                "displayName": plugin.display_name,
                "shortDescription": short_description(&plugin.description),
            },
        })
    } else {
        let mut map = Map::new();
        map.insert("name".to_string(), json!(plugin.plugin_name));
        map.insert("displayName".to_string(), json!(plugin.display_name));
        map.insert("version".to_string(), json!(plugin.version));
        map.insert("description".to_string(), json!(plugin.description));
        if has_license {
            map.insert("license".to_string(), json!("MIT"));
        }
        Value::Object(map)
    };
    entries.insert(manifest_key.to_string(), pretty_json_bytes(&manifest)?);
    entries.insert(
        "README.md".to_string(),
        build_plugin_readme(plugin, payloads, has_license).into_bytes(),
    );
    if let Some(bytes) = license_bytes {
        if !bytes.is_empty() {
            entries.insert("LICENSE".to_string(), bytes.to_vec());
        }
    }
    for payload in payloads {
        for (relative, data) in &payload.files {
            entries.insert(
                format!("skills/{}/{}", payload.folder, relative),
                data.clone(),
            );
        }
    }
    let mut local_mcp = false;
    if let Some(servers) = mcp_servers {
        if !servers.is_empty() {
            local_mcp = has_local_command_mcp(servers);
            let document = json!({ "mcpServers": Value::Object(servers.clone()) });
            entries.insert(".mcp.json".to_string(), pretty_json_bytes(&document)?);
        }
    }
    Ok((entries, local_mcp))
}

fn local_mcp_degradation(owner: &str) -> Degradation {
    Degradation {
        skill: owner.to_string(),
        target_class: TARGET_CLOUD_CODE,
        item: ".mcp.json".to_string(),
        reason_code: "local_mcp_not_in_chat",
        detail: "Local command MCP servers run only in Claude Code and Cowork desktop, not in claude.ai chat"
            .to_string(),
    }
}

/// Build the complete in-memory marketplace tree (entries sorted by relative POSIX path).
pub(crate) fn build_marketplace_bundle(
    ctx: &HubContext,
    req: &Value,
    plugin: &PluginOptions,
    payloads: &[SkillPayload],
    cloud_degradations: &[Degradation],
    warnings: &mut Vec<String>,
) -> Result<BuiltMarketplace, ToolError> {
    let marketplace_format = parse_marketplace_format(req)?;
    let codex = marketplace_format == "codex";
    let (marketplace_name, marketplace_display) = parse_marketplace_identity(req, plugin)?;
    let mcp = select_mcp_servers(req)?;
    let license = find_license_bytes(ctx, payloads);
    let (plugin_tree, local_mcp) =
        build_plugin_tree(plugin, payloads, codex, mcp.as_ref(), license.as_deref())?;
    let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (key, value) in plugin_tree {
        entries.insert(format!("plugins/{}/{}", plugin.plugin_name, key), value);
    }
    let manifest_rel = if codex {
        ".agents/plugins/marketplace.json"
    } else {
        ".claude-plugin/marketplace.json"
    };
    let manifest = if codex {
        json!({
            "name": marketplace_name,
            "interface": {"displayName": marketplace_display},
            "plugins": [{
                "name": plugin.plugin_name,
                "source": {"source": "local", "path": format!("./plugins/{}", plugin.plugin_name)},
            }],
        })
    } else {
        json!({
            "name": marketplace_name,
            "plugins": [{
                "name": plugin.plugin_name,
                "source": format!("./plugins/{}", plugin.plugin_name),
            }],
        })
    };
    entries.insert(manifest_rel.to_string(), pretty_json_bytes(&manifest)?);
    entries.insert(
        "README.md".to_string(),
        build_marketplace_readme(
            &marketplace_display,
            plugin,
            payloads,
            marketplace_format,
            manifest_rel,
        )
        .into_bytes(),
    );
    if let Some(bytes) = &license {
        if !bytes.is_empty() {
            entries.insert("LICENSE".to_string(), bytes.clone());
        }
    }
    let marker = json!({
        "schema": "organon.marketplace.v1",
        "format": "marketplace",
        "marketplace_format": marketplace_format,
        "plugin_name": plugin.plugin_name,
        "skills": payloads.iter().map(|payload| payload.folder.clone()).collect::<Vec<_>>(),
    });
    entries.insert(
        "ORGANON_MARKETPLACE.json".to_string(),
        pretty_json_bytes(&marker)?,
    );
    let mut degradations = cloud_degradations.to_vec();
    if local_mcp {
        degradations.push(local_mcp_degradation(&plugin.plugin_name));
        warnings.push(MCP_CHAT_WARNING.to_string());
    }
    let blocking: Vec<Degradation> = degradations
        .iter()
        .filter(|degradation| degradation.reason_code == "local_path_dependency")
        .cloned()
        .collect();
    let compatibility_notes: Vec<String> = if codex {
        vec![
            "Native Codex marketplaces use .agents/plugins/marketplace.json and .codex-plugin/plugin.json with source.path relative to the marketplace root; this bundle is skills-only and omits the optional apps/.app.json declaration.".to_string(),
            "The claude marketplace_format emits the cross-vendor .claude-plugin layout that both Claude and OpenAI workspace GitHub import accept.".to_string(),
            "Scripts in bundled skills run locally when the plugin is installed in a local host; in cloud or chat hosts, script execution depends on the platform code-execution sandbox (see degradations).".to_string(),
        ]
    } else {
        vec![
            "The .claude-plugin/marketplace.json manifest is accepted by Claude plugin marketplaces and by OpenAI workspace GitHub marketplace import, which also reads .claude-plugin/plugin.json.".to_string(),
            "Only plugin.json lives inside .claude-plugin/; README.md and LICENSE sit at the plugin root and no top-level bin/ directory is emitted.".to_string(),
            "Scripts in bundled skills run locally when the plugin is installed in Claude Code; in cloud or chat hosts, script execution depends on the platform code-execution sandbox (see degradations).".to_string(),
        ]
    };
    Ok(BuiltMarketplace {
        entries: entries.into_iter().collect(),
        manifest_rel,
        warnings: warnings.clone(),
        degradations,
        blocking,
        compatibility_notes,
        marketplace_format,
    })
}

fn default_export_id(format: &str, canonical_names: &[String], req: &Value) -> String {
    let input = json!({
        "format": format,
        "skills": canonical_names,
        "plugin_name": req.get("plugin_name").cloned().unwrap_or(Value::Null),
        "marketplace_format": req.get("marketplace_format").cloned().unwrap_or(Value::Null),
        "bundle_name": req.get("bundle_name").cloned().unwrap_or(Value::Null),
        "version": req.get("version").cloned().unwrap_or(Value::Null),
        "budget_bytes": req.get("budget_bytes").cloned().unwrap_or(Value::Null),
    });
    let digest = crate::receipt::canonical_sha256(&input);
    format!("{}-{}", format.replace('_', "-"), &digest[..12])
}

fn resolve_out_dir(ctx: &HubContext, req: &Value, default_id: &str) -> Result<PathBuf, ToolError> {
    let dir = match req.get("out_dir") {
        None | Some(Value::Null) => {
            let candidate = ctx
                .workspace_dir
                .join(".organon")
                .join("exports")
                .join(default_id);
            canonicalize_lenient(&candidate)?
        }
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(ToolError::invalid("out_dir must not be empty"));
            }
            let path = Path::new(trimmed);
            let candidate = if path.is_absolute() {
                path.to_path_buf()
            } else {
                ctx.workspace_dir.join(path)
            };
            ctx.ensure_allowed(&candidate)?
        }
        Some(_) => return Err(ToolError::invalid("out_dir must be a string path")),
    };
    if dir.exists() && !dir.is_dir() {
        return Err(ToolError::invalid("out_dir exists and is not a directory"));
    }
    Ok(dir)
}

/// Render a canonical path for JSON output without the Windows verbatim prefix.
fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else if let Some(rest) = text.strip_prefix("\\\\?\\") {
        rest.to_string()
    } else {
        text.into_owned()
    }
}

fn zip_file_record(name: &str, path: &Path, artifact: &zip_store::ZipArtifact) -> Value {
    json!({
        "name": name,
        "path": display_path(path),
        "sha256": artifact.sha256,
        "size_bytes": artifact.size_bytes,
    })
}

fn degradations_json(degradations: &[Degradation]) -> Vec<Value> {
    degradations
        .iter()
        .map(Degradation::to_json)
        .collect::<Vec<_>>()
}

fn preview_result(
    format: &str,
    skill_count: usize,
    degradations: &[Degradation],
    import_instructions: &str,
) -> Value {
    let summary = json!({
        "skill_count": skill_count,
        "degradation_count": degradations.len(),
    });
    json!({
        "needs_confirmation": true,
        "format": format,
        "degradations": degradations_json(degradations),
        "summary": summary,
        "preview": summary,
        "import_instructions": import_instructions,
    })
}

fn skill_zip_instructions() -> String {
    format!(
        "Claude: open {CLAUDE_PLUGINS_URL} (see {CLAUDE_SKILLS_DOCS_URL}), choose Plugins -> Add -> Upload plugin, and select the skill .zip file. Each archive's top-level folder matches the skill name, as Claude requires. If code execution or skills are not enabled on your plan, check {CLAUDE_CAPABILITIES_URL}. ChatGPT: open {CHATGPT_PLUGINS_URL}, go to the Skills tab, choose Add -> Upload from your computer, and select the skill .zip file (Skills upload is available on eligible Business, Enterprise, Healthcare and Edu workspaces; ChatGPT scans uploads and may mark a skill Needs Review or Blocked). See {OPENAI_SKILLS_URL}."
    )
}

fn plugin_zip_instructions(plugin_name: &str) -> String {
    format!(
        "Claude: open {CLAUDE_PLUGINS_URL}, choose Plugins -> Add -> Upload plugin, and select {plugin_name}.zip. The archive has .claude-plugin/plugin.json at its root with skills under skills/<skill-name>/ plus README.md and LICENSE at the plugin root (only the manifest lives inside .claude-plugin/). Enable code execution at {CLAUDE_CAPABILITIES_URL} if your plan requires it (see {CLAUDE_PLUGIN_DOCS_URL}). Local command MCP servers, if included in .mcp.json, run only in Claude Code and Cowork desktop, not in claude.ai chat."
    )
}

fn marketplace_instructions(marketplace_format: &str, manifest_rel: &str) -> String {
    let format_note = if marketplace_format == "claude" {
        "The .claude-plugin/marketplace.json manifest is accepted by Claude plugin marketplaces and by OpenAI workspace GitHub marketplace import, which also supports .claude-plugin/plugin.json."
    } else {
        "The .agents/plugins/marketplace.json manifest uses the native OpenAI Codex marketplace layout with source {source: local, path} relative to the marketplace root; the claude marketplace_format emits the cross-vendor .claude-plugin layout."
    };
    format!(
        "Publish this directory to a Git repository, then: Claude: open {CLAUDE_PLUGINS_URL} (see {CLAUDE_PLUGIN_USAGE_URL}), choose Plugins -> Add marketplace -> Add from Git repository, enter the repository URL and, if the marketplace lives in a subdirectory, the subdirectory name. OpenAI ChatGPT workspace (Business/Enterprise workspace admins only): open {CHATGPT_PLUGINS_URL} or Admin Console -> Plugins -> Add -> Import marketplace, enter the repository URL, optional Path subdirectory (the folder containing {manifest_rel}), and branch/tag/commit; see {OPENAI_MARKETPLACE_URL} and {OPENAI_MARKETPLACE_SCHEMA_URL}. Sync runs daily and can be triggered manually with Sync now; initial import can take up to an hour, and syncing a marketplace does not grant app authorization. {format_note}"
    )
}

fn export_skill_zip(
    ctx: &HubContext,
    req: &Value,
    payloads: &[SkillPayload],
    cloud_degradations: &[Degradation],
    allow_partial: bool,
    default_id: &str,
    warnings: &[String],
) -> Result<Value, ToolError> {
    let instructions = skill_zip_instructions();
    if !cloud_degradations.is_empty() && !allow_partial {
        return Ok(preview_result(
            "skill_zip",
            payloads.len(),
            cloud_degradations,
            &instructions,
        ));
    }
    let out_dir = resolve_out_dir(ctx, req, default_id)?;
    fs::create_dir_all(&out_dir)
        .map_err(|err| ToolError::io(format!("cannot create export directory: {err}")))?;
    let mut files: Vec<Value> = Vec::new();
    for payload in payloads {
        let entries: Vec<(String, Vec<u8>)> = payload
            .files
            .iter()
            .map(|(relative, data)| (format!("{}/{}", payload.folder, relative), data.clone()))
            .collect();
        let name = format!("{}.zip", payload.folder);
        let path = out_dir.join(&name);
        let artifact = zip_store::write_zip_file(&path, &entries)?;
        files.push(zip_file_record(&name, &path, &artifact));
    }
    Ok(json!({
        "needs_confirmation": false,
        "format": "skill_zip",
        "files": files,
        "directory": display_path(&out_dir),
        "degradations": degradations_json(cloud_degradations),
        "warnings": warnings,
        "import_url": CLAUDE_PLUGINS_URL,
        "import_instructions": instructions,
    }))
}

fn export_plugin_zip(
    ctx: &HubContext,
    req: &Value,
    payloads: &[SkillPayload],
    cloud_degradations: &[Degradation],
    allow_partial: bool,
    default_id: &str,
    warnings: &mut Vec<String>,
) -> Result<Value, ToolError> {
    let plugin = parse_plugin_options(req, payloads.len())?;
    let license = find_license_bytes(ctx, payloads);
    let mcp = select_mcp_servers(req)?;
    let (tree, local_mcp) =
        build_plugin_tree(&plugin, payloads, false, mcp.as_ref(), license.as_deref())?;
    let mut degradations = cloud_degradations.to_vec();
    if local_mcp {
        degradations.push(local_mcp_degradation(&plugin.plugin_name));
        warnings.push(MCP_CHAT_WARNING.to_string());
    }
    let instructions = plugin_zip_instructions(&plugin.plugin_name);
    if !degradations.is_empty() && !allow_partial {
        return Ok(preview_result(
            "plugin_zip",
            payloads.len(),
            &degradations,
            &instructions,
        ));
    }
    let out_dir = resolve_out_dir(ctx, req, default_id)?;
    fs::create_dir_all(&out_dir)
        .map_err(|err| ToolError::io(format!("cannot create export directory: {err}")))?;
    let name = format!("{}.zip", plugin.plugin_name);
    let path = out_dir.join(&name);
    let entries: Vec<(String, Vec<u8>)> = tree.into_iter().collect();
    let artifact = zip_store::write_zip_file(&path, &entries)?;
    Ok(json!({
        "needs_confirmation": false,
        "format": "plugin_zip",
        "plugin_name": plugin.plugin_name,
        "files": [zip_file_record(&name, &path, &artifact)],
        "directory": display_path(&out_dir),
        "degradations": degradations_json(&degradations),
        "warnings": warnings,
        "import_url": CLAUDE_PLUGINS_URL,
        "import_instructions": instructions,
    }))
}

fn join_relative(base: &Path, relative: &str) -> PathBuf {
    let mut path = base.to_path_buf();
    for segment in relative.split('/') {
        path.push(segment);
    }
    path
}

fn write_managed_marketplace(
    out_dir: &Path,
    entries: &[(String, Vec<u8>)],
    manifest_paths: &[String],
) -> Result<(PathBuf, Vec<Value>), ToolError> {
    if out_dir.exists() && !out_dir.is_dir() {
        return Err(ToolError::invalid("out_dir exists and is not a directory"));
    }
    let target = out_dir.join("organon-marketplace");
    if target.exists() {
        if !target.is_dir() {
            return Err(ToolError::invalid(
                "organon-marketplace exists and is not a directory",
            ));
        }
        let non_empty = fs::read_dir(&target)
            .map_err(|err| ToolError::io(format!("cannot inspect marketplace directory: {err}")))?
            .next()
            .is_some();
        if non_empty && !target.join("ORGANON_MARKETPLACE.json").is_file() {
            return Err(ToolError::invalid(
                "refusing to overwrite unmanaged non-empty directory",
            ));
        }
    }
    fs::create_dir_all(out_dir)
        .map_err(|err| ToolError::io(format!("cannot create export directory: {err}")))?;
    let staging = out_dir.join(format!(
        ".organon-mp-tmp-{}-{}",
        std::process::id(),
        nanos_nonce()
    ));
    let build = (|| -> Result<(), ToolError> {
        fs::create_dir_all(&staging)
            .map_err(|err| ToolError::io(format!("cannot create staging directory: {err}")))?;
        for (relative, data) in entries {
            let destination = join_relative(&staging, relative);
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent).map_err(|err| {
                    ToolError::io(format!("cannot create staging subdirectory: {err}"))
                })?;
            }
            atomic_write_bytes(&destination, data)?;
        }
        Ok(())
    })();
    if let Err(error) = build {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    let backup = out_dir.join(format!(
        ".organon-mp-old-{}-{}",
        std::process::id(),
        nanos_nonce()
    ));
    if target.exists() {
        if let Err(err) = fs::rename(&target, &backup) {
            let _ = fs::remove_dir_all(&staging);
            return Err(ToolError::io(format!(
                "cannot replace existing marketplace directory: {err}"
            )));
        }
    }
    if let Err(err) = fs::rename(&staging, &target) {
        if backup.exists() {
            let _ = fs::rename(&backup, &target);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(ToolError::io(format!(
            "cannot publish marketplace directory: {err}"
        )));
    }
    if backup.exists() {
        let _ = fs::remove_dir_all(&backup);
    }
    let mut files: Vec<Value> = Vec::new();
    for relative in manifest_paths {
        if let Some((key, data)) = entries.iter().find(|(entry_key, _)| entry_key == relative) {
            let path = join_relative(&target, key);
            files.push(json!({
                "name": key,
                "path": display_path(&path),
                "sha256": sha256_hex(data),
                "size_bytes": data.len(),
            }));
        }
    }
    Ok((target, files))
}

fn export_marketplace(
    ctx: &HubContext,
    req: &Value,
    payloads: &[SkillPayload],
    cloud_degradations: &[Degradation],
    allow_partial: bool,
    default_id: &str,
    warnings: &mut Vec<String>,
) -> Result<Value, ToolError> {
    let plugin = parse_plugin_options(req, payloads.len())?;
    let bundle =
        build_marketplace_bundle(ctx, req, &plugin, payloads, cloud_degradations, warnings)?;
    let manifest_rel = bundle.manifest_rel;
    let instructions = marketplace_instructions(bundle.marketplace_format, manifest_rel);
    let import_url = if bundle.marketplace_format == "claude" {
        CLAUDE_PLUGINS_URL
    } else {
        CHATGPT_PLUGINS_URL
    };
    if !bundle.blocking.is_empty() && !allow_partial {
        return Ok(preview_result(
            "marketplace",
            payloads.len(),
            &bundle.degradations,
            &instructions,
        ));
    }
    let out_dir = resolve_out_dir(ctx, req, default_id)?;
    let plugin_manifest = if bundle.marketplace_format == "claude" {
        format!("plugins/{}/.claude-plugin/plugin.json", plugin.plugin_name)
    } else {
        format!("plugins/{}/.codex-plugin/plugin.json", plugin.plugin_name)
    };
    let manifest_paths = vec![
        manifest_rel.to_string(),
        plugin_manifest,
        "README.md".to_string(),
        "LICENSE".to_string(),
    ];
    let (target, files) = write_managed_marketplace(&out_dir, &bundle.entries, &manifest_paths)?;
    Ok(json!({
        "needs_confirmation": false,
        "format": "marketplace",
        "marketplace_format": bundle.marketplace_format,
        "plugin_name": plugin.plugin_name,
        "directory": display_path(&target),
        "files": files,
        "marketplace_manifest_rel": manifest_rel,
        "degradations": degradations_json(&bundle.degradations),
        "warnings": bundle.warnings,
        "compatibility_notes": bundle.compatibility_notes,
        "import_url": import_url,
        "import_instructions": instructions,
    }))
}

fn parse_markdown_budget(req: &Value) -> Result<usize, ToolError> {
    match req.get("budget_bytes") {
        None | Some(Value::Null) => Ok(DEFAULT_MARKDOWN_BUDGET),
        Some(value) => {
            let Some(number) = value.as_u64() else {
                return Err(ToolError::invalid(
                    "budget_bytes must be a positive integer",
                ));
            };
            if number == 0 {
                return Err(ToolError::invalid(
                    "budget_bytes must be a positive integer",
                ));
            }
            Ok((number as usize).min(MAX_MARKDOWN_BUDGET))
        }
    }
}

fn push_text_budgeted(out: &mut String, budget: usize, text: &str) -> usize {
    let remaining = budget.saturating_sub(out.len());
    let mut cut = remaining.min(text.len());
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    out.push_str(&text[..cut]);
    cut
}

fn ensure_trailing_blank(text: &str) -> String {
    let trimmed = text.trim_end_matches(['\n', '\r', ' ', '\t']);
    format!("{trimmed}\n\n")
}

fn append_budgeted(
    out: &mut String,
    budget: usize,
    heading: &str,
    body: &str,
) -> (&'static str, usize, usize) {
    let full_bytes = heading.len() + body.len();
    let remaining = budget.saturating_sub(out.len());
    if full_bytes <= remaining {
        out.push_str(heading);
        out.push_str(body);
        ("included", full_bytes, full_bytes)
    } else if remaining > heading.len() {
        let available = remaining - heading.len();
        let mut cut = available.min(body.len());
        while cut > 0 && !body.is_char_boundary(cut) {
            cut -= 1;
        }
        out.push_str(heading);
        out.push_str(&body[..cut]);
        ("truncated", full_bytes, heading.len() + cut)
    } else {
        ("omitted", full_bytes, 0)
    }
}

fn extension_lower(relative: &str) -> String {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    match name.rsplit_once('.') {
        Some((_, extension)) => extension.to_ascii_lowercase(),
        None => String::new(),
    }
}

fn build_markdown_bundle(
    display_name: &str,
    bundle_name: &str,
    payloads: &[SkillPayload],
    budget: usize,
) -> (String, Vec<Value>, Vec<Value>, usize) {
    let mut out = String::new();
    let mut sections: Vec<Value> = Vec::new();
    let mut omitted: Vec<Value> = Vec::new();
    let names = payloads
        .iter()
        .map(|payload| format!("`{}`", payload.folder))
        .collect::<Vec<_>>()
        .join(", ");
    let header = format!(
        "# {display_name}\n\nGenerated by Organon from {} bundled skill(s): {names}. Chat-only instructions; scripts are listed in {bundle_name}.degradations.json and are not executed.\n\n",
        payloads.len()
    );
    push_text_budgeted(&mut out, budget, &header);
    for payload in payloads {
        let heading = format!("## Skill: {}\n\n", payload.folder);
        let skill_md = payload
            .files
            .iter()
            .find(|(relative, _)| relative == "SKILL.md")
            .map(|(_, data)| String::from_utf8_lossy(data).into_owned())
            .unwrap_or_default();
        let body = ensure_trailing_blank(&body_text(&skill_md));
        let (status, full_bytes, included_bytes) =
            append_budgeted(&mut out, budget, &heading, &body);
        let section = json!({
            "skill": payload.folder,
            "item": "SKILL.md",
            "status": status,
            "full_bytes": full_bytes,
            "included_bytes": included_bytes,
        });
        if status != "included" {
            omitted.push(section.clone());
        }
        sections.push(section);
        for (relative, data) in &payload.files {
            if relative == "SKILL.md" {
                continue;
            }
            let extension = extension_lower(relative);
            if relative.starts_with("references/") && (extension == "md" || extension == "txt") {
                let heading = format!("### Reference: {}/{}\n\n", payload.folder, relative);
                let text = String::from_utf8_lossy(data);
                let body = ensure_trailing_blank(&text);
                let (status, full_bytes, included_bytes) =
                    append_budgeted(&mut out, budget, &heading, &body);
                let section = json!({
                    "skill": payload.folder,
                    "item": relative,
                    "status": status,
                    "full_bytes": full_bytes,
                    "included_bytes": included_bytes,
                });
                if status != "included" {
                    omitted.push(section.clone());
                }
                sections.push(section);
            } else {
                let section = json!({
                    "skill": payload.folder,
                    "item": relative,
                    "status": "omitted",
                    "reason": "not_inlineable_in_markdown",
                    "full_bytes": data.len(),
                    "included_bytes": 0,
                });
                sections.push(section.clone());
                omitted.push(section);
            }
        }
    }
    let used_bytes = out.len();
    (out, sections, omitted, used_bytes)
}

fn export_markdown(
    ctx: &HubContext,
    req: &Value,
    payloads: &[SkillPayload],
    chat_degradations: &[Degradation],
    allow_partial: bool,
    default_id: &str,
    warnings: &[String],
) -> Result<Value, ToolError> {
    if !chat_degradations.is_empty() && !allow_partial {
        return Ok(preview_result(
            "markdown",
            payloads.len(),
            chat_degradations,
            MARKDOWN_INSTRUCTIONS,
        ));
    }
    let bundle_name = match req.get("bundle_name") {
        None | Some(Value::Null) => match req.get("plugin_name") {
            None | Some(Value::Null) => DEFAULT_PLUGIN_NAME.to_string(),
            Some(Value::String(raw)) => validate_kebab_field("plugin_name", raw)?,
            Some(_) => return Err(ToolError::invalid("plugin_name must be a string")),
        },
        Some(Value::String(raw)) => validate_kebab_field("bundle_name", raw)?,
        Some(_) => return Err(ToolError::invalid("bundle_name must be a string")),
    };
    let display_name = match req.get("display_name") {
        None | Some(Value::Null) => humanize_plugin_name(&bundle_name),
        Some(Value::String(raw)) if !raw.trim().is_empty() => raw.trim().to_string(),
        Some(_) => {
            return Err(ToolError::invalid(
                "display_name must be a non-empty string",
            ))
        }
    };
    let budget = parse_markdown_budget(req)?;
    let (markdown, sections, omitted, used_bytes) =
        build_markdown_bundle(&display_name, &bundle_name, payloads, budget);
    let out_dir = resolve_out_dir(ctx, req, default_id)?;
    fs::create_dir_all(&out_dir)
        .map_err(|err| ToolError::io(format!("cannot create export directory: {err}")))?;
    let markdown_name = format!("{bundle_name}.md");
    let report_name = format!("{bundle_name}.degradations.json");
    let markdown_path = out_dir.join(&markdown_name);
    let report_path = out_dir.join(&report_name);
    atomic_write_bytes(&markdown_path, markdown.as_bytes())?;
    let report = json!({
        "degradations": degradations_json(chat_degradations),
        "omitted": omitted,
        "sections": sections,
        "budget_bytes": budget,
        "used_bytes": used_bytes,
    });
    let report_bytes = pretty_json_bytes(&report)?;
    atomic_write_bytes(&report_path, &report_bytes)?;
    Ok(json!({
        "needs_confirmation": false,
        "format": "markdown",
        "files": [
            {
                "name": markdown_name,
                "path": display_path(&markdown_path),
                "sha256": sha256_hex(markdown.as_bytes()),
                "size_bytes": markdown.len(),
            },
            {
                "name": report_name,
                "path": display_path(&report_path),
                "sha256": sha256_hex(&report_bytes),
                "size_bytes": report_bytes.len(),
            },
        ],
        "directory": display_path(&out_dir),
        "degradations": degradations_json(chat_degradations),
        "sections": sections,
        "omitted": omitted,
        "budget_bytes": budget,
        "used_bytes": used_bytes,
        "warnings": warnings,
        "import_instructions": MARKDOWN_INSTRUCTIONS,
    }))
}

pub(crate) fn export(ctx: &HubContext, req: &Value) -> Result<Value, ToolError> {
    let object = req
        .as_object()
        .ok_or_else(|| ToolError::invalid("request body must be a JSON object"))?;
    let format_raw = object
        .get("format")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::invalid("missing required field: format"))?;
    let format = ExportFormat::parse(format_raw.trim())?;
    let allow_partial = object
        .get("allow_partial")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (canonical_names, selected) = select_skills(ctx, req)?;
    let (payloads, mut warnings) = load_skill_payloads(&selected)?;
    let analyses: Vec<SkillCompat> = selected
        .iter()
        .map(super::compat::analyze_skill)
        .collect::<Result<_, _>>()?;
    let cloud_degradations = degradations_for(&analyses, TARGET_CLOUD_CODE);
    let chat_degradations = degradations_for(&analyses, TARGET_CHAT_ONLY);
    let default_id = default_export_id(format.as_str(), &canonical_names, req);
    match format {
        ExportFormat::SkillZip => export_skill_zip(
            ctx,
            req,
            &payloads,
            &cloud_degradations,
            allow_partial,
            &default_id,
            &warnings,
        ),
        ExportFormat::PluginZip => export_plugin_zip(
            ctx,
            req,
            &payloads,
            &cloud_degradations,
            allow_partial,
            &default_id,
            &mut warnings,
        ),
        ExportFormat::Marketplace => export_marketplace(
            ctx,
            req,
            &payloads,
            &cloud_degradations,
            allow_partial,
            &default_id,
            &mut warnings,
        ),
        ExportFormat::Markdown => export_markdown(
            ctx,
            req,
            &payloads,
            &chat_degradations,
            allow_partial,
            &default_id,
            &warnings,
        ),
    }
}
