//! App input closure fingerprinting for `exact dev` (LLP 1199 D4).
//! Walks the app directory skipping build artifacts, tracking file metadata and optional
//! top-level files. The build also reports explicit file lookups outside that walk.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

type Stamp = (u64, Option<SystemTime>, (u64, u64));

/// Leave room for filesystems that round timestamps to two seconds.
const TIME_STEP: Duration = Duration::from_secs(2);

#[derive(Default, PartialEq, Eq)]
struct Snapshot {
    files: Vec<(PathBuf, Stamp)>,
    imports: Vec<(PathBuf, Option<Stamp>)>,
    has_locale_directory: bool,
    surface: Option<Stamp>,
}

pub enum SourceTarget {
    Web,
    Macos,
}

pub struct InputWatch {
    root: PathBuf,
    app_dirs: Option<Vec<(u64, u64)>>,
    surface_path: PathBuf,
    web: BTreeSet<PathBuf>,
    macos: BTreeSet<PathBuf>,
    seen: Snapshot,
    scratch: Snapshot,
    ts_imports: Option<Vec<(PathBuf, Option<Stamp>)>>,
    /// The last capture began before the build read any inputs.
    captured: SystemTime,
}

impl Snapshot {
    fn capture_into<'a>(
        &mut self,
        root: &Path,
        surface: &Path,
        imports: impl Iterator<Item = &'a PathBuf>,
    ) {
        self.files.clear();
        walk(root, &mut self.files);
        self.files.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        self.imports.clear();
        self.imports.extend(imports.map(|p| (p.clone(), probe(p))));
        self.surface = probe(surface);
        self.has_locale_directory = root.join("strings").is_dir();
    }
}

impl InputWatch {
    pub fn new(app: &Path) -> Self {
        let root = app.canonicalize().unwrap_or_else(|_| app.to_owned());
        let surface_path = root.join(contract::SURFACE_ARGUMENTS_FILE);
        let captured = SystemTime::now();
        let mut seen = Snapshot::default();
        seen.capture_into(&root, &surface_path, std::iter::empty());
        Self {
            seen,
            scratch: Snapshot::default(),
            app_dirs: directory_ids(&root),
            root,
            surface_path,
            web: BTreeSet::new(),
            macos: BTreeSet::new(),
            ts_imports: None,
            captured,
        }
    }

    pub fn watch_typescript(&mut self) {
        self.ts_imports = Some(
            exact_js_ts_build::calls::watch_inputs(&self.root)
                .into_iter()
                .map(|path| {
                    let stamp = probe(&path);
                    (path, stamp)
                })
                .collect(),
        );
    }

    pub fn observe(&mut self, target: SourceTarget, paths: Vec<PathBuf>, complete: bool) {
        let observed = match target {
            SourceTarget::Web => &mut self.web,
            SourceTarget::Macos => &mut self.macos,
        };
        if complete {
            observed.clear();
        }
        observed.extend(paths.into_iter().filter(|p| {
            p.is_absolute()
                && p != &self.surface_path
                && self.seen.files.binary_search_by(|(k, _)| k.cmp(p)).is_err()
        }));
        // A retired edge cannot race the build that removed it.
        let imports = &mut self.seen.imports;
        imports.retain(|(p, _)| self.web.contains(p) || self.macos.contains(p));
        if self.app_dirs.is_none() || imports.len() == self.web.len() + self.macos.len() {
            return;
        }
        // A new input has no pre-build stamp. Sample it before checking for changes
        // so the next poll can still detect a save during the check.
        let known = imports.len();
        for path in self.web.union(&self.macos) {
            if imports[..known]
                .binary_search_by(|(p, _)| p.cmp(path))
                .is_err()
            {
                let stamp = probe(path);
                if unchanged(path, &self.root, self.captured - TIME_STEP) {
                    imports.push((path.clone(), stamp));
                }
            }
        }
        if imports.len() == known {
            return;
        }
        if directory_ids(&self.root) != self.app_dirs {
            imports.truncate(known);
            self.app_dirs = None;
        } else if known > 0 {
            imports.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        }
    }

    pub fn rebuild(&mut self, mut manual: bool, mut build: impl FnMut(&mut Self)) {
        loop {
            self.captured = SystemTime::now();
            self.scratch
                .capture_into(&self.root, &self.surface_path, self.web.union(&self.macos));
            if !manual
                && self.scratch == self.seen
                && self
                    .ts_imports
                    .as_ref()
                    .is_none_or(|inputs| inputs.iter().all(|(path, stamp)| probe(path) == *stamp))
            {
                return;
            }
            if self.ts_imports.is_some() {
                self.watch_typescript();
            }
            if self.app_dirs.is_none() {
                self.app_dirs = directory_ids(&self.root);
            }
            std::mem::swap(&mut self.seen, &mut self.scratch);
            manual = false;
            build(self);
        }
    }
}

fn stamp(_path: &Path, meta: fs::Metadata, _follow: bool) -> Stamp {
    #[cfg(unix)]
    let id = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(not(any(unix, windows)))]
    let id = (0, 0);
    // A directory listing on Windows has no file index. Keep size and time
    // when a sharing restriction prevents opening the file for attributes.
    #[cfg(windows)]
    let (meta, id) =
        exact_filesystem::metadata_with_identity(_path, _follow).unwrap_or((meta, (0, 0)));
    if meta.is_dir() {
        // Only existence and replacement matter. Sibling dependencies change mtime.
        (0, None, id)
    } else {
        (meta.len(), meta.modified().ok(), id)
    }
}

fn probe(path: &Path) -> Option<Stamp> {
    Some(stamp(path, fs::metadata(path).ok()?, true))
}

// Creating the build cache or writing a sibling changes a shared directory's time.
// Check its identity instead, since replacing it can install an older package tree.
fn directory_ids(root: &Path) -> Option<Vec<(u64, u64)>> {
    if !cfg!(unix) {
        return None;
    }
    root.ancestors()
        .map(|path| {
            let meta = fs::symlink_metadata(path).ok()?;
            meta.is_dir().then(|| stamp(path, meta, false).2)
        })
        .collect()
}

/// Check each file, directory and link beyond the shared app directories.
/// A missing entry also requires a stable parent, even in a shared directory.
fn unchanged(path: &Path, root: &Path, time: SystemTime) -> bool {
    let older = |meta: &fs::Metadata| changed(meta).is_some_and(|at| at < time);
    let names = |path: &Path| path.iter().rev().map(OsStr::to_owned).collect::<Vec<_>>();
    // `at` holds no link, so `..` leads to the folder above it. `rest` ends with the next name.
    let (mut at, mut rest, mut links) = (PathBuf::new(), names(path), 0);
    while let Some(name) = rest.pop() {
        if name == ".." {
            at.pop();
            continue;
        }
        at.push(name);
        if root.starts_with(&at) {
            continue;
        }
        match fs::symlink_metadata(&at) {
            Ok(meta) if !older(&meta) => return false,
            Ok(meta) if meta.is_symlink() => {
                let target = fs::read_link(&at);
                at.pop();
                links += 1;
                match target {
                    Ok(target) if links <= 40 => rest.extend(names(&target)),
                    _ => return false,
                }
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {
                at.pop();
                return fs::symlink_metadata(&at).is_ok_and(|meta| older(&meta));
            }
            Err(_) => return false,
        }
    }
    true
}

/// Unix change time covers renames and copies that preserve the write time.
fn changed(_meta: &fs::Metadata) -> Option<SystemTime> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let since = Duration::new(
            _meta.ctime().try_into().ok()?,
            _meta.ctime_nsec().try_into().ok()?,
        );
        SystemTime::UNIX_EPOCH.checked_add(since)
    }
    #[cfg(not(unix))]
    None
}

fn walk(dir: &Path, entries: &mut Vec<(PathBuf, Stamp)>) {
    let Ok(read) = fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let name = entry.file_name();
        if !name
            .to_str()
            .is_some_and(|n| !matches!(n, "target" | "node_modules") && !n.starts_with('.'))
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let path = entry.path();
        if meta.is_dir() {
            walk(&path, entries);
        } else if meta.is_file() {
            let s = stamp(&path, meta, false);
            entries.push((path, s));
        }
    }
}

#[cfg(test)]
mod publisher_tests;
#[cfg(test)]
mod tests;
