//! Atomic file output for the CLI `--out <path>` option.
//!
//! The envelope is written to a sibling temporary file, flushed and
//! `sync_all`-ed, then published without ever truncating an existing file:
//!
//! * without `--force`, publication uses an atomic no-clobber hard link from
//!   the sibling temp file (`AlreadyExists` becomes a clean error);
//! * with `--force`, the temp file is renamed over the destination. On
//!   Windows `rename` cannot replace an existing file, so an explicit remove
//!   precedes the rename there (a brief non-atomic window that is documented
//!   in `docs/CLI.md`).
//!
//! The temp file is removed on every failure path.

use crate::ToolError;
use std::fs;
use std::io::Write;
use std::path::Path;

const OUTPUT_EXISTS: &str = "output file already exists; pass --force to overwrite";

/// Atomically write `bytes` to `path`. Refuses to overwrite unless `force`.
pub fn write_output_atomic(path: &Path, bytes: &[u8], force: bool) -> Result<(), ToolError> {
    let Some(file_name) = path.file_name() else {
        return Err(ToolError::invalid("output path must name a file"));
    };
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    if path.exists() && !force {
        return Err(ToolError::new("output_exists", OUTPUT_EXISTS));
    }
    let temp_path = parent.join(format!(
        ".{}.{}.tmp",
        file_name.to_string_lossy(),
        std::process::id()
    ));
    // Remove a stale sibling temp file left by a crashed process with the same pid.
    let _ = fs::remove_file(&temp_path);

    let result = (|| -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        file.write_all(bytes)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        if force {
            #[cfg(windows)]
            if path.exists() {
                fs::remove_file(path)?;
            }
            fs::rename(&temp_path, path)?;
        } else {
            // Atomic no-clobber publication: hard_link fails if `path` exists.
            fs::hard_link(&temp_path, path)?;
            fs::remove_file(&temp_path)?;
        }
        Ok(())
    })();

    if let Err(error) = result {
        let _ = fs::remove_file(&temp_path);
        return Err(match error.kind() {
            std::io::ErrorKind::AlreadyExists => ToolError::new("output_exists", OUTPUT_EXISTS),
            _ => ToolError::io(format!("unable to write output: {error}")),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn writes_new_file_and_refuses_accidental_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("result.json");
        write_output_atomic(&target, b"{\"first\":true}\n", false).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "{\"first\":true}\n");
        // No temporary sibling files remain.
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");

        // Without --force an existing destination is refused and left untouched.
        let refused = write_output_atomic(&target, b"{\"second\":true}\n", false).unwrap_err();
        assert_eq!(refused.code, "output_exists");
        assert_eq!(fs::read_to_string(&target).unwrap(), "{\"first\":true}\n");

        // With --force the destination is replaced atomically.
        write_output_atomic(&target, b"{\"second\":true}\n", true).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "{\"second\":true}\n");
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");
    }

    #[test]
    fn missing_parent_directory_is_a_clean_error() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("missing").join("out.json");
        let error = write_output_atomic(&target, b"data", false).unwrap_err();
        assert_eq!(error.code, "io_error");
        assert!(write_output_atomic(Path::new(""), b"data", false).is_err());
    }
}
