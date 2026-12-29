//! Synchronous MCP stdio server: newline-delimited JSON-RPC 2.0 over
//! stdin/stdout.
//!
//! Protocol rules enforced here:
//!
//! * Only protocol JSON messages are ever written to stdout. Diagnostics go
//!   to stderr (`eprintln!` in `run_stdio`).
//! * Messages without an `id` (notifications, e.g. `notifications/initialized`)
//!   never receive a response.
//! * `initialize` echoes a requested protocol version from the supported set
//!   (`2024-11-05`, `2025-03-26`, `2025-06-18`, `2025-11-25`) and otherwise
//!   answers `2025-06-18`.
//! * JSON-RPC errors: `-32700` parse error (id null), `-32600` invalid
//!   request, `-32601` method not found, `-32602` invalid params / unknown
//!   tool. Tool execution failures (validation, sandbox, limits, missing
//!   files) are tool results with `isError: true`, not protocol errors.
//! * The handler is factored into `handle_line` so the whole loop can be
//!   unit-tested without spawning processes.

use crate::hub_types::{HubContext, TargetSpec};
use crate::table_probe::canonical_root;
use crate::{tools, ToolError, VERSION};
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;

/// Protocol versions this server can negotiate during the `initialize`
/// handshake, newest first.
pub const SUPPORTED_PROTOCOL_VERSIONS: [&str; 4] =
    ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// Fallback protocol version when the client requests something unknown.
pub const DEFAULT_PROTOCOL_VERSION: &str = "2025-06-18";

/// Server state: the sandbox root, the skill library root and the server-side byte cap.
///
/// `library` defaults to `root` so `organon mcp --root <library>` works without
/// extra flags; callers that keep skills elsewhere point `library` at them with
/// [`McpState::with_library`].
#[derive(Debug, Clone)]
pub struct McpState {
    pub root: std::path::PathBuf,
    pub library: std::path::PathBuf,
    pub max_bytes: u64,
}

impl McpState {
    pub fn new(root: &Path, max_bytes: u64) -> Result<Self, ToolError> {
        let canonical = canonical_root(root)?;
        Ok(Self {
            library: canonical.clone(),
            root: canonical,
            max_bytes,
        })
    }

    /// Point the read-only skill library tools at a directory other than `root`.
    pub fn with_library(mut self, library: &Path) -> Result<Self, ToolError> {
        self.library = canonical_root(library)?;
        Ok(self)
    }
}

struct RpcError {
    code: i64,
    message: String,
}

fn invalid_params(message: impl Into<String>) -> RpcError {
    RpcError {
        code: -32602,
        message: message.into(),
    }
}

fn result_response(id: Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

fn error_response(id: Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

fn initialize_result(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    let version = match requested {
        Some(version) if SUPPORTED_PROTOCOL_VERSIONS.contains(&version) => version,
        _ => DEFAULT_PROTOCOL_VERSION,
    };
    json!({
        "protocolVersion": version,
        "capabilities": {"tools": {"listChanged": false}},
        "serverInfo": {"name": "organon-mcp", "version": VERSION},
    })
}

/// Tool definitions advertised by `tools/list`.
pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "organon_eval_stats",
            "description": "Evaluation statistics with exact-rational and exact-decimal decisions, returned inside a SHA-256 receipt envelope. Modes: 'reliability' (n, k, c, optional alpha; or cases for a batch) reports unbiased pass@k, plug-in pass^k, all-k without replacement and the Wilson interval; 'judge-calibration' (flagged, total, tp, fn, tn, fp, optional alpha); 'multiplicity' (pvalues, optional alpha) reports Holm-Bonferroni and Benjamini-Hochberg decisions; 'evalue-combine' (evalues as decimal strings or numbers, optional alpha) reports the exact product and average.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": {
                        "type": "string",
                        "enum": ["reliability", "judge-calibration", "multiplicity", "evalue-combine"],
                        "description": "Which evaluation statistic to compute."
                    },
                    "n": {"type": "integer", "minimum": 1, "description": "Trials for reliability."},
                    "k": {"type": "integer", "minimum": 1, "description": "Sample size k for reliability."},
                    "c": {"type": "integer", "minimum": 0, "description": "Successes for reliability."},
                    "alpha": {"type": "number", "exclusiveMinimum": 0, "exclusiveMaximum": 1, "description": "Significance level (default 0.05)."},
                    "flagged": {"type": "integer", "minimum": 0},
                    "total": {"type": "integer", "minimum": 1},
                    "tp": {"type": "integer", "minimum": 0},
                    "fn": {"type": "integer", "minimum": 0},
                    "tn": {"type": "integer", "minimum": 0},
                    "fp": {"type": "integer", "minimum": 0},
                    "pvalues": {"type": "array", "items": {"type": "number", "minimum": 0, "maximum": 1}, "minItems": 1},
                    "evalues": {"type": "array", "items": {"anyOf": [{"type": "number"}, {"type": "string"}]}, "minItems": 1},
                    "cases": {"type": "array", "items": {"type": "object"}, "minItems": 1, "description": "Batch of reliability cases; each item accepts n, k, c and optional alpha."}
                },
                "required": ["mode"],
                "additionalProperties": false
            }
        },
        {
            "name": "organon_two_by_two",
            "description": "Exact two-by-two calculations without floating point. Mode 'event-counts' (total, a, b, optional either and discordant) returns sharp overlap bounds and witness tables; mode 'crossed-effects' (first and second, each [baseline, changed] with fraction/decimal strings, numbers or null for unobserved cells) returns exact rational contrasts.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": {"type": "string", "enum": ["event-counts", "crossed-effects"]},
                    "total": {"type": "integer", "minimum": 0, "description": "Common population size for event-counts."},
                    "a": {"type": "integer", "minimum": 0},
                    "b": {"type": "integer", "minimum": 0},
                    "either": {"anyOf": [{"type": "integer", "minimum": 0}, {"type": "null"}]},
                    "discordant": {"anyOf": [{"type": "integer", "minimum": 0}, {"type": "null"}]},
                    "first": {
                        "type": "array",
                        "minItems": 2,
                        "maxItems": 2,
                        "items": {"anyOf": [{"type": "string"}, {"type": "number"}, {"type": "null"}]},
                        "description": "First factor as [baseline, changed]."
                    },
                    "second": {
                        "type": "array",
                        "minItems": 2,
                        "maxItems": 2,
                        "items": {"anyOf": [{"type": "string"}, {"type": "number"}, {"type": "null"}]},
                        "description": "Second factor as [baseline, changed]."
                    }
                },
                "required": ["mode"],
                "additionalProperties": false
            }
        },
        {
            "name": "organon_table_probe",
            "description": "Streaming CSV/TSV key audit and join-size predictor confined to the server's sandbox root. Returns rows, missing_by_column_and_marker, key uniqueness, optional ISO time ranges and join cardinalities inside a content-addressed SHA-256 receipt envelope. Paths are relative to the server root; '..' traversal, symlink escapes, non-regular files and files over max_bytes are rejected.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "left": {"type": "string", "description": "Left table path relative to the server sandbox root."},
                    "left_key": {"type": "array", "items": {"type": "string"}, "description": "Key columns for the left table; composite key order matters."},
                    "right": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "Optional right table path relative to the server sandbox root."},
                    "right_key": {"type": "array", "items": {"type": "string"}, "description": "Right key columns; defaults to left_key and must have the same length."},
                    "missing": {"type": "array", "items": {"type": "string"}, "description": "Exact cell values treated as missing in both tables; empty cells always count."},
                    "column_missing": {"type": "array", "items": {"type": "string"}, "description": "Left-side COLUMN=VALUE missing markers."},
                    "right_column_missing": {"type": "array", "items": {"type": "string"}, "description": "Right-side COLUMN=VALUE missing markers."},
                    "time": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "Left ISO time column to range-check."},
                    "delimiter": {"type": "string", "enum": ["comma", "tab"], "description": "Delimiter override; defaults by filename (.tsv/.tab use tab)."},
                    "max_bytes": {"type": "integer", "minimum": 0, "description": "Per-file byte cap; may tighten but not exceed the server cap."}
                },
                "required": ["left"],
                "additionalProperties": false
            }
        },
        {
            "name": "organon_skill_audit",
            "description": "Mechanical audit of one skill directory inside the server's sandbox root: SKILL.md frontmatter (kebab-case name matching the folder name, non-empty description), LICENSE presence, allowed top-level entries (evals/ is reported as a publish-boundary finding), and local Markdown links in SKILL.md outside fenced code blocks. Returns checks, findings with line numbers, a content-addressed skill_tree_sha256 and a SHA-256 receipt envelope.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "skill_dir": {"type": "string", "description": "Skill directory path relative to the server sandbox root."}
                },
                "required": ["skill_dir"],
                "additionalProperties": false
            }
        },
        {
            "name": "organon_context_pack",
            "description": "Pack selected workspace text files into a budget-limited context bundle with explicit accounting of every omitted or truncated byte. Paths are relative to the server sandbox root; absolute paths, '..' escapes, symlink escapes, non-regular files and files over 4 MiB are rejected. Files are deduplicated and sorted by normalized relative POSIX path; budget_bytes bounds included content bytes only. Returns files (full/truncated entries with content and SHA-256), unpacked entries (omitted_budget or skipped_non_utf8 with full byte size and SHA-256), counts, a non-circular packet_id and a SHA-256 receipt envelope.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "files": {
                        "type": "array",
                        "items": {"type": "string"},
                        "minItems": 1,
                        "maxItems": 512,
                        "description": "Candidate file paths relative to the server sandbox root."
                    },
                    "budget_bytes": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 16777216,
                        "default": 65536,
                        "description": "Maximum total included content bytes (default 65536, max 16777216)."
                    }
                },
                "required": ["files"],
                "additionalProperties": false
            }
        },
        {
            "name": "organon_handoff_create",
            "description": "Create a content-addressed research handoff that separates verified findings (claim plus evidence pointer) from open questions and next actions, pins workspace artifacts by SHA-256 and links to an optional parent handoff_id. Artifact paths are relative to the server sandbox root; absolute paths, traversal and symlink escapes are rejected. Returns the handoff core, handoff_id = SHA-256(canonical core), a Markdown briefing and a SHA-256 receipt envelope.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "goal": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 4000,
                        "description": "Non-blank research goal (max 4000 characters)."
                    },
                    "constraints": {
                        "type": "array",
                        "items": {"type": "string"},
                        "maxItems": 200,
                        "description": "Constraints that bound the work."
                    },
                    "verified_findings": {
                        "type": "array",
                        "maxItems": 200,
                        "description": "Claims backed by a concrete evidence pointer.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "claim": {"type": "string", "minLength": 1},
                                "evidence": {"type": "string", "minLength": 1}
                            },
                            "required": ["claim", "evidence"],
                            "additionalProperties": false
                        }
                    },
                    "open_questions": {
                        "type": "array",
                        "items": {"type": "string"},
                        "maxItems": 200
                    },
                    "next_actions": {
                        "type": "array",
                        "items": {"type": "string"},
                        "maxItems": 200
                    },
                    "artifacts": {
                        "type": "array",
                        "items": {"type": "string"},
                        "maxItems": 200,
                        "description": "Workspace artifact paths relative to the server sandbox root."
                    },
                    "parent_handoff_id": {
                        "anyOf": [
                            {"type": "string", "pattern": "^[0-9a-f]{64}$"},
                            {"type": "null"}
                        ],
                        "description": "Optional parent handoff id (64 lowercase hex)."
                    }
                },
                "required": ["goal"],
                "additionalProperties": false
            }
        },
        {
            "name": "organon_resume",
            "description": "Verify a handoff document's handoff_id (rejecting tampered goals, findings or artifact pins) and check every pinned artifact against the server sandbox root by streaming SHA-256. Returns status 'clean' or 'drifted' with counts, changed entries (pinned and current digests), missing paths, blocked entries (sandbox_escape, not_regular_file, unreadable), the handoff goal and next_actions, guidance and a SHA-256 receipt envelope. handoff_json accepts the handoff result object (core plus handoff_id, with or without markdown) or a full {result: {...}} envelope.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "handoff_json": {
                        "type": "object",
                        "description": "Handoff document: result object with handoff_id, or full envelope with a result object."
                    }
                },
                "required": ["handoff_json"],
                "additionalProperties": false
            }
        },
        {
            "name": "organon_search_skills",
            "description": "Read-only search of the skill library by name, description and SKILL.md body. Returns ranked matches with heuristic token estimates (SKILL.md bytes / 4) inside a SHA-256 receipt envelope. Does not modify any files.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {"type": "string", "default": "", "description": "Search words; an empty query lists library skills in name order."},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": 10, "description": "Maximum results to return (1..=50, default 10)."}
                },
                "required": [],
                "additionalProperties": false
            }
        },
        {
            "name": "organon_get_skill",
            "description": "Read-only fetch of one library skill's SKILL.md content (UTF-8, byte-capped on a character boundary) and its references/ file list. Names with path separators, traversal or hidden prefixes are rejected inside the sandboxed library root. Returns a SHA-256 receipt envelope.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {"type": "string", "minLength": 1, "description": "Skill directory name or frontmatter name inside the library."},
                    "max_bytes": {"type": "integer", "minimum": 1, "maximum": 262144, "default": 65536, "description": "Maximum SKILL.md bytes to return (default 65536, capped at 262144)."}
                },
                "required": ["name"],
                "additionalProperties": false
            }
        },
        {
            "name": "organon_hub_matrix",
            "description": "Read-only hub matrix across the configured skill library and target harnesses: library digests, mounted skills per target, link topology, conflicts and summary counts, inside a SHA-256 receipt envelope. Does not modify targets or files.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "required": [],
                "additionalProperties": false
            }
        }
    ])
}

fn load_saved_targets(path: &Path) -> Option<Vec<TargetSpec>> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let array = value
        .get("targets")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| value.as_array().cloned())?;
    Some(
        array
            .into_iter()
            .filter_map(|item| serde_json::from_value(item).ok())
            .collect(),
    )
}

fn hub_context_for(state: &McpState) -> HubContext {
    let workspace = state.root.clone();
    let targets_file = workspace.join(".organon").join("targets.json");
    let targets = load_saved_targets(&targets_file)
        .unwrap_or_else(|| crate::hub::discover_targets(&workspace));
    HubContext::new(state.library.clone(), workspace, targets)
}

fn reject_unknown_arguments(args: &Value, allowed: &[&str]) -> Result<(), ToolError> {
    let object = args
        .as_object()
        .ok_or_else(|| ToolError::invalid("arguments must be a JSON object"))?;
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(ToolError::invalid(format!("unknown argument: {key}")));
        }
    }
    Ok(())
}

fn run_search_skills(state: &McpState, args: &Value) -> Result<Value, ToolError> {
    reject_unknown_arguments(args, &["query", "limit"])?;
    let query = match args.get("query") {
        None | Some(Value::Null) => "",
        Some(Value::String(text)) => text.as_str(),
        Some(_) => return Err(ToolError::invalid("query must be a string")),
    };
    let limit = match args.get("limit") {
        None | Some(Value::Null) => 10usize,
        Some(value) => {
            let number = value
                .as_i64()
                .ok_or_else(|| ToolError::invalid("limit must be an integer between 1 and 50"))?;
            if !(1..=50).contains(&number) {
                return Err(ToolError::invalid(
                    "limit must be an integer between 1 and 50",
                ));
            }
            number as usize
        }
    };
    let ctx = hub_context_for(state);
    let result = crate::compiler::search_skills(&ctx, query, limit)?;
    let input = json!({"query": query, "limit": limit});
    Ok(crate::receipt::finish("search-skills", &input, result))
}

fn run_get_skill(state: &McpState, args: &Value) -> Result<Value, ToolError> {
    reject_unknown_arguments(args, &["name", "max_bytes"])?;
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ToolError::invalid("name must be a non-empty string"))?;
    let max_bytes = match args.get("max_bytes") {
        None | Some(Value::Null) => crate::compiler::DEFAULT_SKILL_CONTENT_BYTES,
        Some(value) => {
            let number = value
                .as_i64()
                .ok_or_else(|| ToolError::invalid("max_bytes must be a positive integer"))?;
            if number < 1 || number as u64 > crate::compiler::MAX_SKILL_CONTENT_BYTES as u64 {
                return Err(ToolError::invalid(format!(
                    "max_bytes must be between 1 and {}",
                    crate::compiler::MAX_SKILL_CONTENT_BYTES
                )));
            }
            number as usize
        }
    };
    let ctx = hub_context_for(state);
    let result = crate::compiler::get_skill_content(&ctx, name, max_bytes)?;
    let input = json!({"name": name, "max_bytes": max_bytes});
    Ok(crate::receipt::finish("get-skill", &input, result))
}

fn run_hub_matrix(state: &McpState, args: &Value) -> Result<Value, ToolError> {
    reject_unknown_arguments(args, &[])?;
    let ctx = hub_context_for(state);
    let matrix = crate::hub::matrix(&ctx)?;
    Ok(crate::receipt::finish("hub-matrix", &json!({}), matrix))
}

enum ToolRoute {
    Registry(&'static str),
    SearchSkills,
    GetSkill,
    HubMatrix,
}

fn call_tool(state: &McpState, params: &Value) -> Result<Value, RpcError> {
    let params_object = params
        .as_object()
        .ok_or_else(|| invalid_params("params must be an object"))?;
    let name = params_object
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid_params("params.name must be a string"))?;
    let empty = Map::new();
    let arguments = match params_object.get("arguments") {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(map)) => map,
        Some(_) => return Err(invalid_params("params.arguments must be an object")),
    };

    let route = match name {
        "organon_eval_stats" => ToolRoute::Registry("eval-stats"),
        "organon_two_by_two" => ToolRoute::Registry("two-by-two"),
        "organon_table_probe" => ToolRoute::Registry("table-probe"),
        "organon_skill_audit" => ToolRoute::Registry("skill-audit"),
        "organon_context_pack" => ToolRoute::Registry("context-pack"),
        "organon_handoff_create" => ToolRoute::Registry("handoff-create"),
        "organon_resume" => ToolRoute::Registry("resume"),
        "organon_search_skills" => ToolRoute::SearchSkills,
        "organon_get_skill" => ToolRoute::GetSkill,
        "organon_hub_matrix" => ToolRoute::HubMatrix,
        other => {
            return Err(RpcError {
                code: -32602,
                message: format!("Unknown tool: {other}"),
            })
        }
    };
    let arguments_value = Value::Object(arguments.clone());
    let outcome: Result<Value, ToolError> = match route {
        ToolRoute::Registry(registry_name) => tools::execute_named_tool_with_table_cap(
            registry_name,
            &arguments_value,
            &state.root,
            Some(state.max_bytes),
        ),
        ToolRoute::SearchSkills => run_search_skills(state, &arguments_value),
        ToolRoute::GetSkill => run_get_skill(state, &arguments_value),
        ToolRoute::HubMatrix => run_hub_matrix(state, &arguments_value),
    };

    Ok(match outcome {
        Ok(envelope) => json!({
            "content": [{"type": "text", "text": envelope.to_string()}],
            "isError": false,
        }),
        Err(error) => tool_error_result(&error),
    })
}

fn tool_error_result(error: &ToolError) -> Value {
    let body = json!({"error": {"code": error.code, "message": error.message}});
    json!({
        "content": [{"type": "text", "text": body.to_string()}],
        "isError": true,
    })
}

/// Handle one input line and return the optional response line (no trailing
/// newline). Notifications and blank lines return `None`.
pub fn handle_line(state: &mut McpState, line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let value: Value = match serde_json::from_str(trimmed) {
        Ok(value) => value,
        Err(_) => return Some(error_response(Value::Null, -32700, "Parse error")),
    };
    let Some(object) = value.as_object() else {
        return Some(error_response(Value::Null, -32600, "Invalid Request"));
    };
    // JSON-RPC notifications (no `id` member) never receive a response.
    let id = object.get("id")?.clone();
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        return Some(error_response(
            id,
            -32600,
            "Invalid Request: method must be a string",
        ));
    };
    if method.starts_with("notifications/") {
        return None;
    }
    let params = object.get("params").cloned().unwrap_or(Value::Null);
    match method {
        "initialize" => Some(result_response(id, initialize_result(&params))),
        "ping" => Some(result_response(id, json!({}))),
        "tools/list" => Some(result_response(id, json!({"tools": tool_definitions()}))),
        "tools/call" => match call_tool(state, &params) {
            Ok(result) => Some(result_response(id, result)),
            Err(error) => Some(error_response(id, error.code, &error.message)),
        },
        other => Some(error_response(
            id,
            -32601,
            &format!("Method not found: {other}"),
        )),
    }
}

/// Run the blocking stdio loop until EOF. Only newline-delimited JSON-RPC
/// responses are written to stdout; diagnostics go to stderr.
pub fn run_stdio<R: Read, W: Write>(state: &mut McpState, input: R, output: W) -> i32 {
    let mut reader = BufReader::new(input);
    let mut writer = output;
    let mut buffer: Vec<u8> = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) => return 0,
            Ok(_) => {
                let response = match std::str::from_utf8(&buffer) {
                    Ok(text) => handle_line(state, text),
                    Err(_) => Some(error_response(Value::Null, -32700, "Parse error")),
                };
                if let Some(response) = response {
                    let write_result = writer
                        .write_all(response.as_bytes())
                        .and_then(|_| writer.write_all(b"\n"))
                        .and_then(|_| writer.flush());
                    if let Err(error) = write_result {
                        eprintln!("organon mcp: unable to write response: {error}");
                        return 1;
                    }
                }
            }
            Err(error) => {
                eprintln!("organon mcp: unable to read request: {error}");
                return 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEFAULT_MAX_BYTES;
    use std::fs;
    use std::path::PathBuf;

    fn state(root: &Path) -> McpState {
        McpState::new(root, DEFAULT_MAX_BYTES).unwrap()
    }

    fn request(state: &mut McpState, id: impl Into<Value>, method: &str, params: Value) -> Value {
        let line = json!({"jsonrpc": "2.0", "id": id.into(), "method": method, "params": params})
            .to_string();
        let response = handle_line(state, &line).expect("request must produce a response");
        assert!(
            !response.contains('\n'),
            "responses must be single-line JSON"
        );
        serde_json::from_str(&response).unwrap()
    }

    fn call_tool_args(state: &mut McpState, name: &str, arguments: Value) -> Value {
        request(
            state,
            7,
            "tools/call",
            json!({"name": name, "arguments": arguments}),
        )
    }

    fn envelope_from(response: &Value) -> Value {
        assert_eq!(
            response["result"]["isError"], false,
            "unexpected tool error: {response}"
        );
        let text = response["result"]["content"][0]["text"].as_str().unwrap();
        serde_json::from_str(text).unwrap()
    }

    fn error_from(response: &Value) -> Value {
        assert_eq!(
            response["result"]["isError"], true,
            "expected tool error: {response}"
        );
        let text = response["result"]["content"][0]["text"].as_str().unwrap();
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn initialize_echoes_supported_versions_and_notifications_are_silent() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = state(dir.path());
        for version in ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"] {
            let response = request(
                &mut state,
                1,
                "initialize",
                json!({"protocolVersion": version}),
            );
            assert_eq!(response["jsonrpc"], "2.0");
            assert_eq!(response["id"], 1);
            assert_eq!(response["result"]["protocolVersion"], version);
            assert_eq!(
                response["result"]["capabilities"]["tools"]["listChanged"],
                false
            );
            assert_eq!(response["result"]["serverInfo"]["name"], "organon-mcp");
            assert_eq!(response["result"]["serverInfo"]["version"], VERSION);
        }
        let fallback = request(
            &mut state,
            "abc",
            "initialize",
            json!({"protocolVersion": "2099-01-01"}),
        );
        assert_eq!(
            fallback["result"]["protocolVersion"],
            DEFAULT_PROTOCOL_VERSION
        );
        assert_eq!(fallback["id"], "abc");
        let missing = request(&mut state, 2, "initialize", json!({}));
        assert_eq!(
            missing["result"]["protocolVersion"],
            DEFAULT_PROTOCOL_VERSION
        );

        // Notifications never produce output, even with unknown methods.
        assert_eq!(
            handle_line(
                &mut state,
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
            ),
            None
        );
        assert_eq!(
            handle_line(
                &mut state,
                r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{}}"#
            ),
            None
        );
        assert_eq!(
            handle_line(&mut state, r#"{"jsonrpc":"2.0","method":"anything/else"}"#),
            None
        );
        assert_eq!(handle_line(&mut state, "   "), None);

        let pong = request(&mut state, 3, "ping", json!({}));
        assert_eq!(pong["result"], json!({}));
    }

    #[test]
    fn tools_list_and_tool_calls_return_receipt_envelopes() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = state(dir.path());
        let listed = request(&mut state, 1, "tools/list", json!({}));
        let tools = listed["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            vec![
                "organon_eval_stats",
                "organon_two_by_two",
                "organon_table_probe",
                "organon_skill_audit",
                "organon_context_pack",
                "organon_handoff_create",
                "organon_resume",
                "organon_search_skills",
                "organon_get_skill",
                "organon_hub_matrix"
            ]
        );
        for tool in tools {
            assert_eq!(tool["inputSchema"]["type"], "object");
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
            assert!(tool["description"].as_str().unwrap().len() > 20);
        }

        let reliability = envelope_from(&call_tool_args(
            &mut state,
            "organon_eval_stats",
            json!({"mode": "reliability", "n": 10, "k": 1, "c": 6}),
        ));
        assert_eq!(reliability["tool"], "eval-stats.reliability");
        assert_eq!(reliability["result"]["pass_at_k_unbiased"]["exact"], "3/5");
        // Same canonical input as the CLI/shared layer produces the same receipt.
        let direct = tools::eval_stats("reliability", &json!({"n": 10, "k": 1, "c": 6})).unwrap();
        assert_eq!(reliability, direct);

        let multiplicity = envelope_from(&call_tool_args(
            &mut state,
            "organon_eval_stats",
            json!({"mode": "multiplicity", "pvalues": [0.01, 0.04, 0.03]}),
        ));
        assert_eq!(multiplicity["result"]["holm_rejected_count"], 1);
        assert_eq!(multiplicity["result"]["bh_rejected_count"], 3);

        let evalue = envelope_from(&call_tool_args(
            &mut state,
            "organon_eval_stats",
            json!({"mode": "evalue-combine", "evalues": ["2.0", "10.0"]}),
        ));
        assert_eq!(
            evalue["result"]["sequential_or_independent_product"]["e_product"],
            20.0
        );
        assert_eq!(
            evalue["result"]["sequential_or_independent_product"]["reject"],
            true
        );

        let events = envelope_from(&call_tool_args(
            &mut state,
            "organon_two_by_two",
            json!({"mode": "event-counts", "total": 100, "a": 40, "b": 30, "either": 55}),
        ));
        assert_eq!(events["result"]["both_range"], json!([15, 15]));

        let crossed = envelope_from(&call_tool_args(
            &mut state,
            "organon_two_by_two",
            json!({"mode": "crossed-effects", "first": ["1/2", "3/4"], "second": ["1/2", "1"]}),
        ));
        assert_eq!(crossed["result"]["additive_interaction"], "1/4");
    }

    #[test]
    fn protocol_and_tool_errors_are_reported_without_killing_the_loop() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = state(dir.path());

        // Parse error: -32700, id null, and the handler keeps working afterwards.
        let parse_error: Value =
            serde_json::from_str(&handle_line(&mut state, "{not json").unwrap()).unwrap();
        assert_eq!(parse_error["id"], Value::Null);
        assert_eq!(parse_error["error"]["code"], -32700);
        let after = request(&mut state, 1, "ping", json!({}));
        assert_eq!(after["result"], json!({}));

        // Non-object JSON request.
        let invalid: Value =
            serde_json::from_str(&handle_line(&mut state, "[1,2,3]").unwrap()).unwrap();
        assert_eq!(invalid["error"]["code"], -32600);

        // Unknown method -> -32601.
        let unknown_method = request(&mut state, 2, "resources/list", json!({}));
        assert_eq!(unknown_method["error"]["code"], -32601);
        assert!(unknown_method["error"]["message"]
            .as_str()
            .unwrap()
            .contains("resources/list"));

        // Unknown tool -> -32602.
        let unknown_tool = call_tool_args(&mut state, "organon_nope", json!({}));
        assert_eq!(unknown_tool["error"]["code"], -32602);
        assert!(unknown_tool["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Unknown tool"));

        // Missing arguments object pieces -> -32602.
        let bad_params = request(&mut state, 3, "tools/call", json!({"arguments": {}}));
        assert_eq!(bad_params["error"]["code"], -32602);
        let bad_arguments = request(
            &mut state,
            4,
            "tools/call",
            json!({"name": "organon_eval_stats", "arguments": []}),
        );
        assert_eq!(bad_arguments["error"]["code"], -32602);

        // Tool-level validation errors -> isError true, not protocol errors.
        let missing_mode = call_tool_args(&mut state, "organon_eval_stats", json!({"n": 10}));
        assert_eq!(missing_mode["result"]["isError"], true);
        assert_eq!(missing_mode["result"]["content"][0]["type"], "text");
        let invalid_counts = call_tool_args(
            &mut state,
            "organon_eval_stats",
            json!({"mode": "reliability", "n": 10, "k": 1, "c": 11}),
        );
        let body = error_from(&invalid_counts);
        assert_eq!(body["error"]["code"], "invalid_input");
        let unknown_arg = call_tool_args(
            &mut state,
            "organon_two_by_two",
            json!({"mode": "event-counts", "total": 10, "a": 1, "b": 1, "bogus": 2}),
        );
        assert_eq!(error_from(&unknown_arg)["error"]["code"], "invalid_input");
    }

    #[test]
    fn sandbox_is_enforced_for_table_probe_and_skill_audit_over_mcp() {
        let outer = tempfile::tempdir().unwrap();
        let root: PathBuf = outer.path().join("root");
        fs::create_dir_all(root.join("skills/demo/references")).unwrap();
        fs::write(outer.path().join("outside.csv"), "id\na\n").unwrap();
        fs::write(root.join("left.csv"), "id,value\na,1\na,2\n").unwrap();
        fs::write(
            root.join("skills/demo/SKILL.md"),
            "---\nname: demo\ndescription: Demo\n---\n\n[guide](references/guide.md)\n",
        )
        .unwrap();
        fs::write(root.join("skills/demo/LICENSE"), "MIT\n").unwrap();
        fs::write(root.join("skills/demo/references/guide.md"), "# Guide\n").unwrap();

        let mut state = state(&root);

        let ok_probe = envelope_from(&call_tool_args(
            &mut state,
            "organon_table_probe",
            json!({"left": "left.csv", "left_key": ["id"]}),
        ));
        assert_eq!(ok_probe["result"]["left"]["rows"], 2);
        assert_eq!(ok_probe["result"]["left"]["key"]["repeated_keys"], 1);

        let traversal = call_tool_args(
            &mut state,
            "organon_table_probe",
            json!({"left": "../outside.csv"}),
        );
        let body = error_from(&traversal);
        assert_eq!(body["error"]["code"], "sandbox_violation");

        let outside_absolute = outer.path().join("outside.csv");
        let absolute = call_tool_args(
            &mut state,
            "organon_table_probe",
            json!({"left": outside_absolute.to_string_lossy()}),
        );
        assert_eq!(error_from(&absolute)["error"]["code"], "sandbox_violation");

        let missing = call_tool_args(
            &mut state,
            "organon_table_probe",
            json!({"left": "nope.csv"}),
        );
        assert_eq!(error_from(&missing)["error"]["code"], "not_found");

        // max_bytes cannot be widened beyond the server cap.
        let widened = call_tool_args(
            &mut state,
            "organon_table_probe",
            json!({"left": "left.csv", "max_bytes": DEFAULT_MAX_BYTES + 1}),
        );
        assert_eq!(error_from(&widened)["error"]["code"], "invalid_input");

        let audit = envelope_from(&call_tool_args(
            &mut state,
            "organon_skill_audit",
            json!({"skill_dir": "skills/demo"}),
        ));
        assert_eq!(audit["tool"], "skill-audit");
        assert_eq!(audit["result"]["ok"], true);
        assert_eq!(audit["result"]["skill_dir_name"], "demo");

        let escaped_audit = call_tool_args(
            &mut state,
            "organon_skill_audit",
            json!({"skill_dir": ".."}),
        );
        assert_eq!(
            error_from(&escaped_audit)["error"]["code"],
            "sandbox_violation"
        );
    }

    #[test]
    fn stdio_loop_frames_lines_and_survives_bad_input() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = state(dir.path());
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-11-25\"}}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{broken\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n",
        );
        let mut output: Vec<u8> = Vec::new();
        let code = run_stdio(&mut state, input.as_bytes(), &mut output);
        assert_eq!(code, 0);
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines.len(),
            3,
            "notification must not produce a line: {text}"
        );
        let first: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(first["result"]["protocolVersion"], "2025-11-25");
        let second: Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(second["error"]["code"], -32700);
        assert_eq!(second["id"], Value::Null);
        let third: Value = serde_json::from_str(lines[2]).unwrap();
        assert_eq!(third["result"], json!({}));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn context_pack_over_mcp_is_deterministic_and_accounts_for_omissions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("a.txt"), b"alpha\n").unwrap();
        fs::write(root.join("sub/b.txt"), b"beta\n").unwrap();
        fs::write(root.join("bin.dat"), [0xff, 0xfe, 0x00]).unwrap();
        fs::write(dir.path().join("outside.txt"), b"secret").unwrap();
        let mut state = state(root);

        let first = envelope_from(&call_tool_args(
            &mut state,
            "organon_context_pack",
            json!({"files": ["sub/b.txt", "a.txt", "bin.dat", "a.txt"], "budget_bytes": 8}),
        ));
        assert_eq!(first["tool"], "context-pack");
        let result = &first["result"];
        assert_eq!(result["schema"], "organon.context.v1");
        assert_eq!(result["budget_bytes"], 8);
        assert_eq!(result["content_bytes_used"], 8);
        assert_eq!(
            result["counts"],
            json!({"full": 1, "truncated": 1, "omitted_budget": 0, "skipped_non_utf8": 1})
        );
        let files = result["files"].as_array().unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0]["path"], "a.txt");
        assert_eq!(files[0]["status"], "full");
        assert_eq!(files[0]["content"], "alpha\n");
        assert_eq!(files[1]["path"], "sub/b.txt");
        assert_eq!(files[1]["status"], "truncated");
        assert_eq!(files[1]["content"], "be");
        assert_eq!(files[1]["full_bytes"], 5);
        assert_eq!(files[1]["included_bytes"], 2);
        let unpacked = result["unpacked"].as_array().unwrap();
        assert_eq!(unpacked.len(), 1);
        assert_eq!(unpacked[0]["path"], "bin.dat");
        assert_eq!(unpacked[0]["status"], "skipped_non_utf8");
        assert_eq!(unpacked[0]["full_bytes"], 3);
        let packet_id = result["packet_id"].as_str().unwrap();
        assert_eq!(packet_id.len(), 64);

        // Permuted input and a second call yield the identical packet and receipt.
        let permuted = envelope_from(&call_tool_args(
            &mut state,
            "organon_context_pack",
            json!({"files": ["a.txt", "sub/b.txt", "bin.dat"], "budget_bytes": 8}),
        ));
        assert_eq!(permuted, first);

        // Exhausted budget is reported as omitted_budget, never dropped silently.
        let tiny = envelope_from(&call_tool_args(
            &mut state,
            "organon_context_pack",
            json!({"files": ["a.txt", "sub/b.txt"], "budget_bytes": 6}),
        ));
        assert_eq!(tiny["result"]["counts"]["omitted_budget"], 1);
        assert_eq!(tiny["result"]["unpacked"][0]["path"], "sub/b.txt");
        assert_eq!(tiny["result"]["unpacked"][0]["status"], "omitted_budget");

        // Sandbox: traversal, absolute paths, drive paths, bad budgets.
        for files in [
            json!(["../outside.txt"]),
            json!([dir.path().join("outside.txt").to_string_lossy()]),
            json!([format!("C:{}", "/Windows/win.ini")]),
        ] {
            let error = error_from(&call_tool_args(
                &mut state,
                "organon_context_pack",
                json!({"files": files}),
            ));
            assert_eq!(error["error"]["code"], "sandbox_violation", "{files}");
        }
        let bad_budget = error_from(&call_tool_args(
            &mut state,
            "organon_context_pack",
            json!({"files": ["a.txt"], "budget_bytes": 0}),
        ));
        assert_eq!(bad_budget["error"]["code"], "invalid_input");
        let widened = error_from(&call_tool_args(
            &mut state,
            "organon_context_pack",
            json!({"files": ["a.txt"], "budget_bytes": 16_777_217}),
        ));
        assert_eq!(widened["error"]["code"], "invalid_input");
    }

    #[test]
    fn handoff_create_and_resume_lifecycle_over_mcp() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("a.txt"), b"alpha\n").unwrap();
        fs::write(root.join("sub/b.txt"), b"beta\n").unwrap();
        let mut state = state(root);

        let created = envelope_from(&call_tool_args(
            &mut state,
            "organon_handoff_create",
            json!({
                "goal": "Ship verifiable continuity",
                "constraints": ["no network"],
                "verified_findings": [{"claim": "A", "evidence": "exp-1"}],
                "open_questions": ["Is drift detection enough?"],
                "next_actions": ["Re-run the benchmark"],
                "artifacts": ["sub/b.txt", "a.txt"]
            }),
        ));
        assert_eq!(created["tool"], "handoff-create");
        let handoff = created["result"].clone();
        let handoff_id = handoff["handoff_id"].as_str().unwrap();
        assert_eq!(handoff_id.len(), 64);
        assert_eq!(handoff["schema"], "organon.handoff.v1");
        assert_eq!(handoff["artifacts"][0]["path"], "a.txt");
        assert_eq!(handoff["artifacts"][1]["path"], "sub/b.txt");
        assert_eq!(handoff["parent_handoff_id"], Value::Null);
        let markdown = handoff["markdown"].as_str().unwrap();
        assert!(markdown.contains("# Handoff: Ship verifiable continuity"));
        assert!(markdown.contains(handoff_id));
        assert!(markdown.contains("exp-1"));

        let clean = envelope_from(&call_tool_args(
            &mut state,
            "organon_resume",
            json!({"handoff_json": handoff}),
        ));
        assert_eq!(clean["tool"], "resume");
        assert_eq!(clean["result"]["schema"], "organon.resume.v1");
        assert_eq!(clean["result"]["handoff_id"], handoff_id);
        assert_eq!(clean["result"]["status"], "clean");
        assert_eq!(
            clean["result"]["counts"],
            json!({"pinned": 2, "unchanged": 2, "changed": 0, "missing": 0, "blocked": 0})
        );
        assert_eq!(clean["result"]["goal"], "Ship verifiable continuity");
        assert_eq!(
            clean["result"]["next_actions"],
            json!(["Re-run the benchmark"])
        );

        // Passing the full {result: {...}} envelope gives the identical receipt.
        let wrapped = envelope_from(&call_tool_args(
            &mut state,
            "organon_resume",
            json!({"handoff_json": created}),
        ));
        assert_eq!(wrapped, clean);

        // Change one artifact and delete the other, then resume detects drift.
        fs::write(root.join("sub/b.txt"), b"beta changed\n").unwrap();
        fs::remove_file(root.join("a.txt")).unwrap();
        let drifted = envelope_from(&call_tool_args(
            &mut state,
            "organon_resume",
            json!({"handoff_json": handoff}),
        ));
        assert_eq!(drifted["result"]["status"], "drifted");
        assert_eq!(
            drifted["result"]["counts"],
            json!({"pinned": 2, "unchanged": 0, "changed": 1, "missing": 1, "blocked": 0})
        );
        assert_eq!(drifted["result"]["changed"][0]["path"], "sub/b.txt");
        assert_eq!(
            drifted["result"]["changed"][0]["current_sha256"],
            crate::receipt::sha256_hex(b"beta changed\n")
        );
        assert_eq!(drifted["result"]["missing"], json!(["a.txt"]));
        assert!(drifted["result"]["guidance"]
            .as_str()
            .unwrap()
            .contains("Re-verify affected evidence"));

        // Tampering with the goal while keeping the old handoff_id is rejected.
        let mut tampered = handoff.clone();
        tampered["goal"] = json!("Injected goal");
        let error = error_from(&call_tool_args(
            &mut state,
            "organon_resume",
            json!({"handoff_json": tampered}),
        ));
        assert_eq!(error["error"]["code"], "handoff_tampered");
    }

    #[test]
    fn new_tools_reject_absolute_escaping_and_blocked_paths_over_mcp() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("root");
        fs::create_dir_all(&root).unwrap();
        fs::write(outer.path().join("outside.txt"), b"secret").unwrap();
        fs::write(root.join("ok.txt"), b"ok").unwrap();
        let mut state = state(&root);

        // handoff-create artifacts: absolute, traversal, drive prefix.
        for artifact in [
            outer
                .path()
                .join("outside.txt")
                .to_string_lossy()
                .into_owned(),
            "../outside.txt".to_string(),
            format!("C:{}", "/Windows/win.ini"),
        ] {
            let error = error_from(&call_tool_args(
                &mut state,
                "organon_handoff_create",
                json!({"goal": "escape", "artifacts": [artifact]}),
            ));
            assert_eq!(error["error"]["code"], "sandbox_violation", "{artifact}");
        }
        let missing_goal = error_from(&call_tool_args(
            &mut state,
            "organon_handoff_create",
            json!({"goal": "  "}),
        ));
        assert_eq!(missing_goal["error"]["code"], "invalid_input");

        let base_core = json!({
            "schema": "organon.handoff.v1",
            "goal": "probe",
            "constraints": [],
            "verified_findings": [],
            "open_questions": [],
            "next_actions": [],
            "parent_handoff_id": null,
        });
        let outside_sha = crate::receipt::sha256_hex(b"secret");

        // Absolute artifact paths inside a signed handoff fail schema validation.
        let mut absolute_core = base_core.as_object().unwrap().clone();
        absolute_core.insert(
            "artifacts".to_string(),
            json!([{"path": format!("C:{}", "/Windows/win.ini"), "sha256": outside_sha, "size_bytes": 6}]),
        );
        let absolute_id = crate::receipt::canonical_sha256(&Value::Object(absolute_core.clone()));
        absolute_core.insert("handoff_id".to_string(), json!(absolute_id));
        let error = error_from(&call_tool_args(
            &mut state,
            "organon_resume",
            json!({"handoff_json": Value::Object(absolute_core)}),
        ));
        assert_eq!(error["error"]["code"], "invalid_input");

        // A signed `..` artifact path is blocked without reading outside the root.
        let mut escape_core = base_core.as_object().unwrap().clone();
        escape_core.insert(
            "artifacts".to_string(),
            json!([{"path": "../outside.txt", "sha256": outside_sha, "size_bytes": 6}]),
        );
        let escape_id = crate::receipt::canonical_sha256(&Value::Object(escape_core.clone()));
        escape_core.insert("handoff_id".to_string(), json!(escape_id));
        let blocked = envelope_from(&call_tool_args(
            &mut state,
            "organon_resume",
            json!({"handoff_json": Value::Object(escape_core)}),
        ));
        assert_eq!(blocked["result"]["status"], "drifted");
        assert_eq!(
            blocked["result"]["blocked"],
            json!([{"path": "../outside.txt", "reason": "sandbox_escape"}])
        );
        assert_eq!(blocked["result"]["counts"]["unchanged"], 0);
    }

    #[test]
    fn hub_library_tools_are_read_only_receipted_and_sandboxed() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("library");
        fs::create_dir_all(root.join("demo-skill/references")).unwrap();
        fs::write(
            root.join("demo-skill/SKILL.md"),
            "---\nname: demo-skill\ndescription: Demo alpha helper\n---\n\n# Demo\nUse alpha words.\n",
        )
        .unwrap();
        fs::write(root.join("demo-skill/references/guide.md"), "# Guide\n").unwrap();
        let mut state = state(&root);

        let listed = request(&mut state, 1, "tools/list", json!({}));
        let tools = listed["result"]["tools"].as_array().unwrap();
        let search_tool = tools
            .iter()
            .find(|tool| tool["name"] == "organon_search_skills")
            .unwrap();
        assert!(search_tool["description"]
            .as_str()
            .unwrap()
            .contains("Read-only"));
        assert_eq!(search_tool["inputSchema"]["required"], json!([]));
        let get_tool = tools
            .iter()
            .find(|tool| tool["name"] == "organon_get_skill")
            .unwrap();
        assert_eq!(get_tool["inputSchema"]["required"], json!(["name"]));
        let matrix_tool = tools
            .iter()
            .find(|tool| tool["name"] == "organon_hub_matrix")
            .unwrap();
        assert_eq!(matrix_tool["inputSchema"]["properties"], json!({}));
        assert_eq!(matrix_tool["inputSchema"]["additionalProperties"], false);
        assert!(matrix_tool["description"]
            .as_str()
            .unwrap()
            .contains("Read-only"));

        let found = envelope_from(&call_tool_args(
            &mut state,
            "organon_search_skills",
            json!({"query": "alpha"}),
        ));
        assert_eq!(found["tool"], "search-skills");
        assert_eq!(found["result"]["count"], 1);
        assert_eq!(found["result"]["results"][0]["name"], "demo-skill");
        assert_eq!(found["result"]["results"][0]["score"], 3);
        let repeated = envelope_from(&call_tool_args(
            &mut state,
            "organon_search_skills",
            json!({"query": "alpha", "limit": 5}),
        ));
        assert_eq!(
            found["receipt"]["result_sha256"],
            repeated["receipt"]["result_sha256"]
        );
        let listed_all = envelope_from(&call_tool_args(
            &mut state,
            "organon_search_skills",
            json!({}),
        ));
        assert_eq!(listed_all["result"]["count"], 1);
        assert_eq!(listed_all["result"]["results"][0]["score"], 0);

        let content = envelope_from(&call_tool_args(
            &mut state,
            "organon_get_skill",
            json!({"name": "demo-skill", "max_bytes": 20}),
        ));
        assert_eq!(content["tool"], "get-skill");
        assert_eq!(content["result"]["name"], "demo-skill");
        assert_eq!(content["result"]["truncated"], true);
        assert_eq!(content["result"]["returned_bytes"], 20);
        assert_eq!(
            content["result"]["references"],
            json!(["references/guide.md"])
        );
        assert_eq!(content["result"]["content"], "---\nname: demo-skill");

        let traversal = error_from(&call_tool_args(
            &mut state,
            "organon_get_skill",
            json!({"name": "../escape"}),
        ));
        assert_eq!(traversal["error"]["code"], "sandbox_violation");
        let missing = error_from(&call_tool_args(
            &mut state,
            "organon_get_skill",
            json!({"name": "does-not-exist"}),
        ));
        assert_eq!(missing["error"]["code"], "not_found");
        let bad_limit = error_from(&call_tool_args(
            &mut state,
            "organon_search_skills",
            json!({"query": "demo", "limit": 51}),
        ));
        assert_eq!(bad_limit["error"]["code"], "invalid_input");
        let extra_argument = error_from(&call_tool_args(
            &mut state,
            "organon_get_skill",
            json!({"name": "demo-skill", "extra": 1}),
        ));
        assert_eq!(extra_argument["error"]["code"], "invalid_input");
        let matrix_extra = error_from(&call_tool_args(
            &mut state,
            "organon_hub_matrix",
            json!({"bogus": true}),
        ));
        assert_eq!(matrix_extra["error"]["code"], "invalid_input");
    }

    #[test]
    fn with_library_overrides_the_skill_library_root() {
        let outer = tempfile::tempdir().unwrap();
        let workspace = outer.path().join("workspace");
        let library = outer.path().join("skills-lib");
        fs::create_dir_all(workspace.join("nested-skill")).unwrap();
        fs::write(
            workspace.join("nested-skill/SKILL.md"),
            "---\nname: nested-skill\ndescription: In workspace\n---\n\nBody.\n",
        )
        .unwrap();
        fs::create_dir_all(library.join("outside-skill")).unwrap();
        fs::write(
            library.join("outside-skill/SKILL.md"),
            "---\nname: outside-skill\ndescription: In library\n---\n\nBody.\n",
        )
        .unwrap();
        let mut state = McpState::new(&workspace, DEFAULT_MAX_BYTES)
            .unwrap()
            .with_library(&library)
            .unwrap();
        let listed = envelope_from(&call_tool_args(
            &mut state,
            "organon_search_skills",
            json!({}),
        ));
        assert_eq!(listed["result"]["count"], 1);
        assert_eq!(listed["result"]["results"][0]["name"], "outside-skill");
        assert_eq!(state.library, library.canonicalize().unwrap());
        assert!(McpState::new(&workspace, DEFAULT_MAX_BYTES)
            .unwrap()
            .with_library(&outer.path().join("missing"))
            .is_err());
    }
}
