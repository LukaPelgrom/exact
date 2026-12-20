use exact_windows_form::FormPlan;
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::Win32::{Foundation::HWND, UI::Controls::Dialogs::*};
use windows_core::{w, PWSTR};

#[cfg(test)]
#[path = "../tests/desktop/files.rs"]
mod tests;

pub fn companion() -> Result<Option<FormPlan>, String> {
    let path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_extension("plan");
    match std::fs::read(&path) {
        Ok(bytes) => FormPlan::decode(&bytes).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

pub fn launch(plan: FormPlan) -> Result<(), String> {
    unsafe {
        exact_windows::with_window(Some(crate::desktop::root), |raw| {
            let hwnd = HWND(raw);
            let mut paths: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
            if paths.is_empty() {
                paths = choose(hwnd, false)?;
            }
            let Some(path) = distribute(paths, |path| {
                std::process::Command::new(std::env::current_exe()?)
                    .arg(path)
                    .spawn()?;
                Ok(())
            })?
            else {
                return Ok(());
            };
            crate::desktop::run(hwnd, plan, Some(path))
        })
    }
}

fn distribute(
    paths: Vec<PathBuf>,
    mut open: impl FnMut(&std::path::Path) -> std::io::Result<()>,
) -> Result<Option<PathBuf>, String> {
    let mut notes = Vec::new();
    for path in paths {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        {
            return Err("Choose Markdown files ending in .md.".into());
        }
        if !notes.contains(&path) {
            notes.push(path);
            if notes.len() > 8 {
                return Err("Choose up to eight notes at a time.".into());
            }
        }
    }
    for path in notes.iter().skip(1) {
        open(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    }
    Ok(notes.into_iter().next())
}

// Explorer returns one full path or a directory followed by leaf names.
fn selection(buffer: &[u16]) -> Vec<PathBuf> {
    let mut parts = buffer
        .split(|c| *c == 0)
        .take_while(|s| !s.is_empty())
        .map(OsString::from_wide);
    let Some(base) = parts.next().map(PathBuf::from) else {
        return Vec::new();
    };
    let files: Vec<_> = parts.map(|name| base.join(name)).collect();
    if files.is_empty() {
        vec![base]
    } else {
        files
    }
}

pub unsafe fn save_as(hwnd: HWND) -> Result<Option<PathBuf>, String> {
    Ok(choose(hwnd, true)?.pop())
}

unsafe fn choose(hwnd: HWND, save: bool) -> Result<Vec<PathBuf>, String> {
    let mut name = vec![0u16; 32768];
    let (title, flags) = if save {
        (
            w!("Save note under a new name"),
            OFN_DONTADDTORECENT | OFN_NODEREFERENCELINKS | OFN_NOTESTFILECREATE,
        )
    } else {
        (
            w!("Open up to eight notes or type a new name"),
            OFN_ALLOWMULTISELECT | OFN_CREATEPROMPT,
        )
    };
    let mut request = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrTitle: title,
        lpstrFilter: w!("Markdown (*.md)\0*.md\0"),
        lpstrDefExt: w!("md"),
        lpstrFile: PWSTR(name.as_mut_ptr()),
        nMaxFile: name.len() as u32,
        Flags: flags | OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY,
        ..Default::default()
    };
    let accepted = if save {
        GetSaveFileNameW(&mut request)
    } else {
        GetOpenFileNameW(&mut request)
    };
    if accepted.as_bool() {
        return Ok(selection(&name));
    }
    let code = CommDlgExtendedError().0;
    if code == 0 {
        Ok(Vec::new())
    } else {
        Err(format!("Could not choose a note ({code})."))
    }
}
