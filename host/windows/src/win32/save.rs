use super::{copies, Input, Port, Targets};
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::{ERROR_CANCELLED, HWND},
        System::Com::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

pub(super) const PICK: u32 = WM_APP + 6;
pub(super) const FAILED: u32 = WM_APP + 7;

pub(crate) struct Job {
    path: PathBuf,
    ext: &'static str,
    text: String,
}

impl Job {
    pub(super) fn write(self, handle: usize, targets: &Targets) -> Result<(), String> {
        let result = copies::write_new(&self.path, self.ext, &self.text);
        let mut pending = targets.copies.lock().unwrap();
        if let Err(e) = result {
            pending.error = Some(format!(
                "{e}\n\nChoose a new name. Existing files cannot be replaced."
            ));
            drop(pending);
            if unsafe { super::PostMessageW(handle as _, FAILED, 0, 0) } == 0 {
                return Err(super::error("PostMessageW"));
            }
        } else {
            pending.busy = false;
        }
        Ok(())
    }
}

pub(super) unsafe fn handle(port: &Port, message: u32, foreground: bool) {
    let hwnd = HWND(port.hwnd);
    let state = &port.targets.copies;
    let warn = |error: String| {
        MessageBoxW(
            Some(hwnd),
            &HSTRING::from(error),
            w!("Could not save a copy"),
            MB_ICONERROR,
        );
    };
    if message == FAILED {
        let error = state.lock().unwrap().error.take();
        if let Some(error) = error {
            warn(error);
            state.lock().unwrap().busy = false;
        }
        return;
    }
    let Some((name, text)) = state.lock().unwrap().begin() else {
        return;
    };
    if foreground {
        let ext = copies::extension(&name).unwrap();
        match choose(hwnd, &name, ext) {
            Ok(Some(path)) if !state.lock().unwrap().closed => {
                let mut input = port.targets.capture(Input::Tick);
                input.save = Some(Box::new(Job { path, ext, text }));
                if port.tx.try_send(input).is_ok() {
                    return;
                }
                warn("The window is busy. Try saving again.".into());
            }
            Err(e) => warn(e.to_string()),
            _ => {}
        }
    }
    state.lock().unwrap().busy = false;
}

unsafe fn choose(hwnd: HWND, name: &str, ext: &str) -> windows::core::Result<Option<PathBuf>> {
    let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
    dialog.SetOptions(
        FOS_PATHMUSTEXIST
            | FOS_FORCEFILESYSTEM
            | FOS_NOTESTFILECREATE
            | FOS_DONTADDTORECENT
            | FOS_NOCHANGEDIR
            | FOS_NODEREFERENCELINKS,
    )?;
    dialog.SetTitle(w!("Save a copy under a new name"))?;
    let filter = HSTRING::from(format!("*.{ext}"));
    dialog.SetFileTypes(&[Common::COMDLG_FILTERSPEC {
        pszName: PCWSTR(filter.as_ptr()),
        pszSpec: PCWSTR(filter.as_ptr()),
    }])?;
    dialog.SetDefaultExtension(&HSTRING::from(ext))?;
    dialog.SetFileName(&HSTRING::from(name))?;
    if let Err(e) = dialog.Show(Some(hwnd)) {
        if e.code() == ERROR_CANCELLED.to_hresult() {
            return Ok(None);
        }
        return Err(e);
    }
    let text = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
    let path = OsString::from_wide(text.as_wide());
    CoTaskMemFree(Some(text.0.cast()));
    Ok(Some(path.into()))
}
