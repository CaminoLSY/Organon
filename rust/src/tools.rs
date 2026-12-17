//! Shared tool dispatch used by both the CLI and the MCP server.
//!
//! Every function accepts already-parsed JSON arguments, validates their
//! shape, normalises them into a canonical input object, calls the pure
//! computation and wraps the result with `receipt::finish`. Because the CLI
//! and MCP layers funnel into these functions, identical inputs produce
//! identical `input_sha256` and `result_sha256` values regardless of entry
//! point.

use crate::context_pack::{
    self, ContextRequest, DEFAULT_CONTEXT_BUDGET, MAX_CONTEXT_BUDGET, MAX_CONTEXT_FILES,
};
use crate::handoff;
use crate::rational::fraction_string;
use crate::receipt::finish;
use crate::skill_audit::audit_with_receipt;
use crate::stats::{
    evalue_combine_value, judge_calibration_value, multiplicity_value, reliability_value,
};
use crate::table_probe::{probe_with_receipt, ProbeRequest};
use crate::two_by_two::{crossed_effects_value, event_counts_value, parse_cell_json};
use crate::{ToolError, DEFAULT_MAX_BYTES};
use num_rational::BigRational;
use serde_json::{json, Map, Value};
use std::path::Path;

fn object<'a>(args: &'a Value, allowed: &[&str]) -> Result<&'a Map<String, Value>, ToolError> {
    let map = args
        .as_object()
        .ok_or_else(|| ToolError::invalid("arguments must be a JSON object"))?;
    for key in map.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(ToolError::invalid(format!("unknown argument: {key}")));
        }
    }
    Ok(map)
}

fn required_i64(map: &Map<String, Value>, key: &str) -> Result<i64, ToolError> {
    match map.get(key) {
        None | Some(Value::Null) => Err(ToolError::invalid(format!(
            "missing required argument: {key}"
        ))),
        Some(Value::Number(number)) => number
            .as_i64()
            .ok_or_else(|| ToolError::invalid(format!("{key} must be an integer"))),
        Some(_) => Err(ToolError::invalid(format!("{key} must be an integer"))),
    }
}

fn aliased_i64(map: &Map<String, Value>, primary: &str, alias: &str) -> Result<i64, ToolError> {
    if map.contains_key(primary) {
        required_i64(map, primary)
    } else {
        required_i64(map, alias)
    }
}

fn optional_i64(map: &Map<String, Value>, key: &str) -> Result<Option<i64>, ToolError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_i64()
            .map(Some)
            .ok_or_else(|| ToolError::invalid(format!("{key} must be an integer"))),
        Some(_) => Err(ToolError::invalid(format!("{key} must be an integer"))),
    }
}

fn optional_f64(map: &Map<String, Value>, key: &str, default: f64) -> Result<f64, ToolError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Number(number)) => number
            .as_f64()
            .ok_or_else(|| ToolError::invalid(format!("{key} must be a number"))),
        Some(_) => Err(ToolError::invalid(format!("{key} must be a number"))),
    }
}

fn required_string(map: &Map<String, Value>, key: &str) -> Result<String, ToolError> {
    match map.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        Some(_) => Err(ToolError::invalid(format!("{key} must be a string"))),
        None => Err(ToolError::invalid(format!(
            "missing required argument: {key}"
        ))),
    }
}

fn optional_string(map: &Map<String, Value>, key: &str) -> Result<Option<String>, ToolError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(ToolError::invalid(format!("{key} must be a string"))),
    }
}

fn optional_string_array(map: &Map<String, Value>, key: &str) -> Result<Vec<String>, ToolError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::String(text) => Ok(text.clone()),
                _ => Err(ToolError::invalid(format!(
                    "{key} must be an array of strings"
                ))),
            })
            .collect(),
        Some(_) => Err(ToolError::invalid(format!(
            "{key} must be an array of strings"
        ))),
    }
}

/// Built-in tool registry names accepted in runtime policies and proposed calls.
pub const NAMED_TOOLS: [&str; 7] = [
    "eval-stats",
    "two-by-two",
    "table-probe",
    "skill-audit",
    "context-pack",
    "handoff-create",
    "resume",
];

fn dispatch_mode_tool(
    args: &Value,
    handler: fn(&str, &Value) -> Result<Value, ToolError>,
) -> Result<Value, ToolError> {
    let map = args
        .as_object()
        .ok_or_else(|| ToolError::invalid("arguments must be a JSON object"))?;
    let Some(mode) = map.get("mode").and_then(Value::as_str) else {
        return Err(ToolError::invalid(
            "argument 'mode' is required and must be a string",
        ));
    };
    let mut rest = map.clone();
    rest.remove("mode");
    handler(mode, &Value::Object(rest))
}

/// Execute one built-in tool by registry name with already-parsed JSON arguments.
///
/// This is the single dispatch point shared by the CLI, the MCP server and the
/// local runtime: argument validation, sandbox resolution and receipt generation
/// all happen inside the wrapped tool functions. `table_max_bytes` applies the
/// optional server-side ceiling for `table-probe` (`Some(limit)` for MCP, `None`
/// for CLI and runtime parity).
pub fn execute_named_tool_with_table_cap(
    name: &str,
    args: &Value,
    root: &Path,
    table_max_bytes: Option<u64>,
) -> Result<Value, ToolError> {
    match name {
        "eval-stats" => dispatch_mode_tool(args, eval_stats),
        "two-by-two" => dispatch_mode_tool(args, two_by_two),
        "table-probe" => table_probe(args, root, table_max_bytes),
        "skill-audit" => skill_audit(args, root),
        "context-pack" => context_pack(args, root),
        "handoff-create" => handoff_create(args, root),
        "resume" => resume(args, root),
        other => Err(ToolError::invalid(format!("unknown tool: {other}"))),
    }
}

/// Execute one built-in tool by registry name with CLI/runtime semantics.
pub fn execute_named_tool(name: &str, args: &Value, root: &Path) -> Result<Value, ToolError> {
    execute_named_tool_with_table_cap(name, args, root, None)
}

/// Dispatch an `eval-stats` mode. `mode` accepts hyphen or underscore forms.
pub fn eval_stats(mode: &str, args: &Value) -> Result<Value, ToolError> {
    match mode.replace('_', "-").as_str() {
        "reliability" => eval_stats_reliability(args),
        "judge-calibration" => eval_stats_judge(args),
        "multiplicity" => eval_stats_multiplicity(args),
        "evalue-combine" => eval_stats_evalue(args),
        other => Err(ToolError::invalid(format!(
            "unknown eval-stats mode: {other}; expected reliability, judge-calibration, multiplicity or evalue-combine"
        ))),
    }
}

fn reliability_case(map: &Map<String, Value>) -> Result<(Value, Value), ToolError> {
    let n = aliased_i64(map, "n", "trials")?;
    let k = required_i64(map, "k")?;
    let c = aliased_i64(map, "c", "successes")?;
    let alpha = optional_f64(map, "alpha", 0.05)?;
    let result = reliability_value(n, c, k, alpha)?;
    let input = json!({"n": n, "k": k, "c": c, "alpha": alpha});
    Ok((input, result))
}

fn eval_stats_reliability(args: &Value) -> Result<Value, ToolError> {
    let map = object(
        args,
        &["n", "k", "c", "alpha", "trials", "successes", "cases"],
    )?;
    if let Some(cases_value) = map.get("cases") {
        if map.len() != 1 {
            return Err(ToolError::invalid(
                "provide either cases or a single reliability case, not both",
            ));
        }
        let cases = cases_value
            .as_array()
            .ok_or_else(|| ToolError::invalid("cases must be an array of objects"))?;
        if cases.is_empty() {
            return Err(ToolError::invalid("cases must contain at least one case"));
        }
        let mut inputs = Vec::with_capacity(cases.len());
        let mut results = Vec::with_capacity(cases.len());
        for case in cases {
            let case_map = case
                .as_object()
                .ok_or_else(|| ToolError::invalid("each case must be an object"))?;
            for key in case_map.keys() {
                if !["n", "k", "c", "alpha", "trials", "successes"].contains(&key.as_str()) {
                    return Err(ToolError::invalid(format!(
                        "unknown argument in case: {key}"
                    )));
                }
            }
            let (input, result) = reliability_case(case_map)?;
            inputs.push(input);
            results.push(result);
        }
        let result = json!({"count": results.len(), "results": results});
        return Ok(finish(
            "eval-stats.reliability",
            &json!({"cases": inputs}),
            result,
        ));
    }
    let (input, result) = reliability_case(map)?;
    Ok(finish("eval-stats.reliability", &input, result))
}

fn eval_stats_judge(args: &Value) -> Result<Value, ToolError> {
    let map = object(args, &["flagged", "total", "tp", "fn", "tn", "fp", "alpha"])?;
    let flagged = required_i64(map, "flagged")?;
    let total = required_i64(map, "total")?;
    let tp = required_i64(map, "tp")?;
    let fn_count = required_i64(map, "fn")?;
    let tn = required_i64(map, "tn")?;
    let fp = required_i64(map, "fp")?;
    let alpha = optional_f64(map, "alpha", 0.05)?;
    let result = judge_calibration_value(flagged, total, tp, fn_count, tn, fp, alpha)?;
    let input = json!({
        "flagged": flagged,
        "total": total,
        "tp": tp,
        "fn": fn_count,
        "tn": tn,
        "fp": fp,
        "alpha": alpha,
    });
    Ok(finish("eval-stats.judge-calibration", &input, result))
}

fn eval_stats_multiplicity(args: &Value) -> Result<Value, ToolError> {
    let map = object(args, &["pvalues", "alpha"])?;
    let alpha = optional_f64(map, "alpha", 0.05)?;
    let raw = map
        .get("pvalues")
        .ok_or_else(|| ToolError::invalid("missing required argument: pvalues"))?;
    let items = raw
        .as_array()
        .ok_or_else(|| ToolError::invalid("pvalues must be an array of numbers"))?;
    let mut pvalues = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::Number(number) => pvalues.push(
                number
                    .as_f64()
                    .ok_or_else(|| ToolError::invalid("pvalues must be finite numbers"))?,
            ),
            _ => return Err(ToolError::invalid("pvalues must be an array of numbers")),
        }
    }
    let result = multiplicity_value(&pvalues, alpha)?;
    let input = json!({"pvalues": pvalues, "alpha": alpha});
    Ok(finish("eval-stats.multiplicity", &input, result))
}

fn evalue_token(value: &Value) -> Result<String, ToolError> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(number) => Ok(number.to_string()),
        _ => Err(ToolError::invalid(
            "evalues must contain only numbers or decimal strings",
        )),
    }
}

fn eval_stats_evalue(args: &Value) -> Result<Value, ToolError> {
    let map = object(args, &["evalues", "alpha"])?;
    let alpha = match map.get("alpha") {
        None | Some(Value::Null) => "0.05".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(_) => {
            return Err(ToolError::invalid(
                "alpha must be a number or decimal string",
            ))
        }
    };
    let raw = map
        .get("evalues")
        .ok_or_else(|| ToolError::invalid("missing required argument: evalues"))?;
    let items = raw
        .as_array()
        .ok_or_else(|| ToolError::invalid("evalues must be an array"))?;
    let mut evalues = Vec::with_capacity(items.len());
    for item in items {
        evalues.push(evalue_token(item)?);
    }
    let result = evalue_combine_value(&evalues, &alpha)?;
    let input = json!({"evalues": evalues, "alpha": alpha});
    Ok(finish("eval-stats.evalue-combine", &input, result))
}

fn cell_pair(map: &Map<String, Value>, key: &str) -> Result<[Option<BigRational>; 2], ToolError> {
    let raw = map
        .get(key)
        .ok_or_else(|| ToolError::invalid(format!("missing required argument: {key}")))?;
    let items = raw.as_array().ok_or_else(|| {
        ToolError::invalid(format!(
            "{key} must be an array of two cells [baseline, changed]"
        ))
    })?;
    if items.len() != 2 {
        return Err(ToolError::invalid(format!(
            "{key} must contain exactly two cells [baseline, changed]"
        )));
    }
    Ok([parse_cell_json(&items[0])?, parse_cell_json(&items[1])?])
}

fn canonical_cell(cell: &Option<BigRational>) -> Value {
    match cell {
        Some(value) => Value::String(fraction_string(value)),
        None => Value::Null,
    }
}

/// Dispatch a `two-by-two` mode (`event-counts` or `crossed-effects`).
pub fn two_by_two(mode: &str, args: &Value) -> Result<Value, ToolError> {
    match mode.replace('_', "-").as_str() {
        "event-counts" => {
            let map = object(args, &["total", "a", "b", "either", "discordant"])?;
            let total = required_i64(map, "total")?;
            let a = required_i64(map, "a")?;
            let b = required_i64(map, "b")?;
            let either = optional_i64(map, "either")?;
            let discordant = optional_i64(map, "discordant")?;
            let result = event_counts_value(total, a, b, either, discordant)?;
            let input = json!({
                "total": total,
                "a": a,
                "b": b,
                "either": either,
                "discordant": discordant,
            });
            Ok(finish("two-by-two.event-counts", &input, result))
        }
        "crossed-effects" => {
            let map = object(args, &["first", "second"])?;
            let first = cell_pair(map, "first")?;
            let second = cell_pair(map, "second")?;
            let input = json!({
                "first": [canonical_cell(&first[0]), canonical_cell(&first[1])],
                "second": [canonical_cell(&second[0]), canonical_cell(&second[1])],
            });
            let result = crossed_effects_value(first, second)?;
            Ok(finish("two-by-two.crossed-effects", &input, result))
        }
        other => Err(ToolError::invalid(format!(
            "unknown two-by-two mode: {other}; expected event-counts or crossed-effects"
        ))),
    }
}

/// Sandboxed streaming table audit (`table-probe`).
///
/// `cap` is the server-side ceiling for `max_bytes` (MCP); CLI callers pass
/// `None` because the flag is user-supplied directly.
pub fn table_probe(args: &Value, root: &Path, cap: Option<u64>) -> Result<Value, ToolError> {
    let map = object(
        args,
        &[
            "left",
            "left_key",
            "right",
            "right_key",
            "missing",
            "column_missing",
            "right_column_missing",
            "time",
            "delimiter",
            "max_bytes",
        ],
    )?;
    let left = required_string(map, "left")?;
    if left.trim().is_empty() {
        return Err(ToolError::invalid(
            "left must be a non-empty path relative to the sandbox root",
        ));
    }
    let left_key = optional_string_array(map, "left_key")?;
    let right = optional_string(map, "right")?;
    let right_key_raw = optional_string_array(map, "right_key")?;
    let right_key = if right_key_raw.is_empty() {
        None
    } else {
        Some(right_key_raw)
    };
    let missing = optional_string_array(map, "missing")?;
    let column_missing = optional_string_array(map, "column_missing")?;
    let right_column_missing = optional_string_array(map, "right_column_missing")?;
    let time = optional_string(map, "time")?;
    let delimiter = optional_string(map, "delimiter")?;
    let requested = optional_i64(map, "max_bytes")?;
    let max_bytes = match (requested, cap) {
        (Some(value), _) if value < 0 => {
            return Err(ToolError::invalid(
                "max_bytes must be a nonnegative integer",
            ))
        }
        (Some(value), Some(limit)) if value as u64 > limit => {
            return Err(ToolError::invalid(format!(
                "max_bytes {value} exceeds the server limit of {limit} bytes"
            )))
        }
        (Some(value), _) => value as u64,
        (None, Some(limit)) => limit,
        (None, None) => DEFAULT_MAX_BYTES,
    };
    let request = ProbeRequest {
        left,
        left_key,
        right,
        right_key,
        missing,
        column_missing,
        right_column_missing,
        time,
        delimiter,
        max_bytes,
    };
    probe_with_receipt(root, &request)
}

/// Sandboxed mechanical skill audit (`skill-audit`).
pub fn skill_audit(args: &Value, root: &Path) -> Result<Value, ToolError> {
    let map = object(args, &["skill_dir"])?;
    let skill_dir = required_string(map, "skill_dir")?;
    if skill_dir.trim().is_empty() {
        return Err(ToolError::invalid(
            "skill_dir must be a non-empty path relative to the sandbox root",
        ));
    }
    audit_with_receipt(root, &skill_dir)
}

fn required_string_array(map: &Map<String, Value>, key: &str) -> Result<Vec<String>, ToolError> {
    match map.get(key) {
        None | Some(Value::Null) => Err(ToolError::invalid(format!(
            "missing required argument: {key}"
        ))),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::String(text) => Ok(text.clone()),
                _ => Err(ToolError::invalid(format!(
                    "{key} must be an array of strings"
                ))),
            })
            .collect(),
        Some(_) => Err(ToolError::invalid(format!(
            "{key} must be an array of strings"
        ))),
    }
}

/// Budgeted context packing with explicit omission accounting (`context-pack`).
///
/// `files` are relative paths under `root`; `budget_bytes` defaults to 64 KiB
/// and must lie in `1..=16777216`.
pub fn context_pack(args: &Value, root: &Path) -> Result<Value, ToolError> {
    let map = object(args, &["files", "budget_bytes"])?;
    let files = required_string_array(map, "files")?;
    if files.is_empty() {
        return Err(ToolError::invalid("files must contain at least one path"));
    }
    if files.len() > MAX_CONTEXT_FILES {
        return Err(ToolError::limit(format!(
            "at most {MAX_CONTEXT_FILES} candidate files may be requested"
        )));
    }
    let budget_bytes = match optional_i64(map, "budget_bytes")? {
        None => DEFAULT_CONTEXT_BUDGET,
        Some(value) if (1..=MAX_CONTEXT_BUDGET as i64).contains(&value) => value as u64,
        Some(_) => {
            return Err(ToolError::invalid(format!(
                "budget_bytes must be between 1 and {MAX_CONTEXT_BUDGET}"
            )))
        }
    };
    context_pack::pack_with_receipt(
        root,
        &ContextRequest {
            files,
            budget_bytes,
        },
    )
}

/// Create a content-addressed handoff (`handoff-create`).
pub fn handoff_create(args: &Value, root: &Path) -> Result<Value, ToolError> {
    handoff::create_with_receipt(root, args)
}

/// Verify a handoff and check its pinned artifacts (`resume`).
///
/// Arguments are `{handoff_json: <object>}` (MCP shape) or
/// `{handoff: <object>}`. The handoff object may be the raw result (core plus
/// `handoff_id`, optionally `markdown`) or a full `{result: {...}}` envelope.
/// The CLI wraps its parsed `--handoff` / `--input-json` document in
/// `handoff_json` before calling this function so receipts match MCP.
pub fn resume(args: &Value, root: &Path) -> Result<Value, ToolError> {
    let map = object(args, &["handoff_json", "handoff"])?;
    let value = match (map.get("handoff_json"), map.get("handoff")) {
        (Some(value), None) | (None, Some(value)) => value,
        _ => {
            return Err(ToolError::invalid(
                "provide exactly one of handoff_json or handoff",
            ))
        }
    };
    if !value.is_object() {
        return Err(ToolError::invalid("handoff must be a JSON object"));
    }
    handoff::resume_with_receipt(root, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_and_equivalent_forms_share_receipts() {
        let canonical = eval_stats("reliability", &json!({"n": 10, "k": 1, "c": 6})).unwrap();
        let aliased = eval_stats(
            "reliability",
            &json!({"trials": 10, "k": 1, "successes": 6, "alpha": 0.05}),
        )
        .unwrap();
        assert_eq!(canonical, aliased);
        assert_eq!(canonical["result"]["pass_at_k_unbiased"]["exact"], "3/5");

        let fraction = two_by_two(
            "crossed-effects",
            &json!({"first": ["1/2", "3/4"], "second": ["1/2", "1"]}),
        )
        .unwrap();
        let decimal = two_by_two(
            "crossed_effects",
            &json!({"first": [0.5, 0.75], "second": ["0.5", 1]}),
        )
        .unwrap();
        assert_eq!(fraction, decimal);
        assert_eq!(fraction["result"]["additive_interaction"], "1/4");
    }

    #[test]
    fn batch_reliability_and_argument_validation() {
        let batch = eval_stats(
            "reliability",
            &json!({"cases": [
                {"n": 10, "k": 1, "c": 6},
                {"trials": 10, "successes": 6, "k": 3, "alpha": 0.1}
            ]}),
        )
        .unwrap();
        assert_eq!(batch["result"]["count"], 2);
        assert_eq!(
            batch["result"]["results"][0]["pass_at_k_unbiased"]["exact"],
            "3/5"
        );
        assert_eq!(
            batch["result"]["results"][1]["pass_at_k_unbiased"]["exact"],
            "29/30"
        );
        assert_eq!(batch["result"]["results"][1]["alpha"], 0.1);

        assert!(eval_stats(
            "reliability",
            &json!({"n": 10, "k": 1, "c": 6, "cases": []})
        )
        .is_err());
        assert!(eval_stats("reliability", &json!({"cases": []})).is_err());
        assert!(eval_stats("reliability", &json!({"n": 10, "k": 1, "c": 6, "bogus": 1})).is_err());
        assert!(eval_stats("nope", &json!({})).is_err());
        assert!(two_by_two("event-counts", &json!({"total": 10, "a": 2})).is_err());
        assert!(two_by_two(
            "crossed-effects",
            &json!({"first": ["1"], "second": ["1", "2"]})
        )
        .is_err());
        assert!(eval_stats("multiplicity", &json!({"pvalues": [0.1, "x"]})).is_err());
        assert!(eval_stats("evalue-combine", &json!({"evalues": [2, true]})).is_err());
    }

    #[test]
    fn table_probe_respects_server_cap_and_normalises_markers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("left.csv"), b"id,v\na,1\na,2\n").unwrap();
        let without_cap = table_probe(
            &json!({"left": "left.csv", "left_key": ["id"]}),
            dir.path(),
            None,
        )
        .unwrap();
        let with_cap = table_probe(
            &json!({"left": "left.csv", "left_key": ["id"], "max_bytes": DEFAULT_MAX_BYTES}),
            dir.path(),
            Some(DEFAULT_MAX_BYTES),
        )
        .unwrap();
        assert_eq!(without_cap, with_cap);

        let over_cap = table_probe(
            &json!({"left": "left.csv", "max_bytes": DEFAULT_MAX_BYTES + 1}),
            dir.path(),
            Some(DEFAULT_MAX_BYTES),
        )
        .unwrap_err();
        assert_eq!(over_cap.code, "invalid_input");

        // Marker order and duplicates are normalised in the input hash.
        let plain = table_probe(
            &json!({"left": "left.csv", "left_key": ["id"], "missing": ["NA", "-"]}),
            dir.path(),
            None,
        )
        .unwrap();
        let reordered = table_probe(
            &json!({"left": "left.csv", "left_key": ["id"], "missing": ["-", "NA", "NA"]}),
            dir.path(),
            None,
        )
        .unwrap();
        assert_eq!(plain, reordered);
    }

    #[test]
    fn skill_audit_tool_rejects_bad_shapes() {
        let dir = tempfile::tempdir().unwrap();
        assert!(skill_audit(&json!({}), dir.path()).is_err());
        assert!(skill_audit(&json!({"skill_dir": ""}), dir.path()).is_err());
        assert!(skill_audit(&json!({"skill_dir": "x", "extra": true}), dir.path()).is_err());
        assert_eq!(
            skill_audit(&json!({"skill_dir": "x"}), dir.path())
                .unwrap_err()
                .code,
            "not_found"
        );
    }

    #[test]
    fn context_pack_tool_defaults_and_validation() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.md"), b"hello").unwrap();
        let defaulted = context_pack(&json!({"files": ["a.md"]}), dir.path()).unwrap();
        assert_eq!(defaulted["tool"], "context-pack");
        assert_eq!(defaulted["result"]["budget_bytes"], DEFAULT_CONTEXT_BUDGET);
        assert_eq!(defaulted["result"]["files"][0]["content"], "hello");
        let explicit = context_pack(
            &json!({"files": ["a.md"], "budget_bytes": DEFAULT_CONTEXT_BUDGET}),
            dir.path(),
        )
        .unwrap();
        assert_eq!(defaulted, explicit);
        for bad in [
            json!({}),
            json!({"files": []}),
            json!({"files": ["a.md"], "budget_bytes": 0}),
            json!({"files": ["a.md"], "budget_bytes": MAX_CONTEXT_BUDGET + 1}),
            json!({"files": ["a.md"], "extra": true}),
            json!({"files": "a.md"}),
        ] {
            assert_eq!(
                context_pack(&bad, dir.path()).unwrap_err().code,
                "invalid_input",
                "{bad}"
            );
        }
        let traversal = context_pack(&json!({"files": ["../a.md"]}), dir.path()).unwrap_err();
        assert_eq!(traversal.code, "sandbox_violation");
    }

    #[test]
    fn resume_tool_requires_exactly_one_handoff_shape() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [
            json!({}),
            json!({"handoff_json": "nope"}),
            json!({"handoff_json": {}, "handoff": {}}),
            json!({"handoff_json": {}, "extra": 1}),
        ] {
            assert_eq!(
                resume(&bad, dir.path()).unwrap_err().code,
                "invalid_input",
                "{bad}"
            );
        }
    }
}
