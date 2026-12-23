//! Publish prepared artifacts only after every requested signature and ticket passes.
use super::{prebuilt::digest, BuildError, SigningConflict::*};
use exact_apple_tool::reject_if;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn template_workspace(
    workspace: &Path,
    output: &Path,
) -> Result<(PathBuf, PathBuf, fs::File), String> {
    shared_root(workspace, output)
        .and_then(|root| locked_work(root.join("dynamic")).ok())
        .map_or_else(|| locked_work(output.to_owned()), Ok)
}

fn locked_work(root: PathBuf) -> Result<(PathBuf, PathBuf, fs::File), String> {
    let work = super::compiler_work_dir(&root)?;
    let lock = fs::File::options()
        .create(true)
        .append(true)
        .open(work.join(".mac-build.lock"))
        .map_err(|e| format!("open build lock in {}: {e}", work.display()))?;
    lock.lock().map_err(|e| e.to_string())?;
    Ok((root, work, lock))
}

fn shared_root(workspace: &Path, output: &Path) -> Option<PathBuf> {
    let dev = workspace.join("target/dev-macos");
    // The CLI can serve an app in a different checkout. Keep its bundle
    // there, but validate and lock the template beside the CLI's sources.
    let checkout_app = output.ends_with("host")
        && output.ancestors().any(|dir| {
            dir.ends_with("target/dev-macos/apps")
                && dir.ancestors().nth(3).is_some_and(|root| {
                    root.join("loop/tables/units.toml").is_file()
                        && root.join("cli/tables/operations.toml").is_file()
                })
        });
    let source_app = (output.ends_with(".exact/dev-macos") || checkout_app)
        && workspace.join("loop/tables/units.toml").is_file();
    (output.starts_with(dev.join("apps")) || source_app).then_some(dev)
}

pub(super) fn native_workspace(
    workspace: &Path,
    output: &Path,
    links: &str,
) -> Option<(PathBuf, PathBuf, fs::File)> {
    let work = super::compiler_work_dir(&shared_root(workspace, output)?.join("native")).ok()?;
    let slots = std::env::var("EXACT_MACOS_CORE_SLOTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&count| count > 0)
        .unwrap_or(4);
    super::reuse::core_slot(&work, links, slots).ok()
}

pub(super) fn directory_bytes(path: &Path) -> std::io::Result<u64> {
    fs::read_dir(path)?.try_fold(0, |total, entry| {
        let entry = entry?;
        let meta = entry.metadata()?;
        let bytes = if meta.is_dir() {
            directory_bytes(&entry.path())?
        } else {
            meta.len()
        };
        Ok(total + bytes)
    })
}

pub(super) fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if !src.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else {
            if target.exists() {
                // Unlink before copying so codesign vnodes never collide (`Exact2 Trap 33`).
                let _ = fs::remove_file(&target);
            }
            fs::copy(&path, &target)
                .map_err(|e| format!("copy {} -> {}: {e}", path.display(), target.display()))?;
        }
    }
    Ok(())
}

pub(super) fn signing_input(app: &Path) -> PathBuf {
    use super::{Digest, Sha256};
    let path = app.with_extension("entitlements.plist");
    let name = path.file_name().unwrap();
    if name.len() <= 255 {
        return path;
    }
    // Executable names cannot contain a dot, keeping the fallback distinct.
    let hash = Sha256::digest(name.as_encoded_bytes());
    app.with_file_name(format!("Exact.{hash:x}.entitlements.plist"))
}

pub(super) fn digest_path(plist: &Path) -> PathBuf {
    let work = plist.with_file_name("work");
    work.join(plist.file_name().unwrap()).with_extension("sha")
}

/// Return the old plist only when it is safe to retire and no replacement is planned.
pub(super) fn check_signing_input(
    prior: PathBuf,
    external: bool,
) -> Result<Option<PathBuf>, BuildError> {
    use std::io::ErrorKind::NotFound;
    let meta = prior.symlink_metadata();
    if !external && meta.is_err() {
        return Ok(None);
    }
    let saved = digest_path(&prior);
    let conflict = match (meta, saved.symlink_metadata()) {
        (_, Ok(m)) if !m.is_file() => BlockedDigest,
        (Err(e), _) if e.kind() == NotFound => return Ok(None),
        (Ok(p), Ok(m)) if p.is_file() && m.len() == 64 => {
            match (digest(&prior), fs::read_to_string(saved)) {
                (Ok(actual), Ok(hash)) if actual == hash => return Ok((!external).then_some(prior)),
                (Ok(_), Ok(_)) => Plist("the plist does not match its recorded digest"),
                _ => Plist("the plist or its digest record could not be read"),
            }
        }
        (Ok(p), Err(e)) if p.is_file() && e.kind() == NotFound => {
            Plist("its digest record is missing")
        }
        (Ok(p), _) if p.is_file() => Plist("its digest record is invalid or unreadable"),
        _ => Plist("it cannot verify a regular plist file"),
    };
    reject_if!(external => BuildError::EntitlementsConflict(prior, conflict));
    Ok(None)
}

pub(super) fn publish(
    stage: tempfile::TempDir,
    artifacts: &[(&Path, &Path)],
) -> Result<(), BuildError> {
    let mut artifacts = artifacts.to_vec();
    let mut obsolete = None;
    let (work, receipt);
    let app_bundle = |p: &Path| p.extension().is_some_and(|ext| ext == "app");
    if let Some(&(app, out)) = artifacts.iter().find(|(p, _)| app_bundle(p)) {
        let file = signing_input(app);
        let external = artifacts.iter().any(|(path, _)| *path == file);
        let prior = out.join(file.file_name().unwrap());
        obsolete = check_signing_input(prior, external)?;
        work = out.join("work");
        // Publish the digest with the plist. An empty receipt retires ownership.
        receipt = file.with_extension("sha");
        let hash = external.then(|| digest(&file)).transpose()?;
        if hash.is_some() || obsolete.is_some() {
            fs::write(&receipt, hash.unwrap_or_default()).map_err(|e| e.to_string())?;
            artifacts.push((&receipt, &work));
        }
    }
    exact_native_cache::publish(stage, &artifacts, obsolete.as_deref(), |to| {
        if to.ends_with(super::prebuilt::DIRECTORY) {
            for entry in fs::read_dir(to).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                reject_if!(!entry.file_type().map_err(|e| e.to_string())?.is_file()
                    || !matches!(entry.file_name().to_str(), Some("host.json" | "host.a")) =>
                    "preserving unrelated files in {}", to.display());
            }
        }
        Ok(())
    })
    .map_err(BuildError::Tool)
}

#[cfg(test)]
#[path = "publish_tests.rs"]
mod tests;
