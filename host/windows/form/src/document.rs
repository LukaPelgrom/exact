//! One file per fixed form. Only the engine worker reads or writes it.
use super::*;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const LIMIT: u64 = 16 << 20;

pub(super) struct FileSession {
    path: PathBuf,
    _lease: File,
    original: Option<String>,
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
    let mut text = String::new();
    File::open(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT || text.contains('\0') {
        return Err(io::Error::other(
            "Use UTF-8 text up to 16 MiB without nulls.",
        ));
    }
    Ok(Some(text))
}

impl FileSession {
    fn acquire(path: &Path) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("md"))
        {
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
            _lease: lease,
            saved: 0,
        })
    }

    fn save(&mut self, text: &str, revision: u64) -> io::Result<()> {
        if self.saved == revision && self.original.is_some() {
            return Ok(());
        }
        if text.len() as u64 > LIMIT || text.contains('\0') {
            return Err(io::Error::other(
                "The note needs UTF-8 text up to 16 MiB without nulls.",
            ));
        }
        let parent = self.path.parent().unwrap();
        let mut stage = tempfile::Builder::new()
            .prefix("Draft-")
            .suffix(".md")
            .tempfile_in(parent)?;
        stage.write_all(text.as_bytes())?;
        stage.as_file().sync_all()?;
        let stage = stage.into_temp_path();
        if read(&self.path)? != self.original {
            return Err(io::Error::other("The file changed outside this window."));
        }
        if let Some(previous) = &self.original {
            replace(stage, &self.path, previous)?;
        } else {
            stage.persist_noclobber(&self.path).map_err(|e| e.error)?;
        }
        self.original = Some(text.to_owned());
        self.saved = revision;
        Ok(())
    }
}

// Keep the version actually displaced by Windows if a writer won the race
// after the last comparison. Never discard it on an uncertain outcome.
#[cfg(windows)]
fn replace(stage: tempfile::TempPath, path: &Path, previous: &str) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::ReplaceFileW;
    use windows_core::HSTRING;
    let backup = stage.with_extension("previous.md");
    unsafe {
        ReplaceFileW(
            &HSTRING::from(path),
            &HSTRING::from(stage.as_ref() as &Path),
            &HSTRING::from(backup.as_path()),
            Default::default(),
            None,
            None,
        )?;
    }
    if read(&backup)?.as_deref() != Some(previous) {
        return Err(io::Error::other(format!(
            "Another edit is preserved in {}.",
            backup.display()
        )));
    }
    fs::remove_file(backup)
}

#[cfg(not(windows))]
fn replace(stage: tempfile::TempPath, path: &Path, _: &str) -> io::Result<()> {
    stage.persist(path).map_err(|e| e.error)
}

impl Form {
    /// Bind before presentation so no open text store can lose an edit.
    pub fn bind_document(&mut self, path: &Path) -> Result<(), String> {
        let [field] = self.fields.as_mut_slice() else {
            return Err("Give the document one editable textarea.".into());
        };
        let node = field.field.node;
        if self.document.is_some()
            || self.shown.is_some()
            || self.conditional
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
        let explain = |e: io::Error| format!("{}: {e}", path.display());
        let mut file = FileSession::acquire(path).map_err(explain)?;
        file.original = read(&file.path).map_err(explain)?;
        let body = file.original.as_deref().unwrap_or_default();
        self.host.enter(node, body.to_owned())?;
        if self.host.field_text(node) != body {
            return Err("Could not load the document into its field.".into());
        }
        field.initial = Arc::from(body);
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
        if path.try_exists().map_err(|e| e.to_string())? {
            return Err("Choose a new name. That file already exists.".into());
        }
        let mut next = FileSession::acquire(path).map_err(|e| e.to_string())?;
        let field = &self.fields[0];
        next.save(self.host.field_text(field.field.node), field.accepted)
            .map_err(|e| e.to_string())?;
        if read(&next.path).ok().flatten() != next.original {
            return Err("Check the new file. The editor could not verify the saved text.".into());
        }
        *current = next;
        Ok(())
    }
}
