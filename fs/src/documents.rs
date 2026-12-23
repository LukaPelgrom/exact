//! Chosen-document capability leases (`doc:/`), pinned to retained directory handles.

use crate::app_fs::AppDirectories;
use crate::fs::{FsOp, FsResult, Stat};
use crate::FsError;
use exact_grants::{GrantSet, Operation};
use std::{fs::File, sync::Arc};

pub const DOCUMENT_PREFIX: &str = "doc:/";

/// Pin a user-selected local directory for a document lease. Open each
/// component from its parent handle so no junction can redirect the walk.
#[cfg(windows)]
pub fn open_local_directory(path: &std::path::Path) -> std::io::Result<File> {
    use crate::{windows_directory::Directory, windows_path::NativePath};
    let path = std::path::absolute(path)?;
    let text = path
        .to_str()
        .ok_or_else(|| std::io::Error::other("Choose a folder with a Unicode path."))?;
    let path = NativePath::parse(text, false)?;
    let mut directory = Directory::selected_drive(path.drive)?;
    for name in &path.parts {
        directory = directory.child(name, false)?;
    }
    Ok(directory.0)
}

/// Return sorted leaf names from a pinned local directory. Fail the
/// whole listing if it exceeds the filesystem result limit.
#[cfg(windows)]
pub fn local_names(root: &File) -> std::io::Result<Vec<String>> {
    crate::windows_directory::Directory::selected(root)?.names()
}

/// Open one regular file relative to a pinned local directory. The
/// original path may have changed since the user selected the folder.
#[cfg(windows)]
pub fn open_local_child(root: &File, leaf: &str) -> std::io::Result<File> {
    crate::windows_directory::Directory::selected(root)?.document_file(leaf)
}

#[cfg(windows)]
fn selected_local_file(path: &std::path::Path, stream: bool) -> std::io::Result<File> {
    use crate::windows_directory::Directory;
    let path = std::path::absolute(path)?;
    let (Some(parent), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str()))
    else {
        return Err(std::io::Error::other("Choose a file with a Unicode path."));
    };
    let dir = Directory::selected(&open_local_directory(parent)?)?;
    if stream {
        dir.stream(name)
    } else {
        dir.document_file(name)
    }
}

/// Hold a selected local file for overlapped reads. A rename cannot
/// redirect later reads. The handle excludes writers until closed.
#[cfg(windows)]
pub fn open_local_stream(path: &std::path::Path) -> std::io::Result<File> {
    selected_local_file(path, true)
}

/// Read a selected regular file synchronously without traversing links.
#[cfg(windows)]
pub fn open_local_file(path: &std::path::Path) -> std::io::Result<File> {
    selected_local_file(path, false)
}

/// Compare a reopened file with a retained selection across renames.
#[cfg(windows)]
pub fn same_local_file(selected: &File, current: &File) -> std::io::Result<bool> {
    use crate::windows_directory::known_identity;
    Ok(known_identity(selected)? == known_identity(current)?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentAccess {
    Read,
    Write,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentErrorKind {
    NotFound,
    PermissionDenied,
    InvalidPath,
    Unsupported,
    IsDirectory,
    NotDirectory,
    DirectoryNotEmpty,
    AlreadyExists,
    ResultLimit,
    Io,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentError {
    pub kind: DocumentErrorKind,
}

impl DocumentError {
    pub fn new(kind: DocumentErrorKind) -> Self {
        Self { kind }
    }

    fn guest(self, path: &str) -> FsError {
        if self.kind == DocumentErrorKind::ResultLimit {
            return FsError::failed(crate::fs::RESULT_LIMIT);
        }
        let message = format!(
            "document {}: {path}",
            match self.kind {
                DocumentErrorKind::NotFound => "ENOENT",
                DocumentErrorKind::PermissionDenied => "EACCES",
                DocumentErrorKind::InvalidPath => "EINVAL",
                DocumentErrorKind::Unsupported => "ENOTSUP",
                DocumentErrorKind::IsDirectory => "EISDIR",
                DocumentErrorKind::NotDirectory => "ENOTDIR",
                DocumentErrorKind::DirectoryNotEmpty => "ENOTEMPTY",
                DocumentErrorKind::AlreadyExists => "EEXIST",
                DocumentErrorKind::ResultLimit => unreachable!("handled above"),
                DocumentErrorKind::Io => "EIO",
            }
        );
        match self.kind {
            DocumentErrorKind::NotFound => FsError::NotFound(message),
            DocumentErrorKind::PermissionDenied => FsError::PermissionDenied(message),
            DocumentErrorKind::InvalidPath => FsError::InvalidArgument(message),
            DocumentErrorKind::Unsupported => FsError::Unavailable(message),
            DocumentErrorKind::IsDirectory => FsError::IsDirectory(message),
            _ => FsError::Io(message),
        }
    }
}

impl From<std::io::Error> for DocumentError {
    fn from(error: std::io::Error) -> Self {
        use std::io::ErrorKind;
        if error.kind() == ErrorKind::Other && error.to_string() == crate::fs::RESULT_LIMIT {
            return Self::new(DocumentErrorKind::ResultLimit);
        }
        Self::new(match error.kind() {
            ErrorKind::IsADirectory => DocumentErrorKind::IsDirectory,
            ErrorKind::NotADirectory => DocumentErrorKind::NotDirectory,
            ErrorKind::DirectoryNotEmpty => DocumentErrorKind::DirectoryNotEmpty,
            ErrorKind::AlreadyExists => DocumentErrorKind::AlreadyExists,
            ErrorKind::NotFound => DocumentErrorKind::NotFound,
            ErrorKind::PermissionDenied => DocumentErrorKind::PermissionDenied,
            ErrorKind::Unsupported => DocumentErrorKind::Unsupported,
            _ => DocumentErrorKind::Io,
        })
    }
}

impl std::fmt::Display for DocumentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "document {:?}", self.kind)
    }
}

impl std::error::Error for DocumentError {}

pub type DocumentGuard = Arc<dyn Send + Sync>;

#[derive(Clone)]
pub struct DocumentLease {
    target: Target,
    _guard: DocumentGuard,
}

#[derive(Clone)]
enum Target {
    Root(String),
    Directory {
        directory: Arc<File>,
        relative: String,
    },
    File {
        directory: Arc<File>,
        leaf: String,
        name: String,
    },
}

impl DocumentLease {
    pub fn root(entry: String, guard: DocumentGuard) -> Result<Self, DocumentError> {
        validate_relative(&entry, false)?;
        if entry.contains('/') {
            return Err(DocumentError::new(DocumentErrorKind::InvalidPath));
        }
        Ok(Self {
            target: Target::Root(entry),
            _guard: guard,
        })
    }

    pub fn directory(
        directory: Arc<File>,
        relative: String,
        guard: DocumentGuard,
    ) -> Result<Self, DocumentError> {
        validate_relative(&relative, true)?;
        Ok(Self {
            target: Target::Directory {
                directory,
                relative,
            },
            _guard: guard,
        })
    }

    pub fn selected_file(
        directory: Arc<File>,
        leaf: String,
        guard: DocumentGuard,
    ) -> Result<Self, DocumentError> {
        let name = leaf.clone();
        Self::selected_file_named(directory, leaf, name, guard)
    }

    pub fn selected_file_named(
        directory: Arc<File>,
        leaf: String,
        name: String,
        guard: DocumentGuard,
    ) -> Result<Self, DocumentError> {
        for part in [&leaf, &name] {
            validate_relative(part, false)?;
            if part.contains('/') {
                return Err(DocumentError::new(DocumentErrorKind::InvalidPath));
            }
        }
        Ok(Self {
            target: Target::File {
                directory,
                leaf,
                name,
            },
            _guard: guard,
        })
    }
}

pub type Documents =
    dyn Fn(&str, DocumentAccess) -> Result<DocumentLease, DocumentError> + Send + Sync;

fn validate_relative(path: &str, empty: bool) -> Result<(), DocumentError> {
    if (path.is_empty() && !empty)
        || path.contains(['\\', '\0'])
        || (!path.is_empty()
            && path
                .split('/')
                .any(|p| p.is_empty() || p == "." || p == ".."))
    {
        return Err(DocumentError::new(DocumentErrorKind::InvalidPath));
    }
    Ok(())
}

fn components(path: &str) -> Result<Vec<&str>, DocumentError> {
    let tail = path
        .strip_prefix(DOCUMENT_PREFIX)
        .ok_or_else(|| DocumentError::new(DocumentErrorKind::InvalidPath))?;
    let tail = tail.strip_suffix('/').unwrap_or(tail);
    validate_relative(tail, false)?;
    Ok(tail.split('/').collect())
}

pub fn run_document(
    grants: &GrantSet,
    documents: Option<&Documents>,
    op: FsOp,
    path: &str,
    data: Option<&[u8]>,
) -> Result<FsResult, FsError> {
    let (read, write) = op.required();
    if read {
        crate::admit(grants, &Operation::FsRead { path: path.into() })?;
    }
    if write {
        crate::admit(grants, &Operation::FsWrite { path: path.into() })?;
    }
    let parts = components(path).map_err(|e| e.guest(path))?;
    if matches!(op, FsOp::Rename | FsOp::CopyFile) {
        return Err(DocumentError::new(DocumentErrorKind::Unsupported).guest(path));
    }
    if op == FsOp::Realpath && !NATIVE_PATHS {
        return Err(FsError::Unavailable(format!(
            "NotSupportedError: realpath: this host has no native path for a document: {path}"
        )));
    }
    let documents =
        documents.ok_or_else(|| DocumentError::new(DocumentErrorKind::Unsupported).guest(path))?;
    let lease = documents(
        path,
        if write {
            DocumentAccess::Write
        } else {
            DocumentAccess::Read
        },
    )
    .map_err(|e| e.guest(path))?;
    match &lease.target {
        Target::Root(entry) => match op {
            FsOp::ReadDir => {
                let mut names = Vec::new();
                crate::fs::push_name(&mut names, &mut 0, entry.clone())
                    .map_err(|e| DocumentError::from(e).guest(path))?;
                Ok(FsResult::Names(names))
            }
            FsOp::Stat => Ok(FsResult::Stat(Stat {
                size: 0,
                is_file: false,
                is_directory: true,
                modified_ms: 0,
                mode: 0,
                is_symlink: false,
            })),
            _ => Err(DocumentError::new(DocumentErrorKind::PermissionDenied).guest(path)),
        },
        Target::File {
            directory,
            leaf,
            name,
        } => {
            if parts.len() != 2 || parts[1] != name || op == FsOp::Remove {
                return Err(DocumentError::new(DocumentErrorKind::PermissionDenied).guest(path));
            }
            match op {
                FsOp::ReadDir => {
                    return Err(DocumentError::new(DocumentErrorKind::NotDirectory).guest(path));
                }
                FsOp::Mkdir => {
                    return Err(DocumentError::new(DocumentErrorKind::AlreadyExists).guest(path));
                }
                _ => {}
            }
            if op == FsOp::Realpath {
                return native_path(directory, leaf).map_err(|e| e.guest(path));
            }
            crate::app_fs::document(directory, leaf, op, data)
                .map_err(|e| DocumentError::from(e).guest(path))
        }
        Target::Directory {
            directory,
            relative,
        } => {
            if op == FsOp::Remove && (parts.len() <= 2 || relative.is_empty()) {
                return Err(DocumentError::new(DocumentErrorKind::PermissionDenied).guest(path));
            }
            if op == FsOp::Realpath {
                return native_path(directory, relative).map_err(|e| e.guest(path));
            }
            crate::app_fs::document(directory, relative, op, data)
                .map(|result| match result {
                    FsResult::Stat(stat) if stat.is_directory => {
                        FsResult::Stat(Stat { size: 0, ..stat })
                    }
                    other => other,
                })
                .map_err(|e| DocumentError::from(e).guest(path))
        }
    }
}

const NATIVE_PATHS: bool = cfg!(any(target_os = "macos", target_os = "linux", windows));

fn native_path(directory: &File, relative: &str) -> Result<FsResult, DocumentError> {
    crate::app_fs::document(directory, relative, FsOp::Stat, None)?;
    let native = (relative.split('/').filter(|part| !part.is_empty()))
        .fold(located(directory)?, |at, part| at.join(part));
    (native.into_os_string().into_string())
        .map(FsResult::Text)
        .map_err(|_| DocumentError::new(DocumentErrorKind::InvalidPath))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn located(directory: &File) -> Result<std::path::PathBuf, DocumentError> {
    use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
    #[cfg(target_os = "macos")]
    let at = {
        use std::os::unix::ffi::OsStrExt;
        let mut buffer = [0u8; libc::PATH_MAX as usize];
        // SAFETY: F_GETPATH writes at most PATH_MAX bytes including NUL into buffer.
        if unsafe { libc::fcntl(directory.as_raw_fd(), libc::F_GETPATH, buffer.as_mut_ptr()) } == -1
        {
            return Err(std::io::Error::last_os_error().into());
        }
        let length = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
        std::path::PathBuf::from(std::ffi::OsStr::from_bytes(&buffer[..length]))
    };
    #[cfg(target_os = "linux")]
    let at = std::fs::read_link(format!("/proc/self/fd/{}", directory.as_raw_fd()))?;
    let held = directory.metadata()?;
    match std::fs::metadata(&at) {
        Ok(now) if (now.dev(), now.ino()) == (held.dev(), held.ino()) => Ok(at),
        Ok(_) => Err(DocumentError::new(DocumentErrorKind::NotFound)),
        Err(e) => Err(e.into()),
    }
}

#[cfg(windows)]
fn located(directory: &File) -> Result<std::path::PathBuf, DocumentError> {
    use crate::windows_directory::identity;
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFinalPathNameByHandleW, FILE_FLAG_BACKUP_SEMANTICS,
    };
    let mut buffer = vec![0u16; 512];
    let at = loop {
        // SAFETY: held handle and writable UTF-16 buffer stay live.
        let length = unsafe {
            GetFinalPathNameByHandleW(
                directory.as_raw_handle(),
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                0,
            )
        } as usize;
        if length == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if length < buffer.len() {
            break String::from_utf16(&buffer[..length])
                .map_err(|_| DocumentError::new(DocumentErrorKind::InvalidPath))?;
        }
        buffer.resize(length + 1, 0);
    };
    let at = std::path::PathBuf::from(match at.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => at.strip_prefix(r"\\?\").map_or(at.clone(), str::to_owned),
    });
    let now = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(&at)?;
    if identity(&now)? != identity(directory)? {
        return Err(DocumentError::new(DocumentErrorKind::NotFound));
    }
    Ok(at)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn located(_: &File) -> Result<std::path::PathBuf, DocumentError> {
    Err(DocumentError::new(DocumentErrorKind::Unsupported))
}

pub fn copy_document(
    grants: &GrantSet,
    directories: Option<&AppDirectories>,
    documents: Option<&Documents>,
    path: &str,
    destination: &str,
) -> Result<FsResult, FsError> {
    crate::admit(grants, &Operation::FsRead { path: path.into() })?;
    let parts = components(path).map_err(|e| e.guest(path))?;
    let directories = directories
        .ok_or_else(|| FsError::Unavailable("app directories are not configured".into()))?;
    let documents =
        documents.ok_or_else(|| DocumentError::new(DocumentErrorKind::Unsupported).guest(path))?;
    directories.copy_in(grants, destination, || {
        let lease = documents(path, DocumentAccess::Read).map_err(|e| e.guest(path))?;
        let file = match &lease.target {
            Target::Root(_) => Err(DocumentError::new(DocumentErrorKind::PermissionDenied)),
            Target::File {
                directory,
                leaf,
                name,
            } if parts.len() == 2 && parts[1] == name => {
                crate::app_fs::document_file(directory, leaf).map_err(DocumentError::from)
            }
            Target::File { .. } => Err(DocumentError::new(DocumentErrorKind::PermissionDenied)),
            Target::Directory {
                directory,
                relative,
            } => crate::app_fs::document_file(directory, relative).map_err(DocumentError::from),
        }
        .map_err(|e| e.guest(path))?;
        Ok((file, lease))
    })
}
