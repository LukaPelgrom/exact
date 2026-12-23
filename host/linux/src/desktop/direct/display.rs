use super::damage::Region;
use super::{Model, Rect, ONE};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3, zwp_text_input_v3,
};
use wayland_protocols::wp::{
    fractional_scale::v1::client::{wp_fractional_scale_manager_v1, wp_fractional_scale_v1},
    viewporter::client::{wp_viewport, wp_viewporter},
};

#[path = "../../wayland/wire.rs"]
mod wire;
use wayland_client::protocol::wl_subcompositor::WlSubcompositor;
pub(in crate::desktop) use wire::Display;
use wire::*;
mod chrome;
mod clipboard;
pub(super) use chrome::{Buttons, Tool, HEADER};
pub(super) use wire::Travel;

/// What the seat reported, in the order it did, until the loop gives it to the session.
pub(super) enum Input {
    /// A configure event and the size it asks for, or zeros to keep the current one.
    Resize(u32, (u32, u32)),
    Mode(chrome::Mode),
    Menu(f32, f32),
    Scale(u32),
    Map(Option<super::keyboard::Keyboard>),
    Compose(Box<zwp_text_input_v3::Event>),
    Modifiers(u32, u32, u32, u32),
    WindowFocus(bool),
    KeyDown(u32, u32),
    Selection(
        Option<wayland_client::protocol::wl_data_offer::WlDataOffer>,
        Option<String>,
    ),
    PointerDown(f32, f32),
    PointerUp(f32, f32),
    PointerLeave,
    PointerMove(f32, f32),
    Scroll(f32, f32, Travel),
    TouchDown(i32, f32, f32),
    TouchMove(i32, f32, f32, u32),
    TouchUp(i32, u32),
    TouchCancel,
}

pub(super) struct Contact {
    down: (f32, f32),
    last: (f32, f32),
    dragging: bool,
}

impl Contact {
    fn new(x: f32, y: f32) -> Self {
        Self {
            down: (x, y),
            last: (x, y),
            dragging: false,
        }
    }
    fn motion(&mut self, x: f32, y: f32) -> Option<f32> {
        let (_, old) = std::mem::replace(&mut self.last, (x, y));
        if self.dragging {
            return Some(old - y);
        }
        let (dx, dy) = (x - self.down.0, y - self.down.1);
        self.dragging = dx.hypot(dy) > crate::TOUCH_SLOP;
        self.dragging.then_some(-dy)
    }
}

/// A third slot lets one input frame follow a pending commit without reusing busy storage.
struct Buffers {
    edit: u64,
    pages: memmap2::MmapMut,
    /// The page on display.
    last: Option<usize>,
    size: (u32, u32),
    each: [(wl_buffer::WlBuffer, bool); 3],
}

impl Buffers {
    // Drawing over the page on display repaints only what changed.
    fn free(&self) -> Option<usize> {
        let open = |i: &usize| !self.each[*i].1;
        self.last
            .filter(open)
            .or_else(|| (0..self.each.len()).find(open))
    }
}

struct Output {
    /// Configure events the content has yet to follow, with the size each led to.
    asks: Vec<(u32, (u32, u32))>,
    /// Content has reached the compositor.
    mapped: bool,
    seat: Option<wl_seat::WlSeat>,
    chrome: chrome::Chrome,
    clipboard: Option<Box<clipboard::Clipboard>>,
    viewport: Option<wp_viewport::WpViewport>,
    pace: Pace,
}

/// When the next frame can go to the compositor.
#[derive(Default)]
struct Pace {
    /// Frames the compositor has, before it asks for the next.
    waiting: usize,
    urgent: bool,
    parallel: bool,
}

impl Output {
    fn origin(&self, surface: &wl_surface::WlSurface) -> (f32, f32) {
        self.chrome.origin(surface).unwrap_or_default()
    }
}

impl Pace {
    // The first worker frame replaces the parallel opening. Let the next
    // input draw without waiting for either of those two submissions.
    fn request_frame(&mut self, opening: bool) -> bool {
        let pace = !self.parallel && self.waiting < 2;
        self.parallel &= opening;
        pace
    }

    // Only combine focus with activation when the entire click arrived together.
    fn defer_focus(&self, click: bool, configure: bool, reply: bool) -> bool {
        click && self.waiting == 0 && !self.urgent && !configure && !reply
    }

    fn ready(&self, holding_focus: bool, reply: bool) -> bool {
        self.waiting == 0 && (!holding_focus || reply) || self.urgent && self.waiting < 2
    }

    fn on_reply(&mut self, previous_edit: u64, edit: u64, busy: bool) {
        self.urgent |= edit > previous_edit && !busy;
    }
}

/// A display that can show the title bar beside the content.
pub(in crate::desktop) type Screen = (Display, WlSubcompositor);

pub(in crate::desktop) fn prepare(connection: Connection) -> Option<Screen> {
    let display = Display::connect(connection).ok()?;
    let parts = display.0.bind(&display.1.handle(), 1..=1, ()).ok()?;
    Some((display, parts))
}

pub(super) fn run(
    (Display(globals, mut queue, shell), parts): Screen,
    host: &mut Model,
    app_id: &str,
    text_input: bool,
) -> Result<(), String> {
    let handle = queue.handle();
    // A display with no seat shows the app and sends it no input. From version 3 a
    // device that leaves the seat can be let go.
    let seat: Option<wl_seat::WlSeat> = globals.bind(&handle, 3..=5, ()).ok();
    // Bind before mapping. Some compositors send enter only at surface focus.
    let editor = seat.as_ref().filter(|_| text_input);
    let clipboard = seat
        .as_ref()
        .and_then(|s| clipboard::Clipboard::bind(&globals, s, &handle));
    let mut method = editor.and_then(|seat| {
        let manager: zwp_text_input_manager_v3::ZwpTextInputManagerV3 =
            globals.bind(&handle, 1..=1, ()).ok()?;
        let input = manager.get_text_input(seat, &handle, ());
        Some(super::composition::Method::new(input))
    });
    let surface = shell.compositor.create_surface(&handle, ());
    let fractions: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1> =
        globals.bind(&handle, 1..=1, ()).ok();
    let viewports: Option<wp_viewporter::WpViewporter> = globals.bind(&handle, 1..=1, ()).ok();
    let chrome = chrome::Chrome::new(&parts, &shell, viewports.as_ref(), &surface, &handle);
    host.header = HEADER;
    let viewport = fractions.zip(viewports).map(|(manager, views)| {
        let _density = manager.get_fractional_scale(&surface, &handle, ());
        views.get_viewport(&surface, &handle, ())
    });
    let output = Output {
        asks: Vec::new(),
        mapped: false,
        seat,
        chrome,
        clipboard,
        viewport,
        pace: Pace {
            parallel: host.first.as_ref().is_some_and(|f| f.table.live),
            ..Pace::default()
        },
    };
    let mut state = Surface::open(&host.name, app_id, shell, surface, output, &handle);
    state.window.set_min_size(240, HEADER + 80);

    let mut focus_until = None;
    loop {
        host.receive()?;
        if let Some(tool) = host.tool.take() {
            state.use_tool(tool);
        }
        if state.closed {
            return Ok(());
        }
        host.expire_bar();
        if state.output.pace.waiting == 0 {
            host.coast();
        }
        let output = &mut state.output;
        if let Some((b, next)) = state.buffers.as_ref().zip(host.next.as_ref()) {
            output.pace.on_reply(b.edit, next.edit, b.each[0].1);
        }
        if let Some(c) = &mut output.clipboard {
            c.pump(host)
        }
        focus_until = focus_until.filter(|&at| at > Instant::now());
        let ready = output
            .pace
            .ready(focus_until.is_some(), host.next.is_some());
        let open = state.configured && (state.pending_configure || ready);
        // Input belongs to the page on display until the next one can replace it.
        let room = |b: &Buffers| open && b.free().is_some();
        if state.buffers.as_ref().is_none_or(room) {
            host.turn()?;
        }
        if open {
            if host.dirty {
                focus_until = None;
                state.show(host, &handle)?;
            } else if state.buffers.is_some() {
                let framed = state.frame(host, &handle)?;
                if state.answer(host.viewport) || framed {
                    state.surface.commit();
                }
            }
        }
        if let Some(m) = &mut method {
            m.sync(host.editor.as_mut());
        }
        queue.flush().map_err(wire::lost)?;
        let repeat = state.held.map(|(_, at)| at);
        let room = state.buffers.as_ref().is_some_and(|b| b.free().is_some());
        let coasts = host.fling.is_some() && state.output.pace.waiting == 0 && room;
        let coast = coasts.then(Instant::now);
        let bar = host.bars.map(|(_, at)| at).filter(|_| host.thumb.is_none());
        let deadlines = [repeat, host.access_deadline(), focus_until, coast, bar]
            .into_iter()
            .flatten();
        let deadlines = deadlines.chain(state.output.clipboard.as_ref().and_then(|c| c.deadline()));
        let wait = deadlines
            .min()
            .map(|at| at.saturating_duration_since(Instant::now()).try_into())
            .transpose()
            .map_err(wire::lost)?;
        state.wait(&mut queue, &host.woken, wait)?;
        if host.first.is_none() && !host.delayed.is_empty() {
            host.delayed.append(&mut state.input);
            std::mem::swap(&mut state.input, &mut host.delayed);
        }
        let mut pressed = false;
        let mut click = false;
        for event in std::mem::take(&mut state.input) {
            focus_until = None;
            if host.first.is_some()
                && !matches!(event, Input::Resize(..) | Input::Scale(_) | Input::Mode(_))
            {
                if host.delayed.len() >= 512 {
                    return Err("input overflow before startup".into());
                }
                host.delayed.push(event);
                continue;
            }
            match event {
                Input::Resize(serial, (w, h)) => {
                    host.resize(w, h, host.scale)?;
                    state.output.asks.push((serial, host.wanted));
                }
                Input::Mode(mode) => state.output.chrome.mode = mode,
                Input::Menu(x, y) => state.frame_menu(host, x, y),
                Input::Scale(scale) => host.resize(0, 0, scale)?,
                Input::PointerDown(x, y)
                    if host.touch.is_none() && state.frame_pressed(host, x, y) => {}
                // A finger owns the press and the scroll thumb until it lifts.
                Input::PointerDown(..)
                | Input::PointerUp(..)
                | Input::PointerMove(..)
                | Input::PointerLeave
                    if host.touch.is_some() => {}
                Input::PointerDown(x, y) => {
                    pressed = !host.dirty;
                    host.press(x, y, true);
                }
                Input::PointerUp(x, y) => {
                    if state.frame_released(host, x, y) {
                        continue;
                    }
                    click = pressed && host.held.is_some() && host.editor.is_none();
                    pressed = false;
                    host.press(x, y, false);
                }
                Input::Scroll(x, y, travel) => {
                    host.wheel(x, y, travel);
                    state.output.pace.urgent = host.dirty;
                }
                Input::PointerLeave => {
                    state.frame_left();
                    host.held = None;
                    host.thumb = None;
                    host.selecting = false;
                    host.enter(None);
                }
                Input::PointerMove(_, y) if host.thumb.is_some() => host.drag_thumb(y),
                Input::PointerMove(x, y) if host.selecting => host.extend_selection(x, y),
                Input::PointerMove(x, _) if host.held.is_some() => host.point_field(x, true),
                Input::PointerMove(x, y) => {
                    if state.frame_moved(host, x, y) {
                        host.enter(None);
                    } else {
                        host.hover(x, y);
                    }
                }
                Input::KeyDown(code, _serial) => {
                    if let Some(c) = &mut state.output.clipboard {
                        if c.shortcut(host, code, _serial, &handle) {
                            continue;
                        }
                    }
                    host.key(code, false);
                }
                Input::Selection(offer, mime) => {
                    if let Some(c) = &mut state.output.clipboard {
                        c.select(offer, mime)
                    }
                }
                Input::Compose(event) => {
                    if let Some(m) = &mut method {
                        m.receive(host, *event);
                    }
                }
                Input::Map(map) => {
                    if let Some(e) = &mut host.editor {
                        e.compose = Default::default();
                    }
                    host.keyboard = map;
                }
                Input::Modifiers(d, l, k, g) => {
                    if let Some(map) = &mut host.keyboard {
                        map.masks(d, l, k, g)
                    }
                }
                Input::WindowFocus(active) => {
                    if let Some(c) = state.output.clipboard.as_mut().filter(|_| !active) {
                        c.select(None, None)
                    }
                    host.window_focus(active);
                }
                Input::TouchDown(_, x, y) if state.frame_pressed(host, x, y) => {
                    // A finger acts on the frame as it lands.
                    state.frame_released(host, x, y);
                }
                Input::TouchDown(id, x, y) if host.touch.is_none() => {
                    host.touch = Some((id, Contact::new(x, y)));
                    host.press(x, y, true);
                }
                Input::TouchMove(id, x, y, time) => {
                    let Some((_, touch)) = host.touch.as_mut().filter(|t| t.0 == id) else {
                        continue;
                    };
                    if host.thumb.is_some() {
                        host.drag_thumb(y);
                    } else if let Some(dy) = touch.motion(x, y) {
                        let (x, y) = touch.down;
                        host.held = None;
                        host.selecting = false;
                        host.drag(x, y, dy, time);
                    }
                }
                Input::TouchUp(id, time) => {
                    if let Some((_, touch)) = host.touch.take_if(|t| t.0 == id) {
                        let (x, y) = touch.down;
                        host.press(x, y, false);
                        host.release(time);
                    }
                }
                Input::TouchCancel => {
                    host.touch = None;
                    host.held = None;
                    host.thumb = None;
                    host.fingers = Default::default();
                }
                _ => {}
            }
        }
        if host.dirty
            && state
                .output
                .pace
                .defer_focus(click, state.pending_configure, host.next.is_some())
        {
            // An idle compositor can answer an empty commit before the worker.
            // Let the reply wake us, with a deadline for slow or no-op actions.
            focus_until = Some(Instant::now() + Duration::from_millis(4));
        }
        if let (Some((code, at)), Some((_, period))) = (state.held, state.repeat) {
            if Instant::now() >= at {
                host.key(code, true);
                state.held = Some((code, Instant::now() + period));
            }
        }
    }
}
impl Input {
    const AXIS: fn(f32, f32, Travel) -> Self = Self::Scroll;
    const TOUCH_MOVE: fn(i32, f32, f32, u32) -> Self = Self::TouchMove;
    const TOUCH_UP: fn(i32, u32) -> Self = Self::TouchUp;
    const MENU: Option<fn(f32, f32) -> Self> = Some(Self::Menu);
    const MODE: Option<fn(&[u8]) -> Self> = Some(|states| Self::Mode(chrome::Mode::read(states)));
    const KEY_DOWN: fn(u32, u32) -> Self = Self::KeyDown;
    const RESIZE: Option<fn(u32, (u32, u32)) -> Self> = Some(Self::Resize);
    const KEY_UP: Option<fn(u32) -> Self> = None;
    fn repeats(code: u32) -> bool {
        !matches!(
            code,
            15 | 28 | 29 | 42 | 54 | 56 | 58 | 96 | 97 | 100 | 125 | 126
        )
    }
    const KEYBOARD_LEFT: Self = Self::WindowFocus(false);
}

impl Surface {
    fn keyboard_event(&mut self, event: wl_keyboard::Event) {
        use wl_keyboard::{Event, KeymapFormat};
        self.input.push(match event {
            Event::Keymap { fd, format, size } => Input::Map(match format {
                WEnum::Value(KeymapFormat::XkbV1) => super::keyboard::Keyboard::read(fd, size),
                _ => None,
            }),
            Event::Modifiers {
                mods_depressed: depressed,
                mods_latched: latched,
                mods_locked: locked,
                group,
                ..
            } => Input::Modifiers(depressed, latched, locked, group),
            Event::Enter { .. } => Input::WindowFocus(true),
            _ => return,
        });
    }
    fn motion(&mut self, x: f32, y: f32) {
        self.pointer = (x, y);
        self.input.push(Input::PointerMove(x, y));
    }

    /// Paint the session into a buffer the compositor is not reading and commit it. With
    /// all slots held, the frame waits for one to come back.
    fn show(&mut self, host: &mut Model, handle: &QueueHandle<Self>) -> Result<(), String> {
        let size = host.physical()?;
        if self.buffers.as_ref().map(|b| b.size) != Some(size) {
            let (file, each) = self.pool(size, wl_shm::Format::Xrgb8888, handle)?;
            // SAFETY: this pool owns a fresh file of fixed length. Write only
            // released buffers. Replacing the pool also replaces the mapping.
            let pages = unsafe { memmap2::MmapMut::map_mut(&file) }
                .map_err(|e| format!("could not map the window buffers: {e}"))?;
            if let Some(old) = self.buffers.replace(Buffers {
                edit: 0,
                pages,
                size,
                each,
                last: None,
            }) {
                for (buffer, _) in old.each {
                    buffer.destroy();
                }
            }
        }
        let framed = self.frame(host, handle)?;
        let buffers = self.buffers.as_mut().expect("the buffers were just made");
        let Some(free) = buffers.free() else {
            return Ok(());
        };
        let changed = host.write(&mut buffers.pages, free, buffers.last)?;
        buffers.edit = host.frame.edit;
        let full = Rect::new(0, 0, size.0 as i32, size.1 as i32);
        let region = changed.unwrap_or_else(|| Region(vec![full]));
        let painted = !region.0.is_empty();
        if painted {
            buffers.last = Some(free);
            buffers.each[free].1 = true;
            if let Some(view) = &self.output.viewport {
                view.set_destination(host.viewport.0 as i32, host.viewport.1 as i32);
            } else {
                self.surface.set_buffer_scale((host.scale / ONE) as i32);
            }
            self.surface.attach(Some(&buffers.each[free].0), 0, 0);
            for r in region.0 {
                self.surface.damage_buffer(r.x, r.y, r.w, r.h);
            }
        }
        // A slow coast can take several frames to reach the next pixel.
        let moves = painted || host.fling.is_some();
        if moves && self.output.pace.request_frame(host.first.is_some()) {
            self.surface.frame(handle, ());
            self.output.pace.waiting += 1;
        }
        if self.answer(host.viewport) || framed || moves {
            self.surface.commit();
        }
        self.output.pace.urgent = false;
        host.present()
    }

    /// Acknowledge the newest configure event that content of `size` satisfies.
    /// The first content has to follow one, whatever its size.
    fn answer(&mut self, size: (u32, u32)) -> bool {
        let opening = !std::mem::replace(&mut self.output.mapped, true);
        let asks = &mut self.output.asks;
        let fits = |(_, wanted): &(u32, (u32, u32))| opening || *wanted == size;
        let Some(i) = asks.iter().rposition(fits) else {
            return false;
        };
        self.role.ack_configure(asks[i].0);
        asks.drain(..=i);
        self.pending_configure = false;
        true
    }
}

delegate_noop!(Surface: ignore zwp_text_input_manager_v3::ZwpTextInputManagerV3);
dispatch!(
    zwp_text_input_v3::ZwpTextInputV3,
    (),
    |state, _, event, _| {
        state.input.push(Input::Compose(Box::new(event)));
    }
);
dispatch!(wl_surface::WlSurface, (), |state, _, event, _| {
    if let wl_surface::Event::PreferredBufferScale { factor } = event {
        if state.output.viewport.is_none() {
            state
                .input
                .push(Input::Scale((factor.max(1) as u32).saturating_mul(ONE)));
        }
    }
});
delegate_noop!(Surface: ignore wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);
delegate_noop!(Surface: ignore wp_viewporter::WpViewporter);
delegate_noop!(Surface: ignore wp_viewport::WpViewport);
dispatch!(
    wp_fractional_scale_v1::WpFractionalScaleV1,
    (),
    |state, _, event, _| {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.input.push(Input::Scale(scale));
        }
    }
);
dispatch!(wl_callback::WlCallback, (), |state, _, event, _| {
    if let wl_callback::Event::Done { .. } = event {
        state.output.pace.waiting -= 1;
    }
});

#[cfg(test)]
#[path = "display_tests.rs"]
mod tests;
