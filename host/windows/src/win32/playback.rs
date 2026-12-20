//! A single MTA worker owns playback for one window. Never hold the
//! mailbox lock while calling a decoder or delivering a Contract event.
#[path = "../audio.rs"]
mod audio;
#[path = "video.rs"]
mod video;

use crate::{AudioEvent, AudioFiles, AudioTrack};
pub(crate) use audio::Status;
pub(super) use audio::{button, media_key};
use audio::{Sample, State};
use std::{
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};
use windows::{
    core::{Error, IInspectable, Result, HSTRING},
    Foundation::{TimeSpan, TypedEventHandler},
    Media::{
        Core::MediaSource,
        Playback::{MediaPlaybackSession, MediaPlayer},
    },
    Storage::Streams::IRandomAccessStream,
    Win32::{System::WinRT::*, UI::Shell::SHCreateMemStream},
};

pub(super) struct Playback {
    state: Arc<Mutex<State>>,
    signal: mpsc::SyncSender<()>,
}

impl Playback {
    pub(super) fn start<'scope>(
        scope: &'scope thread::Scope<'scope, '_>,
        files: AudioFiles,
        timed: bool,
        seekable: bool,
        wake: impl Fn() + Send + Sync + 'static,
        publish: impl Fn(Option<bool>) + Send + 'scope,
    ) -> Self {
        let (signal, incoming) = mpsc::sync_channel(1);
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        let wake = Arc::new(wake);
        scope.spawn(move || {
            let runtime = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
            let mut current = None;
            loop {
                // SeekCompleted carries no token. A lost acknowledgment
                // retires this decoder before another seek can start.
                let started = shared.lock().unwrap().seeking();
                if let Some(at) = started {
                    let left = Duration::from_secs(5).saturating_sub(at.elapsed());
                    match incoming.recv_timeout(left) {
                        Ok(()) => (),
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            let mut state = shared.lock().unwrap();
                            let load = state.load;
                            if state.seeking() == started && state.complete(load, AudioEvent::Error)
                            {
                                drop(state);
                                current = None;
                                wake();
                            }
                            continue;
                        }
                    }
                } else if incoming.recv().is_err() {
                    break;
                }
                let (load, track, video) = {
                    let state = shared.lock().unwrap();
                    (state.load, state.track.clone(), state.video)
                };
                if current.as_ref().is_some_and(|p: &Player| p.load != load) {
                    current = None;
                }
                let Some(track) = track else {
                    publish(None);
                    continue;
                };
                let mailbox = shared.clone();
                let notify = wake.clone();
                let finish = Arc::new(move |event| {
                    if mailbox.lock().unwrap().complete(load, event) {
                        notify();
                    }
                });
                let latest =
                    |state: &State| state.load == load && state.track.as_ref() == Some(&track);
                let result = match &mut current {
                    Some(active) => active.update(&shared, track.paused),
                    None if track.paused => Ok(()),
                    None => runtime.clone().and_then(|_| {
                        let file = files.get(&track.source).ok_or_else(Error::empty)?;
                        if video != (file.mime == "video/mp4") {
                            return Err(Error::empty());
                        }
                        let active = Player::open(load, file, finish.clone(), |player| {
                            if timed {
                                listen(player, load, &shared, &wake, seekable)?;
                            }
                            if video {
                                video::attach(
                                    player,
                                    load,
                                    shared.clone(),
                                    wake.clone(),
                                    finish.clone(),
                                )?;
                            }
                            Ok(())
                        })?;
                        if latest(&shared.lock().unwrap()) {
                            active.player.Play()?;
                            current = Some(active);
                        }
                        Ok(())
                    }),
                };
                if result.is_err() {
                    current = None;
                    finish(AudioEvent::Error);
                }
                let mut state = shared.lock().unwrap();
                if latest(&state) {
                    let status = state.session(current.is_some());
                    drop(state);
                    publish(status);
                }
            }
            drop(current);
            if runtime.is_ok() {
                unsafe { RoUninitialize() };
            }
        });
        Self { state, signal }
    }

    pub(super) fn pictures(&self) -> display::Pictures {
        let state = self.state.clone();
        Box::new(move |key| state.lock().unwrap().take_frame(key))
    }

    pub(super) fn seeker(&self) -> impl Fn(&AudioTrack, f64) + 'static + use<> {
        let state = self.state.clone();
        move |track, seconds| state.lock().unwrap().seek(track, seconds)
    }

    pub(super) fn update(
        &self,
        next: Option<&AudioTrack>,
        video: bool,
        minimized: bool,
        idle: bool,
    ) -> Option<AudioEvent> {
        let mut state = self.state.lock().unwrap();
        state.video = video;
        state.minimized = minimized;
        if state.update(next) || state.ready() {
            let _ = self.signal.try_send(());
        }
        state.take_event(idle)
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.state.lock().unwrap().update(None);
    }
}

fn listen(
    player: &MediaPlayer,
    load: u64,
    shared: &Arc<Mutex<State>>,
    wake: &Arc<impl Fn() + Send + Sync + 'static>,
    seekable: bool,
) -> Result<()> {
    let session = player.PlaybackSession()?;
    if seekable {
        let mailbox = shared.clone();
        let notify = wake.clone();
        session.SeekCompleted(
            &TypedEventHandler::<MediaPlaybackSession, IInspectable>::new(move |sender, _| {
                if let Some(t) = sender.as_ref().and_then(|s| s.Position().ok()) {
                    let mut state = mailbox.lock().unwrap();
                    if state.landed(load, t.Duration) && (!state.minimized || state.ready()) {
                        drop(state);
                        notify();
                    }
                }
                Ok(())
            }),
        )?;
    }
    for duration in [true, false] {
        let mailbox = shared.clone();
        let notify = wake.clone();
        let handler =
            TypedEventHandler::<MediaPlaybackSession, IInspectable>::new(move |sender, _| {
                if let Some(session) = sender.as_ref() {
                    let epoch = mailbox.lock().unwrap().epoch();
                    if !duration && epoch.is_none() {
                        return Ok(());
                    }
                    let sample = if duration {
                        session
                            .NaturalDuration()
                            .map(|t| Sample::Duration(t.Duration))
                    } else {
                        session.Position().map(|t| Sample::Position(t.Duration))
                    };
                    let mut state = mailbox.lock().unwrap();
                    if (duration || epoch == state.epoch())
                        && sample.is_ok_and(|s| state.sample(load, s))
                    {
                        drop(state);
                        notify();
                    }
                }
                Ok(())
            });
        if duration {
            session.NaturalDurationChanged(&handler)?;
        } else {
            session.PositionChanged(&handler)?;
        }
    }
    Ok(())
}

struct Player {
    load: u64,
    player: MediaPlayer,
    source: MediaSource,
    paused: bool,
}

impl Player {
    fn update(&mut self, shared: &Mutex<State>, paused: bool) -> Result<()> {
        if self.paused != paused {
            if paused {
                self.player.Pause()?;
            } else {
                self.player.Play()?;
            }
            self.paused = paused;
        }
        let target = shared.lock().unwrap().begin_seek(self.load);
        if let Some(ticks) = target {
            let session = self.player.PlaybackSession()?;
            if !session.CanSeek()? {
                return Err(Error::empty());
            }
            session.SetPosition(TimeSpan { Duration: ticks })?;
        }
        Ok(())
    }

    fn open(
        load: u64,
        file: &crate::AudioFile,
        finish: Arc<dyn Fn(AudioEvent) + Send + Sync>,
        configure: impl FnOnce(&MediaPlayer) -> Result<()>,
    ) -> Result<Self> {
        let bytes = unsafe { SHCreateMemStream(Some(&file.bytes)) }.ok_or_else(Error::empty)?;
        let stream: IRandomAccessStream =
            unsafe { CreateRandomAccessStreamOverStream(&bytes, BSOS_DEFAULT)? };
        let source = MediaSource::CreateFromStream(&stream, &HSTRING::from(file.mime))?;
        let active = Self {
            load,
            player: MediaPlayer::new()?,
            source,
            paused: false,
        };
        let player = &active.player;
        player.SetAutoPlay(false)?;
        player.CommandManager()?.SetIsEnabled(false)?;
        configure(player)?;
        let ended = finish.clone();
        player.MediaEnded(&TypedEventHandler::new(move |_, _| {
            ended(AudioEvent::Ended);
            Ok(())
        }))?;
        player.MediaFailed(&TypedEventHandler::new(move |_, _| {
            finish(AudioEvent::Error);
            Ok(())
        }))?;
        player.SetSource(&active.source)?;
        Ok(active)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.player.Close();
        let _ = self.source.Close();
    }
}
