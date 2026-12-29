//! Local-only HTTP server for `organon ui` (loopback bind, random session token, Host and CSP checks).

use crate::hub_types::HubContext;
use crate::ToolError;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded_assets.rs"));
}

const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
const MAX_REQUEST_LINE_BYTES: usize = 8 * 1024;
const MAX_HEADER_LINE_BYTES: usize = 8 * 1024;
const MAX_HEADER_COUNT: usize = 100;
const MAX_HEADER_TOTAL_BYTES: usize = 32 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const CONTENT_SECURITY_POLICY: &str =
    "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'";

/// Generate a cryptographically random 32-byte lowercase hex token using OS CSPRNG.
pub fn generate_token() -> String {
    let mut buf = [0u8; 32];
    getrandom::getrandom(&mut buf).expect("OS random generator available");
    let mut s = String::with_capacity(64);
    for b in buf {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Bind the loopback-only listener on `127.0.0.1:port` (port 0 picks an OS-assigned free port).
pub fn bind_listener(port: u16) -> Result<TcpListener, ToolError> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpListener::bind(address).map_err(|err| ToolError::io(format!("cannot bind {address}: {err}")))
}

/// Run a blocking local HTTP server on `127.0.0.1:port` (port 0 picks an OS-assigned free port).
/// Prints one line to stderr: `ORGANON_UI_URL=http://127.0.0.1:<port>/?token=<token>` once listening.
pub fn serve(ctx: Arc<HubContext>, port: u16, token: String) -> Result<(), ToolError> {
    let listener = bind_listener(port)?;
    let bound_port = listener
        .local_addr()
        .map_err(|err| ToolError::io(format!("cannot read bound address: {err}")))?
        .port();
    eprintln!("ORGANON_UI_URL=http://127.0.0.1:{bound_port}/?token={token}");
    let _ = std::io::stderr().flush();
    serve_with_listener(ctx, listener, token)
}

/// Serve on an already-bound listener with the given session token.
pub fn serve_with_listener(
    ctx: Arc<HubContext>,
    listener: TcpListener,
    token: String,
) -> Result<(), ToolError> {
    accept_loop(ctx, listener, Arc::new(token))
}

/// Bind `127.0.0.1:port` and serve on a background thread; returns `(actual_port, handle)`.
pub fn spawn_local(
    ctx: Arc<HubContext>,
    port: u16,
    token: String,
) -> Result<(u16, thread::JoinHandle<()>), ToolError> {
    let listener = bind_listener(port)?;
    let bound_port = listener
        .local_addr()
        .map_err(|err| ToolError::io(format!("cannot read bound address: {err}")))?
        .port();
    let handle = thread::Builder::new()
        .name("organon-ui-http".to_string())
        .spawn(move || {
            let _ = accept_loop(ctx, listener, Arc::new(token));
        })
        .map_err(|err| ToolError::io(format!("cannot spawn UI server thread: {err}")))?;
    Ok((bound_port, handle))
}

fn accept_loop(
    ctx: Arc<HubContext>,
    listener: TcpListener,
    token: Arc<String>,
) -> Result<(), ToolError> {
    let mut consecutive_errors: u32 = 0;
    loop {
        match listener.accept() {
            Ok((stream, _peer)) => {
                consecutive_errors = 0;
                let ctx = Arc::clone(&ctx);
                let token = Arc::clone(&token);
                let _ = thread::Builder::new()
                    .name("organon-ui-conn".to_string())
                    .spawn(move || {
                        let _ = handle_connection(stream, &ctx, &token);
                    });
            }
            Err(_) => {
                consecutive_errors = consecutive_errors.saturating_add(1);
                let backoff_ms = u64::from(consecutive_errors.min(25)) * 10;
                thread::sleep(Duration::from_millis(backoff_ms));
            }
        }
    }
}

enum LineOutcome {
    Line(Vec<u8>),
    Eof,
    TooLong,
}

fn read_http_line<R: BufRead>(reader: &mut R, max: usize) -> std::io::Result<LineOutcome> {
    let mut line: Vec<u8> = Vec::new();
    loop {
        let mut take_len = 0usize;
        let mut has_newline = false;
        let mut eof = false;
        let mut too_long = false;
        {
            let available = match reader.fill_buf() {
                Ok(buffer) => buffer,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            };
            if available.is_empty() {
                eof = true;
            } else if let Some(index) = available.iter().position(|&byte| byte == b'\n') {
                take_len = index + 1;
                has_newline = true;
            } else {
                take_len = available.len();
            }
            if !eof {
                if line.len() + take_len > max {
                    too_long = true;
                } else {
                    line.extend_from_slice(&available[..take_len]);
                }
            }
        }
        if eof {
            return Ok(if line.is_empty() {
                LineOutcome::Eof
            } else {
                LineOutcome::Line(line)
            });
        }
        reader.consume(take_len);
        if too_long {
            return Ok(LineOutcome::TooLong);
        }
        if has_newline {
            return Ok(LineOutcome::Line(line));
        }
    }
}

fn trim_line_ending(line: &[u8]) -> &[u8] {
    let mut end = line.len();
    while end > 0 && (line[end - 1] == b'\n' || line[end - 1] == b'\r') {
        end -= 1;
    }
    &line[..end]
}

fn normalize_path(target: &str) -> String {
    let raw = target.split('?').next().unwrap_or(target);
    let mut path = if let Some(rest) = raw.strip_prefix("./") {
        format!("/{rest}")
    } else if let Some(rest) = raw.strip_prefix("/./") {
        format!("/{rest}")
    } else {
        raw.to_string()
    };
    if path.is_empty() {
        path = "/".to_string();
    }
    path
}

fn host_allowed(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    for prefix in ["127.0.0.1", "localhost"] {
        if let Some(rest) = host.strip_prefix(prefix) {
            if rest.is_empty() {
                return true;
            }
            if let Some(port) = rest.strip_prefix(':') {
                return !port.is_empty()
                    && port.len() <= 5
                    && port.bytes().all(|byte| byte.is_ascii_digit());
            }
        }
    }
    false
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference: u8 = 0;
    for (a, b) in left.iter().zip(right.iter()) {
        difference |= a ^ b;
    }
    difference == 0
}

fn status_for_error(code: &str) -> u16 {
    match code {
        "stale_plan" => 409,
        "not_found" => 404,
        "sandbox_violation" => 403,
        _ => 400,
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Payload Too Large",
        414 => "URI Too Long",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        _ => "Error",
    }
}

fn error_body(code: &str, message: &str) -> Value {
    json!({"error": code, "message": message})
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {length}\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Security-Policy: {csp}\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\n\r\n",
        reason = reason_phrase(status),
        length = body.len(),
        csp = CONTENT_SECURITY_POLICY,
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;
    let _ = stream.shutdown(std::net::Shutdown::Write);
    Ok(())
}

fn write_json_response(stream: &mut TcpStream, status: u16, body: &Value) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(body)
        .unwrap_or_else(|_| b"{\"error\":\"serialization_error\"}".to_vec());
    write_response(stream, status, "application/json; charset=utf-8", &bytes)
}

fn handle_connection(
    mut stream: TcpStream,
    ctx: &HubContext,
    expected_token: &str,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let reader_stream = stream.try_clone()?;
    let mut reader = BufReader::new(reader_stream);

    let request_line = match read_http_line(&mut reader, MAX_REQUEST_LINE_BYTES)? {
        LineOutcome::Line(line) => line,
        LineOutcome::Eof => return Ok(()),
        LineOutcome::TooLong => {
            return write_json_response(
                &mut stream,
                414,
                &error_body("uri_too_long", "request line is too long"),
            )
        }
    };
    let request_text = String::from_utf8_lossy(trim_line_ending(&request_line)).into_owned();
    let mut parts = request_text.split_whitespace();
    let (Some(method), Some(target), Some(_version)) = (parts.next(), parts.next(), parts.next())
    else {
        return write_json_response(
            &mut stream,
            400,
            &error_body("bad_request", "malformed request line"),
        );
    };
    if parts.next().is_some() {
        return write_json_response(
            &mut stream,
            400,
            &error_body("bad_request", "malformed request line"),
        );
    }
    let method = method.to_ascii_uppercase();
    let target = target.to_string();

    let mut headers: Vec<(String, String)> = Vec::new();
    let mut header_total = 0usize;
    loop {
        match read_http_line(&mut reader, MAX_HEADER_LINE_BYTES)? {
            LineOutcome::Eof => return Ok(()),
            LineOutcome::TooLong => {
                return write_json_response(
                    &mut stream,
                    431,
                    &error_body("headers_too_large", "request headers are too large"),
                )
            }
            LineOutcome::Line(line) => {
                let trimmed = trim_line_ending(&line);
                if trimmed.is_empty() {
                    break;
                }
                header_total += line.len();
                if headers.len() >= MAX_HEADER_COUNT || header_total > MAX_HEADER_TOTAL_BYTES {
                    return write_json_response(
                        &mut stream,
                        431,
                        &error_body("headers_too_large", "request headers are too large"),
                    );
                }
                let text = String::from_utf8_lossy(trimmed);
                let Some((name, value)) = text.split_once(':') else {
                    return write_json_response(
                        &mut stream,
                        400,
                        &error_body("bad_request", "malformed header line"),
                    );
                };
                headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
            }
        }
    }
    let header_value = |name: &str| -> Option<&str> {
        headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };

    // Host validation applies to every request (including static assets) to
    // block DNS-rebinding tricks against the loopback listener.
    if !host_allowed(header_value("host").unwrap_or("")) {
        return write_json_response(
            &mut stream,
            403,
            &error_body("forbidden_host", "Host header must be a loopback address"),
        );
    }
    if method != "GET" && method != "POST" {
        return write_json_response(
            &mut stream,
            405,
            &error_body("method_not_allowed", "only GET and POST are supported"),
        );
    }
    if let Some(encoding) = header_value("transfer-encoding") {
        if !encoding.eq_ignore_ascii_case("identity") {
            return write_json_response(
                &mut stream,
                411,
                &error_body(
                    "length_required",
                    "Transfer-Encoding is not supported; send Content-Length",
                ),
            );
        }
    }
    let content_length = match header_value("content-length") {
        Some(raw) => match raw.trim().parse::<u64>() {
            Ok(length) => length,
            Err(_) => {
                return write_json_response(
                    &mut stream,
                    400,
                    &error_body("bad_request", "invalid Content-Length header"),
                )
            }
        },
        None => {
            if method == "POST" {
                return write_json_response(
                    &mut stream,
                    411,
                    &error_body("length_required", "Content-Length is required on POST"),
                );
            }
            0
        }
    };
    if content_length > MAX_BODY_BYTES as u64 {
        return write_json_response(
            &mut stream,
            413,
            &error_body("payload_too_large", "request body exceeds 8 MiB"),
        );
    }
    let mut body_bytes = vec![0u8; content_length as usize];
    if content_length > 0 {
        reader.read_exact(&mut body_bytes)?;
    }

    let path = normalize_path(&target);

    if method == "GET" {
        let static_asset: Option<(&str, &str)> = match path.as_str() {
            "/" | "/index.html" => Some((embedded::INDEX_HTML, "text/html; charset=utf-8")),
            "/app.js" => Some((embedded::APP_JS, "application/javascript; charset=utf-8")),
            "/app.css" => Some((embedded::APP_CSS, "text/css; charset=utf-8")),
            _ => None,
        };
        if let Some((body, content_type)) = static_asset {
            return write_response(&mut stream, 200, content_type, body.as_bytes());
        }
    }

    if path == "/api" || path.starts_with("/api/") {
        let provided = header_value("x-organon-token").unwrap_or("");
        if !constant_time_eq(provided.as_bytes(), expected_token.as_bytes()) {
            return write_json_response(
                &mut stream,
                401,
                &error_body("unauthorized", "missing or invalid session token"),
            );
        }
        let body_value: Value = if body_bytes.iter().all(|byte| byte.is_ascii_whitespace()) {
            json!({})
        } else {
            match serde_json::from_slice(&body_bytes) {
                Ok(value) => value,
                Err(_) => {
                    return write_json_response(
                        &mut stream,
                        400,
                        &error_body("invalid_json", "request body is not valid JSON"),
                    )
                }
            }
        };
        return match crate::api::dispatch(ctx, &method, &path, &body_value) {
            Ok(value) => match serde_json::to_vec(&value) {
                Ok(bytes) => {
                    write_response(&mut stream, 200, "application/json; charset=utf-8", &bytes)
                }
                Err(_) => write_json_response(
                    &mut stream,
                    500,
                    &error_body("serialization_error", "could not serialize response"),
                ),
            },
            Err(error) => {
                let status = status_for_error(&error.code);
                let body = json!({"error": error.code, "message": error.message});
                write_json_response(&mut stream, status, &body)
            }
        };
    }

    write_json_response(&mut stream, 404, &error_body("not_found", "unknown path"))
}
