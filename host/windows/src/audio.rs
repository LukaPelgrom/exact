//! Only the latest track and the first completion of its current load matter.
use display::{AudioEvent, AudioTrack};
use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
    time::Instant,
};

#[cfg(windows)]
pub fn button(
    value: windows::Media::SystemMediaTransportControlsButton,
    tracks: bool,
) -> Option<&'static str> {
    use windows::Media::SystemMediaTransportControlsButton as Button;
    match value {
        Button::Play => Some("MediaPlay"),
        Button::Pause => Some("MediaPause"),
        Button::Next if tracks => Some("MediaTrackNext"),
        Button::Previous if tracks => Some("MediaTrackPrevious"),
        _ => None,
    }
}

/// The engine checks the input queue and claims the next media update together.
/// A provider must finish its nonblocking send under the same lock.
#[derive(Default)]
pub struct Admission {
    changing: std::sync::Mutex<bool>,
}

impl Admission {
    pub fn submit(
        &self,
        captured: u64,
        version: &std::sync::atomic::AtomicU64,
        send: impl FnOnce() -> bool,
    ) -> bool {
        let changing = self.changing.lock().unwrap();
        !*changing && captured == version.load(std::sync::atomic::Ordering::Acquire) && send()
    }

    /// Called after each successful display turn, including an unchanged frame.
    /// Refuse new commands while draining earlier input for a due update and
    /// through the local tick which presents that update.
    pub fn next(&self, state: &mut State, idle: impl FnOnce() -> bool) -> Option<AudioEvent> {
        let mut changing = self.changing.lock().unwrap();
        *changing = state.due();
        state.take_event(idle())
    }
}

/// Share the latest worker result. A missing player retires the panel.
#[derive(Default)]
pub struct Status {
    paused: Option<bool>,
    posted: bool,
    tracks: bool,
    minimized: bool,
    navigation: Option<Arc<()>>,
}

impl Status {
    pub fn new(enabled: bool, count: usize) -> Self {
        Self {
            tracks: enabled && count > 1,
            ..Self::default()
        }
    }

    pub fn minimize(&mut self, minimized: bool) -> bool {
        if !self.tracks || self.minimized == minimized {
            return false;
        }
        self.minimized = minimized;
        self.paused.is_some() && self.changed()
    }

    pub fn navigation(&self) -> Weak<()> {
        self.navigation
            .as_ref()
            .map(Arc::downgrade)
            .unwrap_or_default()
    }

    pub fn publish(&mut self, paused: Option<bool>) -> bool {
        if self.paused == paused {
            return false;
        }
        self.paused = paused;
        self.changed()
    }

    fn changed(&mut self) -> bool {
        // Retire outstanding skips even if a new session starts before
        // the window consumes the coalesced update.
        if self.minimized && self.paused.is_some() {
            self.navigation.get_or_insert_with(Default::default);
        } else {
            self.navigation = None;
        }
        !std::mem::replace(&mut self.posted, true)
    }

    pub fn take(&mut self) -> Option<Option<bool>> {
        std::mem::take(&mut self.posted).then_some(self.paused)
    }

    pub fn failed(&mut self) {
        self.navigation = None;
        // A decoder update posted during the native call gets a fresh route.
        if self.posted {
            self.changed();
        }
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
    landed: bool,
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
    validated: bool,
    volume: Option<f64>,
    rate: Option<f64>,
    settled: bool,
    pub minimized: bool,
    picture: Option<display::Picture>,
    readers: Option<Arc<()>>,
    finished: bool,
    live: bool,
}

impl State {
    pub fn update_playback(&mut self, next: Option<&AudioTrack>, volume: Option<f64>) -> bool {
        let changed = self.volume != volume;
        self.volume = volume;
        self.update(next) || changed
    }

    pub fn playback(&self, load: u64) -> Option<(bool, Option<f64>, bool)> {
        let track = self.track.as_ref()?;
        (load == self.load && !self.finished).then_some((track.paused, self.volume, self.validated))
    }

    pub fn request_rate(&mut self, next: Option<f64>) -> bool {
        if self.rate == next {
            return false;
        }
        self.rate = next;
        self.settled = false;
        if !self.finished {
            self.event = None;
        }
        true
    }

    pub fn pending_rate(&self, load: u64) -> Option<f64> {
        if self.settled || self.playback(load).is_none() {
            return None;
        }
        self.rate
    }

    pub fn rate_result(&mut self, load: u64, rate: f64, accepted: bool) -> bool {
        if self.pending_rate(load) != Some(rate) {
            return false;
        }
        self.settled = true;
        self.event = Some(if accepted {
            AudioEvent::RateChanged
        } else {
            AudioEvent::RateRefused
        });
        !self.minimized
    }

    pub fn validated(&mut self, load: u64) -> bool {
        (self.video || self.rate.is_some())
            && self.playback(load).is_some()
            && !std::mem::replace(&mut self.validated, true)
    }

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
            self.readers = None;
            self.load += 1;
            self.validated = false;
            self.settled = false;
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

    pub fn reader(&mut self, load: u64) -> Weak<()> {
        if self.load != load || self.finished || self.track.is_none() {
            return Weak::new();
        }
        Arc::downgrade(self.readers.get_or_insert_with(Default::default))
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
        self.seeks.landed = true;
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

    fn due(&self) -> bool {
        if self.finished || self.minimized {
            return self.finished && self.event.is_some();
        }
        self.event.is_some()
            || self.sent.duration != self.latest.duration
            || self.seeks.started.is_none()
                && self.seeks.targets.is_empty()
                && (self.seeks.landed || self.sent.position != self.latest.position)
    }

    pub fn take_event(&mut self, idle: bool) -> Option<AudioEvent> {
        if self.finished {
            return self.event.take();
        }
        if !idle || !self.due() {
            return None;
        }
        if self.event.is_some() {
            return self.event.take();
        }
        if self.sent.duration != self.latest.duration {
            self.sent.duration = self.latest.duration;
            return Some(AudioEvent::DurationChange(
                self.sent.duration as f64 / SECOND as f64,
            ));
        }
        // A paused seek can finish on the same second without another position sample.
        self.seeks.landed = false;
        self.sent.position = self.latest.position;
        Some(AudioEvent::TimeUpdate(self.sent.position as f64))
    }

    pub fn complete(&mut self, load: u64, event: AudioEvent) -> bool {
        if self.load != load || self.finished || self.track.is_none() {
            return false;
        }
        self.readers = None;
        self.finished = true;
        self.seeks = Seeks::default();
        self.event = Some(event);
        true
    }
}
