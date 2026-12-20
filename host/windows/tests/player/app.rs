use super::*;
use exact_windows::{AudioEvent, Display, Held, Input};

#[test]
fn seeded_video_frames_belong_to_the_active_clip() {
    use display::Picture;
    let root = tempfile::tempdir().unwrap();
    let paths = ["Intro.wav", "Harbor.MP4", "Outro.mp3"].map(|name| root.path().join(name));
    for path in &paths {
        std::fs::write(path, [0; 8]).unwrap();
    }
    let queue = Playlist::open(&paths).unwrap();
    let mut app = Display::with_calls(plan().unwrap(), queue, (640, 480), 96, || {}).unwrap();
    let show = |frame, _| Ok(frame);
    let track = |app: &Display<Playlist>| {
        let tracks = &app.host.companion().audio;
        assert_eq!(tracks.len(), 1);
        tracks.values().next().unwrap().clone()
    };
    app.dispatch(Input::Expose, show).unwrap();
    app.dispatch(Input::Stroke(" ", Held::default(), false), show)
        .unwrap();
    let first = track(&app);
    app.host.audio_event(&first, AudioEvent::Ended).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    let clip = track(&app);
    assert_eq!(app.host.find("video"), Some(clip.node));
    assert!(!clip.paused);
    assert_eq!(app.host.title(), Some("Harbor — Player"));
    assert!(app.host.find("back10").is_none());
    app.host
        .audio_event(&clip, AudioEvent::DurationChange(63.1))
        .unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    app.host
        .audio_event(&clip, AudioEvent::TimeUpdate(9.9))
        .unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert_eq!(app.host.text("time").as_deref(), Some("0:09 / 1:03"));
    assert!(app.host.find("back10").is_some());
    assert!(app.host.find("ahead10").is_some());
    let seeks = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = seeks.clone();
    app.host.on_media_seek(move |track, seconds| {
        seen.borrow_mut().push((track.node, seconds));
    });
    for key in ["ArrowLeft", "ArrowLeft", "ArrowRight"] {
        app.dispatch(Input::Stroke(key, Held::default(), false), show)
            .unwrap();
    }
    assert_eq!(
        *seeks.borrow(),
        [(clip.node, 0.), (clip.node, 0.), (clip.node, 19.)]
    );
    let source = clip.source.clone();
    app.host.pictures_with(Box::new(move |key| {
        assert_eq!(key, source);
        Some(Picture {
            width: 2,
            height: 1,
            pixels: vec![0xb825caff; 2],
        })
    }));
    let painted = |app: &Display<Playlist>| {
        app.host
            .presented()
            .unwrap()
            .frame
            .pixels
            .contains(&0xffb825ca)
    };
    app.dispatch(Input::Tick, show).unwrap();
    assert!(painted(&app));
    app.dispatch(Input::Stroke(" ", Held::default(), false), show)
        .unwrap();
    assert!(track(&app).paused);
    assert!(painted(&app));
    app.dispatch(Input::Stroke(" ", Held::default(), false), show)
        .unwrap();
    app.host.audio_event(&clip, AudioEvent::Ended).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert!(!painted(&app));
    assert_eq!(app.host.title(), Some("Outro — Player"));
    assert!(app.host.find("back10").is_none());
    assert_eq!(app.host.text("time").as_deref(), Some("0:00 / –:––"));
    app.host.audio_event(&clip, AudioEvent::Error).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert!(!track(&app).paused);
    assert!(!painted(&app));
}

#[test]
fn seeded_player_advances_and_rejects_a_late_end() {
    let root = tempfile::tempdir().unwrap();
    let paths = ["Night.wav", "海.mp3"].map(|name| root.path().join(name));
    for path in &paths {
        std::fs::write(path, [0; 8]).unwrap();
    }
    let queue = Playlist::open(&paths).unwrap();

    assert!(exact_windows::Program::admit(plan().unwrap(), "/").is_err());
    let mut app = Display::with_calls(plan().unwrap(), queue, (680, 510), 96, || {}).unwrap();
    let show = |frame, _| Ok(frame);
    app.dispatch(Input::Expose, show).unwrap();
    let track = |app: &Display<Playlist>| {
        let tracks = &app.host.companion().audio;
        assert_eq!(tracks.len(), 1);
        tracks.values().next().unwrap().clone()
    };
    let stroke = |app: &mut Display<Playlist>, key, held| {
        app.dispatch(Input::Stroke(key, held, false), show).unwrap();
    };
    assert_eq!(app.host.text("title").as_deref(), Some("Night"));
    assert_eq!(app.host.title(), Some("Night — Player"));
    assert_eq!(app.host.text("time").as_deref(), Some("0:00 / –:––"));
    assert!(track(&app).paused);
    stroke(&mut app, " ", Held::default());
    let first = track(&app);
    assert!(!first.paused);
    let time = |app: &Display<Playlist>| app.host.text("time").unwrap();
    for event in [
        AudioEvent::TimeUpdate(601.7),
        AudioEvent::TimeUpdate(-1.0),
        AudioEvent::TimeUpdate(f64::NAN),
        AudioEvent::DurationChange(f64::INFINITY),
    ] {
        app.host.audio_event(&first, event).unwrap();
        app.dispatch(Input::Tick, show).unwrap();
    }
    assert_eq!(time(&app), "10:01 / –:––");
    app.host
        .audio_event(&first, AudioEvent::DurationChange(659.8))
        .unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert_eq!(time(&app), "10:01 / 11:00");
    assert_eq!(track(&app), first);
    app.host.audio_event(&first, AudioEvent::Ended).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    let last = track(&app);
    assert_ne!(last.source, first.source);
    app.host
        .audio_event(&first, AudioEvent::TimeUpdate(32.0))
        .unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert_eq!(time(&app), "0:00 / –:––");
    app.host
        .audio_event(&last, AudioEvent::TimeUpdate(7.0))
        .unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert_eq!(time(&app), "0:07 / –:––");
    assert!(!last.paused);
    app.host.audio_event(&first, AudioEvent::Ended).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert!(!track(&app).paused);
    assert_eq!(app.host.text("title").as_deref(), Some("海"));
    assert_eq!(app.host.title(), Some("海 — Player"));
    app.host.audio_event(&last, AudioEvent::Error).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert_eq!(time(&app), "0:00 / –:––");
    assert!(track(&app).paused);
    assert_eq!(
        app.host.text("status").as_deref(),
        Some("Cannot play this track")
    );
    stroke(&mut app, " ", Held::default());
    assert!(!track(&app).paused);
    app.host
        .audio_event(&last, AudioEvent::DurationChange(12.0))
        .unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    app.host.audio_event(&last, AudioEvent::Ended).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert!(track(&app).paused);
    assert_eq!(time(&app), "0:12 / 0:12");
    assert_eq!(app.host.text("status").as_deref(), Some("Finished"));
    stroke(&mut app, "MediaPlay", Held::default());
    assert_eq!(time(&app), "0:00 / –:––");
    assert!(!track(&app).paused);
    stroke(&mut app, "MediaPause", Held::default());
    stroke(
        &mut app,
        "ArrowLeft",
        Held {
            control: true,
            ..Held::default()
        },
    );
    assert_eq!(track(&app).source, first.source);
    assert!(track(&app).paused);
    stroke(
        &mut app,
        "ArrowRight",
        Held {
            control: true,
            ..Held::default()
        },
    );
    assert_eq!(track(&app).source, last.source);
}

#[test]
fn seeded_snapshots_refuse_unbounded_or_unselected_tracks() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("test.wav");
    std::fs::write(&file, b"original").unwrap();
    let paths = std::slice::from_ref(&file);
    let queue = Playlist::open(paths).unwrap();
    std::fs::write(&file, b"changed").unwrap();
    assert!(queue.audio().unwrap().get("test.wav").is_none());
    assert_eq!(
        queue
            .audio()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .bytes
            .as_ref(),
        b"original"
    );
    std::fs::File::create(&file)
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    assert!(Playlist::open(paths).is_err());
    assert!(Playlist::open(&[]).is_err());
    assert!(Playlist::open(&vec![file.clone(); MAX_TRACKS + 1]).is_err());
    assert!(Playlist::open(&[root.path().to_owned()]).is_err());
}

mod turn;

#[test]
fn seeded_media_keys_and_auto_advance_reveal_the_playing_row() {
    let root = tempfile::tempdir().unwrap();
    let paths: Vec<_> = (0..32)
        .map(|n| {
            let path = root.path().join(format!("Part {n}.wav"));
            std::fs::write(&path, [0; 8]).unwrap();
            path
        })
        .collect();
    let mut app = Display::with_calls(
        plan().unwrap(),
        Playlist::open(&paths).unwrap(),
        (640, 480),
        96,
        || {},
    )
    .unwrap();
    let show = |frame, _| Ok(frame);
    app.dispatch(Input::Expose, show).unwrap();
    let key = |app: &mut Display<Playlist>, name| {
        app.dispatch(Input::Stroke(name, Held::default(), false), show)
            .unwrap();
    };
    let current = |app: &Display<Playlist>, index, paused| {
        assert_eq!(app.host.text("title"), Some(format!("Part {index}")));
        let node = app
            .host
            .find(&format!("play-{index}"))
            .expect("current track mounted");
        assert!(
            app.host.presented().unwrap().controls.iter().any(|c| {
                c.node == node && c.rect.y >= c.clip.y && c.rect.y + c.rect.h <= c.clip.y + c.clip.h
            }),
            "track {index} outside viewport"
        );
        let track = app.host.companion().audio.values().next().unwrap().clone();
        assert_eq!(track.paused, paused);
        track
    };
    current(&app, 0, true);
    let ctrl = Held {
        control: true,
        ..Held::default()
    };
    app.dispatch(Input::Stroke("ArrowLeft", ctrl, false), show)
        .unwrap();
    current(&app, 31, true);
    key(&mut app, "MediaTrackNext");
    current(&app, 0, true);
    for _ in 0..2 {
        key(&mut app, "MediaPlay");
        current(&app, 0, false);
    }
    for _ in 0..2 {
        key(&mut app, "MediaPause");
        current(&app, 0, true);
    }
    key(&mut app, "MediaPlayPause");
    let mut track = current(&app, 0, false);
    for index in 1..32 {
        app.host.audio_event(&track, AudioEvent::Ended).unwrap();
        app.dispatch(Input::Tick, show).unwrap();
        track = current(&app, index, false);
    }
    key(&mut app, "MediaTrackPrevious");
    current(&app, 30, false);
    key(&mut app, "MediaPlayPause");
    current(&app, 30, true);
}
