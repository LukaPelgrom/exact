use super::next_deadline;
use std::time::Duration;

#[test]
fn timed_input_preserves_a_tap_inside_one_slow_frame() -> Result<(), String> {
    use crate::{live_world, Event, Next, Note, Options, Start};
    use exact_game_web_fixture::{Args, Drift, IDENTITY};

    let options = Options {
        title: "Drift",
        start: Start::<Drift>::new(
            IDENTITY,
            Args {
                rest: true,
                ..Args::default()
            },
        ),
        bindings: Some(exact_game_drift::bindings()),
        size: [320.0, 180.0],
    };
    let make = || live_world(&options, Box::new(()), options.size, 1.0, None);
    let key = |down| Event::Key("KeyD".into(), down);
    let mut reference = make()?;
    reference.session.advance(4)?;
    reference.apply(key(true))?;
    reference.session.advance(1)?;
    reference.apply(key(false))?;
    reference.session.advance(1)?;
    let expected = reference.session.hash()?;

    let run = |release, suspend| -> Result<_, String> {
        let mut world = make()?;
        world.script = Some([(4, key(true)), (release, key(false))].into());
        assert!(world.close().unwrap_err().contains("tick 4"));
        // A physical key arriving through the window must not steer the replay.
        let (send, events) = std::sync::mpsc::channel();
        send.send(Event::Key("KeyA".into(), true)).unwrap();
        world.take(
            &events,
            &mut std::time::Instant::now(),
            Some(Duration::ZERO),
            false,
            &mut |_| {},
        )?;
        for ms in [0, 17, 34, 51] {
            assert_ne!(world.turn(Duration::from_millis(ms))?, Next::Wait);
        }
        assert_eq!(world.sim().tick().0, 3);
        let mut end = Duration::from_millis(101);
        if suspend {
            // Stop between the press and release without inventing a focus loss.
            let at = Duration::from_millis(84);
            let away = Duration::from_secs(1);
            world.turn(at)?;
            world.apply(Event::Suspend(true))?;
            assert_eq!(world.turn(at + away)?, Next::Wait);
            world.apply(Event::Suspend(false))?;
            world.turn(at + away)?;
            assert!(world.held().contains(&crate::Held::Key("KeyD".into())));
            end += away;
        }
        world.turn(end)?;
        let Note::Closed(summary) = world.close()? else {
            unreachable!()
        };
        assert_eq!(summary.ticks, 6);
        Ok(summary.script_hash)
    };
    assert_eq!(run(5, false)?, Some(expected));
    assert_eq!(run(5, true)?, Some(expected));
    // Moving the release onto the press erases the tap.
    assert_ne!(run(4, false)?, Some(expected));
    Ok(())
}

#[test]
fn timings_show_the_first_frame_at_each_drawable_size() -> Result<(), String> {
    use crate::{drawable_sizes, live_world, Event, Options, Start};
    use exact_game_web_fixture::{Args, Drift, IDENTITY};

    let options = Options {
        title: "Drift",
        start: Start::<Drift>::new(IDENTITY, Args::default()),
        bindings: None,
        size: [320.0, 180.0],
    };
    let mut world = live_world(&options, Box::new(()), options.size, 2.0, None)?;
    world.timing = true;
    world.turn(Duration::ZERO)?;
    world.apply(Event::Size([640, 360], 1.0))?;
    world.turn(Duration::from_millis(17))?;
    world.apply(Event::Size([800, 600], 2.0))?;
    world.turn(Duration::from_millis(34))?;
    assert_eq!(
        drawable_sizes(&world.summary.times),
        "drawable 640x360 pixels from frame 1\ndrawable 800x600 pixels from frame 3\n"
    );
    Ok(())
}

fn accepts_deadline(next: impl Fn(Option<Duration>, Duration, Duration) -> Duration) {
    let period = Duration::from_nanos(16_666_667);
    let previous = period;
    let now = Duration::from_millis(102);
    assert!(next(Some(previous), now, period) > now);
}

#[test]
fn an_overdue_deadline_advances_to_a_future_period() {
    accepts_deadline(next_deadline);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_overdue_deadline_clamped_to_now_is_refused() {
    let seeded = |previous: Option<Duration>, now, period| {
        previous.map_or(now + period, |at| (at + period).max(now))
    };
    assert!(std::panic::catch_unwind(|| accepts_deadline(seeded)).is_err());
}
