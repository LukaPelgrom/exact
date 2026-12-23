//! The sounding game in the window's world, heard through a recording that asks for
//! frames as the window's time passes, as a device's thread does.
#![allow(dead_code)]

use exact_game_audio::{decode, Audio, Mixer, Rendered, Samples, Source};
use exact_game_core::{Game, Tick};
use exact_game_native::{Consumer, Event, Got, Start, Time, World, VIEW};
use exact_game_native_sound::{Count, Counts, Format, Heard, Recorder, Seed};
use exact_game_session::Reader;
use exact_game_web::WebGame;
use exact_game_web_sounding::{sounds, Args, Sounding};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

pub type Check = Result<(), String>;

#[macro_export]
macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

/// The sounding game as its pinned digest was rendered: 64 bodies, the drift seed.
pub fn start() -> Start<Sounding> {
    start_of()
}

/// As `start`, for a game that passes its calls to the sounding game.
pub fn start_of<G: Game<Args = Args>>() -> Start<G> {
    let args = Args {
        bodies: 64,
        ..Args::default()
    };
    Start::new(Sounding::identity(), args)
        .seed(exact_game_drift::SEED)
        .producers(<Sounding as WebGame>::producers)
}

/// The game's one-shots, over continuous voices that are silent: a voice starts
/// again with each history, so only one-shots can match a recording never split.
pub fn one_shots() -> Audio {
    let samples = |wave: Vec<i16>| Source::Samples(Samples::mono(24_000, wave));
    let ramp = |n: i16, step: i16| samples((1..=n).map(|i| i * step).collect());
    let mut bank = Audio::new()
        .bus("effects")
        .sound("blip", ramp(400, 50))
        .sound("click", ramp(480, 31));
    for name in ["bell", "tap", "hum", "buzz", "hiss"] {
        bank = bank.sound(name, samples(vec![0; 480]));
    }
    bank
}

/// The world, its view attached, shown on a display that executes nothing.
pub fn world() -> Result<World, String> {
    let mut session = start().session(None)?;
    session.attach(VIEW, [160.0, 120.0], 1.0)?;
    World::new(session, None, Box::new(()))
}

pub fn stereo(rate: u32) -> Format {
    Format { rate, channels: 2 }
}

/// A recorded output at `format` and the counts of the consumer installed in
/// `world`, held or live, seeded or not.
pub fn heard(
    world: &mut World,
    format: Option<Format>,
    held: bool,
    seed: Option<Seed>,
) -> (Recorder, Arc<Counts>) {
    let (recorder, reader) = (Recorder::new(format), world.reader());
    let mut heard = heard_by(reader.clone(), &recorder, held);
    heard.seed = seed;
    let counts = heard.counts();
    world.consume(reader, Box::new(heard) as Consumer);
    (recorder, counts)
}

pub fn heard_by(reader: Reader, recorder: &Recorder, held: bool) -> Heard {
    let output = Box::new(recorder.clone());
    match held {
        true => Heard::held(&sounds(), reader, recorder.clone()),
        false => Heard::new(&sounds(), reader, output),
    }
}

pub const PERIOD: Duration = Duration::from_nanos(16_666_667);

/// Turns of the window at 60 Hz, the recording asked for their time while `on`.
pub fn turns(world: &mut World, paced: &mut Paced, now: &mut Duration, n: u32, on: bool) -> Check {
    for _ in 0..n {
        *now += PERIOD;
        world.turn(*now)?;
        if on {
            paced.pass(PERIOD);
        }
    }
    Ok(())
}

/// The instants of a display at 60 Hz from one second, with gaps where the world
/// stalls: `(at tick, seconds)`.
pub fn instants(ticks: u64, stalls: &[(u64, f64)]) -> Vec<Duration> {
    let (mut at, mut now) = (vec![], 1.0f64);
    for t in 0..ticks {
        now += 1.0 / 60.0;
        now += stalls.iter().filter(|s| s.0 == t).map(|s| s.1).sum::<f64>();
        at.push(Duration::from_nanos((now * 1e9).round() as u64));
    }
    at
}

/// The window's time at given instants, during which the recording asks for
/// frames, `blocks` at a time in turn, at its rate times `speed`; it keeps what it
/// is handed when asked to.
pub struct Paced {
    pub at: Vec<Duration>,
    pub next: usize,
    pub recorder: Recorder,
    pub per_second: f64,
    pub blocks: Vec<usize>,
    pub block: usize,
    pub owed: f64,
    pub samples: Vec<f32>,
    pub keep: bool,
    /// Where each call's samples began, and the tick the player was to render next.
    pub marks: Vec<(usize, u64)>,
    pub counts: Option<Arc<Counts>>,
}

impl Paced {
    pub fn new(at: Vec<Duration>, recorder: &Recorder, rate: u32, speed: f64) -> Paced {
        Paced {
            at,
            next: 1,
            recorder: recorder.clone(),
            per_second: rate as f64 * speed,
            blocks: vec![512],
            block: 0,
            owed: 0.0,
            samples: vec![],
            keep: false,
            marks: vec![],
            counts: None,
        }
    }

    /// The device asks for the frames `elapsed` holds.
    pub fn pass(&mut self, elapsed: Duration) {
        self.owed += elapsed.as_secs_f64() * self.per_second;
        loop {
            let block = self.blocks[self.block % self.blocks.len()];
            if self.owed < block as f64 {
                break;
            }
            let next = self.counts.as_ref().map_or(0, |c| c.player(Count::Next));
            self.marks.push((self.samples.len(), next));
            let (keep, samples) = (self.keep, &mut self.samples);
            self.recorder
                .call(block, &mut |s| samples.extend(s.iter().filter(|_| keep)));
            (self.owed, self.block) = (self.owed - block as f64, self.block + 1);
        }
    }
}

impl Time for Paced {
    fn now(&mut self) -> Duration {
        self.at[self.next - 1]
    }
    fn wait(&mut self, _: &Receiver<Event>, wait: Duration) -> Got {
        if wait.is_zero() {
            return Err(RecvTimeoutError::Timeout);
        }
        self.next += 1;
        if self.next > self.at.len() {
            return Err(RecvTimeoutError::Disconnected);
        }
        self.pass(self.at[self.next - 1] - self.at[self.next - 2]);
        Err(RecvTimeoutError::Timeout)
    }
}

/// What the offline mixer renders for `batches` at `rate`, from the first batch's
/// history to the last batch's end.
pub fn offline(batches: &[(Vec<u8>, u64)], rate: u32) -> Result<Rendered, String> {
    let mut mixer = Mixer::new(rate, &sounds());
    let mut first = None;
    for (bytes, _) in batches {
        let batch = decode(bytes).map_err(|e| format!("{e:?}"))?;
        first = first.or(batch.commands.first().map(|c| c.at.0));
        mixer.push(&batch).map_err(|e| e.to_string())?;
    }
    let (first, end) = (first.unwrap_or(0), batches.last().map_or(0, |b| b.1));
    let mut out = Rendered::default();
    mixer
        .render(Tick(first)..Tick(end), 60, &mut out)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// The largest step between two samples of one channel where every sound is a
/// smooth wave, and the tick the player was to render next there: calls that began
/// while the script's noise plays (from its tick 500 for a tenth of a second and
/// its release) are left out, with the step into each.
pub fn smooth(paced: &Paced) -> (f32, u64) {
    let noise = |t: u64| (495..530).contains(&(t % 600));
    let ends = paced
        .marks
        .iter()
        .skip(1)
        .map(|m| m.0)
        .chain([paced.samples.len()]);
    let mut most = (0f32, 0);
    for (&(from, tick), to) in paced.marks.iter().zip(ends) {
        if noise(tick) {
            continue;
        }
        let at = from.saturating_sub(2);
        let (step, _) = jump(&paced.samples[at..to], 2);
        if step > most.0 {
            most = (step, tick);
        }
    }
    most
}

/// The largest step between two samples of one channel.
pub fn jump(samples: &[f32], channels: usize) -> (f32, usize) {
    let mut most = (0f32, 0);
    for c in 0..channels {
        let channel: Vec<f32> = samples.iter().skip(c).step_by(channels).copied().collect();
        for (i, w) in channel.windows(2).enumerate() {
            if (w[1] - w[0]).abs() > most.0 {
                most = ((w[1] - w[0]).abs(), i);
            }
        }
    }
    most
}

pub fn player(counts: &Counts, which: &[Count]) -> Vec<u64> {
    which.iter().map(|c| counts.player(*c)).collect()
}

impl Time for &mut Paced {
    fn now(&mut self) -> Duration {
        (**self).now()
    }
    fn wait(&mut self, events: &Receiver<Event>, wait: Duration) -> Got {
        (**self).wait(events, wait)
    }
}
