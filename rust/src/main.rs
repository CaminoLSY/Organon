#![forbid(unsafe_code)]
//! `organon` command line interface.
//!
//! Human-friendly flags are translated into the same canonical JSON
//! arguments used by the MCP server, so `organon <tool>` and
//! `organon mcp` produce identical SHA-256 receipts for identical inputs.

use clap::{Args, Parser, Subcommand};
use organon_core::{
    compiler, handoff, hub,
    hub_types::{canonicalize_lenient, HubContext, TargetSpec},
    mcp, output, runtime, runtime_verify, tools, web, ToolError, DEFAULT_MAX_BYTES,
};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

#[derive(Parser, Debug)]
#[command(
    name = "organon",
    version,
    about = "Organon native execution core: budgeted context packs, content-addressed research handoffs with drift-checked resume, exact-rational statistics, two-by-two bounds, streaming CSV audits, mechanical skill audits and an MCP stdio server, each sealed with a SHA-256 receipt."
)]
struct Cli {
    /// Write the JSON envelope atomically to this path instead of stdout.
    #[arg(long, global = true)]
    out: Option<PathBuf>,
    /// Allow --out to replace an existing file (default refuses).
    #[arg(long, global = true)]
    force: bool,
    /// Accepted for scripting symmetry; output is always JSON.
    #[arg(long = "json", global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Evaluation statistics: reliability, judge calibration, multiplicity, e-values.
    EvalStats {
        #[command(subcommand)]
        command: EvalStatsCommand,
    },
    /// Exact two-by-two overlap bounds and crossed-factor effects.
    TwoByTwo {
        #[command(subcommand)]
        command: TwoByTwoCommand,
    },
    /// Streaming CSV/TSV audit and join-size prediction inside a path sandbox.
    TableProbe(TableProbeArgs),
    /// Mechanical audit of a skill directory: frontmatter, license, entries, links.
    SkillAudit(SkillAuditArgs),
    /// Pack workspace text files into a budgeted context bundle with omission accounting.
    ContextPack(ContextPackArgs),
    /// Create a content-addressed handoff with pinned workspace artifacts.
    HandoffCreate(HandoffCreateArgs),
    /// Verify a handoff and check drift of its pinned artifacts inside --root.
    Resume(ResumeArgs),
    /// Run the policy-gated local agent runtime (batch plan or interactive session).
    Runtime(RuntimeArgs),
    /// Verify a runtime trace offline, optionally anchored or re-executed.
    #[command(name = "runtime-verify")]
    RuntimeVerify(RuntimeVerifyArgs),
    /// Run the MCP stdio server (newline-delimited JSON-RPC 2.0).
    Mcp(McpArgs),
    /// Discover, inspect and switch skills across local harness targets (hub engine).
    Hub(HubArgs),
    /// Export skills as zip, plugin, marketplace or markdown bundles.
    Export(ExportArgs),
    /// Write a marketplace tree into a local git repository, optionally commit and push.
    #[command(name = "publish-github")]
    PublishGithub(PublishGithubArgs),
    /// Serve the local Organon Hub web UI on loopback.
    Ui(UiArgs),
}

#[derive(Subcommand, Debug)]
enum EvalStatsCommand {
    /// Unbiased pass@k, plug-in pass^k, all-k without replacement and Wilson CI.
    Reliability(ReliabilityArgs),
    /// Rogan-Gladen bias-corrected judge rate with delta-method CI.
    JudgeCalibration(JudgeCalibrationArgs),
    /// Holm-Bonferroni (FWER) and Benjamini-Hochberg (FDR) adjusted p-values.
    Multiplicity(MultiplicityArgs),
    /// Exact-decimal e-value product and average.
    EvalueCombine(EvalueCombineArgs),
}

#[derive(Args, Debug)]
struct ReliabilityArgs {
    /// Number of trials (alias: --trials).
    #[arg(long = "n", visible_alias = "trials")]
    n: Option<i64>,
    /// Sample size k drawn without replacement.
    #[arg(long)]
    k: Option<i64>,
    /// Number of successes (alias: --successes).
    #[arg(long = "c", visible_alias = "successes")]
    c: Option<i64>,
    /// Significance level (default 0.05).
    #[arg(long)]
    alpha: Option<f64>,
    /// JSON object or path: {n, k, c, alpha?} or {cases: [...]}.
    #[arg(long = "input-json")]
    input_json: Option<String>,
}

#[derive(Args, Debug)]
struct JudgeCalibrationArgs {
    #[arg(long)]
    flagged: Option<i64>,
    #[arg(long)]
    total: Option<i64>,
    #[arg(long)]
    tp: Option<i64>,
    #[arg(long = "fn")]
    fn_count: Option<i64>,
    #[arg(long)]
    tn: Option<i64>,
    #[arg(long)]
    fp: Option<i64>,
    #[arg(long)]
    alpha: Option<f64>,
    #[arg(long = "input-json")]
    input_json: Option<String>,
}

#[derive(Args, Debug)]
struct MultiplicityArgs {
    /// Raw p-values, comma or space separated: --pvalues 0.01,0.04,0.03.
    #[arg(long, value_delimiter = ',', num_args = 1..)]
    pvalues: Option<Vec<f64>>,
    /// Significance level (default 0.05).
    #[arg(long)]
    alpha: Option<f64>,
    #[arg(long = "input-json")]
    input_json: Option<String>,
}

#[derive(Args, Debug)]
struct EvalueCombineArgs {
    /// E-values as decimals or fractions, comma or space separated.
    #[arg(long, value_delimiter = ',', num_args = 1..)]
    evalues: Option<Vec<String>>,
    /// Significance level as an exact decimal string (default 0.05).
    #[arg(long)]
    alpha: Option<String>,
    #[arg(long = "input-json")]
    input_json: Option<String>,
}

#[derive(Subcommand, Debug)]
enum TwoByTwoCommand {
    /// Sharp overlap bounds and witness tables from marginal (and optional joint) counts.
    EventCounts(EventCountsArgs),
    /// Signed differences on one additive scale with exact rationals.
    CrossedEffects(CrossedEffectsArgs),
}

#[derive(Args, Debug)]
struct EventCountsArgs {
    #[arg(long)]
    total: Option<i64>,
    #[arg(long)]
    a: Option<i64>,
    #[arg(long)]
    b: Option<i64>,
    #[arg(long)]
    either: Option<i64>,
    #[arg(long)]
    discordant: Option<i64>,
    #[arg(long = "input-json")]
    input_json: Option<String>,
}

#[derive(Args, Debug)]
struct CrossedEffectsArgs {
    /// First factor as BASELINE,CHANGED (fractions, decimals, ? or null).
    #[arg(long)]
    first: Option<String>,
    /// Second factor as BASELINE,CHANGED.
    #[arg(long)]
    second: Option<String>,
    #[arg(long = "input-json")]
    input_json: Option<String>,
}

#[derive(Args, Debug)]
struct TableProbeArgs {
    /// Left table path, relative to --root.
    #[arg(long)]
    left: Option<String>,
    /// Left key column; repeat or comma-separate for composite keys (alias: --key).
    #[arg(long = "left-key", visible_alias = "key", value_delimiter = ',', num_args = 1..)]
    left_key: Vec<String>,
    /// Optional right table path, relative to --root.
    #[arg(long)]
    right: Option<String>,
    /// Right key column; defaults to the left key.
    #[arg(long = "right-key", value_delimiter = ',', num_args = 1..)]
    right_key: Option<Vec<String>>,
    /// Exact cell value treated as missing in both tables (repeatable).
    #[arg(long)]
    missing: Vec<String>,
    /// Left-side COLUMN=VALUE missing marker (repeatable).
    #[arg(long = "column-missing")]
    column_missing: Vec<String>,
    /// Right-side COLUMN=VALUE missing marker (repeatable).
    #[arg(long = "right-column-missing")]
    right_column_missing: Vec<String>,
    /// Left ISO time column to range-check.
    #[arg(long)]
    time: Option<String>,
    /// Delimiter override: comma or tab (default by filename).
    #[arg(long)]
    delimiter: Option<String>,
    /// Sandbox root directory (default: current directory).
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// Maximum input file size in bytes (default: 268435456 = 256 MiB).
    #[arg(long = "max-bytes")]
    max_bytes: Option<u64>,
    /// JSON object or path with the same fields as the flags.
    #[arg(long = "input-json")]
    input_json: Option<String>,
}

#[derive(Args, Debug)]
struct SkillAuditArgs {
    /// Skill directory relative to --root.
    #[arg(long = "dir")]
    dir: Option<String>,
    /// Sandbox root directory (default: current directory).
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// JSON object or path: {"skill_dir": "..."} (alias key: "dir").
    #[arg(long = "input-json")]
    input_json: Option<String>,
}

#[derive(Args, Debug)]
struct ContextPackArgs {
    /// Candidate files relative to --root (repeatable or comma-separated).
    #[arg(long = "files", value_delimiter = ',', num_args = 1..)]
    files: Vec<String>,
    /// Maximum total included content bytes (default: 65536, max: 16777216).
    #[arg(long = "budget-bytes")]
    budget_bytes: Option<u64>,
    /// Sandbox root directory (default: current directory).
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// JSON object or path: {"files": [...], "budget_bytes": 65536}.
    #[arg(long = "input-json")]
    input_json: Option<String>,
}

#[derive(Args, Debug)]
struct HandoffCreateArgs {
    /// Research goal (required unless --input-json supplies it).
    #[arg(long)]
    goal: Option<String>,
    /// Constraint (repeatable).
    #[arg(long = "constraint")]
    constraints: Vec<String>,
    /// Verified finding as CLAIM=EVIDENCE, split at the first '=' (repeatable).
    #[arg(long = "finding")]
    findings: Vec<String>,
    /// Open question (repeatable).
    #[arg(long = "open-question")]
    open_questions: Vec<String>,
    /// Next action (repeatable).
    #[arg(long = "next-action")]
    next_actions: Vec<String>,
    /// Workspace artifact path relative to --root (repeatable or comma-separated).
    #[arg(long = "artifact", value_delimiter = ',', num_args = 1..)]
    artifacts: Vec<String>,
    /// Parent handoff JSON path resolved inside --root; verified and linked by handoff_id.
    #[arg(long)]
    parent: Option<String>,
    /// Explicit parent handoff id (64 lowercase hex); alternative to --parent.
    #[arg(long = "parent-id")]
    parent_id: Option<String>,
    /// Sandbox root directory (default: current directory).
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// JSON object or path with the same fields (parent is a path inside --root).
    #[arg(long = "input-json")]
    input_json: Option<String>,
}

#[derive(Args, Debug)]
struct ResumeArgs {
    /// Handoff JSON file resolved inside --root (relative, or absolute inside the root).
    #[arg(long)]
    handoff: Option<String>,
    /// Sandbox root directory where pinned artifacts are checked (default: current directory).
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// Handoff JSON document (inline or file path): result object or full envelope.
    #[arg(long = "input-json")]
    input_json: Option<String>,
}

#[derive(Args, Debug)]
struct RuntimeArgs {
    #[command(subcommand)]
    command: RuntimeCommand,
}

#[derive(Subcommand, Debug)]
enum RuntimeCommand {
    /// Run a proposed call plan through the policy gate and emit a hash-chained trace.
    Run(RuntimeRunArgs),
    /// Interactive newline-delimited JSON session over stdin/stdout.
    Session(RuntimeSessionArgs),
}

#[derive(Args, Debug)]
struct RuntimeRunArgs {
    /// Policy JSON file or inline JSON object (alias for --policy-json when inline).
    #[arg(long)]
    policy: Option<String>,
    /// Policy JSON file or inline JSON object.
    #[arg(long = "policy-json")]
    policy_json: Option<String>,
    /// Proposed plan JSON file: array of {"tool", "arguments"?}.
    #[arg(long)]
    plan: Option<String>,
    /// Proposed plan JSON file or inline JSON array.
    #[arg(long = "plan-json")]
    plan_json: Option<String>,
    /// Combined {"policy": ..., "plan": ...} JSON object or file.
    #[arg(long = "input-json")]
    input_json: Option<String>,
    /// Sandbox root directory (default: current directory).
    #[arg(long, default_value = ".")]
    root: PathBuf,
}

#[derive(Args, Debug)]
struct RuntimeSessionArgs {
    /// Policy JSON file or inline JSON object.
    #[arg(long)]
    policy: Option<String>,
    /// Policy JSON file or inline JSON object.
    #[arg(long = "policy-json")]
    policy_json: Option<String>,
    /// Sandbox root directory (default: current directory).
    #[arg(long, default_value = ".")]
    root: PathBuf,
}

#[derive(Args, Debug)]
struct RuntimeVerifyArgs {
    /// Result object, full envelope, or minimal trace object (JSON or file path).
    #[arg(long = "trace-json", visible_alias = "input-json")]
    trace_json: String,
    /// Pinned out-of-band expected trace_head_sha256 (64 lowercase hex).
    #[arg(long = "expected-head")]
    expected_head: Option<String>,
    /// Re-execute the plan and compare every recorded digest (requires --policy and --plan).
    #[arg(long = "re-execute")]
    re_execute: bool,
    /// Policy JSON file or inline JSON object (with --re-execute).
    #[arg(long)]
    policy: Option<String>,
    /// Policy JSON file or inline JSON object (with --re-execute).
    #[arg(long = "policy-json")]
    policy_json: Option<String>,
    /// Proposed plan JSON file or inline array (with --re-execute).
    #[arg(long)]
    plan: Option<String>,
    /// Proposed plan JSON file or inline array (with --re-execute).
    #[arg(long = "plan-json")]
    plan_json: Option<String>,
    /// Sandbox root directory used by --re-execute (default: current directory).
    #[arg(long, default_value = ".")]
    root: PathBuf,
}

#[derive(Args, Debug)]
struct McpArgs {
    /// Sandbox root for file-touching tools (default: current directory).
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// Server-side per-file byte cap; clients may tighten but not widen it.
    #[arg(long = "max-bytes", default_value_t = DEFAULT_MAX_BYTES)]
    max_bytes: u64,
    /// Skill library directory for the read-only hub MCP tools (default: --root).
    #[arg(long)]
    library: Option<PathBuf>,
}

#[derive(Args, Debug)]
struct HubArgs {
    #[command(subcommand)]
    command: HubCommand,
}

#[derive(Subcommand, Debug)]
enum HubCommand {
    /// Discover conventional harness skill directories under a home directory.
    Discover(HubDiscoverArgs),
    /// Print the hub matrix: library, targets, statuses, conflicts and summary.
    Matrix(HubContextArgs),
    /// Compute a deterministic switch plan without writing to targets.
    Plan(HubSelectArgs),
    /// Apply a previewed plan after re-checking target state (expected plan id).
    Apply(HubApplyArgs),
    /// Undo a recorded transaction, skipping externally modified entries.
    Undo(HubUndoArgs),
    /// List recent transactions with live rollback status.
    History(HubContextArgs),
}

#[derive(Args, Debug)]
struct HubDiscoverArgs {
    /// Home directory to scan (default: user home from USERPROFILE/HOME).
    #[arg(long)]
    home: Option<PathBuf>,
}

#[derive(Args, Debug, Clone)]
struct HubContextArgs {
    /// Skill library directory (default: current directory).
    #[arg(long)]
    library: Option<PathBuf>,
    /// Workspace directory holding `.organon/` state (default: library directory).
    #[arg(long)]
    workspace: Option<PathBuf>,
    /// Additional allowed root for apply/undo (repeatable).
    #[arg(long = "allow-dir")]
    allow_dir: Vec<PathBuf>,
    /// Ad-hoc target skills directory for this invocation only (repeatable; stateless).
    #[arg(long = "target-dirs")]
    target_dirs: Vec<PathBuf>,
    /// Home directory used for target discovery when no targets file exists.
    #[arg(long)]
    home: Option<PathBuf>,
}

#[derive(Args, Debug)]
struct HubSelectArgs {
    /// Target id to plan changes for.
    #[arg(long)]
    target: String,
    /// Complete desired library skills, comma-separated (omit for incremental mode).
    #[arg(long)]
    skills: Option<String>,
    /// Collection name used when --skills is omitted.
    #[arg(long)]
    collection: Option<String>,
    /// Mounted skills to turn off (comma-separated, including non-library entries).
    #[arg(long = "remove-skills")]
    remove_skills: Option<String>,
    /// Remove organon-managed entries absent from the desired skills list.
    #[arg(long = "prune-managed")]
    prune_managed: bool,
    /// Content placement: copy (default), link or auto.
    #[arg(long = "link-mode", default_value = "copy")]
    link_mode: String,
    #[command(flatten)]
    ctx: HubContextArgs,
}

#[derive(Args, Debug)]
struct HubApplyArgs {
    #[command(flatten)]
    select: HubSelectArgs,
    /// Plan id printed by `organon hub plan` (required).
    #[arg(long = "expected-plan-id")]
    expected_plan_id: String,
}

#[derive(Args, Debug)]
struct HubUndoArgs {
    /// Transaction id printed by `organon hub apply`.
    #[arg(long)]
    txn: String,
    #[command(flatten)]
    ctx: HubContextArgs,
}

#[derive(Args, Debug)]
struct ExportArgs {
    /// Export format: skill_zip, plugin_zip, marketplace, markdown.
    #[arg(long)]
    format: String,
    /// Comma-separated skill names.
    #[arg(long)]
    skills: Option<String>,
    /// Collection name (used when --skills is omitted).
    #[arg(long)]
    collection: Option<String>,
    /// Plugin/bundle name for plugin_zip, marketplace and markdown formats.
    #[arg(long = "plugin-name")]
    plugin_name: Option<String>,
    /// Human display name for plugin/marketplace metadata.
    #[arg(long = "display-name")]
    display_name: Option<String>,
    /// Output directory (default: workspace `.organon/exports`).
    #[arg(long = "out-dir")]
    out_dir: Option<PathBuf>,
    /// Write partial bundles with an explicit degradation list instead of preview-only.
    #[arg(long = "allow-partial")]
    allow_partial: bool,
    /// Marketplace format: claude (default) or codex.
    #[arg(long = "marketplace-format")]
    marketplace_format: Option<String>,
    /// Markdown export byte budget.
    #[arg(long = "budget-bytes")]
    budget_bytes: Option<u64>,
    /// Open the official import page after a successful export.
    #[arg(long = "open-import-page")]
    open_import_page: bool,
    #[command(flatten)]
    ctx_args: HubContextArgs,
}

#[derive(Args, Debug)]
struct PublishGithubArgs {
    /// Local git repository directory inside allowed roots.
    #[arg(long = "repo-dir")]
    repo_dir: PathBuf,
    /// Comma-separated skill names.
    #[arg(long)]
    skills: Option<String>,
    /// Collection name (used when --skills is omitted).
    #[arg(long)]
    collection: Option<String>,
    /// Plugin name inside the marketplace.
    #[arg(long = "plugin-name")]
    plugin_name: Option<String>,
    /// Human display name for plugin metadata.
    #[arg(long = "display-name")]
    display_name: Option<String>,
    /// Marketplace format: claude (default) or codex.
    #[arg(long = "marketplace-format", visible_alias = "format")]
    marketplace_format: Option<String>,
    /// Optional relative subdirectory inside the repository.
    #[arg(long)]
    subdir: Option<String>,
    /// Commit message override.
    #[arg(long = "commit-message")]
    commit_message: Option<String>,
    /// Write files without committing.
    #[arg(long = "no-commit")]
    no_commit: bool,
    /// Push the commit to the upstream branch (default: never push).
    #[arg(long)]
    push: bool,
    /// Allow publishing into a repository with uncommitted changes.
    #[arg(long = "allow-dirty")]
    allow_dirty: bool,
    #[command(flatten)]
    ctx_args: HubContextArgs,
}

#[derive(Args, Debug)]
struct UiArgs {
    /// Loopback port (0 picks a free port).
    #[arg(long, default_value_t = 0)]
    port: u16,
    /// Session token (default: freshly generated random hex).
    #[arg(long)]
    token: Option<String>,
    /// Do not open a browser window.
    #[arg(long = "no-open")]
    no_open: bool,
    #[command(flatten)]
    ctx_args: HubContextArgs,
}

fn system_home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

fn slugify_target_id(path: &Path) -> String {
    let base = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut out = String::new();
    for ch in base.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed: String = out
        .trim_matches('-')
        .chars()
        .take(40)
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    if trimmed.is_empty() {
        "target".to_string()
    } else {
        trimmed
    }
}

fn build_hub_ctx(
    args: &HubContextArgs,
    include_home_always: bool,
) -> Result<HubContext, ToolError> {
    let cwd = std::env::current_dir()
        .map_err(|err| ToolError::io(format!("cannot read current directory: {err}")))?;
    let library_raw = args.library.clone().unwrap_or_else(|| PathBuf::from("."));
    let library_abs = if library_raw.is_absolute() {
        library_raw
    } else {
        cwd.join(library_raw)
    };
    let library_dir = canonicalize_lenient(&library_abs)?;
    let workspace_dir = match &args.workspace {
        Some(path) => {
            let abs = if path.is_absolute() {
                path.clone()
            } else {
                cwd.join(path)
            };
            canonicalize_lenient(&abs)?
        }
        None => library_dir.clone(),
    };
    let home_abs = match args.home.clone().or_else(system_home) {
        Some(home) => {
            let abs = if home.is_absolute() {
                home
            } else {
                cwd.join(home)
            };
            canonicalize_lenient(&abs).unwrap_or(abs)
        }
        None => cwd.clone(),
    };
    let mut targets: Vec<TargetSpec> = Vec::new();
    let ad_hoc = !args.target_dirs.is_empty();
    if ad_hoc {
        let mut used: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for (index, dir) in args.target_dirs.iter().enumerate() {
            let abs = if dir.is_absolute() {
                dir.clone()
            } else {
                cwd.join(dir)
            };
            let resolved = canonicalize_lenient(&abs).unwrap_or(abs);
            let base_id = slugify_target_id(&resolved);
            let mut id = base_id.clone();
            let mut suffix = 2usize;
            while !used.insert(id.clone()) {
                id = format!("{base_id}-{suffix}");
                suffix += 1;
            }
            targets.push(TargetSpec {
                id,
                label: format!("ad-hoc target #{}", index + 1),
                kind: "custom".to_string(),
                skills_dir: resolved,
                instructions_file: None,
                mcp_file: None,
                cloud: false,
            });
        }
    } else {
        let targets_file = workspace_dir.join(".organon").join("targets.json");
        if targets_file.is_file() {
            let text = std::fs::read_to_string(&targets_file)
                .map_err(|err| ToolError::io(format!("unable to read targets file: {err}")))?;
            let document: Value = serde_json::from_str(&text).map_err(|err| {
                ToolError::invalid(format!("targets file is not valid JSON: {err}"))
            })?;
            let list = document
                .get("targets")
                .cloned()
                .ok_or_else(|| ToolError::invalid("targets file must contain a 'targets' array"))?;
            targets = serde_json::from_value::<Vec<TargetSpec>>(list).map_err(|err| {
                ToolError::invalid(format!("targets file has invalid target entries: {err}"))
            })?;
        } else {
            targets = hub::discover_targets(&home_abs);
        }
    }
    let mut roots: Vec<PathBuf> = vec![library_dir.clone(), workspace_dir.clone()];
    if (include_home_always || !ad_hoc) && home_abs.exists() {
        if let Ok(canonical) = home_abs.canonicalize() {
            roots.push(canonical);
        }
    }
    for extra in &args.allow_dir {
        let abs = if extra.is_absolute() {
            extra.clone()
        } else {
            cwd.join(extra)
        };
        match canonicalize_lenient(&abs) {
            Ok(canonical) => roots.push(canonical),
            Err(_) => roots.push(abs),
        }
    }
    let mut ctx = HubContext::new(library_dir, workspace_dir, targets);
    ctx.allowed_roots = roots;
    Ok(ctx)
}

fn split_comma_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

fn hub_selection_json(args: &HubSelectArgs) -> Result<Value, ToolError> {
    if args.skills.is_some() && args.collection.is_some() {
        return Err(ToolError::invalid(
            "use either --skills or --collection, not both",
        ));
    }
    let mut map = Map::new();
    map.insert("target_id".to_string(), json!(args.target));
    if let Some(skills) = &args.skills {
        map.insert("skills".to_string(), json!(split_comma_list(skills)));
    } else if let Some(collection) = &args.collection {
        map.insert("collection".to_string(), json!(collection));
    }
    if let Some(remove) = &args.remove_skills {
        map.insert("remove_skills".to_string(), json!(split_comma_list(remove)));
    }
    if args.prune_managed {
        map.insert("prune_managed".to_string(), json!(true));
    }
    map.insert("link_mode".to_string(), json!(args.link_mode));
    Ok(Value::Object(map))
}

fn execute_hub_command(args: HubArgs) -> Result<Value, ToolError> {
    match args.command {
        HubCommand::Discover(discover) => {
            let cwd = std::env::current_dir()
                .map_err(|err| ToolError::io(format!("cannot read current directory: {err}")))?;
            let home_raw = discover
                .home
                .or_else(system_home)
                .unwrap_or_else(|| PathBuf::from("."));
            let home_abs = if home_raw.is_absolute() {
                home_raw
            } else {
                cwd.join(home_raw)
            };
            let home = canonicalize_lenient(&home_abs).unwrap_or(home_abs);
            let targets = hub::discover_targets(&home);
            Ok(json!({ "targets": targets }))
        }
        HubCommand::Matrix(ctx_args) => {
            let ctx = build_hub_ctx(&ctx_args, false)?;
            hub::matrix(&ctx)
        }
        HubCommand::Plan(select) => {
            let ctx = build_hub_ctx(&select.ctx, false)?;
            let request = hub_selection_json(&select)?;
            hub::plan(&ctx, &request)
        }
        HubCommand::Apply(apply_args) => {
            let ctx = build_hub_ctx(&apply_args.select.ctx, false)?;
            let mut request = hub_selection_json(&apply_args.select)?;
            if let Value::Object(map) = &mut request {
                map.insert(
                    "expected_plan_id".to_string(),
                    json!(apply_args.expected_plan_id),
                );
            }
            hub::apply(&ctx, &request)
        }
        HubCommand::Undo(undo_args) => {
            let ctx = build_hub_ctx(&undo_args.ctx, false)?;
            hub::undo(&ctx, &undo_args.txn)
        }
        HubCommand::History(ctx_args) => {
            let ctx = build_hub_ctx(&ctx_args, false)?;
            hub::history(&ctx)
        }
    }
}

fn export_request_json(args: &ExportArgs) -> Result<Value, ToolError> {
    if args.skills.is_some() && args.collection.is_some() {
        return Err(ToolError::invalid(
            "use either --skills or --collection, not both",
        ));
    }
    let cwd = std::env::current_dir()
        .map_err(|err| ToolError::io(format!("cannot read current directory: {err}")))?;
    let mut map = Map::new();
    map.insert("format".to_string(), json!(args.format));
    if let Some(skills) = &args.skills {
        map.insert("skills".to_string(), json!(split_comma_list(skills)));
    } else if let Some(collection) = &args.collection {
        map.insert("collection".to_string(), json!(collection));
    }
    if let Some(name) = &args.plugin_name {
        map.insert("plugin_name".to_string(), json!(name));
    }
    if let Some(name) = &args.display_name {
        map.insert("display_name".to_string(), json!(name));
    }
    if let Some(out_dir) = &args.out_dir {
        let abs = if out_dir.is_absolute() {
            out_dir.clone()
        } else {
            cwd.join(out_dir)
        };
        map.insert("out_dir".to_string(), json!(abs.to_string_lossy()));
    }
    if args.allow_partial {
        map.insert("allow_partial".to_string(), json!(true));
    }
    if let Some(format) = &args.marketplace_format {
        map.insert("marketplace_format".to_string(), json!(format));
    }
    if let Some(budget) = args.budget_bytes {
        map.insert("budget_bytes".to_string(), json!(budget));
    }
    Ok(Value::Object(map))
}

fn spawn_opener(url: &str) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/c", "start", "", url])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = url;
    }
}

fn execute_export(args: ExportArgs) -> Result<Value, ToolError> {
    let ctx = build_hub_ctx(&args.ctx_args, false)?;
    let request = export_request_json(&args)?;
    let result = compiler::export(&ctx, &request)?;
    if args.open_import_page
        && result.get("needs_confirmation").and_then(Value::as_bool) != Some(true)
    {
        let format = request.get("format").and_then(Value::as_str).unwrap_or("");
        let marketplace = request
            .get("marketplace_format")
            .and_then(Value::as_str)
            .unwrap_or("claude");
        let url = if (format == "plugin_zip" || format == "marketplace") && marketplace == "codex" {
            "https://chatgpt.com/plugins"
        } else {
            "https://claude.ai/plugins"
        };
        spawn_opener(url);
    }
    Ok(result)
}

fn execute_publish_github(args: PublishGithubArgs) -> Result<Value, ToolError> {
    if args.skills.is_some() && args.collection.is_some() {
        return Err(ToolError::invalid(
            "use either --skills or --collection, not both",
        ));
    }
    let ctx = build_hub_ctx(&args.ctx_args, false)?;
    let cwd = std::env::current_dir()
        .map_err(|err| ToolError::io(format!("cannot read current directory: {err}")))?;
    let repo_abs = if args.repo_dir.is_absolute() {
        args.repo_dir.clone()
    } else {
        cwd.join(&args.repo_dir)
    };
    let repo_dir = hub::links::strip_verbatim_prefix(&canonicalize_lenient(&repo_abs)?);
    let mut map = Map::new();
    map.insert("repo_dir".to_string(), json!(repo_dir.to_string_lossy()));
    map.insert(
        "format".to_string(),
        json!(args
            .marketplace_format
            .clone()
            .unwrap_or_else(|| "claude".to_string())),
    );
    if let Some(skills) = &args.skills {
        map.insert("skills".to_string(), json!(split_comma_list(skills)));
    } else if let Some(collection) = &args.collection {
        map.insert("collection".to_string(), json!(collection));
    }
    if let Some(name) = &args.plugin_name {
        map.insert("plugin_name".to_string(), json!(name));
    }
    if let Some(name) = &args.display_name {
        map.insert("display_name".to_string(), json!(name));
    }
    if let Some(subdir) = &args.subdir {
        map.insert("subdir".to_string(), json!(subdir));
    }
    if let Some(message) = &args.commit_message {
        map.insert("commit_message".to_string(), json!(message));
    }
    map.insert("commit".to_string(), json!(!args.no_commit));
    map.insert("push".to_string(), json!(args.push));
    map.insert("allow_dirty".to_string(), json!(args.allow_dirty));
    compiler::publish_git(&ctx, &Value::Object(map))
}

fn execute_ui(args: UiArgs, out_is_some: bool) -> Result<(), ToolError> {
    if out_is_some {
        return Err(ToolError::invalid(
            "--out is not supported by the ui subcommand",
        ));
    }
    let ctx = build_hub_ctx(&args.ctx_args, true)?;
    let token = args.token.unwrap_or_else(web::generate_token);
    let port = if args.port == 0 {
        match std::net::TcpListener::bind("127.0.0.1:0") {
            Ok(listener) => listener
                .local_addr()
                .map(|address| address.port())
                .unwrap_or(0),
            Err(_) => 0,
        }
    } else {
        args.port
    };
    if !args.no_open && port != 0 {
        let url = format!("http://127.0.0.1:{port}/?token={token}");
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            spawn_opener(&url);
        });
    }
    web::serve(Arc::new(ctx), port, token)
}

fn load_input_json(spec: &str) -> Result<Value, ToolError> {
    let trimmed = spec.trim();
    let text = if trimmed.starts_with('{') || trimmed.starts_with('[') {
        trimmed.to_string()
    } else {
        std::fs::read_to_string(spec)
            .map_err(|err| ToolError::invalid(format!("unable to read --input-json file: {err}")))?
    };
    serde_json::from_str(&text)
        .map_err(|err| ToolError::invalid(format!("invalid JSON input: {err}")))
}

fn load_json_document(spec: &str, flag: &str) -> Result<Value, ToolError> {
    let trimmed = spec.trim();
    let text = if trimmed.starts_with('{') || trimmed.starts_with('[') {
        trimmed.to_string()
    } else {
        std::fs::read_to_string(spec)
            .map_err(|err| ToolError::invalid(format!("unable to read {flag} file: {err}")))?
    };
    serde_json::from_str(&text)
        .map_err(|err| ToolError::invalid(format!("invalid JSON for {flag}: {err}")))
}

fn runtime_policy_from_args(
    policy: &Option<String>,
    policy_json: &Option<String>,
) -> Result<Value, ToolError> {
    match (policy, policy_json) {
        (Some(spec), None) | (None, Some(spec)) => load_json_document(spec, "--policy"),
        (Some(_), Some(_)) => Err(ToolError::invalid(
            "use either --policy or --policy-json, not both",
        )),
        (None, None) => Err(ToolError::invalid(
            "missing required --policy (or --policy-json)",
        )),
    }
}

fn runtime_plan_from_args(
    plan: &Option<String>,
    plan_json: &Option<String>,
) -> Result<Value, ToolError> {
    match (plan, plan_json) {
        (Some(spec), None) | (None, Some(spec)) => load_json_document(spec, "--plan"),
        (Some(_), Some(_)) => Err(ToolError::invalid(
            "use either --plan or --plan-json, not both",
        )),
        (None, None) => Err(ToolError::invalid(
            "missing required --plan (or --plan-json)",
        )),
    }
}

fn resolve_runtime_inputs(args: &RuntimeRunArgs) -> Result<(Value, Value), ToolError> {
    if let Some(spec) = &args.input_json {
        if args.policy.is_some()
            || args.policy_json.is_some()
            || args.plan.is_some()
            || args.plan_json.is_some()
        {
            return Err(ToolError::invalid(
                "use either --input-json or --policy/--plan flags, not both",
            ));
        }
        let document = load_json_document(spec, "--input-json")?;
        let Value::Object(mut map) = document else {
            return Err(ToolError::invalid(
                "--input-json for runtime run must be a JSON object with 'policy' and 'plan'",
            ));
        };
        for key in map.keys() {
            if !matches!(key.as_str(), "policy" | "plan") {
                return Err(ToolError::invalid(format!(
                    "--input-json for runtime run has unknown field '{key}'"
                )));
            }
        }
        let plan = map
            .remove("plan")
            .ok_or_else(|| ToolError::invalid("--input-json for runtime run requires 'plan'"))?;
        let policy = map
            .remove("policy")
            .ok_or_else(|| ToolError::invalid("--input-json for runtime run requires 'policy'"))?;
        return Ok((policy, plan));
    }
    let policy = runtime_policy_from_args(&args.policy, &args.policy_json)?;
    let plan = runtime_plan_from_args(&args.plan, &args.plan_json)?;
    Ok((policy, plan))
}

fn reliability_args_to_value(args: &ReliabilityArgs) -> Result<Value, ToolError> {
    if let Some(spec) = &args.input_json {
        if args.n.is_some() || args.k.is_some() || args.c.is_some() || args.alpha.is_some() {
            return Err(ToolError::invalid(
                "use either --input-json or --n/--k/--c/--alpha, not both",
            ));
        }
        return load_input_json(spec);
    }
    let n = args
        .n
        .ok_or_else(|| ToolError::invalid("missing required flag --n"))?;
    let k = args
        .k
        .ok_or_else(|| ToolError::invalid("missing required flag --k"))?;
    let c = args
        .c
        .ok_or_else(|| ToolError::invalid("missing required flag --c"))?;
    Ok(json!({"n": n, "k": k, "c": c, "alpha": args.alpha.unwrap_or(0.05)}))
}

fn judge_args_to_value(args: &JudgeCalibrationArgs) -> Result<Value, ToolError> {
    if let Some(spec) = &args.input_json {
        if args.flagged.is_some()
            || args.total.is_some()
            || args.tp.is_some()
            || args.fn_count.is_some()
            || args.tn.is_some()
            || args.fp.is_some()
            || args.alpha.is_some()
        {
            return Err(ToolError::invalid(
                "use either --input-json or individual flags, not both",
            ));
        }
        return load_input_json(spec);
    }
    let flagged = args
        .flagged
        .ok_or_else(|| ToolError::invalid("missing required flag --flagged"))?;
    let total = args
        .total
        .ok_or_else(|| ToolError::invalid("missing required flag --total"))?;
    let tp = args
        .tp
        .ok_or_else(|| ToolError::invalid("missing required flag --tp"))?;
    let fn_count = args
        .fn_count
        .ok_or_else(|| ToolError::invalid("missing required flag --fn"))?;
    let tn = args
        .tn
        .ok_or_else(|| ToolError::invalid("missing required flag --tn"))?;
    let fp = args
        .fp
        .ok_or_else(|| ToolError::invalid("missing required flag --fp"))?;
    Ok(json!({
        "flagged": flagged,
        "total": total,
        "tp": tp,
        "fn": fn_count,
        "tn": tn,
        "fp": fp,
        "alpha": args.alpha.unwrap_or(0.05),
    }))
}

fn multiplicity_args_to_value(args: &MultiplicityArgs) -> Result<Value, ToolError> {
    if let Some(spec) = &args.input_json {
        if args.pvalues.is_some() || args.alpha.is_some() {
            return Err(ToolError::invalid(
                "use either --input-json or --pvalues/--alpha, not both",
            ));
        }
        return load_input_json(spec);
    }
    let pvalues = args
        .pvalues
        .clone()
        .ok_or_else(|| ToolError::invalid("missing required flag --pvalues"))?;
    Ok(json!({"pvalues": pvalues, "alpha": args.alpha.unwrap_or(0.05)}))
}

fn evalue_args_to_value(args: &EvalueCombineArgs) -> Result<Value, ToolError> {
    if let Some(spec) = &args.input_json {
        if args.evalues.is_some() || args.alpha.is_some() {
            return Err(ToolError::invalid(
                "use either --input-json or --evalues/--alpha, not both",
            ));
        }
        return load_input_json(spec);
    }
    let evalues = args
        .evalues
        .clone()
        .ok_or_else(|| ToolError::invalid("missing required flag --evalues"))?;
    let alpha = args.alpha.clone().unwrap_or_else(|| "0.05".to_string());
    Ok(json!({"evalues": evalues, "alpha": alpha}))
}

fn event_counts_args_to_value(args: &EventCountsArgs) -> Result<Value, ToolError> {
    if let Some(spec) = &args.input_json {
        if args.total.is_some()
            || args.a.is_some()
            || args.b.is_some()
            || args.either.is_some()
            || args.discordant.is_some()
        {
            return Err(ToolError::invalid(
                "use either --input-json or --total/--a/--b/--either/--discordant, not both",
            ));
        }
        return load_input_json(spec);
    }
    let total = args
        .total
        .ok_or_else(|| ToolError::invalid("missing required flag --total"))?;
    let a = args
        .a
        .ok_or_else(|| ToolError::invalid("missing required flag --a"))?;
    let b = args
        .b
        .ok_or_else(|| ToolError::invalid("missing required flag --b"))?;
    Ok(json!({
        "total": total,
        "a": a,
        "b": b,
        "either": args.either,
        "discordant": args.discordant,
    }))
}

fn split_pair(text: &str, flag: &str) -> Result<Value, ToolError> {
    let parts: Vec<&str> = text.split(',').collect();
    if parts.len() != 2 {
        return Err(ToolError::invalid(format!(
            "{flag} expects two comma-separated cells: BASELINE,CHANGED"
        )));
    }
    Ok(json!([parts[0].trim(), parts[1].trim()]))
}

fn crossed_effects_args_to_value(args: &CrossedEffectsArgs) -> Result<Value, ToolError> {
    if let Some(spec) = &args.input_json {
        if args.first.is_some() || args.second.is_some() {
            return Err(ToolError::invalid(
                "use either --input-json or --first/--second, not both",
            ));
        }
        return load_input_json(spec);
    }
    let first = args
        .first
        .as_deref()
        .ok_or_else(|| ToolError::invalid("missing required flag --first"))?;
    let second = args
        .second
        .as_deref()
        .ok_or_else(|| ToolError::invalid("missing required flag --second"))?;
    Ok(json!({"first": split_pair(first, "--first")?, "second": split_pair(second, "--second")?}))
}

fn table_probe_args_to_value(args: &TableProbeArgs) -> Result<Value, ToolError> {
    if let Some(spec) = &args.input_json {
        let any_flags = args.left.is_some()
            || !args.left_key.is_empty()
            || args.right.is_some()
            || args.right_key.is_some()
            || !args.missing.is_empty()
            || !args.column_missing.is_empty()
            || !args.right_column_missing.is_empty()
            || args.time.is_some()
            || args.delimiter.is_some();
        if any_flags {
            return Err(ToolError::invalid(
                "use either --input-json or the table flags, not both",
            ));
        }
        let mut value = load_input_json(spec)?;
        let map = value.as_object_mut().ok_or_else(|| {
            ToolError::invalid("--input-json for table-probe must be a JSON object")
        })?;
        if let Some(max_bytes) = args.max_bytes {
            if map.contains_key("max_bytes") {
                return Err(ToolError::invalid(
                    "max_bytes was provided both in --input-json and --max-bytes",
                ));
            }
            map.insert("max_bytes".to_string(), json!(max_bytes));
        }
        return Ok(value);
    }
    let left = args
        .left
        .clone()
        .ok_or_else(|| ToolError::invalid("missing required flag --left"))?;
    let mut map = Map::new();
    map.insert("left".to_string(), json!(left));
    if !args.left_key.is_empty() {
        map.insert("left_key".to_string(), json!(args.left_key));
    }
    if let Some(right) = &args.right {
        map.insert("right".to_string(), json!(right));
    }
    if let Some(right_key) = &args.right_key {
        map.insert("right_key".to_string(), json!(right_key));
    }
    if !args.missing.is_empty() {
        map.insert("missing".to_string(), json!(args.missing));
    }
    if !args.column_missing.is_empty() {
        map.insert("column_missing".to_string(), json!(args.column_missing));
    }
    if !args.right_column_missing.is_empty() {
        map.insert(
            "right_column_missing".to_string(),
            json!(args.right_column_missing),
        );
    }
    if let Some(time) = &args.time {
        map.insert("time".to_string(), json!(time));
    }
    if let Some(delimiter) = &args.delimiter {
        map.insert("delimiter".to_string(), json!(delimiter));
    }
    map.insert(
        "max_bytes".to_string(),
        json!(args.max_bytes.unwrap_or(DEFAULT_MAX_BYTES)),
    );
    Ok(Value::Object(map))
}

fn skill_audit_args_to_value(args: &SkillAuditArgs) -> Result<Value, ToolError> {
    if let Some(spec) = &args.input_json {
        if args.dir.is_some() {
            return Err(ToolError::invalid(
                "use either --input-json or --dir, not both",
            ));
        }
        let mut value = load_input_json(spec)?;
        let map = value.as_object_mut().ok_or_else(|| {
            ToolError::invalid("--input-json for skill-audit must be a JSON object")
        })?;
        if !map.contains_key("skill_dir") {
            if let Some(dir) = map.remove("dir") {
                map.insert("skill_dir".to_string(), dir);
            }
        }
        return Ok(value);
    }
    let dir = args
        .dir
        .clone()
        .ok_or_else(|| ToolError::invalid("missing required flag --dir"))?;
    Ok(json!({"skill_dir": dir}))
}

fn context_pack_args_to_value(args: &ContextPackArgs) -> Result<Value, ToolError> {
    if let Some(spec) = &args.input_json {
        if !args.files.is_empty() || args.budget_bytes.is_some() {
            return Err(ToolError::invalid(
                "use either --input-json or --files/--budget-bytes, not both",
            ));
        }
        let value = load_input_json(spec)?;
        if !value.is_object() {
            return Err(ToolError::invalid(
                "--input-json for context-pack must be a JSON object",
            ));
        }
        return Ok(value);
    }
    if args.files.is_empty() {
        return Err(ToolError::invalid("missing required flag --files"));
    }
    let mut map = Map::new();
    map.insert("files".to_string(), json!(args.files));
    if let Some(budget) = args.budget_bytes {
        map.insert("budget_bytes".to_string(), json!(budget));
    }
    Ok(Value::Object(map))
}

fn split_finding(text: &str) -> Result<Value, ToolError> {
    let Some((claim, evidence)) = text.split_once('=') else {
        return Err(ToolError::invalid(
            "--finding expects CLAIM=EVIDENCE (use --input-json for rich findings)",
        ));
    };
    Ok(json!({"claim": claim.trim(), "evidence": evidence.trim()}))
}

fn handoff_create_args_to_value(args: &HandoffCreateArgs) -> Result<Value, ToolError> {
    if let Some(spec) = &args.input_json {
        let any_flags = args.goal.is_some()
            || !args.constraints.is_empty()
            || !args.findings.is_empty()
            || !args.open_questions.is_empty()
            || !args.next_actions.is_empty()
            || !args.artifacts.is_empty()
            || args.parent.is_some()
            || args.parent_id.is_some();
        if any_flags {
            return Err(ToolError::invalid(
                "use either --input-json or the handoff flags, not both",
            ));
        }
        let value = load_input_json(spec)?;
        let Value::Object(mut map) = value else {
            return Err(ToolError::invalid(
                "--input-json for handoff-create must be a JSON object",
            ));
        };
        if let Some(parent) = map.remove("parent") {
            if map.contains_key("parent_handoff_id") {
                return Err(ToolError::invalid(
                    "provide either parent or parent_handoff_id, not both",
                ));
            }
            let path = parent
                .as_str()
                .ok_or_else(|| ToolError::invalid("parent must be a string path inside --root"))?;
            let parent_id = handoff::verify_parent_handoff_file(&args.root, path)?;
            map.insert("parent_handoff_id".to_string(), json!(parent_id));
        }
        return Ok(Value::Object(map));
    }
    if args.parent.is_some() && args.parent_id.is_some() {
        return Err(ToolError::invalid(
            "use either --parent or --parent-id, not both",
        ));
    }
    let goal = args
        .goal
        .clone()
        .ok_or_else(|| ToolError::invalid("missing required flag --goal (or use --input-json)"))?;
    let mut findings = Vec::with_capacity(args.findings.len());
    for finding in &args.findings {
        findings.push(split_finding(finding)?);
    }
    let parent_handoff_id = if let Some(parent) = &args.parent {
        Some(handoff::verify_parent_handoff_file(&args.root, parent)?)
    } else {
        args.parent_id.clone()
    };
    let mut map = Map::new();
    map.insert("goal".to_string(), json!(goal));
    if !args.constraints.is_empty() {
        map.insert("constraints".to_string(), json!(args.constraints));
    }
    if !findings.is_empty() {
        map.insert("verified_findings".to_string(), json!(findings));
    }
    if !args.open_questions.is_empty() {
        map.insert("open_questions".to_string(), json!(args.open_questions));
    }
    if !args.next_actions.is_empty() {
        map.insert("next_actions".to_string(), json!(args.next_actions));
    }
    if !args.artifacts.is_empty() {
        map.insert("artifacts".to_string(), json!(args.artifacts));
    }
    if let Some(parent_id) = parent_handoff_id {
        map.insert("parent_handoff_id".to_string(), json!(parent_id));
    }
    Ok(Value::Object(map))
}

fn resume_handoff_value(args: &ResumeArgs) -> Result<Value, ToolError> {
    let value = match (&args.handoff, &args.input_json) {
        (Some(path), None) => handoff::read_handoff_file_in_root(&args.root, path)?,
        (None, Some(spec)) => load_input_json(spec)?,
        _ => {
            return Err(ToolError::invalid(
                "provide exactly one of --handoff or --input-json",
            ))
        }
    };
    if !value.is_object() {
        return Err(ToolError::invalid("handoff document must be a JSON object"));
    }
    Ok(json!({"handoff_json": value}))
}

fn emit(envelope: &Value, out: Option<&PathBuf>, force: bool) -> Result<(), ToolError> {
    let text = serde_json::to_string_pretty(envelope)
        .map_err(|err| ToolError::io(format!("unable to serialize result: {err}")))?;
    match out {
        Some(path) => {
            let mut bytes = text.into_bytes();
            bytes.push(b'\n');
            output::write_output_atomic(path, &bytes, force)
        }
        None => {
            println!("{text}");
            Ok(())
        }
    }
}

fn run(cli: Cli) -> Result<(), ToolError> {
    let Cli {
        out,
        force,
        json: _json_output,
        command,
    } = cli;
    let envelope = match command {
        Command::Mcp(args) => {
            if out.is_some() {
                return Err(ToolError::invalid(
                    "--out is not supported by the mcp subcommand",
                ));
            }
            let mut state = mcp::McpState::new(&args.root, args.max_bytes)?;
            if let Some(library) = &args.library {
                state = state.with_library(library)?;
            }
            eprintln!(
                "organon mcp {}: serving newline-delimited JSON-RPC 2.0 on stdio (sandbox root configured, max_bytes={})",
                organon_core::VERSION,
                args.max_bytes
            );
            let stdin = std::io::stdin();
            let stdout = std::io::stdout();
            let code = mcp::run_stdio(&mut state, stdin.lock(), stdout.lock());
            if code != 0 {
                std::process::exit(code);
            }
            return Ok(());
        }
        Command::EvalStats { command } => match command {
            EvalStatsCommand::Reliability(args) => {
                tools::eval_stats("reliability", &reliability_args_to_value(&args)?)?
            }
            EvalStatsCommand::JudgeCalibration(args) => {
                tools::eval_stats("judge-calibration", &judge_args_to_value(&args)?)?
            }
            EvalStatsCommand::Multiplicity(args) => {
                tools::eval_stats("multiplicity", &multiplicity_args_to_value(&args)?)?
            }
            EvalStatsCommand::EvalueCombine(args) => {
                tools::eval_stats("evalue-combine", &evalue_args_to_value(&args)?)?
            }
        },
        Command::TwoByTwo { command } => match command {
            TwoByTwoCommand::EventCounts(args) => {
                tools::two_by_two("event-counts", &event_counts_args_to_value(&args)?)?
            }
            TwoByTwoCommand::CrossedEffects(args) => {
                tools::two_by_two("crossed-effects", &crossed_effects_args_to_value(&args)?)?
            }
        },
        Command::TableProbe(args) => {
            let value = table_probe_args_to_value(&args)?;
            tools::table_probe(&value, &args.root, None)?
        }
        Command::SkillAudit(args) => {
            let value = skill_audit_args_to_value(&args)?;
            tools::skill_audit(&value, &args.root)?
        }
        Command::ContextPack(args) => {
            let value = context_pack_args_to_value(&args)?;
            tools::context_pack(&value, &args.root)?
        }
        Command::HandoffCreate(args) => {
            let value = handoff_create_args_to_value(&args)?;
            tools::handoff_create(&value, &args.root)?
        }
        Command::Resume(args) => {
            let value = resume_handoff_value(&args)?;
            tools::resume(&value, &args.root)?
        }
        Command::Runtime(args) => {
            match args.command {
                RuntimeCommand::Run(run_args) => {
                    let (policy_value, plan_value) = resolve_runtime_inputs(&run_args)?;
                    let policy = runtime::RuntimePolicy::parse(&policy_value)?;
                    let plan = runtime::parse_plan(&plan_value)?;
                    let envelope = runtime::run_batch(&policy, &run_args.root, &plan)?;
                    emit(&envelope, out.as_ref(), force)?;
                }
                RuntimeCommand::Session(session_args) => {
                    if out.is_some() {
                        return Err(ToolError::invalid(
                            "--out is not supported by the runtime session subcommand",
                        ));
                    }
                    let policy_value =
                        runtime_policy_from_args(&session_args.policy, &session_args.policy_json)?;
                    let policy = runtime::RuntimePolicy::parse(&policy_value)?;
                    let mut session = runtime::RuntimeSession::new(policy, &session_args.root)?;
                    eprintln!(
                        "organon runtime session {}: serving newline-delimited JSON on stdio (sandbox root configured, max_steps={}, on_deny={})",
                        organon_core::VERSION,
                        session.policy().max_steps,
                        session.policy().on_deny.as_str()
                    );
                    let stdin = std::io::stdin();
                    let stdout = std::io::stdout();
                    let code =
                        runtime::run_session_stdio(&mut session, stdin.lock(), stdout.lock());
                    if code != 0 {
                        std::process::exit(code);
                    }
                }
            }
            return Ok(());
        }
        Command::RuntimeVerify(args) => {
            let document = load_json_document(&args.trace_json, "--trace-json")?;
            if !args.re_execute
                && (args.policy.is_some()
                    || args.policy_json.is_some()
                    || args.plan.is_some()
                    || args.plan_json.is_some())
            {
                return Err(ToolError::invalid(
                    "--policy/--plan are only used together with --re-execute",
                ));
            }
            let replay = if args.re_execute {
                let policy_flag = args.policy.is_some() || args.policy_json.is_some();
                let plan_flag = args.plan.is_some() || args.plan_json.is_some();
                let policy_value = if policy_flag {
                    runtime_policy_from_args(&args.policy, &args.policy_json)?
                } else {
                    document.get("policy").cloned().ok_or_else(|| {
                        ToolError::invalid(
                            "--re-execute requires --policy/--policy-json or a 'policy' field in --trace-json",
                        )
                    })?
                };
                let plan_value = if plan_flag {
                    runtime_plan_from_args(&args.plan, &args.plan_json)?
                } else {
                    document.get("plan").cloned().ok_or_else(|| {
                        ToolError::invalid(
                            "--re-execute requires --plan/--plan-json or a 'plan' field in --trace-json",
                        )
                    })?
                };
                Some((policy_value, plan_value))
            } else {
                None
            };
            let envelope = match &replay {
                Some((policy_value, plan_value)) => runtime_verify::verify_command(
                    &document,
                    args.expected_head.as_deref(),
                    Some((policy_value, plan_value, args.root.as_path())),
                )?,
                None => {
                    runtime_verify::verify_command(&document, args.expected_head.as_deref(), None)?
                }
            };
            emit(&envelope, out.as_ref(), force)?;
            return Ok(());
        }
        Command::Hub(args) => execute_hub_command(args)?,
        Command::Export(args) => execute_export(args)?,
        Command::PublishGithub(args) => execute_publish_github(args)?,
        Command::Ui(args) => {
            execute_ui(args, out.is_some())?;
            return Ok(());
        }
    };
    emit(&envelope, out.as_ref(), force)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(2)
        }
    }
}
