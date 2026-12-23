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

#[test]
fn a_timing_report_names_each_reason_a_turn_presented_no_frame() {
    use crate::{turns_with_no_frame, Summary, Timed};
    let mut summary = Summary::default();
    assert_eq!(turns_with_no_frame(&summary), None);
    summary.times.push(Timed::default());
    let none = turns_with_no_frame(&summary);
    assert_eq!(none.as_deref(), Some("turns with no frame: none"));
    summary.times.clear();
    summary.skipped = [("minimised", 3), ("covered", 60)].into();
    let both = turns_with_no_frame(&summary);
    assert_eq!(
        both.as_deref(),
        Some("turns with no frame: covered 60, minimised 3")
    );
    summary.times.push(Timed::default());
    assert_eq!(turns_with_no_frame(&summary), both);
}

#[test]
fn a_timing_report_times_only_the_frames_the_display_confirmed() {
    use crate::{on_display, Timed};
    use exact_gpu_device::Presentation::{self, NotReported, PresentSkipped, Presented};
    let frame = |outcome: Option<Presentation>| Timed {
        outcome,
        ..Timed::default()
    };
    let at = |ms: u64| frame(Some(Presented { at: ms * 1_000_000 }));
    assert_eq!(on_display(&[]), "");
    // Frame 3 never reached the screen, so frame 2 stayed for two periods. The
    // game then had nothing to draw, which is no missed refresh.
    let moved = Timed {
        after_still: true,
        ..at(4000)
    };
    let mut times = vec![at(100), at(116), frame(Some(PresentSkipped)), at(148)];
    times.extend([moved, at(4016), frame(None)]);
    assert_eq!(
        on_display(&times),
        "frames on the display: confirmed 5, unconfirmed 1, pending 1\n\
         between confirmed frames, ms: 5% 16.000, median 16.000, 95% 32.000, 99% 32.000, max 32.000, 3 intervals\n"
    );
    // A still turn before an unconfirmed frame lies between its neighbours too.
    let still = Timed {
        after_still: true,
        ..frame(Some(PresentSkipped))
    };
    assert_eq!(
        on_display(&[at(100), still, at(4000)]),
        "frames on the display: confirmed 2, unconfirmed 1\n\
         display pacing unavailable: the picture was still between confirmed frames\n"
    );
    assert_eq!(
        on_display(&[frame(Some(PresentSkipped)), frame(Some(PresentSkipped))]),
        "frames on the display: unconfirmed 2\n\
         display pacing unavailable: fewer than two confirmed frames\n"
    );
    assert_eq!(
        on_display(&[frame(Some(NotReported)), frame(Some(NotReported))]),
        "frames on the display: unmeasured 2\n\
         display pacing unavailable: the target reports no presentation times\n"
    );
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
