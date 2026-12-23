//! One file per fixed form. Only the engine worker reads or writes it.
use super::*;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub const LIMIT: u64 = 16 << 20;
const BOM: &str = "\u{feff}";

pub(super) struct FileSession {
    path: PathBuf,
    _lease: File,
    original: Option<Arc<str>>,
    signature: bool,
    saved: u64,
}

fn read(path: &Path) -> io::Result<Option<String>> {
    let info = match fs::symlink_metadata(path) {
        Ok(info) => info,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !info.is_file() || info.len() > LIMIT {
        return Err(io::Error::other(
            "Choose a regular Markdown file up to 16 MiB.",
        ));
    }
    body(File::open(path)?, LIMIT).map(Some)
}

fn body(file: impl Read, limit: u64) -> io::Result<String> {
    let mut text = String::new();
    file.take(limit + 1).read_to_string(&mut text)?;
    if text.len() as u64 > limit || text.contains('\0') {
        return Err(io::Error::other(
            "Use UTF-8 text without nulls within the file size limit.",
        ));
    }
    Ok(text)
}

/// A read-only disk snapshot. Keep the handle so a replacement cannot
/// reuse the same file identifier while the reader considers the results.
#[cfg(feature = "note-search")]
pub struct SelectedNote {
    path: PathBuf,
    file: File,
    source: String,
}

#[cfg(feature = "note-search")]
impl SelectedNote {
    pub fn read(path: &Path) -> io::Result<Self> {
        Self::snapshot(path, Self::open(path)?)
    }

    fn open(path: &Path) -> io::Result<File> {
        if !markdown(path) {
            return Err(io::Error::other("Choose an existing Markdown file."));
        }
        #[cfg(windows)]
        let open = exact_fs::documents::open_local_file;
        #[cfg(not(windows))]
        let open = File::open;
        open(path)
    }

    pub const SEARCH_BYTES: u64 = 16 * 1024;

    pub fn snapshot(path: &Path, file: File) -> io::Result<Self> {
        Self::capture(path, file, Self::SEARCH_BYTES)
    }

    pub fn for_edit(path: &Path, file: File) -> io::Result<Self> {
        if file.metadata()?.len() > LIMIT {
            return Err(io::Error::other("Choose a note up to 16 MiB."));
        }
        Self::capture(path, file, LIMIT)
    }

    fn capture(path: &Path, file: File, limit: u64) -> io::Result<Self> {
        let source = body(&file, limit)?;
        Ok(Self {
            path: path.into(),
            file,
            source,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn text(&self) -> &str {
        self.source.strip_prefix(BOM).unwrap_or(&self.source)
    }

    fn verified_source(&self) -> io::Result<String> {
        let current = Self::open(&self.path)?;
        #[cfg(windows)]
        let same = exact_fs::documents::same_local_file(&self.file, &current)?;
        #[cfg(unix)]
        let same = {
            use std::os::unix::fs::MetadataExt;
            let a = self.file.metadata()?;
            let b = current.metadata()?;
            (a.dev(), a.ino()) == (b.dev(), b.ino())
        };
        let bytes = self.source.len() as u64;
        if same && current.metadata()?.len() == bytes {
            let text = body(current, bytes)?;
            if text == self.source {
                return Ok(text);
            }
        }
        Err(io::Error::other(
            "The note changed. Search again before editing.",
        ))
    }

    fn reopen(&self) -> io::Result<FileSession> {
        // A stale choice must fail before creating a sidecar. Check again under the lease.
        self.verified_source()?;
        let mut session = FileSession::acquire(&self.path)?;
        session.load(&self.verified_source()?);
        Ok(session)
    }
}

fn markdown(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("md"))
}

// Both siblings can be visible to a folder search during a save.
pub(super) fn draft(parent: &Path) -> io::Result<tempfile::NamedTempFile> {
    tempfile::Builder::new()
        .prefix("Draft-")
        .suffix(".md.pending")
        .tempfile_in(parent)
}

#[cfg(any(windows, all(test, feature = "note-search")))]
pub(super) fn displaced(stage: &Path) -> PathBuf {
    stage.with_extension("previous")
}

impl FileSession {
    fn acquire(path: &Path) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        if !markdown(&path) {
            return Err(io::Error::other("Choose a Markdown file ending in .md."));
        }
        let mut lock = path.as_os_str().to_owned();
        lock.push(".exact-lock");
        let lease = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock)?;
        lease
            .try_lock()
            .map_err(|_| io::Error::other("This note is open in another window."))?;
        Ok(Self {
            path,
            original: None,
            signature: false,
            _lease: lease,
            saved: 0,
        })
    }

    fn create(path: &Path, text: &str, revision: u64, signature: bool) -> io::Result<Self> {
        if path.try_exists()? {
            return Err(io::Error::other(
                "Choose a new name. That file already exists.",
            ));
        }
        let mut file = Self::acquire(path)?;
        file.signature = signature;
        file.save(text, revision)?;
        if !file.unchanged(&file.path)? {
            return Err(io::Error::other(
                "Check the new file. The editor could not verify the saved text.",
            ));
        }
        Ok(file)
    }

    fn load(&mut self, raw: &str) {
        self.signature = raw.starts_with(BOM);
        self.original = Some(Arc::from(raw.strip_prefix(BOM).unwrap_or(raw)));
    }

    fn prefix(&self, text: &str) -> &'static str {
        // Protect a literal leading U+FEFF only while present. Undo must
        // still fit an originally unsigned file at the byte limit.
        if self.signature || text.starts_with(BOM) {
            BOM
        } else {
            ""
        }
    }

    fn unchanged(&self, path: &Path) -> io::Result<bool> {
        Ok(match (read(path)?, self.original.as_deref()) {
            (None, None) => true,
            (Some(raw), Some(text)) => raw.strip_prefix(self.prefix(text)) == Some(text),
            _ => false,
        })
    }

    fn save(&mut self, text: &str, revision: u64) -> io::Result<()> {
        if self.saved == revision && self.original.is_some() {
            return Ok(());
        }
        let prefix = self.prefix(text);
        if (text.len() + prefix.len()) as u64 > LIMIT || text.contains('\0') {
            return Err(io::Error::other(
                "The note needs UTF-8 text up to 16 MiB without nulls.",
            ));
        }
        let parent = self.path.parent().unwrap();
        let mut stage = draft(parent)?;
        stage.write_all(prefix.as_bytes())?;
        stage.write_all(text.as_bytes())?;
        stage.as_file().sync_all()?;
        let stage = stage.into_temp_path();
        if !self.unchanged(&self.path)? {
            return Err(io::Error::other("The file changed outside this window."));
        }
        if self.original.is_some() {
            replace(stage, self)?;
        } else {
            stage.persist_noclobber(&self.path).map_err(|e| e.error)?;
        }
        self.original = Some(Arc::from(text));
        self.saved = revision;
        Ok(())
    }
}

// Keep the version actually displaced by Windows if a writer won the race
// after the last comparison. Never discard it on an uncertain outcome.
#[cfg(windows)]
fn replace(stage: tempfile::TempPath, file: &FileSession) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::ReplaceFileW;
    use windows_core::HSTRING;
    let backup = displaced(&stage);
    unsafe {
        ReplaceFileW(
            &HSTRING::from(file.path.as_path()),
            &HSTRING::from(stage.as_ref() as &Path),
            &HSTRING::from(backup.as_path()),
            Default::default(),
            None,
            None,
        )?;
    }
    if !file.unchanged(&backup)? {
        return Err(io::Error::other(format!(
            "Another edit is preserved in {}. Copy it to a new .md name to read it.",
            backup.display()
        )));
    }
    fs::remove_file(backup)
}

#[cfg(not(windows))]
fn replace(stage: tempfile::TempPath, file: &FileSession) -> io::Result<()> {
    stage.persist(&file.path).map_err(|e| e.error)
}

enum Source<'a> {
    Open(&'a Path),
    New(&'a Path),
    #[cfg(feature = "note-search")]
    Selected(&'a SelectedNote),
}

impl Form {
    /// Bind before presentation so no open text store can lose an edit.
    pub fn bind_document(&mut self, path: &Path) -> Result<(), String> {
        self.start_document(Source::Open(path))
    }

    /// Publish an empty file under an unused name and retain its lease for editing.
    pub fn create_document(&mut self, path: &Path) -> Result<(), String> {
        self.start_document(Source::New(path))
    }

    #[cfg(feature = "note-search")]
    pub fn bind_selected(&mut self, note: &SelectedNote) -> Result<(), String> {
        self.start_document(Source::Selected(note))
    }

    fn start_document(&mut self, source: Source<'_>) -> Result<(), String> {
        let listed = self.listed().next().is_some();
        let [field] = self.fields.as_mut_slice() else {
            return Err("Give the document one editable textarea.".into());
        };
        let node = field.field.node;
        if self.document.is_some()
            || self.shown.is_some()
            || self.conditional
            || listed
            || !self.buttons.is_empty()
            || !field.multiline
            || field.read_only
            || self.host.companion().nodes[&node]
                .preferences
                .as_ref()
                .is_some_and(|p| p.max_length.is_some())
        {
            return Err(
                "Open a fixed document with one unrestricted textarea before drawing.".into(),
            );
        }
        let path = match source {
            Source::Open(path) | Source::New(path) => path,
            #[cfg(feature = "note-search")]
            Source::Selected(note) => note.path(),
        };
        let explain = |e: io::Error| format!("{}: {e}", path.display());
        let file = match source {
            Source::New(_) => {
                FileSession::create(path, "", field.accepted, false).map_err(explain)?
            }
            Source::Open(_) => {
                let mut file = FileSession::acquire(path).map_err(explain)?;
                if let Some(raw) = read(&file.path).map_err(explain)? {
                    file.load(&raw);
                }
                file
            }
            #[cfg(feature = "note-search")]
            Source::Selected(note) => note.reopen().map_err(explain)?,
        };
        let body = file.original.clone().unwrap_or_default();
        self.host.enter(node, body.to_string())?;
        if self.host.field_text(node) != body.as_ref() {
            return Err("Could not load the document into its field.".into());
        }
        field.initial = body;
        self.document = Some(file);
        Ok(())
    }

    pub fn save_document(&mut self) -> Result<(), String> {
        let file = self.document.as_mut().ok_or("Open a document first.")?;
        let field = &self.fields[0];
        file.save(self.host.field_text(field.field.node), field.accepted)
            .map_err(|e| format!("{}: {e}", file.path.display()))
    }

    /// Move the open document to an unused name without remounting its field.
    pub fn save_document_as(&mut self, path: &Path) -> Result<(), String> {
        let current = self.document.as_mut().ok_or("Open a document first.")?;
        let field = &self.fields[0];
        *current = FileSession::create(
            path,
            self.host.field_text(field.field.node),
            field.accepted,
            current.signature,
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }
}
