use super::*;
use std::cell::UnsafeCell;
use windows::Win32::{
    Globalization::{FindStringOrdinal, FIND_FROMEND, FIND_FROMSTART},
    System::Diagnostics::Debug::MessageBeep,
    UI::Controls::Dialogs::*,
};
use windows_core::PWSTR;

// The modeless dialog retains both pointers and writes through them on
// the window thread. Keep the allocation alive until the dialog closes.
pub(super) struct Find {
    message: u32,
    dialog: Cell<HWND>,
    target: Cell<Option<(HWND, exact_windows_editor::Field)>>,
    request: UnsafeCell<FINDREPLACEW>,
    term: UnsafeCell<[u16; 512]>,
}

impl Default for Find {
    fn default() -> Self {
        Self {
            message: unsafe { RegisterWindowMessageW(FINDMSGSTRINGW) },
            dialog: Cell::default(),
            target: Cell::default(),
            request: UnsafeCell::new(FINDREPLACEW::default()),
            term: UnsafeCell::new([0; 512]),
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
    pub unsafe fn translate(&self, msg: &MSG) -> bool {
        let hwnd = self.dialog.get();
        !hwnd.is_invalid() && IsDialogMessageW(hwnd, msg).as_bool()
    }

    pub fn accepts(&self, msg: u32, data: LPARAM) -> bool {
        msg == self.message && data.0 == self.request.get() as isize
    }

    pub unsafe fn start(
        &self,
        window: &Window,
        field: &Control,
        open: bool,
        back: bool,
    ) -> Result<()> {
        self.target.set(Some((field.hwnd, field.id)));
        if !open && (*self.term.get())[0] != 0 {
            return self.select(field, back);
        }
        if !self.dialog.get().is_invalid() {
            let _ = SetForegroundWindow(self.dialog.get());
            return Ok(());
        }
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
        *self.request.get() = FINDREPLACEW {
            lStructSize: std::mem::size_of::<FINDREPLACEW>() as u32,
            hwndOwner: window.hwnd,
            lpstrFindWhat: PWSTR(term.as_mut_ptr()),
            wFindWhatLen: term.len() as u16,
            Flags: flags | FR_DOWN | FR_HIDEWHOLEWORD,
            ..Default::default()
        };
        if self.message != 0 {
            self.dialog.set(FindTextW(self.request.get()));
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
        } else if flags.contains(FR_FINDNEXT) && !window.closing() {
            if let Some((hwnd, id)) = self.target.get() {
                if let Some(field) = window.field(hwnd).filter(|f| f.id == id) {
                    self.select(&field, !flags.contains(FR_DOWN))?;
                }
            }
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
