//! A held run: a script drives the world with no window and no clock, so two runs
//! of one script draw the same frames, and the picture is drawn offscreen.
use crate::world::{Display, Event, Shown, Time, World, VIEW};
use crate::{Command, Options, Run, Seed};
use exact_game_core::Tick;
use exact_game_core::{data, Game, InputEvent, InputKind, Owner, Player, PointerPhase as Phase};
use exact_game_input::{Control, PointerButton};
use exact_game_render_core::LookReport;
use exact_game_session::{GamepadAxis as Axis, GamepadButton as PadButton, Held, Pad};
use exact_gpu_device::{Command as GpuCommand, Frame, Span};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// One script line. A held control describes the initial state. The remaining
/// steps send device events or encoded game arguments, or draw at a phase.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Held { line: usize, control: Held },
    Event(Event),
    Args(Vec<u8>),
    Draw(f32),
}

const GRAMMAR: &str = "write `<tick> key <Code> down|up`, `button <Name> down|up`, `pointer <x> <y> down|move|up|cancel`, `lock granted|lost`, `motion <x> <y>`, `wheel <x> <y>`, `pad <index> joined <player>|left`, `pad <index> button <Name> down|up`, `pad <index> axis <Name> <value>`, `focus lost|gained`, `size <W>x<H> <scale>`, `args <hex>` or `draw <phase>`. `motion` and `wheel` act only after `lock granted`, until `lock lost`, `focus lost` or a pause. At the first tick, before any steps, you can also write `held key <Code>`, `held button <Name>`, `held pad <index> joined <player>`, `held pad <index> button <Name>` or `held pad <index> axis <Name> <value>`";

const KEY: &str = "use a case-sensitive key code such as `KeyA`, `Digit1`, `ArrowLeft` or `Space`";

fn held_line(line: usize, words: &[&str]) -> Option<Line> {
    let control = match *words {
        ["key", code] => Held::Key(key(code)?),
        ["button", name] => Held::Button(PointerButton::parse(name)?),
        ["pad", i, "joined", p] => Held::Pad(i.parse().ok()?, Player(p.parse().ok()?)),
        ["pad", i, "button", b] => Held::PadButton(i.parse().ok()?, PadButton::parse(b)?),
        ["pad", i, "axis", a, v] => Held::PadAxis(i.parse().ok()?, Axis::parse(a)?, axis(v)?),
        _ => return None,
    };
    Some(Line::Held { line, control })
}

/// A live keyboard can send codes that no binding accepts. In a script they
/// would silently leave the game unchanged.
fn key(code: &str) -> Option<String> {
    match Control::parse(code) {
        Ok(Control::Key(code)) => Some(code),
        _ => None,
    }
}

fn line(n: usize, words: &[&str]) -> Option<Line> {
    let signed = |w: &str| w.parse::<f64>().ok().filter(|v| v.is_finite());
    let number = |w: &str| signed(w).filter(|v| *v >= 0.0);
    let down = |w: &str| ["up", "down"].iter().position(|d| *d == w).map(|i| i == 1);
    let names = ["down", "move", "up", "cancel"];
    let phase = |w| names.iter().position(|n| *n == w);
    let pad = |i: &str, event| Some(Event::Pad(i.parse().ok()?, event));
    let event = match *words {
        ["key", code, d] => Event::Key(key(code)?, down(d)?),
        ["lock", "granted"] => Event::PointerLock(true),
        ["lock", "lost"] => Event::PointerLock(false),
        ["motion", x, y] => Event::Motion([signed(x)?, signed(y)?]),
        ["wheel", x, y] => Event::Wheel([signed(x)?, signed(y)?]),
        ["button", b, d] => Event::Button(PointerButton::parse(b)?, down(d)?),
        ["pointer", x, y, p] => {
            let phase = [Phase::Down, Phase::Move, Phase::Up, Phase::Cancel][phase(p)?];
            Event::Pointer([signed(x)?, signed(y)?], phase)
        }
        ["pad", i, "joined", p] => pad(i, Pad::Joined(Player(p.parse().ok()?)))?,
        ["pad", i, "left"] => pad(i, Pad::Left)?,
        ["pad", i, "button", b, d] => pad(i, Pad::Button(PadButton::parse(b)?, down(d)?))?,
        ["pad", i, "axis", a, v] => pad(i, Pad::Axis(Axis::parse(a)?, axis(v)?))?,
        ["focus", "lost"] => Event::Focus(false),
        ["focus", "gained"] => Event::Focus(true),
        ["size", size, scale] => {
            let ((w, h), scale) = (size.split_once('x')?, number(scale)?);
            let pixels = |v: &str| number(v).map(|v| (v * scale).round() as u32);
            Event::Size([pixels(w)?, pixels(h)?], scale)
        }
        ["held", ref words @ ..] => return held_line(n, words),
        ["draw", phase] => return Some(Line::Draw(number(phase)? as f32)),
        // `from_str_radix` alone would take a leading `+`.
        ["args", hex] if hex.len() % 2 == 0 && hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
            let byte = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
            let bytes: Option<Vec<u8>> = (0..hex.len()).step_by(2).map(byte).collect();
            return bytes.map(Line::Args);
        }
        _ => return None,
    };
    Some(Line::Event(event))
}

fn axis(value: &str) -> Option<f32> {
    value.parse::<f32>().ok().filter(|v| v.is_finite())
}

/// Reads a script: one step a line, `<tick> <step>`, in tick order; `#` starts a
/// comment. A position is in pixels of the view; a size is in points at a scale.
pub fn script(text: &str) -> Result<Vec<(u64, Line)>, String> {
    let mut out: Vec<(u64, Line)> = vec![];
    let mut lock = false;
    for (n, text) in text.lines().enumerate() {
        let code = text.split('#').next().unwrap_or("");
        let words: Vec<&str> = code.split_whitespace().collect();
        let Some((tick, words)) = words.split_first() else {
            continue;
        };
        let Some((tick, line)) = tick.parse().ok().zip(line(n + 1, words)) else {
            let (n, text) = (n + 1, text.trim());
            let fix = match *words {
                ["key", code, _] | ["held", "key", code] if key(code).is_none() => KEY,
                _ => GRAMMAR,
            };
            return Err(format!("script line {n}: `{text}` refused; fix: {fix}"));
        };
        if out.last().is_some_and(|(last, _)| *last > tick) {
            return Err(format!("script line {}: fix: order lines by tick", n + 1));
        }
        if matches!(line, Line::Held { .. })
            && !matches!(out.last(), None | Some((_, Line::Held { .. })))
        {
            return Err(misplaced(n + 1, "follows another step"));
        }
        // The session drops travel without the pointer lock, as it does for a
        // mouse that is not captured. After any `lock` line that is the script's choice.
        lock |= matches!(line, Line::Event(Event::PointerLock(_)));
        if !lock && matches!(line, Line::Event(Event::Motion(_) | Event::Wheel(_))) {
            let (n, text) = (n + 1, text.trim());
            return Err(format!("script line {n}: `{text}` does nothing without the pointer lock; fix: write `{tick} lock granted` before it, or `{tick} lock lost` if the game must ignore it"));
        }
        out.push((tick, line));
    }
    Ok(out)
}

fn misplaced(number: usize, why: &str) -> String {
    format!("script line {number}: a held line {why}; fix: write the held lines first, at the starting tick")
}

const KEPT: &[u8; 9] = b"EXACT3KP\x02";

/// Encodes a kept world and committed settings in one envelope.
pub(crate) fn envelope(save: &[u8], settings: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(KEPT.len() + 16 + save.len() + settings.len());
    bytes.extend_from_slice(KEPT);
    bytes.extend_from_slice(&(save.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&(settings.len() as u64).to_le_bytes());
    bytes.extend_from_slice(save);
    bytes.extend_from_slice(settings);
    bytes
}

pub(crate) fn kept_parts(bytes: &[u8]) -> Result<(&[u8], &[u8]), String> {
    let refused = || "the durable save is cut short; fix: keep the blob the host wrote".to_string();
    if !bytes.starts_with(KEPT) {
        return Err(
            "the durable save has another format; fix: keep the blob the host wrote".into(),
        );
    }
    let at = KEPT.len();
    let save_len = u64::from_le_bytes(
        bytes
            .get(at..at + 8)
            .ok_or_else(refused)?
            .try_into()
            .unwrap(),
    );
    let settings_len = u64::from_le_bytes(
        bytes
            .get(at + 8..at + 16)
            .ok_or_else(refused)?
            .try_into()
            .unwrap(),
    );
    let body = at.checked_add(16).ok_or_else(refused)?;
    let save_end = body
        .checked_add(usize::try_from(save_len).map_err(|_| refused())?)
        .ok_or_else(refused)?;
    let settings_end = save_end
        .checked_add(usize::try_from(settings_len).map_err(|_| refused())?)
        .ok_or_else(refused)?;
    let save = bytes.get(body..save_end).ok_or_else(refused)?;
    let settings = bytes.get(save_end..settings_end).ok_or_else(refused)?;
    // Earlier envelopes can have a device trailer after the settings.
    Ok((save, settings))
}

fn hash(bytes: &[u8]) -> u64 {
    let mut h = data::Hasher::new();
    h.bytes(bytes);
    h.finish()
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}; fix: name a readable file", path.display()))
}

pub(crate) fn read_script(path: &Path) -> Result<Vec<(u64, Line)>, String> {
    script(&String::from_utf8_lossy(&read(path)?))
}

pub(crate) fn timed_input(lines: Vec<(u64, Line)>) -> Result<VecDeque<(u64, Event)>, String> {
    lines
        .into_iter()
        .map(|(at, line)| match line {
            Line::Held { line, .. } => Err(format!(
                "script line {line}: held controls at tick {at} need a held clock; fix: remove the held lines or replace --seconds and --offscreen with --held --ticks N"
            )),
            Line::Draw(_) | Line::Args(_) | Line::Event(Event::Size(..)) => Err(format!(
                "tick {at} needs a held clock; fix: use only device events or run with --held"
            )),
            Line::Event(event) => Ok((at, event)),
        })
        .collect()
}

/// What a held run drew: each frame's tick, phase and digest; the last picture
/// and its report; the world's hash.
pub struct Drawn {
    pub frames: Vec<(u64, f32, u64)>,
    pub picture: Option<Vec<u8>>,
    pub report: LookReport,
    /// Counts from the final draw when `--report` was requested.
    pub render_workload: Option<RenderWorkload>,
    pub hash: u64,
    /// What a consumer wrote at the end: a sounding game's samples' digest.
    pub sound: Option<String>,
}

/// Render commands in one frame. Each direct input is counted once per instance.
/// Indirect draws contribute to both draw counts. Their inputs live in GPU buffers.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RenderWorkload {
    pub render_passes: usize,
    pub draws: usize,
    pub direct_indices: u128,
    pub direct_vertices: u128,
    pub indirect_draws: usize,
}

impl RenderWorkload {
    fn count(commands: &[GpuCommand]) -> Self {
        // Two u32 spans can fill a u64 in one draw.
        let len = |span: &Span| u128::from(span.end.saturating_sub(span.start));
        let mut work = Self::default();
        for command in commands {
            match command {
                GpuCommand::BeginRenderPass(_) => work.render_passes += 1,
                GpuCommand::Draw(vertices, instances) => {
                    work.draws += 1;
                    work.direct_vertices += len(vertices) * len(instances);
                }
                GpuCommand::DrawIndexed(indices, _, instances) => {
                    work.draws += 1;
                    work.direct_indices += len(indices) * len(instances);
                }
                GpuCommand::DrawIndirect(..) | GpuCommand::DrawIndexedIndirect(..) => {
                    work.draws += 1;
                    work.indirect_draws += 1;
                }
                _ => {}
            }
        }
        work
    }
}

/// The digest of a frame as every host encodes it.
pub fn digest(frame: &Frame) -> u64 {
    hash(&exact_gpu_device::encode(frame))
}

/// A display that executes nothing: a run that asks for no picture needs no device.
impl Display for () {
    fn compiles_source(&self) -> bool {
        true
    }
    fn show(&mut self, _: Frame, _: bool) -> Result<Shown, String> {
        Ok(Shown::Done(None))
    }
    fn resize(&mut self, _: [u32; 2]) -> Result<(), String> {
        Ok(())
    }
    fn paced(&self) -> bool {
        false
    }
    fn describe(&self) -> String {
        "no device".into()
    }
}

/// Runs `command.ticks` ticks from the start, or from the loaded save, through
/// the script, drawing at each `draw` and at phase 1 after the last tick. The
/// picture is drawn on the GPU when a screenshot or a report asks for it. A world
/// that stays paused is refused with how to resume it.
///
/// Returns the [`World`] and [`Drawn`] in memory. To write the requested
/// `screenshot`, `report`, `frames` and `save` files, pass both to [`write()`]
/// as the command line does. `write` also keeps the world in the game's store,
/// if it has one, and returns the text for `hash`.
///
/// ```
/// use exact_game_native::{held, Command};
/// # use exact_game_native::{Options, Start};
/// # use exact_game_web_fixture::{Args, Drift, IDENTITY};
///
/// # fn main() -> Result<(), String> {
/// # let options = Options::<Drift> {
/// #     title: "Drift",
/// #     start: Start::new(IDENTITY, Args::default()),
/// #     bindings: None,
/// #     size: [544.0, 544.0],
/// # };
/// let save = std::env::temp_dir().join(format!("held-run-{}.save", std::process::id()));
/// # let _ = std::fs::remove_file(&save); // left by a failed run with this process id
/// let command = Command { ticks: 30, save: Some(save.clone()), ..Command::default() };
/// let (mut world, drawn) = held::run(&options, &command)?;
/// assert!(!save.exists());
/// held::write(&command, &mut world, &drawn)?;
///
/// let resume = Command { load: Some(save.clone()), ..Command::default() };
/// let (_, resumed) = held::run(&options, &resume)?;
/// assert_eq!(resumed.hash, drawn.hash);
/// # std::fs::remove_file(save).map_err(|e| e.to_string())
/// # }
/// ```
///
/// In a development build, a grouped inspection (`--capture-at`) makes `run`
/// write each earlier shot's screenshot and report itself, with the tick as an
/// added extension (`shot.png.45`), and print its tick and hash on standard
/// output. Call `write` for the final shot.
#[cfg(feature = "wgpu")]
pub fn run<G: Game>(options: &Options<G>, command: &Command) -> Result<(World, Drawn), String> {
    run_with::<crate::Wgpu, G>(options, command)
}

/// Runs as `run` does, drawing offscreen on executor `E`.
pub fn run_with<E: crate::Executor, G: Game>(
    options: &Options<G>,
    command: &Command,
) -> Result<(World, Drawn), String> {
    run_on_with::<E, G>(options, command, None, &mut Instant::now())
}

/// Runs as `run` does, presenting to a window's display when one is given.
/// The script supplies input. A close ends a pending draw. Otherwise the held
/// ticks wait up to ten seconds by `time` for the window to show the frame,
/// retrying when a replacement surface arrives. Its picture is of a frame shown.
#[cfg(feature = "wgpu")]
pub fn run_on<G: Game>(
    options: &Options<G>,
    command: &Command,
    window: Option<(Box<dyn Display>, &Receiver<Event>)>,
    time: &mut dyn Time,
) -> Result<(World, Drawn), String> {
    run_on_with::<crate::Wgpu, G>(options, command, window, time)
}

/// Runs as `run_on` does, drawing offscreen on executor `E` where no window is given.
pub fn run_on_with<E: crate::Executor, G: Game>(
    options: &Options<G>,
    command: &Command,
    window: Option<(Box<dyn Display>, &Receiver<Event>)>,
    time: &mut dyn Time,
) -> Result<(World, Drawn), String> {
    let offscreen = &mut |pixels| Ok(Box::new(E::offscreen(pixels)?) as Box<dyn Display>);
    run_on_by(options, command, window, time, offscreen)
}

/// Runs as `run_on` does, drawing where no window is given on the display
/// `offscreen` makes of a size in pixels.
pub(crate) fn run_on_by<G: Game>(
    options: &Options<G>,
    command: &Command,
    window: Option<(Box<dyn Display>, &Receiver<Event>)>,
    time: &mut dyn Time,
    offscreen: &mut dyn FnMut([u32; 2]) -> Result<Box<dyn Display>, String>,
) -> Result<(World, Drawn), String> {
    let (display, events) = window.unzip();
    let lines = command.input.as_deref().map_or(Ok(vec![]), read_script)?;
    #[cfg(debug_assertions)]
    if !command.capture_at.is_empty() && options.start.keeps_saves() {
        return Err("a persistent game can start each shot from a different save; fix: omit --grouped or use an inspect example without a store".into());
    }
    let mut session = options.start.session(command.seed)?;
    let seeded = |seed| cfg!(debug_assertions) && command.seed == Some(seed);
    let restored = options
        .start
        .restore(&mut session, options.bindings.clone())?;
    if let Some(reason) = &restored.refusal {
        eprintln!("{reason}");
    }
    if let Some(path) = &command.load {
        let stored = read(path)?;
        let bytes = if stored.starts_with(KEPT) {
            kept_parts(&stored)?.0
        } else {
            &stored
        };
        if seeded(Seed::LoadsBare) {
            session.load(bytes)?;
        } else {
            options.start.load_save(&mut session, bytes)?;
        }
    }
    let (size, scale) = (
        command.size.unwrap_or(options.size),
        command.scale.unwrap_or(1.0),
    );
    session.attach(VIEW, size, scale)?;
    let display: Box<dyn Display> = match (
        display,
        command.screenshot.is_some() || command.report.is_some(),
    ) {
        (Some(display), _) => display,
        (None, true) => offscreen(session.pixels(size, scale)?)?,
        (None, false) => Box::new(()),
    };
    let mut world = World::new(session, restored.bindings, display)?
        .keeping(restored.store)
        .seeded(command.seed);
    world.shaders(options.start.bundle())?;
    world.frames = command.frames.as_ref().map(|_| vec![]);
    // A held run starts once every picture of `start` has arrived.
    world.arrive()?;
    let now = |world: &World| world.sim().tick().0;
    let start = now(&world);
    let end = start + command.ticks;
    // Check the whole group before writing a shot. Initial controls have
    // their own diagnostic with the line number and the required tick.
    #[cfg(debug_assertions)]
    if !command.capture_at.is_empty() {
        if let Some((at, _)) = lines
            .iter()
            .find(|(at, line)| *at > end && !matches!(line, Line::Held { .. }))
        {
            return Err(format!(
                "script tick {at} is past the latest shot at {end}; fix: move the latest shot to the last script event or remove the later events"
            ));
        }
    }
    let mut lines = lines.into_iter().peekable();
    let mut held = vec![];
    while let Some((at, Line::Held { line, control })) =
        lines.next_if(|(_, line)| matches!(line, Line::Held { .. }))
    {
        if at != start {
            let why = format!("is at tick {at} and the run starts at tick {start}");
            return Err(misplaced(line, &why));
        }
        held.push((line, control));
    }
    resume(&mut world, held)?;
    let setup = options.start.consumer_setup();
    if let Some(attach) = setup {
        attach(&mut world, Run::Held, None)?;
        world.serve()?;
    }
    if let Some((at, _)) = lines.next_if(|(at, _)| *at < start) {
        return Err(format!(
            "script tick {at} has run; fix: start the script at tick {start}"
        ));
    }
    let mut draw = |world: &mut World, phase: f32, read: bool, frames: &mut Vec<_>| {
        let mut render_workload = None;
        let (mut frame, tick) = (None, now(world));
        let (deadline, skips) = (
            time.now() + Duration::from_secs(10),
            world.is(Seed::HeldSkipsReady),
        );
        while time.now() < deadline {
            if skips || world.display.ready()? {
                let shown = world.draw(phase, read, &mut |f| {
                    frame.get_or_insert(digest(f));
                    if read && command.report.is_some() {
                        // A retry replaces the previous attempt. Only Shown::Done returns it.
                        render_workload = Some(RenderWorkload::count(&f.commands));
                    }
                })?;
                match shown {
                    Shown::Done(picture) => {
                        frames.push((tick, phase, frame.unwrap_or_default()));
                        return Ok((picture, render_workload));
                    }
                    Shown::Again if events.is_some() => {}
                    // The device was rebuilt: `start` is written to it again first.
                    Shown::Lost(_) => {
                        world.arrive()?;
                        continue;
                    }
                    _ => break,
                }
            }
            let Some(events) = events else { break };
            // A surface made again wakes the wait; at most 5 ms between tries.
            if matches!(
                time.wait(events, Duration::from_millis(5)),
                Ok(Event::Close) | Err(RecvTimeoutError::Disconnected)
            ) {
                return Err("the window closed during a held run".into());
            }
        }
        Err("the frame was not shown in a held run (one cause is a locked screen, which no public interface reports); fix: run it again in the console session, unlocked".to_string())
    };
    let mut capture = |stop: u64, frames: &mut Vec<_>| -> Result<Drawn, String> {
        loop {
            while let Some((at, line)) = lines.next_if(|(at, _)| *at == now(&world)) {
                match line {
                    Line::Draw(phase) => {
                        draw(&mut world, phase, false, frames)?;
                    }
                    Line::Held { line, .. } => return Err(misplaced(line, "follows another step")),
                    Line::Event(event) => world.apply(event).and_then(|()| world.follow())?,
                    Line::Args(bytes) => {
                        let (at, kind) = (Tick(at), InputKind::Arguments(bytes));
                        let event = InputEvent {
                            at,
                            player: Player(0),
                            kind,
                        };
                        world.session.input(event)?;
                    }
                }
            }
            let at = now(&world);
            let next = lines.peek().map_or(stop, |(at, _)| (*at).min(stop));
            if at >= stop {
                break;
            }
            // A consumer is served each tick, as a live loop serves it each turn.
            let step = if setup.is_some() { 1 } else { next - at };
            world.session.advance(step)?;
            world.serve()?;
            if now(&world) == at && !world.is(Seed::PausedEndsQuietly) {
                let args = data::encode(options.start.args());
                let args: String = args.iter().map(|b| format!("{b:02x}")).collect();
                return Err(format!("the world is paused at tick {at}, so the {} ticks asked for cannot run; fix: resume it in the script with a line `{at} args <hex>` whose arguments clear the game's pause (the run started with `{args}`)", stop - at));
            }
            if now(&world) == at {
                break;
            }
        }
        // An earlier shot leaves the remaining events for the shots after it.
        if let Some((at, _)) = lines.next_if(|_| stop == end) {
            let ticks = lines.next_back().map_or(at, |(last, _)| last) - start;
            return Err(format!(
                "script tick {at} is past the run's end at {end}; fix: raise --ticks to {ticks}"
            ));
        }
        let (picture, render_workload) = draw(&mut world, 1.0, true, frames)?;
        let (report, hash) = (world.session.report(VIEW, 1.0)?, world.session.hash()?);
        Ok(Drawn {
            frames: std::mem::take(frames),
            picture,
            report,
            render_workload,
            hash,
            sound: None,
        })
    };
    let mut frames = vec![];
    #[cfg(debug_assertions)]
    for &tick in &command.capture_at {
        if tick == command.ticks {
            break;
        }
        // Each stop draws as a run's end does, after the script's events through its tick.
        let drawn = capture(start + tick, &mut frames)?;
        let suffix = |path: &Path| path.with_added_extension(tick.to_string());
        write_capture(
            &drawn,
            command.screenshot.as_deref().map(suffix).as_deref(),
            command.report.as_deref().map(suffix).as_deref(),
            seeded(Seed::ScreenshotFlipped),
        )?;
        println!("exact-inspect {} {:016x}", drawn.report.tick.0, drawn.hash);
        frames = drawn.frames;
        // Keep the script's draws in every report. Each shot has its own final draw.
        frames.pop();
    }
    let mut drawn = capture(end, &mut frames)?;
    drawn.sound = world.finish();
    Ok((world, drawn))
}

/// The session drops controls whose actions the world does not hold.
/// Report each dropped key or button at its source line.
fn resume(world: &mut World, lines: Vec<(usize, Held)>) -> Result<(), String> {
    let Some((first, _)) = lines.first() else {
        return world.resume_live();
    };
    if world.session.device_bindings().is_none() {
        return Err(format!(
            "script line {first}: the game states no bindings; fix: remove the held lines"
        ));
    }
    let held = lines.iter().map(|(_, control)| control.clone()).collect();
    if let Err((index, reason)) = world.session.resume_indexed(held) {
        let Some(index) = index else {
            return Err(reason.into());
        };
        let number = lines[index].0;
        let why = match reason.code() {
            "E0181" => "an earlier held line joins this pad; fix: join each pad once",
            "E0182" => "this pad has not joined; fix: write `held pad <index> joined <player>` before its controls",
            "E0185" => "an earlier held line states this axis; fix: state each axis once",
            "E0186" => "an axis line at zero holds nothing; fix: leave it out",
            _ => &reason.sentence,
        };
        return Err(format!("script line {number}: {why}"));
    }
    let retained = world.held();
    for (number, control) in lines {
        if retained.contains(&control) {
            continue;
        }
        let name = match control {
            Held::Key(code) => format!("key {code}"),
            Held::Button(button) => format!("button {}", button.as_str()),
            Held::PadButton(index, button) => format!("pad {index} button {}", button.as_str()),
            _ => continue,
        };
        let start = world.sim().tick().0;
        return Err(format!("script line {number}: the world at tick {start} does not hold `{name}` under the game's bindings; fix: remove the line, or put `{start} {name} down` after the held lines"));
    }
    Ok(())
}

const MAX_REPORT_SEEN: usize = 4096;

pub(super) fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_f32(v: f32) -> String {
    if v.is_finite() {
        format!("{v}")
    } else {
        "0.0".to_owned()
    }
}

fn format_owner(owner: &Owner) -> String {
    match owner {
        Owner::Entity(e) => format!("entity:{}:{}", e.index, e.generation),
        Owner::Instance { scope, key } => {
            if key.len() >= 4 {
                let len = u32::from_le_bytes([key[0], key[1], key[2], key[3]]) as usize;
                if len == key.len() - 4 {
                    if let Ok(name) = std::str::from_utf8(&key[4..]) {
                        return format!("instance:{}:{}:{name}", scope.0, scope.1);
                    }
                }
            }
            let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
            format!("instance:{}:{}:0x{hex}", scope.0, scope.1)
        }
    }
}

/// The report as JSON: preserves `tick`, `hash`, `pixels`, `frames`, `colours`, and `records`,
/// and adds `phase`, `view_id`, `total_entries`, `truncated` (capped at 4096 entries), and `seen`.
///
/// Each `seen` entry's `on_screen` is CPU-projected `LookReport` screen-bounds overlap with the
/// view `[0..width, 0..height]` (NOT GPU pixel occlusion), and producers returning `None` from
/// `Reported::each` are omitted.
pub fn json(drawn: &Drawn) -> String {
    let mut counts = BTreeMap::new();
    for p in drawn.picture.iter().flat_map(|p| p.as_chunks::<4>().0) {
        *counts.entry([p[0], p[1], p[2], p[3]]).or_insert(0u64) += 1;
    }
    let join = |items: Vec<String>| items.join(",");
    let frames = drawn.frames.iter().map(|(tick, phase, digest)| {
        format!(
            "{{\"tick\":{tick},\"phase\":{},\"digest\":\"{digest:016x}\"}}",
            json_f32(*phase)
        )
    });
    let colour = |(rgba, n)| format!("{{\"rgba\":{rgba:?},\"drawn\":{n}}}");
    let colours = counts.iter().map(colour);
    let records = drawn.report.seen.iter().map(|s| {
        let (rect, rgba, depth) = (s.placed.rect, s.placed.tint, s.placed.depth);
        format!(
            "{{\"rect\":[{},{},{},{}],\"rgba\":{rgba:?},\"depth\":{}}}",
            json_f32(rect[0]),
            json_f32(rect[1]),
            json_f32(rect[2]),
            json_f32(rect[3]),
            json_f32(depth)
        )
    });
    let (tick, hash, pixels) = (drawn.report.tick.0, drawn.hash, drawn.report.pixels);
    let phase = json_f32(drawn.report.phase);
    let view_id = VIEW.0;
    let total_entries = drawn.report.seen.len();
    let truncated = total_entries > MAX_REPORT_SEEN;
    let [vw, vh] = [pixels[0] as f32, pixels[1] as f32];
    let mut parts: BTreeMap<(&str, String), u32> = BTreeMap::new();
    let seen = drawn.report.seen.iter().take(MAX_REPORT_SEEN).map(|s| {
        let owner = format_owner(&s.owner);
        let entry = parts.entry((s.producer, owner.clone())).or_insert(0);
        let part = *entry;
        *entry += 1;
        let [l, t, r, b] = s.placed.rect;
        let on_screen = l.is_finite()
            && t.is_finite()
            && r.is_finite()
            && b.is_finite()
            && r > l
            && b > t
            && r > 0.0
            && b > 0.0
            && l < vw
            && t < vh;
        format!(
            "{{\"producer\":{},\"owner\":{},\"part\":{part},\"screen_bounds\":[{},{},{},{}],\"on_screen\":{on_screen}}}",
            json_escape(s.producer),
            json_escape(&owner),
            json_f32(l),
            json_f32(t),
            json_f32(r),
            json_f32(b),
        )
    });
    let head = format!("\"tick\":{tick},\"hash\":\"{hash:016x}\",\"pixels\":{pixels:?}");
    let mut counts = BTreeMap::new();
    for r in &drawn.report.rejected {
        *counts.entry((r.producer, r.reason)).or_insert(0usize) += 1;
    }
    let rejections = counts
        .into_iter()
        .map(|((producer, code), count)| {
            format!(
                r#"{{"producer":{},"code":{},"count":{count}}}"#,
                json_escape(producer),
                json_escape(code)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let capacities = drawn
        .report
        .capacities
        .iter()
        .map(|s| {
            format!(
                r#"{{"producer":{},"code":{},"used":{},"peak":{},"capacity":{},"refused":{}}}"#,
                json_escape(s.producer),
                json_escape(s.code),
                s.used,
                s.peak,
                s.capacity,
                s.refused
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let workload = drawn.render_workload.as_ref().map_or_else(String::new, |w| {
        format!(
            ",\"render_workload\":{{\"render_passes\":{},\"draws\":{},\"direct_indices\":{},\"direct_vertices\":{},\"indirect_draws\":{}}}",
            w.render_passes, w.draws, w.direct_indices, w.direct_vertices, w.indirect_draws
        )
    });
    let (frames, colours) = (join(frames.collect()), join(colours.collect()));
    let (records, seen) = (join(records.collect()), join(seen.collect()));
    let metrics = drawn.picture.as_deref().map_or_else(String::new, |pic| {
        let m = frame_metrics(pic, pixels[0], pixels[1]);
        format!(
            ",\"metrics\":{{\"mean_luma\":{:.3},\"p5\":{:.1},\"p50\":{:.1},\"p95\":{:.1},\"p99\":{:.1},\"clipped_pct\":{:.3},\"left_mean_luma\":{:.3},\"right_mean_luma\":{:.3}}}",
            m.mean_luma, m.p5, m.p50, m.p95, m.p99, m.clipped_pct, m.left_mean_luma, m.right_mean_luma
        )
    });
    format!(
        "{{{head},\"phase\":{phase},\"view_id\":{view_id},\"total_entries\":{total_entries},\"truncated\":{truncated},\"seen\":[{seen}],\"frames\":[{frames}],\"colours\":[{colours}],\"records\":[{records}]{metrics}{workload},\"capacities\":[{capacities}],\"rejections\":[{rejections}]}}"
    )
}
/// Display-referred RGBA frame luminance and clipping diagnostics computed from
/// a held offscreen screenshot (LLP 1228.004 D1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameMetrics {
    pub mean_luma: f32,
    pub p5: f32,
    pub p50: f32,
    pub p95: f32,
    pub p99: f32,
    pub clipped_pct: f32,
    pub left_mean_luma: f32,
    pub right_mean_luma: f32,
}

/// Computes Rec.709 display-referred luminance percentiles (`0..=255`), hard-clip
/// percentage (`rgb == [255, 255, 255]`), and left-vs-right mean luminance.
pub fn frame_metrics(rgba: &[u8], width: u32, height: u32) -> FrameMetrics {
    let total = (width as usize).saturating_mul(height as usize);
    assert!(
        total > 0 && rgba.len() >= total * 4,
        "frame_metrics requires at least width * height * 4 RGBA bytes"
    );
    let mut hist = [0u64; 256];
    let mut sum = 0.0f64;
    let mut left_sum = 0.0f64;
    let mut right_sum = 0.0f64;
    let mut left_n = 0u64;
    let mut right_n = 0u64;
    let mut clipped = 0u64;
    let half_w = (width as usize) / 2;
    for y in 0..height as usize {
        for x in 0..width as usize {
            let i = (y * width as usize + x) * 4;
            let (r, g, b) = (rgba[i], rgba[i + 1], rgba[i + 2]);
            if r == 255 && g == 255 && b == 255 {
                clipped += 1;
            }
            let luma = 0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64;
            let bin = (luma.round() as usize).min(255);
            hist[bin] += 1;
            sum += luma;
            if x < half_w {
                left_sum += luma;
                left_n += 1;
            } else {
                right_sum += luma;
                right_n += 1;
            }
        }
    }
    let percentile = |pct: f64| -> f32 {
        let target = ((total as f64 * pct).ceil() as u64).max(1);
        let mut acc = 0u64;
        for (bin, &count) in hist.iter().enumerate() {
            acc += count;
            if acc >= target {
                return bin as f32;
            }
        }
        255.0
    };
    FrameMetrics {
        mean_luma: (sum / total as f64) as f32,
        p5: percentile(0.05),
        p50: percentile(0.50),
        p95: percentile(0.95),
        p99: percentile(0.99),
        clipped_pct: (clipped as f64 * 100.0 / total as f64) as f32,
        left_mean_luma: if left_n > 0 {
            (left_sum / left_n as f64) as f32
        } else {
            0.0
        },
        right_mean_luma: if right_n > 0 {
            (right_sum / right_n as f64) as f32
        } else {
            0.0
        },
    }
}

/// An RGBA picture as a PNG of stored (uncompressed) blocks, rows top first.
pub fn png(pixels: &[u8], [width, height]: [u32; 2], flipped: bool) -> Vec<u8> {
    let (row, rows) = (width as usize * 4, height as usize);
    let mut raw = Vec::with_capacity((row + 1) * rows);
    for y in 0..rows {
        let y = [y, rows - 1 - y][usize::from(flipped)];
        raw.push(0);
        raw.extend_from_slice(&pixels[y * row..(y + 1) * row]);
    }
    let (mut z, blocks) = (vec![0x78, 0x01], raw.chunks(65_535).collect::<Vec<_>>());
    for (i, block) in blocks.iter().enumerate() {
        let len = block.len() as u16;
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend([len.to_le_bytes(), (!len).to_le_bytes()].concat());
        z.extend_from_slice(block);
    }
    let adler = raw.iter().fold((1u32, 0u32), |(a, b), v| {
        let a = (a + *v as u32) % 65_521;
        (a, (b + a) % 65_521)
    });
    z.extend(((adler.1 << 16) | adler.0).to_be_bytes());
    let header = [
        &width.to_be_bytes()[..],
        &height.to_be_bytes(),
        &[8, 6, 0, 0, 0],
    ]
    .concat();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(b"IHDR", header), (b"IDAT", z), (b"IEND", vec![])] {
        let body = [kind.as_slice(), &data].concat();
        let bit = |c: u32, _| (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg());
        let crc = body
            .iter()
            .fold(!0u32, |c, v| (0..8).fold(c ^ *v as u32, bit));
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(body);
        out.extend((!crc).to_be_bytes());
    }
    out
}

/// Writes the files requested by `command` and returns the text for standard
/// output. Pass the world and result from the same held run.
pub fn write(command: &Command, world: &mut World, drawn: &Drawn) -> Result<String, String> {
    write_with(
        command,
        world,
        drawn,
        &mut crate::durable::Writer::default(),
    )
}

fn write_error(path: &Path, error: std::io::Error) -> String {
    format!("{}: {error}; fix: name a writable path", path.display())
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| write_error(path, e))
}

fn write_capture(
    drawn: &Drawn,
    screenshot: Option<&Path>,
    report: Option<&Path>,
    flipped: bool,
) -> Result<(), String> {
    if let (Some(path), Some(picture)) = (screenshot, &drawn.picture) {
        write_file(path, &png(picture, drawn.report.pixels, flipped))?;
    }
    if let Some(path) = report {
        write_file(path, json(drawn).as_bytes())?;
    }
    Ok(())
}

fn write_with(
    command: &Command,
    world: &mut World,
    drawn: &Drawn,
    writer: &mut crate::durable::Writer,
) -> Result<String, String> {
    write_capture(
        drawn,
        command.screenshot.as_deref(),
        command.report.as_deref(),
        world.is(Seed::ScreenshotFlipped),
    )?;
    if let (Some(path), Some(frames)) = (&command.frames, &world.frames) {
        write_file(path, frames)?;
    }
    if let Some(path) = &command.save {
        let save = world.session.save()?;
        writer
            .replace(path, &save, |_| {})
            .map_err(|e| write_error(path, e))?;
    }
    world.persist()?;
    Ok(match (command.hash, &drawn.sound) {
        (true, Some(sound)) => format!("{:016x}\n{sound}\n", drawn.hash),
        (true, None) => format!("{:016x}\n", drawn.hash),
        (false, _) => String::new(),
    })
}

#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn write_seeded(
    command: &Command,
    world: &mut World,
    drawn: &Drawn,
    seed: Option<crate::DirectorySeed>,
    stop: Option<exact_game_durable::Step>,
) -> Result<String, String> {
    write_with(
        command,
        world,
        drawn,
        &mut crate::durable::Writer::seeded(seed, stop),
    )
}

#[cfg(test)]
mod tests;
