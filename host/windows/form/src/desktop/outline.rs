//! One temporary list per document. The worker owns a snapshot and no handles.
use super::*;
use exact_windows_editor::{tsf::EditTarget, Heading, Outline};
use std::sync::{Arc, OnceLock};
use windows::Win32::UI::Controls::*;
use windows_core::PWSTR;

const FINISH: u32 = WM_APP + 5;
const POLL: usize = 1;

pub(super) struct Browser {
    list: HWND,
    source: Rc<Control>,
    target: EditTarget,
    caret: usize,
    rows: Arc<OnceLock<Outline>>,
    displayed: Cell<bool>,
}

fn title(row: &Heading<'_>) -> String {
    let mut chars = row.title().map(|ch| match ch {
        '\u{061c}'
        | '\u{200e}'
        | '\u{200f}'
        | '\u{2028}'..='\u{202e}'
        | '\u{2066}'..='\u{2069}' => ' ',
        c if c.is_control() => ' ',
        c => c,
    });
    let mut label: String = chars.by_ref().take(160).collect();
    if chars.next().is_some() {
        label.push('…');
    }
    if label.trim().is_empty() {
        return "(Untitled)".into();
    }
    label
}

impl Browser {
    unsafe fn send(&self, msg: u32, w: usize, l: isize) -> isize {
        SendMessageW(self.list, msg, Some(WPARAM(w)), Some(LPARAM(l))).0
    }

    unsafe fn fit(&self, parent: HWND) -> Result<()> {
        let mut r = RECT::default();
        GetClientRect(parent, &mut r)?;
        SetWindowPos(
            self.list,
            Some(HWND_TOP),
            0,
            0,
            r.right,
            r.bottom,
            SWP_NOACTIVATE,
        )?;
        let width =
            (r.right - GetSystemMetricsForDpi(SM_CXVSCROLL, GetDpiForWindow(parent))).max(0);
        for (i, share) in [52, 31, 17].into_iter().enumerate() {
            self.send(LVM_SETCOLUMNWIDTH, i, (share * width / 100) as isize);
        }
        Ok(())
    }

    fn label(&self, i: usize, column: i32) -> String {
        let status = |message: &str| {
            if column == 0 {
                message.to_owned()
            } else {
                String::new()
            }
        };
        let Some(rows) = self.rows.get().filter(|_| self.displayed.get()) else {
            return status("Finding headings…");
        };
        let Some(row) = rows.heading(i) else {
            return status("No headings");
        };
        match column {
            0 => format!("H{}   {}", row.level, title(&row)),
            1 => row
                .parent
                .and_then(|p| rows.heading(p))
                .map_or_else(String::new, |p| title(&p)),
            2 => row.line.to_string(),
            _ => String::new(),
        }
    }

    unsafe fn display(&self, item: &mut LVITEMW) {
        if !item.mask.contains(LVIF_TEXT) || item.pszText.is_null() || item.cchTextMax <= 0 {
            return;
        }
        let label = self.label(item.iItem as usize, item.iSubItem);
        let buf = std::slice::from_raw_parts_mut(item.pszText.0, item.cchTextMax as usize);
        let mut n = 0;
        for ch in label.chars() {
            if n + ch.len_utf16() >= buf.len() {
                break;
            }
            n += ch.encode_utf16(&mut buf[n..]).len();
        }
        buf[n] = 0;
    }

    unsafe fn ready(&self, rows: &Outline) {
        self.displayed.set(true);
        self.send(LVM_SETITEMCOUNT, rows.len().max(1), 0);
        let current = rows.current(self.caret).unwrap_or(0);
        let flags = LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0);
        let item = LVITEMW {
            state: flags,
            stateMask: flags,
            ..Default::default()
        };
        self.send(LVM_SETITEMSTATE, current, &item as *const _ as isize);
        self.send(LVM_ENSUREVISIBLE, current, 0);
    }
}

impl Window {
    pub(super) unsafe fn show_outline(&self, field: &Rc<Control>) -> Result<()> {
        if self.outline.borrow().is_some() || !field.prepare_command(self)? || self.closing() {
            return Ok(());
        }
        let store = field.store();
        let (Some(target), Some(md)) = (store.edit_target(), store.markdown()?) else {
            return Ok(());
        };
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        })
        .ok()?;
        let list = CreateWindowExW(
            Default::default(),
            WC_LISTVIEWW,
            w!("Go to heading"),
            WS_CHILD
                | WS_BORDER
                | WS_TABSTOP
                | WINDOW_STYLE(LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_OWNERDATA),
            0,
            0,
            0,
            0,
            Some(self.hwnd),
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?;
        let view = Rc::new(Browser {
            list,
            source: field.clone(),
            target,
            caret: store.caret_offset(),
            rows: Arc::default(),
            displayed: Cell::default(),
        });
        self.outline.replace(Some(view.clone()));
        let _ = SetWindowTheme(list, w!("Explorer"), None);
        view.send(
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP) as isize,
        );
        for (i, name) in [w!("Heading · Enter to go"), w!("Section"), w!("Line")]
            .into_iter()
            .enumerate()
        {
            let column = LVCOLUMNW {
                mask: LVCF_TEXT,
                pszText: PWSTR(name.0.cast_mut()),
                ..Default::default()
            };
            if view.send(LVM_INSERTCOLUMNW, i, &column as *const _ as isize) == -1 {
                return Err(E_FAIL.into());
            }
        }
        view.fit(self.hwnd)?;
        view.send(LVM_SETITEMCOUNT, 1, 0);
        let _ = ShowWindow(list, SW_SHOWNA);
        SetFocus(Some(list))?;
        let pending = Arc::downgrade(&view.rows);
        thread::Builder::new()
            .spawn(move || {
                if let Some(rows) = md.outline(|| pending.strong_count() == 0) {
                    if let Some(result) = pending.upgrade() {
                        let _ = result.set(rows);
                    }
                }
            })
            .map_err(|_| Error::from(E_FAIL))?;
        if SetTimer(Some(self.hwnd), POLL, 20, None) == 0 {
            return Err(Error::from_thread());
        }
        Ok(())
    }

    unsafe fn finish_outline(&self, view: &Browser, index: Option<usize>) -> Result<()> {
        let _ = KillTimer(Some(self.hwnd), POLL);
        self.outline.take();
        let restore = GetFocus() == view.list && !self.closing();
        let field = &view.source;
        if restore {
            let _ = SetFocus(Some(field.hwnd));
        }
        DestroyWindow(view.list)?;
        let Some(row) = index
            .filter(|_| view.displayed.get())
            .and_then(|i| view.rows.get()?.heading(i))
        else {
            return Ok(());
        };
        if restore
            && self
                .field(GetFocus())
                .is_some_and(|f| Rc::ptr_eq(&f, field))
            && field.prepare_command(self)?
            && !self.closing()
            && field.store().edit_target().as_ref() == Some(&view.target)
        {
            super::save::jump(field, row.caret)?;
        }
        Ok(())
    }

    pub(super) unsafe fn outline_key(&self, msg: &MSG) -> Result<bool> {
        let Some(view) = self.outline.borrow().clone() else {
            return Ok(false);
        };
        if msg.hwnd != view.list || msg.message != WM_KEYDOWN || GetFocus() != view.list {
            return Ok(false);
        }
        let index = match VIRTUAL_KEY(msg.wParam.0 as u16) {
            VK_ESCAPE | VK_TAB => None,
            VK_RETURN => {
                usize::try_from(view.send(LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize)).ok()
            }
            _ => {
                let _ = TranslateMessage(msg);
                DispatchMessageW(msg);
                return Ok(true);
            }
        };
        self.finish_outline(&view, index)?;
        Ok(true)
    }

    pub(super) unsafe fn outline_message(&self, msg: u32, w: WPARAM, l: LPARAM) -> Result<bool> {
        let Some(view) = self.outline.borrow().clone() else {
            return Ok(false);
        };
        match msg {
            WM_TIMER if w.0 == POLL => {
                if let Some(rows) = view.rows.get() {
                    let _ = KillTimer(Some(self.hwnd), POLL);
                    if !view.displayed.get() {
                        view.ready(rows);
                    }
                }
            }
            WM_SIZE if w.0 != SIZE_MINIMIZED as usize => {
                view.fit(self.hwnd)?;
                return Ok(false);
            }
            FINISH if w.0 == view.list.0 as usize => {
                self.finish_outline(&view, l.0.try_into().ok())?
            }
            WM_NOTIFY if l.0 != 0 => {
                let header = &*(l.0 as *const NMHDR);
                if header.hwndFrom != view.list {
                    return Ok(false);
                }
                let index = match header.code {
                    LVN_GETDISPINFOW => {
                        view.display(&mut (*(l.0 as *mut NMLVDISPINFOW)).item);
                        return Ok(true);
                    }
                    NM_KILLFOCUS => -1,
                    NM_DBLCLK if view.displayed.get() => {
                        let item = (*(l.0 as *const NMITEMACTIVATE)).iItem;
                        if item < 0 {
                            return Ok(false);
                        }
                        item as isize
                    }
                    _ => return Ok(false),
                };
                // Keep the list alive until it returns from its notification.
                let sender = WPARAM(view.list.0 as usize);
                PostMessageW(Some(self.hwnd), FINISH, sender, LPARAM(index))?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
