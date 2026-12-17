#![forbid(unsafe_code)]
//! `organon` command line interface.
//!
//! Human-friendly flags are translated into the same canonical JSON
//! arguments used by the MCP server, so `organon <tool>` and
//! `organon mcp` produce identical SHA-256 receipts for identical inputs.

use clap::{Args, Parser, Subcommand};
use organon_core::{
    handoff, mcp, output, runtime, runtime_verify, tools, ToolError, DEFAULT_MAX_BYTES,
};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::process::ExitCode;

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
