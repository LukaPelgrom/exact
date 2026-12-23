mod access;
mod menu;
#[cfg(feature = "field-drop")]
pub(super) mod receive;
use super::{Face, Keyboard};
use crate::clipboard;
#[cfg(feature = "field-markdown")]
use exact_windows_editor::Format;
use exact_windows_editor::{
    tsf::{Binding, EditTarget, Line, Motion, Store},
    Document, Edit, Field, Refused,
};
use exact_windows_password::{Element, Focus, Password};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ffi::c_void,
    rc::Rc,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{Diagnostics::Debug::MessageBeep, LibraryLoader::GetModuleHandleW},
    UI::{
        HiDpi::*, Input::KeyboardAndMouse::*, TextServices::TS_E_NOLAYOUT, WindowsAndMessaging::*,
    },
};
use windows_core::{w, ComObject, Result, PCWSTR};

const REVEAL_RANGE: u32 = WM_APP + 4;

pub unsafe fn wheel_lines(remainder: &Cell<i32>, w: WPARAM, page: i32) -> Result<i32> {
    let units = remainder.get() - (w.0 >> 16) as i16 as i32;
    remainder.set(units % WHEEL_DELTA as i32);
    let steps = units / WHEEL_DELTA as i32;
    if steps == 0 {
        return Ok(0);
    }
    let mut lines = 0u32;
    SystemParametersInfoW(
        SPI_GETWHEELSCROLLLINES,
        0,
        Some((&raw mut lines).cast()),
        Default::default(),
    )?;
    Ok(steps.saturating_mul(lines.min(page as u32) as i32))
}

/// The window owns focus traversal, presentation and the ordered edit queue.
pub trait FieldHost {
    fn closing(&self) -> bool;
    /// Maximum document bytes after insertion. Refuse while the host
    /// cannot accept an edit or the field is no longer mounted.
    #[cfg(feature = "field-drop")]
    fn text_drop_limit(&self, _field: &Control) -> Option<usize> {
        None
    }
    fn edit(&self, edit: Edit) -> Result<()>;
    fn submit(&self, field: Field, displayed: u64, revision: u64) -> Result<()>;
    unsafe fn focused(&self, hwnd: HWND) -> Result<()>;
    unsafe fn reveal_area(&self, area: RECT, top: Option<bool>) -> Result<()>;
    unsafe fn traverse(&self, from: HWND, back: bool) -> Result<()>;
    unsafe fn install(&self) -> Result<()>;
    #[cfg(feature = "field-markdown")]
    unsafe fn save(&self, _control: &Control, _repeat: bool) -> Result<bool> {
        Ok(false)
    }
    unsafe fn find(
        &self,
        _control: &Control,
        _open: bool,
        _back: bool,
        _repeat: bool,
    ) -> Result<bool> {
        Ok(false)
    }
}

const HORIZONTAL_PADDING: i32 = 10;

struct Private {
    password: RefCell<Password>,
    access: Element,
}

enum Active {
    Plain(Binding),
    Secure(Focus),
}

enum Input {
    Move(Motion, bool, u16),
    Unit(u16, u16),
    Key(EditKey, u16),
}

#[derive(Clone, Copy)]
enum EditKey {
    #[cfg(feature = "field-markdown")]
    Format(Format),
    #[cfg(feature = "field-markdown")]
    Enter,
    Break,
    Delete {
        forward: bool,
    },
    DeleteWord {
        forward: bool,
    },
    History {
        redo: bool,
    },
}

impl EditKey {
    // An unavailable history step needs no edit notification or repaint.
    fn apply(self, store: &Store, count: u16) -> Result<bool> {
        match self {
            #[cfg(feature = "field-markdown")]
            Self::Format(style) => return store.format(style),
            #[cfg(feature = "field-markdown")]
            Self::Enter => store.enter()?,
            Self::Break => store.insert_breaks(count)?,
            Self::Delete { forward } => store.delete_repeated(forward, count)?,
            Self::DeleteWord { forward } => store.delete_words(forward, count)?,
            Self::History { redo } => return if redo { store.redo() } else { store.undo() },
        }
        Ok(true)
    }
}

struct Drag {
    at: LPARAM,
    word: Option<[usize; 2]>,
    target: EditTarget,
}

struct Pending {
    target: EditTarget,
    inputs: VecDeque<Input>,
}

enum Draw<'a> {
    Full,
    Text,
    Replay(&'a Pending),
    Navigate(Motion),
    Scroll(i32),
}

impl Pending {
    fn key(&self, store: &Store) -> Option<(Motion, bool)> {
        use Motion::*;
        let Input::Move(motion, ..) = *self.inputs.front()? else {
            return None;
        };
        if store.edit_target()? != self.target {
            return None;
        }
        // Page and pointer moves need a painted viewport. Word and
        // document shortcuts can use the live text between row moves.
        for input in &self.inputs {
            match input {
                Input::Move(Left | Right | Up | Down | LineStart | LineEnd, ..)
                | Input::Move(
                    WordLeft | WordRight | ParagraphUp | ParagraphDown | Home | End | SelectAll,
                    ..,
                ) => (),
                Input::Move(..) => break,
                Input::Unit(..) | Input::Key(..) => return Some((motion, store.preparing())),
            }
        }
        Some((motion, false))
    }
}

pub struct Control {
    pub id: Field,
    pub hwnd: HWND,
    pub area: Cell<RECT>,
    pub revision: Cell<u64>,
    active: RefCell<Option<Rc<Active>>>,
    private: Option<Private>,
    access: Option<access::Access>,
    store: RefCell<ComObject<Store>>,
    multiline: bool,
    submit: bool,
    spellcheck: bool,
    pending: Cell<Option<Pending>>,
    wheel: Cell<i32>,
    drag_point: Cell<Option<LPARAM>>,
    drag_timer: Cell<usize>,
    gesture: Cell<Option<Drag>>,
    #[cfg(feature = "field-drop")]
    marker: Cell<Option<RECT>>,
    pub line: Line,
}

impl Control {
    pub unsafe fn new(
        parent: HWND,
        face: &Face,
        revision: u64,
        make_line: impl FnOnce(HWND) -> Result<Line>,
    ) -> Result<Self> {
        let title: Vec<_> = face.label.encode_utf16().chain([0]).collect();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("ExactField"),
            PCWSTR(title.as_ptr()),
            WS_CHILD | WS_TABSTOP,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?;
        let private = if face.secure {
            let password =
                Password::new(face.field, revision, "", i32::MAX as usize).map_err(|_| E_FAIL)?;
            Some(Private {
                password: RefCell::new(password),
                access: Element::new(hwnd, face.label.clone()),
            })
        } else {
            None
        };
        let document = Document::new(face.field, revision, &face.initial).map_err(|_| E_FAIL)?;
        #[cfg(feature = "field-markdown")]
        let document = if face.markdown {
            document.with_markdown()
        } else {
            document
        };
        let scope = face.keyboard.map(|mode| {
            use windows::Win32::UI::TextServices::*;
            match mode {
                Keyboard::Text => IS_TEXT,
                Keyboard::Digits => IS_DIGITS,
                Keyboard::Decimal => IS_NUMBER,
                Keyboard::Email => IS_EMAIL_SMTPEMAILADDRESS,
                Keyboard::Tel => IS_TELEPHONE_FULLTELEPHONENUMBER,
                Keyboard::Url => IS_URL,
                Keyboard::Search => IS_SEARCH,
            }
        });
        let store = if face.read_only {
            Store::read_only(hwnd, document, face.multiline)
        } else {
            Store::open(hwnd, document, face.multiline, scope)
        };
        let access = (!face.secure).then(|| access::Access::new(hwnd, face, store.clone()));
        let line = if face.secure {
            Line::new()?
        } else {
            make_line(hwnd)?
        };
        Ok(Self {
            id: face.field,
            hwnd,
            private,
            access,
            revision: Cell::new(revision),
            area: Cell::default(),
            active: RefCell::default(),
            store: RefCell::new(store),
            multiline: face.multiline,
            submit: face.submit,
            spellcheck: face.spellcheck,
            pending: Cell::default(),
            wheel: Cell::default(),
            drag_point: Cell::default(),
            drag_timer: Cell::default(),
            gesture: Cell::default(),
            #[cfg(feature = "field-drop")]
            marker: Cell::default(),
            line: match &face.placeholder {
                Some((text, color)) => line.with_placeholder(text, *color)?,
                _ => line,
            },
        })
    }

    pub fn set_width(&self, dips: i32) -> Result<()> {
        if self.multiline {
            self.store()
                .set_wrap_width((dips - 2 * HORIZONTAL_PADDING).max(1))?;
        }
        Ok(())
    }

    pub fn fit_text(&self, scale: f32, dpi: u32, area: RECT) -> Result<()> {
        // A fixed box must still show a full row between its focus borders.
        let room = (area.bottom - area.top - 4) as f32;
        let limit = room / (22. * dpi as f32 / 96.);
        self.store().set_text_scale(scale.min(limit.max(1.)))
    }

    pub fn set_limit(&self, limit: Option<u32>) {
        let units = limit.map_or(i32::MAX as usize, |n| n as usize);
        match &self.private {
            Some(private) => private.password.borrow_mut().set_limit(units),
            None => self.store().set_limit(units),
        }
    }

    pub fn store(&self) -> ComObject<Store> {
        self.store.borrow().clone()
    }

    fn still_active(&self, binding: &Rc<Active>) -> bool {
        self.active
            .borrow()
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, binding))
    }

    fn post(&self, window: &dyn FieldHost, mut edit: Edit) -> Result<()> {
        edit.displayed = self.revision.get();
        window.edit(edit)?;
        if self.active.borrow().is_some() {
            unsafe { window.reveal_area(self.area.get(), None)? };
        }
        Ok(())
    }

    #[cfg(feature = "range-text")]
    pub(crate) unsafe fn replace_range(
        &self,
        window: &dyn FieldHost,
        revision: u64,
        edit: &display::TextReplacement,
    ) -> Result<bool> {
        use display::ReplacementSelection;
        use exact_windows_editor::tsf::AfterReplacement;
        self.resume(window, true)?;
        let mode = match edit.selection {
            ReplacementSelection::Start => AfterReplacement::Start,
            ReplacementSelection::End => AfterReplacement::End,
            ReplacementSelection::Select => AfterReplacement::Select,
            ReplacementSelection::Preserve => AfterReplacement::Preserve,
        };
        if self.private.is_some()
            || !self
                .store()
                .replace_range(revision, edit.range, &edit.text, mode)?
        {
            return Ok(false);
        }
        self.flush(window)?;
        self.paint()?;
        Ok(true)
    }

    fn flush(&self, window: &dyn FieldHost) -> Result<()> {
        let store = self.store();
        let edits = store.take_edits();
        let changed = !edits.is_empty();
        for edit in edits {
            self.post(window, edit)?;
        }
        if let Some(access) = &self.access {
            access.composition(&store);
            if changed {
                access.changed();
            }
        }
        Ok(())
    }

    fn change(
        &self,
        window: &dyn FieldHost,
        private: &Private,
        apply: impl FnOnce(&mut Password) -> std::result::Result<Option<Edit>, Refused>,
    ) -> Result<()> {
        let edit = match apply(&mut private.password.borrow_mut()) {
            Err(Refused::TooLong) => return Ok(()),
            other => other.map_err(|_| E_INVALIDARG)?,
        };
        if let Some(edit) = edit {
            self.post(window, edit)?;
        }
        let display = private.password.borrow().display(self.hwnd)?;
        self.mirror(display)
    }

    fn mirror(&self, display: ComObject<Store>) -> Result<()> {
        display.set_text_scale(self.store().text_scale())?;
        display.set_typeface(self.store().typeface())?;
        self.store.replace(display);
        Ok(())
    }

    /// Whether no text service is changing the text.
    #[cfg(feature = "forms")]
    pub fn writable(&self) -> bool {
        let store = self.store();
        store.edit_target().is_some() && !store.has_pending_edits()
    }

    /// Show the app's text in place of the person's. Check `writable` first,
    /// and set the limit again afterwards.
    #[cfg(feature = "forms")]
    pub unsafe fn rewrite(&self, text: &str, caret: usize) -> Result<()> {
        if let Some(private) = &self.private {
            let mut password = Password::new(self.id, self.revision.get(), text, i32::MAX as usize)
                .map_err(|_| E_INVALIDARG)?;
            // A caret inside a grapheme stays at the end.
            let _ = password.select(caret..caret);
            let display = password.display(self.hwnd)?;
            private.password.replace(password);
            self.mirror(display)?;
        } else {
            self.store().rewrite(text, caret)?;
        }
        if let Some(access) = &self.access {
            access.changed();
        }
        self.paint()
    }

    unsafe fn take_pending(&self, store: &Store) -> Option<Pending> {
        let pending = self.pending.take()?;
        if store.edit_target().as_ref() == Some(&pending.target) {
            return Some(pending);
        }
        let _ = MessageBeep(MB_ICONWARNING);
        None
    }

    // Only a visual movement needs the missing geometry. Apply edits
    // directly to the live store until such a movement arrives.
    unsafe fn buffer(&self, window: &dyn FieldHost, mut input: Input) -> Result<bool> {
        if self.private.is_some() {
            return Ok(false);
        }
        let store = self.store();
        let mut request_rows = false;
        let mut pending = match self.take_pending(&store) {
            Some(pending) => pending,
            None => {
                let Input::Move(motion, extend, ref mut count) = input else {
                    return Ok(false);
                };
                request_rows = !store.preparing();
                if store.is_composing() || (request_rows && !self.multiline) {
                    return Ok(false);
                }
                if Self::try_move(&store, motion, extend, count)? {
                    if request_rows || store.caret_in_last_view() {
                        self.paint()?;
                    } else {
                        // Let the next paint redirect the worker without
                        // submitting intermediate positions in a key burst.
                        InvalidateRect(Some(self.hwnd), None, false).ok()?;
                    }
                    return Ok(true);
                }
                let Some(target) = store.edit_target() else {
                    return Ok(true);
                };
                Pending {
                    target,
                    inputs: VecDeque::new(),
                }
            }
        };
        pending.inputs.push_back(input);
        let full = pending.inputs.len() >= 64;
        self.pending.set(Some(pending));
        if full {
            self.resume(window, true)?;
        } else if request_rows {
            // A movement past the painted margin can be the first
            // request for an otherwise invisible paragraph.
            self.paint()?;
            if !store.preparing() {
                self.resume(window, false)?;
            }
        }
        Ok(true)
    }

    unsafe fn resume(&self, window: &dyn FieldHost, force: bool) -> Result<()> {
        let store = self.store();
        let Some(mut pending) = self.take_pending(&store) else {
            return Ok(());
        };
        let Some(active) = self.active.borrow().clone() else {
            return Ok(());
        };
        let Active::Plain(binding) = active.as_ref() else {
            return Ok(());
        };
        let service = store.service_epoch();
        while let Some(input) = pending.inputs.pop_front() {
            match input {
                Input::Move(motion, extend, mut count) => {
                    if force || !store.preparing() {
                        self.navigate(motion, extend, count)?;
                    } else if !Self::try_move(&store, motion, extend, &mut count)? {
                        let Some(target) = store.edit_target() else {
                            return self.paint();
                        };
                        pending.target = target;
                        pending
                            .inputs
                            .push_front(Input::Move(motion, extend, count));
                        self.pending.set(Some(pending));
                        return Ok(());
                    }
                }
                Input::Unit(unit, count) => {
                    binding.repeated_character(unit, count)?;
                    self.flush(window)?;
                }
                Input::Key(key, count) => {
                    if key.apply(&store, count)? {
                        self.flush(window)?;
                    }
                }
            }
            if !pending.inputs.is_empty() && store.service_epoch() != service {
                let _ = MessageBeep(MB_ICONWARNING);
                return self.paint();
            }
            if matches!(pending.inputs.front(), Some(Input::Move(..))) {
                let Some(target) = store.edit_target() else {
                    return self.paint();
                };
                pending.target = target;
                self.draw(if force {
                    Draw::Text
                } else {
                    Draw::Replay(&pending)
                })?;
                if store.edit_target().as_ref() != Some(&pending.target) {
                    let _ = MessageBeep(MB_ICONWARNING);
                    return Ok(());
                }
            }
            if !self.still_active(&active) {
                return Ok(());
            }
        }
        self.paint()
    }

    fn try_move(store: &Store, motion: Motion, extend: bool, count: &mut u16) -> Result<bool> {
        loop {
            match store.advance(motion, extend, *count) {
                Ok(0) => return Ok(true),
                Ok(left) => *count = left,
                Err(e) if e.code() == TS_E_NOLAYOUT => return Ok(false),
                Err(e) => return Err(e),
            }
            // A page step depends on the caret's new position on screen.
            if matches!(motion, Motion::PageUp | Motion::PageDown) {
                return Ok(false);
            }
        }
    }

    unsafe fn navigate(&self, motion: Motion, extend: bool, mut count: u16) -> Result<()> {
        let store = self.store();
        let mut retried = None;
        while !Self::try_move(&store, motion, extend, &mut count)? {
            if retried == Some(count) {
                return Err(TS_E_NOLAYOUT.into());
            }
            retried = Some(count);
            self.draw(Draw::Navigate(motion))?;
        }
        if let Some(private) = &self.private {
            private
                .password
                .borrow_mut()
                .select_mask(store.selection())
                .map_err(|_| E_INVALIDARG)?;
        }
        Ok(())
    }

    unsafe fn paint(&self) -> Result<()> {
        self.draw(Draw::Text)
    }

    unsafe fn draw(&self, request: Draw<'_>) -> Result<()> {
        #[cfg(feature = "field-drop")]
        self.marker.set(None);
        let mut rect = RECT::default();
        GetClientRect(self.hwnd, &mut rect)?;
        if rect.right <= 0 || rect.bottom <= 0 {
            return self.store().clear_caret();
        }
        let dpi = GetDpiForWindow(self.hwnd);
        let unit = |n: i32| (n * dpi as i32 + 48) / 96;
        let mut content = rect;
        content.left = unit(HORIZONTAL_PADDING);
        let store = self.store();
        let text = store.text_scale() * dpi as f32 / 96.;
        let center = |height: f32| ((rect.bottom - (height * text).round() as i32) / 2).max(2);
        content.top = match (self.multiline, store.text_scale() > 1.) {
            (true, true) => unit(8).min(center(22.)),
            (true, false) => unit(8),
            (false, _) => center(21.),
        };
        content.right -= unit(HORIZONTAL_PADDING);
        content.bottom -= if self.multiline { content.top } else { 2 };
        if store.typeface().is_some() {
            // The page draws the border and padding around this window.
            content = rect;
        }
        let visible = content.right > content.left && content.bottom > content.top;
        if matches!(request, Draw::Full) {
            let dc = GetDC(Some(self.hwnd));
            if dc.is_invalid() {
                return Err(E_FAIL.into());
            }
            if visible {
                ExcludeClipRect(dc, content.left, content.top, content.right, content.bottom);
            }
            let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
            let colors = self.line.contrast();
            SetDCBrushColor(dc, colors.map_or(COLORREF(0xffffff), |c| c.paper));
            FillRect(dc, &rect, brush);
            let focused = GetFocus() == self.hwnd;
            let border = COLORREF(if focused { 0x765f16 } else { 0xd6cbc2 });
            SetDCBrushColor(dc, colors.map_or(border, |c| c.text));
            FrameRect(dc, &rect, brush);
            if focused {
                let _ = InflateRect(&mut rect, -1, -1);
                FrameRect(dc, &rect, brush);
            }
            ReleaseDC(Some(self.hwnd), dc);
        }
        if visible {
            let (scroll, key) = match request {
                Draw::Navigate(motion) => {
                    return self.line.paint_for_navigation(&store, content, dpi, motion)
                }
                Draw::Scroll(lines) => (lines, None),
                Draw::Replay(tail) => (0, tail.key(&store)),
                Draw::Text | Draw::Full => {
                    let pending = self.pending.take();
                    let queued = pending.as_ref().and_then(|p| p.key(&store));
                    self.pending.set(pending);
                    (0, queued)
                }
            };
            let result = if let Some((motion, editing)) = key {
                self.line
                    .prepare_for_key(&store, content, dpi, motion, editing)
            } else {
                self.line.draw(&store, content, dpi, scroll).map(|_| ())
            };
            if let Err(err) = result {
                if err.code() != TS_E_NOLAYOUT {
                    return Err(err);
                }
            } else if let Some(access) = &self.access {
                access.selection_changed(&store);
            }
        } else {
            self.store().clear_caret()?;
        }
        Ok(())
    }

    pub unsafe fn invalidate(&self, msg: u32) -> Result<()> {
        if self.active.borrow().is_some() {
            self.store().clear_caret()?;
        }
        if matches!(msg, WM_FONTCHANGE | WM_SETTINGCHANGE) {
            self.store().invalidate_layout();
        } else {
            self.store().invalidate_geometry();
        }
        InvalidateRect(Some(self.hwnd), None, false).ok()
    }

    unsafe fn point(&self, at: LPARAM, msg: u32, extend: bool) -> Result<()> {
        let store = self.store();
        let mut word = match self.gesture.take() {
            Some(d) if store.edit_target().as_ref() != Some(&d.target) => return ReleaseCapture(),
            // A second hit at the same edge would scroll one extra step.
            Some(d) if msg == WM_LBUTTONUP && d.at == at => return Ok(()),
            Some(d) => d.word,
            None => None,
        };
        let mut point = POINT {
            x: at.0 as i16 as i32,
            y: (at.0 >> 16) as i16 as i32,
        };
        ClientToScreen(self.hwnd, &mut point).ok()?;
        let motion = match word {
            Some(origin) => Motion::ExtendWord(point, origin),
            None if msg != WM_LBUTTONDBLCLK => Motion::ScreenPoint(point),
            None if self.private.is_some() => Motion::SelectAll,
            None => Motion::WordAt(point),
        };
        self.navigate(motion, extend, 1)?;
        if msg != WM_LBUTTONUP && GetCapture() == self.hwnd {
            let Some(target) = store.edit_target() else {
                return ReleaseCapture();
            };
            if matches!(motion, Motion::WordAt(_)) {
                word = Some(store.word_drag_origin(extend)?);
            }
            self.gesture.set(Some(Drag { at, word, target }));
        }
        self.paint()
    }

    unsafe fn stop_scroll(&self) -> Result<()> {
        if self.drag_point.take().is_some() {
            KillTimer(Some(self.hwnd), self.drag_timer.get())?;
        }
        Ok(())
    }

    unsafe fn drag(&self, window: &dyn FieldHost, point: LPARAM, msg: u32) -> Result<()> {
        self.resume(window, true)?;
        if GetCapture() != self.hwnd || GetFocus() != self.hwnd {
            return self.stop_scroll();
        }
        let mut area = RECT::default();
        GetClientRect(self.hwnd, &mut area)?;
        let (along, edge) = if self.multiline {
            (point.0 >> 16, area.bottom)
        } else {
            (point.0, area.right)
        };
        if msg == WM_LBUTTONUP || (0..edge).contains(&(along as i16 as i32)) {
            self.stop_scroll()?;
            return self.point(point, msg, true);
        }
        // Mouse report rates vary. Advance on a timer while outside.
        if msg == WM_MOUSEMOVE {
            if self.drag_point.replace(Some(point)).is_some() {
                return Ok(());
            }
            // A canceled timer can still have a message waiting.
            let id = self.drag_timer.get().wrapping_add(1).max(1);
            self.drag_timer.set(id);
            if SetTimer(Some(self.hwnd), id, 50, None) == 0 {
                self.drag_point.take();
            }
        }
        let before = self.store().selection();
        self.point(point, msg, true)?;
        if before == self.store().selection() {
            self.stop_scroll()?;
        }
        Ok(())
    }

    unsafe fn transfer(&self, window: &dyn FieldHost, command: u32) -> Result<()> {
        self.transfer_with(window, command, |store| {
            clipboard::replacement(self.hwnd, store, command, self.multiline)
        })
    }

    pub unsafe fn transfer_with(
        &self,
        window: &dyn FieldHost,
        command: u32,
        resolve: impl FnOnce(&Store) -> Result<Option<String>>,
    ) -> Result<()> {
        self.resume(window, true)?;
        let Some(active) = self.active.borrow().clone() else {
            return Ok(());
        };
        let store = self.store();
        if store.is_read_only() && command != WM_COPY {
            return Ok(());
        }
        let Some(target) = store.edit_target() else {
            return Ok(());
        };
        let guarded = if let Active::Secure(focus) = active.as_ref() {
            if !matches!(command, WM_PASTE | WM_CLEAR) {
                return Ok(());
            }
            focus.check()?;
            Some(focus)
        } else {
            None
        };
        if GetFocus() != self.hwnd {
            return Ok(());
        }
        let result = resolve(&store);
        let text = match result {
            Ok(Some(text)) => text,
            Ok(None) => return Ok(()),
            Err(_) => {
                let _ = MessageBeep(MB_ICONWARNING);
                return Ok(());
            }
        };
        if GetFocus() != self.hwnd
            || !self.still_active(&active)
            || !std::ptr::eq(self.store().as_ref(), store.as_ref())
            || store.edit_target() != Some(target)
        {
            return Ok(());
        }
        if let Some(private) = &self.private {
            guarded.ok_or(E_UNEXPECTED)?.check()?;
            self.change(window, private, |p| p.insert(&text))?;
        } else {
            store.insert(&text)?;
            self.flush(window)?;
        }
        self.paint()
    }

    // Menu commands and WM_UNDO require the result before returning.
    unsafe fn history(&self, window: &dyn FieldHost, redo: bool) -> Result<bool> {
        self.resume(window, true)?;
        self.edit_key(window, EditKey::History { redo }, 1)
    }

    unsafe fn edit_key(&self, window: &dyn FieldHost, key: EditKey, count: u16) -> Result<bool> {
        if self.private.is_some() || self.store.borrow().is_read_only() {
            return Ok(false);
        }
        if self.buffer(window, Input::Key(key, count))? || !key.apply(&self.store(), count)? {
            return Ok(false);
        }
        self.flush(window)?;
        self.paint()?;
        Ok(true)
    }

    unsafe fn character(&self, window: &dyn FieldHost, unit: u16, count: u16) -> Result<bool> {
        let active = self.active.borrow().clone();
        match active.as_deref() {
            Some(Active::Plain(binding)) => {
                if self.buffer(window, Input::Unit(unit, count))?
                    || !binding.repeated_character(unit, count)?
                {
                    return Ok(false);
                }
                self.flush(window)?;
            }
            Some(Active::Secure(focus)) => {
                let Some(ch) = focus.character(unit, &self.store())? else {
                    return Ok(false);
                };
                let private = self.private.as_ref().ok_or(E_UNEXPECTED)?;
                self.change(window, private, |p| p.type_character(ch, count))?;
            }
            None => return Ok(false),
        }
        Ok(true)
    }

    pub unsafe fn characters(
        &self,
        window: &dyn FieldHost,
        msg: MSG,
        next: impl FnMut() -> Option<MSG>,
    ) -> Result<Option<MSG>> {
        let (following, changed) = self
            .store()
            .with_appends(|| self.collect_characters(window, msg, next))?;
        if changed {
            // A text service can write in response to the combined change.
            if self.multiline {
                self.flush(window)?;
            }
            self.paint()?;
        }
        Ok(following)
    }

    unsafe fn collect_characters(
        &self,
        window: &dyn FieldHost,
        mut msg: MSG,
        mut next: impl FnMut() -> Option<MSG>,
    ) -> Result<(Option<MSG>, bool)> {
        const MAX_UNITS: usize = 32;
        let mut remaining = MAX_UNITS;
        let mut changed = false;
        let following = loop {
            let unit = msg.wParam.0 as u16;
            let count = (msg.lParam.0 as u16).max(1);
            // The high surrogate already cost one unit. Each extra
            // copy completed by the low surrogate needs both halves.
            let width = if (0xdc00..=0xdfff).contains(&unit) {
                2
            } else {
                1
            };
            let units = 1 + usize::from(count - 1) * width;
            if units > remaining && remaining != MAX_UNITS {
                break Some(msg);
            }
            changed |= self.character(window, unit, count)?;
            // Each edit belongs to the frame shown before this input.
            window.install()?;
            if units >= remaining || self.private.is_some() || window.closing() {
                break None;
            }
            remaining -= units;
            let Some(peeked) = next() else { break None };
            // A sent close or focus change can run inside PeekMessage.
            if window.closing()
                || peeked.hwnd != self.hwnd
                || peeked.message != WM_CHAR
                || GetFocus() != self.hwnd
            {
                break Some(peeked);
            }
            msg = peeked;
        };
        Ok((following, changed))
    }

    pub unsafe fn finish_input(&self, window: &dyn FieldHost) -> Result<()> {
        self.resume(window, true)?;
        self.flush(window)
    }

    pub unsafe fn prepare_command(&self, window: &dyn FieldHost) -> Result<bool> {
        self.finish_input(window)?;
        let store = self.store();
        if GetFocus() != self.hwnd || store.edit_target().is_none() {
            return Ok(false);
        }
        store.stop_group();
        Ok(true)
    }

    pub unsafe fn key(&self, window: &dyn FieldHost, msg: &MSG) -> Result<bool> {
        if !matches!(msg.message, WM_KEYDOWN | WM_KEYUP) {
            return Ok(false);
        }
        if GetFocus() != self.hwnd {
            return Ok(true);
        }
        let down = msg.message == WM_KEYDOWN;
        // A service can end composition inside TestKeyDown without eating Enter.
        let displayed = self.revision.get();
        let first_enter = down
            && msg.wParam.0 == VK_RETURN.0 as usize
            && msg.lParam.0 & (1 << 30) == 0
            && !self.store().is_composing();
        let active = self.active.borrow().clone();
        if let Some(Active::Plain(binding)) = active.as_deref() {
            if binding.key(down, msg.wParam, msg.lParam)? {
                ValidateRect(Some(self.hwnd), None).ok()?;
                self.flush(window)?;
                self.draw(Draw::Full)?;
                self.resume(window, false)?;
                return Ok(true);
            }
        }
        if !down {
            return Ok(false);
        }
        let shift = GetKeyState(VK_SHIFT.0.into()) < 0;
        let ctrl = GetKeyState(VK_CONTROL.0.into()) < 0 && GetKeyState(VK_MENU.0.into()) >= 0;
        let key = VIRTUAL_KEY(msg.wParam.0 as u16);
        let count = (msg.lParam.0 as u16).max(1);
        // Shift+Delete cuts only if the preceding keys left a selection.
        if (key == VK_DELETE && shift && !ctrl) || (key == VK_RETURN && !self.multiline) {
            self.resume(window, true)?;
        }
        #[cfg(feature = "field-markdown")]
        if let Some(style) = match (ctrl, shift, key) {
            (true, false, VK_B) => Some(Format::Bold),
            (true, false, VK_I) => Some(Format::Italic),
            (true, false, VK_K) => Some(Format::Link),
            (true, true, VK_T) => Some(Format::Task),
            (true, true, VK_RETURN) => Some(Format::ToggleTask),
            _ => None,
        } {
            if self.store().markdown()?.is_some() {
                if msg.lParam.0 & (1 << 30) == 0 {
                    self.edit_key(window, EditKey::Format(style), 1)?;
                }
                return Ok(true);
            }
        }
        let ctrl_enter = key == VK_RETURN
            && self.multiline
            && self.submit
            && ctrl
            && !shift
            && GetKeyState(VK_LWIN.0.into()) >= 0
            && GetKeyState(VK_RWIN.0.into()) >= 0;
        match key {
            #[cfg(feature = "field-markdown")]
            VK_S if ctrl && !shift && self.multiline && self.private.is_none() => {
                return window.save(self, msg.lParam.0 & (1 << 30) != 0);
            }
            VK_F | VK_F3
                if self.multiline
                    && self.private.is_none()
                    && ((key == VK_F && ctrl && !shift)
                        || (key == VK_F3 && !ctrl && GetKeyState(VK_MENU.0.into()) >= 0)) =>
            {
                return window.find(self, key == VK_F, shift, msg.lParam.0 & (1 << 30) != 0);
            }
            VK_C | VK_INSERT if ctrl => self.transfer(window, WM_COPY)?,
            VK_X if ctrl => self.transfer(window, WM_CUT)?,
            VK_V if ctrl => self.transfer(window, WM_PASTE)?,
            VK_INSERT if shift => self.transfer(window, WM_PASTE)?,
            VK_DELETE if shift && !ctrl && !self.store().selection().is_empty() => {
                self.transfer(window, WM_CUT)?
            }
            VK_Z | VK_Y if ctrl => {
                let redo = key == VK_Y || shift;
                self.edit_key(window, EditKey::History { redo }, 1)?;
            }
            VK_TAB => {
                drop(active);
                window.traverse(self.hwnd, shift)?;
            }
            #[cfg(feature = "field-markdown")]
            VK_RETURN if self.multiline && first_enter && !shift && !ctrl && count == 1 => {
                self.edit_key(window, EditKey::Enter, count)?;
            }
            VK_RETURN if self.multiline && !ctrl_enter => {
                self.edit_key(window, EditKey::Break, count)?;
            }
            VK_RETURN if self.submit => {
                let valid = if self.multiline {
                    count == 1
                } else {
                    !ctrl && !shift
                };
                if !first_enter || !valid {
                    return Ok(true);
                }
                self.flush(window)?;
                if GetFocus() != self.hwnd || !active.as_ref().is_some_and(|a| self.still_active(a))
                {
                    return Ok(true);
                }
                let store = self.store();
                if let Some((field, revision)) = store.command_target() {
                    store.stop_group();
                    window.submit(field, displayed, revision)?;
                }
            }
            VK_DELETE | VK_BACK => {
                let forward = key == VK_DELETE;
                if let Some(private) = &self.private {
                    self.change(window, private, |p| p.delete_key(forward, ctrl, count))?;
                    self.paint()?;
                } else {
                    let edit = if ctrl {
                        EditKey::DeleteWord { forward }
                    } else {
                        EditKey::Delete { forward }
                    };
                    self.edit_key(window, edit, count)?;
                }
            }
            _ => {
                let motion = match key {
                    VK_A if ctrl => Motion::SelectAll,
                    VK_LEFT if ctrl && self.private.is_some() => Motion::Home,
                    VK_RIGHT if ctrl && self.private.is_some() => Motion::End,
                    VK_LEFT if ctrl => Motion::WordLeft,
                    VK_RIGHT if ctrl => Motion::WordRight,
                    VK_LEFT => Motion::Left,
                    VK_RIGHT => Motion::Right,
                    VK_PRIOR if self.multiline && !ctrl => Motion::PageUp,
                    VK_NEXT if self.multiline && !ctrl => Motion::PageDown,
                    VK_UP if self.multiline && ctrl => Motion::ParagraphUp,
                    VK_DOWN if self.multiline && ctrl => Motion::ParagraphDown,
                    VK_UP if self.multiline => Motion::Up,
                    VK_DOWN if self.multiline => Motion::Down,
                    VK_HOME if self.multiline && !ctrl => Motion::LineStart,
                    VK_END if self.multiline && !ctrl => Motion::LineEnd,
                    VK_HOME => Motion::Home,
                    VK_END => Motion::End,
                    _ => return Ok(false),
                };
                window.reveal_area(self.area.get(), None)?;
                if !self.buffer(window, Input::Move(motion, shift, count))? {
                    self.navigate(motion, shift, count)?;
                    self.paint()?;
                }
            }
        }
        Ok(true)
    }

    pub unsafe fn handle(
        &self,
        window: &dyn FieldHost,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> Result<LRESULT> {
        self.store().finish_appends()?;
        let handled = match (&self.access, &self.private) {
            (Some(access), _) if msg == WM_GETOBJECT => access.message(w, l),
            (_, Some(p)) => p.access.message(msg, w, l),
            _ => None,
        };
        if let Some(result) = handled {
            return Ok(result);
        }
        let drag = match msg {
            WM_MOUSEMOVE | WM_LBUTTONUP if GetCapture() == self.hwnd => Some(l),
            WM_TIMER if w.0 == self.drag_timer.get() => self.drag_point.get(),
            _ => None,
        };
        // End capture even if layout fails on the last hit.
        let result = drag.map(|at| self.drag(window, at, msg));
        if matches!(
            msg,
            WM_CANCELMODE | WM_KILLFOCUS | WM_CAPTURECHANGED | WM_LBUTTONUP
        ) {
            self.gesture.take();
            self.stop_scroll()?;
            if msg != WM_CAPTURECHANGED && GetCapture() == self.hwnd {
                ReleaseCapture()?;
            }
        }
        if let Some(result) = result {
            return result.map(|_| LRESULT(0));
        }
        let press = matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK);
        if press || matches!(msg, WM_KILLFOCUS | WM_MOUSEWHEEL) {
            self.resume(window, true)?;
        }
        match msg {
            REVEAL_RANGE => {
                window.reveal_area(self.area.get(), Some(w.0 != 0))?;
                InvalidateRect(Some(self.hwnd), None, false).ok()?;
                return Ok(LRESULT(1));
            }
            WM_SETFOCUS => {
                window.focused(self.hwnd)?;
                let active = if self.private.is_some() {
                    Active::Secure(Focus::acquire(self.hwnd)?)
                } else {
                    let store = self.store();
                    if !store.is_read_only() {
                        store.enable_history();
                    }
                    store.repaint_on_service_edit();
                    Active::Plain(Binding::focus(&store)?)
                };
                if GetFocus() == self.hwnd {
                    self.active.replace(Some(Rc::new(active)));
                }
                self.draw(Draw::Full)?;
            }
            WM_CONTEXTMENU => self.menu_with(window, l, |menu, at| {
                TrackPopupMenuEx(
                    menu,
                    (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0,
                    at.x,
                    at.y,
                    self.hwnd,
                    None,
                )
                .0 as u32
            })?,
            WM_COPY | WM_CUT | WM_PASTE | WM_CLEAR => self.transfer(window, msg)?,
            WM_UNDO if GetFocus() == self.hwnd => {
                return Ok(LRESULT(self.history(window, false)? as isize))
            }
            WM_KILLFOCUS => {
                self.store().clear_caret()?;
                drop(self.active.take());
                self.flush(window)?;
                self.draw(Draw::Full)?;
            }
            WM_UNICHAR if w.0 == UNICODE_NOCHAR as usize => return Ok(LRESULT(1)),
            WM_CHAR | WM_UNICHAR => {
                if GetFocus() != self.hwnd {
                    return Ok(LRESULT(0));
                }
                let mut units = [0; 2];
                let text = if msg == WM_UNICHAR {
                    let Some(ch) = u32::try_from(w.0).ok().and_then(char::from_u32) else {
                        return Ok(LRESULT(0));
                    };
                    ch.encode_utf16(&mut units)
                } else {
                    units[0] = w.0 as u16;
                    &mut units[..1]
                };
                let mut changed = false;
                for &unit in text.iter() {
                    changed |= self.character(window, unit, l.0 as u16)?;
                }
                if changed {
                    self.paint()?;
                }
            }
            WM_MOUSEWHEEL if self.multiline => {
                let lines = wheel_lines(&self.wheel, w, i32::MAX)?;
                if lines != 0 {
                    self.draw(Draw::Scroll(lines))?;
                }
            }
            _ if press => {
                let _ = SetFocus(Some(self.hwnd));
                if GetFocus() == self.hwnd {
                    self.paint()?;
                    self.gesture.take();
                    if msg == WM_LBUTTONDOWN || self.private.is_none() {
                        SetCapture(self.hwnd);
                    }
                    const MK_SHIFT: usize = 0x0004;
                    self.point(l, msg, w.0 & MK_SHIFT != 0)?;
                }
            }
            WM_MOVE | WM_SIZE => self.invalidate(msg)?,
            WM_PAINT => {
                ValidateRect(Some(self.hwnd), None).ok()?;
                self.flush(window)?;
                self.draw(Draw::Full)?;
                self.resume(window, false)?;
            }
            _ => return Ok(DefWindowProcW(self.hwnd, msg, w, l)),
        }
        Ok(LRESULT(0))
    }
}
