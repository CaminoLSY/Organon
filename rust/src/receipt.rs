//! SHA-256 receipts and canonical JSON hashing.
//!
//! Canonical JSON is compact RFC 8259 JSON with object keys sorted
//! lexicographically (byte order) at every nesting level and arrays kept in
//! order. Two inputs that serialize to the same canonical JSON produce the
//! same digest on Windows, Linux and macOS.
//!
//! Envelope formulas:
//!
//! * `input_sha256  = SHA-256(canonical_json({"tool": tool, "input": input}))`
//! * `result_sha256 = SHA-256(canonical_json({"tool": tool, "engine": engine,
//!   "version": version, "result": result}))`
//!
//! Tool implementations are responsible for making `input` content-addressed
//! (file bytes and parameters, never local paths).

use crate::{ToolError, ENGINE, VERSION};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

const SHA256_HEX_LEN: usize = 64;

/// Lowercase hexadecimal SHA-256 of `data`.
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    encode_hex(&digest)
}

/// Incremental SHA-256 helper for streaming file contents.
#[derive(Clone, Default)]
pub struct Sha256Stream {
    hasher: Sha256,
}

impl Sha256Stream {
    pub fn new() -> Self {
        Self {
            hasher: Sha256::new(),
        }
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.hasher.update(bytes);
    }

    pub fn finalize_hex(self) -> String {
        encode_hex(&self.hasher.finalize())
    }
}

/// SHA-256 of a file's raw bytes, streamed in 64 KiB chunks.
pub fn sha256_file_hex(path: &Path) -> Result<String, ToolError> {
    let file =
        File::open(path).map_err(|err| ToolError::io(format!("unable to open file: {err}")))?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut stream = Sha256Stream::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|err| ToolError::io(format!("unable to read file: {err}")))?;
        if read == 0 {
            break;
        }
        stream.update(&buffer[..read]);
    }
    Ok(stream.finalize_hex())
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Recursively rebuild a JSON value with object keys in sorted order.
///
/// `serde_json::Map` is already a `BTreeMap` by default; this explicit pass
/// keeps canonical output stable even if a downstream build enables the
/// `preserve_order` feature through feature unification.
pub fn canonicalize(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|left, right| left.0.cmp(right.0));
            let mut sorted = Map::new();
            for (key, item) in entries {
                sorted.insert(key.clone(), canonicalize(item));
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize).collect()),
        other => other.clone(),
    }
}

/// Compact canonical JSON text (sorted keys, no whitespace).
pub fn canonical_json(value: &Value) -> String {
    serde_json::to_string(&canonicalize(value)).expect("canonical JSON value always serializes")
}

/// Hash a canonical JSON document.
pub fn canonical_sha256(value: &Value) -> String {
    sha256_hex(canonical_json(value).as_bytes())
}

/// Compute the input digest for `(tool, input)`.
pub fn input_digest(tool: &str, input: &Value) -> String {
    canonical_sha256(&json!({"tool": tool, "input": input}))
}

/// Compute the result digest for `(tool, result)`.
pub fn result_digest(tool: &str, result: &Value) -> String {
    canonical_sha256(&json!({
        "tool": tool,
        "engine": ENGINE,
        "version": VERSION,
        "result": result,
    }))
}

/// Build the standard result envelope `{tool, engine, version, result, receipt}`.
pub fn finish(tool: &str, input: &Value, result: Value) -> Value {
    let result_sha256 = result_digest(tool, &result);
    let input_sha256 = input_digest(tool, input);
    json!({
        "tool": tool,
        "engine": ENGINE,
        "version": VERSION,
        "result": result,
        "receipt": {
            "input_sha256": input_sha256,
            "result_sha256": result_sha256,
        },
    })
}

/// True when `text` looks like a lowercase hexadecimal SHA-256 digest.
pub fn is_sha256_hex(text: &str) -> bool {
    text.len() == SHA256_HEX_LEN
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(is_sha256_hex(&sha256_hex(b"organon")));
        assert!(!is_sha256_hex("ABC"));
    }

    #[test]
    fn canonical_json_ignores_key_order_at_every_depth() {
        let first = json!({"b": 1, "a": {"z": [3, {"y": 2, "x": 1}], "m": true}});
        let second: Value =
            serde_json::from_str(r#"{"a":{"m":true,"z":[3,{"x":1,"y":2}]},"b":1}"#).unwrap();
        assert_eq!(canonical_json(&first), canonical_json(&second));
        assert_eq!(
            canonical_json(&first),
            r#"{"a":{"m":true,"z":[3,{"x":1,"y":2}]},"b":1}"#
        );
        assert_eq!(canonical_sha256(&first), canonical_sha256(&second));
        // Arrays stay ordered.
        assert_ne!(
            canonical_sha256(&json!([1, 2])),
            canonical_sha256(&json!([2, 1]))
        );
    }

    #[test]
    fn envelope_receipts_are_deterministic_and_sensitive() {
        let input = json!({"n": 10, "k": 1, "c": 6});
        let result = json!({"exact": "3/5"});
        let first = finish("eval-stats.reliability", &input, result.clone());
        let reordered: Value = serde_json::from_str(r#"{"c":6,"k":1,"n":10}"#).unwrap();
        let second = finish("eval-stats.reliability", &reordered, result);
        assert_eq!(first, second);
        assert_eq!(first["engine"], "organon-rust");
        assert_eq!(first["version"], env!("CARGO_PKG_VERSION"));
        let input_hash = first["receipt"]["input_sha256"].as_str().unwrap();
        let result_hash = first["receipt"]["result_sha256"].as_str().unwrap();
        assert!(is_sha256_hex(input_hash));
        assert!(is_sha256_hex(result_hash));

        let changed = finish("eval-stats.reliability", &input, json!({"exact": "2/5"}));
        assert_eq!(
            changed["receipt"]["input_sha256"],
            first["receipt"]["input_sha256"]
        );
        assert_ne!(
            changed["receipt"]["result_sha256"],
            first["receipt"]["result_sha256"]
        );

        let other_tool = finish("other.tool", &input, json!({"exact": "3/5"}));
        assert_ne!(
            other_tool["receipt"]["input_sha256"],
            first["receipt"]["input_sha256"]
        );
        assert_ne!(
            other_tool["receipt"]["result_sha256"],
            first["receipt"]["result_sha256"]
        );
    }
}
