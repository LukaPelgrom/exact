//! Where sound goes, behind a small interface as the window's `Display` and `Time`
//! are: the system's default output ([`crate::System`]), or a recording that a test
//! or a held run asks for frames as a device's thread would ([`Recorder`]).
//!
//! Each open is numbered by the world's side (its generation, from one). What an
//! output tells, that an open completed or that its stream went away, carries the
//! number of the open it is about, so the world's side drops what an earlier open
//! tells; and it wakes the world's loop, at rest too.
use crate::Callback;
use exact_game_audio_player::Player;
use exact_game_core::Tick;
use exact_game_native::Wake;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

/// An output's format: the device's sample rate and channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    pub channels: u16,
}

/// What makes an output's callback for the format the output has; it refuses, with
/// the fix, what it cannot play.
pub type Make = Box<dyn FnOnce(Format) -> Result<Callback, String> + Send>;

/// What an output tells the world's side about an open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The open completed: the output's format, or why there is none, with the fix.
    Opened(Result<Format, String>),
    /// The output went away, or the default output changed: open it again.
    Lost,
}

/// An output device.
pub trait Output {
    /// Opens the default output as the open `generation`, which asks the callback
    /// `make` makes for frames on a thread of its own. It does not wait for the
    /// output; an open before it that has not completed is cancelled.
    fn open(&mut self, generation: u64, make: Make);
    /// The next thing the output tells, with the generation of the open it is about.
    fn told(&mut self) -> Option<(u64, Told)>;
    /// Stops the stream (true), or starts it again (false), keeping its callback.
    /// An output that cannot stop closes the stream and tells it lost.
    fn pause(&mut self, on: bool);
    /// Stops the output and drops its callback, and cancels an open in progress.
    fn close(&mut self);
    /// What the output wakes when it tells something.
    fn wake_by(&mut self, wake: Wake);
}

/// A recording from a save at tick 30 repeats tick 29 before new play begins.
/// A recording from tick zero has no repeat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewPlay {
    /// The first new tick, which matches the save unless the output opened late.
    pub tick: Tick,
    /// Frames to skip at the start of a recording. A paused world can have
    /// fewer frames in [`Tape::kept`] until it resumes.
    pub frames: u64,
}

/// What a recording holds: the format an open finds (none: no output), the
/// callback, whether it is paused, the frames asked of it.
#[derive(Default)]
pub struct Tape {
    pub format: Option<Format>,
    pub callback: Option<Callback>,
    pub paused: bool,
    pub asked: u64,
    /// Whether the output can stop: one that cannot closes its stream instead.
    pub pausable: bool,
    /// Whether an open waits for [`Recorder::complete`], as a device's thread's does.
    pub deferred: bool,
    /// Keep what each call's player rendered, of each call's frames.
    pub keep: bool,
    pub kept: Vec<f32>,
    /// Where new play begins once the held player accepts its first batch.
    /// A load or rewind during the recording leaves this mark in place.
    pub new_play: Option<NewPlay>,
    /// An output that opens during suspension can queue a batch before the
    /// player can accept or refuse it.
    pub(crate) pending: Option<NewPlay>,
    /// A callback whose output closed: it is still asked for frames until the
    /// next open completes, as a stream runs until its thread stops it.
    closing: Option<Callback>,
    opening: VecDeque<(u64, Format, Make)>,
    told: VecDeque<(u64, Told)>,
    generation: u64,
    wake: Option<Wake>,
    buffer: Vec<f32>,
}

/// An output that records. Whoever holds a clone asks it for frames; clones share
/// the recording.
#[derive(Clone)]
pub struct Recorder(Arc<Mutex<Tape>>);

impl Recorder {
    /// A recording of an output of `format`, or of no output at all.
    pub fn new(format: Option<Format>) -> Recorder {
        let pausable = true;
        let tape = Tape {
            format,
            pausable,
            ..Tape::default()
        };
        Recorder(Arc::new(Mutex::new(tape)))
    }

    pub fn tape(&self) -> MutexGuard<'_, Tape> {
        self.0.lock().expect("a recording no callback panicked in")
    }

    /// The output goes away; the next open finds `format`.
    pub fn lose(&self, format: Option<Format>) {
        let mut tape = self.tape();
        tape.format = format;
        let generation = tape.generation;
        tape.tell(generation, Told::Lost);
    }

    /// Completes the opens waiting, in order, as a device's thread does: a
    /// callback that closed before them stops. Each tells what it came to; the
    /// callback of an open since cancelled is dropped, and the last open's starts.
    pub fn complete(&self) {
        let mut tape = self.tape();
        while let Some((generation, format, make)) = tape.opening.pop_front() {
            tape.closing = None;
            let opened = make(format).map(|callback| {
                if generation == tape.generation {
                    tape.pending = None;
                    tape.callback = Some(callback);
                }
                format
            });
            tape.tell(generation, Told::Opened(opened));
        }
    }

    /// Asks for `frames` frames, as a device's thread does, and hands `each` what
    /// the callback wrote, interleaved; false, asking nothing, while closed or
    /// paused. Once warm it allocates nothing, unless it keeps what it renders.
    pub fn call(&self, frames: usize, each: &mut dyn FnMut(&[f32])) -> bool {
        let mut tape = self.tape();
        let Tape {
            format: Some(format),
            callback,
            closing,
            paused: false,
            asked,
            keep,
            kept,
            pending,
            new_play,
            buffer,
            ..
        } = &mut *tape
        else {
            return false;
        };
        let Some(callback) = callback.as_mut().or(closing.as_mut()) else {
            return false;
        };
        let channels = usize::from(format.channels);
        buffer.resize(frames * channels, 0.0);
        let rendered = |c: &Callback| c.player().counter(crate::Count::Frames) as usize;
        let before = rendered(callback);
        callback.fill(buffer);
        if pending.is_some() && callback.taken != 0 {
            if new_play.is_none() && callback.player().refused.is_none() {
                *new_play = *pending;
            }
            *pending = None;
        }
        *asked += frames as u64;
        if *keep {
            // The held clock renders the ticks that arrived, then hands out silence
            // it did not render: those frames are the call's last.
            let n = (rendered(callback) - before).min(frames);
            kept.extend_from_slice(&buffer[..n * channels]);
        }
        each(buffer);
        true
    }

    /// The player the callback runs, read.
    pub fn player<T>(&self, read: impl FnOnce(&Player) -> T) -> Option<T> {
        self.tape().callback.as_ref().map(|c| read(c.player()))
    }
}

impl Tape {
    fn tell(&mut self, generation: u64, told: Told) {
        self.told.push_back((generation, told));
        if let Some(wake) = &self.wake {
            wake.wake();
        }
    }
}

impl Output for Recorder {
    fn open(&mut self, generation: u64, make: Make) {
        let mut tape = self.tape();
        tape.generation = generation;
        let Some(format) = tape.format else {
            return tape.tell(generation, Told::Opened(Err(crate::none())));
        };
        tape.opening.push_back((generation, format, make));
        let deferred = tape.deferred;
        drop(tape);
        if !deferred {
            self.complete();
        }
    }

    fn told(&mut self) -> Option<(u64, Told)> {
        self.tape().told.pop_front()
    }

    fn pause(&mut self, on: bool) {
        let mut tape = self.tape();
        if tape.pausable || !on {
            return tape.paused = on && tape.pausable;
        }
        if let Some(callback) = tape.callback.take() {
            tape.closing = Some(callback);
            let generation = tape.generation;
            tape.tell(generation, Told::Lost);
        }
    }

    /// Closes the stream; an open waiting still completes, as one a device's
    /// thread has begun does, and tells it.
    fn close(&mut self) {
        let mut tape = self.tape();
        if let Some(callback) = tape.callback.take() {
            tape.closing = Some(callback);
        }
    }

    fn wake_by(&mut self, wake: Wake) {
        self.tape().wake = Some(wake);
    }
}
