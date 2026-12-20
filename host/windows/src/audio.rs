//! Only the latest track and the first completion of its current load matter.
use display::{AudioEvent, AudioTrack};
use std::{collections::VecDeque, time::Instant};

#[cfg(windows)]
pub fn button(value: windows::Media::SystemMediaTransportControlsButton) -> Option<&'static str> {
    use windows::Media::SystemMediaTransportControlsButton as Button;
    match value {
        Button::Play => Some("MediaPlay"),
        Button::Pause => Some("MediaPause"),
        _ => None,
    }
}

/// Share the latest worker result. A missing player retires the panel.
#[derive(Default)]
pub struct Status {
    paused: Option<bool>,
    posted: bool,
}

impl Status {
    pub fn publish(&mut self, paused: Option<bool>) -> bool {
        if self.paused == paused {
            return false;
        }
        self.paused = paused;
        !std::mem::replace(&mut self.posted, true)
    }

    pub fn take(&mut self) -> Option<Option<bool>> {
        std::mem::take(&mut self.posted).then_some(self.paused)
    }
}

#[cfg(windows)]
pub fn media_key(param: isize) -> Option<&'static str> {
    use windows_sys::Win32::{
        System::SystemServices::*, UI::WindowsAndMessaging::FAPPCOMMAND_MASK,
    };
    let command = (param as u32 >> 16) & !FAPPCOMMAND_MASK;
    Some(match command {
        APPCOMMAND_MEDIA_PLAY => "MediaPlay",
        APPCOMMAND_MEDIA_PAUSE => "MediaPause",
        APPCOMMAND_MEDIA_PLAY_PAUSE => "MediaPlayPause",
        APPCOMMAND_MEDIA_NEXTTRACK => "MediaTrackNext",
        APPCOMMAND_MEDIA_PREVIOUSTRACK => "MediaTrackPrevious",
        _ => return None,
    })
}

#[derive(Default, PartialEq)]
struct Clock {
    position: i64,
    duration: i64,
}

pub enum Sample {
    Position(i64),
    Duration(i64),
}

const SECOND: i64 = 10_000_000;

#[derive(Default)]
struct Seeks {
    targets: VecDeque<i64>,
    started: Option<Instant>,
    epoch: u64,
}

#[derive(Default)]
pub struct State {
    pub track: Option<AudioTrack>,
    pub load: u64,
    event: Option<AudioEvent>,
    latest: Clock,
    sent: Clock,
    seeks: Seeks,
    pub video: bool,
    pub minimized: bool,
    picture: Option<display::Picture>,
    finished: bool,
    live: bool,
}

impl State {
    pub fn update(&mut self, next: Option<&AudioTrack>) -> bool {
        if self.track.as_ref() == next {
            return false;
        }
        let same = self.track.as_ref().zip(next).is_some_and(|(a, b)| {
            a.node == b.node && a.generation == b.generation && a.source == b.source
        });
        if next.is_none() || (same && self.finished) {
            self.live = false;
        }
        if !same || self.finished {
            self.load += 1;
            self.finished = false;
            self.event = None;
            self.latest = Clock::default();
            self.sent = Clock::default();
            self.seeks = Seeks::default();
            self.picture = None;
        }
        self.track = next.cloned();
        true
    }

    pub fn wants_frame(&self, load: u64) -> bool {
        self.video
            && self.load == load
            && !self.finished
            && !self.minimized
            && self.track.is_some()
            && self.picture.is_none()
            && self.seeks.started.is_none()
    }

    pub fn frame(&mut self, load: u64, picture: display::Picture) -> bool {
        if !self.wants_frame(load) {
            return false;
        }
        self.picture = Some(picture);
        true
    }

    pub fn take_frame(&mut self, key: &str) -> Option<display::Picture> {
        if self.track.as_ref()?.source != key {
            return None;
        }
        self.picture.take()
    }

    /// A pause between tracks keeps the window session without a decoder.
    pub fn session(&mut self, active: bool) -> Option<bool> {
        let track = self.track.as_ref()?;
        self.live = active || (self.live && track.paused && !self.finished);
        self.live.then_some(track.paused)
    }

    pub fn seek(&mut self, track: &AudioTrack, seconds: f64) {
        if self.track.as_ref() != Some(track)
            || self.finished
            || !seconds.is_finite()
            || self.latest.duration == 0
        {
            return;
        }
        if self.seeks.targets.len() == 16 {
            self.complete(self.load, AudioEvent::Error);
            return;
        }
        let ticks = (seconds * SECOND as f64) as i64;
        self.seeks
            .targets
            .push_back(ticks.clamp(0, self.latest.duration));
    }

    pub fn ready(&self) -> bool {
        self.seeks.started.is_none() && !self.seeks.targets.is_empty()
    }

    pub fn seeking(&self) -> Option<Instant> {
        self.seeks.started
    }

    pub fn begin_seek(&mut self, load: u64) -> Option<i64> {
        if self.load != load || self.finished || !self.ready() {
            return None;
        }
        self.seeks.started = Some(Instant::now());
        self.seeks.epoch += 1;
        self.picture = None;
        self.latest.position = self.sent.position;
        self.seeks.targets.pop_front()
    }

    /// Position reads and frame copies can straddle a seek. Never hold the
    /// mailbox across either native call.
    pub fn epoch(&self) -> Option<u64> {
        self.seeks.started.is_none().then_some(self.seeks.epoch)
    }

    pub fn landed(&mut self, load: u64, ticks: i64) -> bool {
        if self.load != load || self.finished || self.seeks.started.take().is_none() {
            return false;
        }
        self.latest.position = ticks.max(0) / SECOND;
        true
    }

    /// Coalesce WinRT ticks before waking the window. Position increases
    /// monotonically between seeks.
    pub fn sample(&mut self, load: u64, sample: Sample) -> bool {
        if self.load != load || self.finished || self.track.is_none() {
            return false;
        }
        let idle = self.latest == self.sent;
        match sample {
            Sample::Position(t) if self.epoch().is_some() => {
                self.latest.position = self.latest.position.max(t / SECOND)
            }
            Sample::Duration(t) if t > 0 => self.latest.duration = t,
            _ => (),
        }
        idle && !self.minimized && self.latest != self.sent
    }

    pub fn take_event(&mut self, idle: bool) -> Option<AudioEvent> {
        if self.finished {
            return self.event.take();
        }
        if self.minimized || !idle {
            return None;
        }
        if self.sent.duration != self.latest.duration {
            self.sent.duration = self.latest.duration;
            return Some(AudioEvent::DurationChange(
                self.sent.duration as f64 / SECOND as f64,
            ));
        }
        if self.sent.position != self.latest.position {
            self.sent.position = self.latest.position;
            return Some(AudioEvent::TimeUpdate(self.sent.position as f64));
        }
        None
    }

    pub fn complete(&mut self, load: u64, event: AudioEvent) -> bool {
        if self.load != load || self.finished || self.track.is_none() {
            return false;
        }
        self.finished = true;
        self.seeks = Seeks::default();
        self.event = Some(event);
        true
    }
}
