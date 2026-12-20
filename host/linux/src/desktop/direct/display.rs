use super::{Model, ONE};
use std::os::fd::{AsFd, OwnedFd};
use std::time::{Duration, Instant};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface, wl_touch,
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1,
};
use wayland_protocols::wp::{
    fractional_scale::v1::client::{wp_fractional_scale_manager_v1, wp_fractional_scale_v1},
    viewporter::client::{wp_viewport, wp_viewporter},
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

/// The pointer's first button (`BTN_LEFT` in `linux/input-event-codes.h`).
const BUTTON: u32 = 0x110;

// Wait for the worker or one frame callback, whichever comes first.
// Only combine focus with activation when the entire click arrived together.
fn defer_focus(click: bool, waiting: usize, immediate: bool, reply: bool) -> bool {
    click && waiting == 0 && !immediate && !reply
}

fn ready(waiting: usize, wheel: bool, feedback: bool, reply: bool) -> bool {
    waiting == 0 || waiting == 1 && (wheel || feedback && reply)
}

#[test]
fn seeded_click_combines_focus_and_reply_without_stalling() {
    assert!(defer_focus(true, 0, false, false));
    assert!(!defer_focus(false, 0, false, false));
    assert!(!defer_focus(true, 1, false, false));
    assert!(!defer_focus(true, 0, true, false));
    assert!(!defer_focus(true, 0, false, true));
    assert!(ready(1, false, true, true));
    assert!(!ready(1, false, false, true));
    assert!(!ready(1, false, true, false));
    assert!(ready(1, true, false, false));
    assert!(ready(0, false, true, false));
    assert!(!ready(2, true, true, true));
}

/// What the seat reported, in the order it did, until the loop gives it to the session.
pub(super) enum Input {
    Resize(u32, u32),
    Scale(u32),
    Map(Option<super::keyboard::Keyboard>),
    Modifiers(u32, u32, u32, u32),
    Leave,
    KeyDown(u32),
    PointerDown(f32, f32),
    PointerUp(f32, f32),
    PointerLeave,
    PointerMove(f32),
    Wheel(f32, f32, f32),
    TouchDown(i32, f32, f32),
    TouchMove(i32, f32, f32),
    TouchUp(i32),
    TouchCancel,
}

/// A third slot lets one input frame follow a pending commit without reusing busy storage.
struct Buffers {
    pages: memmap2::MmapMut,
    size: (u32, u32),
    each: [(wl_buffer::WlBuffer, bool); 3],
}

struct Surface {
    surface: wl_surface::WlSurface,
    shm: wl_shm::WlShm,
    viewport: Option<wp_viewport::WpViewport>,
    buffers: Option<Buffers>,
    /// Pair the proposed size with its configure event before applying it.
    asked: Option<(u32, u32)>,
    configured: bool,
    /// A `xdg_surface::Configure` was acknowledged and needs a `wl_surface.commit()`.
    pending_configure: bool,
    /// A frame is with the compositor, which has not yet asked for the next.
    waiting: usize,
    urgent: bool,
    feedback: bool,
    input: Vec<Input>,
    /// The seat's devices, each while the seat has one.
    keyboard: Option<wl_keyboard::WlKeyboard>,
    mouse: Option<wl_pointer::WlPointer>,
    touch: Option<wl_touch::WlTouch>,
    /// Where the pointer is on the surface.
    pointer: (f32, f32),
    /// What gives the pointer its image, where the compositor has it.
    shapes: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
    cursor: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    /// The key held down, by its code, and when it next repeats.
    held: Option<(u32, Instant)>,
    /// The compositor's repeat: how long a key is held before its first, and between each.
    repeat: Option<(Duration, Duration)>,
    closed: bool,
}

pub(super) fn run(connection: Connection, host: &mut Model, name: &str) -> Result<(), String> {
    let refused = |what: &str, why: &dyn std::fmt::Display| {
        format!("{what}: {why}; start the app under a Wayland compositor, with WAYLAND_DISPLAY set")
    };

    let (globals, mut queue) = registry_queue_init::<Surface>(&connection)
        .map_err(|e| refused("the display gave no globals", &e))?;
    let handle = queue.handle();
    let missing = |e| refused("the compositor lacks a global this host needs", &e);
    // From version 6 the compositor says the density it prefers for the surface.
    let compositor: wl_compositor::WlCompositor =
        globals.bind(&handle, 4..=6, ()).map_err(missing)?;
    let shm: wl_shm::WlShm = globals.bind(&handle, 1..=1, ()).map_err(missing)?;
    let base: xdg_wm_base::XdgWmBase = globals.bind(&handle, 1..=1, ()).map_err(missing)?;
    // A display with no seat shows the app and sends it no input. From version 3 a
    // device that leaves the seat can be let go.
    let _seat: Option<wl_seat::WlSeat> = globals.bind(&handle, 3..=5, ()).ok();
    let shapes = globals.bind(&handle, 1..=1, ()).ok();
    let surface = compositor.create_surface(&handle, ());
    let fractions: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1> =
        globals.bind(&handle, 1..=1, ()).ok();
    let viewports: Option<wp_viewporter::WpViewporter> = globals.bind(&handle, 1..=1, ()).ok();
    let units = fractions.zip(viewports).map(|(manager, views)| {
        let density = manager.get_fractional_scale(&surface, &handle, ());
        (views.get_viewport(&surface, &handle, ()), density)
    });
    let shell = base.get_xdg_surface(&surface, &handle, ());
    let window = shell.get_toplevel(&handle, ());
    window.set_title(name.into());
    window.set_app_id(name.into());
    surface.commit();
    let mut state = Surface {
        surface,
        shm,
        viewport: units.map(|(view, _)| view),
        buffers: None,
        asked: None,
        configured: false,
        pending_configure: false,
        waiting: 0,
        urgent: false,
        feedback: false,
        input: Vec::new(),
        keyboard: None,
        mouse: None,
        touch: None,
        pointer: (0.0, 0.0),
        shapes,
        cursor: None,
        held: None,
        repeat: None,
        closed: false,
    };
    let lost = |e: &dyn std::fmt::Display| format!("the Wayland display was lost: {e}");

    loop {
        host.receive()?;
        if state.configured
            && (state.pending_configure
                || ready(
                    state.waiting,
                    state.urgent,
                    state.feedback,
                    host.ack.is_some(),
                ))
        {
            if host.dirty {
                state.show(host, &handle)?;
            } else if state.pending_configure {
                state.pending_configure = false;
                state.surface.commit();
            }
        }
        use std::io::Read;
        queue.flush().map_err(|e| lost(&e))?;
        let woken = &host.woken;
        let wait = state.held.map(|(_, at)| {
            let left = at.saturating_duration_since(Instant::now());
            rustix::time::Timespec {
                tv_sec: left.as_secs() as _,
                tv_nsec: left.subsec_nanos() as _,
            }
        });
        if let Some(reading) = queue.prepare_read() {
            let (display, mail) = {
                let fd = reading.connection_fd();
                let readable = rustix::event::PollFlags::IN;
                let mut ready = [
                    rustix::event::PollFd::new(&fd, readable),
                    rustix::event::PollFd::new(&woken, readable),
                ];
                match rustix::event::poll(&mut ready, wait.as_ref()) {
                    Ok(_) => (
                        !ready[0].revents().is_empty(),
                        !ready[1].revents().is_empty(),
                    ),
                    Err(rustix::io::Errno::INTR) => (false, false),
                    Err(e) => return Err(lost(&e)),
                }
            };
            match display {
                true => drop(reading.read().map_err(|e| lost(&e))?),
                false => drop(reading),
            }
            let mut wakes = [0; 64];
            while mail
                && (&*woken)
                    .read(&mut wakes)
                    .is_ok_and(|read| read == wakes.len())
            {}
        }
        queue.dispatch_pending(&mut state).map_err(|e| lost(&e))?;

        if state.closed {
            return Ok(());
        }
        if host.first.is_none() && !host.delayed.is_empty() {
            host.delayed.append(&mut state.input);
            std::mem::swap(&mut state.input, &mut host.delayed);
        }
        let mut pressed = false;
        let mut click = false;
        for event in state.input.drain(..) {
            if host.first.is_some() && !matches!(event, Input::Resize(..) | Input::Scale(_)) {
                if host.delayed.len() >= 512 {
                    return Err("input overflow before startup".into());
                }
                host.delayed.push(event);
                continue;
            }
            match event {
                Input::Resize(w, h) => host.resize(w, h, host.scale)?,
                Input::Scale(scale) => host.resize(0, 0, scale)?,
                Input::PointerDown(x, y) => {
                    pressed = !host.dirty;
                    host.press(x, y, true);
                }
                Input::PointerUp(x, y) => {
                    click = pressed && host.held.is_some() && host.editor.is_none();
                    pressed = false;
                    host.press(x, y, false);
                }
                Input::Wheel(x, y, dy) => {
                    host.wheel(x, y, dy);
                    state.urgent = host.dirty;
                }
                Input::PointerLeave => {
                    host.held = None;
                    host.thumb = None;
                }
                Input::PointerMove(y) => host.drag_thumb(y),
                Input::KeyDown(code) => host.key(code),
                Input::Map(map) => host.keyboard = map,
                Input::Modifiers(d, l, k, g) => {
                    if let Some(map) = &mut host.keyboard {
                        map.masks(d, l, k, g)
                    }
                }
                Input::Leave => {
                    host.held = None;
                    host.focus(None);
                }
                Input::TouchDown(id, x, y) if host.touch.is_none() => {
                    host.touch = Some((id, x, y));
                    host.press(x, y, true);
                }
                Input::TouchMove(id, x, y) if host.touch.is_some_and(|t| t.0 == id) => {
                    let (_, _, old) = host.touch.replace((id, x, y)).unwrap();
                    if (y - old).abs() > 1. || host.held.is_none() {
                        host.held = None;
                        host.wheel(x, y, old - y);
                    }
                }
                Input::TouchUp(id) if host.touch.is_some_and(|t| t.0 == id) => {
                    let (_, x, y) = host.touch.take().unwrap();
                    host.press(x, y, false);
                }
                Input::TouchCancel => {
                    host.touch = None;
                    host.held = None;
                }
                _ => {}
            }
        }
        if host.dirty
            && defer_focus(
                click,
                state.waiting,
                state.pending_configure || state.urgent,
                host.ack.is_some(),
            )
        {
            // Request a callback without attaching a second full-size buffer.
            // Even a no-op action must leave focus visible.
            state.surface.frame(&handle, ());
            state.waiting = 1;
            state.feedback = true;
            state.surface.commit();
        }
        if let (Some((code, at)), Some((_, period))) = (state.held, state.repeat) {
            if Instant::now() >= at {
                host.key(code);
                state.held = Some((code, Instant::now() + period));
            }
        }
    }
}
impl Surface {
    /// Paint the session into a buffer the compositor is not reading and commit it. With
    /// all slots held, the frame waits for one to come back.
    fn show(&mut self, host: &mut Model, handle: &QueueHandle<Self>) -> Result<(), String> {
        let size = host.physical()?;
        let bytes = (size.0 * size.1 * 4) as usize;
        if self.buffers.as_ref().map(|b| b.size) != Some(size) {
            let fd: OwnedFd =
                rustix::fs::memfd_create("exact-frame", rustix::fs::MemfdFlags::CLOEXEC)
                    .map_err(|e| format!("no memory for the frame: {e}"))?;
            let file = std::fs::File::from(fd);
            file.set_len(3 * bytes as u64)
                .map_err(|e| format!("no memory for the frame: {e}"))?;
            let pool = self
                .shm
                .create_pool(file.as_fd(), 3 * bytes as i32, handle, ());
            let (width, height) = (size.0 as i32, size.1 as i32);
            let buffer = |index: usize| {
                let offset = (index * bytes) as i32;
                let format = wl_shm::Format::Xrgb8888;
                pool.create_buffer(offset, width, height, width * 4, format, handle, index)
            };
            let each = [(buffer(0), false), (buffer(1), false), (buffer(2), false)];
            pool.destroy();
            // SAFETY: this pool owns a fresh file of fixed length. Write only
            // released buffers. Replacing the pool also replaces the mapping.
            let pages = unsafe { memmap2::MmapMut::map_mut(&file) }
                .map_err(|e| format!("could not map the window buffers: {e}"))?;
            if let Some(old) = self.buffers.replace(Buffers { pages, size, each }) {
                for (buffer, _) in old.each {
                    buffer.destroy();
                }
            }
        }
        let buffers = self.buffers.as_mut().expect("the buffers were just made");
        let Some(free) = buffers.each.iter().position(|(_, held)| !held) else {
            return Ok(());
        };
        let page = &mut buffers.pages[free * bytes..(free + 1) * bytes];
        host.write(page)?;
        buffers.each[free].1 = true;
        if let Some(view) = &self.viewport {
            view.set_destination(host.viewport.0 as i32, host.viewport.1 as i32);
        } else {
            self.surface.set_buffer_scale((host.scale / ONE) as i32);
        }
        self.surface.attach(Some(&buffers.each[free].0), 0, 0);
        self.surface
            .damage_buffer(0, 0, size.0 as i32, size.1 as i32);
        if self.waiting < 2 {
            self.surface.frame(handle, ());
            self.waiting += 1;
        }
        self.surface.commit();
        self.pending_configure = false;
        self.urgent = false;
        self.feedback = false;
        host.present()
    }
}

// Wayland associates each event type with its protocol module. Keep the
// callback signature here so handlers name only the inputs they consume.
macro_rules! dispatch {
    ($module:ident::$proxy:ident, $data:ty,
        |$state:tt, $object:tt, $event:tt, $queue:tt| $body:block) => {
        impl Dispatch<$module::$proxy, $data> for Surface {
            fn event(
                $state: &mut Self,
                $object: &$module::$proxy,
                $event: $module::Event,
                _: &$data,
                _: &Connection,
                $queue: &QueueHandle<Self>,
            ) $body
        }
    };
}

dispatch!(wl_registry::WlRegistry, GlobalListContents, |_, _, _, _| {});

delegate_noop!(Surface: ignore wl_compositor::WlCompositor);
delegate_noop!(Surface: ignore wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(Surface: ignore wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);

dispatch!(wl_surface::WlSurface, (), |state, _, event, _| {
    if let wl_surface::Event::PreferredBufferScale { factor } = event {
        if state.viewport.is_none() {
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
delegate_noop!(Surface: ignore wl_shm::WlShm);
delegate_noop!(Surface: ignore wl_shm_pool::WlShmPool);

dispatch!(wl_buffer::WlBuffer, usize, |state, buffer, event, _| {
    // The compositor has finished with this buffer: it may be drawn into again.
    if let (wl_buffer::Event::Release, Some(buffers)) = (event, state.buffers.as_mut()) {
        for (held, busy) in &mut buffers.each {
            *busy &= held != buffer;
        }
    }
});

dispatch!(wl_callback::WlCallback, (), |state, _, event, _| {
    if let wl_callback::Event::Done { .. } = event {
        state.waiting -= 1;
    }
});

dispatch!(xdg_wm_base::XdgWmBase, (), |_, base, event, _| {
    if let xdg_wm_base::Event::Ping { serial } = event {
        base.pong(serial);
    }
});

dispatch!(xdg_surface::XdgSurface, (), |state, shell, event, _| {
    if let xdg_surface::Event::Configure { serial } = event {
        shell.ack_configure(serial);
        if let Some((w, h)) = state.asked.take() {
            state.input.push(Input::Resize(w, h));
        }
        state.configured = true;
        state.pending_configure = true;
    }
});

dispatch!(xdg_toplevel::XdgToplevel, (), |state, _, event, _| {
    match event {
        // A zero dimension leaves that choice to the app.
        xdg_toplevel::Event::Configure { width, height, .. } if width >= 0 && height >= 0 => {
            state.asked = Some((width as u32, height as u32));
        }
        xdg_toplevel::Event::Close => state.closed = true,
        _ => {}
    }
});

dispatch!(wl_seat::WlSeat, (), |state, seat, event, handle| {
    let wl_seat::Event::Capabilities {
        capabilities: WEnum::Value(has),
    } = event
    else {
        return;
    };
    // A seat's devices come and go, and say so each time: one object is held for
    // each device while the seat has it, so no key or press is heard twice.
    match (
        has.contains(wl_seat::Capability::Keyboard),
        state.keyboard.take(),
    ) {
        (true, held) => {
            state.keyboard = held.or_else(|| Some(seat.get_keyboard(handle, ())));
        }
        (false, Some(gone)) => {
            gone.release();
            state.held = None;
            state.input.push(Input::Leave);
        }
        (false, None) => {}
    }
    match (
        has.contains(wl_seat::Capability::Pointer),
        state.mouse.take(),
    ) {
        (true, None) => {
            let pointer = seat.get_pointer(handle, ());
            let shapes = state.shapes.as_ref();
            state.cursor = shapes.map(|shapes| shapes.get_pointer(&pointer, handle, ()));
            state.mouse = Some(pointer);
        }
        (true, held) => state.mouse = held,
        (false, Some(gone)) => {
            if let Some(cursor) = state.cursor.take() {
                cursor.destroy();
            }
            gone.release();
            state.input.push(Input::PointerLeave);
        }
        (false, None) => {}
    }
    match (has.contains(wl_seat::Capability::Touch), state.touch.take()) {
        (true, held) => state.touch = held.or_else(|| Some(seat.get_touch(handle, ()))),
        (false, Some(gone)) => {
            gone.release();
            state.input.push(Input::TouchCancel);
        }
        (false, None) => {}
    }
});

dispatch!(wl_keyboard::WlKeyboard, (), |state, _, event, _| {
    match event {
        wl_keyboard::Event::Keymap { fd, format, size } => {
            let keyboard = match format {
                WEnum::Value(wl_keyboard::KeymapFormat::XkbV1) => {
                    super::keyboard::Keyboard::read(fd, size)
                }
                _ => None,
            };
            state.input.push(Input::Map(keyboard));
        }
        wl_keyboard::Event::Modifiers {
            mods_depressed,
            mods_latched,
            mods_locked,
            group,
            ..
        } => {
            state.input.push(Input::Modifiers(
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            ));
        }
        wl_keyboard::Event::Key {
            key: code,
            state: WEnum::Value(wl_keyboard::KeyState::Pressed),
            ..
        } => {
            state.input.push(Input::KeyDown(code));
            // A modifier does not repeat, and does not end the repeat of the key held.
            if !matches!(
                code,
                15 | 28 | 29 | 42 | 54 | 56 | 58 | 96 | 97 | 100 | 125 | 126
            ) {
                let first = state.repeat.map(|(first, _)| first);
                state.held = first.map(|first| (code, Instant::now() + first));
            }
        }
        wl_keyboard::Event::Key { key: code, .. } => {
            if state.held.is_some_and(|(held, _)| held == code) {
                state.held = None;
            }
        }
        // A rate of none turns repeat off.
        wl_keyboard::Event::RepeatInfo { rate, delay } => {
            state.repeat = crate::wayland::repeat_info(rate, delay, &mut state.held);
        }
        wl_keyboard::Event::Leave { .. } => {
            state.held = None;
            state.input.push(Input::Leave);
        }
        _ => {}
    }
});

dispatch!(wl_pointer::WlPointer, (), |state, _, event, _| {
    let (x, y) = state.pointer;
    match event {
        wl_pointer::Event::Enter {
            serial,
            surface_x,
            surface_y,
            ..
        } => {
            state.pointer = (surface_x as f32, surface_y as f32);
            // The pointer has no image over a surface until the surface gives it one.
            if let Some(cursor) = &state.cursor {
                cursor.set_shape(serial, wp_cursor_shape_device_v1::Shape::Default);
            }
        }
        wl_pointer::Event::Leave { .. } => {
            state.input.push(Input::PointerLeave);
        }
        wl_pointer::Event::Motion {
            surface_x,
            surface_y,
            ..
        } => {
            state.pointer = (surface_x as f32, surface_y as f32);
            state.input.push(Input::PointerMove(surface_y as f32));
        }
        wl_pointer::Event::Button {
            button: BUTTON,
            state: WEnum::Value(pressed),
            ..
        } => state.input.push(match pressed {
            wl_pointer::ButtonState::Pressed => Input::PointerDown(x, y),
            _ => Input::PointerUp(x, y),
        }),
        // The wheel's turn is a length on the surface, down when positive.
        wl_pointer::Event::Axis {
            axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
            value,
            ..
        } => state.input.push(Input::Wheel(x, y, value as f32)),
        _ => {}
    }
});

dispatch!(wl_touch::WlTouch, (), |state, _, event, _| {
    state.input.push(match event {
        wl_touch::Event::Down { id, x, y, .. } => Input::TouchDown(id, x as f32, y as f32),
        wl_touch::Event::Motion { id, x, y, .. } => Input::TouchMove(id, x as f32, y as f32),
        wl_touch::Event::Up { id, .. } => Input::TouchUp(id),
        wl_touch::Event::Cancel => Input::TouchCancel,
        _ => return,
    });
});
