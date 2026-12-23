use super::*;
use std::cell::UnsafeCell;
use windows::Win32::{
    Globalization::{FindStringOrdinal, FIND_FROMEND, FIND_FROMSTART},
    System::Diagnostics::Debug::MessageBeep,
    UI::Controls::Dialogs::*,
};
use windows_core::{HSTRING, PWSTR};

pub(super) enum Action {
    Find,
    Replace,
    Repeat(bool),
}

const BULK_LIMIT: usize = 128 * 1024;

// The modeless dialog retains these pointers and writes through them on
// the window thread. Keep the allocation alive until the dialog closes.
pub(super) struct Find {
    message: u32,
    dialog: Cell<HWND>,
    target: Cell<Option<(HWND, exact_windows_editor::Field)>>,
    request: UnsafeCell<FINDREPLACEW>,
    term: UnsafeCell<[u16; 512]>,
    replacement: UnsafeCell<[u16; 512]>,
    replacing: Cell<bool>,
    busy: Cell<bool>,
}

impl Default for Find {
    fn default() -> Self {
        Self {
            message: unsafe { RegisterWindowMessageW(FINDMSGSTRINGW) },
            dialog: Cell::default(),
            target: Cell::default(),
            request: UnsafeCell::new(FINDREPLACEW::default()),
            term: UnsafeCell::new([0; 512]),
            replacement: UnsafeCell::new([0; 512]),
            replacing: Cell::default(),
            busy: Cell::default(),
        }
    }
}

impl Drop for Find {
    fn drop(&mut self) {
        if !self.dialog.get().is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.dialog.get());
            }
        }
    }
}

impl Find {
    #[cfg(feature = "field-drop")]
    pub(super) fn active(&self) -> bool {
        self.busy.get() || !self.dialog.get().is_invalid()
    }

    pub unsafe fn translate(&self, msg: &MSG) -> bool {
        let hwnd = self.dialog.get();
        !hwnd.is_invalid() && IsDialogMessageW(hwnd, msg).as_bool()
    }

    pub fn accepts(&self, msg: u32, data: LPARAM) -> bool {
        msg == self.message && data.0 == self.request.get() as isize
    }

    pub unsafe fn start(&self, window: &Window, field: &Control, action: Action) -> Result<()> {
        if self.busy.get() {
            return Ok(());
        }
        if let Action::Repeat(back) = action {
            if (*self.term.get())[0] != 0 {
                return self.select(field, back);
            }
        }
        let replace = matches!(action, Action::Replace);
        if !self.dialog.get().is_invalid() {
            if !replace || self.replacing.get() {
                let _ = SetForegroundWindow(self.dialog.get());
                return Ok(());
            }
            SendMessageW(self.dialog.get(), WM_CLOSE, None, None);
            if !self.dialog.get().is_invalid() || window.closing() {
                return Ok(());
            }
        }
        self.target.set(Some((field.hwnd, field.id)));
        self.replacing.set(replace);
        let store = field.store();
        let selection = store.selection();
        let term = &mut *self.term.get();
        if !selection.is_empty() && selection.len() < term.len() {
            let text = store.span_text(selection, -1)?;
            if !text.iter().any(|c| matches!(c, 10 | 13)) {
                term[..text.len()].copy_from_slice(&text);
                term[text.len()] = 0;
            }
        }
        let flags = (*self.request.get()).Flags & FR_MATCHCASE;
        let replacement = &mut *self.replacement.get();
        *self.request.get() = FINDREPLACEW {
            lStructSize: std::mem::size_of::<FINDREPLACEW>() as u32,
            hwndOwner: window.hwnd,
            lpstrFindWhat: PWSTR(term.as_mut_ptr()),
            wFindWhatLen: term.len() as u16,
            lpstrReplaceWith: PWSTR(replacement.as_mut_ptr()),
            wReplaceWithLen: replacement.len() as u16,
            Flags: flags | FR_DOWN | FR_HIDEWHOLEWORD,
            ..Default::default()
        };
        if self.message != 0 {
            self.dialog.set(if replace {
                ReplaceTextW(self.request.get())
            } else {
                FindTextW(self.request.get())
            });
        }
        if self.dialog.get().is_invalid() {
            let _ = MessageBeep(MB_ICONWARNING);
        }
        Ok(())
    }

    pub unsafe fn receive(&self, window: &Window) -> Result<()> {
        let flags = (*self.request.get()).Flags;
        if flags.contains(FR_DIALOGTERM) {
            self.dialog.set(HWND::default());
            self.target.set(None);
            return Ok(());
        }
        let Some((hwnd, id)) = self.target.get() else {
            return Ok(());
        };
        let Some(field) = window.field(hwnd).filter(|f| f.id == id) else {
            return Ok(());
        };
        if window.closing() || window.picker.active() || self.busy.replace(true) {
            return Ok(());
        }
        let result = if flags.contains(FR_FINDNEXT) {
            self.select(&field, !self.replacing.get() && !flags.contains(FR_DOWN))
        } else if window.document
            && self.replacing.get()
            && (flags.contains(FR_REPLACE) || flags.contains(FR_REPLACEALL))
        {
            self.replace(window, &field, flags.contains(FR_REPLACEALL))
        } else {
            Ok(())
        };
        self.busy.set(false);
        result
    }

    unsafe fn replace(&self, window: &Window, field: &Rc<Control>, all: bool) -> Result<()> {
        let dialog = self.dialog.get();
        let flags = (*self.request.get()).Flags;
        let query = *self.term.get();
        let replacement = *self.replacement.get();
        let term = query.split(|c| *c == 0).next().unwrap();
        let insert = replacement.split(|c| *c == 0).next().unwrap();
        let ignore = !flags.contains(FR_MATCHCASE);
        let store = field.store();
        let Some(target) = store.edit_target() else {
            return Ok(());
        };
        if term.is_empty() || String::from_utf16(term).is_err() {
            return Ok(());
        }
        let end = store.track(None)?.range().end;
        let warn = |message: &str| {
            MessageBoxW(
                Some(dialog),
                &HSTRING::from(message),
                w!("Replace"),
                MB_OK | MB_ICONWARNING,
            );
        };
        let (range, text, next) = if all {
            let range = 0..end;
            let result = if end <= BULK_LIMIT {
                replace_all(&store.span_text(range.clone(), -1)?, term, insert, ignore)
            } else {
                None
            };
            let Some((text, count)) = result else {
                warn("Replace All needs a note of at most 131,072 UTF-16 units before and after editing. Try Replace for one match.");
                return Ok(());
            };
            if count == 0 {
                let _ = MessageBeep(MB_ICONINFORMATION);
                return Ok(());
            }
            let mut title = [0; 512];
            let n = GetWindowTextW(window.hwnd, &mut title);
            let name = String::from_utf16_lossy(&title[..n as usize]);
            let action = if insert.is_empty() {
                "Delete"
            } else {
                "Replace"
            };
            let hits = if count == 1 { "match" } else { "matches" };
            let prompt = format!(
                "{action} {count} {hits} across the entire note?\n\n{name}\n\n\
                 Changes save automatically. Press Ctrl+Z to undo."
            );
            if MessageBoxW(
                Some(dialog),
                &HSTRING::from(prompt),
                w!("Replace All"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
            ) != IDYES
            {
                return Ok(());
            }
            // The confirmation pumps messages. No edit may follow a closed
            // dialog, a new document or a change to the proposed operation.
            let mut current = [0; 512];
            GetWindowTextW(window.hwnd, &mut current);
            if self.dialog.get() != dialog || window.closing() {
                return Ok(());
            }
            if current != title
                || flags != (*self.request.get()).Flags
                || query != *self.term.get()
                || replacement != *self.replacement.get()
            {
                warn("The note or search changed. Check the settings and try Replace All again.");
                return Ok(());
            }
            (range, text, None)
        } else {
            let range = store.selection();
            let find = |at| {
                store.span_find(at, term.len(), false, |block| {
                    usize::try_from(FindStringOrdinal(FIND_FROMSTART, block, term, ignore)).ok()
                })
            };
            if range.len() != term.len() || find(range.clone())?.is_none() {
                return self.select(field, false);
            }
            // Search the original text so a wrap cannot match the insertion.
            let next = match find(range.end..end)? {
                Some(found) => Some(found),
                None => find(0..range.start)?,
            };
            let Ok(text) = String::from_utf16(insert) else {
                return Ok(());
            };
            (range, text, next)
        };
        if window.closing()
            || window.picker.active()
            || !window
                .field(field.hwnd)
                .is_some_and(|current| Rc::ptr_eq(&current, field))
        {
            return Ok(());
        }
        if store.replace_at(
            &target,
            range,
            &text,
            next,
            exact_windows_form::DOCUMENT_BYTES as usize,
        )? {
            field.finish_input(window)?;
            InvalidateRect(Some(field.hwnd), None, false).ok()?;
        } else {
            warn("The note changed or the replacement would exceed the size limit. Check the note and try again.");
        }
        Ok(())
    }

    unsafe fn select(&self, field: &Control, back: bool) -> Result<()> {
        let store = field.store();
        let Some(target) = store.edit_target() else {
            return Ok(());
        };
        let buffer = *self.term.get();
        let term = buffer.split(|c| *c == 0).next().unwrap();
        if term.is_empty() {
            return Ok(());
        }
        let ignore = !(*self.request.get()).Flags.contains(FR_MATCHCASE);
        let current = store.selection();
        let end = store.track(None)?.range().end;
        let (direction, first) = if back {
            (FIND_FROMEND, 0..current.start)
        } else {
            (FIND_FROMSTART, current.end..end)
        };
        // A wrapped match may straddle the starting caret.
        for range in [first, 0..end] {
            if let Some(found) = store.span_find(range, term.len(), back, |block| {
                usize::try_from(FindStringOrdinal(direction, block, term, ignore)).ok()
            })? {
                if store.edit_target() == Some(target) {
                    store.select_span(found)?;
                    InvalidateRect(Some(field.hwnd), None, false).ok()?;
                }
                return Ok(());
            }
        }
        let _ = MessageBeep(MB_ICONINFORMATION);
        Ok(())
    }
}

pub(super) unsafe fn replace_all(
    mut source: &[u16],
    term: &[u16],
    insert: &[u16],
    ignore: bool,
) -> Option<(String, usize)> {
    if term.is_empty() || source.len() > BULK_LIMIT {
        return None;
    }
    let mut output = Vec::with_capacity(source.len());
    let mut count = 0;
    while source.len() >= term.len() {
        let Ok(at) = usize::try_from(FindStringOrdinal(FIND_FROMSTART, source, term, ignore))
        else {
            break;
        };
        if output.len() + at + insert.len() > BULK_LIMIT {
            return None;
        }
        output.extend_from_slice(&source[..at]);
        output.extend_from_slice(insert);
        source = &source[at + term.len()..];
        count += 1;
    }
    if output.len() + source.len() > BULK_LIMIT {
        return None;
    }
    output.extend_from_slice(source);
    Some((String::from_utf16(&output).ok()?, count))
}
