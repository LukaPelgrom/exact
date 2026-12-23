//! The clock's laws: what is due, the cap after a stall, the phase, and no time
//! away played. Each `seeded_` test is a failure the check refuses.
use exact_game_session::Clock;
#[cfg(debug_assertions)]
use exact_game_session::Seed;

const SECOND: u64 = 1_000_000_000;

type Check = Result<(), String>;

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

fn refused(check: Check, why: &str) {
    let error = check.expect_err("the seeded failure was not refused");
    assert!(error.contains(why), "refused for another reason: {error}");
}

fn clock(make: &dyn Fn(u32) -> Clock) -> Check {
    let ns = |s: f64| (s * 1e9).round() as u64;
    let irregular = [0.003, 0.025, 1.0 / 60.0, 0.009, 0.040, 0.001];
    for hz in [60u32, 30] {
        for (name, periods) in [
            ("1/60", vec![1.0 / 60.0; 240]),
            ("1/120", vec![1.0 / 120.0; 480]),
            ("irregular", irregular.repeat(40)),
        ] {
            let (mut clock, mut now, mut played) = (make(hz), 0, 0u64);
            clock.due(now);
            for period in periods {
                now += ns(period);
                let (ticks, phase) = clock.due(now);
                played += ticks;
                let exact = u128::from(now) * u128::from(hz);
                let (due, rest) = (
                    (exact / 1_000_000_000) as u64,
                    (exact % 1_000_000_000) as f64 / 1e9,
                );
                ensure!(
                    played == due,
                    "at {hz} Hz with periods of {name}: {played} ticks by {now:?}, not {due}"
                );
                let close = (phase as f64 - rest).abs() < 1e-6;
                ensure!(
                    close,
                    "at {hz} Hz with periods of {name}: phase {phase} at {now:?}, not {rest}"
                );
                ensure!(
                    (0.0..1.0).contains(&phase),
                    "at {hz} Hz with periods of {name}: phase {phase} is outside 0..1"
                );
            }
            let (ticks, _) = clock.due(now + 3 * SECOND);
            ensure!(
                ticks <= 4,
                "at {hz} Hz a 3 s stall plays {ticks} ticks; the cap is 4"
            );
            clock.stop();
            let (ticks, _) = clock.due(now + 9 * SECOND);
            ensure!(
                ticks == 0,
                "a stopped clock played {ticks} ticks of the time away"
            );
            let (ticks, _) = clock.due(now + 9 * SECOND + ns(1.0 / f64::from(hz) + 1e-9));
            ensure!(
                ticks == 1,
                "after a stop the clock ran {ticks} ticks in one tick's time"
            );
        }
        // A stall from a remainder of 0.3 plays the cap and draws at 0.3, as the
        // web host's clock does; the phase stays below one.
        for owed in [0.0, 0.3, 0.999_999_9] {
            let mut clock = make(hz);
            clock.due(0);
            let at = ns(owed / f64::from(hz));
            clock.due(at);
            let (ticks, phase) = clock.due(at + 3 * SECOND);
            let close = (f64::from(phase) - owed).abs() < 1e-6 && phase < 1.0;
            ensure!(
                ticks == 4 && close,
                "at {hz} Hz a 3 s stall from phase {owed} gives ({ticks}, {phase}), not (4, {owed})"
            );
        }
        // Readings that go back play no time twice: 10 ms forward is no tick.
        let mut clock = make(hz);
        let readings = [1.0, 1.010, 1.0, 1.010];
        let played: u64 = readings.iter().map(|s| clock.due(ns(*s)).0).sum();
        ensure!(
            played == 0,
            "at {hz} Hz readings of {readings:?} s played {played} ticks"
        );
    }
    Ok(())
}

#[test]
fn four_the_clock_runs_what_is_due_caps_a_stall_and_plays_no_time_away() {
    clock(&|hz| Clock::live(hz, 4)).unwrap();
}

#[test]
fn seeded_four_a_clock_that_plays_the_time_away_is_refused() {
    refused(
        clock(&|hz| Clock::live(hz, u64::MAX)),
        "a 3 s stall plays 180 ticks",
    );
}

#[cfg(debug_assertions)]
fn seeded_clock(seed: Seed) -> impl Fn(u32) -> Clock {
    move |hz| {
        let mut clock = Clock::live(hz, 4);
        clock.seed = Some(seed);
        clock
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_four_a_cap_on_the_sum_that_drops_the_fraction_is_refused() {
    refused(
        clock(&seeded_clock(Seed::CapsTheSum)),
        "a 3 s stall from phase 0 gives (4, 1)",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_four_readings_that_go_back_are_refused() {
    refused(clock(&seeded_clock(Seed::ReadsGoBack)), "played 1 ticks");
}

/// Rest stops the clock: the time at rest is not played, and a reading ends it.
fn rest(make: &dyn Fn(u32) -> Clock) -> Check {
    let mut clock = make(60);
    clock.due(0);
    ensure!(!clock.rest(true), "a clock rested with something moving");
    ensure!(
        clock.rest(false) && clock.resting(),
        "a still clock did not rest"
    );
    let (ticks, _) = clock.due(5 * SECOND);
    ensure!(
        ticks == 0,
        "a clock at rest played {ticks} ticks of the rest"
    );
    ensure!(!clock.resting(), "a reading did not end the rest");
    Ok(())
}

#[test]
fn the_time_at_rest_is_not_played() {
    rest(&|hz| Clock::live(hz, 4)).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rest_that_keeps_the_time_is_refused() {
    refused(rest(&seeded_clock(Seed::RestKeepsTime)), "played 4 ticks");
}

/// Readings at the ends of time: the first at zero, the next at the longest
/// nanosecond reading there is. The time owed saturates; it does not overflow.
fn ends(make: &dyn Fn(u32) -> Clock) -> Check {
    let mut clock = make(60);
    clock.due(0);
    let (ticks, phase) = std::panic::catch_unwind(move || clock.due(u64::MAX))
        .map_err(|_| "a reading at the longest duration overflowed".to_string())?;
    ensure!(ticks == 4 && phase < 1.0, "{ticks} ticks at phase {phase}");
    Ok(())
}

#[test]
fn a_reading_at_the_longest_duration_runs_the_cap() {
    ends(&|hz| Clock::live(hz, 4)).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_sum_that_overflows_is_refused() {
    refused(ends(&seeded_clock(Seed::SumOverflows)), "overflowed");
}

/// The derived default has no rate: it is the clock a session holds before a world is
/// made, and reading it is not an error.
#[test]
fn a_clock_with_no_rate_reads_nothing_and_divides_by_nothing() {
    let mut clock = Clock::default();
    assert_eq!(clock.due(0), (0, 0.0));
    assert_eq!(clock.due(u64::MAX), (0, 0.0));
    let _ = (clock.until_next(), clock.period());
}

#[test]
fn loss_is_measured_before_the_reading_without_consuming_it() {
    let mut clock = Clock::live(60, 4);
    assert_eq!(clock.discarded_at(u64::MAX), 0);
    clock.due(0);
    assert_eq!(clock.discarded_at(66_666_666), 0);
    assert_eq!(clock.discarded_at(66_666_667), 20);
    assert_eq!(clock.due(25_000_000), (1, 0.5));
    assert_eq!(clock.discarded_at(0), 0);
    assert_eq!(clock.discarded_at(125_000_000), 2_000_000_000);
    assert_eq!(clock.due(125_000_000), (4, 0.5));
    clock.suspend();
    assert_eq!(clock.discarded_at(u64::MAX), 0);
    assert_eq!(clock.due(250_000_000), (0, 0.5));
    clock.rest(false);
    assert_eq!(clock.discarded_at(u64::MAX), 0);
    assert_eq!(clock.due(350_000_000), (0, 0.0));
    let mut fast = Clock::live(u32::MAX, 4);
    fast.due(0);
    assert_eq!(
        fast.discarded_at(u64::MAX),
        u128::from(u64::MAX) * u128::from(u32::MAX) - 4_000_000_000
    );
}

#[test]
fn equal_wall_time_does_not_mean_equal_progress() {
    for (gaps, complete, discarded) in [
        ([55_550_000, 55_550_000], 899, 0),
        ([22_220_000, 88_880_000], 719, 179_928_000_000),
    ] {
        let mut clock = Clock::live(60, 4);
        let (mut now, mut ticks, mut loss) = (0, 0, 0);
        clock.due(0);
        for gap in gaps.into_iter().cycle().take(270) {
            now += gap;
            loss += clock.discarded_at(now);
            ticks += clock.due(now).0;
        }
        assert_eq!((now, ticks, loss), (14_998_500_000, complete, discarded));
    }
}
