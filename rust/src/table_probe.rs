//! Streaming delimited-table audit and join-size predictor.
//!
//! Mirrors `tests/oracle/table_probe.py` for the fields
//! `rows`, `missing_by_column_and_marker`, `key`, `time` and `join`.
//!
//! Memory: rows are never retained. Only per-key multiplicities
//! (`HashMap<Vec<String>, u64>`, `O(distinct keys)` memory) and per-column
//! missing counters are kept, so a 500k-row file streams in constant-ish
//! memory. Inputs are confined to a canonicalized `--root` sandbox: relative
//! paths resolve against the root, `..` and symlink escapes are rejected,
//! non-regular files are refused and a byte cap bounds reads.
//!
//! Receipts are content-addressed: `input_sha256` covers file SHA-256 digests
//! and parameters, never local paths.

use crate::receipt::{finish, sha256_file_hex};
use crate::ToolError;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Canonicalize a sandbox root and require it to be a directory.
pub fn canonical_root(root: &Path) -> Result<PathBuf, ToolError> {
    let canonical =
        fs::canonicalize(root).map_err(|_| ToolError::sandbox("sandbox root is not accessible"))?;
    if !canonical.is_dir() {
        return Err(ToolError::sandbox("sandbox root is not a directory"));
    }
    Ok(canonical)
}

fn resolve_in_canonical_root(
    canonical_root: &Path,
    target: &Path,
    expect_dir: bool,
) -> Result<(PathBuf, fs::Metadata), ToolError> {
    let candidate = if target.is_absolute() {
        target.to_path_buf()
    } else {
        canonical_root.join(target)
    };
    let canonical = fs::canonicalize(&candidate)
        .map_err(|_| ToolError::not_found("input path does not exist or is not accessible"))?;
    if !canonical.starts_with(canonical_root) {
        return Err(ToolError::sandbox("path resolves outside the sandbox root"));
    }
    let metadata = fs::metadata(&canonical)
        .map_err(|_| ToolError::not_found("input path does not exist or is not accessible"))?;
    if expect_dir {
        if !metadata.is_dir() {
            return Err(ToolError::invalid("target must be a directory"));
        }
    } else if !metadata.is_file() {
        return Err(ToolError::invalid("target must be a regular file"));
    }
    Ok((canonical, metadata))
}

/// Resolve a regular file inside an already canonicalized root.
pub fn resolve_file_in_canonical_root(
    canonical_root: &Path,
    target: &Path,
) -> Result<(PathBuf, u64), ToolError> {
    let (path, metadata) = resolve_in_canonical_root(canonical_root, target, false)?;
    Ok((path, metadata.len()))
}

/// True when a raw path string looks absolute on any supported platform.
///
/// Rejects leading `/` or `\` (rooted and UNC/network forms), Windows drive
/// prefixes (an ASCII letter followed by `:` and a separator, or a
/// drive-relative form like `C:foo`) on every OS, and any path that
/// `Path::is_absolute` or the first path component reports as rooted or
/// prefixed.
pub fn is_absolute_like(raw: &str) -> bool {
    if raw.starts_with('/') || raw.starts_with('\\') {
        return true;
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return true;
    }
    matches!(
        path.components().next(),
        Some(std::path::Component::Prefix(_)) | Some(std::path::Component::RootDir)
    )
}

/// True when `raw` is empty, absolute-like, contains a NUL byte, names the
/// root itself, or walks upward past the root with `..` components.
///
/// This is a lexical check; the canonicalization gate in
/// [`resolve_relative_file_in_canonical_root`] additionally rejects symlink and
/// junction escapes.
pub fn escapes_root_lexically(raw: &str) -> bool {
    if raw.is_empty() || raw.contains('\0') || is_absolute_like(raw) {
        return true;
    }
    let mut depth: i64 = 0;
    for component in Path::new(raw).components() {
        match component {
            std::path::Component::Normal(_) => depth += 1,
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            std::path::Component::RootDir | std::path::Component::Prefix(_) => return true,
        }
    }
    depth == 0
}

/// Resolve a relative-only path to a regular file inside a canonical root.
///
/// Returns the canonical path, the canonical path relative to the root as a
/// POSIX string (normalized, no `.`/`..` segments) and the file size. Absolute
/// paths (including Windows drive prefixes on every OS), lexical `..` escapes,
/// symlink or junction escapes outside the root, missing targets and
/// non-regular files are rejected.
pub fn resolve_relative_file_in_canonical_root(
    canonical_root: &Path,
    raw: &str,
) -> Result<(PathBuf, String, u64), ToolError> {
    if raw.trim().is_empty() {
        return Err(ToolError::invalid("path must be a non-empty relative path"));
    }
    if raw.contains('\0') {
        return Err(ToolError::invalid("path contains a NUL byte"));
    }
    if is_absolute_like(raw) {
        return Err(ToolError::sandbox(
            "absolute paths are not allowed; pass a path relative to the sandbox root",
        ));
    }
    if escapes_root_lexically(raw) {
        return Err(ToolError::sandbox(
            "path escapes the sandbox root or names the root itself",
        ));
    }
    let candidate = canonical_root.join(raw);
    let canonical = fs::canonicalize(&candidate)
        .map_err(|_| ToolError::not_found("input path does not exist or is not accessible"))?;
    if !canonical.starts_with(canonical_root) {
        return Err(ToolError::sandbox("path resolves outside the sandbox root"));
    }
    let metadata = fs::metadata(&canonical)
        .map_err(|_| ToolError::not_found("input path does not exist or is not accessible"))?;
    if !metadata.is_file() {
        return Err(ToolError::invalid("target must be a regular file"));
    }
    let relative = canonical
        .strip_prefix(canonical_root)
        .map_err(|_| ToolError::sandbox("path resolves outside the sandbox root"))?;
    let mut segments: Vec<String> = Vec::new();
    for component in relative.components() {
        match component {
            std::path::Component::Normal(part) => {
                let text = part
                    .to_str()
                    .ok_or_else(|| ToolError::invalid("path is not valid UTF-8"))?;
                segments.push(text.to_string());
            }
            _ => return Err(ToolError::sandbox("path resolves outside the sandbox root")),
        }
    }
    if segments.is_empty() {
        return Err(ToolError::invalid("target must be a regular file"));
    }
    Ok((canonical, segments.join("/"), metadata.len()))
}

/// Resolve a regular file inside `root` (canonicalizing `root` first).
pub fn resolve_file_in_root(root: &Path, target: &Path) -> Result<(PathBuf, u64), ToolError> {
    let canonical = canonical_root(root)?;
    resolve_file_in_canonical_root(&canonical, target)
}

/// Resolve a directory inside an already canonicalized root.
pub fn resolve_dir_in_canonical_root(
    canonical_root: &Path,
    target: &Path,
) -> Result<PathBuf, ToolError> {
    resolve_in_canonical_root(canonical_root, target, true).map(|(path, _)| path)
}

/// Request parameters for a table audit (shared by CLI and MCP).
#[derive(Debug, Clone, Default)]
pub struct ProbeRequest {
    pub left: String,
    pub left_key: Vec<String>,
    pub right: Option<String>,
    pub right_key: Option<Vec<String>>,
    pub missing: Vec<String>,
    pub column_missing: Vec<String>,
    pub right_column_missing: Vec<String>,
    pub time: Option<String>,
    pub delimiter: Option<String>,
    pub max_bytes: u64,
}

struct ReadOptions {
    keys: Vec<String>,
    missing: Vec<String>,
    column_missing: Vec<String>,
    time_field: Option<String>,
    delimiter: Option<char>,
    max_bytes: u64,
}

struct TableInfo {
    info: Value,
    key_counts: HashMap<Vec<String>, u64>,
    rows: u64,
}

struct BoundedReader<R> {
    inner: R,
    read: u64,
    limit: u64,
}

impl<R: Read> BoundedReader<R> {
    fn new(inner: R, limit: u64, already_read: u64) -> Self {
        Self {
            inner,
            read: already_read,
            limit,
        }
    }
}

impl<R: Read> Read for BoundedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let remaining = self.limit.saturating_sub(self.read);
        if remaining == 0 {
            // Probe one byte so a file that grew past the cap is detected.
            let mut probe = [0u8; 1];
            let count = self.inner.read(&mut probe)?;
            if count == 0 {
                return Ok(0);
            }
            return Err(io::Error::other(
                "input grew beyond the max_bytes limit while reading",
            ));
        }
        let allowed = usize::try_from(remaining.min(buf.len() as u64)).unwrap_or(buf.len());
        let count = self.inner.read(&mut buf[..allowed])?;
        self.read += count as u64;
        Ok(count)
    }
}

fn read_up_to(file: &mut File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0usize;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(filled)
}

fn python_list(items: &[String]) -> String {
    format!(
        "[{}]",
        items
            .iter()
            .map(|item| format!("'{item}'"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn delimiter_for(path: &Path, requested: Option<char>) -> u8 {
    if let Some(delimiter) = requested {
        return delimiter as u8;
    }
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .unwrap_or_default();
    if extension == "tsv" || extension == "tab" {
        b'\t'
    } else {
        b','
    }
}

fn read_table(path: &Path, options: &ReadOptions) -> Result<TableInfo, ToolError> {
    let mut file =
        File::open(path).map_err(|err| ToolError::io(format!("unable to open input: {err}")))?;
    let mut bom_probe = [0u8; 3];
    let probed = read_up_to(&mut file, &mut bom_probe)
        .map_err(|err| ToolError::io(format!("unable to read input: {err}")))?;
    let has_bom = probed == 3 && bom_probe == *b"\xEF\xBB\xBF";
    let consumed = if has_bom {
        3
    } else {
        // The probe bytes are not part of a BOM: rewind so the CSV reader sees them.
        file.seek(SeekFrom::Start(0))
            .map_err(|err| ToolError::io(format!("unable to read input: {err}")))?;
        0
    };
    let bounded = BoundedReader::new(file, options.max_bytes, consumed);
    let delimiter = delimiter_for(path, options.delimiter);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(false)
        .delimiter(delimiter)
        .from_reader(bounded);

    let mut records = reader.records();
    let header_record = match records.next() {
        None => {
            return Err(ToolError::invalid(
                "Supply a header with distinct, nonempty column names.",
            ))
        }
        Some(Ok(record)) => record,
        Some(Err(err)) => return Err(map_csv_error(&err)),
    };
    let header: Vec<String> = header_record.iter().map(str::to_string).collect();
    let unique: HashSet<&str> = header.iter().map(String::as_str).collect();
    if header.is_empty() || header.iter().any(String::is_empty) || unique.len() != header.len() {
        return Err(ToolError::invalid(
            "Supply a header with distinct, nonempty column names.",
        ));
    }

    let mut needed: Vec<&str> = options.keys.iter().map(String::as_str).collect();
    if let Some(time_field) = &options.time_field {
        needed.push(time_field.as_str());
    }
    let unknown: BTreeSet<String> = needed
        .iter()
        .filter(|column| !header.iter().any(|name| name == *column))
        .map(|column| (*column).to_string())
        .collect();
    if !unknown.is_empty() {
        let listed: Vec<String> = unknown.into_iter().collect();
        return Err(ToolError::invalid(format!(
            "Unknown columns: {}",
            python_list(&listed)
        )));
    }
    let key_set: HashSet<&str> = options.keys.iter().map(String::as_str).collect();
    if key_set.len() != options.keys.len() {
        return Err(ToolError::invalid("The key repeats a column."));
    }

    // Per-column missing markers: the empty string plus global and column markers.
    let mut markers: Vec<HashSet<String>> = header
        .iter()
        .map(|_| {
            let mut set: HashSet<String> = HashSet::new();
            set.insert(String::new());
            for marker in &options.missing {
                set.insert(marker.clone());
            }
            set
        })
        .collect();
    for assignment in &options.column_missing {
        let Some((column, value)) = assignment.split_once('=') else {
            return Err(ToolError::invalid(format!(
                "Expected an existing COLUMN=VALUE marker: {assignment}"
            )));
        };
        let Some(index) = header.iter().position(|name| name == column) else {
            return Err(ToolError::invalid(format!(
                "Expected an existing COLUMN=VALUE marker: {assignment}"
            )));
        };
        markers[index].insert(value.to_string());
    }

    let key_positions: Vec<usize> = options
        .keys
        .iter()
        .map(|key| {
            header
                .iter()
                .position(|name| name == key)
                .expect("key column validated")
        })
        .collect();
    let time_position = options.time_field.as_ref().map(|field| {
        header
            .iter()
            .position(|name| name == field)
            .expect("time column validated")
    });

    let mut missing_counts: Vec<BTreeMap<String, u64>> =
        header.iter().map(|_| BTreeMap::new()).collect();
    let mut key_counts: HashMap<Vec<String>, u64> = HashMap::new();
    let mut absent_keys: u64 = 0;
    let mut invalid_dates: u64 = 0;
    let mut rows: u64 = 0;
    let mut naive_range: Option<(i128, i128)> = None;
    let mut utc_range: Option<(i128, i128)> = None;

    for record in records {
        let record = record.map_err(|err| map_csv_error(&err))?;
        if record.is_empty() {
            continue;
        }
        rows += 1;
        for (index, value) in record.iter().enumerate() {
            if markers[index].contains(value) {
                *missing_counts[index].entry(value.to_string()).or_insert(0) += 1;
            }
        }
        if !key_positions.is_empty() {
            let key: Vec<String> = key_positions
                .iter()
                .map(|&position| record[position].to_string())
                .collect();
            let incomplete = key_positions
                .iter()
                .zip(key.iter())
                .any(|(&position, component)| markers[position].contains(component));
            if incomplete {
                absent_keys += 1;
            } else {
                *key_counts.entry(key).or_insert(0) += 1;
            }
        }
        if let Some(position) = time_position {
            let value = &record[position];
            if !markers[position].contains(value) {
                match parse_iso_timestamp(value) {
                    Ok((TimeKind::Naive, micros)) => update_range(&mut naive_range, micros),
                    Ok((TimeKind::Utc, micros)) => update_range(&mut utc_range, micros),
                    Err(()) => invalid_dates += 1,
                }
            }
        }
    }

    let mut missing_json = Map::new();
    for (name, counts) in header.iter().zip(missing_counts.iter()) {
        let mut per_marker = Map::new();
        for (marker, count) in counts {
            per_marker.insert(marker.clone(), json!(count));
        }
        missing_json.insert(name.clone(), Value::Object(per_marker));
    }
    let mut info = Map::new();
    info.insert("rows".to_string(), json!(rows));
    info.insert(
        "missing_by_column_and_marker".to_string(),
        Value::Object(missing_json),
    );
    if !options.keys.is_empty() {
        let repeated = key_counts.values().filter(|count| **count > 1).count() as u64;
        let excess: u64 = key_counts.values().map(|count| count - 1).sum();
        info.insert(
            "key".to_string(),
            json!({
                "columns": options.keys,
                "incomplete_rows": absent_keys,
                "distinct_complete_keys": key_counts.len() as u64,
                "repeated_keys": repeated,
                "excess_rows_over_one_per_present_key": excess,
            }),
        );
    }
    if let Some(time_field) = &options.time_field {
        let mut ranges = Map::new();
        if let Some((low, high)) = naive_range {
            ranges.insert(
                "naive".to_string(),
                json!([format_timestamp(low, false), format_timestamp(high, false)]),
            );
        }
        if let Some((low, high)) = utc_range {
            ranges.insert(
                "utc".to_string(),
                json!([format_timestamp(low, true), format_timestamp(high, true)]),
            );
        }
        info.insert(
            "time".to_string(),
            json!({
                "column": time_field,
                "invalid_nonmissing": invalid_dates,
                "iso_ranges": Value::Object(ranges),
            }),
        );
    }
    Ok(TableInfo {
        info: Value::Object(info),
        key_counts,
        rows,
    })
}

fn map_csv_error(error: &csv::Error) -> ToolError {
    match error.kind() {
        csv::ErrorKind::UnequalLengths {
            pos,
            len,
            expected_len,
        } => {
            let line = pos.as_ref().map(|position| position.line()).unwrap_or(0);
            ToolError::invalid(format!(
                "Record ending on line {line} has {len} fields, expected {expected_len}."
            ))
        }
        csv::ErrorKind::Utf8 { .. } => {
            ToolError::invalid("Input is not valid UTF-8 (or contains invalid CSV quoting).")
        }
        csv::ErrorKind::Io(io_error) => ToolError::io(format!("unable to read input: {io_error}")),
        _ => ToolError::invalid(format!("Input is not valid CSV: {error}")),
    }
}

fn join_counts(
    left: &TableInfo,
    left_keys: &HashMap<Vec<String>, u64>,
    right: &TableInfo,
    right_keys: &HashMap<Vec<String>, u64>,
) -> Value {
    let matched_left: u128 = left_keys
        .iter()
        .filter(|(key, _)| right_keys.contains_key(*key))
        .map(|(_, count)| *count as u128)
        .sum();
    let matched_right: u128 = right_keys
        .iter()
        .filter(|(key, _)| left_keys.contains_key(*key))
        .map(|(_, count)| *count as u128)
        .sum();
    let inner: u128 = left_keys
        .iter()
        .map(|(key, count)| *count as u128 * *right_keys.get(key).unwrap_or(&0) as u128)
        .sum();
    let lost_left: u128 = left.rows as u128 - matched_left;
    let many_to_many = left_keys
        .iter()
        .filter(|(key, count)| **count > 1 && right_keys.get(*key).is_some_and(|other| *other > 1))
        .count();
    let inner_rows_per_left_row = if left.rows == 0 {
        Value::Null
    } else {
        json!(inner as f64 / left.rows as f64)
    };
    json!({
        "policy": "Exact strings; any marked component makes a key unmatchable.",
        "matched_left_rows": matched_left as u64,
        "unmatched_left_rows": lost_left as u64,
        "unmatched_right_rows": (right.rows as u128 - matched_right) as u64,
        "distinct_many_to_many_keys": many_to_many as u64,
        "inner_join_rows": inner as u64,
        "left_join_rows": (inner + lost_left) as u64,
        "inner_rows_per_left_row": inner_rows_per_left_row,
        "extra_matches_over_matched_left_rows": (inner - matched_left) as u64,
    })
}

fn update_range(range: &mut Option<(i128, i128)>, value: i128) {
    *range = Some(match *range {
        None => (value, value),
        Some((low, high)) => (low.min(value), high.max(value)),
    });
}

/// Run a table audit and wrap the result in the standard receipt envelope.
pub fn probe_with_receipt(root: &Path, request: &ProbeRequest) -> Result<Value, ToolError> {
    let canonical = canonical_root(root)?;

    let has_right_key = request
        .right_key
        .as_ref()
        .is_some_and(|keys| !keys.is_empty());
    let right_key: Vec<String> = if has_right_key {
        request.right_key.clone().unwrap_or_default()
    } else {
        request.left_key.clone()
    };
    if ((has_right_key || !request.right_column_missing.is_empty()) && request.right.is_none())
        || (request.right.is_some()
            && (request.left_key.is_empty() || right_key.len() != request.left_key.len()))
    {
        return Err(ToolError::invalid(
            "A join needs equal numbers of keys on both sides.",
        ));
    }
    let delimiter = match request.delimiter.as_deref() {
        None => None,
        Some("comma") => Some(','),
        Some("tab") => Some('\t'),
        Some(other) => {
            return Err(ToolError::invalid(format!(
                "delimiter must be 'comma' or 'tab'; got {other:?}."
            )))
        }
    };

    let (left_path, left_size) =
        resolve_file_in_canonical_root(&canonical, Path::new(&request.left))?;
    if left_size > request.max_bytes {
        return Err(ToolError::limit(format!(
            "left input is {left_size} bytes, exceeding the max_bytes limit of {} bytes.",
            request.max_bytes
        )));
    }
    let right_resolved = match &request.right {
        Some(path) => {
            let (resolved, size) = resolve_file_in_canonical_root(&canonical, Path::new(path))?;
            if size > request.max_bytes {
                return Err(ToolError::limit(format!(
                    "right input is {size} bytes, exceeding the max_bytes limit of {} bytes.",
                    request.max_bytes
                )));
            }
            Some((resolved, size))
        }
        None => None,
    };

    let left_digest = sha256_file_hex(&left_path)?;
    let right_digest = match &right_resolved {
        Some((path, _)) => Some(sha256_file_hex(path)?),
        None => None,
    };

    let left_options = ReadOptions {
        keys: request.left_key.clone(),
        missing: request.missing.clone(),
        column_missing: request.column_missing.clone(),
        time_field: request.time.clone(),
        delimiter,
        max_bytes: request.max_bytes,
    };
    let left = read_table(&left_path, &left_options)?;
    let mut result = Map::new();
    result.insert("left".to_string(), left.info.clone());

    if let Some((right_path, _)) = &right_resolved {
        let right_options = ReadOptions {
            keys: right_key.clone(),
            missing: request.missing.clone(),
            column_missing: request.right_column_missing.clone(),
            time_field: None,
            delimiter,
            max_bytes: request.max_bytes,
        };
        let right = read_table(right_path, &right_options)?;
        let join = join_counts(&left, &left.key_counts, &right, &right.key_counts);
        result.insert("right".to_string(), right.info.clone());
        result.insert("join".to_string(), join);
    }

    let mut missing = request.missing.clone();
    missing.sort();
    missing.dedup();
    let mut column_missing = request.column_missing.clone();
    column_missing.sort();
    column_missing.dedup();
    let mut right_column_missing = request.right_column_missing.clone();
    right_column_missing.sort();
    right_column_missing.dedup();

    // Content-addressed input: file digests + parameters only, never local paths.
    let input = json!({
        "left": {"sha256": left_digest, "size_bytes": left_size},
        "left_key": request.left_key,
        "right": right_resolved
            .as_ref()
            .map(|(_, size)| json!({"sha256": right_digest, "size_bytes": size}))
            .unwrap_or(Value::Null),
        "right_key": right_key,
        "missing": missing,
        "column_missing": column_missing,
        "right_column_missing": right_column_missing,
        "time": request.time,
        "delimiter": request.delimiter,
        "max_bytes": request.max_bytes,
    });
    Ok(finish("table-probe", &input, Value::Object(result)))
}

// ---------------------------------------------------------------------------
// ISO 8601 timestamp subset
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimeKind {
    Naive,
    Utc,
}

const MICROS_PER_DAY: i128 = 86_400_000_000;

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { y + 1 } else { y }, month, day)
}

fn parse_fixed_digits(bytes: &[u8], start: usize, length: usize) -> Result<i64, ()> {
    if start + length > bytes.len() {
        return Err(());
    }
    let mut value = 0i64;
    for &byte in &bytes[start..start + length] {
        if !byte.is_ascii_digit() {
            return Err(());
        }
        value = value * 10 + (byte - b'0') as i64;
    }
    Ok(value)
}

/// Parse a practical ISO 8601 subset accepted by Python's `datetime.fromisoformat`:
/// `YYYY-MM-DD[(T|t| )HH:MM[:SS[.ffffff]]][Z|±HH:MM[:SS]]`.
fn parse_iso_timestamp(text: &str) -> Result<(TimeKind, i128), ()> {
    let bytes = text.as_bytes();
    if bytes.len() < 10 {
        return Err(());
    }
    let year = parse_fixed_digits(bytes, 0, 4)?;
    if bytes[4] != b'-' {
        return Err(());
    }
    let month = parse_fixed_digits(bytes, 5, 2)?;
    if bytes[7] != b'-' {
        return Err(());
    }
    let day = parse_fixed_digits(bytes, 8, 2)?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return Err(());
    }

    let mut index = 10usize;
    let mut hour = 0i64;
    let mut minute = 0i64;
    let mut second = 0i64;
    let mut micros = 0i64;
    if index < bytes.len() {
        if !matches!(bytes[index], b'T' | b't' | b' ') {
            return Err(());
        }
        index += 1;
        hour = parse_fixed_digits(bytes, index, 2)?;
        index += 2;
        if index >= bytes.len() || bytes[index] != b':' {
            return Err(());
        }
        index += 1;
        minute = parse_fixed_digits(bytes, index, 2)?;
        index += 2;
        if index < bytes.len() && bytes[index] == b':' {
            index += 1;
            second = parse_fixed_digits(bytes, index, 2)?;
            index += 2;
            if index < bytes.len() && (bytes[index] == b'.' || bytes[index] == b',') {
                index += 1;
                let start = index;
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
                if index == start {
                    return Err(());
                }
                let digits = &bytes[start..index];
                let mut scale = 100_000i64;
                for &digit in digits.iter().take(6) {
                    micros += (digit - b'0') as i64 * scale;
                    scale /= 10;
                }
            }
        }
        if hour > 23 || minute > 59 || second > 59 {
            return Err(());
        }
    }

    let offset_seconds: Option<i64> = if index == bytes.len() {
        None
    } else {
        match bytes[index] {
            b'Z' | b'z' => {
                index += 1;
                Some(0)
            }
            sign @ (b'+' | b'-') => {
                index += 1;
                let offset_hours = parse_fixed_digits(bytes, index, 2)?;
                index += 2;
                let mut offset_minutes = 0i64;
                let mut offset_secs = 0i64;
                if index < bytes.len() {
                    if bytes[index] == b':' {
                        index += 1;
                        offset_minutes = parse_fixed_digits(bytes, index, 2)?;
                        index += 2;
                        if index < bytes.len() && bytes[index] == b':' {
                            index += 1;
                            offset_secs = parse_fixed_digits(bytes, index, 2)?;
                            index += 2;
                        }
                    } else {
                        return Err(());
                    }
                }
                if offset_hours > 23 || offset_minutes > 59 || offset_secs > 59 {
                    return Err(());
                }
                let magnitude = offset_hours * 3600 + offset_minutes * 60 + offset_secs;
                Some(if sign == b'-' { -magnitude } else { magnitude })
            }
            _ => return Err(()),
        }
    };
    if index != bytes.len() {
        return Err(());
    }

    let days = days_from_civil(year, month, day) as i128;
    let naive_micros = days * MICROS_PER_DAY
        + ((hour * 3600 + minute * 60 + second) as i128) * 1_000_000
        + micros as i128;
    match offset_seconds {
        None => Ok((TimeKind::Naive, naive_micros)),
        Some(offset) => {
            let micros_utc = naive_micros - offset as i128 * 1_000_000;
            // Python raises OverflowError when astimezone(UTC) leaves year 1..9999;
            // the script counts that as an invalid date.
            let min_utc = days_from_civil(1, 1, 1) as i128 * MICROS_PER_DAY;
            let max_utc =
                days_from_civil(9999, 12, 31) as i128 * MICROS_PER_DAY + MICROS_PER_DAY - 1;
            if !(min_utc..=max_utc).contains(&micros_utc) {
                return Err(());
            }
            Ok((TimeKind::Utc, micros_utc))
        }
    }
}

fn format_timestamp(micros: i128, utc: bool) -> String {
    let days = micros.div_euclid(MICROS_PER_DAY) as i64;
    let remainder = micros.rem_euclid(MICROS_PER_DAY);
    let (year, month, day) = civil_from_days(days);
    let total_seconds = remainder / 1_000_000;
    let micro = remainder % 1_000_000;
    let hour = total_seconds / 3600;
    let minute = (total_seconds / 60) % 60;
    let second = total_seconds % 60;
    let mut text = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}");
    if micro > 0 {
        text.push_str(&format!(".{micro:06}"));
    }
    if utc {
        text.push_str("+00:00");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let mut file = File::create(path).unwrap();
        file.write_all(bytes).unwrap();
    }

    fn request(left: &str) -> ProbeRequest {
        ProbeRequest {
            left: left.to_string(),
            left_key: vec!["id".to_string()],
            missing: Vec::new(),
            column_missing: Vec::new(),
            right_column_missing: Vec::new(),
            max_bytes: crate::DEFAULT_MAX_BYTES,
            ..ProbeRequest::default()
        }
    }

    #[test]
    fn probe_matches_python_fixture_counts() {
        let dir = tempfile::tempdir().unwrap();
        write_file(&dir.path().join("left.csv"), b"id,value\na,1\na,2\n");
        write_file(&dir.path().join("right.csv"), b"id,label\na,x\na,y\nb,z\n");
        let mut req = request("left.csv");
        req.right = Some("right.csv".to_string());
        let envelope = probe_with_receipt(dir.path(), &req).unwrap();
        let result = &envelope["result"];
        assert_eq!(envelope["tool"], "table-probe");
        assert_eq!(result["left"]["rows"], 2);
        assert_eq!(result["left"]["key"]["repeated_keys"], 1);
        assert_eq!(result["left"]["key"]["distinct_complete_keys"], 1);
        assert_eq!(
            result["left"]["key"]["excess_rows_over_one_per_present_key"],
            1
        );
        assert_eq!(result["right"]["rows"], 3);
        let join = &result["join"];
        assert_eq!(join["inner_join_rows"], 4);
        assert_eq!(join["unmatched_right_rows"], 1);
        assert_eq!(join["distinct_many_to_many_keys"], 1);
        assert_eq!(join["matched_left_rows"], 2);
        assert_eq!(join["unmatched_left_rows"], 0);
        assert_eq!(join["left_join_rows"], 4);
        assert_eq!(join["inner_rows_per_left_row"], 2.0);
        assert_eq!(join["extra_matches_over_matched_left_rows"], 2);
        assert!(crate::receipt::is_sha256_hex(
            envelope["receipt"]["input_sha256"].as_str().unwrap()
        ));
    }

    #[test]
    fn probe_handles_bom_missing_markers_and_tsv() {
        let dir = tempfile::tempdir().unwrap();
        // UTF-8 BOM + empty field + NA marker + column-specific marker.
        write_file(
            &dir.path().join("data.csv"),
            b"\xEF\xBB\xBFid,score,note\na,1,ok\n,NA,-\na,2,NA\nNA,3,-\nb,4,ok\n",
        );
        let mut req = request("data.csv");
        req.left_key = vec!["id".to_string(), "note".to_string()];
        req.missing = vec!["NA".to_string(), "-".to_string()];
        req.column_missing = vec!["score=3".to_string()];
        let envelope = probe_with_receipt(dir.path(), &req).unwrap();
        let left = &envelope["result"]["left"];
        assert_eq!(left["rows"], 5);
        assert_eq!(left["key"]["incomplete_rows"], 3);
        assert_eq!(left["key"]["distinct_complete_keys"], 2);
        assert_eq!(left["key"]["repeated_keys"], 0);
        assert_eq!(left["missing_by_column_and_marker"]["id"][""], 1);
        assert_eq!(left["missing_by_column_and_marker"]["id"]["NA"], 1);
        assert_eq!(left["missing_by_column_and_marker"]["note"]["NA"], 1);
        assert_eq!(left["missing_by_column_and_marker"]["note"]["-"], 2);
        assert_eq!(left["missing_by_column_and_marker"]["score"]["3"], 1);
        assert!(left["missing_by_column_and_marker"]["score"]
            .get("")
            .is_none());

        // TSV is inferred from the extension; explicit delimiter overrides.
        write_file(&dir.path().join("table.tsv"), b"id\tvalue\na\t1\na\t2\n");
        let tsv = probe_with_receipt(dir.path(), &request("table.tsv")).unwrap();
        assert_eq!(tsv["result"]["left"]["rows"], 2);
        assert_eq!(tsv["result"]["left"]["key"]["repeated_keys"], 1);

        // Invalid column marker assignments and unknown columns are rejected.
        let mut bad_marker = request("data.csv");
        bad_marker.column_missing = vec!["nope=1".to_string()];
        assert!(probe_with_receipt(dir.path(), &bad_marker).is_err());
        let mut unknown = request("data.csv");
        unknown.left_key = vec!["missing_column".to_string()];
        assert!(probe_with_receipt(dir.path(), &unknown).is_err());
    }

    #[test]
    fn probe_time_ranges_match_python_semantics() {
        let dir = tempfile::tempdir().unwrap();
        write_file(
            &dir.path().join("times.csv"),
            b"id,when\n1,2024-01-02T03:04:05\n2,2024-01-01T10:00:00\n3,2024-03-01T00:30:00+08:00\n4,2024-02-29T23:59:59.5Z\n5,not-a-date\n6,\n7,2024-01-02\n",
        );
        let mut req = request("times.csv");
        req.time = Some("when".to_string());
        let envelope = probe_with_receipt(dir.path(), &req).unwrap();
        let time = &envelope["result"]["left"]["time"];
        assert_eq!(time["column"], "when");
        assert_eq!(time["invalid_nonmissing"], 1);
        assert_eq!(
            time["iso_ranges"]["naive"],
            json!(["2024-01-01T10:00:00", "2024-01-02T03:04:05"])
        );
        // 2024-03-01T00:30:00+08:00 is 2024-02-29T16:30:00Z.
        assert_eq!(
            time["iso_ranges"]["utc"],
            json!([
                "2024-02-29T16:30:00+00:00",
                "2024-02-29T23:59:59.500000+00:00"
            ])
        );
        // Date-only values parse as naive midnight; empty cells are missing.
        assert_eq!(
            probe_with_receipt(dir.path(), &req).unwrap()["result"]["left"]["rows"],
            7
        );
    }

    #[test]
    fn probe_sandbox_blocks_traversal_absolute_and_non_files() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("root");
        write_file(&outer.path().join("outside.csv"), b"id\na\n");
        write_file(&root.join("sub/left.csv"), b"id\na\na\n");
        fs::create_dir_all(root.join("folder.csv")).unwrap();

        // Relative path that stays inside the root succeeds.
        let ok = probe_with_receipt(&root, &request("sub/left.csv")).unwrap();
        assert_eq!(ok["result"]["left"]["rows"], 2);

        // `..` traversal to an existing file outside the root is a sandbox violation.
        let traversal = probe_with_receipt(&root, &request("../outside.csv")).unwrap_err();
        assert_eq!(traversal.code, "sandbox_violation");

        // Absolute path outside the root is rejected even if it exists.
        let absolute_target = outer.path().join("outside.csv");
        let absolute =
            probe_with_receipt(&root, &request(&absolute_target.to_string_lossy())).unwrap_err();
        assert_eq!(absolute.code, "sandbox_violation");

        // A directory named like a CSV is not a regular file.
        let directory = probe_with_receipt(&root, &request("folder.csv")).unwrap_err();
        assert_eq!(directory.code, "invalid_input");

        // Missing files are reported as not found.
        let missing = probe_with_receipt(&root, &request("sub/nope.csv")).unwrap_err();
        assert_eq!(missing.code, "not_found");

        // Byte cap is enforced before reading.
        let mut capped = request("sub/left.csv");
        capped.max_bytes = 4;
        let limited = probe_with_receipt(&root, &capped).unwrap_err();
        assert_eq!(limited.code, "limit_exceeded");
    }

    #[cfg(unix)]
    #[test]
    fn probe_sandbox_blocks_symlink_escape_on_unix() {
        use std::os::unix::fs::symlink;
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("root");
        fs::create_dir_all(&root).unwrap();
        write_file(&outer.path().join("secret.csv"), b"id\na\n");
        symlink(outer.path().join("secret.csv"), root.join("link.csv")).unwrap();
        let error = probe_with_receipt(&root, &request("link.csv")).unwrap_err();
        assert_eq!(error.code, "sandbox_violation");

        // A symlink that stays inside the root resolves normally.
        write_file(&root.join("real.csv"), b"id\na\nb\n");
        symlink(root.join("real.csv"), root.join("alias.csv")).unwrap();
        let ok = probe_with_receipt(&root, &request("alias.csv")).unwrap();
        assert_eq!(ok["result"]["left"]["rows"], 2);
    }

    #[test]
    fn probe_receipt_is_content_addressed_and_path_independent() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        write_file(&first.path().join("left.csv"), b"id,value\na,1\na,2\n");
        write_file(&first.path().join("right.csv"), b"id,label\na,x\nb,y\n");
        write_file(
            &second.path().join("nested/deep/renamed_left.csv"),
            b"id,value\na,1\na,2\n",
        );
        write_file(
            &second.path().join("other_right.csv"),
            b"id,label\na,x\nb,y\n",
        );

        let mut req_one = request("left.csv");
        req_one.right = Some("right.csv".to_string());
        let mut req_two = request("nested/deep/renamed_left.csv");
        req_two.right = Some("other_right.csv".to_string());
        let one = probe_with_receipt(first.path(), &req_one).unwrap();
        let two = probe_with_receipt(second.path(), &req_two).unwrap();
        assert_eq!(one["receipt"], two["receipt"]);
        assert_eq!(one["result"], two["result"]);
        // Local paths never appear in the envelope.
        let serialized = one.to_string();
        assert!(!serialized.contains("left.csv"));
        assert!(!serialized.contains(&first.path().to_string_lossy().to_string()));

        // Changing one byte changes the input digest.
        write_file(
            &second.path().join("nested/deep/renamed_left.csv"),
            b"id,value\na,1\na,3\n",
        );
        let changed = probe_with_receipt(second.path(), &req_two).unwrap();
        assert_ne!(
            changed["receipt"]["input_sha256"],
            one["receipt"]["input_sha256"]
        );
        assert_eq!(
            changed["receipt"]["result_sha256"],
            one["receipt"]["result_sha256"]
        );
    }

    #[test]
    fn probe_validates_join_shape() {
        let dir = tempfile::tempdir().unwrap();
        write_file(&dir.path().join("left.csv"), b"id\na\n");
        let mut orphan_key = request("left.csv");
        orphan_key.right_key = Some(vec!["id".to_string()]);
        assert!(probe_with_receipt(dir.path(), &orphan_key).is_err());

        let mut missing_keys = request("left.csv");
        missing_keys.left_key = Vec::new();
        missing_keys.right = Some("left.csv".to_string());
        assert!(probe_with_receipt(dir.path(), &missing_keys).is_err());

        let mut join = request("left.csv");
        join.right = Some("left.csv".to_string());
        join.right_key = Some(vec!["id".to_string()]);
        let envelope = probe_with_receipt(dir.path(), &join).unwrap();
        assert_eq!(envelope["result"]["join"]["inner_join_rows"], 1);
    }
}
