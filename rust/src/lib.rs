#![forbid(unsafe_code)]
//! Pure safe Rust execution core for Organon.
//!
//! Every computational tool returns a JSON envelope with a SHA-256 receipt.
//! The same library backs both the `organon` CLI and the `organon mcp` stdio
//! server, so identical inputs produce identical receipts on every platform.

pub mod api;
pub mod compiler;
pub mod context_pack;
pub mod handoff;
pub mod hub;
pub mod hub_types;
pub mod mcp;
pub mod output;
pub mod rational;
pub mod receipt;
pub mod runtime;
pub mod runtime_verify;
pub mod skill_audit;
pub mod stats;
pub mod table_probe;
pub mod tools;
pub mod two_by_two;
pub mod web;

/// Engine identifier embedded in every result envelope and result hash.
pub const ENGINE: &str = "organon-rust";
/// Engine version embedded in every result envelope and result hash.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Default per-file byte cap for `table-probe` (256 MiB).
pub const DEFAULT_MAX_BYTES: u64 = 268_435_456;

use std::fmt;

/// Structured tool error shared by the CLI and the MCP server.
///
/// `code` is a stable machine-readable slug; `message` is human readable and
/// never contains resolved absolute paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    pub code: String,
    pub message: String,
}

impl ToolError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_input", message)
    }

    pub fn sandbox(message: impl Into<String>) -> Self {
        Self::new("sandbox_violation", message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new("not_found", message)
    }

    pub fn limit(message: impl Into<String>) -> Self {
        Self::new("limit_exceeded", message)
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self::new("io_error", message)
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ToolError {}
