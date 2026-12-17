//! Offline verification and replay for `organon runtime` traces.
//!
//! [`verify_document`] recomputes the hash chain from the public trace entries
//! and checks step indices, field shapes, digests and summary counts. It never
//! executes tools. [`verify_command`] additionally supports an out-of-band
//! `--expected-head` anchor and a `--re-execute` replay that runs the same plan
//! and policy again in the sandbox root and compares every recorded digest.
//!
//! Trust boundary: SHA-256 digests detect tampering relative to a trusted head,
//! but they are not signatures. An attacker who rewrites the trace and
//! re-chains it produces a self-consistent trace, so pin `trace_head_sha256`
//! out of band (for example in a prior handoff, log or release note) and pass
//! it as `--expected-head`; the replay flag separately proves that the current
//! workspace files still reproduce the recorded digests.

use crate::receipt::{canonical_sha256, finish, is_sha256_hex};
use crate::runtime::{
    self, chain_step, hex_encode, RuntimePolicy, RUN_SCHEMA, STOP_CLIENT_STOP, STOP_DENIED_POLICY,
    STOP_PLAN_COMPLETED, STOP_STEP_BUDGET_EXHAUSTED,
};
use crate::ToolError;
use serde_json::{json, Map, Value};
use std::path::Path;

/// `schema` value of a verification result.
pub const VERIFY_SCHEMA: &str = "organon.runtime.verify.v1";
const ENTRY_FIELDS: [&str; 8] = [
    "step",
    "tool",
    "arguments_sha256",
    "decision",
    "outcome",
    "reason_code",
    "input_sha256",
    "result_sha256",
];

fn tampered(message: impl Into<String>) -> ToolError {
    ToolError::new("trace_tampered", message.into())
}

fn trace_invalid(message: impl Into<String>) -> ToolError {
    ToolError::new("trace_invalid", message.into())
}

fn replay_mismatch(message: impl Into<String>) -> ToolError {
    ToolError::new("replay_mismatch", message.into())
}

fn entry_bad(index: usize, detail: impl AsRef<str>) -> ToolError {
    tampered(format!("mismatch_at_step: {index}: {}", detail.as_ref()))
}

/// Locate the trace document inside an envelope, result object or minimal object.
fn trace_document(doc: &Value) -> Result<&Value, ToolError> {
    let map = doc
        .as_object()
        .ok_or_else(|| trace_invalid("trace document must be a JSON object"))?;
    if map.contains_key("trace") {
        return Ok(doc);
    }
    if let Some(inner) = map.get("result") {
        if inner.is_object() {
            return Ok(inner);
        }
    }
    Err(trace_invalid(
        "trace document must contain a trace array or a result object",
    ))
}

fn verify_envelope_receipt(doc: &Value, result: &Value) -> Result<(), ToolError> {
    let Some(map) = doc.as_object() else {
        return Ok(());
    };
    if map.contains_key("trace") {
        return Ok(());
    }
    let Some(receipt) = map.get("receipt").and_then(Value::as_object) else {
        return Ok(());
    };
    let Some(claimed) = receipt.get("result_sha256").and_then(Value::as_str) else {
        return Ok(());
    };
    let (Some(tool), Some(engine), Some(version)) = (
        map.get("tool").and_then(Value::as_str),
        map.get("engine").and_then(Value::as_str),
        map.get("version").and_then(Value::as_str),
    ) else {
        return Ok(());
    };
    let computed = canonical_sha256(&json!({
        "tool": tool,
        "engine": engine,
        "version": version,
        "result": result,
    }));
    if computed != claimed {
        return Err(tampered(
            "envelope receipt result_sha256 does not match the embedded result",
        ));
    }
    Ok(())
}

fn digest_or_null(map: &Map<String, Value>, key: &str, index: usize) -> Result<bool, ToolError> {
    match map.get(key) {
        Some(Value::Null) => Ok(false),
        Some(Value::String(text)) if is_sha256_hex(text) => Ok(true),
        Some(_) => Err(entry_bad(
            index,
            format!("{key} must be null or 64 lowercase hex characters"),
        )),
        None => Err(entry_bad(index, format!("missing field {key}"))),
    }
}

fn reason_valid(map: &Map<String, Value>, index: usize) -> Result<bool, ToolError> {
    match map.get("reason_code") {
        Some(Value::Null) => Ok(false),
        Some(Value::String(text)) if !text.is_empty() => Ok(true),
        Some(_) => Err(entry_bad(
            index,
            "reason_code must be null or a non-empty string",
        )),
        None => Err(entry_bad(index, "missing field reason_code")),
    }
}

fn validate_entry(
    entry: &Value,
    index: usize,
    counts: &mut (u64, u64, u64),
) -> Result<(), ToolError> {
    let map = entry
        .as_object()
        .ok_or_else(|| entry_bad(index, "trace entry must be an object"))?;
    if map.len() != ENTRY_FIELDS.len() || ENTRY_FIELDS.iter().any(|field| !map.contains_key(*field))
    {
        return Err(entry_bad(
            index,
            "trace entry must contain exactly the canonical 8 fields",
        ));
    }
    let step = map
        .get("step")
        .and_then(Value::as_u64)
        .ok_or_else(|| entry_bad(index, "step must be a nonnegative integer"))?;
    if step != index as u64 {
        return Err(entry_bad(
            index,
            format!("step index {step} is not contiguous (expected {index})"),
        ));
    }
    map.get("tool")
        .and_then(Value::as_str)
        .ok_or_else(|| entry_bad(index, "tool must be a string"))?;
    let arguments = map
        .get("arguments_sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| entry_bad(index, "arguments_sha256 must be a string"))?;
    if !is_sha256_hex(arguments) {
        return Err(entry_bad(
            index,
            "arguments_sha256 must be 64 lowercase hex characters",
        ));
    }
    let decision = map
        .get("decision")
        .and_then(Value::as_str)
        .ok_or_else(|| entry_bad(index, "decision must be a string"))?;
    let outcome = map
        .get("outcome")
        .and_then(Value::as_str)
        .ok_or_else(|| entry_bad(index, "outcome must be a string"))?;
    let has_reason = reason_valid(map, index)?;
    let has_input = digest_or_null(map, "input_sha256", index)?;
    let has_result = digest_or_null(map, "result_sha256", index)?;
    match decision {
        "deny" => {
            if outcome != "policy_denied" {
                return Err(entry_bad(
                    index,
                    "denied entries must have outcome policy_denied",
                ));
            }
            if !has_reason {
                return Err(entry_bad(index, "denied entries require a reason_code"));
            }
            if has_input || has_result {
                return Err(entry_bad(
                    index,
                    "denied entries must not carry tool digests",
                ));
            }
            counts.1 += 1;
        }
        "allow" => {
            counts.0 += 1;
            match outcome {
                "ok" => {
                    if has_reason {
                        return Err(entry_bad(index, "ok entries must not carry a reason_code"));
                    }
                    if !has_input || !has_result {
                        return Err(entry_bad(
                            index,
                            "ok entries require input_sha256 and result_sha256",
                        ));
                    }
                }
                "tool_error" => {
                    if !has_reason {
                        return Err(entry_bad(index, "tool_error entries require a reason_code"));
                    }
                    if has_input || has_result {
                        return Err(entry_bad(
                            index,
                            "tool_error entries must not carry tool digests",
                        ));
                    }
                    counts.2 += 1;
                }
                _ => {
                    return Err(entry_bad(
                        index,
                        "allowed entry must have outcome ok or tool_error",
                    ))
                }
            }
        }
        _ => return Err(entry_bad(index, "decision must be allow or deny")),
    }
    Ok(())
}

fn check_summary_count(
    map: &Map<String, Value>,
    key: &str,
    expected: u64,
    allow_greater: bool,
) -> Result<(), ToolError> {
    let Some(value) = map.get(key) else {
        return Ok(());
    };
    let actual = value.as_u64().ok_or_else(|| {
        tampered(format!(
            "summary_count_invalid: {key} must be a nonnegative integer"
        ))
    })?;
    let consistent = if allow_greater {
        actual >= expected
    } else {
        actual == expected
    };
    if !consistent {
        return Err(tampered(format!(
            "summary_count_mismatch: {key} is {actual}, trace implies {expected}"
        )));
    }
    Ok(())
}

fn verify_summary_fields(
    map: &Map<String, Value>,
    steps: u64,
    allowed: u64,
    denied: u64,
    tool_errors: u64,
) -> Result<(), ToolError> {
    check_summary_count(map, "steps_attempted", steps, false)?;
    check_summary_count(map, "proposed_steps", steps, true)?;
    check_summary_count(map, "allowed_steps", allowed, false)?;
    check_summary_count(map, "denied_steps", denied, false)?;
    check_summary_count(map, "tool_error_steps", tool_errors, false)?;
    if let Some(value) = map.get("policy_sha256") {
        let valid = value.as_str().is_some_and(is_sha256_hex);
        if !valid {
            return Err(tampered(
                "policy_sha256 must be 64 lowercase hex characters",
            ));
        }
    }
    if let Some(value) = map.get("stop_reason") {
        let valid = matches!(
            value.as_str(),
            Some(
                STOP_PLAN_COMPLETED
                    | STOP_STEP_BUDGET_EXHAUSTED
                    | STOP_DENIED_POLICY
                    | STOP_CLIENT_STOP
            )
        );
        if !valid {
            return Err(tampered(
                "stop_reason is not a recognized runtime stop reason",
            ));
        }
    }
    Ok(())
}

/// Verify a trace document: a `runtime run` result object, a full receipt
/// envelope wrapping one, or a minimal `{trace, trace_chain_hex, trace_head_sha256}`.
///
/// Returns `{schema, valid, steps, trace_head_sha256}` on success and a
/// `trace_tampered` error whose message names `mismatch_at_step: <i>` (or the
/// expected-head mismatch) on any integrity failure.
pub fn verify_document(doc: &Value, expected_head: Option<&str>) -> Result<Value, ToolError> {
    if let Some(expected) = expected_head {
        if !is_sha256_hex(expected) {
            return Err(ToolError::invalid(
                "--expected-head must be 64 lowercase hex characters",
            ));
        }
    }
    let result = trace_document(doc)?;
    verify_envelope_receipt(doc, result)?;
    let map = result
        .as_object()
        .ok_or_else(|| trace_invalid("trace document must be an object"))?;
    if let Some(schema) = map.get("schema") {
        if schema.as_str() != Some(RUN_SCHEMA) {
            return Err(trace_invalid(format!(
                "unsupported trace schema; expected {RUN_SCHEMA}"
            )));
        }
    }
    let trace = map
        .get("trace")
        .and_then(Value::as_array)
        .ok_or_else(|| trace_invalid("trace must be an array"))?;
    let chain_values = map
        .get("trace_chain_hex")
        .and_then(Value::as_array)
        .ok_or_else(|| trace_invalid("trace_chain_hex must be an array"))?;
    let mut claimed_chain = Vec::with_capacity(chain_values.len());
    for value in chain_values {
        let text = value
            .as_str()
            .ok_or_else(|| trace_invalid("trace_chain_hex entries must be strings"))?;
        claimed_chain.push(text);
    }
    let claimed_head = map
        .get("trace_head_sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| trace_invalid("trace_head_sha256 must be a string"))?;

    let mut prev = runtime::trace_anchor_raw();
    let mut counts = (0u64, 0u64, 0u64);
    for (index, entry) in trace.iter().enumerate() {
        validate_entry(entry, index, &mut counts)?;
        let next = chain_step(&prev, entry);
        let next_hex = hex_encode(&next);
        match claimed_chain.get(index) {
            Some(claimed) if *claimed == next_hex => {}
            Some(claimed) => {
                return Err(entry_bad(
                    index,
                    format!("chain digest {claimed} does not match recomputed {next_hex}"),
                ))
            }
            None => {
                return Err(entry_bad(
                    index,
                    format!("trace_chain_hex is missing entry {index}"),
                ))
            }
        }
        prev = next;
    }
    if claimed_chain.len() != trace.len() {
        return Err(entry_bad(
            trace.len(),
            format!(
                "trace_chain_hex has {} entries for {} trace entries",
                claimed_chain.len(),
                trace.len()
            ),
        ));
    }
    let computed_head = hex_encode(&prev);
    if claimed_head != computed_head {
        return Err(tampered(format!(
            "head mismatch: trace_head_sha256 {claimed_head} does not match recomputed {computed_head}"
        )));
    }
    verify_summary_fields(map, trace.len() as u64, counts.0, counts.1, counts.2)?;
    if let Some(expected) = expected_head {
        if expected != computed_head {
            return Err(tampered(format!(
                "expected head mismatch: expected {expected}, computed {computed_head}"
            )));
        }
    }
    Ok(json!({
        "schema": VERIFY_SCHEMA,
        "valid": true,
        "steps": trace.len() as u64,
        "trace_head_sha256": computed_head,
    }))
}

/// Verify a trace and optionally replay the plan through a fresh runtime run.
///
/// When `replay` is `Some((policy_value, plan_value, root))`, the policy is
/// parsed strictly and the plan re-executed in-process against `root`; every
/// recorded trace entry, the policy digest and `trace_head_sha256` must match
/// the fresh run or a `replay_mismatch` error names the first differing step.
pub fn verify_command(
    doc: &Value,
    expected_head: Option<&str>,
    replay: Option<(&Value, &Value, &Path)>,
) -> Result<Value, ToolError> {
    let verified = verify_document(doc, expected_head)?;
    let recorded = trace_document(doc)?;
    let mut re_executed = false;
    if let Some((policy_value, plan_value, root)) = replay {
        let policy = RuntimePolicy::parse(policy_value)?;
        let plan = runtime::parse_plan(plan_value)?;
        let fresh_envelope = runtime::run_batch(&policy, root, &plan)?;
        let fresh = &fresh_envelope["result"];
        if let Some(recorded_policy) = recorded.get("policy_sha256").and_then(Value::as_str) {
            let fresh_policy = fresh["policy_sha256"].as_str().unwrap_or_default();
            if recorded_policy != fresh_policy {
                return Err(replay_mismatch(
                    "policy_sha256 differs from the re-executed run",
                ));
            }
        }
        let recorded_trace = recorded["trace"].as_array().map_or(&[][..], Vec::as_slice);
        let fresh_trace = fresh["trace"].as_array().map_or(&[][..], Vec::as_slice);
        let common = recorded_trace.len().min(fresh_trace.len());
        for index in 0..common {
            if recorded_trace[index] != fresh_trace[index] {
                return Err(replay_mismatch(format!(
                    "mismatch_at_step: {index}: recorded trace entry differs from re-execution"
                )));
            }
        }
        if recorded_trace.len() != fresh_trace.len() {
            return Err(replay_mismatch(format!(
                "mismatch_at_step: {common}: recorded trace has {} entries, re-execution has {}",
                recorded_trace.len(),
                fresh_trace.len()
            )));
        }
        for key in [
            "stop_reason",
            "proposed_steps",
            "steps_attempted",
            "allowed_steps",
            "denied_steps",
            "tool_error_steps",
        ] {
            if let Some(recorded_value) = recorded.get(key) {
                if recorded_value != &fresh[key] {
                    return Err(replay_mismatch(format!(
                        "recorded {key} differs from the re-executed run"
                    )));
                }
            }
        }
        let recorded_head = verified["trace_head_sha256"].as_str().unwrap_or_default();
        let fresh_head = fresh["trace_head_sha256"].as_str().unwrap_or_default();
        if recorded_head != fresh_head {
            return Err(replay_mismatch(format!(
                "trace_head_sha256 differs: recorded {recorded_head}, re-executed {fresh_head}"
            )));
        }
        re_executed = true;
    }
    let input = json!({
        "trace_head_sha256": verified["trace_head_sha256"],
        "expected_head": expected_head,
        "re_executed": re_executed,
    });
    Ok(finish("runtime-verify", &input, verified))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt::sha256_hex;
    use crate::runtime::{
        parse_plan, run_batch, RuntimeCall, RuntimePolicy, POLICY_SCHEMA, RUN_SCHEMA, TRACE_DOMAIN,
    };
    use crate::tools;
    use serde_json::json;
    use std::fs;
    use std::path::Path;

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
        write_file(dir.path(), "data/left.csv", "id,v\na,1\na,2\n");
        dir
    }

    fn call(tool: &str, arguments: Value) -> RuntimeCall {
        RuntimeCall {
            tool: tool.to_string(),
            arguments,
        }
    }

    fn base_policy(extra: Value) -> Value {
        let mut policy = json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack", "table-probe"],
            "allowed_path_prefixes": ["data"],
        });
        if let (Some(target), Some(source)) = (policy.as_object_mut(), extra.as_object()) {
            for (key, value) in source {
                target.insert(key.clone(), value.clone());
            }
        }
        policy
    }

    fn sample_envelope(
        extra_policy: Value,
        plan: &[RuntimeCall],
        root: &Path,
    ) -> (Value, Value, Value) {
        let policy_value = base_policy(extra_policy);
        let parsed = RuntimePolicy::parse(&policy_value).unwrap();
        let envelope = run_batch(&parsed, root, plan).unwrap();
        (
            envelope,
            policy_value,
            json!(plan
                .iter()
                .map(|call| json!({"tool": call.tool, "arguments": call.arguments}))
                .collect::<Vec<_>>()),
        )
    }

    fn rechain(trace: &[Value]) -> (Vec<Value>, String) {
        let mut prev = runtime::trace_anchor_raw();
        let mut chain = Vec::with_capacity(trace.len());
        for entry in trace {
            let next = chain_step(&prev, entry);
            chain.push(Value::String(hex_encode(&next)));
            prev = next;
        }
        (chain, hex_encode(&prev))
    }

    fn assert_tampered(doc: &Value, expected_head: Option<&str>, fragment: &str) {
        let error = verify_document(doc, expected_head).unwrap_err();
        assert_eq!(error.code, "trace_tampered", "{error}");
        assert!(
            error.message.contains(fragment),
            "expected message to contain '{fragment}', got: {}",
            error.message
        );
    }

    #[test]
    fn verifies_result_envelope_and_minimal_shapes() {
        let dir = workspace();
        let root = dir.path();
        let plan = vec![
            call(
                "context-pack",
                json!({"files": ["data/a.txt"], "budget_bytes": 32}),
            ),
            call(
                "table-probe",
                json!({"left": "data/left.csv", "left_key": ["id"]}),
            ),
            call("table-probe", json!({"left": "data/../notes/x.csv"})),
        ];
        let (envelope, _policy_value, _plan_value) = sample_envelope(json!({}), &plan, root);
        let result = envelope["result"].clone();
        assert_eq!(result["schema"], RUN_SCHEMA);
        let head = result["trace_head_sha256"].as_str().unwrap().to_string();
        assert_eq!(result["trace"].as_array().unwrap().len(), 3);

        for doc in [
            result.clone(),
            envelope.clone(),
            json!({
                "trace": result["trace"],
                "trace_chain_hex": result["trace_chain_hex"],
                "trace_head_sha256": result["trace_head_sha256"],
            }),
        ] {
            let verified = verify_document(&doc, Some(&head)).unwrap();
            assert_eq!(
                verified,
                json!({
                    "schema": VERIFY_SCHEMA,
                    "valid": true,
                    "steps": 3,
                    "trace_head_sha256": head,
                })
            );
        }

        // Empty plan: head equals the domain anchor and zero steps verify.
        let (empty_envelope, _, _) = sample_envelope(json!({}), &[], root);
        let empty = &empty_envelope["result"];
        assert_eq!(empty["trace_head_sha256"], sha256_hex(TRACE_DOMAIN));
        let verified = verify_document(&empty_envelope, None).unwrap();
        assert_eq!(verified["steps"], 0);
        assert_eq!(verified["valid"], true);
        assert_eq!(verified["trace_head_sha256"], sha256_hex(TRACE_DOMAIN));
    }

    #[test]
    fn rejects_tampered_digest_with_mismatch_step() {
        let dir = workspace();
        let root = dir.path();
        let plan = vec![
            call(
                "context-pack",
                json!({"files": ["data/a.txt"], "budget_bytes": 32}),
            ),
            call(
                "table-probe",
                json!({"left": "data/left.csv", "left_key": ["id"]}),
            ),
        ];
        let (envelope, _, _) = sample_envelope(json!({}), &plan, root);
        let mut tampered = envelope["result"].clone();
        let original = tampered["trace"][1]["result_sha256"]
            .as_str()
            .unwrap()
            .to_string();
        let flipped = format!(
            "{}{}",
            if original.starts_with('a') { 'b' } else { 'a' },
            &original[1..]
        );
        tampered["trace"][1]["result_sha256"] = json!(flipped);
        assert_tampered(&tampered, None, "mismatch_at_step: 1");

        // Changing an entry's decision without re-chaining is also rejected.
        let mut decision_flip = envelope["result"].clone();
        decision_flip["trace"][0]["decision"] = json!("deny");
        assert_tampered(&decision_flip, None, "mismatch_at_step: 0");
    }

    #[test]
    fn rejects_dropped_swapped_and_truncated_traces() {
        let dir = workspace();
        let root = dir.path();
        let plan = vec![
            call(
                "context-pack",
                json!({"files": ["data/a.txt"], "budget_bytes": 32}),
            ),
            call(
                "table-probe",
                json!({"left": "data/left.csv", "left_key": ["id"]}),
            ),
            call(
                "context-pack",
                json!({"files": ["data/b.txt"], "budget_bytes": 32}),
            ),
        ];
        let (envelope, _, _) = sample_envelope(json!({}), &plan, root);
        let good = &envelope["result"];

        // Dropping the first entry leaves step 1 at index 0.
        let mut dropped_first = good.clone();
        let first_dropped = dropped_first["trace"].as_array().unwrap()[1..].to_vec();
        dropped_first["trace"] = json!(first_dropped);
        assert_tampered(&dropped_first, None, "mismatch_at_step: 0");

        // Dropping the last entry while keeping the chain exposes length mismatch.
        let mut dropped_last = good.clone();
        let last_dropped = dropped_last["trace"].as_array().unwrap()[..2].to_vec();
        dropped_last["trace"] = json!(last_dropped);
        assert_tampered(&dropped_last, None, "mismatch_at_step: 2");

        // Swapping two entries breaks contiguity and the chain.
        let mut swapped = good.clone();
        let mut entries = swapped["trace"].as_array().unwrap().clone();
        entries.swap(0, 1);
        swapped["trace"] = json!(entries);
        assert_tampered(&swapped, None, "mismatch_at_step: 0");

        // Tampering an intermediate chain digest is caught at that step.
        let mut chain_tampered = good.clone();
        chain_tampered["trace_chain_hex"][1] = json!("0".repeat(64));
        assert_tampered(&chain_tampered, None, "mismatch_at_step: 1");

        // Wrong claimed head is caught even if intermediate digests match.
        let mut head_tampered = good.clone();
        head_tampered["trace_head_sha256"] = json!("0".repeat(64));
        assert_tampered(&head_tampered, None, "head mismatch");
    }

    #[test]
    fn self_consistent_rechained_fake_needs_an_out_of_band_head() {
        let dir = workspace();
        let root = dir.path();
        let plan = vec![
            call(
                "context-pack",
                json!({"files": ["data/a.txt"], "budget_bytes": 32}),
            ),
            call("table-probe", json!({"left": "data/notes.csv"})),
        ];
        // Allow only context-pack so the second call is denied policy_denied.
        let policy_value = json!({
            "schema": POLICY_SCHEMA,
            "allowed_tools": ["context-pack"],
            "allowed_path_prefixes": ["data"],
        });
        let policy = RuntimePolicy::parse(&policy_value).unwrap();
        let envelope = run_batch(&policy, root, &plan).unwrap();
        let original_head = envelope["result"]["trace_head_sha256"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            envelope["result"]["trace"][1]["reason_code"],
            "tool_not_allowed"
        );

        // Attacker rewrites the denial reason and re-chains everything.
        let mut fake = envelope["result"].clone();
        fake["trace"][1]["reason_code"] = json!("path_prefix_denied");
        let entries = fake["trace"].as_array().unwrap().clone();
        let (chain, head) = rechain(&entries);
        fake["trace_chain_hex"] = json!(chain);
        fake["trace_head_sha256"] = json!(head);

        // Without an anchor the re-chained trace is self-consistent and verifies.
        let verified = verify_document(&fake, None).unwrap();
        assert_eq!(verified["valid"], true);
        assert_eq!(verified["trace_head_sha256"], head);
        // The pinned out-of-band head from the original run catches the rewrite.
        assert_tampered(&fake, Some(&original_head), "expected head mismatch");
        // An envelope whose receipt was not rebuilt is caught even without an anchor.
        let mut fake_envelope = envelope.clone();
        fake_envelope["result"] = fake.clone();
        assert_tampered(&fake_envelope, None, "envelope receipt");
        // If the attacker rebuilds both chain and envelope receipt, only the
        // pinned expected head still distinguishes the fake.
        let rebuilt_digest = canonical_sha256(&json!({
            "tool": fake_envelope["tool"],
            "engine": fake_envelope["engine"],
            "version": fake_envelope["version"],
            "result": fake,
        }));
        fake_envelope["receipt"]["result_sha256"] = json!(rebuilt_digest);
        assert_eq!(
            verify_document(&fake_envelope, None).unwrap()["valid"],
            true
        );
        assert_tampered(
            &fake_envelope,
            Some(&original_head),
            "expected head mismatch",
        );
        // A malformed expected head is a usage error, not a valid verification.
        let error = verify_document(&envelope, Some("not-hex")).unwrap_err();
        assert_eq!(error.code, "invalid_input");
    }

    #[test]
    fn rejects_entry_shape_digest_and_summary_tampering() {
        let dir = workspace();
        let root = dir.path();
        let plan = vec![
            call(
                "context-pack",
                json!({"files": ["data/a.txt"], "budget_bytes": 32}),
            ),
            call(
                "table-probe",
                json!({"left": "data/left.csv", "left_key": ["id"]}),
            ),
        ];
        let (envelope, _, _) = sample_envelope(json!({}), &plan, root);
        let good = &envelope["result"];

        let mut bad_step = good.clone();
        bad_step["trace"][0]["step"] = json!(5);
        let entries = bad_step["trace"].as_array().unwrap().clone();
        let (chain, head) = rechain(&entries);
        bad_step["trace_chain_hex"] = json!(chain);
        bad_step["trace_head_sha256"] = json!(head);
        assert_tampered(&bad_step, None, "mismatch_at_step: 0");

        let mut extra_field = good.clone();
        extra_field["trace"][0]["unexpected"] = json!(true);
        let entries = extra_field["trace"].as_array().unwrap().clone();
        let (chain, head) = rechain(&entries);
        extra_field["trace_chain_hex"] = json!(chain);
        extra_field["trace_head_sha256"] = json!(head);
        assert_tampered(&extra_field, None, "canonical 8 fields");

        let mut missing_field = good.clone();
        missing_field["trace"][1]
            .as_object_mut()
            .unwrap()
            .remove("reason_code");
        let entries = missing_field["trace"].as_array().unwrap().clone();
        let (chain, head) = rechain(&entries);
        missing_field["trace_chain_hex"] = json!(chain);
        missing_field["trace_head_sha256"] = json!(head);
        assert_tampered(&missing_field, None, "canonical 8 fields");

        let mut bad_arguments = good.clone();
        bad_arguments["trace"][0]["arguments_sha256"] = json!("XYZ");
        assert_tampered(&bad_arguments, None, "arguments_sha256");

        let mut bad_outcome = good.clone();
        bad_outcome["trace"][0]["reason_code"] = json!("not_found");
        let entries = bad_outcome["trace"].as_array().unwrap().clone();
        let (chain, head) = rechain(&entries);
        bad_outcome["trace_chain_hex"] = json!(chain);
        bad_outcome["trace_head_sha256"] = json!(head);
        assert_tampered(
            &bad_outcome,
            None,
            "ok entries must not carry a reason_code",
        );

        let mut counts = good.clone();
        counts["steps_attempted"] = json!(99);
        assert_tampered(&counts, None, "summary_count_mismatch");
        let mut allowed = good.clone();
        allowed["allowed_steps"] = json!(1);
        assert_tampered(&allowed, None, "summary_count_mismatch");
        let mut proposed = good.clone();
        proposed["proposed_steps"] = json!(1);
        assert_tampered(&proposed, None, "summary_count_mismatch");
        let mut policy_hash = good.clone();
        policy_hash["policy_sha256"] = json!("not-a-digest");
        assert_tampered(&policy_hash, None, "policy_sha256");
        let mut bad_stop = good.clone();
        bad_stop["stop_reason"] = json!("invented_reason");
        assert_tampered(&bad_stop, None, "stop_reason");
    }

    #[test]
    fn malformed_documents_fail_with_trace_invalid() {
        for bad in [
            json!("text"),
            json!([]),
            json!({}),
            json!({"schema": RUN_SCHEMA}),
            json!({"result": "nope"}),
            json!({"schema": "organon.runtime.run.v0", "trace": [], "trace_chain_hex": [], "trace_head_sha256": runtime::trace_anchor_hex()}),
            json!({"trace": {}, "trace_chain_hex": [], "trace_head_sha256": runtime::trace_anchor_hex()}),
            json!({"trace": [], "trace_chain_hex": {}, "trace_head_sha256": runtime::trace_anchor_hex()}),
            json!({"trace": [], "trace_chain_hex": [], "trace_head_sha256": 7}),
            json!({"trace": [], "trace_chain_hex": [7], "trace_head_sha256": runtime::trace_anchor_hex()}),
        ] {
            let error = verify_document(&bad, None).unwrap_err();
            assert_eq!(error.code, "trace_invalid", "{bad}: {error}");
        }
    }

    #[test]
    fn reexecute_matches_unchanged_workspace_and_detects_drift_and_plan_changes() {
        let dir = workspace();
        let root = dir.path();
        let plan = vec![
            call(
                "context-pack",
                json!({"files": ["data/a.txt"], "budget_bytes": 32}),
            ),
            call(
                "table-probe",
                json!({"left": "data/left.csv", "left_key": ["id"]}),
            ),
        ];
        let (envelope, policy_value, plan_value) =
            sample_envelope(json!({"max_steps": 8}), &plan, root);
        let verify_with_replay = |doc: &Value, policy: &Value, plan: &Value| {
            verify_command(doc, None, Some((policy, plan, root)))
        };

        // Unchanged workspace replays cleanly, from the envelope and from a minimal trace object.
        let verified = verify_with_replay(&envelope, &policy_value, &plan_value).unwrap();
        assert_eq!(verified["tool"], "runtime-verify");
        assert_eq!(verified["result"]["schema"], VERIFY_SCHEMA);
        assert_eq!(verified["result"]["valid"], true);
        assert_eq!(verified["result"]["steps"], 2);
        assert_eq!(
            verified["result"]["trace_head_sha256"],
            envelope["result"]["trace_head_sha256"]
        );
        let minimal = json!({
            "trace": envelope["result"]["trace"],
            "trace_chain_hex": envelope["result"]["trace_chain_hex"],
            "trace_head_sha256": envelope["result"]["trace_head_sha256"],
        });
        assert_eq!(
            verify_with_replay(&minimal, &policy_value, &plan_value).unwrap()["result"],
            verified["result"]
        );
        // Without replay the same document also verifies.
        assert_eq!(
            verify_command(&envelope, None, None).unwrap()["result"]["valid"],
            true
        );

        // Changing a workspace file changes the recorded digest on re-execution.
        fs::write(root.join("data/a.txt"), b"alpha changed\n").unwrap();
        let error = verify_with_replay(&envelope, &policy_value, &plan_value).unwrap_err();
        assert_eq!(error.code, "replay_mismatch");
        assert!(
            error.message.contains("mismatch_at_step: 0"),
            "{}",
            error.message
        );
        fs::write(root.join("data/a.txt"), b"alpha\n").unwrap();

        // A different plan is detected at the first differing step or length.
        let shorter = json!([{"tool": "context-pack", "arguments": {"files": ["data/a.txt"], "budget_bytes": 32}}]);
        let error = verify_with_replay(&envelope, &policy_value, &shorter).unwrap_err();
        assert_eq!(error.code, "replay_mismatch");
        assert!(
            error.message.contains("mismatch_at_step: 1"),
            "{}",
            error.message
        );
        let longer = json!([
            {"tool": "context-pack", "arguments": {"files": ["data/a.txt"], "budget_bytes": 32}},
            {"tool": "table-probe", "arguments": {"left": "data/left.csv", "left_key": ["id"]}},
            {"tool": "context-pack", "arguments": {"files": ["data/b.txt"], "budget_bytes": 32}},
        ]);
        let error = verify_with_replay(&envelope, &policy_value, &longer).unwrap_err();
        assert_eq!(error.code, "replay_mismatch");
        assert!(
            error.message.contains("mismatch_at_step: 2"),
            "{}",
            error.message
        );
        assert_eq!(parse_plan(&shorter).unwrap().len(), 1);

        // Summary fields that still satisfy verify_document (proposed_steps may
        // exceed the trace length) are still checked against the fresh run.
        let mut inflated = envelope["result"].clone();
        inflated["proposed_steps"] = json!(5);
        let error = verify_with_replay(&inflated, &policy_value, &plan_value).unwrap_err();
        assert_eq!(error.code, "replay_mismatch");
        assert!(
            error.message.contains("proposed_steps"),
            "{}",
            error.message
        );

        // A different policy digest is reported before step comparison.
        let other_policy = base_policy(json!({"max_steps": 9}));
        let error = verify_with_replay(&envelope, &other_policy, &plan_value).unwrap_err();
        assert_eq!(error.code, "replay_mismatch");
        assert!(error.message.contains("policy_sha256"), "{}", error.message);

        // Invalid replay policy is a policy validation error.
        let bad_policy = json!({"schema": POLICY_SCHEMA, "allowed_tools": ["context-pack"], "allowed_tool": "x"});
        let error = verify_with_replay(&envelope, &bad_policy, &plan_value).unwrap_err();
        assert_eq!(error.code, "invalid_input");
        assert!(error.message.contains("unknown field"));
    }

    #[test]
    fn chain_anchor_and_entries_match_manual_formula() {
        let dir = workspace();
        let root = dir.path();
        let plan = vec![call(
            "context-pack",
            json!({"files": ["data/a.txt"], "budget_bytes": 32}),
        )];
        let (envelope, _, _) = sample_envelope(json!({}), &plan, root);
        let result = &envelope["result"];
        let entry = &result["trace"][0];
        assert_eq!(
            entry["arguments_sha256"],
            canonical_sha256(&json!({"files": ["data/a.txt"], "budget_bytes": 32}))
        );
        let anchor = runtime::decode_sha256_hex(&sha256_hex(TRACE_DOMAIN)).unwrap();
        let expected = chain_step(&anchor, entry);
        assert_eq!(result["trace_chain_hex"][0], hex_encode(&expected));
        assert_eq!(result["trace_head_sha256"], hex_encode(&expected));
        assert_ne!(result["trace_head_sha256"], sha256_hex(TRACE_DOMAIN));
        // The recorded input/result digests equal the tool envelope receipts.
        let tool_envelope = tools::execute_named_tool(
            "context-pack",
            &json!({"files": ["data/a.txt"], "budget_bytes": 32}),
            root,
        )
        .unwrap();
        assert_eq!(
            entry["input_sha256"],
            tool_envelope["receipt"]["input_sha256"]
        );
        assert_eq!(
            entry["result_sha256"],
            tool_envelope["receipt"]["result_sha256"]
        );
    }
}
