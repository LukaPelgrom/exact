mod button;
#[cfg(feature = "documents")]
mod find;
#[cfg(feature = "apps")]
mod menu;
#[cfg(feature = "documents")]
mod outline;
mod paint;
#[cfg(feature = "documents")]
mod save;
#[cfg(test)]
#[path = "../tests/desktop/services.rs"]
mod services;
#[cfg(feature = "format-bar")]
mod toolbar;

use crate::delivery::{Event, Queue, Viewport, TURN};
use button::PushButton;
use display::Rect;
use exact_windows::field::{wheel_lines, Control, FieldHost};
use exact_windows_editor::{tsf::Contrast, Edit};
use exact_windows_form::{Button, Face, FormPlan, Page};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    rc::Rc,
    sync::mpsc::{sync_channel, Receiver, SyncSender},
    thread,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::SetScrollInfo, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use windows::{Foundation::TypedEventHandler, UI::ViewManagement::UISettings};
use windows_core::{w, Error, Result};

const READY: u32 = WM_APP + 1;
const SETTINGS_CHANGED: u32 = WM_APP + 3;
struct FormSettings {
    source: UISettings,
    scale: Option<i64>,
    colors: Option<i64>,
}

impl FormSettings {
    fn watch(hwnd: HWND) -> Result<Self> {
        use windows::Win32::System::WinRT::IActivationFactory;
        use windows_core::{factory, Interface};

        // UISettings::new caches the activation factory beyond OLE shutdown.
        let activation = factory::<UISettings, IActivationFactory>()?;
        let source: UISettings = unsafe { activation.ActivateInstance()?.cast()? };
        // Windows can notify on another thread. Read the latest value
        // on the owner thread even if several changes arrive together.
        let handle = hwnd.0 as usize;
        let changed = TypedEventHandler::new(move |_, _| unsafe {
            PostMessageW(
                Some(HWND(handle as _)),
                SETTINGS_CHANGED,
                WPARAM(0),
                LPARAM(0),
            )
        });
        Ok(Self {
            scale: source.TextScaleFactorChanged(&changed).ok(),
            colors: source.ColorValuesChanged(&changed).ok(),
            source,
        })
    }
}

impl Drop for FormSettings {
    fn drop(&mut self) {
        if let Some(token) = self.scale {
            let _ = self.source.RemoveTextScaleFactorChanged(token);
        }
        if let Some(token) = self.colors {
            let _ = self.source.RemoveColorValuesChanged(token);
        }
    }
}

unsafe fn contrast() -> Result<Option<Contrast>> {
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    let mut state = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    SystemParametersInfoW(
        SPI_GETHIGHCONTRAST,
        state.cbSize,
        Some((&raw mut state).cast()),
        Default::default(),
    )?;
    Ok(state
        .dwFlags
        .contains(HCF_HIGHCONTRASTON)
        .then(|| Contrast {
            paper: COLORREF(GetSysColor(COLOR_WINDOW)),
            text: COLORREF(GetSysColor(COLOR_WINDOWTEXT)),
        }))
}

const TEXT_SCALE: windows_core::PCWSTR = w!("Exact.Form.TextScale");
const DARK_MODE: windows_core::PCWSTR = w!("Exact.Form.DarkMode");

unsafe fn scroll_info(hwnd: HWND) -> SCROLLINFO {
    let mut info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_ALL,
        ..Default::default()
    };
    let _ = GetScrollInfo(hwnd, SB_VERT, &mut info);
    info
}

impl Viewport {
    unsafe fn read(hwnd: HWND) -> Result<Self> {
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r)?;
        Ok(Self {
            pixels: (r.right, r.bottom),
            dpi: GetDpiForWindow(hwnd).max(1),
            contrast: contrast()?,
            dark: !GetPropW(hwnd, DARK_MODE).0.is_null(),
            // The presenter reads the same size preference without touching the window thread's fields.
            text_scale: f32::from_bits(GetPropW(hwnd, TEXT_SCALE).0 as u32).max(1.),
            offset: scroll_info(hwnd).nPos,
        })
    }

    fn scale(self) -> f32 {
        self.dpi as f32 / 96.
    }

    fn size(self) -> (u32, u32) {
        let unit = |n| (n as f32 / self.scale()).round().max(1.) as u32;
        (unit(self.pixels.0), unit(self.pixels.1))
    }

    fn physical(self, r: Rect) -> RECT {
        let px = |n| (n as f32 * self.scale()).round() as i32;
        RECT {
            left: px(r.x),
            top: px(r.y),
            right: px(r.x + r.w),
            bottom: px(r.y + r.h),
        }
    }
}

#[derive(Clone, Copy)]
enum Redraw {
    Idle,
    Pending,
    Again,
}

struct PaintReply {
    #[cfg(feature = "documents")]
    notice: Option<save::Notice>,
    #[cfg(feature = "apps")]
    menu: Option<exact_windows_form::Menu>,
    content_height: i32,
    requested: bool,
    fields: Vec<Face>,
    buttons: Vec<Button>,
    revision: u64,
    view: Option<Viewport>,
}

fn engine(
    plan: FormPlan,
    #[cfg(feature = "documents")] file: Option<crate::files::Document>,
    handle: usize,
    mut view: Viewport,
    incoming: Receiver<Event>,
    published: SyncSender<PaintReply>,
) -> std::result::Result<(), String> {
    let mut form = plan.open(view.size())?;
    #[cfg(feature = "documents")]
    let mut saves = save::Saves::open(&mut form, file)?;
    let (frames, pages) = sync_channel(0);
    let (done, results) = sync_channel(0);
    thread::scope(|scope| {
        let presenter = scope.spawn(move || paint::present(handle, pages, done));
        let mut next = None;
        let mut pending = None;
        'running: loop {
            if pending.is_none() {
                let available = next.take().into_iter().chain(incoming.try_iter());
                for event in available.take(TURN) {
                    // A turn can retire a target while its old frame still accepts input.
                    match event {
                        Event::Edit(edit) if form.accepts_field(edit.field, edit.displayed) => {
                            form.edit(edit)?;
                            #[cfg(feature = "documents")]
                            saves.changed();
                        }
                        Event::Submit {
                            field,
                            displayed,
                            revision,
                        } if form.accepts_field(field, displayed) => {
                            form.submit(field, displayed, revision)?
                        }
                        Event::Press { button, displayed }
                            if form.accepts_button(button, displayed) =>
                        {
                            form.press(button, displayed)?
                        }
                        Event::Edit(_) | Event::Press { .. } | Event::Submit { .. } => (),
                        Event::Back => form.back()?,
                        Event::Paint(size) => pending = Some(size),
                        #[cfg(feature = "documents")]
                        Event::Deactivate => saves.expedite(),
                        #[cfg(feature = "documents")]
                        Event::Save => saves.write(&mut form, false),
                        #[cfg(feature = "documents")]
                        Event::SaveAs(path) => {
                            saves.save_as(&mut form, &path);
                            break;
                        }
                        Event::Close => {
                            #[cfg(feature = "documents")]
                            if !saves.close(&mut form) {
                                break;
                            }
                            break 'running;
                        }
                    }
                }
            }
            #[cfg(feature = "documents")]
            saves.checkpoint(&mut form);
            let mut requested = false;
            if let Some(size) = pending {
                if form.resize_scaled(size.size(), size.text_scale)? {
                    form.scroll_root(size.offset as u32)?;
                    requested = true;
                    view = size;
                    pending = None;
                }
            }
            form.set_dark(view.dark);
            if frames.send((form.stage()?, view)).is_err() {
                break;
            }
            let Ok((page, displayed)) = results.recv() else {
                break;
            };
            // Retire the engine revision at its original size. Only a
            // copied page may advance the fields on the window thread.
            let stale = form.present(page.painted)?;
            if published
                .send(PaintReply {
                    #[cfg(feature = "documents")]
                    notice: saves.notice.take(),
                    #[cfg(feature = "apps")]
                    menu: page.menu,
                    requested,
                    content_height: page.content_height,
                    fields: page.fields,
                    buttons: page.buttons,
                    revision: page.revision,
                    view: displayed,
                })
                .is_err()
            {
                break;
            }
            unsafe {
                PostMessageW(Some(HWND(handle as _)), READY, WPARAM(0), LPARAM(0))
                    .map_err(|e| e.to_string())?;
            }
            if !stale && pending.is_none() {
                #[cfg(feature = "documents")]
                if let Some(wait) = saves.wait() {
                    match incoming.recv_timeout(wait) {
                        Ok(event) => next = Some(event),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (),
                        Err(_) => break,
                    }
                    continue;
                }
                let Ok(event) = incoming.recv() else { break };
                next = Some(event);
            }
        }
        drop(frames);
        presenter
            .join()
            .map_err(|_| "form presenter panicked")?
            .map_err(|e| e.to_string())
    })
}

#[derive(Default)]
struct Children {
    fields: Vec<Rc<Control>>,
    buttons: Vec<Rc<PushButton>>,
    order: Vec<HWND>,
}

#[derive(Clone, Copy, PartialEq)]
enum Shutdown {
    Open,
    Requested,
    Sent,
}

struct Window {
    hwnd: HWND,
    #[cfg(feature = "apps")]
    menu: std::cell::OnceCell<menu::Bar>,
    #[cfg(feature = "documents")]
    document: bool,
    #[cfg(feature = "field-drop")]
    drop_host: std::cell::OnceCell<std::rc::Weak<dyn FieldHost>>,
    #[cfg(feature = "field-drop")]
    receiver: Cell<Option<exact_windows::field::TextReceiver>>,
    #[cfg(feature = "documents")]
    picker: save::Picker,
    #[cfg(feature = "note-search")]
    initial_caret: Cell<Option<usize>>,
    #[cfg(feature = "documents")]
    outline: RefCell<Option<Rc<outline::Browser>>>,
    #[cfg(feature = "documents")]
    format_target: Cell<Option<exact_windows_editor::tsf::EditTarget>>,
    #[cfg(feature = "format-bar")]
    toolbar: std::cell::OnceCell<toolbar::Bar>,
    #[cfg(feature = "documents")]
    find: std::cell::OnceCell<Box<find::Find>>,
    settings: Option<FormSettings>,
    shown: Cell<Option<Viewport>>,
    wheel: Cell<i32>,
    routed: bool,
    outbox: RefCell<Queue>,
    received: Receiver<PaintReply>,
    children: RefCell<Rc<Children>>,
    installing: Cell<bool>,
    #[cfg(feature = "gpu-fields")]
    device: exact_windows_editor::tsf::FieldDevice,
    #[cfg(feature = "gpu-fields")]
    session_events: bool,
    last: Cell<HWND>,
    shutdown: Cell<Shutdown>,
    redraw: Cell<Redraw>,
}

unsafe fn place(hwnd: HWND, r: RECT) -> Result<()> {
    SetWindowPos(
        hwnd,
        None,
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
        SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
    )
}

impl FieldHost for Window {
    fn closing(&self) -> bool {
        self.shutdown.get() != Shutdown::Open
    }

    #[cfg(feature = "field-drop")]
    fn text_drop_limit(&self, field: &Control) -> Option<usize> {
        if !self.document
            || self.installing.get()
            || self.picker.active()
            || self.outline.try_borrow().ok()?.is_some()
            || self.find.get().is_some_and(|find| find.active())
            || !self.outbox.try_borrow().ok()?.accepts_drop()
            || !self
                .field(field.hwnd)
                .is_some_and(|current| std::ptr::eq(field, current.as_ref()))
        {
            return None;
        }
        // The worker owns the file's signature. Leave room for it even
        // when inserting a literal U+FEFF at the start of unsigned text.
        Some(exact_windows_form::DOCUMENT_BYTES as usize - 3)
    }

    fn edit(&self, edit: Edit) -> Result<()> {
        self.post(Event::Edit(edit))
    }

    fn submit(
        &self,
        field: exact_windows_editor::Field,
        displayed: u64,
        revision: u64,
    ) -> Result<()> {
        self.post(Event::Submit {
            field,
            displayed,
            revision,
        })
    }

    unsafe fn focused(&self, hwnd: HWND) -> Result<()> {
        #[cfg(feature = "format-bar")]
        self.clear_tool_target();
        #[cfg(feature = "documents")]
        self.format_target.set(None);
        #[cfg(feature = "apps")]
        if let Some(menu) = self.menu.get() {
            menu.forget_target();
        }
        self.last.set(hwnd);
        self.reveal()
    }

    unsafe fn reveal_area(&self, r: RECT, align_top: Option<bool>) -> Result<()> {
        let Some(view) = self.shown.get() else {
            return Ok(());
        };
        // The child rectangles belong to the installed frame. The thumb
        // may already point at a page that will hide this control.
        let bottom = r.bottom - view.pixels.1;
        let delta = if align_top.unwrap_or(r.top < 0) {
            (r.top as f32 / view.scale()).floor()
        } else if align_top.is_some() || bottom > 0 {
            (bottom as f32 / view.scale()).ceil()
        } else if matches!(self.redraw.get(), Redraw::Idle) {
            return Ok(());
        } else {
            0.
        };
        self.move_to(view.offset.saturating_add(delta as i32))
    }

    unsafe fn traverse(&self, from: HWND, back: bool) -> Result<()> {
        self.tab(Some(from), back)
    }

    unsafe fn install(&self) -> Result<()> {
        if self.installing.replace(true) {
            return Ok(());
        }
        while let Ok(page) = self.received.try_recv() {
            self.apply(page)?;
        }
        self.installing.set(false);
        Ok(())
    }

    #[cfg(feature = "documents")]
    unsafe fn save(&self, control: &Control, repeat: bool) -> Result<bool> {
        if self.document && !repeat && !self.picker.active() && control.prepare_command(self)? {
            self.post(Event::Save)?;
        }
        Ok(self.document)
    }

    #[cfg(feature = "documents")]
    unsafe fn find(&self, control: &Control, open: bool, back: bool, repeat: bool) -> Result<bool> {
        if !repeat && control.prepare_command(self)? {
            let action = if open {
                find::Action::Find
            } else {
                find::Action::Repeat(back)
            };
            self.find
                .get_or_init(Default::default)
                .start(self, control, action)?;
        }
        Ok(true)
    }
}

impl Window {
    unsafe fn new(
        hwnd: HWND,
        routed: bool,
        queue: Queue,
        received: Receiver<PaintReply>,
        #[cfg(feature = "documents")] document: bool,
    ) -> Self {
        Self {
            hwnd,
            #[cfg(feature = "apps")]
            menu: Default::default(),
            routed,
            #[cfg(feature = "documents")]
            document,
            #[cfg(feature = "field-drop")]
            drop_host: Default::default(),
            #[cfg(feature = "field-drop")]
            receiver: Cell::default(),
            #[cfg(feature = "documents")]
            picker: Default::default(),
            #[cfg(feature = "note-search")]
            initial_caret: Cell::default(),
            #[cfg(feature = "documents")]
            outline: RefCell::default(),
            #[cfg(feature = "documents")]
            format_target: Cell::default(),
            #[cfg(feature = "format-bar")]
            toolbar: Default::default(),
            #[cfg(feature = "documents")]
            find: Default::default(),
            settings: FormSettings::watch(hwnd).ok(),
            shown: Cell::default(),
            wheel: Cell::default(),
            outbox: RefCell::new(queue),
            received,
            children: RefCell::default(),
            installing: Cell::default(),
            #[cfg(feature = "gpu-fields")]
            device: Default::default(),
            #[cfg(feature = "gpu-fields")]
            session_events: watch_session(hwnd),
            last: Cell::default(),
            shutdown: Cell::new(Shutdown::Open),
            redraw: Cell::new(Redraw::Idle),
        }
    }

    // A text service or the menu loop can deliver WM_CLOSE inside a key.
    // Return to the pump before finishing that field and closing the queue.
    unsafe fn request_close(&self) {
        if !self.closing() {
            self.shutdown.set(Shutdown::Requested);
            let _ = EndMenu();
        }
    }

    unsafe fn field_key(&self, field: &Control, msg: &MSG) -> Result<bool> {
        let handled = field.key(self, msg)?;
        #[cfg(feature = "documents")]
        if !handled && self.document {
            return self.document_key(msg);
        }
        Ok(handled)
    }

    unsafe fn finish_close(&self) -> Result<()> {
        if self.shutdown.get() == Shutdown::Requested {
            if let Some(field) = self.field(GetFocus()) {
                field.finish_input(self)?;
            }
            self.post(Event::Close)?;
            self.shutdown.set(Shutdown::Sent);
        }
        Ok(())
    }

    fn post(&self, event: Event) -> Result<()> {
        if self.shutdown.get() != Shutdown::Sent {
            self.outbox
                .borrow_mut()
                .post(event)
                .map_err(|msg| Error::new(E_FAIL, msg))?;
        }
        Ok(())
    }

    unsafe fn back_key(&self, msg: &MSG) -> Result<bool> {
        if !self.routed {
            return Ok(false);
        }
        match (msg.message, VIRTUAL_KEY(msg.wParam.0 as u16)) {
            (WM_SYSKEYDOWN, VK_LEFT) if msg.lParam.0 & (1 << 29) != 0 => (),
            (WM_KEYDOWN, VK_BROWSER_BACK) => (),
            _ => return Ok(false),
        }
        if msg.hwnd == GetFocus() && msg.lParam.0 & (1 << 30) == 0 {
            if let Some(field) = self.field(msg.hwnd) {
                if !field.prepare_command(self)? {
                    return Ok(true);
                }
            } else if msg.hwnd != self.hwnd && self.button(msg.hwnd).is_none() {
                return Ok(false);
            }
            self.post(Event::Back)?;
        }
        Ok(true)
    }

    unsafe fn request_paint(&self) -> Result<()> {
        match self.redraw.get() {
            Redraw::Idle if !IsIconic(self.hwnd).as_bool() => {
                self.redraw.set(Redraw::Pending);
                self.post(Event::Paint(Viewport::read(self.hwnd)?))?;
            }
            Redraw::Idle => (),
            Redraw::Pending | Redraw::Again => self.redraw.set(Redraw::Again),
        }
        Ok(())
    }

    // Window calls may synchronously dispatch another message.
    fn children(&self) -> Rc<Children> {
        self.children.borrow().clone()
    }

    fn field(&self, hwnd: HWND) -> Option<Rc<Control>> {
        self.children
            .borrow()
            .fields
            .iter()
            .find(|c| c.hwnd == hwnd)
            .cloned()
    }

    unsafe fn move_to(&self, offset: i32) -> Result<()> {
        let mut bar = scroll_info(self.hwnd);
        let old = bar.nPos;
        if bar.nPage != 0 && old != offset {
            bar.fMask = SIF_POS;
            bar.nPos = offset;
            if SetScrollInfo(self.hwnd, SB_VERT, &bar, true) != old {
                self.request_paint()?;
            }
        }
        Ok(())
    }

    unsafe fn scroll(&self, command: SCROLLBAR_COMMAND) -> Result<()> {
        let bar = scroll_info(self.hwnd);
        let position = match command {
            SB_TOP => 0,
            SB_BOTTOM => bar.nMax,
            SB_LINEUP => bar.nPos.saturating_sub(22),
            SB_LINEDOWN => bar.nPos.saturating_add(22),
            SB_PAGEUP => bar.nPos.saturating_sub(bar.nPage as i32),
            SB_PAGEDOWN => bar.nPos.saturating_add(bar.nPage as i32),
            SB_THUMBTRACK | SB_THUMBPOSITION => bar.nTrackPos,
            _ => return Ok(()),
        };
        self.move_to(position)
    }

    unsafe fn page_key(&self, msg: &MSG) -> Result<bool> {
        if msg.message != WM_KEYDOWN
            || msg.hwnd != GetFocus()
            || GetKeyState(VK_CONTROL.0.into()) < 0
        {
            return Ok(false);
        }
        match VIRTUAL_KEY(msg.wParam.0 as u16) {
            VK_PRIOR => self.scroll(SB_PAGEUP)?,
            VK_NEXT => self.scroll(SB_PAGEDOWN)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    unsafe fn reveal(&self) -> Result<()> {
        let focus = GetFocus();
        #[cfg(feature = "format-bar")]
        if let Some(tool) = self.tool(focus) {
            return self.reveal_area(tool.area.get(), None);
        }
        if let Some(field) = self.field(focus) {
            self.reveal_area(field.area.get(), None)?;
        } else if let Some(button) = self.children().buttons.iter().find(|b| b.hwnd == focus) {
            self.reveal_area(button.area.get(), None)?;
        }
        Ok(())
    }

    unsafe fn tab(&self, from: Option<HWND>, back: bool) -> Result<()> {
        let next = GetNextDlgTabItem(self.hwnd, from, back)?;
        let _ = SetFocus(Some(next));
        Ok(())
    }

    #[cfg(test)]
    unsafe fn activate(&self, index: usize) {
        if let Some(control) = self.children().fields.get(index) {
            let _ = SetFocus(Some(control.hwnd));
        }
    }

    unsafe fn apply(&self, page: PaintReply) -> Result<()> {
        self.outbox
            .borrow_mut()
            .ready()
            .map_err(|msg| Error::new(E_FAIL, msg))?;
        #[cfg(feature = "documents")]
        if let Some(notice) = &page.notice {
            notice.show(self)?;
        }
        if self.closing() {
            return Ok(());
        }
        let again = page.requested && matches!(self.redraw.replace(Redraw::Idle), Redraw::Again);
        let view = Viewport::read(self.hwnd)?;
        let current = page.view == Some(view);
        if again || (!current && matches!(self.redraw.get(), Redraw::Idle)) {
            self.request_paint()?;
        }
        if !current {
            return Ok(());
        }
        #[cfg(feature = "apps")]
        if let (Some(menu), None) = (&page.menu, self.menu.get()) {
            self.attach_menu(menu.clone(), !page.fields.is_empty(), page.revision)?;
            // The bar takes its height from the page.
            return self.request_paint();
        }
        let mut bar = scroll_info(self.hwnd);
        let height = view.size().1;
        let max = page.content_height - 1;
        if (page.content_height > height as i32 || bar.nPage != 0)
            && (bar.nMax != max || bar.nPage != height)
        {
            bar.fMask = SIF_RANGE | SIF_PAGE;
            bar.nMax = max;
            bar.nPage = height;
            SetScrollInfo(self.hwnd, SB_VERT, &bar, true);
            // Showing the bar changes the client width. Shrinking the content
            // can also clamp the scroll position without a size message.
            if Viewport::read(self.hwnd)? != view {
                return self.request_paint();
            }
        }
        let old = self.children();
        let changed = old
            .fields
            .iter()
            .map(|f| f.id)
            .ne(page.fields.iter().map(|f| f.field))
            || old
                .buttons
                .iter()
                .map(|b| b.id)
                .ne(page.buttons.iter().map(|b| b.id));
        let mut focus = None;
        if changed {
            let next = self.reconcile(&old, &page)?;
            let active = GetFocus();
            let retired: Vec<_> = old
                .order
                .iter()
                .copied()
                .filter(|h| !next.order.contains(h))
                .collect();
            if retired.contains(&active) {
                // Finish the old binding while its window still receives focus messages.
                let _ = SetFocus(None);
                let index = old.order.iter().position(|&hwnd| hwnd == active).unwrap();
                focus = Some(
                    next.order
                        .get(index)
                        .or(next.order.last())
                        .copied()
                        .unwrap_or(self.hwnd),
                );
            }
            if retired.contains(&self.last.get()) {
                self.last.set(HWND::default());
            }
            #[cfg(feature = "field-drop")]
            drop(self.receiver.take());
            self.children.replace(Rc::new(next));
            for &hwnd in &retired {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            drop(old);
            for hwnd in retired {
                DestroyWindow(hwnd)?;
            }
        }
        let previous = self.shown.replace(Some(view));
        let children = self.children();
        for (field, face) in children.fields.iter().zip(page.fields) {
            let r = view.physical(face.area);
            #[cfg(feature = "format-bar")]
            let r = self.fit_toolbar(view, r)?;
            let colors = view.contrast.or_else(|| face.contrast());
            let recolor = field.line.contrast() != colors;
            field.line.set_contrast(colors);
            field.set_width(face.area.w)?;
            field.fit_text(view.text_scale, view.dpi, r)?;
            field.set_limit(face.max_length);
            field.revision.set(page.revision);
            let clipped = field.line.set_vertical_clip(r, view.pixels.1);
            if field.area.replace(r) != r {
                SetWindowLongPtrW(field.hwnd, GWLP_USERDATA, self as *const Self as isize);
                place(field.hwnd, r)?;
            } else if clipped {
                // Resizing the page need not move the field.
                field.invalidate(WM_SIZE)?;
            } else if recolor {
                InvalidateRect(Some(field.hwnd), None, false).ok()?;
            }
            #[cfg(feature = "note-search")]
            if let Some(at) = self.initial_caret.take() {
                save::jump(field, at)?;
            }
        }
        for (button, face) in children.buttons.iter().zip(page.buttons) {
            button.install(view, &face, page.revision)?;
        }
        #[cfg(feature = "apps")]
        if let Some(menu) = self.menu.get() {
            menu.displayed.set(page.revision);
        }
        if changed {
            #[cfg(feature = "field-drop")]
            if self.document {
                if let ([field], Some(host)) = (children.fields.as_slice(), self.drop_host.get()) {
                    match exact_windows::field::TextReceiver::register(field, host.clone()) {
                        Ok(receiver) => self.receiver.set(Some(receiver)),
                        Err(error) => eprintln!("Could not enable text drops ({error})"),
                    }
                }
            }
            // Tab and accessibility follow sibling order, including an insertion
            // between two controls that kept their original windows.
            for &hwnd in children.order.iter().rev() {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
                )?;
            }
            if let Some(target) = focus {
                let _ = SetFocus(Some(target));
            } else if GetFocus() == self.hwnd && !children.order.is_empty() {
                self.tab(None, false)?;
            }
        }
        if changed
            || previous
                .is_none_or(|old| old.size() != view.size() || old.text_scale != view.text_scale)
        {
            self.reveal()?;
        }
        Ok(())
    }

    unsafe fn reconcile(&self, old: &Children, page: &PaintReply) -> Result<Children> {
        let mut next = Children::default();
        let mut actions = page.buttons.iter().peekable();
        for index in 0..page.fields.len() + page.buttons.len() {
            if let Some(button) = actions.next_if(|b| b.index == index) {
                let child = match old.buttons.iter().find(|b| b.id == button.id) {
                    Some(b) => b.clone(),
                    None => Rc::new(PushButton::new(self.hwnd, button)?),
                };
                next.order.push(child.hwnd);
                next.buttons.push(child);
            } else {
                let face = &page.fields[next.fields.len()];
                let child = match old.fields.iter().find(|f| f.id == face.field) {
                    Some(f) => f.clone(),
                    None => Rc::new(Control::new(
                        self.hwnd,
                        face,
                        page.revision,
                        #[cfg(feature = "gpu-fields")]
                        |hwnd| self.device.line(hwnd),
                        #[cfg(not(feature = "gpu-fields"))]
                        exact_windows_editor::tsf::Line::interactive,
                    )?),
                };
                next.order.push(child.hwnd);
                next.fields.push(child);
            }
        }
        Ok(next)
    }

    unsafe fn refresh_settings(&self) -> Result<()> {
        if let Some(settings) = &self.settings {
            if let Ok(scale) = settings.source.TextScaleFactor() {
                self.change_text_size(scale as f32)?;
            }
            if let Some(dark) = exact_windows::app_dark_mode(&settings.source) {
                self.change_theme(dark)?;
            }
        }
        Ok(())
    }

    unsafe fn change_theme(&self, dark: bool) -> Result<()> {
        if Viewport::read(self.hwnd)?.dark != dark {
            if dark {
                SetPropW(self.hwnd, DARK_MODE, Some(HANDLE(1usize as _)))?;
            } else {
                RemovePropW(self.hwnd, DARK_MODE)?;
            }
            self.request_paint()?;
        }
        Ok(())
    }

    unsafe fn change_text_size(&self, scale: f32) -> Result<()> {
        if (1.0..=2.25).contains(&scale) && Viewport::read(self.hwnd)?.text_scale != scale {
            SetPropW(
                self.hwnd,
                TEXT_SCALE,
                Some(HANDLE(scale.to_bits() as usize as _)),
            )?;
            let dpi = GetDpiForWindow(self.hwnd);
            for field in &self.children().fields {
                field.fit_text(scale, dpi, field.area.get())?;
            }
            self.request_paint()?;
        }
        Ok(())
    }

    unsafe fn change_colors(&self, colors: Option<Contrast>) -> Result<()> {
        for field in &self.children().fields {
            field.line.set_contrast(colors);
            InvalidateRect(Some(field.hwnd), None, false).ok()?;
        }
        self.request_paint()
    }

    unsafe fn handle(&self, hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Result<LRESULT> {
        #[cfg(feature = "field-drop")]
        if msg == WM_DESTROY {
            drop(self.receiver.take());
        }
        if let Some(control) = self.field(hwnd) {
            #[cfg(feature = "format-bar")]
            if msg == WM_KILLFOCUS {
                self.capture_tool_target(&control, HWND(w.0 as _));
            }
            let result = control.handle(self, msg, w, l)?;
            drop(control);
            // A burst can leave READY behind hundreds of character messages.
            // Take an available reply after applying this input at its original revision.
            if matches!(msg, WM_CHAR | WM_UNICHAR) && result.0 == 0 {
                self.install()?;
            }
            return Ok(result);
        }
        #[cfg(feature = "gpu-fields")]
        if msg == WM_WINDOWPOSCHANGED
            && (!IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool())
        {
            // Let DefWindowProc deliver WM_MOVE and WM_SIZE below.
            self.device.hidden();
        }
        #[cfg(feature = "documents")]
        if let Some(find) = self.find.get().filter(|f| f.accepts(msg, l)) {
            find.receive(self)?;
            return Ok(LRESULT(0));
        }
        #[cfg(feature = "documents")]
        if self.outline_message(msg, w, l)? {
            return Ok(LRESULT(0));
        }
        match msg {
            READY => self.install()?,
            SETTINGS_CHANGED => self.refresh_settings()?,
            WM_QUERYENDSESSION => return Ok(LRESULT(1)),
            WM_CLOSE | WM_ENDSESSION if msg == WM_CLOSE || w.0 != 0 => {
                self.request_close();
            }
            #[cfg(feature = "documents")]
            WM_ACTIVATEAPP if self.document && w.0 == 0 => {
                if !self.closing() && !self.picker.active() {
                    self.post(Event::Deactivate)?;
                }
            }
            #[cfg(feature = "apps")]
            WM_INITMENUPOPUP if self.menu.get().is_some() && l.0 >> 16 == 0 => {
                self.prepare_menu(HMENU(w.0 as _), l.0 as i32)?;
            }
            #[cfg(feature = "apps")]
            WM_COMMAND if self.menu.get().is_some() && l.0 == 0 && w.0 <= u16::MAX as usize => {
                self.menu_command(w.0)?;
            }
            #[cfg(feature = "documents")]
            WM_INITMENUPOPUP if self.document && l.0 == 1 => {
                self.prepare_format(HMENU(w.0 as _))?;
            }
            #[cfg(feature = "documents")]
            WM_COMMAND if self.document && l.0 == 0 && w.0 <= u16::MAX as usize => {
                self.document_command(VIRTUAL_KEY(w.0 as u16))?;
            }
            WM_COMMAND => self.command(w, l)?,
            WM_VSCROLL if l.0 == 0 => self.scroll(SCROLLBAR_COMMAND(w.0 as u16 as i32))?,
            WM_MOUSEWHEEL => {
                let bar = scroll_info(hwnd);
                let page = bar.nPage as i32;
                let lines = wheel_lines(&self.wheel, w, (page + 21) / 22)?;
                self.move_to(
                    bar.nPos
                        .saturating_add(lines.saturating_mul(22).clamp(-page, page)),
                )?;
            }
            #[cfg(feature = "format-bar")]
            WM_ACTIVATE if w.0 as u16 == WA_INACTIVE as u16 => {
                self.clear_tool_target();
                return Ok(DefWindowProcW(hwnd, msg, w, l));
            }
            WM_SETFOCUS if !self.last.get().is_invalid() => {
                let _ = SetFocus(Some(self.last.get()));
            }
            WM_SETFOCUS if !self.children().order.is_empty() => self.tab(None, false)?,
            WM_GETMINMAXINFO => {
                let view = Viewport::read(hwnd)?;
                let mut r = view.physical(Rect {
                    x: 0,
                    y: 0,
                    w: 420,
                    h: 446,
                });
                #[cfg(feature = "apps")]
                let menu = self.menu.get().is_some();
                #[cfg(not(feature = "apps"))]
                let menu = false;
                AdjustWindowRectExForDpi(
                    &mut r,
                    WS_OVERLAPPEDWINDOW,
                    menu,
                    WINDOW_EX_STYLE::default(),
                    view.dpi,
                )?;
                (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                    x: r.right - r.left,
                    y: r.bottom - r.top,
                };
            }
            #[cfg(feature = "gpu-fields")]
            WM_DISPLAYCHANGE | WM_WTSSESSION_CHANGE => {
                let device = &self.device;
                match (msg, w.0 as u32) {
                    (WM_DISPLAYCHANGE, _) => device.display_changed(),
                    (_, WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT) => device.session_changed(true),
                    (_, WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT) => {
                        device.session_changed(false)
                    }
                    _ => return Ok(LRESULT(0)),
                }
                for field in &self.children().fields {
                    field.invalidate(msg)?;
                }
            }
            WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                if msg == WM_SYSCOLORCHANGE {
                    #[cfg(feature = "format-bar")]
                    for button in self.tools() {
                        SendMessageW(button.hwnd, msg, Some(w), Some(l));
                    }
                    for button in &self.children().buttons {
                        SendMessageW(button.hwnd, msg, Some(w), Some(l));
                    }
                }
                self.change_colors(contrast()?)?;
            }
            WM_MOVE | WM_FONTCHANGE | WM_SETTINGCHANGE => {
                if matches!(msg, WM_FONTCHANGE | WM_SETTINGCHANGE) {
                    #[cfg(feature = "format-bar")]
                    for button in self.tools() {
                        button.invalidate_font();
                    }
                    for button in &self.children().buttons {
                        button.invalidate_font();
                    }
                }
                for field in &self.children().fields {
                    field.invalidate(msg)?;
                }
                if msg == WM_FONTCHANGE {
                    self.request_paint()?;
                }
                if msg == WM_SETTINGCHANGE {
                    self.refresh_settings()?;
                    self.change_colors(contrast()?)?;
                }
            }
            WM_DPICHANGED => {
                for field in &self.children().fields {
                    field.invalidate(msg)?;
                }
                let r = *(l.0 as *const RECT);
                SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
                self.request_paint()?;
            }
            WM_SIZE if w.0 != SIZE_MINIMIZED as usize => self.request_paint()?,
            WM_PAINT => {
                ValidateRect(Some(hwnd), None).ok()?;
                self.request_paint()?;
            }
            _ => return Ok(DefWindowProcW(hwnd, msg, w, l)),
        }
        Ok(LRESULT(0))
    }
}

#[cfg(feature = "gpu-fields")]
unsafe fn watch_session(hwnd: HWND) -> bool {
    use windows::Win32::System::RemoteDesktop::{
        WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
    };
    if let Err(error) = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) {
        eprintln!("Session notifications unavailable ({:?})", error.code());
        return false;
    }
    true
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            #[cfg(feature = "gpu-fields")]
            if self.session_events {
                let _ = windows::Win32::System::RemoteDesktop::WTSUnRegisterSessionNotification(
                    self.hwnd,
                );
            }
            let _ = RemovePropW(self.hwnd, TEXT_SCALE);
            let _ = RemovePropW(self.hwnd, DARK_MODE);
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            for field in &self.children().fields {
                SetWindowLongPtrW(field.hwnd, GWLP_USERDATA, 0);
            }
            #[cfg(feature = "field-drop")]
            drop(self.receiver.take());
        }
    }
}

unsafe extern "system" fn dispatch(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Window;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, w, l);
    }
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        (*ptr).handle(hwnd, msg, w, l)
    })) {
        Ok(Ok(result)) => result,
        failure => {
            if let Ok(Err(error)) = failure {
                eprintln!(
                    "Failed to process window message {msg:#x} ({:?})",
                    error.code()
                );
            }
            PostQuitMessage(1);
            LRESULT(0)
        }
    }
}

pub(super) unsafe extern "system" fn root(
    hwnd: *mut c_void,
    msg: u32,
    w: usize,
    l: isize,
) -> isize {
    dispatch(HWND(hwnd), msg, WPARAM(w), LPARAM(l)).0
}

unsafe fn mount(window: &Window, _plan: &FormPlan) -> Result<()> {
    #[cfg(feature = "documents")]
    if window.document {
        save::menu(window.hwnd, _plan.uses_markdown())?;
        #[cfg(feature = "format-bar")]
        if _plan.uses_markdown() {
            window
                .toolbar
                .set(toolbar::Bar::new(window.hwnd)?)
                .map_err(|_| Error::from(E_FAIL))?;
        }
    }
    let instance = GetModuleHandleW(None)?;
    let class = WNDCLASSW {
        style: CS_DBLCLKS,
        hInstance: instance.into(),
        hCursor: LoadCursorW(None, IDC_IBEAM)?,
        lpfnWndProc: Some(dispatch),
        lpszClassName: w!("ExactField"),
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return Err(Error::from_thread());
    }
    SetWindowTextW(window.hwnd, w!("Exact   ·   Form preview"))?;
    SetWindowLongPtrW(window.hwnd, GWLP_USERDATA, window as *const _ as isize);
    window.refresh_settings()
}

unsafe fn pump<T>(window: &Window, worker: &thread::JoinHandle<T>) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use std::time::{Duration, Instant};

    let handle = HANDLE(worker.as_raw_handle());
    let mut following = None;
    loop {
        window.finish_close()?;
        let mut msg = MSG::default();
        if let Some(saved) = following.take() {
            msg = saved;
        } else {
            // A full message queue can refuse the engine's last PostMessage.
            // Keep processing READY while the worker drains the edit backlog.
            let ready = MsgWaitForMultipleObjectsEx(
                Some(&[handle]),
                u32::MAX,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            if ready == WAIT_OBJECT_0 {
                return Ok(());
            }
            if ready == WAIT_FAILED {
                return Err(Error::from_thread());
            }
            if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                continue;
            }
        }
        if msg.message == WM_QUIT {
            return if msg.wParam.0 == 0 {
                Ok(())
            } else {
                Err(E_FAIL.into())
            };
        }
        // PeekMessage can dispatch a sent close before returning a posted key.
        if window.closing() && (msg.hwnd == window.hwnd || IsChild(window.hwnd, msg.hwnd).as_bool())
        {
            if msg.message == READY && msg.hwnd == window.hwnd {
                window.install()?;
            } else if msg.message == WM_PAINT {
                ValidateRect(Some(msg.hwnd), None).ok()?;
            }
            continue;
        }
        #[cfg(feature = "documents")]
        if window.find.get().is_some_and(|f| f.translate(&msg)) {
            continue;
        }
        #[cfg(feature = "documents")]
        if window.outline_key(&msg)? {
            continue;
        }
        if let Some(field) = window.field(msg.hwnd) {
            if window.field_key(&field, &msg)? {
                continue;
            }
            if msg.message == WM_CHAR && GetFocus() == msg.hwnd {
                let start = Instant::now();
                following = field.characters(window, msg, || {
                    let mut next = MSG::default();
                    (start.elapsed() < Duration::from_millis(4)
                        && PeekMessageW(&mut next, None, 0, 0, PM_REMOVE).as_bool())
                    .then_some(next)
                })?;
                continue;
            }
        } else if window.button_key(&msg)? {
            continue;
        }
        #[cfg(feature = "apps")]
        if window.menu_key(&msg)? {
            continue;
        }
        if window.page_key(&msg)? || window.back_key(&msg)? {
            continue;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

pub(super) unsafe fn run(
    hwnd: HWND,
    plan: FormPlan,
    #[cfg(feature = "documents")] file: Option<crate::files::Document>,
) -> std::result::Result<(), String> {
    let handle = hwnd.0 as usize;
    let (queue, rx) = Queue::channel();
    let (publish, received) = sync_channel(1);
    let window = Window::new(
        hwnd,
        plan.routed(),
        queue,
        received,
        #[cfg(feature = "documents")]
        file.is_some(),
    );
    #[cfg(not(feature = "field-drop"))]
    let window = Box::new(window);
    #[cfg(feature = "field-drop")]
    let window = {
        let window = Rc::new(window);
        let host: Rc<dyn FieldHost> = window.clone();
        let _ = window.drop_host.set(Rc::downgrade(&host));
        window
    };
    #[cfg(feature = "note-search")]
    window.initial_caret.set(match &file {
        Some(crate::files::Document::Selected(_, at)) => Some(*at),
        Some(crate::files::Document::Named(..)) => Some(0),
        _ => None,
    });
    mount(&window, &plan).map_err(|e| e.to_string())?;
    let view = Viewport::read(hwnd).map_err(|e| e.to_string())?;
    let worker = thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || {
            engine(
                plan,
                #[cfg(feature = "documents")]
                file,
                handle,
                view,
                rx,
                publish,
            )
        })
        .map_err(|e| e.to_string())?;
    let _ = ShowWindow(window.hwnd, SW_SHOWNORMAL);
    let status = pump(&window, &worker);
    drop(window);
    worker.join().map_err(|_| "form worker panicked")??;
    status.map_err(|e| e.to_string())
}
