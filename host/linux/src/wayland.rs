//! A session on a Wayland surface (LLP 1231 D6, D12): frames go to the compositor as
//! shared memory, at the density it prefers; keys, the pointer and fingers come from the
//! seat; and the loop sleeps until the display, an input or a timer needs it.
//!
//! The host draws when the compositor asks for a frame and not before, so an app whose
//! output is slowed or hidden draws at that pace.

use crate::host::{After, Calls, Host, Http};
use crate::keys::Held;
use exact_core_engine::{CoreEngine, DataPath};
use std::io::Write;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
mod wire;
use wire::*;

/// What the seat reported, in the order it did, until the loop gives it to the session.
enum Input {
    /// The keys held as the keyboard arrived at the surface, or none as it left.
    Held(Vec<u32>),
    KeyDown(u32),
    KeyUp(u32),
    PointerDown(f32, f32),
    PointerUp(f32, f32),
    PointerLeave,
    Wheel(f32, f32, f32),
    TouchDown(i32, f32, f32),
    TouchMove(i32, f32, f32),
    TouchUp(i32),
    TouchCancel,
}

/// Two buffers in one pool: one the compositor may still read, one to draw the next into.
struct Buffers {
    file: std::fs::File,
    size: (u32, u32),
    each: [(wl_buffer::WlBuffer, bool); 2],
}

struct Output {
    /// A frame is with the compositor, which has not yet asked for the next.
    waiting: bool,
    /// How many buffer pixels the compositor prefers to each of the surface's, and how
    /// many the frame it holds has.
    scale: u32,
    shown_scale: u32,
}

/// Show `host` in a window named `name` until the app closes, and say how it ended. What
/// the system gives an app beyond the display (its keyboard, the background) the app gives
/// the host before ([`Host::keyboard_with`], [`Host::leave_with`]).
pub fn run<
    C: Calls,
    H: Http,
    const DATA: bool,
    const EDITS: bool,
    const ROUTES: bool,
    const SELECT: u32,
>(
    host: &mut Host<C, H, DATA, EDITS, ROUTES, SELECT>,
    name: &str,
) -> Result<After, String>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    let connection = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"));
    let hint =
        |e| format!("{e}; start the app under a Wayland compositor, with WAYLAND_DISPLAY set");
    let Display(globals, mut queue, shell) = connection.and_then(Display::connect).map_err(hint)?;
    let handle = queue.handle();
    // A display with no seat shows the app and sends it no input. From version 3 a
    // device that leaves the seat can be let go.
    let _seat: Option<wl_seat::WlSeat> = globals.bind(&handle, 3..=5, ()).ok();
    let surface = shell.compositor.create_surface(&handle, ());
    let output = Output {
        waiting: false,
        scale: 1,
        shown_scale: 1,
    };
    let mut state = Surface::open(name, name, shell, surface, output, &handle);
    let started = Instant::now();
    host.lend_clock(Box::new(move || started.elapsed().as_secs_f64() * 1000.0))?;
    // What another thread gives the session writes a byte here, which ends the loop's wait.
    let (wake, woken) = UnixStream::pair().map_err(|e| format!("no pipe to wake the loop: {e}"))?;
    for end in [&wake, &woken] {
        end.set_nonblocking(true)
            .map_err(|e| format!("no pipe to wake the loop: {e}"))?;
    }
    host.wake_with(Box::new(move || {
        // A full pipe already holds a wake.
        let _ = (&wake).write(&[0]);
    }));

    loop {
        if state.configured && (!state.output.waiting || state.pending_configure) {
            if let Some(size) = state.asked.take().filter(|&size| size != host.size()) {
                host.resize(size)?;
            }
            if host.stale() || state.output.scale != state.output.shown_scale {
                state.show(host, &handle)?;
            } else if state.pending_configure {
                state.pending_configure = false;
                state.surface.commit();
            }
        }
        queue.flush().map_err(wire::lost)?;
        // The wait ends at the timer's deadline or the held key's next repeat, whichever is first.
        let now = started.elapsed().as_secs_f64() * 1000.0;
        let timer = host.deadline().map(|at| (at - now).max(0.0));
        let repeat = state
            .held
            .map(|(_, at)| at.saturating_duration_since(Instant::now()).as_secs_f64() * 1000.0);
        let left = timer.into_iter().chain(repeat).reduce(f64::min);
        let wait = left.map(|left| rustix::time::Timespec {
            tv_sec: (left / 1000.0) as i64,
            tv_nsec: ((left % 1000.0) * 1e6) as _,
        });
        state.wait(&mut queue, &woken, wait)?;
        if state.closed {
            return Ok(After::Close);
        }
        let mut after = After::Stay;
        for input in std::mem::take(&mut state.input) {
            match input {
                Input::Held(codes) => host.keys_held(&codes),
                Input::KeyDown(code) => after = host.key_down(code, false)?,
                Input::KeyUp(code) => host.key_up(code),
                Input::PointerDown(x, y) => host.pointer_down(x, y)?,
                Input::PointerUp(x, y) => host.pointer_up(x, y)?,
                Input::PointerLeave => host.pointer_leave(),
                Input::Wheel(x, y, dy) => host.wheel(x, y, dy)?,
                Input::TouchDown(id, x, y) => host.touch_down(id, x, y),
                Input::TouchMove(id, x, y) => host.touch_move(id, x, y)?,
                Input::TouchUp(id) => host.touch_up(id)?,
                Input::TouchCancel => host.touch_cancel(),
            }
            if after != After::Stay {
                break;
            }
        }
        if let (Some((code, at)), Some((_, every))) = (state.held.as_mut(), state.repeat) {
            if after == After::Stay && *at <= Instant::now() {
                after = host.key_down(*code, true)?;
                *at = Instant::now() + every;
            }
        }
        if after != After::Stay {
            return Ok(after);
        }
        // What arrived from other threads is delivered, then a timer that is due runs.
        host.settle()?;
        host.wake(started.elapsed().as_secs_f64() * 1000.0)?;
    }
}

#[cfg(test)]
mod tests;

/// The shared buffer uses little-endian XRGB words. Borrow them when the frame already matches.
fn xrgb(pixels: &[u32]) -> std::borrow::Cow<'_, [u8]> {
    if cfg!(target_endian = "little") {
        return bytemuck::cast_slice(pixels).into();
    }
    std::borrow::Cow::Owned(pixels.iter().flat_map(|p| p.to_le_bytes()).collect())
}

#[cfg(feature = "wayland-desktop")]
impl Output {
    fn transfers(&self) -> std::iter::Empty<rustix::event::PollFd<'_>> {
        std::iter::empty()
    }
}

impl Output {
    // The panel is one surface.
    fn origin(&self, _: &wl_surface::WlSurface) -> (f32, f32) {
        (0., 0.)
    }
}

impl Input {
    // The panel already interprets every axis source in surface coordinates.
    const AXIS: fn(f32, f32, Travel) -> Self = |x, y, by| Self::Wheel(x, y, by.pixels);
    const TOUCH_MOVE: fn(i32, f32, f32, u32) -> Self = |id, x, y, _| Self::TouchMove(id, x, y);
    const TOUCH_UP: fn(i32, u32) -> Self = |id, _| Self::TouchUp(id);
    const MENU: Option<fn(f32, f32) -> Self> = None;
    const MODE: Option<fn(&[u8]) -> Self> = None;
    const KEY_DOWN: fn(u32, u32) -> Self = |code, _| Self::KeyDown(code);
    const RESIZE: Option<fn(u32, (u32, u32)) -> Self> = None;
    const KEY_UP: Option<fn(u32) -> Self> = Some(Self::KeyUp);
    fn repeats(code: u32) -> bool {
        Held::bit(code).is_none()
    }
    const KEYBOARD_LEFT: Self = Self::Held(Vec::new());
}

impl Surface {
    fn keyboard_event(&mut self, event: wl_keyboard::Event) {
        if let wl_keyboard::Event::Enter { keys, .. } = event {
            let (codes, _) = keys.as_chunks::<4>();
            let held = codes.iter().copied().map(u32::from_ne_bytes).collect();
            self.input.push(Input::Held(held));
        }
    }
    fn motion(&mut self, x: f32, y: f32) {
        self.pointer = (x, y);
    }

    /// Paint the session into a buffer the compositor is not reading and commit it. With
    /// both buffers held, the frame waits for one to come back.
    fn show<
        C: Calls,
        H: Http,
        const DATA: bool,
        const EDITS: bool,
        const ROUTES: bool,
        const SELECT: u32,
    >(
        &mut self,
        host: &mut Host<C, H, DATA, EDITS, ROUTES, SELECT>,
        handle: &QueueHandle<Self>,
    ) -> Result<(), String>
    where
        CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
    {
        let painted = host.stage();
        // A denser display is given each pixel as a square of its own pixels.
        let dense = (self.output.scale > 1).then(|| painted.frame.scaled(self.output.scale));
        let frame = dense.as_ref().unwrap_or(&painted.frame);
        let size = (frame.width, frame.height);
        let bytes = (size.0 * size.1 * 4) as usize;
        if self.buffers.as_ref().map(|b| b.size) != Some(size) {
            let (file, each) = self.pool(size, wl_shm::Format::Xrgb8888, handle)?;
            if let Some(old) = self.buffers.replace(Buffers { file, size, each }) {
                for (buffer, _) in old.each {
                    buffer.destroy();
                }
            }
        }
        let buffers = self.buffers.as_mut().expect("the buffers were just made");
        let Some(free) = buffers.each.iter().position(|(_, held)| !held) else {
            return Ok(());
        };
        let pixels = xrgb(&frame.pixels);
        let written = buffers.file.write_all_at(&pixels, (free * bytes) as u64);
        written.map_err(|e| format!("the frame could not be written: {e}"))?;
        buffers.each[free].1 = true;
        self.surface.set_buffer_scale(self.output.scale as i32);
        self.output.shown_scale = self.output.scale;
        self.surface.attach(Some(&buffers.each[free].0), 0, 0);
        self.surface
            .damage_buffer(0, 0, size.0 as i32, size.1 as i32);
        self.surface.frame(handle, ());
        self.surface.commit();
        self.pending_configure = false;
        self.output.waiting = true;
        host.present(painted)
    }
}

dispatch!(wl_surface::WlSurface, (), |state, _, event, _| {
    if let wl_surface::Event::PreferredBufferScale { factor } = event {
        state.output.scale = factor.max(1) as u32;
    }
});
dispatch!(wl_callback::WlCallback, (), |state, _, event, _| {
    if let wl_callback::Event::Done { .. } = event {
        state.output.waiting = false;
    }
});

pub(crate) fn repeat_info(
    rate: i32,
    delay: i32,
    held: &mut Option<(u32, Instant)>,
) -> Option<(Duration, Duration)> {
    if rate <= 0 {
        *held = None;
        return None;
    }
    let first = Duration::from_millis(delay.max(0) as u64);
    Some((first, Duration::from_secs_f64(1.0 / f64::from(rate))))
}
