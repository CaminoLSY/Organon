//! Deterministic store-mode (uncompressed) ZIP writer in pure safe Rust.
//!
//! Output is byte-for-byte reproducible: entries are sorted by UTF-8 name,
//! timestamps are fixed to 1980-01-01 00:00:00 (DOS date `33`, time `0`),
//! names carry the UTF-8 flag, Unix file permissions are `0100644` and no
//! extra fields or data descriptors are emitted. The writer and the small
//! verification reader below are implemented from the PKWARE APPNOTE layout
//! without external crates.

use crate::hub_types::atomic_write_bytes;
use crate::receipt::sha256_hex;
use crate::ToolError;
use std::path::Path;

pub const LOCAL_FILE_HEADER_SIGNATURE: u32 = 0x0403_4b50;
pub const CENTRAL_DIRECTORY_SIGNATURE: u32 = 0x0201_4b50;
pub const END_OF_CENTRAL_DIRECTORY_SIGNATURE: u32 = 0x0605_4b50;
pub const VERSION_NEEDED: u16 = 20;
/// High byte `3` marks Unix as the creator system so external attributes are
/// interpreted as Unix mode bits.
pub const VERSION_MADE_BY_UNIX: u16 = (3 << 8) | 20;
pub const UTF8_FLAG: u16 = 0x0800;
pub const METHOD_STORE: u16 = 0;
pub const DOS_TIME_MIDNIGHT: u16 = 0;
/// DOS date bitfield for 1980-01-01: day `1`, month `1`, year offset `0`.
pub const DOS_DATE_1980_01_01: u16 = 33;
/// Unix regular file mode `0100644` shifted into the high word.
pub const EXTERNAL_ATTRIBUTES_UNIX_FILE: u32 = 0o100644 << 16;
pub const MAX_ENTRIES: usize = 65_535;
const LOCAL_HEADER_LEN: usize = 30;
const CENTRAL_HEADER_LEN: usize = 46;
const EOCD_LEN: usize = 22;

const CRC32_TABLE: [u32; 256] = build_crc32_table();

const fn build_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut index = 0usize;
    while index < 256 {
        let mut value = index as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 != 0 {
                0xEDB8_8320 ^ (value >> 1)
            } else {
                value >> 1
            };
            bit += 1;
        }
        table[index] = value;
        index += 1;
    }
    table
}

/// IEEE 802.3 CRC-32 (reflected polynomial `0xEDB88320`).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        let index = ((crc ^ u32::from(byte)) & 0xFF) as usize;
        crc = CRC32_TABLE[index] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn validate_entry_name(name: &str) -> Result<(), ToolError> {
    if name.is_empty() {
        return Err(ToolError::invalid("zip entry name must not be empty"));
    }
    if name.len() > usize::from(u16::MAX) {
        return Err(ToolError::invalid("zip entry name is too long"));
    }
    if name.starts_with('/')
        || name.ends_with('/')
        || name.contains('\\')
        || name.contains(':')
        || name.contains('\0')
    {
        return Err(ToolError::invalid(
            "zip entry name must be a relative POSIX file path",
        ));
    }
    for segment in name.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(ToolError::invalid(
                "zip entry name contains an empty or traversal segment",
            ));
        }
    }
    Ok(())
}

/// Build a deterministic store-mode ZIP archive from `(name, bytes)` pairs.
pub fn build_zip(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, ToolError> {
    if entries.len() > MAX_ENTRIES {
        return Err(ToolError::invalid(format!(
            "zip archive supports at most {MAX_ENTRIES} entries"
        )));
    }
    let mut sorted: Vec<&(String, Vec<u8>)> = entries.iter().collect();
    sorted.sort_by(|left, right| left.0.as_bytes().cmp(right.0.as_bytes()));

    let mut total: u64 = EOCD_LEN as u64;
    for (index, (name, data)) in sorted.iter().enumerate() {
        validate_entry_name(name)?;
        if data.len() > u32::MAX as usize {
            return Err(ToolError::invalid(
                "zip entry exceeds the 4 GiB store-mode limit",
            ));
        }
        if index > 0 && sorted[index - 1].0 == *name {
            return Err(ToolError::invalid(format!(
                "duplicate zip entry name: {name}"
            )));
        }
        total = total
            .saturating_add((LOCAL_HEADER_LEN + name.len()) as u64)
            .saturating_add(data.len() as u64)
            .saturating_add((CENTRAL_HEADER_LEN + name.len()) as u64);
    }
    if total > u64::from(u32::MAX) {
        return Err(ToolError::invalid(
            "zip archive exceeds the 4 GiB store-mode limit",
        ));
    }

    let mut out: Vec<u8> = Vec::with_capacity(total as usize);
    let mut offsets: Vec<u32> = Vec::with_capacity(sorted.len());
    let mut checksums: Vec<u32> = Vec::with_capacity(sorted.len());
    for (name, data) in &sorted {
        let offset = out.len() as u32;
        let checksum = crc32(data);
        offsets.push(offset);
        checksums.push(checksum);
        let size = data.len() as u32;
        // Local file header.
        push_u32(&mut out, LOCAL_FILE_HEADER_SIGNATURE);
        push_u16(&mut out, VERSION_NEEDED);
        push_u16(&mut out, UTF8_FLAG);
        push_u16(&mut out, METHOD_STORE);
        push_u16(&mut out, DOS_TIME_MIDNIGHT);
        push_u16(&mut out, DOS_DATE_1980_01_01);
        push_u32(&mut out, checksum);
        push_u32(&mut out, size);
        push_u32(&mut out, size);
        push_u16(&mut out, name.len() as u16);
        push_u16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
    }

    let central_offset = out.len() as u32;
    for (index, (name, data)) in sorted.iter().enumerate() {
        let size = data.len() as u32;
        push_u32(&mut out, CENTRAL_DIRECTORY_SIGNATURE);
        push_u16(&mut out, VERSION_MADE_BY_UNIX);
        push_u16(&mut out, VERSION_NEEDED);
        push_u16(&mut out, UTF8_FLAG);
        push_u16(&mut out, METHOD_STORE);
        push_u16(&mut out, DOS_TIME_MIDNIGHT);
        push_u16(&mut out, DOS_DATE_1980_01_01);
        push_u32(&mut out, checksums[index]);
        push_u32(&mut out, size);
        push_u32(&mut out, size);
        push_u16(&mut out, name.len() as u16);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);
        push_u32(&mut out, EXTERNAL_ATTRIBUTES_UNIX_FILE);
        push_u32(&mut out, offsets[index]);
        out.extend_from_slice(name.as_bytes());
    }
    let central_size = out.len() as u32 - central_offset;

    push_u32(&mut out, END_OF_CENTRAL_DIRECTORY_SIGNATURE);
    push_u16(&mut out, 0);
    push_u16(&mut out, 0);
    push_u16(&mut out, sorted.len() as u16);
    push_u16(&mut out, sorted.len() as u16);
    push_u32(&mut out, central_size);
    push_u32(&mut out, central_offset);
    push_u16(&mut out, 0);
    Ok(out)
}

/// Summary of one written archive: total byte length and lowercase SHA-256.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipArtifact {
    pub size_bytes: usize,
    pub sha256: String,
}

/// Build a deterministic ZIP and publish it atomically at `dest`.
pub fn write_zip_file(
    dest: &Path,
    entries: &[(String, Vec<u8>)],
) -> Result<ZipArtifact, ToolError> {
    let bytes = build_zip(entries)?;
    let sha256 = sha256_hex(&bytes);
    atomic_write_bytes(dest, &bytes)?;
    Ok(ZipArtifact {
        size_bytes: bytes.len(),
        sha256,
    })
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, ToolError> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| ToolError::invalid("malformed zip archive: truncated field"))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, ToolError> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| ToolError::invalid("malformed zip archive: truncated field"))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Read back a store-mode ZIP archive (used by tests and verification tools).
pub fn read_zip_entries(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, ToolError> {
    if bytes.len() < EOCD_LEN {
        return Err(ToolError::invalid("malformed zip archive: too short"));
    }
    let mut eocd_offset = None;
    let search_start = bytes.len() - EOCD_LEN.min(bytes.len());
    let search_floor = bytes.len().saturating_sub(EOCD_LEN + usize::from(u16::MAX));
    for offset in (search_floor..=search_start).rev() {
        if read_u32(bytes, offset)? == END_OF_CENTRAL_DIRECTORY_SIGNATURE {
            eocd_offset = Some(offset);
            break;
        }
    }
    let eocd_offset = eocd_offset.ok_or_else(|| {
        ToolError::invalid("malformed zip archive: end of central directory not found")
    })?;
    let entry_count = usize::from(read_u16(bytes, eocd_offset + 10)?);
    let central_offset = read_u32(bytes, eocd_offset + 16)? as usize;
    let mut cursor = central_offset;
    let mut entries = Vec::with_capacity(entry_count);
    for _ in 0..entry_count {
        if read_u32(bytes, cursor)? != CENTRAL_DIRECTORY_SIGNATURE {
            return Err(ToolError::invalid(
                "malformed zip archive: bad central directory signature",
            ));
        }
        let method = read_u16(bytes, cursor + 10)?;
        let checksum = read_u32(bytes, cursor + 16)?;
        let compressed_size = read_u32(bytes, cursor + 20)? as usize;
        let uncompressed_size = read_u32(bytes, cursor + 24)? as usize;
        let name_len = usize::from(read_u16(bytes, cursor + 28)?);
        let extra_len = usize::from(read_u16(bytes, cursor + 30)?);
        let comment_len = usize::from(read_u16(bytes, cursor + 32)?);
        let local_offset = read_u32(bytes, cursor + 42)? as usize;
        let name_bytes = bytes
            .get(cursor + CENTRAL_HEADER_LEN..cursor + CENTRAL_HEADER_LEN + name_len)
            .ok_or_else(|| ToolError::invalid("malformed zip archive: truncated entry name"))?;
        let name = String::from_utf8(name_bytes.to_vec())
            .map_err(|_| ToolError::invalid("malformed zip archive: entry name is not UTF-8"))?;
        cursor += CENTRAL_HEADER_LEN + name_len + extra_len + comment_len;
        if method != METHOD_STORE || compressed_size != uncompressed_size {
            return Err(ToolError::invalid(
                "malformed zip archive: only store-mode entries are supported",
            ));
        }
        if read_u32(bytes, local_offset)? != LOCAL_FILE_HEADER_SIGNATURE {
            return Err(ToolError::invalid(
                "malformed zip archive: bad local file header signature",
            ));
        }
        let local_name_len = usize::from(read_u16(bytes, local_offset + 26)?);
        let local_extra_len = usize::from(read_u16(bytes, local_offset + 28)?);
        let data_start = local_offset + LOCAL_HEADER_LEN + local_name_len + local_extra_len;
        let data = bytes
            .get(data_start..data_start + uncompressed_size)
            .ok_or_else(|| ToolError::invalid("malformed zip archive: truncated entry data"))?
            .to_vec();
        if crc32(&data) != checksum {
            return Err(ToolError::invalid("malformed zip archive: CRC-32 mismatch"));
        }
        entries.push((name, data));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_standard_check_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"hello"), 0x3610_A686);
    }

    #[test]
    fn archive_layout_is_deterministic_and_round_trips() {
        let entries = vec![
            ("b/second.txt".to_string(), b"two".to_vec()),
            ("a/first-\u{00e9}.md".to_string(), b"one".to_vec()),
        ];
        let first = build_zip(&entries).unwrap();
        let reordered = vec![entries[1].clone(), entries[0].clone()];
        let second = build_zip(&reordered).unwrap();
        assert_eq!(first, second);
        assert_eq!(&first[0..4], &LOCAL_FILE_HEADER_SIGNATURE.to_le_bytes());
        assert_eq!(read_u16(&first, 12).unwrap(), DOS_DATE_1980_01_01);
        assert_eq!(read_u16(&first, 6).unwrap(), UTF8_FLAG);
        let eocd = first.len() - EOCD_LEN;
        assert_eq!(
            read_u32(&first, eocd).unwrap(),
            END_OF_CENTRAL_DIRECTORY_SIGNATURE
        );
        let parsed = read_zip_entries(&first).unwrap();
        assert_eq!(parsed[0].0, "a/first-\u{00e9}.md");
        assert_eq!(parsed[1].0, "b/second.txt");
        assert_eq!(parsed[0].1, b"one");
        assert_eq!(parsed[1].1, b"two");
    }

    #[test]
    fn rejects_duplicates_traversal_and_oversized_entry_counts() {
        let duplicate = vec![
            ("a.txt".to_string(), b"1".to_vec()),
            ("a.txt".to_string(), b"2".to_vec()),
        ];
        assert_eq!(build_zip(&duplicate).unwrap_err().code, "invalid_input");
        for bad in ["../escape.txt", "/abs.txt", "a//b.txt", "a\\b.txt", ""] {
            let entries = vec![(bad.to_string(), Vec::new())];
            assert_eq!(
                build_zip(&entries).unwrap_err().code,
                "invalid_input",
                "{bad}"
            );
        }
        let too_many: Vec<(String, Vec<u8>)> = (0..=MAX_ENTRIES)
            .map(|index| (format!("f{index:05}.txt"), Vec::new()))
            .collect();
        assert_eq!(build_zip(&too_many).unwrap_err().code, "invalid_input");
    }
}
