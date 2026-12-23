use super::*;

#[test]
fn stick_and_each_button_edge_once() -> Result<(), String> {
    let mut old = XINPUT_GAMEPAD::default();
    let mut events = vec![];
    for (x, y, buttons) in [
        (i16::MIN, i16::MAX, 0x1000),
        (i16::MIN, i16::MAX, 0x1000),
        (0, 0, 0x2000),
        (0, 0, 0),
    ] {
        let new = XINPUT_GAMEPAD {
            sThumbLX: x,
            sThumbLY: y,
            wButtons: buttons,
            ..Default::default()
        };
        changes(old, new, |e| {
            events.push(e);
            Ok(())
        })?;
        old = new;
    }
    assert_eq!(
        events,
        [
            Pad::Axis(LeftX, -1.),
            Pad::Axis(LeftY, 1.),
            Pad::Button(South, true),
            Pad::Axis(LeftX, 0.),
            Pad::Axis(LeftY, 0.),
            Pad::Button(South, false),
            Pad::Button(East, true),
            Pad::Button(East, false)
        ]
    );
    Ok(())
}

use crate::{live_world, Event, Got, Held, Options, Start, Time};
use exact_game_web_fixture::{Args, Drift, IDENTITY};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};

#[derive(Default)]
struct Clock(Duration);

impl Time for Clock {
    fn now(&mut self) -> Duration {
        self.0
    }
    fn wait(&mut self, events: &Receiver<Event>, wait: Duration) -> Got {
        if let Ok(event) = events.try_recv() {
            return Ok(event);
        }
        assert!(wait <= Duration::from_secs(1));
        self.0 += wait;
        Err(RecvTimeoutError::Timeout)
    }
}

fn world(player: Option<Player>, scripted: bool) -> World {
    let mut bindings = exact_game_drift::bindings();
    if let Some(player) = player {
        bindings
            .bind_action(player, "gust", "GamepadSouth")
            .unwrap();
        let stick = exact_game_input::AxisConfig::new(0.15, 1.).unwrap();
        bindings
            .bind_axis(player, "move", "GamepadLeftStick", stick)
            .unwrap();
    }
    let options = Options {
        title: "Pad",
        start: Start::<Drift>::new(IDENTITY, Args::default()),
        bindings: Some(bindings),
        size: [64.; 2],
    };
    let mut world = live_world(&options, Box::new(()), options.size, 1., None).unwrap();
    // Let the first tick consume the start before timing an idle wait.
    world.session.advance(1).unwrap();
    world.script = scripted.then(Default::default);
    world.enable_gamepad();
    world
}

fn pressed(i: u32) -> Option<XINPUT_GAMEPAD> {
    (i == 2 || i == 3).then_some(XINPUT_GAMEPAD {
        sThumbLY: i16::MAX,
        wButtons: XINPUT_GAMEPAD_A,
        ..Default::default()
    })
}

#[test]
fn only_live_pad_bindings_poll() {
    assert!(world(None, false).pad.is_none());
    assert!(world(Some(Player(1)), false).pad.is_none());
    assert!(world(Some(Player(0)), true).pad.is_none());
    assert!(world(Some(Player(0)), false).pad.is_some());
}

#[test]
fn stick_noise_keeps_the_world_idle_and_a_press_keeps_the_frame_deadline() -> Result<(), String> {
    let mut w = world(Some(Player(0)), false);
    let (_send, events) = mpsc::channel();
    let mut clock = Clock::default();
    w.pad.as_mut().unwrap().read = |i| {
        (i == 2).then_some(XINPUT_GAMEPAD {
            sThumbLX: 500,
            ..Default::default()
        })
    };
    let idle = Duration::from_millis(20);
    w.take(&events, &mut clock, Some(idle), false, &mut |_| {})?;
    assert!(w.held().contains(&Held::PadAxis(2, LeftX, 500. / 32767.)));
    assert!(!w.session.nudged());
    assert_eq!(clock.0, idle);

    w.pad.as_mut().unwrap().read = pressed;
    let frame = Duration::from_millis(37);
    w.take(&events, &mut clock, Some(frame), true, &mut |_| {})?;
    assert!(w.held().contains(&Held::PadButton(2, South)));
    assert_eq!(clock.0, frame);
    Ok(())
}

#[test]
fn idle_poll_releases_on_unplug_and_focus_and_rearms_after_release() -> Result<(), String> {
    let mut w = world(Some(Player(0)), false);
    let (send, events) = mpsc::channel();
    let mut clock = Clock::default();
    let poll = |w: &mut World, clock: &mut Clock, read, ms| {
        w.pad.as_mut().unwrap().read = read;
        let end = clock.0 + Duration::from_millis(ms);
        assert!(w
            .take(&events, clock, Some(end), false, &mut |_| {})
            .unwrap());
    };
    poll(&mut w, &mut clock, |_| None, 100);
    assert_eq!(clock.0, Duration::from_millis(100));
    poll(&mut w, &mut clock, pressed, 600);
    assert_eq!(clock.0, Duration::from_millis(500));
    assert!(w.held().contains(&Held::PadAxis(2, LeftY, 1.)));
    assert!(w.held().contains(&Held::PadButton(2, South)));
    assert!(!w.held().contains(&Held::Pad(3, Player(0))));
    let key = Held::Key("Space".into());
    w.apply(Event::Key("Space".into(), true))?;
    poll(&mut w, &mut clock, |_| None, 8);
    assert!(w.held().contains(&key));
    assert!(!w.held().contains(&Held::Pad(2, Player(0))));
    assert!(!w.held().contains(&Held::PadAxis(2, LeftY, 1.)));
    for event in [Event::Focus(false), Event::Suspend(true)] {
        poll(&mut w, &mut clock, pressed, 8);
        assert!(!w.held().contains(&Held::PadButton(2, South)));
        poll(&mut w, &mut clock, |_| Some(Default::default()), 8);
        poll(&mut w, &mut clock, pressed, 8);
        assert!(w.held().contains(&Held::PadButton(2, South)));
        send.send(event).unwrap();
        poll(&mut w, &mut clock, |_| panic!("background poll"), 8);
        poll(&mut w, &mut clock, |_| panic!("background poll"), 80);
        assert!(!w.held().contains(&key));
        assert!(!w.held().contains(&Held::Pad(2, Player(0))));
        if w.on.suspended {
            w.apply(Event::Focus(true))?;
            poll(&mut w, &mut clock, |_| panic!("suspended poll"), 80);
            assert!(!w.held().contains(&Held::Pad(2, Player(0))));
        }
        w.apply(Event::Suspend(false))?;
        w.apply(Event::Focus(true))?;
    }
    poll(&mut w, &mut clock, pressed, 8);
    assert!(w.held().contains(&Held::Pad(2, Player(0))));
    assert!(!w.held().contains(&Held::PadButton(2, South)));
    Ok(())
}
