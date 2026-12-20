//! Session-owned host roots for `home:/`, `bundle:/`, and well-known folder namespaces
//! (replacing process-wide `static ROOTS`; LLP 1198 D2, LLP 1172 P12).

use crate::app_fs::AppDirectories;
use crate::fs::{admit_as, open_read, realize, FsOp, FsResult};
use crate::fs_more::LockTable;
use crate::FsError;
#[cfg(unix)]
use exact_grants::{Grant, PathPrefix};
use exact_grants::{GrantSet, Operation};
use std::path::{Path, PathBuf};

/// A host's current folder for a role, preserving platform I/O errors.
pub type KnownFolderResolver =
    std::sync::Arc<dyn Fn(&str) -> std::io::Result<KnownFolder> + Send + Sync>;

/// A platform path, or a folder already opened through the protected walk.
pub struct KnownFolder {
    pub path: PathBuf,
    pub directory: Option<std::fs::File>,
}

impl From<PathBuf> for KnownFolder {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            directory: None,
        }
    }
}

impl From<(PathBuf, std::fs::File)> for KnownFolder {
    fn from((path, directory): (PathBuf, std::fs::File)) -> Self {
        Self {
            path,
            directory: Some(directory),
        }
    }
}

/// Session-owned host roots for `home:/`, `bundle:/`, and well-known folders.
#[derive(Clone, Default)]
pub struct FsRoots {
    pub home: Option<PathBuf>,
    pub bundle: Option<PathBuf>,
    /// Resolved on every use; `None` means this session has no well-known folders.
    pub known_folder: Option<KnownFolderResolver>,
}

impl std::fmt::Debug for FsRoots {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FsRoots")
            .field("home", &self.home)
            .field("bundle", &self.bundle)
            .field("known_folder", &self.known_folder.is_some())
            .finish()
    }
}

pub fn is_known_folder(path: &str) -> bool {
    known_parts(path).is_some()
}

fn known_parts(path: &str) -> Option<(&'static str, &str)> {
    [
        "desktop",
        "documents",
        "downloads",
        "music",
        "pictures",
        "videos",
        "screenshots",
    ]
    .into_iter()
    .find_map(|name| Some((name, path.strip_prefix(name)?.strip_prefix(":/")?)))
}

fn parts<'a, T: From<&'a str>>(rest: &'a str) -> Result<Vec<T>, FsError> {
    rest.split('/')
        .filter(|part| !part.is_empty())
        .map(|part| {
            if matches!(part, "." | "..") || part.contains('\0') {
                Err(FsError::OutsideRoot(
                    "TypeError: path has a . or .. part or NUL".into(),
                ))
            } else {
                Ok(T::from(part))
            }
        })
        .collect()
}

const UNSUPPORTED: &str = "NotSupportedError: well-known folders are unavailable on this host";

impl FsRoots {
    /// Protect the resolver from changes the app can make through its other write grants.
    #[cfg(unix)]
    pub fn guard_known_folders(
        &mut self,
        grants: &GrantSet,
        settings: &[(&'static str, PathBuf)],
        app_roots: &[PathBuf],
    ) -> Option<KnownFolderGuard> {
        let resolve = self.known_folder.take()?;
        let guard = KnownFolderGuard(std::sync::Arc::new(std::sync::Mutex::new(
            FolderProtection {
                resolve,
                home: self.home.clone(),
                entries: Vec::new(),
                settings: Vec::new(),
                refused: Default::default(),
            },
        )));
        guard.protect(grants, settings, app_roots);
        let shared = guard.clone();
        self.known_folder = Some(std::sync::Arc::new(move |name| {
            let mut protection = shared.0.lock().unwrap_or_else(|e| e.into_inner());
            protection.refuse_linked_settings();
            if protection.refused.contains(name) {
                return Err(std::io::Error::from_raw_os_error(libc::EACCES));
            }
            let folder = (protection.resolve)(name)?;
            if folder.directory.is_some() {
                return Ok(folder);
            }
            let (directory, path) = crate::fs::known_directory(&folder.path, &protection.entries)?;
            Ok((path, directory).into())
        }));
        Some(guard)
    }

    /// Resolve a well-known folder path using this session's roots.
    pub fn resolve_known_folder(&self, path: &str) -> Result<PathBuf, FsError> {
        let (name, rest) =
            known_parts(path).ok_or_else(|| FsError::InvalidArgument(path.into()))?;
        resolve_in(self, name, &parts(rest)?)
    }
}

/// Protection for a session's well-known folder resolver.
#[cfg(unix)]
#[derive(Clone)]
pub struct KnownFolderGuard(std::sync::Arc<std::sync::Mutex<FolderProtection>>);

#[cfg(unix)]
struct FolderProtection {
    resolve: KnownFolderResolver,
    home: Option<PathBuf>,
    entries: Vec<PathBuf>,
    settings: Vec<(&'static str, PathBuf)>,
    refused: std::collections::HashSet<&'static str>,
}

#[cfg(unix)]
impl FolderProtection {
    fn refuse_linked_settings(&mut self) {
        use std::os::unix::fs::MetadataExt;
        for (name, path) in &self.settings {
            if std::fs::metadata(path).is_ok_and(|meta| meta.nlink() > 1) {
                self.refused.insert(name);
            }
        }
    }
}

#[cfg(unix)]
impl KnownFolderGuard {
    pub fn protect(
        &self,
        grants: &GrantSet,
        settings: &[(&'static str, PathBuf)],
        app_roots: &[PathBuf],
    ) {
        let mut protection = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut entries = app_roots.to_vec();
        for grant in grants.iter() {
            let Grant::FsWrite(prefix) = grant else {
                continue;
            };
            let Some((ns, parts)) = prefix.components().split_first() else {
                continue;
            };
            let base = match ns.as_str() {
                "" => Some(PathBuf::from("/")),
                "home:" => protection.home.clone(),
                _ => None,
            };
            if let Some(base) = base {
                let path = parts.iter().fold(base, |at, part| at.join(part));
                entries.push(path);
            }
        }
        entries.extend(
            entries
                .clone()
                .iter()
                .filter_map(|path| Some(realize(path.parent()?).join(path.file_name()?))),
        );
        protection.entries.extend(entries);
        protection.entries.sort();
        protection.entries.dedup();
        protection.settings.extend_from_slice(settings);
        protection.settings.sort();
        protection.settings.dedup();
        protection.refuse_linked_settings();
        for (name, path) in settings {
            if protection.entries.iter().any(|prefix| {
                path.starts_with(prefix) || realize(path).starts_with(realize(prefix))
            }) {
                protection.refused.insert(name);
            }
        }
    }
}

fn resolve_in(roots: &FsRoots, name: &str, parts: &[String]) -> Result<PathBuf, FsError> {
    let resolver = roots
        .known_folder
        .as_ref()
        .ok_or_else(|| FsError::Unavailable(UNSUPPORTED.into()))?;
    let root = resolve_root(resolver, name)?.path;
    Ok(parts.iter().fold(root, |at, part| at.join(part)))
}

fn resolve_root(resolver: &KnownFolderResolver, name: &str) -> Result<KnownFolder, FsError> {
    let root = resolver(name).map_err(|e| FsError::from_io(name, e))?;
    if !root.path.is_absolute() {
        return Err(FsError::InvalidArgument(root.path.display().to_string()));
    }
    Ok(root)
}

#[cfg(unix)]
type Namespaced<'a> = (&'static str, KnownFolder, Vec<&'a str>);

#[cfg(unix)]
fn namespaced<'a>(roots: &FsRoots, path: &'a str) -> Result<Namespaced<'a>, FsError> {
    if let Some((name, rest)) = known_parts(path) {
        let resolver = roots
            .known_folder
            .as_ref()
            .ok_or_else(|| FsError::Unavailable(UNSUPPORTED.into()))?;
        return Ok((name, resolve_root(resolver, name)?, parts(rest)?));
    }
    let (name, root, rest) = if let Some(rest) = path.strip_prefix("home:/") {
        ("home", &roots.home, rest)
    } else if let Some(rest) = path.strip_prefix("bundle:/") {
        ("bundle", &roots.bundle, rest)
    } else {
        return Err(FsError::Unavailable(format!(
            "unsupported: not a home: or bundle: path: {path}"
        )));
    };
    let root = root
        .as_ref()
        .ok_or_else(|| FsError::Unavailable(format!("unsupported: no {name}: directory here")))?;
    let parts = parts(rest)
        .map_err(|_| FsError::OutsideRoot(format!("TypeError: path has a . or .. part: {path}")))?;
    Ok((name, root.clone().into(), parts))
}

#[cfg(unix)]
pub(crate) fn below<'a>(
    roots: &FsRoots,
    path: &'a str,
    need_native: bool,
) -> Result<(crate::app_fs::Below<'a>, PathBuf), FsError> {
    open_below(path, namespaced(roots, path)?, need_native)
}

#[cfg(unix)]
fn open_below<'a>(
    path: &str,
    (name, root, parts): Namespaced<'a>,
    need_native: bool,
) -> Result<(crate::app_fs::Below<'a>, PathBuf), FsError> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC);
    }
    let failed = |e: std::io::Error| FsError::from_io(path, e);
    let (opened, mut native) = match root.directory {
        Some(directory) => (
            directory,
            if need_native {
                root.path
            } else {
                PathBuf::new()
            },
        ),
        None => (
            options.open(&root.path).map_err(failed)?,
            if need_native {
                std::fs::canonicalize(&root.path).map_err(failed)?
            } else {
                PathBuf::new()
            },
        ),
    };
    if need_native {
        native.push(parts.join("/"));
    }
    Ok((
        crate::app_fs::Below {
            root: crate::app_fs::RootFd::Owned(opened),
            parts: crate::app_fs::BelowParts::Slices(parts),
            name,
        },
        native,
    ))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_namespaced(
    grants: &GrantSet,
    roots: &FsRoots,
    locks: Option<&LockTable>,
    op: FsOp,
    path: &str,
    destination: Option<&str>,
    data: Option<&[u8]>,
) -> Result<FsResult, FsError> {
    let namespace = |p: &str| p.starts_with("home:/") || p.starts_with("bundle:/");
    if !namespace(path) || destination.is_some_and(|d| !namespace(d)) {
        return Err(FsError::Unavailable(
            "unsupported: a home: or bundle: path pairs only with another".into(),
        ));
    }
    #[cfg(unix)]
    let source = namespaced(roots, path)?;
    #[cfg(unix)]
    let target = destination.map(|to| namespaced(roots, to)).transpose()?;
    let (needs_read, needs_write) = op.required();
    let written = match destination {
        Some(to) => [Some(to), (op == FsOp::Rename).then_some(path)],
        None => [(needs_write && !needs_read).then_some(path), None],
    };
    if let Some(spelled) = written
        .into_iter()
        .flatten()
        .find(|p| p.starts_with("bundle:/"))
    {
        return Err(FsError::PermissionDenied(format!(
            "denied: bundle: is read only: {spelled}"
        )));
    }
    admit_as(grants, op, Path::new(path), destination.map(Path::new))?;
    #[cfg(unix)]
    {
        let need_native = op == FsOp::Realpath;
        let (source, native) = open_below(path, source, need_native)?;
        if need_native {
            source.open()?;
            return Ok(FsResult::Text(native.display().to_string()));
        }
        let target = destination
            .zip(target)
            .map(|(to, target)| open_below(to, target, false))
            .transpose()?
            .map(|(b, _)| b);
        crate::app_fs::run_below(locks, op, source, target, data.unwrap_or(&[]))
    }
    #[cfg(not(unix))]
    {
        let _ = (roots, locks, data);
        Err(FsError::Unavailable(format!("unsupported: no {path} here")))
    }
}

#[cfg(unix)]
pub(crate) fn line_native(roots: &FsRoots, line: &PathPrefix) -> Option<PathBuf> {
    let (namespace, parts) = line.components().split_first()?;
    let root = match namespace.as_str() {
        "" => PathBuf::from("/"),
        "home:" => roots.home.clone()?,
        _ => {
            let name = namespace.strip_suffix(':')?;
            if known_parts(&format!("{name}:/")).is_none() {
                return None;
            }
            return resolve_in(roots, name, parts).ok();
        }
    };
    Some(parts.iter().fold(root, |at, part| at.join(part)))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_known(
    grants: &GrantSet,
    directories: Option<&AppDirectories>,
    roots: &FsRoots,
    op: FsOp,
    path: &str,
    destination: Option<&str>,
    data: Option<&[u8]>,
) -> Result<FsResult, FsError> {
    if roots.known_folder.is_none() {
        return Err(FsError::Unavailable(UNSUPPORTED.into()));
    }
    let copy = op == FsOp::CopyFile
        && path.starts_with("app:/")
        && destination.is_some_and(is_known_folder);
    let single = is_known_folder(path)
        && destination.is_none()
        && matches!(
            op,
            FsOp::WriteFile | FsOp::AtomicWriteFile | FsOp::Mkdir | FsOp::Realpath
        );
    if !copy && !single {
        return Err(FsError::PermissionDenied(
            "denied: well-known folders only create files".into(),
        ));
    }
    let target = destination.unwrap_or(path);
    crate::admit(
        grants,
        &Operation::FsWrite {
            path: target.into(),
        },
    )?;
    #[cfg(unix)]
    {
        let need_native = op == FsOp::Realpath;
        let (target, native) = below(roots, target, need_native)?;
        if need_native {
            target.exists()?;
            return Ok(FsResult::Text(native.display().to_string()));
        }
        let source = if copy {
            Some(open_read(grants, directories, Some(roots), path)?)
        } else {
            None
        };
        crate::app_fs::create_below(op, target, source, data.unwrap_or_default())
    }
    #[cfg(windows)]
    {
        let (name, rest) =
            known_parts(target).ok_or_else(|| FsError::InvalidArgument(target.into()))?;
        let parts = parts::<String>(rest)?;
        for part in &parts {
            crate::windows_path::validate_name(part).map_err(|e| FsError::failed(e.to_string()))?;
        }
        let resolver = roots
            .known_folder
            .as_ref()
            .ok_or_else(|| FsError::Unavailable(UNSUPPORTED.into()))?;
        let root = resolve_root(resolver, name)?;
        let source = if copy {
            Some(open_read(grants, directories, Some(roots), path)?)
        } else {
            None
        };
        crate::fs_known_windows::create(root, &parts, op, source, data.unwrap_or_default())
            .map_err(|e| FsError::from_io(target, e))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (directories, data);
        Err(FsError::Unavailable(UNSUPPORTED.into()))
    }
}

/// Preserve errno when reusing a resolver failure.
pub fn copy_io_error(error: &std::io::Error) -> std::io::Error {
    error.raw_os_error().map_or_else(
        || std::io::Error::new(error.kind(), error.to_string()),
        std::io::Error::from_raw_os_error,
    )
}
