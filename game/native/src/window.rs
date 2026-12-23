//! The main thread's side: a window whose events are forwarded to the world as
//! plain values. It keeps no world state and answers a close whatever the world did.
use crate::display::DefaultSurface;
use crate::display::{lock, shared, Executor, Renewal, Screen, Shared};
use crate::world::{Capture, Event, Note, SurfaceSlot, Wake};
use crate::{report, spawn_by, Command, Display, Gpu, Options, Seed};
use exact_game_core::{Game, PointerPhase as Phase};
use exact_game_input::PointerButton;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent as Raw, DeviceId, MouseScrollDelta, StartCause, WindowEvent as On};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::monitor::MonitorHandle;
use winit::window::{CursorGrabMode, Window, WindowId};

mod pointer;

/// Main-thread UI overlay attached to the native game window (for example,
/// a native AppKit view tree driven by Exact Contract).
///
/// On AppKit, install controls as subviews of the window's game view. AppKit
/// chooses the view on mouse-down and delivers the drag and release to it.
/// A custom control clears active tracking when its window resigns key or the
/// control is removed. The host releases the game's held input on focus loss.
pub trait Overlay: 'static {
    /// Called once on the main thread after the window is created. `post` sends
    /// `(topic, encoded_payload)` messages to the world thread without blocking.
    fn attach(&mut self, window: Arc<Window>, post: Box<dyn Fn(String, Vec<u8>) + Send + Sync>);
    /// Called when the window's logical size or scale changes.
    fn resize(&mut self, points: [f32; 2], scale: f64);
    /// Called on the main thread when the world publishes a newer surface record.
    fn record(&mut self, json: &str);
    /// Called before the window closes and the world thread joins.
    fn detach(&mut self) {}
    /// Returns true if an overlay control currently owns keyboard focus.
    fn captures_keyboard(&self) -> bool {
        false
    }
}

/// What the main thread holds of a world: where to send events, the world's
/// thread, the surfaces it hands the world's display, the window, and the
/// pointer's buttons. It drops each surface the display retires when told. However
/// it is dropped (a close, an error, a panic), it asks the world to stop, joins
/// it, drops every surface left (retired, or made and never taken), and only then
/// the window.
pub struct Side<W, B = DefaultSurface> {
    events: Arc<Sender<Event>>,
    world: Option<JoinHandle<()>>,
    surfaces: Shared<B>,
    window: Option<W>,
    /// The world stopped; a close was asked for; the buttons down.
    state: (bool, bool, u32),
    contact: bool,
    epoch: u32,
    keys: Vec<String>,
    #[doc(hidden)]
    pub seed: Option<Seed>,
}

impl<W, B> Side<W, B> {
    /// The side of a world that `events` reaches; a [`Wake`] made of the same
    /// sender reaches it only while the side holds it.
    pub fn new(
        events: impl Into<Arc<Sender<Event>>>,
        world: Option<JoinHandle<()>>,
        surfaces: Shared<B>,
        window: W,
    ) -> Self {
        let (window, state, seed) = (Some(window), (false, false, 0), None);
        Side {
            events: events.into(),
            world,
            surfaces,
            window,
            state,
            contact: false,
            epoch: 0,
            keys: vec![],
            seed,
        }
    }

    fn seeded(&self, seed: Seed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    pub fn window(&self) -> &W {
        self.window
            .as_ref()
            .expect("a window until the side is dropped")
    }

    /// Sends an event; a stopped world takes none.
    pub fn forward(&mut self, event: Event) {
        if !self.state.0 {
            let _ = self.events.send(event);
        }
    }

    /// The cursor moved, with a button down or none: the world's input decides
    /// what a move means.
    pub fn moved(&mut self, at: [f64; 2]) {
        if self.state.2 > 0 || !self.seeded(Seed::HoverDropped) {
            self.forward(Event::Pointer(at, Phase::Move));
        }
    }

    /// A button at the cursor's last position: the first down starts the pointer's
    /// contact and the last up ends it, as a browser's pointer events do. The window
    /// library keeps the pointer while a button is down (macOS reports a drag
    /// outside the view, and Windows captures the mouse), so nothing grabs it here.
    pub fn button(&mut self, button: PointerButton, down: bool, at: [f64; 2]) {
        self.pointer_button(button, down, at, false);
    }

    fn key(&mut self, code: String, down: bool) {
        self.keys.retain(|k| k != &code);
        if down {
            self.keys.push(code.clone());
        }
        self.forward(Event::Key(code, down));
    }

    fn world(&mut self, epoch: u32, at: [f64; 2]) {
        self.epoch = epoch;
        #[cfg(all(test, debug_assertions))]
        if self.seeded(Seed::ForgetContact) {
            self.contact = false;
        }
        self.cancel_contact(at);
        for code in self.keys.clone() {
            self.forward(Event::Key(code, true));
        }
        for &button in PointerButton::ALL {
            if self.state.2 & (1 << button as u32) != 0 {
                self.forward(Event::Button(button, true));
            }
        }
    }

    fn capture_event(&mut self, event: Capture) {
        self.forward(Event::Captured(self.epoch, event));
    }
    fn cancel_contact(&mut self, at: [f64; 2]) {
        if std::mem::take(&mut self.contact) {
            self.forward(Event::Pointer(at, Phase::Cancel));
        }
    }
    fn captured(&mut self, at: [f64; 2]) {
        self.cancel_contact(at);
        self.capture_event(Capture::Lock(true));
    }
    fn pointer_button(&mut self, button: PointerButton, down: bool, at: [f64; 2], captured: bool) {
        let before = self.state.2;
        let bit = 1 << button as u32;
        if down {
            self.state.2 |= bit;
        } else {
            self.state.2 &= !bit;
        }
        if before == self.state.2 {
            return;
        }
        if down && before == 0 && !captured {
            self.contact = true;
            self.forward(Event::Pointer(at, Phase::Down));
        } else if self.state.2 == 0 && std::mem::take(&mut self.contact) {
            self.forward(Event::Pointer(at, Phase::Up));
        }
        #[cfg(all(test, debug_assertions))]
        if self.seeded(Seed::DropRightRelease) && button == PointerButton::Right && !down {
            return;
        }
        self.forward(Event::Button(button, down));
    }

    /// Focus; a loss forgets the buttons down, whose releases go elsewhere, and
    /// the world releases what its devices held.
    pub fn focus(&mut self, focused: bool) {
        if !focused && !self.seeded(Seed::FocusKeepsButtons) {
            self.state.2 = 0;
            self.contact = false;
            self.keys.clear();
        }
        self.forward(Event::Focus(focused));
    }

    /// Suspension; entering suspension forgets the buttons down, matching the
    /// world's focus release on `Event::Suspend(true)`.
    pub fn suspend(&mut self, suspended: bool) {
        if suspended {
            self.state.2 = 0;
            self.contact = false;
            self.keys.clear();
        }
        self.forward(Event::Suspend(suspended));
    }

    /// Asks the world to close. True when the loop may exit now, because the world
    /// has already stopped; otherwise it exits on the world's note.
    pub fn close(&mut self) -> bool {
        self.state.1 = true;
        self.state.0 || self.events.send(Event::Close).is_err()
    }

    /// Hands the display the surface made again from the window, or why none could
    /// be, and wakes the world to take it.
    pub fn renewed(&mut self, made: Result<B, String>) {
        if made.is_ok() || !self.seeded(Seed::RenewalFailureKept) {
            lock(&self.surfaces).made = Some(made);
        }
        self.forward(Event::Redraw);
    }

    fn surface_note(
        &mut self,
        note: Note,
        make: impl FnOnce(&W) -> Result<B, String>,
    ) -> Option<Note> {
        match note {
            Note::Renew if !self.state.1 => self.renewed(make(self.window())),
            Note::Renew | Note::Retired | Note::PointerWanted(_) | Note::Surface => {}
            ended => return Some(ended),
        }
        None
    }

    /// Takes the world's note, first dropping the surfaces its display retired:
    /// the title to show, if any, and whether to exit.
    pub fn note(&mut self, note: &Note) -> (Option<String>, bool) {
        if !self.seeded(Seed::RetiredKept) {
            drop(std::mem::take(&mut lock(&self.surfaces).retired));
        }
        match note {
            Note::Stopped(message) if !std::mem::replace(&mut self.state.0, true) => {
                (Some(format!("stopped: {message}")), self.state.1)
            }
            Note::Stopped(_) => (None, self.state.1),
            Note::Closed(_) => (None, true),
            // Only the world's summary ends a close: these come before it.
            Note::Renew | Note::Retired | Note::PointerWanted(_) | Note::Surface => {
                (None, self.seeded(Seed::ClosesEarly) && self.state.1)
            }
        }
    }
}

/// Asks the world to close on an event that closes the window, and gives
/// whether the loop may exit now. On macOS the window library destroys the
/// window only after the loop was asked to exit, or while AppKit terminates
/// the application. In the second case `run_app` does not return, so the
/// loop's exit handler ends the run.
fn window_close<W, B>(event: &On, side: Option<&mut Side<W, B>>) -> Option<bool> {
    let exits = match event {
        On::CloseRequested => true,
        On::Destroyed => !cfg!(target_os = "macos"),
        _ => return None,
    };
    Some(side.is_none_or(Side::close) && exits)
}

/// How long an application quit or a signal waits for the world to end.
pub(crate) const QUIT_WAIT: Duration = Duration::from_secs(10);

fn quit_channel<G: Game>(start: &crate::Start<G>) -> Option<(Sender<bool>, Receiver<bool>)> {
    (cfg!(target_os = "macos") && start.keeps_saves()).then(mpsc::channel)
}

/// The world reports success after saving. On failure it has already printed
/// the cause, so an empty error carries just the exit status. Only a running
/// world with a store needs to confirm the save.
fn quit<W, B>(
    side: Option<&mut Side<W, B>>,
    last: Option<&Receiver<bool>>,
    stop: &Stop,
    wait: Duration,
) -> Result<(), String> {
    if stop.failed.load(Ordering::SeqCst) {
        return Err(String::new());
    }
    let (Some(side), Some(last)) = (side, last) else {
        return Ok(());
    };
    if !side.state.1 {
        side.close();
    }
    match last.recv_timeout(wait) {
        Ok(true) => Ok(()),
        Ok(false) => Err(String::new()),
        Err(RecvTimeoutError::Timeout) => Err(format!(
            "the world did not close within {} s of the quit. The last save is unconfirmed. Close the window before quitting to wait for the save.",
            wait.as_secs_f64()
        )),
        Err(RecvTimeoutError::Disconnected) => Err(
            "the world's thread ended without a last note. Reopen the game to check the last save."
                .into(),
        ),
    }
}

#[derive(Default)]
struct Stop {
    /// A refused start ends the window immediately.
    refused: AtomicBool,
    /// A quit can precede the final note, including during cleanup.
    failed: AtomicBool,
}

/// AppKit can end the process before the thread sends its last note.
fn before_cleanup(stop: &Arc<Stop>) -> impl FnOnce() + Send + 'static {
    let stop = cfg!(any(target_os = "macos", test)).then(|| stop.clone());
    move || {
        if let Some(stop) = stop {
            stop.failed.store(true, Ordering::SeqCst);
        }
    }
}

/// During AppKit termination the event loop can no longer deliver the final
/// note. Send the outcome directly to the quit handler as well.
fn telling(
    stop: Arc<Stop>,
    end: Option<Sender<bool>>,
    send: impl Fn(Note) + Send + 'static,
) -> impl Fn(crate::Told) + Send + 'static {
    move |told| {
        let note = told.unwrap_or_else(|refusal| {
            stop.refused.store(true, Ordering::SeqCst);
            Note::Stopped(refusal)
        });
        if cfg!(any(target_os = "macos", test)) && matches!(note, Note::Stopped(_)) {
            stop.failed.store(true, Ordering::SeqCst);
        }
        if let (Some(end), Note::Closed(_) | Note::Stopped(_)) = (&end, &note) {
            let _ = end.send(matches!(note, Note::Closed(_)));
        }
        send(note)
    }
}

impl<W, B> Drop for Side<W, B> {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Close);
        if let Some(world) = self.world.take().filter(|_| !self.seeded(Seed::NoJoin)) {
            let _ = world.join();
        }
        let mut left = lock(&self.surfaces);
        let made = left.made.take().filter(|_| !self.seeded(Seed::QueuedKept));
        drop((std::mem::take(&mut left.retired), made));
        drop(left);
        drop(self.window.take());
    }
}

/// A key's W3C `code` name, the names `Bindings` use.
fn code(key: KeyCode) -> String {
    match key {
        KeyCode::SuperLeft => "MetaLeft".into(),
        KeyCode::SuperRight => "MetaRight".into(),
        key => format!("{key:?}"),
    }
}

/// The time between frames of the display the window is on.
fn period(monitor: &MonitorHandle) -> Option<Duration> {
    period_from_millihertz(monitor.refresh_rate_millihertz())
}

fn period_from_millihertz(refresh: Option<u32>) -> Option<Duration> {
    let refresh = refresh.filter(|refresh| *refresh != 0)?;
    Some(Duration::from_nanos(1_000_000_000_000 / u64::from(refresh)))
}

struct MonitorState<I> {
    identity: Option<I>,
    period: Option<Duration>,
}

impl<I> Default for MonitorState<I> {
    fn default() -> Self {
        Self {
            identity: None,
            period: None,
        }
    }
}

impl<I: Clone + Eq> MonitorState<I> {
    fn refresh(
        &mut self,
        identity: Option<I>,
        read: impl FnOnce(&I) -> Option<Duration>,
        mut forward: impl FnMut(Duration),
    ) {
        self.identity = identity.clone();
        let Some(now) = identity.as_ref().and_then(read) else {
            return;
        };
        if self.period != Some(now) {
            self.period = Some(now);
            forward(now);
        }
    }

    fn about_to_wait(
        &mut self,
        identity: Option<I>,
        read: impl FnOnce(&I) -> Option<Duration>,
        forward: impl FnMut(Duration),
    ) {
        if self.identity != identity {
            self.refresh(identity, read, forward);
        }
    }
}

/// A window's surface on executor `E`.
type Surface<E> = <<E as Executor>::Screen as Screen>::Surface;

/// Whether a world's stop ends its window at once. A held run's does, and so
/// does a start that was `refused` (its screen, its session or its shaders:
/// the world never ran and the window showed nothing): the loop is left and
/// the run fails with the one line the world gave. Any other stop keeps the
/// window, titled with why, until it is closed.
pub(crate) fn stop_ends(held: bool, refused: bool) -> bool {
    held || refused
}

/// Opens the game's window.
fn create<G: Game>(
    el: &ActiveEventLoop,
    command: &Command,
    options: &Options<G>,
) -> Result<Arc<Window>, String> {
    let [width, height] = command.size.unwrap_or(options.size);
    let inner = winit::dpi::LogicalSize::new(width, height);
    let attributes = Window::default_attributes()
        .with_title(options.title)
        .with_inner_size(inner);
    #[cfg(target_os = "linux")]
    let attributes = if command.held {
        let scale = command.scale.unwrap_or(1.0);
        let [w, h] = crate::start::sized(command.seed).pixels([width, height], scale)?;
        attributes.with_inner_size(winit::dpi::PhysicalSize::new(w, h))
    } else {
        attributes
    };
    let fix = "fix: run where a display is reachable, or use --held";
    let window = el.create_window(attributes);
    Ok(Arc::new(
        window.map_err(|e| format!("no window: {e}; {fix}"))?,
    ))
}

/// The command a window's world runs, at the window's size and scale, and the
/// pixels its display is made at. A held run draws at the size and scale it
/// was given, in a window or not.
fn sized<G: Game>(
    window: &Window,
    command: &Command,
    options: &Options<G>,
) -> Result<(Command, [u32; 2]), String> {
    let (pixels, scale) = (window.inner_size(), window.scale_factor());
    let points = [pixels.width, pixels.height].map(|v| (v as f64 / scale) as f32);
    let mut command = command.clone();
    if !command.held {
        #[cfg(windows)]
        {
            command.window = true;
        }
        (command.size, command.scale) = (Some(points), Some(scale as f32));
    }
    let (points, scale) = (
        command.size.unwrap_or(options.size),
        command.scale.unwrap_or(1.0),
    );
    let pixels = crate::start::sized(command.seed).pixels(points, scale)?;
    Ok((command, pixels))
}

struct App<E: Executor, G: Game> {
    options: Option<Options<G>>,
    command: Command,
    proxy: EventLoopProxy<Note>,
    windows: E::Windows,
    /// The world's thread where it was started before its world, with the
    /// screen it made on the window's layer.
    early: Option<crate::Early<E::Screen>>,
    stop: Arc<Stop>,
    side: Option<Side<Arc<Window>, Surface<E>>>,
    /// Only a Mac game with a store needs confirmation during termination.
    last: Option<Receiver<bool>>,
    /// The cursor and scale last delivered to the world.
    at: ([f64; 2], f64),
    monitor: MonitorState<MonitorHandle>,
    capture: pointer::WindowCapture<Arc<Window>>,
    paused_for_pointer: bool,
    overlay: Option<Box<dyn Overlay>>,
    surface_slot: SurfaceSlot,
    ended: Option<Result<Note, String>>,
}

impl<E: Executor, G: Game<Args: Send>> App<E, G> {
    fn with_overlay(
        options: Option<Options<G>>,
        command: Command,
        proxy: EventLoopProxy<Note>,
        early: Option<crate::Early<E::Screen>>,
        overlay: Option<Box<dyn Overlay>>,
    ) -> Self {
        App {
            options,
            command,
            proxy,
            windows: E::windows(),
            early,
            stop: Arc::default(),
            side: None,
            last: None,
            capture: Default::default(),
            paused_for_pointer: false,
            at: ([0.0; 2], 1.0),
            monitor: MonitorState::default(),
            overlay,
            surface_slot: Arc::new(std::sync::Mutex::new(None)),
            ended: None,
        }
    }

    fn open(&mut self, el: &ActiveEventLoop, options: Options<G>) -> Result<(), String> {
        let window = create(el, &self.command, &options)?;
        self.start(el, options, window)
    }

    /// Starts the world of an open window: on the screen its thread made
    /// before this, or on one that thread makes of the window's surface.
    fn start(
        &mut self,
        el: &ActiveEventLoop,
        options: Options<G>,
        window: Arc<Window>,
    ) -> Result<(), String> {
        let scale = window.scale_factor();
        let (command, _) = sized(&window, &self.command, &options)?;
        let ((events, rx), surfaces) = (mpsc::channel(), shared());
        let events = Arc::new(events);
        #[cfg(windows)]
        if !command.held && command.input.is_none() && !window.has_focus() {
            // A window opened in the background may receive no initial focus loss.
            events
                .send(Event::Focus(false))
                .expect("receiver still local");
        }
        let (proxy, tell) = (self.proxy.clone(), self.proxy.clone());
        let renewal = Renewal {
            ask: Box::new(move |note| drop(proxy.send_event(note))),
            surfaces: surfaces.clone(),
            seed: self.command.seed,
        };
        let (seed, early) = (command.seed, self.early.take());
        type Shows<S> = Box<dyn FnOnce([u32; 2], Option<S>) -> Made + Send>;
        #[cfg(target_os = "linux")]
        let held_window = command.held.then(|| window.clone());
        let display: Shows<E::Screen> = match early.is_some() {
            true => Box::new(move |_, made: Option<E::Screen>| {
                let screen = made.ok_or("the world's thread made no screen before its world")?;
                let gpu = Gpu::on(screen, Some(renewal));
                #[cfg(target_os = "linux")]
                let gpu = gpu.held_window(held_window);
                Ok(Box::new(gpu) as Box<dyn Display>)
            }),
            false => {
                let handed = renewal.hold(E::surface(&self.windows, window.clone())?);
                Box::new(move |pixels, _| {
                    let (surface, renewal) = handed.take();
                    let made = E::for_window(surface, pixels, seed)?;
                    let gpu = Gpu::window(made, renewal)?;
                    #[cfg(target_os = "linux")]
                    let gpu = gpu.held_window(held_window);
                    Ok(Box::new(gpu) as Box<dyn Display>)
                })
            }
        };
        let (end, last) = quit_channel(&options.start).unzip();
        let send = move |note| drop(tell.send_event(note));
        let tell = telling(self.stop.clone(), end, send);
        let wake = Some(Wake::new(&events));
        let surface_wake = self.overlay.is_some().then(|| {
            let proxy = self.proxy.clone();
            let notify: Box<dyn Fn() + Send + 'static> =
                Box::new(move || drop(proxy.send_event(Note::Surface)));
            (self.surface_slot.clone(), notify)
        });
        let world = spawn_by::<G, E::Screen>(
            options,
            &command,
            display,
            rx,
            wake,
            tell,
            before_cleanup(&self.stop),
            early,
            surface_wake,
        )?;
        if let Some(overlay) = self.overlay.as_mut() {
            let post_tx = events.clone();
            let post: Box<dyn Fn(String, Vec<u8>) + Send + Sync> =
                Box::new(move |topic, payload| {
                    let _ = post_tx.send(Event::Message(topic, payload));
                });
            let inner = window.inner_size();
            let points = [
                (inner.width as f64 / scale) as f32,
                (inner.height as f64 / scale) as f32,
            ];
            overlay.attach(window.clone(), post);
            overlay.resize(points, scale);
        }
        self.side = Some(Side::new(events, Some(world), surfaces, window));
        self.last = last;
        self.at.1 = scale;
        self.follow_monitor(true);
        if let Some(seconds) = self.command.seconds {
            let deadline = Instant::now() + Duration::from_secs_f64(seconds);
            el.set_control_flow(ControlFlow::WaitUntil(deadline));
        }
        Ok(())
    }

    /// Ends the window's side (which joins the world), and gives how it ended.
    fn finish(&mut self) -> Option<Result<Note, String>> {
        self.release_pointer(false);
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.detach();
        }
        drop(self.side.take());
        self.ended.take()
    }

    /// Tells the world a newly learned display period. An ordinary wake compares
    /// only monitor identity; events that can alter display facts request a read.
    fn follow_monitor(&mut self, refresh: bool) {
        let Some(side) = self.side.as_mut().filter(|s| !s.state.1) else {
            return;
        };
        let identity = side.window().current_monitor();
        let forward = |period| side.forward(Event::Period(period));
        if refresh {
            self.monitor.refresh(identity, period, forward);
        } else {
            self.monitor.about_to_wait(identity, period, forward);
        }
    }

    fn release_pointer(&mut self, pause: bool) {
        if self.capture.release() {
            if let Some(side) = &mut self.side {
                side.capture_event(Capture::Lock(false));
                if pause {
                    self.paused_for_pointer = true;
                    side.suspend(true);
                }
            }
        }
    }
    fn close(&mut self, el: &ActiveEventLoop, event: &On) -> bool {
        if matches!(event, On::CloseRequested | On::Destroyed) {
            self.release_pointer(false);
        }
        let Some(exit) = window_close(event, self.side.as_mut()) else {
            return false;
        };
        if exit {
            el.exit();
        }
        true
    }
}

impl<E: Executor, G: Game<Args: Send>> ApplicationHandler<Note> for App<E, G> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let Some(options) = self.options.take() else {
            if let Some(side) = self.side.as_mut().filter(|_| !self.paused_for_pointer) {
                side.suspend(false);
            }
            return;
        };
        if let Err(error) = self.open(el, options) {
            self.ended = Some(Err(error));
            el.exit();
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.release_pointer(true);
        if let Some(side) = &mut self.side {
            side.suspend(true);
        }
    }

    fn new_events(&mut self, el: &ActiveEventLoop, cause: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = cause {
            el.set_control_flow(ControlFlow::Wait);
            self.close(el, &On::CloseRequested);
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: Raw) {
        if let (Some(side), Some(motion)) = (
            &mut self.side,
            pointer::motion(&event, self.capture.owned()),
        ) {
            side.capture_event(motion);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: On) {
        if self.close(el, &event) {
            return;
        }
        if self.side.as_ref().is_none_or(|s| s.state.1) {
            return;
        }
        let escape = matches!(&event, On::KeyboardInput{event,..} if event.physical_key == PhysicalKey::Code(KeyCode::Escape) && event.state.is_pressed());
        if self.capture.owned() && (escape || matches!(event, On::Focused(false))) {
            self.release_pointer(true);
            if escape {
                return;
            }
        }
        let side = self.side.as_mut().expect("open window");
        let (cursor, scale) = (&mut self.at.0, &mut self.at.1);
        let display_fact = matches!(
            event,
            On::Moved(_) | On::Resized(_) | On::ScaleFactorChanged { .. } | On::Occluded(_)
        );
        let size = |window: &Window| [window.inner_size().width, window.inner_size().height];
        match event {
            On::ScaleFactorChanged { scale_factor, .. } => {
                *scale = scale_factor;
                let px = size(side.window());
                side.forward(Event::Size(px, scale_factor));
                if let Some(overlay) = self.overlay.as_mut() {
                    let pts = px.map(|v| (v as f64 / scale_factor) as f32);
                    overlay.resize(pts, scale_factor);
                }
            }
            On::Resized(_) => {
                let px = size(side.window());
                side.forward(Event::Size(px, *scale));
                if let Some(overlay) = self.overlay.as_mut() {
                    let pts = px.map(|v| (v as f64 / *scale) as f32);
                    overlay.resize(pts, *scale);
                }
            }
            On::Focused(focused) => side.focus(focused),
            On::Occluded(covered) => side.forward(Event::Visible(!covered)),
            On::KeyboardInput { event, .. } => {
                if !self.overlay.as_ref().is_some_and(|o| o.captures_keyboard()) {
                    if let (PhysicalKey::Code(key), false) = (event.physical_key, event.repeat) {
                        side.key(code(key), event.state.is_pressed());
                    }
                }
            }
            On::CursorMoved { position, .. } => {
                *cursor = [position.x, position.y];
                if !self.capture.owned() {
                    side.moved(*cursor);
                }
            }
            On::MouseInput { state, button, .. } => {
                if state.is_pressed() {
                    let focused = side.window().has_focus();
                    match self.capture.press(side, focused, *cursor) {
                        Ok(true) => self.paused_for_pointer = false,
                        Ok(false) => {}
                        Err(error) => {
                            self.paused_for_pointer = true;
                            side.suspend(true);
                            eprintln!("pointer capture failed: {error}; fix: focus the window and click again");
                        }
                    }
                }
                if let Some(button) = PointerButton::parse(&format!("Mouse{button:?}")) {
                    side.pointer_button(button, state.is_pressed(), *cursor, self.capture.owned());
                }
            }
            On::MouseWheel { delta, .. } if self.capture.owned() => {
                side.capture_event(pointer::wheel(delta, *scale))
            }
            On::RedrawRequested => side.forward(Event::Redraw),
            _ => {}
        }
        if display_fact {
            self.follow_monitor(true);
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, note: Note) {
        if matches!(note, Note::Surface) {
            let latest = self
                .surface_slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let (Some(json), Some(overlay)) = (latest, self.overlay.as_mut()) {
                overlay.record(&json);
            }
            return;
        }
        if let Note::PointerWanted((on, epoch)) = note {
            if let Some(side) = self.side.as_mut() {
                self.capture.demand(side, on, epoch, self.at.0);
            }
            return;
        }
        if matches!(note, Note::Closed(_) | Note::Stopped(_)) {
            self.release_pointer(false);
        }
        let Some(side) = &mut self.side else {
            return;
        };
        let (title, exit) = side.note(&note);
        // A held run's window ends with its world, stopped or not, and so
        // does the window of a start that was refused.
        let refused = self.stop.refused.load(Ordering::SeqCst);
        let stopped = matches!(note, Note::Stopped(_));
        let exit = exit || (stopped && stop_ends(self.command.held, refused));
        if let Some(ended) =
            side.surface_note(note, |window| E::surface(&self.windows, window.clone()))
        {
            self.ended = Some(Ok(ended));
        }
        if let Some(title) = title.filter(|_| !side.state.1) {
            side.window().set_title(&title);
        }
        if exit {
            el.exit();
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        self.follow_monitor(false);
    }

    /// On a window close, `run_app` returns and `finish` joins the world.
    /// AppKit ends the process when `applicationWillTerminate:` returns,
    /// so this is the last chance to confirm the save on a quit, and to
    /// fail the run of a world that stopped.
    fn exiting(&mut self, el: &ActiveEventLoop) {
        if !cfg!(target_os = "macos") || el.exiting() {
            return;
        }
        let (side, last) = (self.side.as_mut(), self.last.as_ref());
        if let Err(error) = quit(side, last, &self.stop, QUIT_WAIT) {
            let _ = crate::ended(Err(error));
            std::process::exit(1);
        }
    }
}

/// A window's display, or why none was made.
type Made = Result<Box<dyn Display>, String>;

/// The loop the window's events and the world's notes arrive on.
fn event_loop() -> Result<EventLoop<Note>, String> {
    let fix = "fix: run where a display is reachable, or use --held";
    let event_loop = EventLoop::<Note>::with_user_event().build();
    event_loop.map_err(|e| format!("no event loop: {e}; {fix}"))
}

/// Reports a window's run from how its loop and its world ended.
fn finished(
    run: Result<(), winit::error::EventLoopError>,
    ended: Option<Result<Note, String>>,
    started: Instant,
) -> Result<(), String> {
    run.map_err(|e| format!("event loop: {e}"))?;
    let unstarted = "the window closed before the world started";
    report(ended.unwrap_or(Err(unstarted.into()))?, started)
}

/// Opens the window, runs until it is closed (or `--seconds` pass), and reports.
pub(crate) fn main_with_overlay<E: Executor, G: Game<Args: Send>>(
    options: Options<G>,
    command: Command,
    started: Instant,
    overlay: Option<Box<dyn Overlay>>,
) -> Result<(), String> {
    let event_loop = event_loop()?;
    let proxy = event_loop.create_proxy();
    let mut app = App::<E, G>::with_overlay(Some(options), command, proxy, None, overlay);
    let run = event_loop.run_app(&mut app);
    finished(run, app.finish(), started)
}

#[cfg(all(any(target_os = "macos", target_os = "linux"), feature = "wgpu"))]
pub(crate) mod both;

#[cfg(test)]
mod quit_tests;
#[cfg(test)]
mod tests;
