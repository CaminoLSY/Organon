//! `context-pack`: pack selected workspace text files into a bounded context
//! bundle with explicit accounting of every omitted or truncated byte.
//!
//! Rules:
//!
//! * Paths are relative to `--root` and resolved through the sandbox gate
//!   (absolute paths, `..` escapes, symlink/junction escapes and non-regular
//!   files are rejected) and normalized to relative POSIX paths.
//! * Candidates are deduplicated by normalized path and processed in sorted
//!   path order, so the packet does not depend on the order supplied by the
//!   caller.
//! * `budget_bytes` bounds the sum of included content bytes
//!   (`content_bytes_used`). Each candidate is either included fully
//!   (`status: "full"`), truncated at the largest UTF-8 character boundary
//!   that fits the remaining budget (`status: "truncated"`), listed in
//!   `unpacked` as `omitted_budget` when no byte fits, or listed in `unpacked`
//!   as `skipped_non_utf8` with its raw byte length and SHA-256 (never its raw
//!   bytes). Nothing is dropped silently: every candidate appears in either
//!   `files` or `unpacked`.
//! * Per-file entry fields: `path`, `status`, `full_bytes`, `included_bytes`,
//!   `full_sha256` (entire raw file bytes), `included_sha256` (included content
//!   bytes) and `content` (exact included text).
//! * `packet_id = SHA-256(canonical_json(core))` where `core` is the result
//!   object without `packet_id` and `serialized_packet_bytes`. The digest is
//!   therefore non-circular. `serialized_packet_bytes` is the UTF-8 byte
//!   length of that canonical packet JSON, not of the surrounding receipt
//!   envelope. `receipt.result_sha256` is a different digest: it wraps
//!   `result` (including `packet_id`) together with `tool`, `engine` and
//!   `version`.

use crate::receipt::{canonical_json, canonical_sha256, finish, sha256_hex};
use crate::table_probe::{canonical_root, resolve_relative_file_in_canonical_root};
use crate::ToolError;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Default content byte budget (64 KiB).
pub const DEFAULT_CONTEXT_BUDGET: u64 = 65_536;
/// Largest accepted content byte budget (16 MiB).
pub const MAX_CONTEXT_BUDGET: u64 = 16 * 1024 * 1024;
/// Maximum number of candidate paths accepted per request.
pub const MAX_CONTEXT_FILES: usize = 512;
/// Maximum raw size of one candidate file (4 MiB).
pub const MAX_CANDIDATE_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Request parameters for `context-pack` (shared by CLI and MCP).
#[derive(Debug, Clone)]
pub struct ContextRequest {
    pub files: Vec<String>,
    pub budget_bytes: u64,
}

impl Default for ContextRequest {
    fn default() -> Self {
        Self {
            files: Vec::new(),
            budget_bytes: DEFAULT_CONTEXT_BUDGET,
        }
    }
}

/// Truncate valid UTF-8 `text` at the largest character boundary `<= limit`.
fn truncate_at_char_boundary(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut cut = limit.min(text.len());
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    &text[..cut]
}

fn unpacked_entry(path: &str, status: &str, full_bytes: u64, full_sha256: &str) -> Value {
    json!({
        "path": path,
        "status": status,
        "full_bytes": full_bytes,
        "full_sha256": full_sha256,
    })
}

/// Pack candidate files under `root` into a single result envelope.
pub fn pack_with_receipt(root: &Path, request: &ContextRequest) -> Result<Value, ToolError> {
    if request.budget_bytes == 0 || request.budget_bytes > MAX_CONTEXT_BUDGET {
        return Err(ToolError::invalid(format!(
            "budget_bytes must be between 1 and {MAX_CONTEXT_BUDGET}"
        )));
    }
    if request.files.is_empty() {
        return Err(ToolError::invalid("files must contain at least one path"));
    }
    if request.files.len() > MAX_CONTEXT_FILES {
        return Err(ToolError::limit(format!(
            "at most {MAX_CONTEXT_FILES} candidate files may be requested"
        )));
    }
    let canonical_root = canonical_root(root)?;
    let mut candidates: BTreeMap<String, (std::path::PathBuf, u64)> = BTreeMap::new();
    for raw in &request.files {
        let (canonical, relative, size) =
            resolve_relative_file_in_canonical_root(&canonical_root, raw)?;
        if size > MAX_CANDIDATE_FILE_BYTES {
            return Err(ToolError::limit(format!(
                "file exceeds the {MAX_CANDIDATE_FILE_BYTES}-byte per-file candidate cap"
            )));
        }
        candidates.entry(relative).or_insert((canonical, size));
    }

    let budget = usize::try_from(request.budget_bytes)
        .map_err(|_| ToolError::invalid("budget_bytes is out of range"))?;
    let mut used: usize = 0;
    let mut full_bytes_candidates: u64 = 0;
    let mut full_count: u64 = 0;
    let mut truncated_count: u64 = 0;
    let mut omitted_budget: u64 = 0;
    let mut skipped_non_utf8: u64 = 0;
    let mut files: Vec<Value> = Vec::new();
    let mut unpacked: Vec<Value> = Vec::new();
    let mut input_files: Vec<Value> = Vec::new();

    for (relative, (canonical, _size)) in &candidates {
        let raw_bytes = fs::read(canonical)
            .map_err(|err| ToolError::io(format!("unable to read candidate file: {err}")))?;
        let full_bytes = raw_bytes.len() as u64;
        let full_sha256 = sha256_hex(&raw_bytes);
        input_files.push(json!({
            "path": relative,
            "sha256": full_sha256,
            "size_bytes": full_bytes,
        }));
        let text = match String::from_utf8(raw_bytes) {
            Ok(text) => text,
            Err(_) => {
                skipped_non_utf8 += 1;
                unpacked.push(unpacked_entry(
                    relative,
                    "skipped_non_utf8",
                    full_bytes,
                    &full_sha256,
                ));
                continue;
            }
        };
        full_bytes_candidates += full_bytes;
        let full_len = text.len();
        let remaining = budget.saturating_sub(used);
        if full_len <= remaining {
            used += full_len;
            full_count += 1;
            files.push(json!({
                "path": relative,
                "status": "full",
                "full_bytes": full_bytes,
                "included_bytes": full_len,
                "full_sha256": full_sha256,
                "included_sha256": sha256_hex(text.as_bytes()),
                "content": text,
            }));
        } else if remaining > 0 {
            let prefix = truncate_at_char_boundary(&text, remaining);
            if prefix.is_empty() {
                omitted_budget += 1;
                unpacked.push(unpacked_entry(
                    relative,
                    "omitted_budget",
                    full_bytes,
                    &full_sha256,
                ));
            } else {
                used += prefix.len();
                truncated_count += 1;
                files.push(json!({
                    "path": relative,
                    "status": "truncated",
                    "full_bytes": full_bytes,
                    "included_bytes": prefix.len(),
                    "full_sha256": full_sha256,
                    "included_sha256": sha256_hex(prefix.as_bytes()),
                    "content": prefix,
                }));
            }
        } else {
            omitted_budget += 1;
            unpacked.push(unpacked_entry(
                relative,
                "omitted_budget",
                full_bytes,
                &full_sha256,
            ));
        }
    }

    let core = json!({
        "schema": "organon.context.v1",
        "budget_bytes": request.budget_bytes,
        "content_bytes_used": used as u64,
        "content_bytes_full_candidates": full_bytes_candidates,
        "counts": {
            "full": full_count,
            "truncated": truncated_count,
            "omitted_budget": omitted_budget,
            "skipped_non_utf8": skipped_non_utf8,
        },
        "files": files,
        "unpacked": unpacked,
    });
    let packet_id = canonical_sha256(&core);
    let serialized_packet_bytes = canonical_json(&core).len() as u64;
    let mut result = core;
    if let Some(map) = result.as_object_mut() {
        map.insert("packet_id".to_string(), json!(packet_id));
        map.insert(
            "serialized_packet_bytes".to_string(),
            json!(serialized_packet_bytes),
        );
    }
    let input = json!({
        "budget_bytes": request.budget_bytes,
        "files": input_files,
    });
    Ok(finish("context-pack", &input, result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt::is_sha256_hex;
    use std::path::PathBuf;

    fn write(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn pack(root: &Path, files: &[&str], budget: u64) -> Value {
        let request = ContextRequest {
            files: files.iter().map(|value| (*value).to_string()).collect(),
            budget_bytes: budget,
        };
        pack_with_receipt(root, &request).unwrap()
    }

    fn content_sum(result: &Value) -> u64 {
        result["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["included_bytes"].as_u64().unwrap())
            .sum()
    }

    #[test]
    fn pack_is_order_independent_and_deduplicates_paths() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("b.txt"), b"beta\n");
        write(&dir.path().join("a.txt"), b"alpha\n");
        write(&dir.path().join("sub/c.txt"), b"gamma\n");

        let first = pack(
            dir.path(),
            &["b.txt", "a.txt", "sub/c.txt", "a.txt", "./sub/../a.txt"],
            1024,
        );
        let second = pack(dir.path(), &["sub/c.txt", "b.txt", "a.txt"], 1024);
        assert_eq!(first, second);
        let result = &first["result"];
        assert_eq!(result["schema"], "organon.context.v1");
        assert_eq!(result["counts"]["full"], 3);
        assert_eq!(result["counts"]["truncated"], 0);
        assert_eq!(result["counts"]["omitted_budget"], 0);
        assert_eq!(result["counts"]["skipped_non_utf8"], 0);
        let paths: Vec<&str> = result["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["path"].as_str().unwrap())
            .collect();
        assert_eq!(paths, vec!["a.txt", "b.txt", "sub/c.txt"]);
        assert_eq!(result["content_bytes_used"], content_sum(result));
        assert_eq!(result["content_bytes_used"], 17);
        assert_eq!(result["content_bytes_full_candidates"], 17);
        assert!(result["unpacked"].as_array().unwrap().is_empty());

        // packet_id hashes the core without packet_id / serialized_packet_bytes.
        let mut core = result.clone();
        let map = core.as_object_mut().unwrap();
        let packet_id = map.remove("packet_id").unwrap();
        let serialized = map.remove("serialized_packet_bytes").unwrap();
        assert_eq!(packet_id.as_str().unwrap(), canonical_sha256(&core));
        assert!(is_sha256_hex(packet_id.as_str().unwrap()));
        assert_eq!(
            serialized.as_u64().unwrap() as usize,
            canonical_json(&core).len()
        );
        assert_eq!(first["tool"], "context-pack");
        assert!(is_sha256_hex(
            first["receipt"]["input_sha256"].as_str().unwrap()
        ));
        assert!(is_sha256_hex(
            first["receipt"]["result_sha256"].as_str().unwrap()
        ));
        assert_ne!(
            packet_id.as_str().unwrap(),
            first["receipt"]["result_sha256"]
        );
    }

    #[test]
    fn truncation_is_char_boundary_safe_and_accounts_for_every_byte() {
        let dir = tempfile::tempdir().unwrap();
        let text = "héllo 世界";
        write(&dir.path().join("uni.txt"), text.as_bytes());
        let full_sha = sha256_hex(text.as_bytes());

        for budget in 0..=(text.len() as u64 + 2) {
            if budget == 0 {
                let request = ContextRequest {
                    files: vec!["uni.txt".to_string()],
                    budget_bytes: 0,
                };
                assert_eq!(
                    pack_with_receipt(dir.path(), &request).unwrap_err().code,
                    "invalid_input"
                );
                continue;
            }
            let envelope = pack(dir.path(), &["uni.txt"], budget);
            let result = &envelope["result"];
            let used = result["content_bytes_used"].as_u64().unwrap();
            assert!(used <= budget, "budget {budget} used {used}");
            assert_eq!(used, content_sum(result));
            let file_entries = result["files"].as_array().unwrap();
            let unpacked = result["unpacked"].as_array().unwrap();
            assert_eq!(file_entries.len() + unpacked.len(), 1);
            if file_entries.is_empty() {
                assert_eq!(result["counts"]["omitted_budget"], 1);
                assert_eq!(unpacked[0]["path"], "uni.txt");
                assert_eq!(unpacked[0]["status"], "omitted_budget");
                assert_eq!(unpacked[0]["full_bytes"], text.len() as u64);
                assert_eq!(unpacked[0]["full_sha256"], full_sha);
                assert_eq!(used, 0);
            } else {
                let entry = &file_entries[0];
                let content = entry["content"].as_str().unwrap();
                // Valid UTF-8 prefix of the original text, cut on a boundary.
                assert!(text.starts_with(content));
                let bytes = content.as_bytes();
                assert_eq!(
                    entry["included_bytes"].as_u64().unwrap(),
                    bytes.len() as u64
                );
                assert_eq!(
                    entry["included_sha256"].as_str().unwrap(),
                    sha256_hex(bytes)
                );
                assert_eq!(entry["full_sha256"].as_str().unwrap(), full_sha);
                if content.len() == text.len() {
                    assert_eq!(entry["status"], "full");
                    assert_eq!(result["counts"]["full"], 1);
                } else {
                    assert_eq!(entry["status"], "truncated");
                    assert_eq!(result["counts"]["truncated"], 1);
                    // The next character (if any) must not fit in the budget.
                    assert!(content.len() < text.len());
                    let next_char_len = text[content.len()..].chars().next().unwrap().len_utf8();
                    assert!(content.len() + next_char_len > budget as usize);
                }
            }
        }

        // Budget 2 cannot fit "hé" (3 bytes): the prefix stops before "é".
        let two = pack(dir.path(), &["uni.txt"], 2);
        assert_eq!(two["result"]["files"][0]["content"], "h");
        assert_eq!(two["result"]["files"][0]["status"], "truncated");
        assert_eq!(two["result"]["files"][0]["included_bytes"], 1);

        // A multibyte first character that cannot fit is omitted, never split.
        write(&dir.path().join("leading.txt"), "éx".as_bytes());
        let small = pack(dir.path(), &["leading.txt"], 1);
        assert!(small["result"]["files"].as_array().unwrap().is_empty());
        assert_eq!(small["result"]["counts"]["omitted_budget"], 1);
        assert_eq!(small["result"]["unpacked"][0]["status"], "omitted_budget");
        assert_eq!(small["result"]["content_bytes_used"], 0);
        let fits = pack(dir.path(), &["leading.txt"], 2);
        assert_eq!(fits["result"]["files"][0]["content"], "é");
        assert_eq!(fits["result"]["files"][0]["status"], "truncated");
        assert_eq!(fits["result"]["files"][0]["included_bytes"], 2);
    }

    #[test]
    fn non_utf8_is_skipped_and_reported_without_raw_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let binary_bytes: &[u8] = &[0xff, 0xfe, 0x00, 0x41, 0x80];
        write(&dir.path().join("blob.bin"), binary_bytes);
        write(&dir.path().join("z.txt"), b"tail");

        let envelope = pack(dir.path(), &["blob.bin", "z.txt"], 3);
        let result = &envelope["result"];
        assert_eq!(result["counts"]["skipped_non_utf8"], 1);
        assert_eq!(result["counts"]["truncated"], 1);
        assert_eq!(result["files"].as_array().unwrap().len(), 1);
        assert_eq!(result["files"][0]["path"], "z.txt");
        assert_eq!(result["files"][0]["content"], "tai");
        assert_eq!(result["unpacked"].as_array().unwrap().len(), 1);
        let skipped = &result["unpacked"][0];
        assert_eq!(skipped["path"], "blob.bin");
        assert_eq!(skipped["status"], "skipped_non_utf8");
        assert_eq!(skipped["full_bytes"], binary_bytes.len() as u64);
        assert_eq!(skipped["full_sha256"], sha256_hex(binary_bytes));
        assert!(skipped.get("content").is_none());
        // Non-UTF-8 bytes are not part of the content accounting.
        assert_eq!(result["content_bytes_full_candidates"], 4);
        assert_eq!(result["content_bytes_used"], 3);
        assert!(!envelope.to_string().contains("blob.bin\":{\"content"));
    }

    #[test]
    fn omitted_budget_is_explicit_when_budget_is_exhausted() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("a.txt"), b"12345");
        write(&dir.path().join("b.txt"), b"abcde");
        write(&dir.path().join("c.txt"), b"vwxyz");
        let result_envelope = pack(dir.path(), &["c.txt", "a.txt", "b.txt"], 7);
        let result = &result_envelope["result"];
        assert_eq!(result["counts"]["full"], 1);
        assert_eq!(result["counts"]["truncated"], 1);
        assert_eq!(result["counts"]["omitted_budget"], 1);
        assert_eq!(result["content_bytes_used"], 7);
        assert_eq!(content_sum(result), 7);
        let statuses: Vec<(&str, &str)> = result["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry["path"].as_str().unwrap(),
                    entry["status"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(statuses, vec![("a.txt", "full"), ("b.txt", "truncated")]);
        assert_eq!(result["unpacked"][0]["path"], "c.txt");
        assert_eq!(result["unpacked"][0]["status"], "omitted_budget");
        assert_eq!(result["unpacked"][0]["full_bytes"], 5);
        assert_eq!(result["unpacked"][0]["full_sha256"], sha256_hex(b"vwxyz"));
        // Every candidate is accounted for.
        let files = result["files"].as_array().unwrap();
        let unpacked = result["unpacked"].as_array().unwrap();
        assert_eq!(files.len() + unpacked.len(), 3);
    }

    #[test]
    fn sandbox_rejects_traversal_absolute_missing_and_directories() {
        let outer = tempfile::tempdir().unwrap();
        let root: PathBuf = outer.path().join("root");
        fs::create_dir_all(root.join("sub")).unwrap();
        write(&outer.path().join("outside.txt"), b"secret");
        write(&root.join("ok.txt"), b"ok");
        fs::create_dir_all(root.join("folder")).unwrap();

        let request = |files: Vec<String>, budget: u64| ContextRequest {
            files,
            budget_bytes: budget,
        };

        let traversal =
            pack_with_receipt(&root, &request(vec!["../outside.txt".into()], 64)).unwrap_err();
        assert_eq!(traversal.code, "sandbox_violation");
        let sneaky = pack_with_receipt(&root, &request(vec!["sub/../../outside.txt".into()], 64))
            .unwrap_err();
        assert_eq!(sneaky.code, "sandbox_violation");
        let absolute = pack_with_receipt(
            &root,
            &request(
                vec![outer
                    .path()
                    .join("outside.txt")
                    .to_string_lossy()
                    .into_owned()],
                64,
            ),
        )
        .unwrap_err();
        assert_eq!(absolute.code, "sandbox_violation");
        let drive_path = format!("C:{}", "/Windows/win.ini");
        let drive = pack_with_receipt(&root, &request(vec![drive_path], 64)).unwrap_err();
        assert_eq!(drive.code, "sandbox_violation");
        let missing = pack_with_receipt(&root, &request(vec!["nope.txt".into()], 64)).unwrap_err();
        assert_eq!(missing.code, "not_found");
        let directory = pack_with_receipt(&root, &request(vec!["folder".into()], 64)).unwrap_err();
        assert_eq!(directory.code, "invalid_input");
        let empty = pack_with_receipt(&root, &request(Vec::new(), 64)).unwrap_err();
        assert_eq!(empty.code, "invalid_input");
        let blank = pack_with_receipt(&root, &request(vec!["  ".into()], 64)).unwrap_err();
        assert_eq!(blank.code, "invalid_input");
        let too_big = pack_with_receipt(
            &root,
            &request(vec!["ok.txt".into()], MAX_CONTEXT_BUDGET + 1),
        )
        .unwrap_err();
        assert_eq!(too_big.code, "invalid_input");
        let too_many = pack_with_receipt(
            &root,
            &request(vec!["ok.txt".into(); MAX_CONTEXT_FILES + 1], 64),
        )
        .unwrap_err();
        assert_eq!(too_many.code, "limit_exceeded");

        // `sub/../ok.txt` stays inside the root and normalizes to `ok.txt`.
        let normalized =
            pack_with_receipt(&root, &request(vec!["sub/../ok.txt".into()], 64)).unwrap();
        assert_eq!(normalized["result"]["files"][0]["path"], "ok.txt");
    }

    #[test]
    fn oversized_candidates_hit_the_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        let large = vec![b'x'; (MAX_CANDIDATE_FILE_BYTES + 1) as usize];
        write(&dir.path().join("big.txt"), &large);
        let request = ContextRequest {
            files: vec!["big.txt".into()],
            budget_bytes: 1024,
        };
        let error = pack_with_receipt(dir.path(), &request).unwrap_err();
        assert_eq!(error.code, "limit_exceeded");
    }

    #[cfg(unix)]
    #[test]
    fn symlink_escaping_root_is_rejected() {
        use std::os::unix::fs::symlink;
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("root");
        fs::create_dir_all(&root).unwrap();
        write(&outer.path().join("outside.txt"), b"secret");
        write(&root.join("inside.txt"), b"ok");
        symlink(outer.path().join("outside.txt"), root.join("escape.txt")).unwrap();
        symlink(root.join("inside.txt"), root.join("inside-link.txt")).unwrap();

        let request = ContextRequest {
            files: vec!["escape.txt".into()],
            budget_bytes: 64,
        };
        assert_eq!(
            pack_with_receipt(&root, &request).unwrap_err().code,
            "sandbox_violation"
        );

        // A symlink that stays inside the root resolves to its target path.
        let inside = ContextRequest {
            files: vec!["inside-link.txt".into(), "inside.txt".into()],
            budget_bytes: 64,
        };
        let envelope = pack_with_receipt(&root, &inside).unwrap();
        assert_eq!(envelope["result"]["files"].as_array().unwrap().len(), 1);
        assert_eq!(envelope["result"]["files"][0]["path"], "inside.txt");
    }
}
