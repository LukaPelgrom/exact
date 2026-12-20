//! The tracked and unignored files of a working tree, read for revision checks.
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub(crate) struct Input {
    bytes: std::sync::OnceLock<Result<Vec<u8>, String>>,
    root: std::rc::Rc<PathBuf>,
    oid: String,
    deadline: Option<Instant>,
    work: std::rc::Rc<crate::work::Work>,
    pub(crate) executable: bool,
    pub(crate) fingerprint: String,
    pub(crate) link: Option<(PathBuf, String)>,
}
impl Input {
    #[cfg(test)]
    pub(crate) fn fixture(name: &str, bytes: Result<Vec<u8>, String>) -> Self {
        Self {
            bytes: bytes.into(),
            root: std::rc::Rc::default(),
            oid: String::new(),
            deadline: None,
            work: std::rc::Rc::default(),
            executable: false,
            fingerprint: digest([name.as_bytes()]),
            link: None,
        }
    }

    pub(crate) fn oid(&self) -> &str {
        &self.oid
    }
    pub(crate) fn visit(&self) {
        #[cfg(debug_assertions)]
        self.work.add(|c| c.revision_check_file_visits += 1);
    }
    pub(crate) fn bytes(&self) -> Result<&[u8], String> {
        if self.bytes.get().is_none() {
            prefetch(std::iter::once(self))?;
        }
        self.bytes.get().ok_or("blob batch omitted an input")?.as_deref().map_err(Clone::clone)
    }
}
// Read immutable objects in one bounded process, never working bytes under an old id.
pub(crate) fn prefetch<'a>(inputs: impl IntoIterator<Item = &'a Input>) -> Result<(), String> {
    let (mut seen, mut pending) = (BTreeSet::new(), Vec::new());
    pending.extend(
        inputs.into_iter().filter(|i| i.bytes.get().is_none() && seen.insert(&i.fingerprint)),
    );
    let Some(first) = pending.first() else { return Ok(()) };
    let temporary = tempfile::tempdir().map_err(|e| e.to_string())?;
    let (names, output) = (temporary.path().join("names"), temporary.path().join("blobs"));
    let mut oids = String::with_capacity(pending.len() * 41);
    for input in &pending {
        oids.push_str(&input.oid);
        oids.push('\n');
    }
    fs::write(&names, oids).map_err(|e| e.to_string())?;
    first.work.add(|c| c.git_subprocesses += 1);
    first.work.capture(
        &first.root,
        &[
            "sh",
            "-c",
            "exec git cat-file --batch < \"$1\" > \"$2\"",
            "gate-blobs",
            names.to_str().ok_or("non UTF-8 temporary path")?,
            output.to_str().ok_or("non UTF-8 temporary path")?,
        ],
        &[],
        first.deadline,
    )?;
    let bytes = fs::read(output).map_err(|e| e.to_string())?;
    let mut rest = bytes.as_slice();
    for input in pending {
        let end = rest.iter().position(|b| *b == b'\n').ok_or("truncated blob header")?;
        let mut h =
            std::str::from_utf8(&rest[..end]).map_err(|e| e.to_string())?.split_whitespace();
        let (oid, kind, size) = (h.next(), h.next(), h.next());
        let len: usize =
            size.ok_or("missing blob length")?.parse().map_err(|_| "invalid blob length")?;
        if oid != Some(input.oid.as_str()) || kind != Some("blob") || rest.len() < end + 2 + len {
            return Err("invalid blob batch response".into());
        }
        let body = rest[end + 1..end + 1 + len].to_vec();
        input.bytes.set(Ok(body)).map_err(|_| "duplicate blob response")?;
        input.work.add(|c| c.file_content_reads += 1);
        rest = &rest[end + 2 + len..];
    }
    Ok(())
}
pub(crate) type Inputs = BTreeMap<String, Input>;
pub(crate) type LinkTargets = BTreeMap<String, Result<String, String>>;

pub(crate) fn resolve_link(root: &Path, name: &str) -> Result<String, String> {
    let resolved =
        root.join(name).canonicalize().map_err(|e| format!("{name}: resolve source link: {e}"))?;
    let relative =
        resolved.strip_prefix(root).map_err(|_| format!("{name}: link escapes the repository"))?;
    relative.to_str().map(str::to_string).ok_or_else(|| format!("{name}: link target is not UTF-8"))
}

pub(crate) fn inventory(root: &Path, deadline: Option<Instant>) -> Result<Inputs, String> {
    let tree = crate::gate::tree_id(root, deadline)?.0;
    inventory_with(root, &tree, deadline, std::rc::Rc::default())
}
pub(crate) fn inventory_with(
    root: &Path,
    tree: &str,
    deadline: Option<Instant>,
    work: std::rc::Rc<crate::work::Work>,
) -> Result<Inputs, String> {
    let files = work.listing(root, tree, deadline)?;
    let shared_root = std::rc::Rc::new(root.to_path_buf());
    let mut inputs = BTreeMap::new();
    for entry in files.split('\0').filter(|s| !s.is_empty()) {
        let (header, name) = entry.split_once('\t').ok_or("invalid tree entry")?;
        let mut f = header.split_whitespace();
        let (Some(mode), Some("blob"), Some(oid), None) = (f.next(), f.next(), f.next(), f.next())
        else {
            return Err(format!("{name}: gate inputs must be regular files; materialize the link or submodule before running the gate"));
        };
        let link = if mode == "120000" {
            let target = fs::read_link(root.join(name)).map_err(|e| e.to_string())?;
            Some((target, resolve_link(root, name)?))
        } else {
            None
        };
        inputs.insert(
            name.to_string(),
            Input {
                bytes: std::sync::OnceLock::new(),
                root: shared_root.clone(),
                oid: oid.to_string(),
                deadline,
                work: work.clone(),
                executable: mode == "100755",
                fingerprint: digest([name.as_bytes(), header.as_bytes()]),
                link,
            },
        );
    }
    for (name, input) in &inputs {
        if let Some((_, rel)) = &input.link {
            let prefix = format!("{rel}/");
            let first = inputs.range::<String, _>(&prefix..).next();
            if !inputs.contains_key(rel) && !first.is_some_and(|(k, _)| k.starts_with(&prefix)) {
                return Err(format!("{name}: link target is not a source input; track its target before running the gate"));
            }
        }
    }
    Ok(inputs)
}

// The index stores full stat fields even on Git builds that compare only seconds.
pub(crate) fn stat_changes(
    root: &Path,
    mut listing: &str,
    mut dirty: BTreeSet<String>,
) -> Result<BTreeSet<String>, String> {
    while !listing.is_empty() {
        let (name, mut tail) = listing.split_once('\0').ok_or("invalid index stat entry")?;
        let (mut fields, mut count) = ([0u64; 10], 0usize);
        for _ in 0..5 {
            let (line, rest) = tail.split_once('\n').ok_or("invalid index stat fields")?;
            tail = rest;
            for v in line.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()) {
                if let Some(slot) = fields.get_mut(count) {
                    *slot = v;
                }
                count += 1;
            }
        }
        listing = tail;
        #[cfg(unix)]
        let clean = fs::symlink_metadata(root.join(name)).is_ok_and(|m| {
            use std::os::unix::fs::MetadataExt;
            count == 10
                && fields[..9]
                    == [
                        m.ctime() as u64,
                        m.ctime_nsec() as u64,
                        m.mtime() as u64,
                        m.mtime_nsec() as u64,
                        m.dev() & 0xffff_ffff,
                        m.ino() & 0xffff_ffff,
                        m.uid() as u64,
                        m.gid() as u64,
                        m.len(),
                    ]
        });
        #[cfg(not(unix))]
        let clean = false;
        if clean {
            dirty.remove(name);
        } else {
            dirty.insert(name.to_string());
        }
    }
    Ok(dirty)
}

// Keep unchanged bytes and mtimes; Cargo's fingerprints invalidate only edited inputs.
pub(crate) fn sync_snapshot(inputs: &Inputs, source: &Path) -> Result<(), String> {
    fs::create_dir_all(source).map_err(|e| e.to_string())?;
    fn clean(directory: &Path, source: &Path, inputs: &Inputs) -> Result<(), String> {
        for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let name = path.strip_prefix(source).unwrap().to_str().ok_or("non UTF-8 input")?;
            if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
                if inputs.contains_key(name) {
                    fs::remove_dir_all(&path).map_err(|e| e.to_string())?;
                } else {
                    clean(&path, source, inputs)?;
                    if fs::read_dir(&path).map_err(|e| e.to_string())?.next().is_none() {
                        fs::remove_dir(&path).map_err(|e| e.to_string())?;
                    }
                }
            } else {
                let keep = inputs.get(name).is_some_and(|input| {
                    if let Some((target, _)) = &input.link {
                        fs::read_link(&path).ok().as_ref() == Some(target)
                    } else {
                        !entry.file_type().is_ok_and(|t| t.is_symlink())
                            && fs::read(&path)
                                .is_ok_and(|b| input.bytes().is_ok_and(|bytes| b == bytes))
                    }
                });
                if !keep {
                    fs::remove_file(&path).map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    }
    clean(source, source, inputs)?;
    for (name, input) in inputs {
        let path = source.join(name);
        if fs::symlink_metadata(&path).is_err() {
            fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
            if let Some((target, _)) = &input.link {
                #[cfg(unix)]
                std::os::unix::fs::symlink(target, &path).map_err(|e| e.to_string())?;
            } else {
                fs::write(&path, input.bytes()?).map_err(|e| e.to_string())?;
            }
        }
        #[cfg(unix)]
        if input.link.is_none() {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                &path,
                fs::Permissions::from_mode(if input.executable { 0o755 } else { 0o644 }),
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn hex_digest(bytes: [u8; 32]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut out = [0u8; 64];
    for (i, &b) in bytes.iter().enumerate() {
        (out[i * 2], out[i * 2 + 1]) = (H[(b >> 4) as usize], H[(b & 0xf) as usize]);
    }
    std::str::from_utf8(&out).unwrap().to_owned()
}

pub(crate) fn digest<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hex_digest(hash.finalize().into())
}

pub(crate) fn content_key(inputs: &Inputs, identity: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(identity.as_bytes());
    for input in inputs.values() {
        hash.update(input.fingerprint.as_bytes());
    }
    hex_digest(hash.finalize().into())
}
