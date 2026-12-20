//! Create-only writes into well-known folders.
use super::*;

pub(super) fn atomic(dir: &File, target: &str, data: &[u8]) -> io::Result<()> {
    atomic_using(dir, target, data, rename)
}

pub(super) fn temporary_name() -> io::Result<[u8; 39]> {
    let mut bytes = [0; 16];
    crate::random_bytes(&mut bytes)?;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut buf = [0u8; 39];
    buf[..7].copy_from_slice(b".exact-");
    for (i, &b) in bytes.iter().enumerate() {
        buf[7 + i * 2] = HEX[(b >> 4) as usize];
        buf[8 + i * 2] = HEX[(b & 0xF) as usize];
    }
    Ok(buf)
}

fn atomic_using(
    dir: &File,
    target: &str,
    data: &[u8],
    publish: impl FnOnce(&File, &str, &File, &str) -> io::Result<()>,
) -> io::Result<()> {
    let buf = temporary_name()?;
    let temp = std::str::from_utf8(&buf).unwrap();
    let mut file = open_at(dir, temp, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL)?;
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        publish(dir, temp, dir, target)
    })();
    if result.is_err() {
        let _ = unlink(dir, temp, false);
        return result;
    }
    dir.sync_all()
}

fn rename_new(from: &File, source: &str, to: &File, target: &str) -> io::Result<()> {
    with_cstr(source, |source| {
        with_cstr(target, |target| {
            // SAFETY: both retained descriptors and terminated names live through the call.
            #[cfg(target_os = "macos")]
            let result = unsafe {
                libc::renameatx_np(
                    from.as_raw_fd(),
                    source.as_ptr(),
                    to.as_raw_fd(),
                    target.as_ptr(),
                    libc::RENAME_EXCL,
                )
            };
            #[cfg(target_os = "linux")]
            let result = unsafe {
                libc::renameat2(
                    from.as_raw_fd(),
                    source.as_ptr(),
                    to.as_raw_fd(),
                    target.as_ptr(),
                    libc::RENAME_NOREPLACE,
                )
            };
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            {
                let _ = (from, source, to, target);
                return Err(io::Error::from(io::ErrorKind::Unsupported));
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if result == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        })
    })
}

pub(crate) fn create_below(
    op: FsOp,
    path: Below<'_>,
    source: Option<File>,
    data: &[u8],
) -> Result<FsResult, FsError> {
    if op == FsOp::Mkdir {
        let mut dir = path.root.into_owned()?;
        for i in 0..path.parts.len() {
            let part = path.parts.get(i);
            with_cstr(part, |encoded| {
                // SAFETY: the retained parent and terminated component stay live.
                if unsafe { libc::mkdirat(dir.as_raw_fd(), encoded.as_ptr(), 0o700) } != 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                }
            })
            .map_err(io_error)?;
            dir = directory(&dir, part).map_err(io_error)?;
        }
        return Ok(FsResult::Done);
    }
    let (parent, leaf) = path.parent_ref()?;
    let parent = parent.as_file();
    if op == FsOp::AtomicWriteFile {
        atomic_using(parent, leaf, data, rename_new).map_err(io_error)?;
    } else {
        if let Some(source) = &source {
            if !source.metadata().map_err(io_error)?.is_file() {
                return Err(error("copy needs a regular file"));
            }
        }
        let mut file = open_at(parent, leaf, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL)
            .map_err(io_error)?;
        match source {
            Some(mut source) => {
                io::copy(&mut source, &mut file).map_err(io_error)?;
            }
            None => file.write_all(data).map_err(io_error)?,
        }
    }
    Ok(FsResult::Done)
}
