//! What a packaged app keeps on this computer (LLP 1271.004 D1 and D3).
//!
//! Each value is one file, replaced whole. A reader sees the old value or the
//! new one. There is no promise across a power failure.
use exact_core_plan::RootSettings;
use exact_plan::{Plan, SlotsId, Value};
use exact_windows::Record;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread::JoinHandle,
};

const LARGEST: usize = 256 * 1024;

/// An app's folder, which one process holds at a time.
pub struct Folder {
    path: PathBuf,
    _lock: fs::File,
}

impl Folder {
    /// The result is empty while another process of this app has the folder.
    pub fn open(path: PathBuf) -> Result<Option<Self>, String> {
        let state = |e: std::io::Error| format!("{}: {e}", path.display());
        fs::create_dir_all(&path).map_err(state)?;
        let mut options = fs::OpenOptions::new();
        let lock = options.create(true).truncate(false).write(true);
        let lock = lock.open(path.join("lock")).map_err(state)?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self { path, _lock: lock })),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => Err(state(e)),
        }
    }

    pub fn entry(self: &Arc<Self>, name: &str) -> Entry {
        Entry(self.path.join(name), self.clone())
    }
}

/// A file in the folder. The process holds the folder while a request that is
/// still running can write its entry.
pub struct Entry(PathBuf, #[allow(dead_code)] Arc<Folder>);

impl Record for Entry {
    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        read(&self.0)
    }

    fn write(&mut self, value: &[u8]) -> Result<(), String> {
        write(&self.0, value)
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let bytes = match fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        other => other.map_err(|e| format!("{}: {e}", path.display()))?,
    };
    match bytes.split_at_checked(32) {
        Some((digest, body)) if digest == &Sha256::digest(body)[..] => Ok(Some(body.into())),
        _ => Err(format!("{} is damaged", path.display())),
    }
}

fn write(path: &Path, value: &[u8]) -> Result<(), String> {
    replace(path, value).map_err(|e| format!("{}: {e}", path.display()))
}

/// The mutex guards everything that a panic could leave half changed.
impl std::panic::RefUnwindSafe for Settings {}

/// Finish a new file beside the old one, then take its place.
fn replace(path: &Path, value: &[u8]) -> std::io::Result<()> {
    let next = path.with_extension("new");
    let mut file = fs::File::create(&next)?;
    file.write_all(&Sha256::digest(value))?;
    file.write_all(value)?;
    file.sync_all()?;
    drop(file);
    fs::rename(next, path)
}

#[derive(Default)]
struct Pending {
    /// The newest value of each file that is not on disk yet.
    values: BTreeMap<PathBuf, Vec<u8>>,
    closed: bool,
}

/// The root's `persist` values. A worker writes them, so no action waits.
pub struct Settings {
    folder: PathBuf,
    queue: Arc<(Mutex<Pending>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl Settings {
    /// `report` hears about the first value that could not be kept.
    pub fn open(
        folder: &Folder,
        report: impl FnOnce(String) + Send + 'static,
    ) -> Result<Self, String> {
        let queue = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let shared = queue.clone();
        let work = move || {
            let (pending, ready) = &*shared;
            let mut report = Some(report);
            let mut state = pending.lock().unwrap();
            loop {
                let Some((path, value)) = state.values.pop_first() else {
                    if state.closed {
                        return;
                    }
                    state = ready.wait(state).unwrap();
                    continue;
                };
                drop(state);
                let kept = match value.len() > LARGEST {
                    true => Err("the value is larger than 256 KiB".into()),
                    false => write(&path, &value),
                };
                if let (Err(e), Some(report)) = (&kept, report.take_if(|_| kept.is_err())) {
                    report(e.clone());
                }
                state = pending.lock().unwrap();
            }
        };
        let worker = std::thread::Builder::new().name("exact-settings".into());
        Ok(Self {
            folder: folder.path.clone(),
            queue,
            worker: Some(worker.spawn(work).map_err(|e| e.to_string())?),
        })
    }

    /// A slot's name is Contract text. A hash of it is always a file name.
    fn path(&self, plan: &Plan, id: SlotsId) -> PathBuf {
        let digest = Sha256::digest(plan.str(plan.slot(id).name));
        let name: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
        self.folder.join(format!("{name}.value"))
    }
}

impl RootSettings for Settings {
    fn load(&self, plan: &Plan, id: SlotsId) -> Option<Value> {
        let path = self.path(plan, id);
        let waiting = self.queue.0.lock().unwrap().values.get(&path).cloned();
        let bytes = waiting.or_else(|| read(&path).ok()?)?;
        // The engine ignores a value of another type.
        Value::from_bytes(&bytes).ok()
    }

    fn save(&self, plan: &Plan, id: SlotsId, value: &Value) {
        let path = self.path(plan, id);
        let mut state = self.queue.0.lock().unwrap();
        state.values.insert(path, value.to_bytes());
        self.queue.1.notify_one();
    }
}

impl Drop for Settings {
    /// Finish every write before the process ends.
    fn drop(&mut self) {
        self.queue.0.lock().unwrap().closed = true;
        self.queue.1.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
