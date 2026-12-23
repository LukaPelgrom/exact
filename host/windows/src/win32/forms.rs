//! The one native editor over the focused field (LLP 1271.002 D1 to D3).
//!
//! The painter draws every field. This thread covers the focused field's text
//! with an editor, and keeps the draft and undo history of the others.
use super::{entry::INSTALL, keys, modifiers, Display, Message, Port};
use crate::{
    field::{Control, Face, FieldHost},
    forms::{Active, Shown},
    labels,
};
use display::Rect;
use exact_windows_editor::{
    draft::{Draft, Published},
    tsf::{Line, Parked, Typeface},
    Edit, Field,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::*,
        Graphics::{DirectWrite::*, Gdi::*},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

#[derive(Default)]
pub(crate) struct Pending {
    last: Option<Shown>,
    next: Option<Shown>,
}

/// Give the window the editor that the frame just shown needs.
pub(super) fn publish<C: crate::Sources>(
    handle: usize,
    display: &Display<C>,
) -> std::result::Result<(), String> {
    let shown = display.forms();
    let mut pending = display.view.targets.forms.lock().unwrap();
    if pending.last.as_ref() == Some(&shown) {
        return Ok(());
    }
    pending.last = Some(shown.clone());
    let notify = pending.next.replace(shown).is_none();
    drop(pending);
    if notify {
        unsafe { PostMessageW(Some(HWND(handle as _)), INSTALL, WPARAM(0), LPARAM(0)) }
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// A field the person has edited. A password has no parked document.
struct Kept {
    draft: Draft,
    parked: Option<Parked>,
}

struct Open {
    control: Control,
    active: RefCell<Active>,
    /// The engine's newest answer, until no text service is writing.
    held: RefCell<Option<Published>>,
}

#[derive(Default)]
pub(super) struct Editor {
    open: RefCell<Option<Rc<Open>>>,
    kept: RefCell<HashMap<Field, Kept>>,
    /// The window has the focus only while the editor changes.
    moving: Cell<bool>,
    busy: Cell<bool>,
    /// The last press on the page, in case it gives a field the focus.
    click: Cell<Option<(i32, i32)>>,
}

struct Window<'a> {
    port: &'a Port,
    editor: &'a Editor,
}

/// Whether one control can show both faces.
fn alike(a: &Face, b: &Face) -> bool {
    let shape = |f: &Face| (f.field, f.read_only, f.secure, f.multiline, f.submit);
    shape(a) == shape(b)
}

/// Whether the control also says the same about them. It is made with these.
fn worded(a: &Face, b: &Face) -> bool {
    let words = |f: &Face| (f.keyboard, f.spellcheck, f.placeholder.clone());
    words(a) == words(b) && a.label == b.label
}

fn typeface(active: &Active) -> Result<Typeface> {
    let style = &active.style;
    let face = labels::Face {
        size: style.size,
        weight: style.weight,
        italic: style.italic,
        family: style.family,
        spacing: style.spacing,
        tabular: style.tabular,
        decoration: 0,
    };
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let (height, baseline) = labels::line_box(&factory, &face, style.line_height)?;
    Ok(Typeface {
        family: face.family(),
        size: face.size,
        weight: face.weight.into(),
        italic: face.italic,
        spacing: face.spacing,
        tabular: face.tabular,
        height,
        baseline,
    })
}

impl Editor {
    /// Hold the editor through its own callback, which can end in its removal.
    fn current(&self) -> Option<Rc<Open>> {
        self.open.borrow().clone()
    }

    #[cfg(feature = "semantics")]
    pub fn window(&self) -> Option<super::tree::Editor> {
        let open = self.current()?;
        Some(super::tree::Editor {
            window: open.control.hwnd,
            node: open.control.id.node,
            text: open.control.automation().ok(),
        })
    }

    pub unsafe fn message(
        &self,
        port: &Port,
        hwnd: super::HWND,
        msg: u32,
        w: usize,
        l: isize,
    ) -> Option<Result<isize>> {
        let open = self.current();
        if hwnd == port.hwnd {
            return match msg {
                INSTALL => Some(self.install(port).map(|_| 0)),
                WM_SETFOCUS if !self.moving.get() => {
                    let _ = SetFocus(Some(open?.control.hwnd));
                    Some(Ok(0))
                }
                WM_LBUTTONDOWN => {
                    let at = (l as i16 as i32, (l >> 16) as i16 as i32);
                    if let Some(open) = open.filter(|o| o.active.borrow().takes(at)) {
                        // The field already has the focus. Only its caret moves.
                        open.press(at);
                        return Some(Ok(0));
                    }
                    self.click.set(Some(at));
                    None
                }
                _ => None,
            };
        }
        let open = open.filter(|o| o.control.hwnd.0 == hwnd)?;
        let window = Window { port, editor: self };
        let outer = !self.busy.replace(true);
        let result = open.control.handle(&window, msg, WPARAM(w), LPARAM(l));
        if outer {
            self.busy.set(false);
        }
        Some(result.and_then(|v| {
            if outer {
                self.settle(port, &open)?;
            }
            Ok(v.0)
        }))
    }

    pub unsafe fn key(&self, port: &Port, msg: &super::MSG) -> Result<bool> {
        let Some(open) = self.current().filter(|o| o.control.hwnd.0 == msg.hwnd) else {
            return Ok(false);
        };
        let down = matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN);
        if down {
            self.click.take();
        }
        let window = Window { port, editor: self };
        let control = &open.control;
        let composing = control.store().is_composing();
        let key = MSG {
            hwnd: control.hwnd,
            message: msg.message,
            wParam: WPARAM(msg.wParam),
            lParam: LPARAM(msg.lParam),
            ..Default::default()
        };
        if control.key(&window, &key)? {
            self.settle(port, &open)?;
            return Ok(true);
        }
        if !down || composing {
            return Ok(false);
        }
        let held = modifiers();
        let Some(name) = keys::name(msg.message, msg.wParam as u16, held) else {
            return Ok(false);
        };
        // A character arrives as WM_CHAR once the keyboard layout has made it.
        if name.len() == 1 && !held.control && !held.meta {
            return Ok(false);
        }
        control.finish_input(&window)?;
        let repeat = msg.lParam & (1 << 30) != 0;
        port.post_field(port.targets.field_key(control.id, name, held, repeat))?;
        Ok(true)
    }

    /// The window has already stopped handling messages.
    pub unsafe fn destroy(&self) {
        if let Some(open) = self.open.take() {
            SetWindowLongPtrW(open.control.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(open.control.hwnd);
        }
    }

    unsafe fn install(&self, port: &Port) -> Result<()> {
        let next = port.targets.forms.lock().unwrap().next.take();
        let Some(Shown {
            mounted,
            mut active,
        }) = next
        else {
            return Ok(());
        };
        let parent = HWND(port.hwnd);
        let focus = GetFocus();
        let mut current = self.current();
        let ours = focus == parent || current.as_ref().is_some_and(|o| o.control.hwnd == focus);
        let same = match (&current, &mut active) {
            (Some(open), Some(next)) => {
                let shown = open.active.borrow();
                let reworded = !worded(&shown.face, &next.face);
                // Another control would end the composition. The frame that
                // follows it still finds the old words here.
                let composing = open.control.store().is_composing();
                if reworded && composing {
                    let old = shown.face.clone();
                    next.face.keyboard = old.keyboard;
                    next.face.spellcheck = old.spellcheck;
                    next.face.placeholder = old.placeholder;
                    next.face.label = old.label;
                }
                alike(&shown.face, &next.face) && (composing || !reworded)
            }
            _ => false,
        };
        if !same {
            if let Some(open) = current.take() {
                self.close(port, &open)?;
            }
        }
        self.kept
            .borrow_mut()
            .retain(|field, _| mounted.contains(field));
        let Some(active) = active else {
            return Ok(());
        };
        let open = match current {
            Some(open) => open,
            None => self.open(port, active.clone())?,
        };
        open.place(&active, same)?;
        open.control.set_limit(active.face.max_length);
        open.held.replace(Some(active.published.clone()));
        open.active.replace(active);
        if !self.busy.get() {
            self.settle(port, &open)?;
        }
        if ours && GetFocus() != open.control.hwnd {
            let _ = SetFocus(Some(open.control.hwnd));
        }
        let click = self.click.get();
        if let Some(at) = click.filter(|&at| open.active.borrow().takes(at)) {
            self.click.take();
            open.press(at);
        }
        Ok(())
    }

    unsafe fn open(&self, port: &Port, active: Active) -> Result<Rc<Open>> {
        port.children.register()?;
        let face = Face {
            initial: "".into(),
            ..active.face.clone()
        };
        let control = Control::new(HWND(port.hwnd), &face, 0, Line::interactive)?;
        control.line.keep_hint_color();
        control.store().set_typeface(Some(typeface(&active)?))?;
        let hwnd = control.hwnd;
        let open = Rc::new(Open {
            control,
            active: RefCell::new(active),
            held: RefCell::default(),
        });
        let field = face.field;
        let (text, parked) = {
            let mut kept = self.kept.borrow_mut();
            let kept = kept.entry(field).or_insert_with(|| Kept {
                draft: Draft::new(field, &open.active.borrow().published),
                parked: None,
            });
            (kept.draft.text(), kept.parked.take())
        };
        if face.secure {
            let end = text.encode_utf16().count();
            open.control.rewrite(&text, end)?;
        } else {
            let parked = match parked {
                Some(parked) => parked,
                None => Parked::new(field, &text).map_err(|_| E_INVALIDARG)?,
            };
            open.control.store().resume(parked);
        }
        open.control.set_limit(face.max_length);
        self.open.replace(Some(open.clone()));
        SetLastError(WIN32_ERROR(0));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, port as *const Port as isize);
        if GetLastError().is_err() {
            return Err(Error::from_thread());
        }
        Ok(open)
    }

    /// Finish the text service while the editor still receives messages.
    unsafe fn close(&self, port: &Port, open: &Open) -> Result<()> {
        let control = &open.control;
        if GetFocus() == control.hwnd {
            self.moving.set(true);
            let _ = SetFocus(Some(HWND(port.hwnd)));
            self.moving.set(false);
        }
        control.finish_input(&Window { port, editor: self })?;
        self.open.take();
        if !open.active.borrow().face.secure {
            let parked = control.store().park()?;
            if let Some(kept) = self.kept.borrow_mut().get_mut(&control.id) {
                kept.parked = Some(parked);
            }
        }
        SetWindowLongPtrW(control.hwnd, GWLP_USERDATA, 0);
        DestroyWindow(control.hwnd)
    }

    /// Give the editor the engine's answer. A composition holds it back.
    unsafe fn settle(&self, port: &Port, open: &Open) -> Result<()> {
        // The field can have lost its editor while a menu was open over it.
        let live = self.current().is_some_and(|now| std::ptr::eq(&*now, open));
        if !live || open.held.borrow().is_none() || open.control.store().is_composing() {
            return Ok(());
        }
        let window = Window { port, editor: self };
        open.control.finish_input(&window)?;
        if !open.control.writable() {
            return Ok(());
        }
        let Some(published) = open.held.take() else {
            return Ok(());
        };
        let limit = open.active.borrow().face.max_length;
        let written = match self.kept.borrow_mut().get_mut(&open.control.id) {
            Some(kept) => kept
                .draft
                .receive(&published, limit.map_or(usize::MAX, |n| n as usize)),
            None => None,
        };
        if let Some(written) = written {
            open.control.rewrite(&written.text, written.caret)?;
            if let Some(sent) = written.sent {
                port.post_field(port.targets.draft(sent))?;
            }
            if written.submit {
                window.submit(open.control.id, 0, 0)?;
            }
        }
        Ok(())
    }
}

impl Active {
    /// Whether a press here belongs to this field.
    fn takes(&self, (x, y): (i32, i32)) -> bool {
        self.outer.contains(x, y) && !self.covers.iter().any(|r| r.contains(x, y))
    }
}

impl Open {
    /// Repeat a press that landed beside the text, so that a drag selects too.
    unsafe fn press(&self, (x, y): (i32, i32)) {
        let area = self.control.area.get();
        let (x, y) = (x - area.left, y - area.top);
        let at = LPARAM(((y as u16 as u32) << 16 | x as u16 as u32) as isize);
        const MK_SHIFT: usize = 4;
        let held = usize::from(GetKeyState(VK_SHIFT.0.into()) < 0) * MK_SHIFT;
        let hwnd = self.control.hwnd;
        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(held)), Some(at));
        if GetKeyState(VK_LBUTTON.0.into()) >= 0 {
            SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(held)), Some(at));
        }
    }

    unsafe fn place(&self, next: &Active, placed: bool) -> Result<()> {
        let control = &self.control;
        let hwnd = control.hwnd;
        let now = self.active.borrow();
        let area = next.face.area;
        let colors = next.face.contrast();
        let recolor = control.line.contrast() != colors;
        control.line.set_contrast(colors);
        if now.style != next.style {
            control.store().set_typeface(Some(typeface(next)?))?;
        }
        if !placed || (now.face.area, now.clip, &now.covers) != (area, next.clip, &next.covers) {
            let shift = |r: Rect| {
                (
                    r.x - area.x,
                    r.y - area.y,
                    r.x + r.w - area.x,
                    r.y + r.h - area.y,
                )
            };
            let (l, t, r, b) = shift(next.clip);
            let region = CreateRectRgn(l, t, r, b);
            for &cover in &next.covers {
                let (l, t, r, b) = shift(cover);
                let cover = CreateRectRgn(l, t, r, b);
                CombineRgn(Some(region), Some(region), Some(cover), RGN_DIFF);
                let _ = DeleteObject(cover.into());
            }
            // The window owns the region from here.
            if SetWindowRgn(hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
                return Err(E_FAIL.into());
            }
        }
        let bounds = RECT {
            left: area.x,
            top: area.y,
            right: area.x + area.w,
            bottom: area.y + area.h,
        };
        if control.area.replace(bounds) != bounds || !placed {
            let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            SetWindowPos(hwnd, None, area.x, area.y, area.w, area.h, flags)?;
        }
        if recolor {
            control.invalidate(WM_SIZE)?;
        }
        Ok(())
    }
}

impl FieldHost for Window<'_> {
    fn closing(&self) -> bool {
        self.port.closing()
    }

    fn edit(&self, edit: Edit) -> Result<()> {
        let sent = {
            let mut kept = self.editor.kept.borrow_mut();
            let kept = kept.get_mut(&edit.field).ok_or(E_UNEXPECTED)?;
            kept.draft.edit(edit.replaced, &edit.inserted)
        };
        self.port.post_field(self.port.targets.draft(sent))
    }

    fn submit(&self, field: Field, displayed: u64, _: u64) -> Result<()> {
        let revision = match self.editor.kept.borrow_mut().get_mut(&field) {
            Some(kept) => kept.draft.submit(),
            None => return Ok(()),
        };
        #[cfg_attr(not(feature = "copy-text"), allow(unused_mut))]
        let mut message: Message = self.port.targets.submit(field, displayed, revision);
        // Enter sends a form as a press on its button does.
        #[cfg(feature = "copy-text")]
        {
            message.press = Some(self.port.targets.copies.lock().unwrap().interval());
        }
        self.port.post_field(message)
    }

    unsafe fn focused(&self, _: HWND) -> Result<()> {
        // The page gave this field the focus before the editor existed.
        Ok(())
    }

    unsafe fn reveal_area(&self, _: RECT, _: Option<bool>) -> Result<()> {
        // The page scrolls to a field that is edited out of view.
        Ok(())
    }

    unsafe fn traverse(&self, _: HWND, shift: bool) -> Result<()> {
        let Some(open) = self.editor.current() else {
            return Ok(());
        };
        let held = crate::Held {
            shift,
            ..Default::default()
        };
        let key = self
            .port
            .targets
            .field_key(open.control.id, "Tab", held, false);
        self.port.post_field(key)
    }

    unsafe fn install(&self) -> Result<()> {
        self.editor.install(self.port)
    }
}
