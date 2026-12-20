use super::*;
use exact_windows_form::Form;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows_core::HSTRING;

pub(super) unsafe fn menu(hwnd: HWND) -> Result<()> {
    use windows_core::Owned;
    let bar = Owned::new(CreateMenu()?);
    let file = Owned::new(CreatePopupMenu()?);
    for (key, label) in [
        (VK_O, w!("&Open…\tCtrl+O")),
        (VK_S, w!("&Save\tCtrl+S")),
        (VK_W, w!("&Close\tCtrl+W")),
    ] {
        AppendMenuW(*file, MF_STRING, key.0.into(), label)?;
    }
    AppendMenuW(*bar, MF_POPUP, file.0 as usize, w!("&File"))?;
    std::mem::forget(file); // The bar now owns the submenu.
    SetMenu(hwnd, Some(*bar))?;
    std::mem::forget(bar); // The window destroys the bar.
    Ok(())
}

impl Window {
    pub(super) unsafe fn document_key(&self, msg: &MSG) -> Result<bool> {
        let key = VIRTUAL_KEY(msg.wParam.0 as u16);
        if msg.message != WM_KEYDOWN
            || !matches!(key, VK_O | VK_W)
            || GetKeyState(VK_CONTROL.0.into()) >= 0
            || GetKeyState(VK_SHIFT.0.into()) < 0
            || GetKeyState(VK_MENU.0.into()) < 0
        {
            return Ok(false);
        }
        if msg.lParam.0 & (1 << 30) == 0 {
            self.document_command(key)?;
        }
        Ok(true)
    }

    pub(super) unsafe fn document_command(&self, key: VIRTUAL_KEY) -> Result<()> {
        if self.closing() {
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
        } else if key == VK_O && field.prepare_command(self)? && !self.closing() {
            // An independent picker leaves the current window's save and recovery loop live.
            let open =
                std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn());
            if let Err(error) = open {
                MessageBoxW(
                    Some(self.hwnd),
                    &HSTRING::from(error.to_string()),
                    w!("Could not open the file picker"),
                    MB_OK | MB_ICONWARNING,
                );
            }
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
    closing: bool,
}

impl Saves {
    pub fn open(form: &mut Form, file: Option<PathBuf>) -> std::result::Result<Self, String> {
        let mut saves = Self {
            name: None,
            deadline: None,
            failed: false,
            notice: None,
        };
        if let Some(path) = file {
            form.bind_document(&path)?;
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            saves.notice = Some(Notice {
                title: name.clone(),
                error: None,
                closing: false,
            });
            saves.name = Some(name);
        }
        Ok(saves)
    }

    pub fn changed(&mut self) {
        if let Some(name) = &self.name {
            if self.deadline.is_none() && !self.failed {
                // Bound the first unsaved edit even if typing never pauses.
                self.deadline = Some(Instant::now() + Duration::from_millis(400));
                self.notice = Some(Notice {
                    title: format!("• {name}"),
                    error: None,
                    closing: false,
                });
            }
        }
    }

    pub fn wait(&self) -> Option<Duration> {
        self.deadline
            .map(|when| when.saturating_duration_since(Instant::now()))
    }

    pub fn checkpoint(&mut self, form: &mut Form) {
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
            self.report(form.save_document().err(), closing);
        }
    }

    pub(super) fn recover(&mut self, form: &mut Form, path: &Path) {
        if !self.failed {
            return;
        }
        match form.save_document_as(path) {
            Ok(()) => {
                self.name = Some(path.file_name().unwrap().to_string_lossy().into_owned());
                self.report(None, false);
            }
            Err(error) => self.report(Some(format!("{}: {error}", path.display())), false),
        }
    }

    fn report(&mut self, error: Option<String>, closing: bool) {
        let Some(name) = &self.name else { return };
        self.deadline = None;
        self.failed = error.is_some();
        let title = if self.failed {
            format!("Unsaved · {name}")
        } else {
            name.clone()
        };
        self.notice = Some(Notice {
            title,
            error,
            closing,
        });
    }
}

impl Notice {
    pub unsafe fn show(&self, window: &Window) -> Result<()> {
        SetWindowTextW(window.hwnd, &HSTRING::from(self.title.as_str()))?;
        let Some(error) = &self.error else {
            return Ok(());
        };
        if self.closing {
            window.shutdown.set(Shutdown::Open);
            let message = format!("{error}\n\nChoose No to keep editing. Press Ctrl+S to retry or choose a new name if saving fails again.\n\nDiscard unsaved edits and close?");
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
            let message = format!("{error}\n\nAutomatic saving has stopped. Choose No to keep editing and Ctrl+S to retry.\n\nSave under a new name and continue editing the new file?");
            if MessageBoxW(
                Some(window.hwnd),
                &HSTRING::from(message),
                w!("Could not save"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
            ) == IDYES
            {
                match crate::files::save_as(window.hwnd) {
                    Ok(Some(path)) => window.post(Event::SaveAs(path))?,
                    Ok(None) => (),
                    Err(error) => {
                        MessageBoxW(
                            Some(window.hwnd),
                            &HSTRING::from(error.as_str()),
                            w!("Could not choose a file"),
                            MB_OK | MB_ICONWARNING,
                        );
                    }
                }
            }
        }
        Ok(())
    }
}
