//! Policy-gated, budget-bounded, audit-chained local agent runtime.
//!
//! The runtime lets an external agent loop propose calls to Organon's built-in
//! pure-Rust tools step by step. It never spawns a shell and makes no network
//! calls: every proposed call is checked against a deterministic capability
//! policy, executed in-process through [`crate::tools::execute_named_tool`]
//! inside the canonical `--root` sandbox, and recorded in a hash-chained trace.
//! Allowed, denied and failed steps all land in the trace so a verifier can
//! replay the exact policy decisions offline.
//!
//! Determinism: trace entries contain no wall-clock timestamps or durations and
//! are hashed as canonical JSON, so identical plans over identical policy and
//! file bytes yield byte-identical results and receipts on every platform.
//!
//! Chain layout (`TRACE_DOMAIN` = ASCII bytes `organon.runtime.trace.v1`):
//!
//! ```text
//! h_0     = SHA-256("organon.runtime.trace.v1")                  (32 raw bytes)
//! h_{i+1} = SHA-256(h_i || UTF-8(canonical_json(entry_core_i)))  (32 raw bytes)
//! trace_chain_hex[i] = hex(h_{i+1})
//! trace_head_sha256  = hex(h_n), or hex(h_0) when the trace is empty
//! ```

use crate::context_pack::{DEFAULT_CONTEXT_BUDGET, MAX_CONTEXT_BUDGET};
use crate::receipt::{canonical_json, canonical_sha256, finish, is_sha256_hex, sha256_hex};
use crate::table_probe::{canonical_root, is_absolute_like};
use crate::{tools, ToolError};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

/// Required `schema` value of a runtime policy document.
pub const POLICY_SCHEMA: &str = "organon.runtime.policy.v1";
/// `schema` value of a `runtime run` result.
pub const RUN_SCHEMA: &str = "organon.runtime.run.v1";
/// Domain separator for the trace chain anchor `h_0`.
pub const TRACE_DOMAIN: &[u8] = b"organon.runtime.trace.v1";
/// Default `max_steps` when the policy omits it.
pub const DEFAULT_MAX_STEPS: u64 = 32;
/// Largest accepted `max_steps`.
pub const MAX_MAX_STEPS: u64 = 1000;

/// Stop reason: every proposed call in the plan was processed.
pub const STOP_PLAN_COMPLETED: &str = "plan_completed";
/// Stop reason: the step budget was exhausted before the next proposed call.
pub const STOP_STEP_BUDGET_EXHAUSTED: &str = "step_budget_exhausted";
/// Stop reason: a policy denial halted the run because `on_deny` is `"stop"`.
pub const STOP_DENIED_POLICY: &str = "denied_policy";
/// Stop reason: the interactive client sent `{"command": "stop"}`.
pub const STOP_CLIENT_STOP: &str = "client_stop";

/// Denial reason: the proposed tool is not in `allowed_tools` (or is unknown).
pub const REASON_TOOL_NOT_ALLOWED: &str = "tool_not_allowed";
/// Denial reason: the per-tool `max_tool_calls` quota is exhausted.
pub const REASON_TOOL_CALL_BUDGET_EXCEEDED: &str = "tool_call_budget_exceeded";
/// Denial reason: `arguments` tried to set `root` or `--root`.
pub const REASON_ROOT_OVERRIDE_FORBIDDEN: &str = "root_override_forbidden";
/// Denial reason: a path argument is absolute, drive-prefixed or escapes the root.
pub const REASON_PATH_OUTSIDE_ROOT: &str = "path_outside_root";
/// Denial reason: a normalized path argument is outside `allowed_path_prefixes`.
pub const REASON_PATH_PREFIX_DENIED: &str = "path_prefix_denied";
/// Denial reason: `context-pack` requested a budget above `budget_bytes_max`.
pub const REASON_ARGUMENT_BUDGET_EXCEEDED: &str = "argument_budget_exceeded";

const POLICY_FIELDS: [&str; 7] = [
    "schema",
    "allowed_tools",
    "max_steps",
    "max_tool_calls",
    "allowed_path_prefixes",
    "on_deny",
    "budget_bytes_max",
];
const HEX: &[u8; 16] = b"0123456789abcdef";

/// What a policy does after a denied step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnDeny {
    Continue,
    Stop,
}

impl OnDeny {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Continue => "continue",
            Self::Stop => "stop",
        }
    }
}

/// Validated runtime policy (`organon.runtime.policy.v1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimePolicy {
    /// Sorted, deduplicated registry names.
    pub allowed_tools: Vec<String>,
    /// Maximum number of proposed steps processed and recorded (1..=1000).
    pub max_steps: u64,
    /// Per-tool quota over executed (policy-allowed) calls.
    pub max_tool_calls: BTreeMap<String, u64>,
    /// Sorted, deduplicated relative POSIX prefixes, or `None` for no prefix restriction.
    pub allowed_path_prefixes: Option<Vec<String>>,
    pub on_deny: OnDeny,
    /// Upper bound on `context-pack` `budget_bytes` (effective default included).
    pub budget_bytes_max: Option<u64>,
}

fn policy_error(message: impl Into<String>) -> ToolError {
    ToolError::invalid(format!("policy: {}", message.into()))
}

fn validate_policy_prefix(raw: &str) -> Result<String, ToolError> {
    if raw.is_empty() {
        return Err(policy_error(
            "allowed_path_prefixes entries must be non-empty",
        ));
    }
    if raw.contains('\0') {
        return Err(policy_error(
            "allowed_path_prefixes entries must not contain NUL bytes",
        ));
    }
    if raw.contains('\\') || raw.contains(':') {
        return Err(policy_error(format!(
            "allowed_path_prefixes entry '{raw}' must be a relative POSIX path without drive prefixes"
        )));
    }
    if raw.starts_with('/') || raw.ends_with('/') || raw.contains("//") {
        return Err(policy_error(format!(
            "allowed_path_prefixes entry '{raw}' must be a normalized relative POSIX path"
        )));
    }
    for segment in raw.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(policy_error(format!(
                "allowed_path_prefixes entry '{raw}' must not contain empty, '.' or '..' segments"
            )));
        }
    }
    Ok(raw.to_string())
}

impl RuntimePolicy {
    /// Parse and strictly validate a policy document.
    ///
    /// Unknown fields, unknown tools, out-of-range budgets and non-normalized
    /// prefixes are rejected so a typo cannot silently disable a restriction.
    pub fn parse(value: &Value) -> Result<Self, ToolError> {
        let map = value
            .as_object()
            .ok_or_else(|| policy_error("must be a JSON object"))?;
        for key in map.keys() {
            if !POLICY_FIELDS.contains(&key.as_str()) {
                return Err(policy_error(format!("unknown field '{key}'")));
            }
        }
        match map.get("schema") {
            None => return Err(policy_error("missing required field 'schema'")),
            Some(Value::String(schema)) if schema == POLICY_SCHEMA => {}
            Some(Value::String(other)) => {
                return Err(policy_error(format!(
                    "schema must be '{POLICY_SCHEMA}', got '{other}'"
                )))
            }
            Some(_) => return Err(policy_error("schema must be a string")),
        }

        let raw_tools = map
            .get("allowed_tools")
            .ok_or_else(|| policy_error("missing required field 'allowed_tools'"))?;
        let tool_items = raw_tools
            .as_array()
            .ok_or_else(|| policy_error("allowed_tools must be an array of tool names"))?;
        if tool_items.is_empty() {
            return Err(policy_error("allowed_tools must not be empty"));
        }
        let mut seen_tools = BTreeSet::new();
        for item in tool_items {
            let name = item
                .as_str()
                .ok_or_else(|| policy_error("allowed_tools entries must be strings"))?;
            if !tools::NAMED_TOOLS.contains(&name) {
                return Err(policy_error(format!(
                    "unknown tool in allowed_tools: '{name}'"
                )));
            }
            if !seen_tools.insert(name.to_string()) {
                return Err(policy_error(format!(
                    "duplicate tool in allowed_tools: '{name}'"
                )));
            }
        }
        let allowed_tools: Vec<String> = seen_tools.into_iter().collect();

        let max_steps = match map.get("max_steps") {
            None => DEFAULT_MAX_STEPS,
            Some(value) => {
                let parsed = value.as_u64().filter(|n| (1..=MAX_MAX_STEPS).contains(n));
                parsed.ok_or_else(|| {
                    policy_error(format!(
                        "max_steps must be an integer between 1 and {MAX_MAX_STEPS}"
                    ))
                })?
            }
        };

        let mut max_tool_calls = BTreeMap::new();
        if let Some(value) = map.get("max_tool_calls") {
            let quotas = value.as_object().ok_or_else(|| {
                policy_error(
                    "max_tool_calls must be an object mapping tool names to positive integers",
                )
            })?;
            for (name, limit) in quotas {
                if !tools::NAMED_TOOLS.contains(&name.as_str()) {
                    return Err(policy_error(format!(
                        "max_tool_calls contains unknown tool '{name}'"
                    )));
                }
                let parsed = limit.as_u64().filter(|n| *n >= 1).ok_or_else(|| {
                    policy_error(format!(
                        "max_tool_calls['{name}'] must be a positive integer"
                    ))
                })?;
                max_tool_calls.insert(name.clone(), parsed);
            }
        }

        let allowed_path_prefixes = match map.get("allowed_path_prefixes") {
            None => None,
            Some(value) => {
                let items = value.as_array().ok_or_else(|| {
                    policy_error("allowed_path_prefixes must be an array of relative POSIX paths")
                })?;
                let mut prefixes = BTreeSet::new();
                for item in items {
                    let raw = item.as_str().ok_or_else(|| {
                        policy_error("allowed_path_prefixes entries must be strings")
                    })?;
                    prefixes.insert(validate_policy_prefix(raw)?);
                }
                Some(prefixes.into_iter().collect())
            }
        };

        let on_deny = match map.get("on_deny") {
            None => OnDeny::Continue,
            Some(Value::String(value)) if value == "continue" => OnDeny::Continue,
            Some(Value::String(value)) if value == "stop" => OnDeny::Stop,
            Some(_) => return Err(policy_error("on_deny must be 'continue' or 'stop'")),
        };

        let budget_bytes_max = match map.get("budget_bytes_max") {
            None => None,
            Some(value) => {
                let parsed = value
                    .as_u64()
                    .filter(|n| (1..=MAX_CONTEXT_BUDGET).contains(n));
                Some(parsed.ok_or_else(|| {
                    policy_error(format!(
                        "budget_bytes_max must be an integer between 1 and {MAX_CONTEXT_BUDGET}"
                    ))
                })?)
            }
        };

        Ok(Self {
            allowed_tools,
            max_steps,
            max_tool_calls,
            allowed_path_prefixes,
            on_deny,
            budget_bytes_max,
        })
    }

    /// Canonical normalized policy object with defaults filled in and sets sorted.
    pub fn normalized_value(&self) -> Value {
        let quotas: Map<String, Value> = self
            .max_tool_calls
            .iter()
            .map(|(name, limit)| (name.clone(), json!(limit)))
            .collect();
        let prefixes = match &self.allowed_path_prefixes {
            Some(list) => json!(list),
            None => Value::Null,
        };
        let budget = match self.budget_bytes_max {
            Some(limit) => json!(limit),
            None => Value::Null,
        };
        json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": self.allowed_tools,
            "max_steps": self.max_steps,
            "max_tool_calls": Value::Object(quotas),
            "allowed_path_prefixes": prefixes,
            "on_deny": self.on_deny.as_str(),
            "budget_bytes_max": budget,
        })
    }

    /// SHA-256 of the canonical normalized policy object.
    pub fn sha256(&self) -> String {
        canonical_sha256(&self.normalized_value())
    }
}

/// One proposed tool call: a built-in tool name plus an `arguments` object.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeCall {
    pub tool: String,
    pub arguments: Value,
}

fn parse_call_value(value: &Value, label: &str) -> Result<RuntimeCall, ToolError> {
    let map = value.as_object().ok_or_else(|| {
        ToolError::invalid(format!("{label}: proposed call must be a JSON object"))
    })?;
    for key in map.keys() {
        if !matches!(key.as_str(), "tool" | "arguments") {
            return Err(ToolError::invalid(format!(
                "{label}: unknown field '{key}'"
            )));
        }
    }
    let tool = map
        .get("tool")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::invalid(format!("{label}: 'tool' must be a string")))?;
    let arguments = match map.get("arguments") {
        None => json!({}),
        Some(value @ Value::Object(_)) => value.clone(),
        Some(_) => {
            return Err(ToolError::invalid(format!(
                "{label}: 'arguments' must be a JSON object"
            )))
        }
    };
    Ok(RuntimeCall {
        tool: tool.to_string(),
        arguments,
    })
}

/// Validate a proposed plan: a JSON array of `{"tool": ..., "arguments": {...}}`.
pub fn parse_plan(value: &Value) -> Result<Vec<RuntimeCall>, ToolError> {
    let items = value
        .as_array()
        .ok_or_else(|| ToolError::invalid("plan must be a JSON array of proposed calls"))?;
    let mut calls = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        calls.push(parse_call_value(item, &format!("plan[{index}]"))?);
    }
    Ok(calls)
}

fn normalize_argument_path(raw: &str) -> Result<String, ()> {
    if raw.is_empty()
        || raw.contains('\0')
        || raw.contains(':')
        || raw.starts_with('/')
        || raw.starts_with('\\')
        || is_absolute_like(raw)
    {
        return Err(());
    }
    let mut segments: Vec<&str> = Vec::new();
    for segment in raw.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => {
                if segments.pop().is_none() {
                    return Err(());
                }
            }
            other => segments.push(other),
        }
    }
    if segments.is_empty() {
        return Err(());
    }
    Ok(segments.join("/"))
}

fn under_any_prefix(normalized: &str, prefixes: &[String]) -> bool {
    prefixes.iter().any(|prefix| {
        normalized == prefix
            || matches!(
                normalized.strip_prefix(prefix),
                Some(rest) if rest.starts_with('/')
            )
    })
}

fn string_array_items(map: &Map<String, Value>, key: &str) -> Vec<String> {
    match map.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

fn handoff_artifact_paths(value: &Value) -> Vec<String> {
    let core = match value.get("result") {
        Some(inner) if inner.is_object() && value.get("artifacts").is_none() => inner,
        _ => value,
    };
    match core.get("artifacts") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.get("path").and_then(Value::as_str))
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// Path-bearing string arguments for the built-in tools, using the exact JSON
/// argument keys accepted by [`crate::tools`] and the MCP schemas.
pub fn path_arguments(tool: &str, arguments: &Value) -> Vec<String> {
    let Some(map) = arguments.as_object() else {
        return Vec::new();
    };
    match tool {
        "table-probe" => ["left", "right"]
            .iter()
            .filter_map(|key| map.get(*key).and_then(Value::as_str))
            .map(str::to_string)
            .collect(),
        "context-pack" => string_array_items(map, "files"),
        "skill-audit" => map
            .get("skill_dir")
            .and_then(Value::as_str)
            .map(str::to_string)
            .into_iter()
            .collect(),
        "handoff-create" => string_array_items(map, "artifacts"),
        "resume" => {
            let mut paths = Vec::new();
            for key in ["handoff_json", "handoff"] {
                if let Some(value) = map.get(key) {
                    paths.extend(handoff_artifact_paths(value));
                }
            }
            paths
        }
        _ => Vec::new(),
    }
}

/// Evaluate the deterministic policy gate for one proposed call.
///
/// Checks run in this order: tool allowlist, root-override keys, lexical path
/// normalization and prefix allowlist, `context-pack` budget clamp, then the
/// per-tool execution quota. `tool_calls` counts only calls that already passed
/// the gate and were executed.
pub fn evaluate_call(
    policy: &RuntimePolicy,
    tool: &str,
    arguments: &Value,
    tool_calls: &BTreeMap<String, u64>,
) -> Result<(), &'static str> {
    if !policy.allowed_tools.iter().any(|name| name == tool) {
        return Err(REASON_TOOL_NOT_ALLOWED);
    }
    if let Some(map) = arguments.as_object() {
        if map.contains_key("root") || map.contains_key("--root") {
            return Err(REASON_ROOT_OVERRIDE_FORBIDDEN);
        }
    }
    for raw in path_arguments(tool, arguments) {
        let Ok(normalized) = normalize_argument_path(&raw) else {
            return Err(REASON_PATH_OUTSIDE_ROOT);
        };
        if let Some(prefixes) = &policy.allowed_path_prefixes {
            if !under_any_prefix(&normalized, prefixes) {
                return Err(REASON_PATH_PREFIX_DENIED);
            }
        }
    }
    if tool == "context-pack" {
        if let Some(limit) = policy.budget_bytes_max {
            let effective = match arguments.get("budget_bytes") {
                None | Some(Value::Null) => Some(DEFAULT_CONTEXT_BUDGET),
                Some(Value::Number(number)) => number.as_u64(),
                Some(_) => None,
            };
            if matches!(effective, Some(bytes) if bytes > limit) {
                return Err(REASON_ARGUMENT_BUDGET_EXCEEDED);
            }
        }
    }
    if let Some(limit) = policy.max_tool_calls.get(tool) {
        let used = tool_calls.get(tool).copied().unwrap_or(0);
        if used >= *limit {
            return Err(REASON_TOOL_CALL_BUDGET_EXCEEDED);
        }
    }
    Ok(())
}

/// Lowercase hexadecimal encoding of arbitrary bytes.
pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

/// Decode a 64-character lowercase hexadecimal SHA-256 digest into 32 bytes.
pub fn decode_sha256_hex(text: &str) -> Option<[u8; 32]> {
    if !is_sha256_hex(text) {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = [0u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        let high = hex_nibble(bytes[index * 2])?;
        let low = hex_nibble(bytes[index * 2 + 1])?;
        *slot = (high << 4) | low;
    }
    Some(out)
}

/// Raw 32-byte chain anchor `h_0 = SHA-256("organon.runtime.trace.v1")`.
pub fn trace_anchor_raw() -> [u8; 32] {
    decode_sha256_hex(&sha256_hex(TRACE_DOMAIN)).expect("SHA-256 hex digest always decodes")
}

/// Hexadecimal chain anchor `h_0`.
pub fn trace_anchor_hex() -> String {
    sha256_hex(TRACE_DOMAIN)
}

/// Next chain digest `SHA-256(prev_raw || UTF-8(canonical_json(entry)))`.
pub fn chain_step(prev_raw: &[u8; 32], entry: &Value) -> [u8; 32] {
    let canonical = canonical_json(entry);
    let mut hasher = Sha256::new();
    hasher.update(prev_raw);
    hasher.update(canonical.as_bytes());
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Reduce a tool error code to a safe trace slug.
///
/// Stable tool error codes are short lowercase slugs; anything outside that
/// shape (for example a message that accidentally carries a local path) is
/// replaced by the generic `tool_error` code so trace entries never leak host
/// filesystem details.
pub fn sanitize_error_code(code: &str) -> String {
    let valid = !code.is_empty()
        && code.len() <= 64
        && code.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
        });
    if valid {
        code.to_string()
    } else {
        "tool_error".to_string()
    }
}

/// Stateful runtime state machine shared by batch runs and interactive sessions.
#[derive(Debug, Clone)]
pub struct RuntimeSession {
    policy: RuntimePolicy,
    root: PathBuf,
    trace: Vec<Value>,
    chain_raw: [u8; 32],
    chain_hex: Vec<String>,
    tool_calls: BTreeMap<String, u64>,
    steps_attempted: u64,
    allowed_steps: u64,
    denied_steps: u64,
    tool_error_steps: u64,
    finished: bool,
    stop_reason: Option<String>,
}

impl RuntimeSession {
    /// Create a session bound to the canonicalized sandbox `root`.
    pub fn new(policy: RuntimePolicy, root: &Path) -> Result<Self, ToolError> {
        let canonical = canonical_root(root)?;
        Ok(Self {
            policy,
            root: canonical,
            trace: Vec::new(),
            chain_raw: trace_anchor_raw(),
            chain_hex: Vec::new(),
            tool_calls: BTreeMap::new(),
            steps_attempted: 0,
            allowed_steps: 0,
            denied_steps: 0,
            tool_error_steps: 0,
            finished: false,
            stop_reason: None,
        })
    }

    pub fn policy(&self) -> &RuntimePolicy {
        &self.policy
    }

    pub fn trace(&self) -> &[Value] {
        &self.trace
    }

    pub fn trace_chain_hex(&self) -> &[String] {
        &self.chain_hex
    }

    pub fn trace_head_sha256(&self) -> String {
        self.chain_hex
            .last()
            .cloned()
            .unwrap_or_else(trace_anchor_hex)
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn stop_reason(&self) -> Option<&str> {
        self.stop_reason.as_deref()
    }

    pub fn steps_attempted(&self) -> u64 {
        self.steps_attempted
    }

    pub fn allowed_steps(&self) -> u64 {
        self.allowed_steps
    }

    pub fn denied_steps(&self) -> u64 {
        self.denied_steps
    }

    pub fn tool_error_steps(&self) -> u64 {
        self.tool_error_steps
    }

    /// Mark the session finished with `reason` if it is not finished already.
    pub fn finish(&mut self, reason: &str) {
        if !self.finished {
            self.finished = true;
            self.stop_reason = Some(reason.to_string());
        }
    }

    fn append_entry(&mut self, entry: Value) {
        let next = chain_step(&self.chain_raw, &entry);
        self.chain_raw = next;
        self.chain_hex.push(hex_encode(&next));
        self.trace.push(entry);
    }

    /// Process one proposed call and return its JSON response object.
    ///
    /// The caller enforces the step budget before calling this method;
    /// `process` always records exactly one trace entry.
    pub fn process(&mut self, call: &RuntimeCall) -> Value {
        let step = self.trace.len() as u64;
        let arguments_sha256 = canonical_sha256(&call.arguments);
        let (decision, outcome, reason_code, result_value) = if let Err(reason) =
            evaluate_call(&self.policy, &call.tool, &call.arguments, &self.tool_calls)
        {
            self.steps_attempted += 1;
            self.denied_steps += 1;
            let entry = json!({
                "step": step,
                "tool": call.tool,
                "arguments_sha256": arguments_sha256,
                "decision": "deny",
                "outcome": "policy_denied",
                "reason_code": reason,
                "input_sha256": null,
                "result_sha256": null,
            });
            self.append_entry(entry);
            if self.policy.on_deny == OnDeny::Stop {
                self.finish(STOP_DENIED_POLICY);
            }
            (
                "deny",
                "policy_denied",
                Some(reason.to_string()),
                Value::Null,
            )
        } else {
            *self.tool_calls.entry(call.tool.clone()).or_insert(0) += 1;
            self.steps_attempted += 1;
            self.allowed_steps += 1;
            match tools::execute_named_tool(&call.tool, &call.arguments, &self.root) {
                Ok(envelope) => {
                    let input_sha = envelope
                        .pointer("/receipt/input_sha256")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let result_sha = envelope
                        .pointer("/receipt/result_sha256")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    if let (Some(input_sha), Some(result_sha)) = (input_sha, result_sha) {
                        let entry = json!({
                            "step": step,
                            "tool": call.tool,
                            "arguments_sha256": arguments_sha256,
                            "decision": "allow",
                            "outcome": "ok",
                            "reason_code": null,
                            "input_sha256": input_sha,
                            "result_sha256": result_sha,
                        });
                        self.append_entry(entry);
                        ("allow", "ok", None, envelope)
                    } else {
                        self.tool_error_steps += 1;
                        let code = "tool_error";
                        let entry = json!({
                            "step": step,
                            "tool": call.tool,
                            "arguments_sha256": arguments_sha256,
                            "decision": "allow",
                            "outcome": "tool_error",
                            "reason_code": code,
                            "input_sha256": null,
                            "result_sha256": null,
                        });
                        self.append_entry(entry);
                        ("allow", "tool_error", Some(code.to_string()), Value::Null)
                    }
                }
                Err(error) => {
                    self.tool_error_steps += 1;
                    let code = sanitize_error_code(&error.code);
                    let entry = json!({
                        "step": step,
                        "tool": call.tool,
                        "arguments_sha256": arguments_sha256,
                        "decision": "allow",
                        "outcome": "tool_error",
                        "reason_code": code.clone(),
                        "input_sha256": null,
                        "result_sha256": null,
                    });
                    self.append_entry(entry);
                    ("allow", "tool_error", Some(code), Value::Null)
                }
            }
        };
        let stop_reason = match &self.stop_reason {
            Some(reason) => Value::String(reason.clone()),
            None => Value::Null,
        };
        json!({
            "step": step,
            "decision": decision,
            "outcome": outcome,
            "reason_code": reason_code,
            "result": result_value,
            "trace_head_sha256": self.trace_head_sha256(),
            "done": self.finished,
            "stop_reason": stop_reason,
        })
    }

    /// Build the deterministic `runtime run` result object.
    pub fn run_result(&self, proposed_steps: u64) -> Value {
        let stop_reason = self
            .stop_reason
            .clone()
            .unwrap_or_else(|| STOP_PLAN_COMPLETED.to_string());
        json!({
            "schema": RUN_SCHEMA,
            "stop_reason": stop_reason,
            "proposed_steps": proposed_steps,
            "steps_attempted": self.steps_attempted,
            "allowed_steps": self.allowed_steps,
            "denied_steps": self.denied_steps,
            "tool_error_steps": self.tool_error_steps,
            "policy_sha256": self.policy.sha256(),
            "trace": self.trace.clone(),
            "trace_chain_hex": self.chain_hex.clone(),
            "trace_head_sha256": self.trace_head_sha256(),
        })
    }

    fn stop_response(&self) -> Value {
        let stop_reason = self
            .stop_reason
            .clone()
            .unwrap_or_else(|| STOP_CLIENT_STOP.to_string());
        json!({
            "step": self.steps_attempted,
            "decision": "stop",
            "outcome": "stopped",
            "reason_code": null,
            "result": null,
            "trace_head_sha256": self.trace_head_sha256(),
            "done": true,
            "stop_reason": stop_reason,
        })
    }
}

/// Execute a batch plan through the policy gate and return the receipt envelope.
pub fn run_batch(
    policy: &RuntimePolicy,
    root: &Path,
    plan: &[RuntimeCall],
) -> Result<Value, ToolError> {
    let mut session = RuntimeSession::new(policy.clone(), root)?;
    for call in plan {
        if session.is_finished() {
            break;
        }
        if session.steps_attempted >= session.policy.max_steps {
            session.finish(STOP_STEP_BUDGET_EXHAUSTED);
            break;
        }
        let _ = session.process(call);
    }
    if !session.is_finished() {
        session.finish(STOP_PLAN_COMPLETED);
    }
    let result = session.run_result(plan.len() as u64);
    let plan_value: Vec<Value> = plan
        .iter()
        .map(|call| json!({"tool": call.tool, "arguments": call.arguments}))
        .collect();
    let input = json!({
        "policy": policy.normalized_value(),
        "plan": plan_value,
    });
    Ok(finish("runtime", &input, result))
}

fn session_error_line(code: &str, done: bool) -> String {
    json!({"error": code, "done": done}).to_string()
}

/// Result of handling one stdin line in a runtime session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionLineOutcome {
    /// Response line to write (without trailing newline); `None` for blank input.
    pub response: Option<String>,
    /// True when the stdio loop should exit cleanly after writing the response.
    pub close: bool,
}

/// Handle one newline-delimited request line of an interactive runtime session.
pub fn handle_session_line(session: &mut RuntimeSession, line: &str) -> SessionLineOutcome {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return SessionLineOutcome {
            response: None,
            close: false,
        };
    }
    let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
        let code = if session.finished {
            "session_already_finished"
        } else {
            "invalid_request"
        };
        return SessionLineOutcome {
            response: Some(session_error_line(code, session.finished)),
            close: false,
        };
    };
    let Some(map) = value.as_object() else {
        let code = if session.finished {
            "session_already_finished"
        } else {
            "invalid_request"
        };
        return SessionLineOutcome {
            response: Some(session_error_line(code, session.finished)),
            close: false,
        };
    };
    let is_stop = matches!(map.get("command"), Some(Value::String(command)) if command == "stop");
    if session.finished {
        return SessionLineOutcome {
            response: Some(session_error_line("session_already_finished", true)),
            close: is_stop,
        };
    }
    if let Some(command) = map.get("command") {
        if command.as_str() == Some("stop") {
            session.finish(STOP_CLIENT_STOP);
            return SessionLineOutcome {
                response: Some(session.stop_response().to_string()),
                close: true,
            };
        }
        return SessionLineOutcome {
            response: Some(session_error_line("invalid_request", false)),
            close: false,
        };
    }
    let Ok(call) = parse_call_value(&value, "session") else {
        return SessionLineOutcome {
            response: Some(session_error_line("invalid_request", false)),
            close: false,
        };
    };
    if session.steps_attempted >= session.policy.max_steps {
        session.finish(STOP_STEP_BUDGET_EXHAUSTED);
        return SessionLineOutcome {
            response: Some(session.stop_response().to_string()),
            close: false,
        };
    }
    SessionLineOutcome {
        response: Some(session.process(&call).to_string()),
        close: false,
    }
}

/// Run the blocking JSON-lines session loop until `{"command": "stop"}` or EOF.
///
/// Only response JSON lines are written to `output`; diagnostics go to stderr.
pub fn run_session_stdio<R: Read, W: Write>(
    session: &mut RuntimeSession,
    input: R,
    output: W,
) -> i32 {
    let mut reader = BufReader::new(input);
    let mut writer = output;
    let mut buffer: Vec<u8> = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) => return 0,
            Ok(_) => {
                let outcome = match std::str::from_utf8(&buffer) {
                    Ok(text) => handle_session_line(session, text),
                    Err(_) => {
                        let code = if session.finished {
                            "session_already_finished"
                        } else {
                            "invalid_request"
                        };
                        SessionLineOutcome {
                            response: Some(session_error_line(code, session.finished)),
                            close: false,
                        }
                    }
                };
                if let Some(response) = outcome.response {
                    let written = writer
                        .write_all(response.as_bytes())
                        .and_then(|_| writer.write_all(b"\n"))
                        .and_then(|_| writer.flush());
                    if let Err(error) = written {
                        eprintln!("organon runtime session: unable to write response: {error}");
                        return 1;
                    }
                }
                if outcome.close {
                    return 0;
                }
            }
            Err(error) => {
                eprintln!("organon runtime session: unable to read request: {error}");
                return 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table_probe::canonical_root;
    use crate::ENGINE;
    use std::fs;
    use std::time::Duration;

    fn write_file(root: &Path, relative: &str, content: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn workspace() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        write_file(dir.path(), "data/a.txt", "alpha\n");
        write_file(dir.path(), "data/b.txt", "beta\n");
        write_file(dir.path(), "data/left.csv", "id,v\na,1\na,2\nb,3\n");
        write_file(dir.path(), "notes/readme.md", "notes\n");
        write_file(dir.path(), "notes/left.csv", "id,v\na,1\n");
        write_file(
            dir.path(),
            "skills/demo/SKILL.md",
            "---\nname: demo\ndescription: Demo skill\n---\n\n# Demo\n",
        );
        write_file(dir.path(), "skills/demo/LICENSE", "MIT\n");
        write_file(
            dir.path(),
            "notes/skills/demo/SKILL.md",
            "---\nname: demo\ndescription: Demo skill\n---\n",
        );
        write_file(dir.path(), "notes/skills/demo/LICENSE", "MIT\n");
        dir
    }

    fn call(tool: &str, arguments: Value) -> RuntimeCall {
        RuntimeCall {
            tool: tool.to_string(),
            arguments,
        }
    }

    fn policy_from(value: Value) -> RuntimePolicy {
        RuntimePolicy::parse(&value).unwrap()
    }

    fn all_tools(prefixes: Option<&[&str]>) -> RuntimePolicy {
        let mut value = json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": tools::NAMED_TOOLS,
            "max_steps": 64,
        });
        if let Some(list) = prefixes {
            value["allowed_path_prefixes"] = json!(list);
        }
        policy_from(value)
    }

    fn run(policy: &RuntimePolicy, root: &Path, plan: &[RuntimeCall]) -> Value {
        run_batch(policy, root, plan).unwrap()["result"].clone()
    }

    fn reasons(result: &Value) -> Vec<Value> {
        result["trace"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["reason_code"].clone())
            .collect()
    }

    #[test]
    fn policy_parsing_applies_defaults_and_normalizes_sets() {
        let policy = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["resume", "context-pack", "handoff-create"],
        }));
        assert_eq!(policy.max_steps, DEFAULT_MAX_STEPS);
        assert_eq!(policy.on_deny, OnDeny::Continue);
        assert_eq!(policy.allowed_path_prefixes, None);
        assert!(policy.max_tool_calls.is_empty());
        assert_eq!(policy.budget_bytes_max, None);
        assert_eq!(
            policy.allowed_tools,
            vec!["context-pack", "handoff-create", "resume"]
        );
        let normalized = policy.normalized_value();
        assert_eq!(normalized["schema"], POLICY_SCHEMA);
        assert_eq!(normalized["max_steps"], 32);
        assert_eq!(normalized["on_deny"], "continue");
        assert_eq!(normalized["allowed_path_prefixes"], Value::Null);
        assert_eq!(normalized["budget_bytes_max"], Value::Null);
        assert_eq!(normalized["max_tool_calls"], json!({}));
        assert_eq!(policy.sha256(), canonical_sha256(&normalized));

        // Semantically identical policies hash identically regardless of ordering.
        let reordered = policy_from(json!({
            "allowed_tools": ["context-pack", "resume", "handoff-create"],
            "schema": POLICY_SCHEMA,
            "allowed_path_prefixes": ["notes", "data", "notes"],
            "max_tool_calls": {"resume": 2},
            "max_steps": 12,
            "on_deny": "stop",
            "budget_bytes_max": 1024,
        }));
        let same = policy_from(json!({
            "budget_bytes_max": 1024,
            "on_deny": "stop",
            "max_steps": 12,
            "max_tool_calls": {"resume": 2},
            "allowed_path_prefixes": ["data", "notes"],
            "allowed_tools": ["handoff-create", "context-pack", "resume"],
            "schema": POLICY_SCHEMA,
        }));
        assert_eq!(reordered, same);
        assert_eq!(reordered.sha256(), same.sha256());
        assert_eq!(
            reordered.allowed_path_prefixes,
            Some(vec!["data".to_string(), "notes".to_string()])
        );
        let tiny = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack"],
            "budget_bytes_max": 16,
        }));
        assert_eq!(tiny.budget_bytes_max, Some(16));
    }

    #[test]
    fn policy_rejects_unknown_fields_typos_and_out_of_range_values() {
        let cases = [
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_tool": ["resume"]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "budget": 10}),
            json!({"schema": POLICY_SCHEMA}),
            json!({"allowed_tools": ["resume"]}),
            json!({"schema": "organon.runtime.policy.v2", "allowed_tools": ["resume"]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": []}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["shell"]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume", "resume"]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": "resume"}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "max_steps": 0}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "max_steps": 1001}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "max_steps": 5.0}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "max_steps": "5"}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "max_tool_calls": []}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "max_tool_calls": {"shell": 1}}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "max_tool_calls": {"resume": 0}}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "max_tool_calls": {"resume": -1}}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "on_deny": "ignore"}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "on_deny": 3}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_path_prefixes": "data"}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_path_prefixes": ["../data"]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_path_prefixes": ["data/../out"]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_path_prefixes": ["./data"]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_path_prefixes": ["/data"]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_path_prefixes": ["data/"]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_path_prefixes": ["data//x"]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_path_prefixes": ["data\\x"]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_path_prefixes": ["data:x"]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_path_prefixes": [""]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_path_prefixes": [7]}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "budget_bytes_max": 0}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "budget_bytes_max": 16_777_217}),
            json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "budget_bytes_max": "1024"}),
            json!(["not", "an", "object"]),
        ];
        for case in cases {
            let error = RuntimePolicy::parse(&case).unwrap_err();
            assert_eq!(error.code, "invalid_input", "{case}");
            assert!(
                error.message.starts_with("policy:"),
                "{case}: {}",
                error.message
            );
        }
        let typo = RuntimePolicy::parse(
            &json!({"schema": POLICY_SCHEMA, "allowed_tools": ["resume"], "allowed_tool": ["resume"]}),
        )
        .unwrap_err();
        assert!(typo.message.contains("unknown field 'allowed_tool'"));
    }

    #[test]
    fn allow_deny_matrix_covers_tools_root_paths_and_prefixes() {
        let dir = workspace();
        let root = dir.path();
        let policy = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": [
                "context-pack",
                "table-probe",
                "skill-audit",
                "handoff-create",
                "resume"
            ],
            "allowed_path_prefixes": ["data", "skills"],
            "max_steps": 64,
        }));

        // Tool allowlist.
        let plan = vec![call(
            "eval-stats",
            json!({"mode": "reliability", "n": 10, "k": 1, "c": 6}),
        )];
        let result = run(&policy, root, &plan);
        assert_eq!(result["trace"][0]["decision"], "deny");
        assert_eq!(result["trace"][0]["outcome"], "policy_denied");
        assert_eq!(result["trace"][0]["reason_code"], REASON_TOOL_NOT_ALLOWED);
        assert_eq!(result["trace"][0]["input_sha256"], Value::Null);
        assert_eq!(result["trace"][0]["result_sha256"], Value::Null);

        // Root override attempts are denied before any path or budget check.
        for arguments in [
            json!({"files": ["data/a.txt"], "root": "elsewhere"}),
            json!({"files": ["data/a.txt"], "--root": "."}),
        ] {
            let result = run(&policy, root, &[call("context-pack", arguments)]);
            assert_eq!(
                result["trace"][0]["reason_code"],
                REASON_ROOT_OVERRIDE_FORBIDDEN
            );
        }

        // context-pack files prefix check (denied before reading, so missing files still deny as prefix).
        let result = run(
            &policy,
            root,
            &[
                call("context-pack", json!({"files": ["notes/readme.md"]})),
                call("context-pack", json!({"files": ["secrets/missing.txt"]})),
                call(
                    "context-pack",
                    json!({"files": ["data/a.txt", "notes/readme.md"]}),
                ),
                call("context-pack", json!({"files": ["data/a.txt"]})),
            ],
        );
        assert_eq!(
            reasons(&result),
            vec![
                json!(REASON_PATH_PREFIX_DENIED),
                json!(REASON_PATH_PREFIX_DENIED),
                json!(REASON_PATH_PREFIX_DENIED),
                Value::Null
            ]
        );
        assert_eq!(result["trace"][3]["outcome"], "ok");
        // Segment-wise prefix matching: "data" does not allow "database".
        let result = run(
            &policy,
            root,
            &[call("context-pack", json!({"files": ["database/a.txt"]}))],
        );
        assert_eq!(result["trace"][0]["reason_code"], REASON_PATH_PREFIX_DENIED);

        // table-probe left and right paths.
        let result = run(
            &policy,
            root,
            &[
                call(
                    "table-probe",
                    json!({"left": "notes/left.csv", "left_key": ["id"]}),
                ),
                call(
                    "table-probe",
                    json!({"left": "data/left.csv", "right": "notes/left.csv", "left_key": ["id"]}),
                ),
                call(
                    "table-probe",
                    json!({"left": "data/left.csv", "left_key": ["id"]}),
                ),
            ],
        );
        assert_eq!(
            reasons(&result),
            vec![
                json!(REASON_PATH_PREFIX_DENIED),
                json!(REASON_PATH_PREFIX_DENIED),
                Value::Null
            ]
        );
        assert_eq!(result["trace"][2]["outcome"], "ok");

        // skill-audit skill_dir path.
        let result = run(
            &policy,
            root,
            &[
                call("skill-audit", json!({"skill_dir": "notes/skills/demo"})),
                call("skill-audit", json!({"skill_dir": "skills/demo"})),
            ],
        );
        assert_eq!(
            reasons(&result),
            vec![json!(REASON_PATH_PREFIX_DENIED), Value::Null]
        );
        assert_eq!(result["trace"][1]["outcome"], "ok");

        // handoff-create artifacts and resume embedded artifact paths.
        let created = run(
            &policy,
            root,
            &[
                call(
                    "handoff-create",
                    json!({"goal": "Escape", "artifacts": ["notes/readme.md"]}),
                ),
                call(
                    "handoff-create",
                    json!({"goal": "Clean", "artifacts": ["data/a.txt"]}),
                ),
            ],
        );
        assert_eq!(
            reasons(&created),
            vec![json!(REASON_PATH_PREFIX_DENIED), Value::Null]
        );
        assert_eq!(created["trace"][1]["outcome"], "ok");
        // Build a real handoff and prove resume is allowed when its pinned
        // artifact paths fall under the prefix allowlist.
        let envelope = tools::execute_named_tool(
            "handoff-create",
            &json!({"goal": "Clean", "artifacts": ["data/a.txt"]}),
            root,
        )
        .unwrap();
        let handoff_json = envelope["result"].clone();
        let resumed = run(
            &policy,
            root,
            &[call("resume", json!({"handoff_json": handoff_json}))],
        );
        assert_eq!(resumed["trace"][0]["outcome"], "ok");
        // Re-sign a handoff whose pinned path lies outside the prefixes: resume
        // is denied before the tool can check (or even hash) that artifact.
        let baseline = tools::execute_named_tool(
            "handoff-create",
            &json!({"goal": "Notes", "artifacts": ["data/a.txt"]}),
            root,
        )
        .unwrap();
        let fake = {
            let mut core_map = baseline["result"].as_object().unwrap().clone();
            core_map.remove("markdown");
            core_map.remove("handoff_id");
            core_map.insert(
                "artifacts".to_string(),
                json!([{"path": "notes/readme.md", "sha256": "0".repeat(64), "size_bytes": 1}]),
            );
            let mut value = Value::Object(core_map);
            let id = canonical_sha256(&value);
            value["handoff_id"] = json!(id);
            value
        };
        let denied_resume = run(
            &policy,
            root,
            &[call("resume", json!({"handoff_json": fake}))],
        );
        assert_eq!(
            denied_resume["trace"][0]["reason_code"],
            REASON_PATH_PREFIX_DENIED
        );

        // Prefixes omitted: notes are allowed and the tool's sandbox is the only path gate.
        let open = all_tools(None);
        let result = run(
            &open,
            root,
            &[call("context-pack", json!({"files": ["notes/readme.md"]}))],
        );
        assert_eq!(result["trace"][0]["outcome"], "ok");
    }

    #[test]
    fn lexical_path_checks_reject_escapes_absolute_and_drive_paths() {
        let dir = workspace();
        let root = dir.path();
        let policy = all_tools(Some(&["data"]));
        let absolute = root.join("data/a.txt").to_string_lossy().to_string();
        let drive = format!("C:{}", "/Windows/win.ini");
        let cases = [
            call("context-pack", json!({"files": ["../outside.txt"]})),
            call("context-pack", json!({"files": ["data/../../outside.txt"]})),
            call("context-pack", json!({"files": [absolute]})),
            call("context-pack", json!({"files": [drive]})),
            call(
                "context-pack",
                json!({"files": ["data\\..\\..\\outside.txt"]}),
            ),
            call("context-pack", json!({"files": ["/etc/passwd"]})),
            call("table-probe", json!({"left": "../outside.csv"})),
            call("skill-audit", json!({"skill_dir": ".."})),
            call("table-probe", json!({"left": "."})),
        ];
        let result = run(&policy, root, &cases);
        for (index, _) in cases.iter().enumerate() {
            assert_eq!(
                result["trace"][index]["reason_code"], REASON_PATH_OUTSIDE_ROOT,
                "case {index}"
            );
            assert_eq!(result["trace"][index]["decision"], "deny");
        }
        // Lexical normalization: an in-root `..` path normalizes before prefix matching.
        let result = run(
            &policy,
            root,
            &[
                call(
                    "context-pack",
                    json!({"files": ["data/../notes/readme.md"]}),
                ),
                call("context-pack", json!({"files": ["data/./a.txt"]})),
            ],
        );
        assert_eq!(result["trace"][0]["reason_code"], REASON_PATH_PREFIX_DENIED);
        assert_eq!(result["trace"][1]["outcome"], "ok");
        // Without allowed prefixes, traversal still fails lexically.
        let open = all_tools(None);
        let result = run(
            &open,
            root,
            &[call("context-pack", json!({"files": ["../outside.txt"]}))],
        );
        assert_eq!(result["trace"][0]["reason_code"], REASON_PATH_OUTSIDE_ROOT);
    }

    #[test]
    fn budget_bytes_max_denies_context_pack_above_the_clamp() {
        let dir = workspace();
        let root = dir.path();
        let policy = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack"],
            "allowed_path_prefixes": ["data"],
            "budget_bytes_max": 64,
        }));
        let result = run(
            &policy,
            root,
            &[
                call(
                    "context-pack",
                    json!({"files": ["data/a.txt"], "budget_bytes": 65}),
                ),
                call(
                    "context-pack",
                    json!({"files": ["data/a.txt"], "budget_bytes": 64}),
                ),
                call(
                    "context-pack",
                    json!({"files": ["data/a.txt"], "budget_bytes": 10}),
                ),
            ],
        );
        assert_eq!(
            reasons(&result),
            vec![
                json!(REASON_ARGUMENT_BUDGET_EXCEEDED),
                Value::Null,
                Value::Null
            ]
        );
        // Omitting budget_bytes uses the 65536 default, which exceeds a 64-byte clamp.
        let result = run(
            &policy,
            root,
            &[call("context-pack", json!({"files": ["data/a.txt"]}))],
        );
        assert_eq!(
            result["trace"][0]["reason_code"],
            REASON_ARGUMENT_BUDGET_EXCEEDED
        );
        // Invalid low/non-integer budgets are left for the tool to reject as tool_error.
        let result = run(
            &policy,
            root,
            &[call(
                "context-pack",
                json!({"files": ["data/a.txt"], "budget_bytes": 0}),
            )],
        );
        assert_eq!(result["trace"][0]["decision"], "allow");
        assert_eq!(result["trace"][0]["outcome"], "tool_error");
        assert_eq!(result["trace"][0]["reason_code"], "invalid_input");
        // A clamp at or above the default permits omitted budgets.
        let default_clamp = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack"],
            "budget_bytes_max": 65536,
        }));
        let result = run(
            &default_clamp,
            root,
            &[call("context-pack", json!({"files": ["data/a.txt"]}))],
        );
        assert_eq!(result["trace"][0]["outcome"], "ok");
    }

    #[test]
    fn max_steps_stops_before_unprocessed_calls_enter_the_trace() {
        let dir = workspace();
        let root = dir.path();
        let policy = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack"],
            "max_steps": 2,
        }));
        let plan: Vec<RuntimeCall> = (0..5)
            .map(|_| call("context-pack", json!({"files": ["data/a.txt"]})))
            .collect();
        let result = run(&policy, root, &plan);
        assert_eq!(result["stop_reason"], "step_budget_exhausted");
        assert_eq!(result["proposed_steps"], 5);
        assert_eq!(result["steps_attempted"], 2);
        assert_eq!(result["allowed_steps"], 2);
        assert_eq!(result["denied_steps"], 0);
        assert_eq!(result["tool_error_steps"], 0);
        assert_eq!(result["trace"].as_array().unwrap().len(), 2);
        assert_eq!(result["trace_chain_hex"].as_array().unwrap().len(), 2);
        assert_eq!(result["trace"][0]["step"], 0);
        assert_eq!(result["trace"][1]["step"], 1);
        assert_eq!(result["trace_head_sha256"], result["trace_chain_hex"][1]);
        // A plan that fits the budget completes normally.
        let exact = run(&policy, root, &plan[..2]);
        assert_eq!(exact["stop_reason"], "plan_completed");
        assert_eq!(exact["steps_attempted"], 2);
        // Denied steps also consume step budget so trace growth is bounded.
        let strict = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["resume"],
            "max_steps": 2,
        }));
        let denied_plan: Vec<RuntimeCall> = (0..4)
            .map(|_| call("context-pack", json!({"files": ["data/a.txt"]})))
            .collect();
        let result = run(&strict, root, &denied_plan);
        assert_eq!(result["stop_reason"], "step_budget_exhausted");
        assert_eq!(result["steps_attempted"], 2);
        assert_eq!(result["denied_steps"], 2);
        assert_eq!(result["trace"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn per_tool_quota_counts_only_executed_calls_and_denials_keep_quota() {
        let dir = workspace();
        let root = dir.path();
        let policy = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack"],
            "allowed_path_prefixes": ["data"],
            "max_tool_calls": {"context-pack": 1},
            "on_deny": "continue",
        }));
        let result = run(
            &policy,
            root,
            &[
                call("context-pack", json!({"files": ["notes/readme.md"]})),
                call("context-pack", json!({"files": ["data/a.txt"]})),
                call("context-pack", json!({"files": ["data/b.txt"]})),
                call("context-pack", json!({"files": ["data/a.txt"]})),
            ],
        );
        assert_eq!(
            reasons(&result),
            vec![
                json!(REASON_PATH_PREFIX_DENIED),
                Value::Null,
                json!(REASON_TOOL_CALL_BUDGET_EXCEEDED),
                json!(REASON_TOOL_CALL_BUDGET_EXCEEDED)
            ]
        );
        assert_eq!(result["allowed_steps"], 1);
        assert_eq!(result["denied_steps"], 3);
        assert_eq!(result["stop_reason"], "plan_completed");

        // A policy-allowed call that fails inside the tool still consumes its quota.
        let failing_plan = vec![
            call("context-pack", json!({"files": ["data/missing.txt"]})),
            call("context-pack", json!({"files": ["data/a.txt"]})),
        ];
        let result = run(&policy, root, &failing_plan);
        assert_eq!(result["trace"][0]["outcome"], "tool_error");
        assert_eq!(result["trace"][0]["reason_code"], "not_found");
        assert_eq!(result["trace"][1]["decision"], "deny");
        assert_eq!(
            result["trace"][1]["reason_code"],
            REASON_TOOL_CALL_BUDGET_EXCEEDED
        );
        assert_eq!(result["tool_error_steps"], 1);
        assert_eq!(result["allowed_steps"], 1);

        // A quota for another tool does not affect this one.
        let generous = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack"],
            "max_tool_calls": {"resume": 1, "context-pack": 2},
            "on_deny": "continue",
        }));
        let result = run(
            &generous,
            root,
            &[
                call("context-pack", json!({"files": ["data/a.txt"]})),
                call("context-pack", json!({"files": ["data/b.txt"]})),
                call("context-pack", json!({"files": ["data/a.txt"]})),
            ],
        );
        assert_eq!(result["allowed_steps"], 2);
        assert_eq!(result["denied_steps"], 1);
        assert_eq!(
            result["trace"][2]["reason_code"],
            REASON_TOOL_CALL_BUDGET_EXCEEDED
        );
    }

    #[test]
    fn on_deny_stop_halts_on_first_denial_and_records_it() {
        let dir = workspace();
        let root = dir.path();
        let policy = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack"],
            "on_deny": "stop",
        }));
        let plan = vec![
            call("context-pack", json!({"files": ["data/a.txt"]})),
            call("resume", json!({"handoff_json": {}})),
            call("context-pack", json!({"files": ["data/b.txt"]})),
        ];
        let result = run(&policy, root, &plan);
        assert_eq!(result["stop_reason"], "denied_policy");
        assert_eq!(result["proposed_steps"], 3);
        assert_eq!(result["steps_attempted"], 2);
        assert_eq!(result["allowed_steps"], 1);
        assert_eq!(result["denied_steps"], 1);
        assert_eq!(result["trace"].as_array().unwrap().len(), 2);
        assert_eq!(result["trace"][0]["decision"], "allow");
        assert_eq!(result["trace"][1]["decision"], "deny");
        assert_eq!(result["trace"][1]["reason_code"], REASON_TOOL_NOT_ALLOWED);
        assert_eq!(result["trace"][1]["step"], 1);

        // With on_deny continue the same plan processes every step.
        let continue_policy = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack"],
            "on_deny": "continue",
        }));
        let result = run(&continue_policy, root, &plan);
        assert_eq!(result["stop_reason"], "plan_completed");
        assert_eq!(result["steps_attempted"], 3);
        assert_eq!(result["allowed_steps"], 2);
        assert_eq!(result["denied_steps"], 1);
    }

    #[test]
    fn tool_errors_are_allowed_steps_with_clean_codes_and_no_paths() {
        let dir = workspace();
        let root = dir.path();
        let canonical_text = canonical_root(root).unwrap().to_string_lossy().to_string();
        let policy = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["table-probe", "context-pack"],
            "allowed_path_prefixes": ["data"],
            "on_deny": "stop",
        }));
        let plan = vec![
            call(
                "table-probe",
                json!({"left": "data/missing.csv", "left_key": ["id"]}),
            ),
            call(
                "context-pack",
                json!({"files": ["data/a.txt"], "bogus": true}),
            ),
            call(
                "table-probe",
                json!({"left": "data/left.csv", "left_key": ["id"]}),
            ),
        ];
        let envelope = run_batch(&policy, root, &plan).unwrap();
        let result = &envelope["result"];
        // Tool errors are not policy denials: even on_deny=stop keeps going.
        assert_eq!(result["stop_reason"], "plan_completed");
        assert_eq!(result["steps_attempted"], 3);
        assert_eq!(result["allowed_steps"], 3);
        assert_eq!(result["denied_steps"], 0);
        assert_eq!(result["tool_error_steps"], 2);
        assert_eq!(result["trace"][0]["decision"], "allow");
        assert_eq!(result["trace"][0]["outcome"], "tool_error");
        assert_eq!(result["trace"][0]["reason_code"], "not_found");
        assert_eq!(result["trace"][0]["input_sha256"], Value::Null);
        assert_eq!(result["trace"][0]["result_sha256"], Value::Null);
        assert_eq!(result["trace"][1]["outcome"], "tool_error");
        assert_eq!(result["trace"][1]["reason_code"], "invalid_input");
        assert_eq!(result["trace"][2]["outcome"], "ok");
        let serialized_trace = serde_json::to_string(&result["trace"]).unwrap();
        let serialized = serde_json::to_string(&envelope).unwrap();
        assert!(!serialized_trace.contains(&canonical_text));
        assert!(!serialized_trace.contains("missing.csv"));
        assert!(!serialized.contains(&canonical_text));
        let raw_root = root.to_string_lossy().to_string();
        assert!(!serialized_trace.contains(&raw_root));
        assert!(!serialized.contains(&raw_root));
        // The session response for a tool error carries no result and only the code.
        let mut session = RuntimeSession::new(policy, root).unwrap();
        let response = session.process(&plan[0]);
        assert_eq!(response["decision"], "allow");
        assert_eq!(response["outcome"], "tool_error");
        assert_eq!(response["reason_code"], "not_found");
        assert_eq!(response["result"], Value::Null);
        assert!(!response.to_string().contains(&canonical_text));
    }

    #[test]
    fn sanitize_error_code_keeps_slugs_and_drops_anything_else() {
        assert_eq!(sanitize_error_code("not_found"), "not_found");
        assert_eq!(
            sanitize_error_code("sandbox-violation"),
            "sandbox-violation"
        );
        assert_eq!(sanitize_error_code("invalid_input"), "invalid_input");
        assert_eq!(sanitize_error_code(""), "tool_error");
        let drive_path = format!("C:{}", "/Windows/win.ini");
        assert_eq!(sanitize_error_code(&drive_path), "tool_error");
        assert_eq!(sanitize_error_code("has space"), "tool_error");
        assert_eq!(sanitize_error_code(&"a".repeat(65)), "tool_error");
    }

    #[test]
    fn identical_plans_are_byte_identical_across_runs_and_key_orders() {
        let dir = workspace();
        let root = dir.path();
        let policy = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack", "handoff-create", "table-probe"],
            "allowed_path_prefixes": ["data"],
            "max_tool_calls": {"context-pack": 4},
            "budget_bytes_max": 1024,
        }));
        let plan = vec![
            call(
                "context-pack",
                json!({"files": ["data/a.txt", "data/b.txt"], "budget_bytes": 16}),
            ),
            call(
                "handoff-create",
                json!({"goal": "Determinism", "artifacts": ["data/a.txt"]}),
            ),
            call(
                "table-probe",
                json!({"left": "data/left.csv", "left_key": ["id"]}),
            ),
        ];
        let first = run(&policy, root, &plan);
        std::thread::sleep(Duration::from_millis(20));
        let second = run(&policy, root, &plan);
        assert_eq!(first, second);
        assert_eq!(first["trace_head_sha256"], second["trace_head_sha256"]);
        let first_envelope = run_batch(&policy, root, &plan).unwrap();
        let second_envelope = run_batch(&policy, root, &plan).unwrap();
        assert_eq!(
            serde_json::to_string(&first_envelope).unwrap(),
            serde_json::to_string(&second_envelope).unwrap()
        );
        assert_eq!(
            first_envelope["receipt"]["result_sha256"],
            second_envelope["receipt"]["result_sha256"]
        );
        assert_eq!(
            first_envelope["receipt"]["input_sha256"],
            second_envelope["receipt"]["input_sha256"]
        );
        assert_eq!(first_envelope["tool"], "runtime");
        assert_eq!(first_envelope["engine"], ENGINE);
        let result_digest = canonical_sha256(&json!({
            "tool": "runtime",
            "engine": ENGINE,
            "version": crate::VERSION,
            "result": first_envelope["result"],
        }));
        assert_eq!(first_envelope["receipt"]["result_sha256"], result_digest);
        // Reordering keys inside arguments does not change arguments_sha256 or the chain.
        let reordered_plan = vec![
            call(
                "context-pack",
                json!({"budget_bytes": 16, "files": ["data/a.txt", "data/b.txt"]}),
            ),
            call(
                "handoff-create",
                json!({"artifacts": ["data/a.txt"], "goal": "Determinism"}),
            ),
            call(
                "table-probe",
                json!({"left_key": ["id"], "left": "data/left.csv"}),
            ),
        ];
        let reordered = run_batch(&policy, root, &reordered_plan).unwrap();
        assert_eq!(
            first_envelope["result"]["trace_head_sha256"],
            reordered["result"]["trace_head_sha256"]
        );
        assert_eq!(
            first_envelope["result"]["trace"],
            reordered["result"]["trace"]
        );
    }

    #[test]
    fn empty_plan_head_is_the_domain_anchor() {
        let dir = workspace();
        let policy = all_tools(None);
        let envelope = run_batch(&policy, dir.path(), &[]).unwrap();
        let result = &envelope["result"];
        assert_eq!(result["schema"], RUN_SCHEMA);
        assert_eq!(result["stop_reason"], "plan_completed");
        assert_eq!(result["proposed_steps"], 0);
        assert_eq!(result["steps_attempted"], 0);
        assert_eq!(result["trace"], json!([]));
        assert_eq!(result["trace_chain_hex"], json!([]));
        assert_eq!(result["trace_head_sha256"], trace_anchor_hex());
        assert_eq!(trace_anchor_hex(), sha256_hex(b"organon.runtime.trace.v1"));
        assert_eq!(
            decode_sha256_hex(&trace_anchor_hex()).unwrap(),
            trace_anchor_raw()
        );
    }

    #[test]
    fn unknown_tools_and_plan_shapes_are_handled_strictly() {
        let dir = workspace();
        let policy = all_tools(None);
        // Unknown proposed tool names are denied, never dispatched to a shell.
        let result = run(
            &policy,
            dir.path(),
            &[
                call("shell", json!({"cmd": "echo hi"})),
                RuntimeCall {
                    tool: "未知工具".to_string(),
                    arguments: json!({"x": "世界"}),
                },
            ],
        );
        assert_eq!(result["trace"][0]["tool"], "shell");
        assert_eq!(result["trace"][0]["reason_code"], REASON_TOOL_NOT_ALLOWED);
        assert_eq!(result["trace"][1]["tool"], "未知工具");
        assert_eq!(result["trace"][1]["reason_code"], REASON_TOOL_NOT_ALLOWED);
        assert_eq!(result["denied_steps"], 2);

        for bad in [
            json!({"calls": []}),
            json!([1]),
            json!([{}]),
            json!([{"tool": 7}]),
            json!([{"tool": "resume", "extra": true}]),
            json!([{"tool": "resume", "arguments": []}]),
            json!([{"tool": "resume", "arguments": null}]),
        ] {
            let error = parse_plan(&bad).unwrap_err();
            assert_eq!(error.code, "invalid_input", "{bad}");
        }
        let plan = parse_plan(&json!([
            {"tool": "resume"},
            {"tool": "context-pack", "arguments": {"files": ["data/a.txt"]}}
        ]))
        .unwrap();
        assert_eq!(plan[0].arguments, json!({}));
        assert_eq!(plan[1].arguments, json!({"files": ["data/a.txt"]}));
    }

    #[test]
    fn session_and_batch_share_the_same_state_machine_and_trace_head() {
        let dir = workspace();
        let root = dir.path();
        let policy = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack"],
            "allowed_path_prefixes": ["data"],
            "max_tool_calls": {"context-pack": 3},
        }));
        let calls = vec![
            call("context-pack", json!({"files": ["data/a.txt"]})),
            call("table-probe", json!({"left": "data/left.csv"})),
            call("context-pack", json!({"files": ["notes/readme.md"]})),
            call("context-pack", json!({"files": ["data/b.txt"]})),
        ];
        let batch = run(&policy, root, &calls);

        let mut session = RuntimeSession::new(policy, root).unwrap();
        let mut responses = Vec::new();
        for (index, call_value) in calls
            .iter()
            .map(|call| json!({"tool": call.tool, "arguments": call.arguments}))
            .enumerate()
        {
            let outcome = handle_session_line(&mut session, &call_value.to_string());
            assert!(!outcome.close);
            let response: Value = serde_json::from_str(&outcome.response.unwrap()).unwrap();
            assert_eq!(response["step"], index);
            assert_eq!(response["done"], false);
            assert_eq!(response["stop_reason"], Value::Null);
            responses.push(response);
        }
        assert_eq!(responses[0]["decision"], "allow");
        assert_eq!(responses[0]["outcome"], "ok");
        assert_eq!(responses[0]["result"]["tool"], "context-pack");
        assert_eq!(responses[1]["decision"], "deny");
        assert_eq!(responses[1]["reason_code"], REASON_TOOL_NOT_ALLOWED);
        assert_eq!(responses[1]["result"], Value::Null);
        assert_eq!(responses[2]["reason_code"], REASON_PATH_PREFIX_DENIED);
        assert_eq!(responses[3]["outcome"], "ok");
        assert_eq!(
            responses[3]["trace_head_sha256"],
            batch["trace_head_sha256"]
        );

        let stop = handle_session_line(&mut session, r#"{"command": "stop"}"#);
        assert!(stop.close);
        let stop_response: Value = serde_json::from_str(&stop.response.unwrap()).unwrap();
        assert_eq!(stop_response["done"], true);
        assert_eq!(stop_response["decision"], "stop");
        assert_eq!(stop_response["outcome"], "stopped");
        assert_eq!(stop_response["stop_reason"], "client_stop");
        assert_eq!(stop_response["step"], 4);
        assert_eq!(
            stop_response["trace_head_sha256"],
            batch["trace_head_sha256"]
        );
        assert_eq!(
            session.trace(),
            batch["trace"].as_array().unwrap().as_slice()
        );
        assert_eq!(
            session.trace_chain_hex(),
            batch["trace_chain_hex"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap().to_string())
                .collect::<Vec<_>>()
                .as_slice()
        );
        assert_eq!(session.stop_reason(), Some("client_stop"));
    }

    #[test]
    fn session_handles_budget_stop_policy_finished_errors_and_stdio_loop() {
        let dir = workspace();
        let root = dir.path();
        // Step budget exhaustion in a session.
        let policy = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack"],
            "max_steps": 1,
        }));
        let mut session = RuntimeSession::new(policy, root).unwrap();
        let first = handle_session_line(
            &mut session,
            r#"{"tool":"context-pack","arguments":{"files":["data/a.txt"]}}"#,
        );
        let first: Value = serde_json::from_str(&first.response.unwrap()).unwrap();
        assert_eq!(first["done"], false);
        let head_after_first = first["trace_head_sha256"].clone();
        let second = handle_session_line(
            &mut session,
            r#"{"tool":"context-pack","arguments":{"files":["data/b.txt"]}}"#,
        );
        let second: Value = serde_json::from_str(&second.response.unwrap()).unwrap();
        assert_eq!(second["done"], true);
        assert_eq!(second["decision"], "stop");
        assert_eq!(second["stop_reason"], "step_budget_exhausted");
        assert_eq!(second["trace_head_sha256"], head_after_first);
        assert_eq!(session.trace().len(), 1);
        let third = handle_session_line(
            &mut session,
            r#"{"tool":"context-pack","arguments":{"files":["data/b.txt"]}}"#,
        );
        let third: Value = serde_json::from_str(&third.response.unwrap()).unwrap();
        assert_eq!(
            third,
            json!({"error": "session_already_finished", "done": true})
        );
        assert_eq!(session.trace().len(), 1);

        // on_deny=stop ends the session on the first denial.
        let strict = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["resume"],
            "on_deny": "stop",
        }));
        let mut session = RuntimeSession::new(strict, root).unwrap();
        let denied = handle_session_line(&mut session, r#"{"tool":"context-pack","arguments":{}}"#);
        let denied: Value = serde_json::from_str(&denied.response.unwrap()).unwrap();
        assert_eq!(denied["done"], true);
        assert_eq!(denied["stop_reason"], "denied_policy");
        assert_eq!(denied["decision"], "deny");
        assert_eq!(denied["reason_code"], REASON_TOOL_NOT_ALLOWED);
        let after = handle_session_line(&mut session, r#"{"command":"stop"}"#);
        assert!(after.close);
        let after: Value = serde_json::from_str(&after.response.unwrap()).unwrap();
        assert_eq!(
            after,
            json!({"error": "session_already_finished", "done": true})
        );
        assert_eq!(session.trace().len(), 1);

        // Stdio loop: blank lines ignored, invalid requests answered, EOF exits 0.
        let loop_policy = policy_from(json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["resume"],
        }));
        let mut session = RuntimeSession::new(loop_policy, root).unwrap();
        let input = concat!(
            "\n",
            "{broken\n",
            "{\"tool\":7}\n",
            "{\"command\":\"bogus\"}\n",
            "{\"tool\":\"resume\",\"arguments\":[],\"extra\":1}\n",
            "{\"tool\":\"resume\",\"arguments\":{}}\n",
        );
        let mut output: Vec<u8> = Vec::new();
        let code = run_session_stdio(&mut session, input.as_bytes(), &mut output);
        assert_eq!(code, 0);
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 5, "{text}");
        assert_eq!(lines[0], json!({"error": "invalid_request", "done": false}));
        assert!(lines[1]["error"].is_string());
        assert!(lines[2]["error"].is_string());
        assert!(lines[3]["error"].is_string());
        assert!(lines[4]["decision"].is_string());
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn chain_step_matches_manual_sha256_formula() {
        let entry = json!({"step": 0, "tool": "resume", "decision": "allow"});
        let prev = trace_anchor_raw();
        let next = chain_step(&prev, &entry);
        let mut manual = Vec::new();
        manual.extend_from_slice(&prev);
        manual.extend_from_slice(canonical_json(&entry).as_bytes());
        assert_eq!(hex_encode(&next), sha256_hex(&manual));
        assert_eq!(decode_sha256_hex(&hex_encode(&next)).unwrap(), next);
        assert!(decode_sha256_hex("not-hex").is_none());
        assert!(decode_sha256_hex(&"A".repeat(64)).is_none());
    }
}
