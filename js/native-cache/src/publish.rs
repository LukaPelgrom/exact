//! Publish signed products under the output lock (LLP 1172.008.002 D5).
use std::{
    fs,
    path::{Path, PathBuf},
};

#[cfg(target_os = "macos")]
fn exchange(a: &Path, b: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let a = CString::new(a.as_os_str().as_bytes())?;
    let b = CString::new(b.as_os_str().as_bytes())?;
    // SAFETY: Both paths are owned, NUL-terminated strings valid through this call.
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(target_os = "macos"))]
fn exchange(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("bundle exchange requires macOS"))
}

fn install(from: &Path, to: &Path, existed: bool) -> std::io::Result<()> {
    if existed {
        exchange(from, to)
    } else {
        fs::rename(from, to)
    }
}

/// Each pair names a staged artifact and its destination directory. Move any obsolete
/// artifact into the stage last so a failed removal rolls back the new products too.
pub fn publish(
    stage: tempfile::TempDir,
    artifacts: &[(&Path, &Path)],
    obsolete: Option<&Path>,
    check_existing: impl Fn(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let mut paths: Vec<(PathBuf, PathBuf, bool)> = vec![];
    for &(from, dest) in artifacts {
        if from.parent() != Some(stage.path()) {
            return Err("artifact is outside its staging directory".into());
        }
        let to = dest.join(from.file_name().ok_or("missing artifact name")?);
        let kind = from
            .symlink_metadata()
            .map_err(|e| e.to_string())?
            .file_type();
        let existed = match to.symlink_metadata() {
            Ok(m) if m.file_type() == kind && !kind.is_symlink() => true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            _ => {
                return Err(format!(
                    "cannot replace {} with this artifact",
                    to.display()
                ))
            }
        };
        if existed {
            check_existing(&to)?;
        }
        paths.push((from.to_path_buf(), to, existed));
    }
    if let Some(old) = obsolete {
        let retired = stage
            .path()
            .join(old.file_name().ok_or("missing artifact name")?);
        if !artifacts.iter().any(|(_, dir)| Some(*dir) == old.parent())
            || !old.symlink_metadata().map_err(|e| e.to_string())?.is_file()
            || retired.try_exists().map_err(|e| e.to_string())?
        {
            return Err(format!("cannot retire {}", old.display()));
        }
        paths.push((old.to_owned(), retired, false));
    }
    for (index, (from, to, existed)) in paths.iter().enumerate() {
        if let Err(e) = install(from, to, *existed) {
            let mut message = format!("publish {}: {e}", to.display());
            let mut failed = false;
            for (old, new, swapped) in paths[..index].iter().rev() {
                if let Err(err) = install(new, old, *swapped) {
                    message.push_str(&format!(". Restore {}: {err}", new.display()));
                    failed = true;
                }
            }
            if failed {
                message.push_str(&format!(". Recover backups in {}", stage.keep().display()));
            }
            return Err(message);
        }
    }
    Ok(())
}
