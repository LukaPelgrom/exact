//! Materialize an ordered file list on its first read. Receivers may
//! open the paths after the drag and the originating process have ended.
use super::{decode, Photos};
use std::{
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

const MIB: usize = 1024 * 1024;
const LIFETIME: Duration = Duration::from_secs(3600);

struct Item {
    name: String,
    bytes: Arc<[u8]>,
}

struct Published {
    paths: Vec<PathBuf>,
    _lease: File,
}

pub(super) struct Collection {
    items: Vec<Item>,
    total: usize,
    published: OnceLock<io::Result<Published>>,
}

fn filename(path: &str, title: &str) -> Option<String> {
    if title.trim().is_empty()
        || title.starts_with('.')
        || title.contains(['/', ':', '\\'])
        || title.chars().any(char::is_control)
    {
        return None;
    }
    let mut name = title.to_owned();
    if exact_linux_api::photos::mime(path) != exact_linux_api::photos::mime(title) {
        name.push('.');
        name.push_str(&path.rsplit_once('.')?.1.to_ascii_lowercase());
    }
    (name.len() <= 255).then_some(name)
}

impl Collection {
    pub fn read(paths: &str, names: &str, photos: &Photos) -> Option<Self> {
        let paths = decode(paths)?;
        let names = decode(names)?;
        if paths.is_empty() || paths.len() != names.len() {
            return None;
        }
        let mut items = Vec::new();
        let mut total = 0;
        for (path, title) in paths.iter().zip(&names) {
            let name = filename(path, title)?;
            let bytes = photos.get(path)?;
            total += bytes.len();
            if total > 64 * MIB {
                return None;
            }
            items.push(Item { name, bytes });
        }
        Some(Self {
            items,
            total,
            published: OnceLock::new(),
        })
    }

    pub fn paths(&self) -> Result<Vec<PathBuf>, String> {
        self.paths_in(&gtk4::glib::user_cache_dir().join("exact-transfers-v1"))
    }

    fn paths_in(&self, root: &Path) -> Result<Vec<PathBuf>, String> {
        self.published
            .get_or_init(|| self.stage(root))
            .as_ref()
            .map(|p| p.paths.clone())
            .map_err(|e| e.to_string())
    }

    fn stage(&self, root: &Path) -> io::Result<Published> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root)?;
        let info = root.symlink_metadata()?;
        if !info.is_dir()
            || info.mode() & 0o077 != 0
            || info.uid() != rustix::process::getuid().as_raw()
        {
            return Err(io::Error::other("expected a private transfer cache"));
        }
        let guard = File::open(root)?;
        guard.lock()?;
        room(root, self.total)?;
        let dir = tempfile::Builder::new()
            .prefix(&format!("drag-{}-", self.total))
            .tempdir_in(root)?;
        let lease = File::open(dir.path())?;
        lease.lock()?;
        let mut paths = Vec::new();
        for (index, item) in self.items.iter().enumerate() {
            // Independent directories also preserve equal basenames.
            let folder = dir.path().join(index.to_string());
            fs::DirBuilder::new().mode(0o700).create(&folder)?;
            let path = folder.join(&item.name);
            let mut file = File::options()
                .write(true)
                .create_new(true)
                .mode(0o400)
                .open(&path)?;
            file.write_all(&item.bytes)?;
            paths.push(path);
        }
        let _ = dir.keep();
        Ok(Published {
            paths,
            _lease: lease,
        })
    }
}

// Serialize reclamation and accounting across windows and app instances.
// The per-export lock outlives the directory lock and protects active reads.
fn room(root: &Path, mut bytes: usize) -> io::Result<()> {
    let mut count = 0;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(size) = name
            .to_str()
            .and_then(|s| s.strip_prefix("drag-"))
            .and_then(|s| s.split_once('-'))
            .and_then(|(size, _)| size.parse::<usize>().ok())
        else {
            continue;
        };
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let dir = File::open(entry.path())?;
        if dir
            .metadata()?
            .modified()?
            .elapsed()
            .is_ok_and(|t| t >= LIFETIME)
            && dir.try_lock().is_ok()
        {
            fs::remove_dir_all(entry.path())?;
        } else {
            bytes = bytes.saturating_add(size);
            count += 1;
        }
    }
    if count >= 128 || bytes > 256 * MIB {
        return Err(io::Error::other("Linux photo transfer cache is full"));
    }
    Ok(())
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
