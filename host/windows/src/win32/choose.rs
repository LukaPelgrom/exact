use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    core::{Result, HSTRING, PCWSTR},
    Win32::{Foundation::ERROR_CANCELLED, System::Com::*, UI::Shell::*},
};

/// Choose one folder or several files matching a named filter. Cancel returns no paths.
pub fn choose(title: &str, files: Option<(&str, &str)>) -> Result<Vec<PathBuf>> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetTitle(&HSTRING::from(title))?;
            let selection = if let Some((label, pattern)) = files {
                let label = HSTRING::from(label);
                let pattern = HSTRING::from(pattern);
                dialog.SetFileTypes(&[Common::COMDLG_FILTERSPEC {
                    pszName: PCWSTR(label.as_ptr()),
                    pszSpec: PCWSTR(pattern.as_ptr()),
                }])?;
                FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST
            } else {
                FOS_PICKFOLDERS
            };
            dialog.SetOptions(
                dialog.GetOptions()? | selection | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT,
            )?;
            if let Err(e) = dialog.Show(None) {
                if e.code() == ERROR_CANCELLED.to_hresult() {
                    return Ok(Vec::new());
                }
                return Err(e);
            }
            let items = dialog.GetResults()?;
            let mut paths = Vec::new();
            for index in 0..items.GetCount()? {
                let text = items.GetItemAt(index)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = OsString::from_wide(text.as_wide());
                CoTaskMemFree(Some(text.0.cast()));
                paths.push(path.into());
            }
            Ok(paths)
        })();
        CoUninitialize();
        result
    }
}
