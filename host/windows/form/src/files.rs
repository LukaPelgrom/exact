use exact_windows_form::FormPlan;
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::Win32::{Foundation::HWND, UI::Controls::Dialogs::*};
use windows_core::{w, HSTRING, PCWSTR, PWSTR};

#[cfg(test)]
#[path = "../tests/desktop/files.rs"]
mod tests;

pub enum Document {
    Open(PathBuf),
    New(PathBuf),
    #[cfg(feature = "note-search")]
    Selected(exact_windows_form::SelectedNote, usize),
    #[cfg(feature = "note-search")]
    Named(crate::collection::Names, String),
}

pub fn launch(plan: FormPlan) -> Result<(), String> {
    let mut paths: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    #[cfg(feature = "note-search")]
    let mode = match paths.as_slice() {
        [arg] => arg.to_str(),
        _ => None,
    };
    #[cfg(feature = "note-search")]
    if let Some(mode @ ("--find-notes" | "--notes-folder")) = mode {
        let Some(file) = crate::collection::choose(mode == "--notes-folder")? else {
            return Ok(());
        };
        return unsafe {
            exact_windows::with_window(Some(crate::desktop::root), |raw| {
                crate::desktop::run(HWND(raw), plan, Some(file))
            })
        };
    }
    unsafe {
        exact_windows::with_window(Some(crate::desktop::root), |raw| {
            let hwnd = HWND(raw);
            let file = if matches!(paths.as_slice(), [arg] if arg.as_os_str() == "--new") {
                new_note(hwnd, None)?
            } else {
                if paths.is_empty() {
                    paths = choose(hwnd, None, None)?;
                }
                distribute(paths, |path| open_window(Some(path.as_os_str())))?.map(Document::Open)
            };
            let Some(file) = file else { return Ok(()) };
            crate::desktop::run(hwnd, plan, Some(file))
        })
    }
}

pub fn open_window(arg: Option<&std::ffi::OsStr>) -> std::io::Result<()> {
    std::process::Command::new(std::env::current_exe()?)
        .args(arg)
        .spawn()?;
    Ok(())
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

pub(super) fn new_note(
    hwnd: HWND,
    folder: Option<&std::path::Path>,
) -> Result<Option<Document>, String> {
    let mut paths = unsafe { choose(hwnd, Some(w!("Create a new note")), folder)? };
    Ok(paths.pop().map(Document::New))
}

pub unsafe fn save_as(hwnd: HWND) -> Result<Option<PathBuf>, String> {
    Ok(choose(hwnd, Some(w!("Save note under a new name")), None)?.pop())
}

unsafe fn choose(
    hwnd: HWND,
    save: Option<PCWSTR>,
    folder: Option<&std::path::Path>,
) -> Result<Vec<PathBuf>, String> {
    let mut name = vec![0u16; 32768];
    let (title, flags) = if let Some(title) = save {
        (
            title,
            OFN_DONTADDTORECENT | OFN_NODEREFERENCELINKS | OFN_NOTESTFILECREATE,
        )
    } else {
        (
            w!("Open up to eight notes or type a new name"),
            OFN_ALLOWMULTISELECT | OFN_CREATEPROMPT,
        )
    };
    let initial = folder.map(HSTRING::from);
    let mut request = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrTitle: title,
        lpstrInitialDir: initial
            .as_ref()
            .map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())),
        lpstrFilter: w!("Markdown (*.md)\0*.md\0"),
        lpstrDefExt: w!("md"),
        lpstrFile: PWSTR(name.as_mut_ptr()),
        nMaxFile: name.len() as u32,
        Flags: flags | OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY,
        ..Default::default()
    };
    let accepted = if save.is_some() {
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
