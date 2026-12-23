#[path = "../../src/audio.rs"]
mod audio;

use audio::{Sample, State};
use display::{AudioEvent, AudioTrack};

#[test]
fn seeded_opening_a_video_reconciles_the_latest_level_only_for_that_load() {
    let mut state = State::default();
    state.video = true;
    let mut track = AudioTrack {
        node: 4,
        generation: 1,
        source: "clip".into(),
        paused: false,
    };
    assert!(state.update_playback(Some(&track), Some(0.7)));
    let load = state.load;
    assert_eq!(state.playback(load), Some((false, Some(0.7), false)));
    assert!(state.update_playback(Some(&track), Some(0.)));
    assert!(!state.update_playback(Some(&track), Some(0.)));
    assert!(state.validated(load));
    assert_eq!(state.playback(load), Some((false, Some(0.), true)));
    track.paused = true;
    assert!(state.update_playback(Some(&track), Some(0.3)));
    assert_eq!(state.playback(load), Some((true, Some(0.3), true)));
    track.generation += 1;
    assert!(state.update_playback(Some(&track), Some(0.3)));
    assert!(!state.validated(load));
    assert_eq!(state.playback(load), None);
    assert_eq!(state.playback(state.load), Some((true, Some(0.3), false)));
    assert!(state.complete(state.load, AudioEvent::Error));
    assert!(!state.validated(state.load));
    assert_eq!(state.playback(state.load), None);
}

#[test]
fn seeded_speed_refusal_only_reaches_the_current_request_and_does_not_seek() {
    let mut state = State::default();
    let mut track = AudioTrack {
        node: 7,
        generation: 1,
        source: "Talk".into(),
        paused: false,
    };
    state.update(Some(&track));
    let load = state.load;
    assert!(state.request_rate(Some(1.25)));
    assert!(state.validated(load));
    state.sample(load, Sample::Duration(400_000_000));
    assert!(matches!(
        state.take_event(true),
        Some(AudioEvent::DurationChange(40.))
    ));
    state.seek(&track, 19.);
    assert_eq!(state.begin_seek(load), Some(190_000_000));
    assert!(state.request_rate(Some(1.5)));
    assert!(!state.rate_result(load, 1.25, false));
    assert!(state.take_event(true).is_none());
    assert!(state.rate_result(load, 1.5, false));
    assert!(state.take_event(false).is_none());
    assert!(matches!(
        state.take_event(true),
        Some(AudioEvent::RateRefused)
    ));
    assert!(state.playback(load).is_some());
    assert!(!state.request_rate(Some(1.5)));
    assert!(state.landed(load, 190_000_000));
    assert!(matches!(
        state.take_event(true),
        Some(AudioEvent::TimeUpdate(19.))
    ));
    assert!(!state.ready());
    assert!(state.take_event(true).is_none());
    assert!(state.request_rate(Some(1.)));
    assert!(state.rate_result(load, 1., true));
    track.generation += 1;
    state.update(Some(&track));
    assert!(!state.rate_result(load, 1., false));
    assert!(state.take_event(true).is_none());
    assert!(state.validated(state.load));
    assert!(state.rate_result(state.load, 1., true));
    assert!(matches!(
        state.take_event(true),
        Some(AudioEvent::RateChanged)
    ));
}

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
fn seeded_pause_and_clock_cannot_both_claim_the_displayed_version() {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Part.wav");
    std::fs::write(&path, [0; 8]).unwrap();
    let queue = Playlist::open(&[path]).unwrap();
    let mut app = Display::with_calls(plan().unwrap(), queue, (640, 480), 96, || {}).unwrap();
    let show = |frame, _| Ok(frame);
    let watch = app.targets().watch_buttons();
    app.dispatch(Input::Expose, show).unwrap();
    app.dispatch(Input::Stroke(" ", Held::default(), false), show)
        .unwrap();
    let id = watch
        .current()
        .iter()
        .find(|b| b.name == "Pause")
        .unwrap()
        .id;
    let track = app.host.companion().audio.values().next().unwrap().clone();
    let mut state = State::default();
    state.update(Some(&track));
    let gate = audio::Admission::default();
    let version = AtomicU64::new(27);
    let (tx, rx) = std::sync::mpsc::sync_channel(2);
    let queue = |at, command| gate.submit(at, &version, || tx.try_send(command).is_ok());

    // A completed enqueue wins even if the engine previously saw an empty queue.
    assert!(state.sample(state.load, Sample::Position(10_000_000)));
    assert!(queue(27, watch.focus(id).unwrap()));
    assert!(queue(27, watch.invoke(id).unwrap()));
    for _ in 0..2 {
        let mut pending = None;
        assert!(gate
            .next(&mut state, || {
                pending = rx.try_recv().ok();
                pending.is_none()
            })
            .is_none());
        assert!(!queue(27, watch.invoke(id).unwrap()));
        app.deliver(pending.unwrap(), show).unwrap();
    }
    assert_eq!(app.host.text("status").as_deref(), Some("Paused"));
    let event = gate.next(&mut state, || true).unwrap();
    app.host.audio_event(&track, event).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert_eq!(app.host.text("time").as_deref(), Some("0:01 / –:––"));
    version.store(28, Ordering::Release);
    assert!(gate.next(&mut state, || true).is_none());
    assert!(queue(28, watch.invoke(id).unwrap()));
    app.deliver(rx.try_recv().unwrap(), show).unwrap();

    // A clock turn wins. Neither focus nor Invoke may claim the old picture.
    assert!(state.sample(state.load, Sample::Position(20_000_000)));
    let late = watch.invoke(id).unwrap();
    let event = gate.next(&mut state, || true).unwrap();
    assert!(!queue(28, watch.focus(id).unwrap()));
    app.host.audio_event(&track, event).unwrap();
    assert!(!queue(28, watch.invoke(id).unwrap()));
    assert!(rx.try_recv().is_err());
    app.dispatch(Input::Tick, show).unwrap();
    version.store(29, Ordering::Release);
    assert!(gate.next(&mut state, || true).is_none());
    assert!(!queue(28, late));
    assert!(queue(29, watch.invoke(id).unwrap()));
    app.deliver(rx.try_recv().unwrap(), show).unwrap();
    assert_eq!(app.host.text("status").as_deref(), Some("Paused"));
    assert!(rx.try_recv().is_err());

    // The app can ignore a sample. Reopen even without a version bump.
    assert!(state.sample(state.load, Sample::Position(30_000_000)));
    assert!(gate.next(&mut state, || true).is_some());
    assert!(!queue(29, watch.invoke(id).unwrap()));
    assert!(gate.next(&mut state, || true).is_none());
    assert!(queue(29, watch.invoke(id).unwrap()));
    app.deliver(rx.try_recv().unwrap(), show).unwrap();
    assert_eq!(app.host.text("status").as_deref(), Some("Now playing"));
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
    // A short seek can land on the same whole second. The control still needs the result.
    state.sample(load, Position(20 * second));
    state.seek(&track, 19.);
    assert!(state.take_event(true).is_none());
    assert_eq!(state.begin_seek(load), Some(19 * second));
    assert!(state.landed(load, 19 * second));
    assert!(matches!(
        state.take_event(true),
        Some(AudioEvent::TimeUpdate(19.))
    ));
    assert!(state.take_event(true).is_none());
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

#[test]
fn seeded_system_track_controls_expire_before_window_dispatch() {
    use exact_windows::Sources;
    assert!(super::Playlist::SYSTEM_TRACKS);
    assert!(!<()>::SYSTEM_TRACKS);
    for (enabled, count) in [(false, 2), (true, 0), (true, 1)] {
        let mut status = audio::Status::new(enabled, count);
        status.publish(Some(false));
        status.minimize(true);
        assert!(status.navigation().upgrade().is_none());
    }
    let mut status = audio::Status::new(true, 2);
    status.publish(Some(false));
    status.take();
    assert!(status.navigation().upgrade().is_none());
    assert!(status.minimize(true));
    let held = status.navigation();
    assert!(held.upgrade().is_some());
    assert!(!status.publish(Some(true)));
    assert_eq!(status.take(), Some(Some(true)));
    assert!(held.ptr_eq(&status.navigation()));
    assert!(status.minimize(false));
    assert!(held.upgrade().is_none());
    assert!(!status.minimize(true));
    let next = status.navigation();
    assert!(next.upgrade().is_some());
    assert!(!status.publish(None));
    assert!(!status.publish(Some(false)));
    assert!(next.upgrade().is_none());
    let latest = status.navigation();
    assert!(latest.upgrade().is_some());
    status.failed();
    assert!(latest.upgrade().is_none());
    assert_eq!(status.take(), Some(Some(false)));
    let replacement = status.navigation();
    assert!(replacement.upgrade().is_some());
    status.failed();
    assert!(replacement.upgrade().is_none());
    assert!(status.navigation().upgrade().is_none());
    assert_eq!(status.take(), None);
    assert!(status.publish(Some(true)));
    let latest = status.navigation();
    assert!(latest.upgrade().is_some());
    drop(status);
    assert!(latest.upgrade().is_none());
}

#[cfg(windows)]
#[test]
fn seeded_panel_accepts_relative_commands_only_for_a_live_queue() {
    use windows::Media::SystemMediaTransportControlsButton as Button;
    for enabled in [false, true] {
        assert_eq!(audio::button(Button::Play, enabled), Some("MediaPlay"));
        assert_eq!(audio::button(Button::Pause, enabled), Some("MediaPause"));
        assert_eq!(
            audio::button(Button::Next, enabled),
            enabled.then_some("MediaTrackNext")
        );
        assert_eq!(
            audio::button(Button::Previous, enabled),
            enabled.then_some("MediaTrackPrevious")
        );
        for b in [Button::Stop, Button::Rewind, Button::FastForward] {
            assert_eq!(audio::button(b, enabled), None);
        }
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
    let reader = state.reader(old);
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
    assert!(reader.upgrade().is_some());
    state.update(Some(&other));
    assert!(reader.upgrade().is_none());
    assert!(state.reader(old).upgrade().is_none());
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
    let replay = state.reader(new);
    assert!(state.complete(new, AudioEvent::Error));
    assert!(replay.upgrade().is_none());
    assert!(!state.frame(new, pixel()));
    assert!(!state.complete(new, AudioEvent::Ended));
    assert!(matches!(state.take_event(false), Some(AudioEvent::Error)));
    state.update(Some(&pause));
    assert_eq!(state.session(false), None);
    state.update(Some(&first));
    assert!(!state.complete(new, AudioEvent::Error));
    let active = state.load;
    let closing = state.reader(active);
    state.update(None);
    assert!(closing.upgrade().is_none());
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
