use super::*;
use exact_windows_form::Form;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use windows_core::HSTRING;

const SAVE_AS: VIRTUAL_KEY = VIRTUAL_KEY(0x100);
const FIND_NOTES: VIRTUAL_KEY = VIRTUAL_KEY(0x101);
const OPEN_FOLDER: VIRTUAL_KEY = VIRTUAL_KEY(0x102);

pub(super) unsafe fn menu(hwnd: HWND, markdown: bool) -> Result<()> {
    use windows_core::Owned;
    let bar = Owned::new(CreateMenu()?);
    let file = Owned::new(CreatePopupMenu()?);
    for (key, label) in [
        (VK_N, w!("&New…\tCtrl+N")),
        (VK_O, w!("&Open…\tCtrl+O")),
        #[cfg(feature = "note-search")]
        (OPEN_FOLDER, w!("Open notes &folder…\tCtrl+Shift+O")),
        (VK_S, w!("&Save\tCtrl+S")),
        (SAVE_AS, w!("Save &As…\tCtrl+Shift+S")),
        (VK_W, w!("&Close\tCtrl+W")),
    ] {
        AppendMenuW(*file, MF_STRING, key.0.into(), label)?;
    }
    AppendMenuW(*bar, MF_POPUP, file.0 as usize, w!("&File"))?;
    std::mem::forget(file); // The bar now owns the submenu.
    if markdown {
        let format = Owned::new(CreatePopupMenu()?);
        for (id, label) in Control::markdown_commands() {
            AppendMenuW(*format, MF_STRING, id as usize, label)?;
        }
        AppendMenuW(*bar, MF_POPUP, format.0 as usize, w!("F&ormat"))?;
        std::mem::forget(format);
    }
    let search = Owned::new(CreatePopupMenu()?);
    for (key, label) in [
        (VK_F, w!("&Find…\tCtrl+F")),
        #[cfg(feature = "note-search")]
        (FIND_NOTES, w!("Find in &notes…\tCtrl+Shift+F")),
        (VK_H, w!("&Replace…\tCtrl+H")),
    ] {
        AppendMenuW(*search, MF_STRING, key.0.into(), label)?;
    }
    if markdown {
        for (key, label) in [
            (VK_G, w!("&Go to heading…\tCtrl+G")),
            (VK_NEXT, w!("&Next heading\tCtrl+Page Down")),
            (VK_PRIOR, w!("&Previous heading\tCtrl+Page Up")),
        ] {
            AppendMenuW(*search, MF_STRING, key.0.into(), label)?;
        }
    }
    AppendMenuW(*bar, MF_POPUP, search.0 as usize, w!("&Search"))?;
    std::mem::forget(search);
    SetMenu(hwnd, Some(*bar))?;
    std::mem::forget(bar); // The window destroys the bar.
    Ok(())
}

pub(super) unsafe fn jump(field: &Control, at: usize) -> Result<()> {
    let store = field.store();
    store.select_span(at..at)?;
    store.reveal_span(at..at, true)?;
    InvalidateRect(Some(field.hwnd), None, false).ok()
}

impl Window {
    pub(super) unsafe fn prepare_format(&self, popup: HMENU) -> Result<()> {
        self.format_target.set(None);
        if popup.is_invalid() || popup != GetSubMenu(GetMenu(self.hwnd), 1) {
            return Ok(());
        }
        let mut enabled = MF_GRAYED;
        if let Some(field) = self.field(GetFocus()) {
            if !self.closing() && field.prepare_command(self)? {
                let store = field.store();
                if !store.is_read_only() && store.markdown()?.is_some() {
                    self.format_target.set(store.edit_target());
                    enabled = MF_ENABLED;
                }
            }
        }
        for (id, _) in Control::markdown_commands() {
            let _ = EnableMenuItem(popup, id, MF_BYCOMMAND | enabled);
        }
        Ok(())
    }

    pub(super) unsafe fn document_key(&self, msg: &MSG) -> Result<bool> {
        if msg.message != WM_KEYDOWN
            || GetKeyState(VK_CONTROL.0.into()) >= 0
            || GetKeyState(VK_MENU.0.into()) < 0
        {
            return Ok(false);
        }
        let key = VIRTUAL_KEY(msg.wParam.0 as u16);
        let key = match (key, GetKeyState(VK_SHIFT.0.into()) < 0) {
            (VK_N | VK_O | VK_W | VK_H | VK_G | VK_PRIOR | VK_NEXT, false) => key,
            (VK_S, true) => SAVE_AS,
            #[cfg(feature = "note-search")]
            (VK_F, true) => FIND_NOTES,
            #[cfg(feature = "note-search")]
            (VK_O, true) => OPEN_FOLDER,
            _ => return Ok(false),
        };
        if msg.lParam.0 & (1 << 30) == 0 {
            self.document_command(key)?;
        }
        Ok(true)
    }

    pub(super) unsafe fn document_command(&self, key: VIRTUAL_KEY) -> Result<()> {
        let target = self.format_target.take();
        if self.closing() || self.picker.active() {
            return Ok(());
        }
        if key == VK_W {
            self.request_close();
            return Ok(());
        }
        let Some(field) = self.field(GetFocus()) else {
            return Ok(());
        };
        if key == VK_S {
            self.save(&field, false)?;
        } else if key == SAVE_AS {
            self.picker.choose(self, Some(&field))?;
        } else if key == VK_F {
            self.find(&field, true, false, false)?;
        } else if key == VK_G {
            self.show_outline(&field)?;
        } else if matches!(key, VK_PRIOR | VK_NEXT) {
            use windows::Win32::System::Diagnostics::Debug::MessageBeep;
            if !field.prepare_command(self)? || self.closing() {
                return Ok(());
            }
            let store = field.store();
            let Some(md) = store.markdown()? else {
                return Ok(());
            };
            let Some(at) = md.heading_from(store.caret_offset(), key == VK_PRIOR) else {
                let _ = MessageBeep(MB_ICONINFORMATION);
                return Ok(());
            };
            jump(&field, at)?;
        } else if key == VK_H {
            if field.prepare_command(self)? && !self.closing() {
                self.find.get_or_init(Default::default).start(
                    self,
                    &field,
                    find::Action::Replace,
                )?;
            }
        } else if (matches!(key, VK_N | VK_O)
            || cfg!(feature = "note-search") && matches!(key, FIND_NOTES | OPEN_FOLDER))
            && field.prepare_command(self)?
            && !self.closing()
        {
            // An independent picker leaves the current window's save and recovery loop live.
            let arg = match key {
                VK_N => Some("--new"),
                #[cfg(feature = "note-search")]
                FIND_NOTES => Some("--find-notes"),
                #[cfg(feature = "note-search")]
                OPEN_FOLDER => Some("--notes-folder"),
                _ => None,
            };
            if let Err(error) = crate::files::open_window(arg.map(AsRef::as_ref)) {
                MessageBoxW(
                    Some(self.hwnd),
                    &HSTRING::from(error.to_string()),
                    w!("Could not open the file picker"),
                    MB_OK | MB_ICONWARNING,
                );
            }
        } else if let Some(target) = target {
            field.finish_input(self)?;
            field.format_selection(self, key.0.into(), target)?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Picker {
    active: Cell<bool>,
    deferred: Cell<Option<String>>,
}

impl Picker {
    pub(super) fn active(&self) -> bool {
        self.active.get()
    }

    unsafe fn choose(&self, window: &Window, field: Option<&Control>) -> Result<()> {
        if self.active.replace(true) {
            return Ok(());
        }
        let ready = match field {
            Some(field) => field.prepare_command(window)?,
            None => true,
        };
        if ready && !window.closing() {
            match crate::files::save_as(window.hwnd) {
                Ok(Some(path)) if !window.closing() => return window.post(Event::SaveAs(path)),
                Ok(_) => (),
                Err(error) => {
                    MessageBoxW(
                        Some(window.hwnd),
                        &HSTRING::from(error),
                        w!("Could not choose a file"),
                        MB_OK | MB_ICONWARNING,
                    );
                }
            }
        }
        self.active.set(false);
        if let Some(error) = self.deferred.take() {
            Notice::warn(window, &error);
        }
        Ok(())
    }
}

pub(super) struct Saves {
    name: Option<String>,
    deadline: Option<Instant>,
    failed: bool,
    pub notice: Option<Notice>,
}

pub(super) struct Notice {
    title: String,
    error: Option<String>,
    kind: Kind,
}

enum Kind {
    Save,
    SaveAs { retry: bool },
    Close,
}

impl Saves {
    pub fn open(
        form: &mut Form,
        file: Option<crate::files::Document>,
    ) -> std::result::Result<Self, String> {
        let mut saves = Self {
            name: None,
            deadline: None,
            failed: false,
            notice: None,
        };
        if let Some(file) = file {
            use crate::files::Document;
            let path = match file {
                Document::New(path) => {
                    form.create_document(&path)?;
                    path
                }
                Document::Open(path) => {
                    form.bind_document(&path)?;
                    path
                }
                #[cfg(feature = "note-search")]
                Document::Selected(note, _) => {
                    form.bind_selected(&note)?;
                    note.path().to_owned()
                }
                #[cfg(feature = "note-search")]
                Document::Named(names, choice) => {
                    let note = names.choose(&choice).map_err(|_| {
                        "Cannot open this entry. Choose a local UTF-8 Markdown file up to 16 MiB."
                    })?;
                    form.bind_selected(&note)?;
                    note.path().to_owned()
                }
            };
            saves.name = Some(path.file_name().unwrap().to_string_lossy().into_owned());
            saves.report(None, Kind::Save);
        }
        Ok(saves)
    }

    pub fn changed(&mut self) {
        if self.name.is_some() && self.deadline.is_none() && !self.failed {
            // Bound the first unsaved edit even if typing never pauses.
            self.deadline = Some(Instant::now() + Duration::from_millis(400));
            self.report(None, Kind::Save);
        }
    }

    pub fn expedite(&mut self) {
        self.deadline = self.deadline.map(|_| Instant::now());
    }

    pub fn wait(&self) -> Option<Duration> {
        self.deadline
            .map(|when| when.saturating_duration_since(Instant::now()))
    }

    pub fn checkpoint(&mut self, form: &mut Form) {
        // Publish a failed Save As before retrying an overdue original.
        if self
            .notice
            .as_ref()
            .is_some_and(|n| matches!(n.kind, Kind::SaveAs { .. }))
        {
            return;
        }
        if self.wait() == Some(Duration::ZERO) {
            self.write(form, false);
        }
    }

    pub fn close(&mut self, form: &mut Form) -> bool {
        self.write(form, true);
        !self.failed
    }

    pub(super) fn write(&mut self, form: &mut Form, closing: bool) {
        if self.name.is_some() {
            self.deadline = None;
            let error = form.save_document().err();
            self.failed = error.is_some();
            self.report(error, if closing { Kind::Close } else { Kind::Save });
        }
    }

    pub(super) fn save_as(&mut self, form: &mut Form, path: &Path) {
        let error = form.save_document_as(path).err();
        if error.is_none() {
            self.name = Some(path.file_name().unwrap().to_string_lossy().into_owned());
            self.deadline = None;
            self.failed = false;
        }
        self.report(
            error.map(|e| format!("{}: {e}", path.display())),
            Kind::SaveAs { retry: self.failed },
        );
    }

    fn report(&mut self, mut error: Option<String>, kind: Kind) {
        let Some(name) = &self.name else { return };
        if let Some(message) = &mut error {
            if self.failed {
                message.push_str(&format!(
                    "\n\nAutomatic saving has stopped. Press Ctrl+S to retry saving {name}."
                ));
            } else {
                message.push_str(&format!("\n\nAutomatic saving continues in {name}."));
            }
        }
        let title = if self.failed {
            format!("Unsaved · {name}")
        } else if self.deadline.is_some() {
            format!("• {name}")
        } else {
            name.clone()
        };
        self.notice = Some(Notice { title, error, kind });
    }
}

impl Notice {
    unsafe fn warn(window: &Window, error: &str) {
        MessageBoxW(
            Some(window.hwnd),
            &HSTRING::from(error),
            w!("Could not save"),
            MB_OK | MB_ICONWARNING,
        );
    }

    pub unsafe fn show(&self, window: &Window) -> Result<()> {
        SetWindowTextW(window.hwnd, &HSTRING::from(self.title.as_str()))?;
        // The modal picker pumps messages. Keep the latest save result until
        // cancellation or the worker's ordered reply to Save As.
        if let Kind::SaveAs { retry } = self.kind {
            window.picker.active.set(false);
            window.picker.deferred.take();
            if !retry {
                if let Some(error) = &self.error {
                    Self::warn(window, error);
                }
                return Ok(());
            }
        } else if window.picker.active() && matches!(self.kind, Kind::Save) {
            window.picker.deferred.set(self.error.clone());
            return Ok(());
        }
        let Some(error) = &self.error else {
            return Ok(());
        };
        if matches!(self.kind, Kind::Close) {
            window.shutdown.set(Shutdown::Open);
            let message = format!(
                "{error}\n\nChoose No to keep editing.\n\nDiscard unsaved edits and close?"
            );
            if MessageBoxW(
                Some(window.hwnd),
                &HSTRING::from(message),
                w!("Could not save"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
            ) == IDYES
            {
                PostQuitMessage(0);
            }
        } else if !window.closing() {
            let message =
                format!("{error}\n\nSave under a new name and continue editing the new file?");
            if MessageBoxW(
                Some(window.hwnd),
                &HSTRING::from(message),
                w!("Could not save"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
            ) == IDYES
            {
                window.picker.choose(window, None)?;
            }
        }
        Ok(())
    }
}
