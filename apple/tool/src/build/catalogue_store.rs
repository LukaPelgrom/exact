use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io,
    sync::Once,
};

pub(super) const MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 256;
const ARCHIVE: &str = "archive.a";
const CHECKSUM: &str = "sha256";

pub(super) struct Store {
    pub(super) root: PathBuf,
    bytes: u64,
    disabled: Once,
}

impl Store {
    pub(super) fn new(root: PathBuf, bytes: u64) -> Self {
        Self {
            root,
            bytes,
            disabled: Once::new(),
        }
    }

    pub(super) fn machine() -> Result<Self> {
        let root = if let Some(path) = std::env::var_os("EXACT_APPLE_CATALOGUE_CACHE") {
            PathBuf::from(path)
        } else {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let cache = if cfg!(target_os = "macos") {
                home.map(|path| path.join("Library/Caches"))
            } else {
                std::env::var_os("XDG_CACHE_HOME")
                    .map(PathBuf::from)
                    .filter(|path| path.is_absolute())
                    .or_else(|| home.map(|path| path.join(".cache")))
            };
            cache
                .ok_or("cannot locate the Apple catalogue store; set EXACT_APPLE_CATALOGUE_CACHE")?
                .join("exact3/apple-catalogue-v1")
        };
        reject_if!(!root.is_absolute() => "set EXACT_APPLE_CATALOGUE_CACHE to an absolute path");
        Ok(Self::new(root, MAX_BYTES))
    }

    // The stripe lock coalesces publishers of the same catalogue across worktrees.
    // The store lock protects individual archive reads and commits from eviction.
    pub(super) fn publication(&self, key: &str) -> Publication<'_> {
        let builder = self.attempt(|| {
            fs::create_dir_all(&self.root)?;
            lock(&build_lock(&self.root, key))
        });
        Publication {
            store: self,
            builder,
        }
    }

    #[cfg(test)]
    pub(super) fn restore(
        &self,
        key: &str,
        destination: &Path,
        build: impl FnOnce() -> Result<PathBuf>,
    ) -> Result<bool> {
        let publication = self.publication(key);
        let hit = publication.restore(key, destination, build)?;
        if !hit {
            publication.commit(key, destination)?;
        }
        Ok(hit)
    }

    fn attempt<T>(&self, work: impl FnOnce() -> io::Result<T>) -> Option<T> {
        return_if!(self.disabled.is_completed() => None);
        match work() {
            Ok(value) => Some(value),
            Err(error) => {
                self.disable(error);
                None
            }
        }
    }

    pub(super) fn disable(&self, reason: impl std::fmt::Display) {
        self.disabled.call_once(|| {
            eprintln!(
                "Apple catalogue store at {} bypassed: {reason}; using local builds",
                self.root.display()
            );
        });
    }

    fn read_entry(&self, entry: &Path, destination: &Path) -> io::Result<bool> {
        let _store = lock(&self.root.join("store.lock"))?;
        return_if!(!entry.try_exists()? => Ok(false));
        if check(entry)?.is_some() {
            transfer(&entry.join(ARCHIVE), destination)?;
            return Ok(true);
        }
        eprintln!(
            "Apple catalogue entry {} is corrupt; rebuilding it",
            entry.display()
        );
        Ok(false)
    }

    fn install(&self, entry: &Path, archive: &Path, checksum: &str) -> io::Result<()> {
        let size = fs::metadata(archive)?.len();
        return_if!(size > self.bytes => Ok(()));
        let pending = self.root.join(".pending");
        remove_if_present(&pending)?;
        fs::create_dir(&pending)?;
        let _cleanup = prebuilt::Building(pending.clone());
        let staged_archive = pending.join(ARCHIVE);
        transfer(archive, &staged_archive)?;
        let key = entry
            .file_name()
            .unwrap()
            .to_str()
            .ok_or_else(|| io::Error::other("invalid archive key"))?;
        fs::write(pending.join(CHECKSUM), format!("{key}\n{checksum}"))?;
        remove_if_present(entry)?;
        self.prune(size)?;
        fs::rename(&pending, entry)
    }

    fn prune(&self, incoming: u64) -> io::Result<()> {
        let mut size = incoming;
        let mut entries = Vec::new();
        for entry in self.root.read_dir()? {
            let entry = entry?;
            let name = entry.file_name();
            if name.len() != 64 || !name.as_encoded_bytes().iter().all(u8::is_ascii_hexdigit) {
                continue;
            }
            let path = entry.path();
            let bytes = match fs::metadata(path.join(ARCHIVE)) {
                Ok(file) => file.len(),
                Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
                Err(error) => return Err(error),
            };
            size += bytes;
            entries.push((entry.metadata()?.modified()?, path, bytes));
        }
        let mut count = entries.len() + 1;
        entries.sort_unstable();
        for (_, path, bytes) in entries {
            if size <= self.bytes && count <= MAX_ENTRIES {
                break;
            }
            fs::remove_dir_all(path)?;
            size -= bytes;
            count -= 1;
        }
        Ok(())
    }
}

pub(super) struct Publication<'a> {
    store: &'a Store,
    builder: Option<File>,
}

impl Publication<'_> {
    pub(super) fn restore(
        &self,
        key: &str,
        destination: &Path,
        build: impl FnOnce() -> Result<PathBuf>,
    ) -> Result<bool> {
        if self.builder.is_some()
            && self.store.attempt(|| {
                self.store
                    .read_entry(&self.store.root.join(key), destination)
            }) == Some(true)
        {
            return Ok(true);
        }
        build_into(destination, build)?;
        Ok(false)
    }

    pub(super) fn commit(&self, key: &str, archive: &Path) -> Result<()> {
        return_if!(self.builder.is_none() => Ok(()));
        let_or_return!(Some(_lock) = self
            .store
            .attempt(|| lock(&self.store.root.join("store.lock"))) => Ok(()));
        let entry = self.store.root.join(key);
        let_or_return!(Some(before) = self.store.attempt(|| check(&entry)) => Ok(()));
        let after = digest(archive).map_err(|error| {
            format!("check staged Apple archive {}: {error}", archive.display())
        })?;
        if let Some(before) = before {
            if before != after {
                let removal = remove_if_present(&entry)
                    .err()
                    .map_or_else(String::new, |error| {
                        format!("; cannot remove entry: {error}")
                    });
                return Err(format!(
                    "Apple archive key {key} differs for recipe {}: first {before}, second {after}{removal}; check the recipe's inputs and reproducibility",
                    archive.display()
                ).into());
            }
        } else {
            self.store
                .attempt(|| self.store.install(&entry, archive, &after));
        }
        Ok(())
    }
}

pub(super) fn activate_catalogue(pending: &Path, publication: &Path) -> Result<()> {
    fs::rename(pending, publication).map_err(|error| {
        format!("publish Apple catalogue {}: {error}", publication.display()).into()
    })
}

pub(super) fn build_into(
    destination: &Path,
    build: impl FnOnce() -> Result<PathBuf>,
) -> Result<()> {
    let archive = build()?;
    transfer(&archive, destination).map_err(|error| {
        format!("write catalogue archive {}: {error}", destination.display()).into()
    })
}

fn check(entry: &Path) -> io::Result<Option<String>> {
    let read = || -> io::Result<_> {
        let record = fs::read(entry.join(CHECKSUM))?;
        let mut fields = record.splitn(2, |&byte| byte == b'\n');
        let key = entry.file_name().unwrap().as_encoded_bytes();
        return_if!(fields.next() != Some(key) => Ok(None));
        let actual = digest(&entry.join(ARCHIVE))?;
        Ok((fields.next() == Some(actual.as_bytes())).then_some(actual))
    };
    match read() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result,
    }
}

fn digest(path: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) fn build_lock(root: &Path, key: &str) -> PathBuf {
    root.join(format!("build-{}.lock", &key[..2]))
}

pub(super) fn lock(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

pub(super) fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub(super) fn transfer(source: &Path, destination: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        let source = CString::new(source.as_os_str().as_encoded_bytes())?;
        let destination = CString::new(destination.as_os_str().as_encoded_bytes())?;
        if unsafe { libc::clonefile(source.as_ptr(), destination.as_ptr(), 0) } == 0 {
            return Ok(());
        }
    }
    fs::copy(source, destination).map(drop)
}
