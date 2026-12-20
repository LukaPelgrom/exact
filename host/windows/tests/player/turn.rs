#[path = "../../src/audio.rs"]
mod audio;

use audio::{Sample, State};
use display::{AudioEvent, AudioTrack};

#[test]
fn seeded_pause_press_finishes_before_the_clock_repaints() {
    use super::*;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Part.wav");
    std::fs::write(&path, [0; 8]).unwrap();
    let queue = Playlist::open(&[path]).unwrap();
    let mut app = Display::with_calls(plan().unwrap(), queue, (640, 480), 96, || {}).unwrap();
    let show = |frame, _| Ok(frame);
    app.dispatch(Input::Expose, show).unwrap();
    app.dispatch(Input::Stroke(" ", Held::default(), false), show)
        .unwrap();
    let track = app.host.companion().audio.values().next().unwrap().clone();
    let mut state = State::default();
    state.update(Some(&track));
    let toggle = app.host.find("toggle").unwrap();
    let rect = app
        .host
        .presented()
        .unwrap()
        .controls
        .iter()
        .find(|c| c.node == toggle)
        .unwrap()
        .rect;
    let (x, y) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
    let targets = app.targets();
    let down = targets.capture(Input::Down(x, y));
    let up = targets.capture(Input::Up(x, y));
    app.deliver(down, show).unwrap();
    assert!(state.sample(state.load, Sample::Position(10_000_000)));
    assert!(state.take_event(!app.host.pointer_pressed()).is_none());
    app.deliver(up, show).unwrap();
    let event = state.take_event(!app.host.pointer_pressed()).unwrap();
    app.host.audio_event(&track, event).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert_eq!(app.host.text("status").as_deref(), Some("Paused"));
    assert_eq!(app.host.text("time").as_deref(), Some("0:01 / –:––"));
}

#[test]
fn seeded_clock_keeps_one_wake_and_closes_on_the_first_completion() {
    use Sample::{Duration, Position};
    let mut state = State::default();
    let mut track = AudioTrack {
        node: 4,
        generation: 1,
        source: "clip".into(),
        paused: false,
    };
    state.update(Some(&track));
    let load = state.load;
    assert!(!state.sample(load, Duration(0)));
    assert!(!state.sample(load, Position(-1)));
    assert!(state.sample(load, Position(10_000_000)));
    assert!(!state.sample(load, Position(29_999_999)));
    assert!(!state.sample(load, Duration(31_000_000)));
    assert!(!state.sample(load, Duration(45_000_000)));
    assert!(state.take_event(false).is_none());
    assert!(matches!(
        state.take_event(true),
        Some(AudioEvent::DurationChange(4.5))
    ));
    assert!(matches!(
        state.take_event(true),
        Some(AudioEvent::TimeUpdate(2.0))
    ));
    assert!(!state.sample(load, Position(20_100_000)));
    assert!(!state.sample(load, Position(10_000_000)));
    state.minimized = true;
    assert!(!state.sample(load, Position(30_000_000)));
    assert!(state.take_event(true).is_none());
    state.minimized = false;
    assert!(matches!(
        state.take_event(true),
        Some(AudioEvent::TimeUpdate(3.0))
    ));
    assert!(state.sample(load, Position(40_000_000)));
    assert!(state.complete(load, AudioEvent::Ended));
    assert!(!state.sample(load, Duration(50_000_000)));
    assert!(matches!(state.take_event(false), Some(AudioEvent::Ended)));
    assert!(state.take_event(true).is_none());
    track.paused = true;
    state.update(Some(&track));
    track.paused = false;
    state.update(Some(&track));
    assert!(!state.sample(load, Position(40_000_000)));
    assert!(state.take_event(true).is_none());
    assert!(state.sample(state.load, Position(10_000_000)));
}

#[test]
fn seeded_seeks_rebase_the_clock_only_after_landing_on_the_current_load() {
    use Sample::*;
    let mut track = AudioTrack {
        node: 2,
        generation: 1,
        source: "clip".into(),
        paused: true,
    };
    let mut state = State::default();
    state.update(Some(&track));
    state.video = true;
    let load = state.load;
    let second = 10_000_000;
    state.seek(&track, 30.);
    assert!(!state.ready());
    state.sample(load, Duration(60 * second));
    state.sample(load, Position(42 * second));
    assert!(matches!(
        state.take_event(true),
        Some(AudioEvent::DurationChange(60.))
    ));
    assert!(matches!(
        state.take_event(true),
        Some(AudioEvent::TimeUpdate(42.))
    ));
    let before = state.epoch();
    state.seek(&track, f64::NAN);
    state.seek(&track, 30.);
    state.seek(&track, 30.);
    state.seek(&track, 20.);
    assert_eq!(state.begin_seek(load), Some(30 * second));
    assert_eq!(state.begin_seek(load), None);
    assert!(!state.sample(load, Position(43 * second)));
    assert!(!state.wants_frame(load));
    assert!(state.landed(load, 30 * second));
    assert_ne!(state.epoch(), before);
    assert!(!state.landed(load, 50 * second));
    assert!(state.wants_frame(load));
    assert_eq!(state.begin_seek(load), Some(30 * second));
    state.minimized = true;
    assert!(state.landed(load, 30 * second));
    assert_eq!(state.begin_seek(load), Some(20 * second));
    assert!(state.landed(load, 19 * second));
    assert!(state.take_event(true).is_none());
    state.minimized = false;
    assert!(matches!(
        state.take_event(true),
        Some(AudioEvent::TimeUpdate(19.))
    ));
    assert!(state.track.as_ref().unwrap().paused);
    state.seek(&track, 70.);
    assert_eq!(state.begin_seek(load), Some(60 * second));
    state.seek(&track, -1.);
    track.generation += 1;
    state.update(Some(&track));
    assert!(!state.landed(load, 58 * second));
    assert!(!state.ready());
    assert!(state.take_event(true).is_none());
}

#[test]
fn seeded_transport_only_publishes_the_latest_active_load() {
    assert!(<super::Playlist as exact_windows::Sources>::SYSTEM_PLAYBACK);
    assert!(!<() as exact_windows::Sources>::SYSTEM_PLAYBACK);
    let mut status = audio::Status::default();
    assert!(!status.publish(None));
    assert!(status.publish(Some(false)));
    assert!(!status.publish(Some(true)));
    assert_eq!(status.take(), Some(Some(true)));
    assert_eq!(status.take(), None);
    assert!(!status.publish(Some(true)));
    assert!(status.publish(Some(false)));
    assert_eq!(status.take(), Some(Some(false)));
    assert!(status.publish(None));
    assert_eq!(status.take(), Some(None));
    assert!(!status.publish(None));
}

#[cfg(windows)]
#[test]
fn seeded_panel_only_accepts_absolute_play_and_pause() {
    use windows::Media::SystemMediaTransportControlsButton as Button;
    assert_eq!(audio::button(Button::Play), Some("MediaPlay"));
    assert_eq!(audio::button(Button::Pause), Some("MediaPause"));
    for b in [Button::Next, Button::Previous, Button::Stop, Button::Rewind] {
        assert_eq!(audio::button(b), None);
    }
}

#[test]
fn seeded_same_track_replay_retires_the_first_load() {
    let mut state = State::default();
    let first = AudioTrack {
        node: 6,
        generation: 1,
        source: "a".into(),
        paused: false,
    };
    let other = AudioTrack {
        source: "b".into(),
        ..first.clone()
    };
    let pause = AudioTrack {
        paused: true,
        ..first.clone()
    };
    assert!(state.update(Some(&pause)));
    assert_eq!(state.session(false), None);
    assert!(state.update(Some(&first)));
    assert_eq!(state.session(true), Some(false));
    let old = state.load;
    let pixel = || display::Picture {
        width: 1,
        height: 1,
        pixels: vec![0xffffffff],
    };
    assert!(!state.frame(old, pixel()));
    state.video = true;
    state.minimized = true;
    assert!(!state.frame(old, pixel()));
    state.minimized = false;
    assert!(state.frame(old, pixel()));
    assert!(!state.wants_frame(old));
    assert!(state.take_frame("b").is_none());
    assert!(state.take_frame("a").is_some());
    assert!(state.frame(old, pixel()));
    assert!(!state.update(Some(&first)));
    assert!(state.update(Some(&pause)));
    assert_eq!(state.load, old);
    state.update(Some(&other));
    let queued = AudioTrack {
        paused: true,
        ..other.clone()
    };
    state.update(Some(&queued));
    // Pause can reach the worker before it opens the next decoder.
    assert_eq!(state.session(false), Some(true));
    state.update(Some(&first));
    assert!(!state.complete(old, AudioEvent::Ended));
    assert!(!state.frame(old, pixel()));
    assert!(state.take_frame("a").is_none());
    let new = state.load;
    assert!(state.complete(new, AudioEvent::Error));
    assert!(!state.frame(new, pixel()));
    assert!(!state.complete(new, AudioEvent::Ended));
    assert!(matches!(state.take_event(false), Some(AudioEvent::Error)));
    state.update(Some(&pause));
    assert_eq!(state.session(false), None);
    state.update(Some(&first));
    assert!(!state.complete(new, AudioEvent::Error));
    let active = state.load;
    state.update(None);
    assert!(!state.complete(active, AudioEvent::Ended));
}

#[cfg(windows)]
#[test]
fn seeded_media_commands_ignore_device_flags_and_leave_other_commands_to_windows() {
    for (id, name) in [
        (11, "MediaTrackNext"),
        (12, "MediaTrackPrevious"),
        (14, "MediaPlayPause"),
        (46, "MediaPlay"),
        (47, "MediaPause"),
    ] {
        for device in [0, 0x1000, 0x8000] {
            assert_eq!(
                audio::media_key((((device | id) << 16) | 8) as i32 as isize),
                Some(name)
            );
        }
    }
    for id in [1, 10, 13, 15, 45, 48] {
        assert_eq!(audio::media_key(id << 16), None);
    }
}
