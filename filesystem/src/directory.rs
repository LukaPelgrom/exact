// @ref LLP 1030.002 D1 — every name is opened relative to an owned directory.
use crate::Kind;
use std::borrow::Cow;
use std::ffi::{CStr, CString};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path};

pub fn refuse(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}
pub fn identity(file: &File) -> io::Result<(u64, u64)> {
    let info = file.metadata()?;
    Ok((info.dev(), info.ino()))
}
pub fn lock_exclusive(file: &File) -> io::Result<()> {
    // SAFETY: the descriptor belongs to the live file; the lock ends on close.
    checked(unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) })?;
    Ok(())
}
fn with_cstr<T>(value: &str, f: impl FnOnce(&CStr) -> io::Result<T>) -> io::Result<T> {
    let bytes = value.as_bytes();
    if bytes.len() < 256 {
        let mut buf = [0u8; 256];
        buf[..bytes.len()].copy_from_slice(bytes);
        let cstr =
            CStr::from_bytes_with_nul(&buf[..=bytes.len()]).map_err(|_| refuse("NUL in path"))?;
        f(cstr)
    } else {
        let owned = CString::new(value).map_err(|_| refuse("NUL in path"))?;
        f(&owned)
    }
}
fn checked(value: i32) -> io::Result<i32> {
    if value < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(value)
    }
}
fn open_cstr(parent: &File, value: &CStr, flags: i32) -> io::Result<File> {
    // SAFETY: value is NUL terminated; parent remains owned for this call.
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            value.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
            0o644,
        )
    };
    let fd = checked(fd).map_err(|error| {
        if matches!(error.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) {
            refuse("static app files cannot be symlinks; path must be a real directory or regular file")
        } else { error }
    })?;
    // SAFETY: openat returned a new owned descriptor.
    Ok(unsafe { File::from_raw_fd(fd) })
}
pub struct Directory(pub File);
impl Directory {
    pub fn root(path: &str, create: bool) -> io::Result<Self> {
        // macOS's fixed system aliases are normalized without consulting a
        // mutable symlink. No user-controlled path component is resolved.
        let path: Cow<'_, str> = if cfg!(target_os = "macos")
            && (matches!(path, "/var" | "/tmp" | "/etc")
                || path.starts_with("/var/")
                || path.starts_with("/tmp/")
                || path.starts_with("/etc/"))
        {
            let mut full = String::with_capacity(8 + path.len());
            full.push_str("/private");
            full.push_str(path);
            Cow::Owned(full)
        } else {
            Cow::Borrowed(path)
        };
        let mut parts = Path::new(path.as_ref()).components().peekable();
        if parts.next() != Some(Component::RootDir) {
            return Err(refuse("root must be absolute"));
        }
        // Linux can traverse a named child without permission to list its ancestors.
        #[cfg(target_os = "linux")]
        const ANCESTOR: i32 = libc::O_PATH;
        #[cfg(not(target_os = "linux"))]
        const ANCESTOR: i32 = libc::O_RDONLY;
        let access = |ancestor| if ancestor { ANCESTOR } else { libc::O_RDONLY };
        let mut dir = Self(
            OpenOptions::new()
                .read(true)
                .custom_flags(access(parts.peek().is_some()) | libc::O_DIRECTORY)
                .open("/")?,
        );
        while let Some(part) = parts.next() {
            let Component::Normal(part) = part else {
                return Err(refuse("invalid root component"));
            };
            dir = dir.open_child(
                part.to_str().ok_or_else(|| refuse("non-UTF8 path"))?,
                create,
                access(parts.peek().is_some()),
            )?;
        }
        Ok(dir)
    }
    pub fn child(&self, leaf: &str, create: bool) -> io::Result<Self> {
        self.open_child(leaf, create, libc::O_RDONLY)
    }
    fn open_child(&self, leaf: &str, create: bool, access: i32) -> io::Result<Self> {
        let flags = access | libc::O_DIRECTORY;
        with_cstr(leaf, |cname| {
            let result = open_cstr(&self.0, cname, flags);
            if !create
                || result.as_ref().err().and_then(io::Error::raw_os_error) != Some(libc::ENOENT)
            {
                return result.map(Self);
            }
            // SAFETY: owned parent and NUL-terminated single child name.
            let made = unsafe { libc::mkdirat(self.0.as_raw_fd(), cname.as_ptr(), 0o755) };
            if made < 0 && io::Error::last_os_error().raw_os_error() != Some(libc::EEXIST) {
                checked(made)?;
            }
            open_cstr(&self.0, cname, flags).map(Self)
        })
    }
    pub fn parent(&self, relative: &str, create: bool) -> io::Result<(Self, String)> {
        if relative.split('/').any(|part| {
            part.is_empty() || part == "." || part == ".." || part.contains(['\\', '\0'])
        }) {
            return Err(refuse("not a relative filesystem path"));
        }
        let mut dir = Self(self.0.try_clone()?);
        let (parents, leaf) = match relative.rsplit_once('/') {
            Some((parents, leaf)) => (Some(parents), leaf),
            None => (None, relative),
        };
        if let Some(parents) = parents {
            for part in parents.split('/') {
                dir = dir.child(part, create)?;
            }
        }
        Ok((dir, leaf.to_owned()))
    }
    fn file_cstr_with_len(&self, leaf: &CStr, flags: i32) -> io::Result<(File, u64)> {
        let file = open_cstr(&self.0, leaf, flags)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(refuse("static app files must be regular files"));
        }
        Ok((file, meta.len()))
    }
    pub fn file(&self, leaf: &str, flags: i32) -> io::Result<File> {
        with_cstr(leaf, |c| self.file_cstr_with_len(c, flags).map(|(f, _)| f))
    }
    pub fn read(&self, leaf: &str) -> io::Result<Vec<u8>> {
        let (mut file, len) = with_cstr(leaf, |c| self.file_cstr_with_len(c, libc::O_RDONLY))?;
        let cap = usize::try_from(len).unwrap_or(0).min(16 * 1024 * 1024);
        let mut bytes = Vec::with_capacity(cap.saturating_add(1));
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    }
    /// Reads a regular file via this directory handle, failing closed if it exceeds `max_bytes`
    /// without allocating more than `max_bytes + 1` bytes (`LLP 1234` D2, `LLP 1238.001` D3).
    pub fn read_bounded(&self, leaf: &str, max_bytes: usize) -> io::Result<Vec<u8>> {
        let (file, len) = with_cstr(leaf, |c| self.file_cstr_with_len(c, libc::O_RDONLY))?;
        let limit = (max_bytes as u64).saturating_add(1);
        let cap = usize::try_from(len)
            .unwrap_or(max_bytes)
            .min(max_bytes)
            .min(16 * 1024 * 1024)
            + 1;
        let mut bytes = Vec::with_capacity(cap);
        file.take(limit).read_to_end(&mut bytes)?;
        if bytes.len() > max_bytes {
            return Err(refuse(format!(
                "file `{leaf}` exceeds {max_bytes}-byte read limit"
            )));
        }
        Ok(bytes)
    }
    pub fn names(&self) -> io::Result<Vec<String>> {
        let (names, _) = self.names_bounded(usize::MAX)?;
        Ok(names)
    }

    /// Enumerates up to `limit` direct child names via the retained directory handle,
    /// stopping `readdir` immediately once `limit` entries are collected (`LLP 1238.001` D3).
    /// Returns `(sorted_names, truncated)`.
    pub fn names_bounded(&self, limit: usize) -> io::Result<(Vec<String>, bool)> {
        let fd = open_cstr(&self.0, c".", libc::O_RDONLY | libc::O_DIRECTORY)?.into_raw_fd();
        // SAFETY: dup creates a new fd; fdopendir assumes its ownership.
        let stream = unsafe { libc::fdopendir(fd) };
        if stream.is_null() {
            unsafe { libc::close(fd) };
            return Err(io::Error::last_os_error());
        }
        struct Entries(*mut libc::DIR);
        impl Drop for Entries {
            fn drop(&mut self) {
                unsafe { libc::closedir(self.0) };
            }
        }
        let entries = Entries(stream);
        let mut names = Vec::new();
        let mut truncated = false;
        loop {
            // SAFETY: stream is owned and each name is copied before readdir advances.
            #[cfg(target_vendor = "apple")]
            let errno = unsafe { libc::__error() };
            #[cfg(target_os = "linux")]
            let errno = unsafe { libc::__errno_location() };
            #[cfg(target_os = "android")]
            let errno = unsafe { libc::__errno() };
            unsafe { *errno = 0 };
            let entry = unsafe { libc::readdir(entries.0) };
            if entry.is_null() {
                let code = unsafe { *errno };
                if code != 0 {
                    return Err(io::Error::from_raw_os_error(code));
                }
                break;
            }
            // SAFETY: readdir lends the name until the next call. On Apple platforms
            // d_namlen is its byte length excluding the trailing NUL.
            #[cfg(target_vendor = "apple")]
            let name_bytes = unsafe {
                let len = usize::from((*entry).d_namlen);
                std::slice::from_raw_parts((*entry).d_name.as_ptr().cast::<u8>(), len)
            };
            #[cfg(not(target_vendor = "apple"))]
            let name_bytes = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()).to_bytes() };
            let leaf = std::str::from_utf8(name_bytes).map_err(|_| refuse("non-UTF8 filename"))?;
            if leaf != "." && leaf != ".." {
                if names.len() >= limit {
                    truncated = true;
                    break;
                }
                if names.is_empty() {
                    names.reserve(limit.min(64));
                }
                names.push(leaf.to_owned());
            }
        }
        names.sort_unstable();
        Ok((names, truncated))
    }
    fn kind_cstr(&self, leaf: &CStr) -> io::Result<Kind> {
        let mut info = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: fstatat initializes info on success, without following links.
        checked(unsafe {
            libc::fstatat(
                self.0.as_raw_fd(),
                leaf.as_ptr(),
                info.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            )
        })?;
        let info = unsafe { info.assume_init() };
        if info.st_mode & libc::S_IFMT == libc::S_IFLNK {
            return Err(refuse(
                "static app files cannot be symlinks; root must be a real directory",
            ));
        }
        // Darwin's dev_t is signed 32-bit; Linux's is already u64.
        #[allow(clippy::unnecessary_cast)]
        let identity = (info.st_dev as u64, info.st_ino);
        Ok(Kind {
            directory: info.st_mode & libc::S_IFMT == libc::S_IFDIR,
            regular: info.st_mode & libc::S_IFMT == libc::S_IFREG,
            len: u64::try_from(info.st_size).map_err(|_| refuse("invalid file size"))?,
            identity,
        })
    }
    pub fn kind(&self, leaf: &str) -> io::Result<Kind> {
        with_cstr(leaf, |c| self.kind_cstr(c))
    }
    pub fn unlink(&self, leaf: &str) -> io::Result<()> {
        with_cstr(leaf, |c| {
            checked(unsafe { libc::unlinkat(self.0.as_raw_fd(), c.as_ptr(), 0) })?;
            Ok(())
        })
    }
    pub fn remove_dir(&self, leaf: &str) -> io::Result<()> {
        with_cstr(leaf, |c| {
            // SAFETY: the parent is owned and leaf is NUL terminated.
            checked(unsafe { libc::unlinkat(self.0.as_raw_fd(), c.as_ptr(), libc::AT_REMOVEDIR) })?;
            Ok(())
        })
    }
    pub fn link(&self, from: &str, to: &str) -> io::Result<()> {
        let parent = self.0.as_raw_fd();
        with_cstr(from, |from| {
            with_cstr(to, |to| {
                // SAFETY: this directory and both names remain live throughout the call.
                checked(unsafe { libc::linkat(parent, from.as_ptr(), parent, to.as_ptr(), 0) })?;
                Ok(())
            })
        })
    }
    pub fn rename(&self, from: &str, target: &Self, to: &str) -> io::Result<()> {
        with_cstr(from, |from| {
            with_cstr(to, |to| {
                // SAFETY: both directories and both names remain live throughout the call.
                checked(unsafe {
                    libc::renameat(
                        self.0.as_raw_fd(),
                        from.as_ptr(),
                        target.0.as_raw_fd(),
                        to.as_ptr(),
                    )
                })?;
                Ok(())
            })
        })
    }
    pub fn write(
        &self,
        leaf: &str,
        bytes: &[u8],
        immutable: bool,
        token: &str,
    ) -> io::Result<&'static str> {
        self.write_checked(leaf, bytes, immutable, token, || Ok(()))
    }
    pub fn write_checked(
        &self,
        leaf: &str,
        bytes: &[u8],
        immutable: bool,
        token: &str,
        before_commit: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<&'static str> {
        self.write_with_sync(leaf, bytes, immutable, token, before_commit, true)
    }
    /// Immutable development-cache writes retain complete-file visibility,
    /// but do not promise recovery after a machine crash or power loss.
    pub fn write_cached(
        &self,
        leaf: &str,
        bytes: &[u8],
        token: &str,
        before_commit: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<&'static str> {
        self.write_with_sync(leaf, bytes, true, token, before_commit, false)
    }
    fn write_with_sync(
        &self,
        leaf: &str,
        bytes: &[u8],
        immutable: bool,
        token: &str,
        before_commit: impl FnOnce() -> io::Result<()>,
        synchronize: bool,
    ) -> io::Result<&'static str> {
        with_cstr(leaf, |to| {
            match self.kind_cstr(to) {
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            if token.len() != 48 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(refuse("invalid temporary-file token"));
            }
            let mut temp_buf = [0u8; 80];
            write!(&mut temp_buf[..], ".tmp-{}-{token}\0", std::process::id())?;
            let from = CStr::from_bytes_until_nul(&temp_buf).expect("terminated temporary name");
            let (mut file, _) =
                self.file_cstr_with_len(from, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL)?;
            let result = (|| {
                file.write_all(bytes)?;
                if synchronize {
                    file.sync_all()?;
                }
                before_commit()?;
                match self.kind_cstr(to) {
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
                if immutable {
                    let linked = unsafe {
                        libc::linkat(
                            self.0.as_raw_fd(),
                            from.as_ptr(),
                            self.0.as_raw_fd(),
                            to.as_ptr(),
                            0,
                        )
                    };
                    if linked < 0 {
                        if io::Error::last_os_error().raw_os_error() == Some(libc::EEXIST)
                            && self.read(leaf)? == bytes
                        {
                            return Ok("present");
                        }
                        return Err(refuse("immutable file exists with other bytes"));
                    }
                } else {
                    checked(unsafe {
                        libc::renameat(
                            self.0.as_raw_fd(),
                            from.as_ptr(),
                            self.0.as_raw_fd(),
                            to.as_ptr(),
                        )
                    })?;
                }
                if synchronize {
                    self.0.sync_all()?;
                }
                Ok("written")
            })();
            // SAFETY: the directory and terminated temporary name are still live.
            let _ = unsafe { libc::unlinkat(self.0.as_raw_fd(), from.as_ptr(), 0) };
            result
        })
    }
}

#[cfg(test)]
mod bounded_tests {
    use super::*;

    #[test]
    fn names_bounded_stops_early_and_flags_truncation() {
        let base = std::env::temp_dir().join(format!("exact-fs-bounded-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        for name in [
            "a.contract",
            "b.contract",
            "c.contract",
            "d.contract",
            "e.contract",
        ] {
            std::fs::write(base.join(name), "view\n").unwrap();
        }
        let dir = Directory::root(base.to_str().unwrap(), false).unwrap();
        let (bounded, truncated) = dir.names_bounded(3).unwrap();
        assert_eq!(bounded.len(), 3);
        assert!(truncated, "limit 3 on 5 files must flag truncated");
        let (all, truncated_all) = dir.names_bounded(10).unwrap();
        assert_eq!(all.len(), 5);
        assert!(
            !truncated_all,
            "limit 10 on 5 files must not flag truncated"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn with_cstr_stack_heap_fallback_and_fs_fast_paths_hold() {
        assert_eq!(
            with_cstr("short.txt", |c| Ok(c.to_bytes().len())).unwrap(),
            9
        );
        let long = "a".repeat(300);
        assert_eq!(with_cstr(&long, |c| Ok(c.to_bytes().len())).unwrap(), 300);
        assert!(with_cstr("bad\0name", |_| Ok(())).is_err());

        let base = std::env::temp_dir().join(format!("exact-fs-fast-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let dir = Directory::root(base.to_str().unwrap(), false).unwrap();

        let tok1 = "0123456789abcdef0123456789abcdef0123456789abcdef";
        let tok2 = "fedcba9876543210fedcba9876543210fedcba9876543210";
        assert_eq!(
            dir.write_cached("item.bin", b"hello world", tok1, || Ok(()))
                .unwrap(),
            "written"
        );
        let kind = dir.kind("item.bin").unwrap();
        assert!(kind.regular && kind.len == 11);
        assert_eq!(dir.read_bounded("item.bin", 11).unwrap(), b"hello world");
        assert!(dir.read_bounded("item.bin", 10).is_err());

        let (parent, name) = dir.parent("sub/item.bin", true).unwrap();
        assert_eq!(name, "item.bin");
        assert_eq!(
            parent
                .write_cached(&name, b"nested", tok2, || Ok(()))
                .unwrap(),
            "written"
        );
        assert_eq!(parent.read(&name).unwrap(), b"nested");

        let _ = std::fs::remove_dir_all(&base);
    }
}
