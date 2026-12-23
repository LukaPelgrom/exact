//! Protocol events common to the panel and desktop windows. Each presenter
//! supplies its own Output and Input, with separate keyboard and frame policies.
use super::{Buffers, Input, Output};
use std::io::{ErrorKind, Read};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
pub(super) use std::time::{Duration, Instant};
use wayland_client::backend::WaylandError::Io;
pub(super) use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
pub(super) use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface, wl_touch,
};
pub(super) use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle, WEnum};
pub(super) use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1,
};
pub(super) use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

/// The pointer's first two buttons (`linux/input-event-codes.h`).
const BUTTON: u32 = 0x110;
const SECOND_BUTTON: u32 = 0x111;

/// How far one pointer frame scrolls, and what moved it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Travel {
    pub pixels: f32,
    /// Detents of a wheel, for a pointer that reports them.
    pub notches: f32,
    pub finger: bool,
    /// The finger left the surface it was scrolling.
    pub ended: bool,
    /// When the last of it happened, in the compositor's milliseconds.
    pub time: u32,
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

pub(super) use dispatch;

pub(super) fn lost(error: impl std::fmt::Display) -> String {
    format!("the Wayland display was lost: {error}")
}

pub(super) struct Shell {
    pub compositor: wl_compositor::WlCompositor,
    pub shm: wl_shm::WlShm,
    pub base: xdg_wm_base::XdgWmBase,
    pub shapes: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
}

// Negotiate before starting the worker. Keep the queue so presenting the
// first surface never needs a second registry round trip.
pub(crate) struct Display(
    pub(super) GlobalList,
    pub(super) wayland_client::EventQueue<Surface>,
    pub(super) Shell,
);

impl Display {
    pub(super) fn connect(connection: Connection) -> Result<Self, String> {
        let (globals, queue) = registry_queue_init(&connection)
            .map_err(|e| format!("the display gave no globals: {e}"))?;
        let handle = queue.handle();
        let missing = |e| format!("the compositor lacks a global this host needs: {e}");
        let shell = Shell {
            // Version 4 supports buffer damage and 6 reports the preferred density.
            compositor: globals.bind(&handle, 4..=6, ()).map_err(missing)?,
            shm: globals.bind(&handle, 1..=1, ()).map_err(missing)?,
            // Version 2 names the edges of a tiled window.
            base: globals.bind(&handle, 1..=5, ()).map_err(missing)?,
            shapes: globals.bind(&handle, 1..=1, ()).ok(),
        };
        Ok(Self(globals, queue, shell))
    }
}

pub(super) struct Surface {
    pub(super) surface: wl_surface::WlSurface,
    pub(super) role: xdg_surface::XdgSurface,
    #[allow(dead_code, reason = "the panel leaves its window as it opened")]
    pub(super) window: xdg_toplevel::XdgToplevel,
    pub(super) shell: Shell,
    pub(super) output: Output,
    pub(super) buffers: Option<Buffers>,
    /// Pair the proposed size with its configure event before applying it.
    pub(super) asked: Option<(u32, u32)>,
    states: Option<Vec<u8>>,
    pub(super) configured: bool,
    /// A `xdg_surface::Configure` was acknowledged and needs a `wl_surface.commit()`.
    pub(super) pending_configure: bool,
    pub(super) input: Vec<Input>,
    /// The seat's devices, each while the seat has one.
    keyboard: Option<wl_keyboard::WlKeyboard>,
    mouse: Option<wl_pointer::WlPointer>,
    touch: Option<wl_touch::WlTouch>,
    /// Where the pointer is on the surface.
    pub(super) pointer: (f32, f32),
    /// The corner of the part the pointer is on, and of the part each finger landed on.
    origin: (f32, f32),
    fingers: std::collections::HashMap<i32, (f32, f32)>,
    entered: u32,
    /// The last button press or touch, which a move or a resize continues.
    pub(super) pressed: u32,
    shaped: Option<wp_cursor_shape_device_v1::Shape>,
    axis: Option<(f32, f32, Travel)>,
    /// A single committed image for displays without cursor shapes.
    arrow: Option<(wl_surface::WlSurface, i32, i32)>,
    cursor: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    /// The key held down, by its code, and when it next repeats.
    pub(super) held: Option<(u32, Instant)>,
    /// The compositor's repeat: how long a key is held before its first, and between each.
    pub(super) repeat: Option<(Duration, Duration)>,
    pub(super) closed: bool,
}

impl Surface {
    pub(super) fn open(
        title: &str,
        app_id: &str,
        shell: Shell,
        surface: wl_surface::WlSurface,
        output: Output,
        handle: &QueueHandle<Self>,
    ) -> Self {
        let role = shell.base.get_xdg_surface(&surface, handle, ());
        let window = role.get_toplevel(handle, ());
        window.set_title(title.into());
        window.set_app_id(app_id.into());
        surface.commit();
        Self {
            surface,
            role,
            window,
            shell,
            output,
            buffers: None,
            asked: None,
            states: None,
            configured: false,
            pending_configure: false,
            input: Vec::new(),
            keyboard: None,
            mouse: None,
            touch: None,
            pointer: (0.0, 0.0),
            origin: (0.0, 0.0),
            fingers: Default::default(),
            entered: 0,
            pressed: 0,
            shaped: None,
            axis: None,
            arrow: None,
            cursor: None,
            held: None,
            repeat: None,
            closed: false,
        }
    }

    pub(super) fn wait(
        &mut self,
        queue: &mut wayland_client::EventQueue<Self>,
        mut woken: &UnixStream,
        wait: Option<rustix::time::Timespec>,
    ) -> Result<(), String> {
        if let Some(reading) = queue.prepare_read() {
            let [display, mail] = {
                let fd = reading.connection_fd();
                let readable = rustix::event::PollFlags::IN;
                let mut ready = [
                    rustix::event::PollFd::new(&fd, readable),
                    rustix::event::PollFd::new(woken, readable),
                ];
                #[cfg(feature = "wayland-desktop")]
                let mut more = self.output.transfers().peekable();
                #[cfg(feature = "wayland-desktop")]
                let mut extended;
                #[cfg(feature = "wayland-desktop")]
                let mut ready = if more.peek().is_some() {
                    extended = ready.into_iter().chain(more).collect::<Vec<_>>();
                    &mut extended[..]
                } else {
                    &mut ready[..]
                };
                match rustix::event::poll(&mut ready, wait.as_ref()) {
                    Ok(_) => [0, 1].map(|i| !ready[i].revents().is_empty()),
                    Err(rustix::io::Errno::INTR) => [false; 2],
                    Err(e) => return Err(lost(e)),
                }
            };
            // A readable socket can contain only delete_id events. The
            // library consumes them without queueing a presenter event.
            match display.then(|| reading.read()) {
                Some(Err(Io(e))) if e.kind() == ErrorKind::WouldBlock => {}
                Some(Err(e)) => return Err(lost(e)),
                _ => {}
            }
            let mut wakes = [0; 64];
            while mail && woken.read(&mut wakes).is_ok_and(|read| read == wakes.len()) {}
        }
        queue.dispatch_pending(self).map_err(lost)?;
        Ok(())
    }

    fn travel(&mut self) -> &mut Travel {
        let (x, y) = self.pointer;
        &mut self.axis.get_or_insert((x, y, Travel::default())).2
    }

    fn scrolled(&mut self) {
        if let Some((x, y, travel)) = self.axis.take() {
            if travel.pixels != 0. || travel.notches != 0. || travel.ended {
                self.input.push((Input::AXIS)(x, y, travel));
            }
        }
    }

    /// Show the pointer as `shape` where the compositor draws pointers.
    pub(super) fn shape(&mut self, shape: wp_cursor_shape_device_v1::Shape) {
        if self.shaped != Some(shape) {
            if let Some(cursor) = &self.cursor {
                cursor.set_shape(self.entered, shape);
                self.shaped = Some(shape);
            }
        }
    }

    fn load_arrow(&self, handle: &QueueHandle<Self>) -> Option<(wl_surface::WlSurface, i32, i32)> {
        use std::io::Write;
        let size = std::env::var("XCURSOR_SIZE")
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|n| (8..=512).contains(n))
            .unwrap_or(24);
        let name = std::env::var("XCURSOR_THEME").unwrap_or_else(|_| "default".into());
        let (dimensions, x, y, pixels) = pointer_image(&name, size);
        let (mut file, [(buffer, _)]) = self
            .pool(dimensions, wl_shm::Format::Argb8888, handle)
            .ok()?;
        if file.write_all(&pixels).is_err() {
            buffer.destroy();
            return None;
        }
        let surface = self.shell.compositor.create_surface(handle, CursorRole);
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, dimensions.0 as i32, dimensions.1 as i32);
        surface.commit();
        Some((surface, x, y))
    }

    pub(super) fn pool<const N: usize>(
        &self,
        size: (u32, u32),
        format: wl_shm::Format,
        handle: &QueueHandle<Self>,
    ) -> Result<(std::fs::File, [(wl_buffer::WlBuffer, bool); N]), String> {
        let bytes = (size.0 * size.1 * 4) as usize;
        let fd: OwnedFd = rustix::fs::memfd_create("exact-frame", rustix::fs::MemfdFlags::CLOEXEC)
            .map_err(|e| format!("no memory for the frame: {e}"))?;
        let file = std::fs::File::from(fd);
        file.set_len(N as u64 * bytes as u64)
            .map_err(|e| format!("no memory for the frame: {e}"))?;
        let pool = self
            .shell
            .shm
            .create_pool(file.as_fd(), N as i32 * bytes as i32, handle, ());
        let (width, height) = (size.0 as i32, size.1 as i32);
        let buffer = |index: usize| {
            let offset = (index * bytes) as i32;
            pool.create_buffer(offset, width, height, width * 4, format, handle, index)
        };
        let each = std::array::from_fn(|index| (buffer(index), false));
        pool.destroy();
        Ok((file, each))
    }
}

// Cursor scale notifications must never resize the window.
pub(super) struct CursorRole;
dispatch!(wl_surface::WlSurface, CursorRole, |_, _, _, _| {});

fn pointer_image(name: &str, size: u32) -> ((u32, u32), i32, i32, Vec<u8>) {
    let theme = xcursor::CursorTheme::load(name);
    let load = |icon| {
        let file = std::fs::File::open(theme.load_icon(icon)?).ok()?;
        xcursor::parser::parse_xcursor_stream(&mut std::io::BufReader::new(file))
            .ok()?
            .into_iter()
            .filter(|i| i.width <= 512 && i.height <= 512 && i.xhot < i.width && i.yhot < i.height)
            .min_by_key(|i| i.size.abs_diff(size))
    };
    if let Some(i) = load("left_ptr").or_else(|| load("default")) {
        // The on-disk words are already little-endian premultiplied ARGB.
        let dimensions = (i.width, i.height);
        return (dimensions, i.xhot as i32, i.yhot as i32, i.pixels_rgba);
    }
    // A two-tone arrowhead remains visible on either ground without a theme.
    let mut pixels = vec![0; (size * size * 4) as usize];
    for y in 0..size {
        let end = y.min(size - 1 - y);
        for x in 0..=end {
            let i = ((y * size + x) * 4) as usize;
            let outline = x == 0 || x == end;
            let color = if outline { u32::MAX } else { 0xff000000 };
            pixels[i..i + 4].copy_from_slice(&color.to_le_bytes());
        }
    }
    ((size, size), 0, 0, pixels)
}

dispatch!(wl_registry::WlRegistry, GlobalListContents, |_, _, _, _| {});

delegate_noop!(Surface: ignore wl_compositor::WlCompositor);
delegate_noop!(Surface: ignore wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(Surface: ignore wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);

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

dispatch!(xdg_wm_base::XdgWmBase, (), |_, base, event, _| {
    if let xdg_wm_base::Event::Ping { serial } = event {
        base.pong(serial);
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
    use wl_seat::Capability;
    if has.contains(Capability::Keyboard) {
        state
            .keyboard
            .get_or_insert_with(|| seat.get_keyboard(handle, ()));
    } else if let Some(gone) = state.keyboard.take() {
        gone.release();
        state.held = None;
        state.input.push(Input::KEYBOARD_LEFT);
    }
    if has.contains(Capability::Pointer) {
        state.mouse.get_or_insert_with(|| {
            let pointer = seat.get_pointer(handle, ());
            let shapes = state.shell.shapes.as_ref();
            state.cursor = shapes.map(|shapes| shapes.get_pointer(&pointer, handle, ()));
            pointer
        });
    } else if let Some(gone) = state.mouse.take() {
        if let Some(cursor) = state.cursor.take() {
            cursor.destroy();
        }
        gone.release();
        state.axis = None;
        state.input.push(Input::PointerLeave);
    }
    if has.contains(Capability::Touch) {
        state
            .touch
            .get_or_insert_with(|| seat.get_touch(handle, ()));
    } else if let Some(gone) = state.touch.take() {
        gone.release();
        state.input.push(Input::TouchCancel);
    }
});

dispatch!(wl_pointer::WlPointer, (), |state, mouse, event, handle| {
    use wayland_client::Proxy;
    use wl_pointer::{Axis, AxisSource, Event};
    let (x, y) = state.pointer;
    match event {
        Event::Enter {
            serial,
            surface,
            surface_x,
            surface_y,
        } => {
            state.origin = state.output.origin(&surface);
            state.entered = serial;
            state.shaped = None;
            let (x, y) = state.origin;
            state.motion(x + surface_x as f32, y + surface_y as f32);
            // The pointer has no image over a surface until the surface gives it one.
            state.shape(wp_cursor_shape_device_v1::Shape::Default);
            if state.cursor.is_none() {
                if state.arrow.is_none() {
                    state.arrow = state.load_arrow(handle);
                }
                if let Some((image, x, y)) = &state.arrow {
                    mouse.set_cursor(serial, Some(image), *x, *y);
                }
            }
        }
        Event::Leave { .. } => state.input.push(Input::PointerLeave),
        Event::Motion {
            surface_x,
            surface_y,
            ..
        } => {
            let (x, y) = state.origin;
            state.motion(x + surface_x as f32, y + surface_y as f32)
        }
        Event::Button {
            button: BUTTON,
            state: WEnum::Value(pressed),
            serial,
            ..
        } => state.input.push(match pressed {
            wl_pointer::ButtonState::Pressed => {
                state.pressed = serial;
                Input::PointerDown(x, y)
            }
            _ => Input::PointerUp(x, y),
        }),
        Event::Button {
            button: SECOND_BUTTON,
            state: WEnum::Value(wl_pointer::ButtonState::Pressed),
            serial,
            ..
        } => {
            state.pressed = serial;
            state.input.extend(Input::MENU.map(|menu| menu(x, y)));
        }
        // A frame can identify the source after delivering the displacement.
        Event::AxisSource { axis_source } => {
            state.travel().finger = axis_source == WEnum::Value(AxisSource::Finger);
        }
        Event::Axis {
            axis: WEnum::Value(Axis::VerticalScroll),
            value,
            time,
        } => {
            let travel = state.travel();
            travel.pixels += value as f32;
            travel.time = time;
            if mouse.version() < 5 {
                state.scrolled();
            }
        }
        Event::AxisDiscrete {
            axis: WEnum::Value(Axis::VerticalScroll),
            discrete,
        } => {
            state.travel().notches += discrete as f32;
        }
        Event::AxisStop {
            axis: WEnum::Value(Axis::VerticalScroll),
            time,
        } => {
            let travel = state.travel();
            (travel.ended, travel.time) = (true, time);
        }
        Event::Frame => state.scrolled(),
        _ => {}
    }
});

dispatch!(wl_touch::WlTouch, (), |state, _, event, _| {
    state.input.push(match event {
        wl_touch::Event::Down {
            id,
            x,
            y,
            surface,
            serial,
            ..
        } => {
            state.pressed = serial;
            let (left, top) = state.output.origin(&surface);
            state.fingers.insert(id, (left, top));
            Input::TouchDown(id, left + x as f32, top + y as f32)
        }
        wl_touch::Event::Motion { id, x, y, time } => {
            let (left, top) = state.fingers.get(&id).copied().unwrap_or_default();
            (Input::TOUCH_MOVE)(id, left + x as f32, top + y as f32, time)
        }
        wl_touch::Event::Up { id, time, .. } => (Input::TOUCH_UP)(id, time),
        wl_touch::Event::Cancel => Input::TouchCancel,
        _ => return,
    });
});

dispatch!(xdg_surface::XdgSurface, (), |state, _, event, _| {
    if let xdg_surface::Event::Configure { serial } = event {
        if Input::RESIZE.is_none() {
            state.role.ack_configure(serial);
        }
        if let Some((mode, states)) = Input::MODE.zip(state.states.take()) {
            state.input.push(mode(&states));
        }
        if let Some(resize) = Input::RESIZE {
            let size = state.asked.take().unwrap_or_default();
            state.input.push(resize(serial, size));
        }
        state.configured = true;
        state.pending_configure = true;
    }
});

dispatch!(xdg_toplevel::XdgToplevel, (), |state, _, event, _| {
    // The panel keeps its size unless the compositor specifies both axes.
    let min = i32::from(Input::RESIZE.is_none());
    match event {
        xdg_toplevel::Event::Configure {
            width,
            height,
            states,
        } if width >= min && height >= min => {
            state.asked = Some((width as u32, height as u32));
            state.states = Some(states);
        }
        xdg_toplevel::Event::Close => state.closed = true,
        _ => {}
    }
});

dispatch!(wl_keyboard::WlKeyboard, (), |state, _, event, _| {
    match event {
        wl_keyboard::Event::Key {
            key: code,
            serial,
            state: WEnum::Value(wl_keyboard::KeyState::Pressed),
            ..
        } => {
            state.input.push((Input::KEY_DOWN)(code, serial));
            // A modifier does not repeat, and does not end the repeat of the key held.
            if Input::repeats(code) {
                let first = state.repeat.map(|(first, _)| first);
                state.held = first.map(|first| (code, Instant::now() + first));
            }
        }
        wl_keyboard::Event::Key { key: code, .. } => {
            state.held = state.held.filter(|(key, _)| *key != code);
            if let Some(release) = Input::KEY_UP {
                state.input.push(release(code));
            }
        }
        // A rate of none turns repeat off.
        wl_keyboard::Event::RepeatInfo { rate, delay } => {
            state.repeat = crate::wayland::repeat_info(rate, delay, &mut state.held);
        }
        wl_keyboard::Event::Leave { .. } => {
            state.held = None;
            state.input.push(Input::KEYBOARD_LEFT);
        }
        other => state.keyboard_event(other),
    }
});
