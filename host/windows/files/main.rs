#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

use exact_fs::{run_with_context, DocumentLease, FsContext, FsOp, FsResult};
use exact_grants::GrantSet;
use exact_plan::{Plan, Value};
use exact_windows::{Answer, Calls, PicturePreview, Sources};
use std::{
    collections::HashMap,
    fs::File,
    path::Path,
    sync::{mpsc, Arc},
};

#[cfg(test)]
#[path = "../tests/files/folder.rs"]
mod tests;

const PAGE: usize = 128;
const TEXT_BYTES: usize = 12 * 1024;

fn plan() -> Result<Plan, String> {
    Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/files.plan")))
        .map_err(|e| format!("Cannot load Files: {e:?}"))
}

struct Folder {
    root: Arc<File>,
    name: String,
    grants: GrantSet,
    ids: HashMap<String, String>,
    files: HashMap<String, String>,
}

struct Entry {
    id: String,
    name: String,
    folder: bool,
    file: bool,
    size: u64,
}

struct Page {
    location: String,
    up: String,
    term: String,
    page: usize,
    total: usize,
    more: bool,
    entries: Vec<Entry>,
}

impl Page {
    fn value(self) -> Value {
        let rows = self
            .entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                Value::record(vec![
                    entry.id.into(),
                    entry.name.into(),
                    Value::Bool(entry.folder),
                    Value::Bool(entry.file),
                    Value::Number(entry.size as f64),
                    Value::Number(index as f64),
                ])
            })
            .collect();
        Value::record(vec![
            self.location.into(),
            self.up.into(),
            self.term.into(),
            Value::Number(self.page as f64),
            Value::Number(self.total as f64),
            Value::Bool(self.more),
            Value::list(rows),
        ])
    }
}

impl Folder {
    fn open(path: &Path) -> Result<Self, String> {
        #[cfg(windows)]
        let root = exact_fs::documents::open_local_directory(path)
            .map_err(|e| format!("Choose a local folder without links or junctions. {e}"))?;
        #[cfg(not(windows))]
        let root = File::open(path).map_err(|e| e.to_string())?;
        Self::from_root(path, root)
    }

    fn from_root(path: &Path, root: File) -> Result<Self, String> {
        if !root.metadata().map_err(|e| e.to_string())?.is_dir() {
            return Err("Choose a folder.".into());
        }
        Ok(Self {
            root: Arc::new(root),
            name: path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            grants: GrantSet::parse("fs.read doc:/1").map_err(|e| e.to_string())?,
            ids: HashMap::new(),
            files: HashMap::new(),
        })
    }

    fn query(&self, op: FsOp, relative: &str, limit: Option<usize>) -> Result<FsResult, String> {
        let lease = DocumentLease::directory(self.root.clone(), relative.to_owned(), Arc::new(()))
            .map_err(|e| e.to_string())?;
        let provider = move |_: &str, _| Ok(lease.clone());
        let mut context = FsContext::new(&self.grants);
        context.documents = Some(&provider);
        if let Some(limit) = limit {
            // The filesystem charges for the encoded byte result and its envelope.
            context.limits.bytes = limit.div_ceil(3) * 4 + 13;
        }
        run_with_context(&context, op, "doc:/1", None, None).map_err(|e| e.to_string())
    }

    fn read(&mut self, id: &str, page: usize, term: &str) -> Result<Page, String> {
        let relative = if id.is_empty() {
            ""
        } else {
            self.ids
                .get(id)
                .ok_or("Choose a folder from the current page.")?
                .as_str()
        };
        let FsResult::Names(mut names) = self.query(FsOp::ReadDir, relative, None)? else {
            return Err("Expected directory names.".into());
        };
        if !term.is_empty() {
            let needle = term.to_lowercase();
            names.retain(|name| name.to_lowercase().contains(&needle));
        }
        names.sort_by_cached_key(|s| s.to_lowercase());
        let total = names.len();
        let page = page.min(total.saturating_sub(1) / PAGE);
        let start = page * PAGE;
        let mut ids = HashMap::new();
        let mut files = HashMap::new();
        let prefix = getrandom::u64().map_err(|e| e.to_string())?;
        let up = if let Some((parent, _)) = relative.rsplit_once('/') {
            let up = format!("{prefix}-up");
            ids.insert(up.clone(), parent.to_string());
            up
        } else {
            String::new()
        };
        let mut location = self.name.clone();
        if !relative.is_empty() {
            ids.insert(id.to_owned(), relative.to_string());
            location.push_str("  /  ");
            location.push_str(&relative.replace('/', "  /  "));
        }
        let mut entries = Vec::new();
        for name in names.into_iter().skip(start).take(PAGE) {
            let child = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            let (folder, file, size) = match self.query(FsOp::Stat, &child, None) {
                Ok(FsResult::Stat(s)) => (s.is_directory, s.is_file, s.size),
                _ => (false, false, 0),
            };
            let key = format!("{prefix}-{}", entries.len());
            if folder {
                ids.insert(key.clone(), child);
            } else if file {
                files.insert(key.clone(), child);
            }
            entries.push(Entry {
                id: key,
                name,
                folder,
                file,
                size,
            });
        }
        self.ids = ids;
        self.files = files;
        Ok(Page {
            location,
            up,
            term: term.to_owned(),
            page,
            total,
            more: start + PAGE < total,
            entries,
        })
    }

    fn bytes(&self, id: &str, limit: usize) -> Result<Vec<u8>, String> {
        let child = self.files.get(id).ok_or("Select a file on this page.")?;
        let FsResult::Bytes(bytes) = self.query(FsOp::ReadFile, child, Some(limit))? else {
            return Err("Expected a file.".into());
        };
        if bytes.len() > limit {
            return Err("File exceeds the preview limit.".into());
        }
        Ok(bytes)
    }

    fn text(&self, id: &str) -> Result<String, String> {
        let text =
            String::from_utf8(self.bytes(id, TEXT_BYTES)?).map_err(|_| "Expected UTF-8 text.")?;
        if text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
        {
            return Err("Expected a small text file.".into());
        }
        Ok(text
            .strip_prefix('\u{feff}')
            .map(str::to_owned)
            .unwrap_or(text))
    }

    fn picture(&self, id: &str, preview: &PicturePreview) -> Result<Value, String> {
        preview.record(&self.bytes(id, 8 << 20)?)
    }

    fn worker(mut self) -> Result<DirectoryCalls, String> {
        let (send, recv) = mpsc::sync_channel::<(Request, Answer)>(2);
        let calls = DirectoryCalls(send, PicturePreview::default());
        let preview = calls.1.clone();
        std::thread::Builder::new()
            .name("Directory".into())
            .spawn(move || {
                for (request, answer) in recv {
                    let result = match request {
                        Request::Folder(key, page, term) => {
                            self.read(&key, page, &term).map(Page::value)
                        }
                        Request::Text(key) => self.text(&key).map(Value::from),
                        Request::Picture(key) => self.picture(&key, &preview),
                        Request::Thumbnails(keys) => {
                            preview.thumbnails(answer.key(), &keys, |id| self.bytes(id, 8 << 20))
                        }
                    };
                    answer.give(result);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(calls)
    }
}

enum Request {
    Folder(String, usize, String),
    Text(String),
    Picture(String),
    Thumbnails(Vec<String>),
}

struct DirectoryCalls(mpsc::SyncSender<(Request, Answer)>, PicturePreview);

impl Sources for DirectoryCalls {
    #[cfg(windows)]
    const OPEN_FOLDER: Option<fn(&Path) -> Result<(), String>> = Some(open_window);
    const SINGLE_INPUT: bool = true;
    const NAMES: &'static [&'static str] = &["folder", "fileText", "filePicture", "thumbnails"];
    const MANIFEST: Option<&'static str> = Some(include_str!("../../../apps/files/app.json"));

    fn preview(&self) -> Option<&PicturePreview> {
        Some(&self.1)
    }
}

impl Drop for DirectoryCalls {
    fn drop(&mut self) {
        self.1.cancel_thumbnails(None);
    }
}

impl Calls for DirectoryCalls {
    fn cancellable() -> bool {
        true
    }

    fn cancel(&mut self, key: u64) {
        self.1.cancel_thumbnails(Some(key));
    }

    fn call(&mut self, name: &str, args: &[Value], answer: Answer) {
        let key = args.first().and_then(Value::as_str);
        let request = match (name, key, args) {
            ("folder", Some(key), [_, Value::Number(page), term, Value::Number(_)])
                if *page >= 0. && page.fract() == 0. =>
            {
                let Some(term) = term.as_str().filter(|s| s.encode_utf16().count() <= 128) else {
                    return answer.give(Err("Expected a folder search term.".into()));
                };
                Request::Folder(key.to_owned(), *page as usize, term.to_owned())
            }
            ("fileText", Some(key), [_]) => Request::Text(key.to_owned()),
            ("filePicture", Some(key), [_]) => Request::Picture(key.to_owned()),
            ("thumbnails", _, [Value::List(ids)]) if (1..=4).contains(&ids.len()) => {
                let Some(keys) = ids
                    .iter()
                    .map(|id| id.as_str().map(str::to_owned))
                    .collect()
                else {
                    return answer.give(Err("Expected picture keys.".into()));
                };
                self.1.begin_thumbnails(answer.key());
                Request::Thumbnails(keys)
            }
            _ => return answer.give(Err("Invalid file or folder request.".into())),
        };
        use mpsc::TrySendError::{Disconnected, Full};
        match self.0.try_send((request, answer)) {
            Ok(()) => (),
            Err(Full((_, answer)) | Disconnected((_, answer))) => {
                answer.give(Err("The folder is busy. Try again.".into()));
            }
        }
    }
}

#[cfg(not(windows))]
fn main() -> Result<(), String> {
    Err("Run Files on Windows.".into())
}

#[cfg(windows)]
fn open_window(path: &Path) -> Result<(), String> {
    let root = exact_fs::documents::open_local_directory(path)
        .map_err(|_| "Choose a local folder without links or junctions.".to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
        .args(["--folder-handle", "-"])
        .stdin(root)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
fn inherited() -> Result<Folder, String> {
    use std::os::windows::io::{AsHandle, AsRawHandle};
    use windows::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{GetFinalPathNameByHandleW, FILE_NAME_OPENED},
    };
    let handle = std::io::stdin()
        .as_handle()
        .try_clone_to_owned()
        .map_err(|e| e.to_string())?;
    let root = File::from(handle);
    // The path only supplies the caption. Read through the selected handle.
    let mut path = vec![0; 32768];
    let size = unsafe {
        GetFinalPathNameByHandleW(HANDLE(root.as_raw_handle()), &mut path, FILE_NAME_OPENED)
    } as usize;
    if size == 0 || size >= path.len() {
        return Err("Cannot read the selected folder name.".into());
    }
    Folder::from_root(Path::new(&String::from_utf16_lossy(&path[..size])), root)
}

#[cfg(windows)]
fn launch() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let root = match args.next() {
        Some(path) if args.len() == 0 => path.into(),
        Some(flag)
            if flag == "--folder-handle" && args.len() == 1 && args.next().unwrap() == "-" =>
        {
            return exact_windows::run_with_calls(plan()?, inherited()?.worker()?);
        }
        Some(_) => return Err("Choose one folder at a time.".into()),
        None => match exact_windows::choose("Choose a folder to browse", None)
            .map_err(|e| e.to_string())?
            .pop()
        {
            Some(path) => path,
            None => return Ok(()),
        },
    };
    exact_windows::run_with_calls(plan()?, Folder::open(&root)?.worker()?)
}

#[cfg(windows)]
fn main() -> Result<(), String> {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    launch().inspect_err(|error| unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(error.as_str()),
            w!("Files"),
            MB_ICONERROR,
        );
    })
}
