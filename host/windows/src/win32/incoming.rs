//! A shell drop is an offer. Only the confirmation can start a handoff.
#[path = "../folder_drop.rs"]
mod folder_drop;

use std::path::Path;
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::HWND,
        UI::{
            Shell::{DragFinish, DragQueryFileW, HDROP},
            WindowsAndMessaging::*,
        },
    },
};

type Open = fn(&Path) -> Result<(), String>;

pub(super) struct Folders(folder_drop::Inbox, Open);

impl Folders {
    pub(super) fn new(open: Open) -> Self {
        Self(Default::default(), open)
    }
}

fn report(error: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(error), w!("Open folder"), MB_ICONERROR);
    }
}

pub(super) unsafe fn receive(hwnd: super::HWND, param: usize, folders: Option<&Folders>) {
    let drop = HDROP(param as _);
    let Some(Folders(inbox, open)) = folders else {
        DragFinish(drop);
        return;
    };
    let mut path = [0u16; 513];
    let count = DragQueryFileW(drop, u32::MAX, None);
    let len = DragQueryFileW(drop, 0, None) as usize;
    let copied = count == 1
        && len > 0
        && len < path.len()
        && DragQueryFileW(drop, 0, Some(&mut path)) as usize == len;
    DragFinish(drop);
    let Some((path, hold)) = inbox.claim(count, if copied { &path[..len] } else { &[] }) else {
        report("Drop one local folder at a time. Use the folder picker for longer paths.");
        return;
    };
    let question = format!("Open this folder in a new window?\n\n{path}");
    if MessageBoxW(
        Some(HWND(hwnd)),
        &HSTRING::from(question),
        w!("Open folder"),
        MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
    ) != IDYES
    {
        return;
    }
    let open = *open;
    let result = std::thread::Builder::new().spawn(move || {
        let _pending = hold;
        if let Err(error) = open(Path::new(&path)) {
            report(&error);
        }
    });
    if let Err(error) = result {
        report(&error.to_string());
    }
}
