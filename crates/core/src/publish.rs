use crate::error::{CoreError, Result};
use crate::job::OutputDestination;
use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Minimum free space required in the destination volume before starting an encode (8 MiB).
pub const MIN_FREE_SPACE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_STEM_BYTES: usize = 200;

/// Truncate a UTF-8 filename stem cleanly on char boundaries so final names stay <= 255 bytes.
pub fn limited_stem(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if out.len() + ch.len_utf8() > MAX_STEM_BYTES {
            break;
        }
        out.push(ch);
    }
    if out.is_empty() {
        "output".to_string()
    } else {
        out
    }
}

/// Check available free disk space on the destination directory's filesystem (Unix `statvfs`).
pub fn check_free_space(dir: &Path, min_bytes: u64) -> Result<()> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let c_path = CString::new(dir.as_os_str().as_bytes())
            .map_err(|_| CoreError::InvalidConfig("output path contains NUL byte".into()))?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
        if rc == 0 {
            let avail = (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64);
            if avail > 0 && avail < min_bytes {
                return Err(CoreError::DiskFull(format!(
                    "{} available, need at least {} bytes",
                    avail, min_bytes
                )));
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (dir, min_bytes);
    }
    Ok(())
}

/// Atomic cross-filesystem output publisher.
///
/// Works on APFS, HFS+, ExFAT, FAT32, SMB, and NFS without relying on hard links:
/// 1. Atomically claims the final non-overwriting path with `O_CREAT | O_EXCL` (`create_new(true)`).
/// 2. Directs the encoder to write into a sibling temp file `.tp-tmp-<uuid>.<ext>`.
/// 3. On `commit()`, verifies non-empty output and atomically `rename()`s temp over the claimed slot.
/// 4. On drop without commit (error/cancel/panic), unlinks both temp and placeholder cleanly.
pub struct OutputReservation {
    final_path: PathBuf,
    temp_path: PathBuf,
    reserved_created: bool,
    committed: bool,
}

impl OutputReservation {
    pub fn reserve(
        input: &Path,
        extension: &str,
        dest: &OutputDestination,
        overwrite: bool,
        suffix_hint: Option<&str>,
    ) -> Result<Self> {
        let dir = match dest {
            OutputDestination::SameAsSource => input
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from(".")),
            OutputDestination::Directory(d) => d.clone(),
        };
        std::fs::create_dir_all(&dir)?;
        check_free_space(&dir, MIN_FREE_SPACE_BYTES)?;

        let stem = limited_stem(
            input
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("output"),
        );
        let ext = extension.trim_start_matches('.');
        let ext_part = if ext.is_empty() {
            String::new()
        } else {
            format!(".{ext}")
        };
        let suffix_part = match suffix_hint {
            Some(s) if !s.is_empty() => format!("_{s}"),
            _ => String::new(),
        };

        let mut final_path: Option<PathBuf> = None;
        let mut reserved_created = false;

        for idx in 0..10_000u32 {
            let name = if idx == 0 {
                format!("{stem}{suffix_part}{ext_part}")
            } else {
                format!("{stem}{suffix_part}-{idx}{ext_part}")
            };
            let candidate = dir.join(name);
            // Never overwrite the exact source file in place.
            if candidate == input {
                continue;
            }
            if overwrite {
                final_path = Some(candidate);
                break;
            }
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(_) => {
                    final_path = Some(candidate);
                    reserved_created = true;
                    break;
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(CoreError::Io(e)),
            }
        }

        let final_path = final_path.ok_or_else(|| {
            CoreError::InvalidConfig("too many files with the same output name".into())
        })?;

        let temp_path = dir.join(format!(".tp-tmp-{}{}", uuid::Uuid::new_v4(), ext_part));
        Ok(Self {
            final_path,
            temp_path,
            reserved_created,
            committed: false,
        })
    }

    pub fn temp_path(&self) -> &Path {
        &self.temp_path
    }

    pub fn final_path(&self) -> &Path {
        &self.final_path
    }

    pub fn commit(mut self) -> Result<PathBuf> {
        let meta = std::fs::metadata(&self.temp_path).map_err(|_| {
            CoreError::EncodeFailed {
                code: None,
                detail: "conversion produced no output file".into(),
            }
        })?;
        if meta.len() == 0 {
            return Err(CoreError::EncodeFailed {
                code: None,
                detail: "conversion produced an empty output file".into(),
            });
        }
        std::fs::rename(&self.temp_path, &self.final_path)?;
        self.committed = true;
        Ok(self.final_path.clone())
    }
}

impl Drop for OutputReservation {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.temp_path);
            if self.reserved_created {
                let _ = std::fs::remove_file(&self.final_path);
            }
        }
    }
}

/// Remove stale `tp_*` or `.tp-tmp-*` temporary entries older than `max_age` in the system temp dir.
pub fn cleanup_stale_temp_files(max_age: Duration) -> usize {
    cleanup_stale_temp_files_in(&std::env::temp_dir(), max_age)
}

/// Remove stale `tp_*` or `.tp-tmp-*` temporary entries older than `max_age` in `dir`.
pub fn cleanup_stale_temp_files_in(dir: &Path, max_age: Duration) -> usize {
    let mut removed = 0;
    let now = SystemTime::now();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("tp_") && !name.starts_with(".tp-tmp-") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let Ok(age) = now.duration_since(modified) else {
            continue;
        };
        if age < max_age {
            continue;
        }
        let ok = if meta.is_dir() {
            std::fs::remove_dir_all(&path).is_ok()
        } else {
            std::fs::remove_file(&path).is_ok()
        };
        if ok {
            removed += 1;
        }
    }
    removed
}
