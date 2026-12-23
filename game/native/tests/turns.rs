//! The native host's world loop with no GPU and no window: a repaint owed until a
//! frame is presented, a covered window, the display's pace, the main thread's
//! pointer and teardown, and what a loop costs at rest. Each `seeded_` test is a
//! failure a check refuses.
mod common;

use common::*;
use exact_game_core::Game;
use exact_game_core::PointerPhase;
use exact_game_input::PointerButton;
use exact_game_native::{shared, Display, Event, Gpu, Next, Note, Renewal, Seed, Side};
use exact_game_native::{Summary, World, VIEW};
use exact_gpu_device::Presentation;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Check = Result<(), String>;

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

#[cfg(debug_assertions)]
fn refused(check: Check, why: &str) {
    let error = check.expect_err("the seeded failure was not refused");
    assert!(error.contains(why), "refused for another reason: {error}");
}

const TICK: Duration = Duration::from_nanos(16_666_667);
const STILL: DriftArgs = DriftArgs {
    bodies: 64,
    rest: true,
    panic_at: 0,
};

fn world(args: DriftArgs, seed: Option<Seed>, display: Box<dyn Display>) -> Result<World, String> {
    world_of(drift(args), seed, display)
}

fn world_of<G: Game>(
    options: exact_game_native::Options<G>,
    seed: Option<Seed>,
    display: Box<dyn Display>,
) -> Result<World, String> {
    let mut session = options.start.session(seed)?;
    session.attach(VIEW, [544.0, 544.0], 1.0)?;
    Ok(World::new(session, options.bindings, display)?.seeded(seed))
}

/// Runs a world in simulated time until `time` closes it.
fn simulate(mut world: World, time: Simulated) -> Result<Summary, String> {
    let (_events, rx) = mpsc::channel();
    match world.run_by(rx, time) {
        Note::Closed(summary) => Ok(summary),
        note => Err(format!("the world ended with {note:?}")),
    }
}

/// Turns until the world rests, at most a second of turns; the turns' answers.
fn settle(world: &mut World, now: &mut Duration) -> Result<Vec<Next>, String> {
    let mut turns = vec![];
    for _ in 0..60 {
        *now += TICK;
        turns.push(world.turn(*now)?);
        if turns.last() == Some(&Next::Wait) {
            return Ok(turns);
        }
    }
    Err(format!("the world did not come to rest: {turns:?}"))
}

/// The same size again: the view's target is made again and a frame is wanted.
fn touch(world: &mut World) -> Check {
    world.apply(Event::Size([544, 544], 1.0))
}

// 1 (of the fixes). A frame that did not reach the screen is owed until one does.

fn owed(seed: Option<Seed>) -> Check {
    let count = Count::default();
    let mut world = world(STILL, seed, Box::new(count.clone()))?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now)?;
    let shown = count.presented();
    count.missed.store(1, Ordering::SeqCst);
    touch(&mut world)?;
    let turns = settle(&mut world, &mut now)?;
    let paid = count.presented() - shown;
    ensure!(
        paid == 1,
        "a repaint owed after a frame that was not shown was presented {paid} times ({turns:?})"
    );
    ensure!(
        matches!(turns[0], Next::Sleep(_)),
        "a frame that was not shown was followed by {turns:?}"
    );
    let submitted = count.frames();
    for turn in 0..120 {
        world.apply(Event::Redraw)?;
        now += TICK;
        let next = world.turn(now)?;
        ensure!(
            next == Next::Wait,
            "redraw {turn} of a shown frame gave {next:?}"
        );
    }
    ensure!(
        count.frames() == submitted,
        "redraws of a shown frame submitted {} frames",
        count.frames() - submitted
    );
    Ok(())
}

#[test]
fn a_repaint_is_owed_until_a_frame_is_presented_and_paid_once() {
    owed(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_frame_taken_as_shown_when_it_was_not_is_refused() {
    refused(owed(Some(Seed::PresentAssumed)), "presented 0 times");
}

fn covered(seed: Option<Seed>) -> Check {
    let count = Count::default();
    let mut world = world(STILL, seed, Box::new(count.clone()))?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now)?;
    world.apply(Event::Visible(false))?;
    touch(&mut world)?;
    let submitted = count.frames();
    for turn in 0..120 {
        world.apply(Event::Redraw)?;
        now += TICK;
        let next = world.turn(now)?;
        ensure!(next == Next::Wait, "covered turn {turn} gave {next:?}");
    }
    ensure!(
        count.frames() == submitted,
        "a covered window submitted {} frames in 120 turns",
        count.frames() - submitted
    );
    world.apply(Event::Visible(true))?;
    ensure!(
        *count.visibility.lock().unwrap() == [false, true],
        "display did not receive Hide and Show"
    );
    settle(&mut world, &mut now)?;
    ensure!(
        count.frames() == submitted + 1,
        "uncovered, the window drew {} frames, not the one owed",
        count.frames() - submitted
    );
    // A moving world, covered or minimised, ticks at the game's rate and draws nothing.
    let mut world = world_moving(seed, &count)?;
    for hide in [Event::Visible(false), zero()] {
        world.apply(hide)?;
        let (submitted, ticked) = (count.frames(), world.sim().tick().0);
        for _ in 0..120 {
            now += TICK / 2;
            let next = world.turn(now)?;
            ensure!(
                matches!(next, Next::Sleep(wait) if wait <= TICK),
                "a moving covered world's turn gave {next:?}"
            );
        }
        let ran = world.sim().tick().0 - ticked;
        ensure!(
            (59..=61).contains(&ran) && count.frames() == submitted,
            "covered for a second, a moving world ran {ran} ticks and submitted {} frames",
            count.frames() - submitted
        );
        world.apply(Event::Visible(true))?;
        touch(&mut world)?;
    }
    Ok(())
}

fn zero() -> Event {
    Event::Size([0, 0], 1.0)
}

fn world_moving(seed: Option<Seed>, count: &Count) -> Result<World, String> {
    world(DriftArgs::default(), seed, Box::new(count.clone()))
}

#[test]
fn a_covered_or_minimised_window_submits_nothing_and_ticks_at_the_games_rate() {
    covered(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_covered_window_that_draws_is_refused() {
    refused(
        covered(Some(Seed::CoveredDraws)),
        "covered turn 0 gave Frame",
    );
}

/// Run a simulated window for a second at the game's tick rate.
/// The display declines the first `missed` frames.
fn timed(
    args: DriftArgs,
    script: Vec<(Duration, Event)>,
    missed: u64,
    timing: bool,
) -> Result<Summary, String> {
    let mut time = Simulated::new(Duration::from_secs(1), script);
    let count = Count {
        now: Some(time.now.clone()),
        vsync: Some(TICK),
        ..Count::default()
    };
    count.missed.store(missed, Ordering::SeqCst);
    time.drawable = Some(count.drawable.clone());
    let mut world = world(args, None, Box::new(count))?;
    world.apply(Event::Period(TICK))?;
    world.timing = timing;
    world.session.advance(1)?;
    let summary = simulate(world, time)?;
    if timing {
        accounted(&summary)?;
    } else {
        ensure!(
            summary.skipped.is_empty(),
            "ordinary play counted {:?}",
            summary.skipped
        );
    }
    Ok(summary)
}

#[test]
fn a_timing_run_counts_each_turn_with_no_frame_once_by_its_reason() -> Check {
    let moving = DriftArgs::default();
    let plain = timed(moving, vec![], 0, false)?;
    let control = timed(moving, vec![], 0, true)?;
    let covered = (Duration::ZERO, Event::Visible(false));
    timed(moving, vec![covered.clone()], 0, false)?;
    ensure!(
        (control.frames, control.ticks) == (plain.frames, plain.ticks) && control.frames >= 59,
        "counting changed {} frames and {} ticks to {} and {}",
        plain.frames,
        plain.ticks,
        control.frames,
        control.ticks
    );
    ensure!(
        control.skipped.is_empty(),
        "an uncovered window counted {:?}",
        control.skipped
    );
    let unmeasured = Some(Presentation::NotReported);
    ensure!(
        control.times.iter().all(|t| t.outcome == unmeasured),
        "a display that answers nothing left a frame waiting for its answer"
    );
    // A minimised window is often reported covered too.
    let minimised = (Duration::ZERO, zero());
    let cases = [
        (vec![covered.clone()], "covered"),
        (vec![minimised.clone()], "minimised"),
        (vec![covered, minimised], "minimised"),
    ];
    for (hide, why) in cases {
        let summary = timed(moving, hide, 0, true)?;
        let ran = summary.ticks - 1;
        ensure!(
            summary.frames == 0
                && summary.skipped == BTreeMap::from([(why, summary.turns)])
                && (59..=61).contains(&ran),
            "a {why} window ran {ran} ticks and counted {:?} in {} turns",
            summary.skipped,
            summary.turns
        );
    }
    let summary = timed(moving, vec![], 3, true)?;
    ensure!(
        skipped(&summary, "not shown") == 3,
        "three frames the display did not show were counted as {:?}",
        summary.skipped
    );
    let still = |s: &Summary| s.times.iter().filter(|t| t.after_still).count();
    ensure!(
        still(&summary) == 0,
        "a frame the display did not show left a still picture"
    );
    let ms = Duration::from_millis;
    let hide = vec![
        (ms(300), Event::Visible(false)),
        (ms(600), Event::Visible(true)),
    ];
    let summary = timed(moving, hide, 0, true)?;
    ensure!(
        skipped(&summary, "covered") > 1 && still(&summary) == 1,
        "a window covered once came back {} times",
        still(&summary)
    );
    // A wait for a texture can span both events. No hidden turn runs then.
    for (hide, show) in [
        (Event::Visible(false), Event::Visible(true)),
        (Event::Suspend(true), Event::Suspend(false)),
        (zero(), Event::Size([544, 544], 1.0)),
    ] {
        let events = vec![(ms(301), hide), (ms(309), show)];
        let summary = timed(moving, events, 0, true)?;
        let after: Vec<_> = summary.times.iter().filter(|t| t.after_still).collect();
        assert_eq!(after.len(), 1, "a hidden interval between turns");
        assert_eq!(after[0].read, TICK * 19);
    }
    let away = vec![(Duration::ZERO, Event::Suspend(true))];
    let summary = timed(moving, away, 0, true)?;
    ensure!(
        summary.turns > 0 && summary.skipped == BTreeMap::from([("suspended", summary.turns)]),
        "a world suspended for its {} turns counted {:?}",
        summary.turns,
        summary.skipped
    );
    // A redraw wakes a world at rest that has nothing to show.
    let redraw = |i| (Duration::from_millis(500 + i), Event::Redraw);
    let summary = timed(STILL, (0..15u64).map(redraw).collect(), 0, true)?;
    let nothing = skipped(&summary, "nothing to draw");
    ensure!(
        nothing >= 15 && summary.skipped == BTreeMap::from([("nothing to draw", nothing)]),
        "15 redraws at rest were counted as {:?}",
        summary.skipped
    );
    // The first frame after each rest follows a picture meant to stay; the
    // frames before and after it do not.
    let grown = |at, side| (ms(at), Event::Size([side, side], 1.0));
    let sizes = vec![grown(400, 545), grown(700, 546)];
    let summary = timed(STILL, sizes, 0, true)?;
    let after = summary.times.iter().filter(|t| t.after_still);
    let after: Vec<_> = after.map(|t| t.pixels[0]).collect();
    ensure!(
        summary.resting == 3 && after == [545, 546],
        "a world that rested {} times came back at {after:?}",
        summary.resting
    );
    Ok(())
}

// 11 (of the fixes). A window is paced by its display: in simulated time, a moving
// world turns at each display period that starts before the end and presents,
// so over T there are ceil(T / p) presents, and the ticks are those due at the
// last turn, floor((presents - 1) p hz), with at most one present a period. A
// first-in-first-out window's acquire waits for the display's next period; a
// mailbox's does not (it has textures to spare), so a timer at the period paces
// it, as it paces an offscreen target.

/// Where a world presents: offscreen, a first-in-first-out window or a mailbox.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Offscreen,
    Window,
    Mailbox,
}

/// A `G` started with `args` at `place` with a display of period `p`, run in
/// simulated time until `end` through `script`, keeping each frame's times:
/// its display, its summary, and the times a wait began with a texture held.
fn on_display<G: Game<Args = DriftArgs>>(
    seed: Option<Seed>,
    args: DriftArgs,
    (place, p): (Place, Duration),
    script: Vec<(Duration, Event)>,
    end: Duration,
) -> Result<(Count, Summary, Vec<Duration>), String> {
    let mut time = Simulated::new(end, script);
    let count = Count {
        now: Some(time.now.clone()),
        vsync: (place != Place::Offscreen).then_some(p),
        mailbox: place == Place::Mailbox,
        ..Count::default()
    };
    time.drawable = Some(count.drawable.clone());
    let holding = time.holding.clone();
    let mut world = world_of(drift_as::<G>(args), seed, Box::new(count.clone()))?;
    world.apply(Event::Period(p))?;
    world.timing = true;
    // One tick first, so that a moving world has motion to show at every turn.
    world.session.advance(1)?;
    let summary = simulate(world, time)?;
    let holding = holding.lock().unwrap().clone();
    Ok((count, summary, holding))
}

type Half = Marked<30>;

fn paced(seed: Option<Seed>) -> Check {
    const SECOND: u64 = 1_000_000_000;
    let end = 2 * SECOND;
    let places = [Place::Window, Place::Mailbox, Place::Offscreen];
    for (hz, rate, place) in
        (0..18).map(|i| ([30, 60][i / 9], [60, 120, 144][i % 3], places[i / 3 % 3]))
    {
        let (period, span) = (SECOND / rate, Duration::from_nanos(end));
        let presents = end.div_ceil(period);
        let ticks = (presents - 1) * period * hz / SECOND;
        let at = (place, Duration::from_nanos(period));
        let args = DriftArgs::default();
        let (count, summary, _) = match hz {
            30 => on_display::<Half>(seed, args, at, vec![], span)?,
            _ => on_display::<Drift>(seed, args, at, vec![], span)?,
        };
        let got = (summary.frames, summary.ticks - 1);
        let name = ["offscreen", "a window", "a mailbox window"][place as usize];
        ensure!(
            got == (presents, ticks),
            "a {hz}-tick game on {name} at {rate} Hz presented {} frames and ran {} ticks in 2 s, not {presents} and {ticks}",
            got.0,
            got.1
        );
        let mut periods: Vec<u128> = count
            .at
            .lock()
            .unwrap()
            .iter()
            .map(|t| t.as_nanos() / u128::from(period))
            .collect();
        periods.dedup();
        ensure!(
            periods.len() as u64 == count.frames(),
            "a {hz}-tick game on {name} at {rate} Hz presented more than once in a period"
        );
    }
    Ok(())
}

#[test]
fn a_window_is_paced_by_its_display_not_by_the_games_rate() {
    paced(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_window_paced_at_the_tick_rate_is_refused() {
    refused(paced(Some(Seed::PacedByTicks)), "on a window at 60 Hz");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_mailbox_with_no_deadline_is_refused() {
    refused(paced(Some(Seed::MailboxUnpaced)), "on a mailbox window at");
}

fn late_unpaced() -> Check {
    let period = Duration::from_nanos(16_666_667);
    for place in [Place::Mailbox, Place::Offscreen] {
        let mut time = Simulated::new(Duration::from_millis(150), vec![]);
        time.overruns.push_back(Duration::from_millis(102));
        let count = Count {
            now: Some(time.now.clone()),
            vsync: (place == Place::Mailbox).then_some(period),
            mailbox: place == Place::Mailbox,
            ..Count::default()
        };
        time.drawable = Some(count.drawable.clone());
        let mut world = world_moving(None, &count)?;
        world.apply(Event::Period(period))?;
        world.session.advance(1)?;
        simulate(world, time)?;
        let at = count.at.lock().unwrap();
        let periods: Vec<_> = at
            .iter()
            .map(|at| at.as_nanos() / period.as_nanos())
            .collect();
        ensure!(
            periods.windows(2).all(|pair| pair[0] != pair[1]),
            "an overdue deadline at place {} submitted twice in display period {periods:?}",
            place as usize
        );
    }
    Ok(())
}

#[test]
fn an_overdue_unpaced_deadline_skips_expired_submission_slots() {
    late_unpaced().unwrap();
}

// A window that presents nothing holds no texture: what a turn acquired and did
// not present is given back before the loop waits or sleeps. On a paced display,
// a still world shows its frame and rests through 120 redraws holding nothing
// and submitting nothing; an input then acquires again and shows one frame. A
// moving world covered, then minimised, just after an acquire holds nothing
// while it ticks unseen.

fn holds(seed: Option<Seed>) -> Check {
    let (p, ms) = (Duration::from_nanos(16_666_666), Duration::from_millis);
    let mut script: Vec<_> = (0..120).map(|i| (ms(500 + i), Event::Redraw)).collect();
    script.push((ms(1000), mark(0)));
    let at = (Place::Window, p);
    let (count, summary, holding) = on_display::<Marked<60>>(seed, STILL, at, script, ms(1500))?;
    let (rest, after) = (
        count.between(ms(500), ms(1000)),
        count.between(ms(1000), ms(1500)),
    );
    ensure!(
        holding.is_empty() && count.presented() > 0 && rest == 0 && summary.idle >= 120,
        "at rest after {} frames shown, {} waits began with a texture held (the first at {:?}), and {rest} frames were submitted in {} idle turns",
        count.presented(),
        holding.len(),
        holding.first(),
        summary.idle
    );
    let unheld = count.unheld.load(Ordering::SeqCst);
    ensure!(
        after == 1 && unheld == 0,
        "an input at rest showed {after} frames, {unheld} of all presented without a texture acquired before the turn"
    );
    let script = vec![
        (ms(300) + p / 2, Event::Visible(false)),
        (ms(500), Event::Visible(true)),
        (ms(700) + p / 2, zero()),
        (ms(900), Event::Size([544, 544], 1.0)),
    ];
    let args = DriftArgs::default();
    let (count, _, holding) = on_display::<Marked<60>>(seed, args, at, script, ms(1100))?;
    let unseen = count.between(ms(320), ms(500)) + count.between(ms(720), ms(900));
    ensure!(
        holding.is_empty() && unseen == 0 && count.between(ms(500), ms(700)) > 0,
        "covered and minimised after an acquire, {} waits began with a texture held (the first at {:?}), and {unseen} frames were submitted unseen",
        holding.len(),
        holding.first()
    );
    Ok(())
}

#[test]
fn a_window_that_presents_nothing_holds_no_texture() {
    holds(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_texture_held_across_a_wait_is_refused() {
    refused(
        holds(Some(Seed::HoldKept)),
        "waits began with a texture held",
    );
}

// A turn waits for the display before it reads input. In simulated time, on a
// display double at a frame latency of one, for tick rates 30 and 60 against
// displays at 60, 120 and 144 Hz, the time from an input's arrival to the
// present of the first frame that carries it is at most
// B = p * ceil(SECOND / (hz * p)), for a display period of p nanoseconds: the
// whole periods that cover the exact tick period, 10^9 / hz nanoseconds, which
// is not truncated. The bound, stated before the run: an input that arrives
// after the turn at r is read at the next; it is stamped with the tick after the
// last that turn r ran, which is due at most a tick period after r, and runs at
// the first turn from then; turns are a period apart. Inputs arrive from
// start-up, just before, at and just after every tick and display boundary. The
// fixture admits the n-th pointer event only n-th and the frame carries how many
// it admitted, so an input dropped is never shown and one stamped late shows a
// tick late. The old order (tick, encode, then wait for the display) presents
// each frame a period after it read input.

/// A moving `G` on a window of period `p`, with the n-th marked pointer event at
/// `arrivals[n]`: for each, the time from its arrival to the first present of a
/// frame that carries it.
fn latencies<G: Game<Args = DriftArgs>>(
    seed: Option<Seed>,
    p: Duration,
    arrivals: &[Duration],
) -> Result<Vec<Duration>, String> {
    let script = arrivals
        .iter()
        .enumerate()
        .map(|(n, at)| (*at, mark(n)))
        .collect();
    let at = (Place::Window, p);
    let (count, ..) = on_display::<G>(
        seed,
        DriftArgs::default(),
        at,
        script,
        Duration::from_secs(2),
    )?;
    let carried = count.carried.lock().unwrap();
    let mut out = vec![];
    for (n, at) in arrivals.iter().enumerate() {
        let shown = carried.iter().find(|(_, carried)| *carried > n as i64);
        let shown = shown.ok_or(format!("pointer event {n}, at {at:?}, was never shown"))?;
        let latency = shown.0.checked_sub(*at);
        out.push(latency.ok_or(format!("pointer event {n} was shown before it arrived"))?);
    }
    Ok(out)
}

/// The table, one row a rate and a display: the longest latency in display
/// periods, against the bound.
fn law(seed: Option<Seed>) -> Result<String, String> {
    const SECOND: u64 = 1_000_000_000;
    let last = 1_800_000_000;
    let (mut table, mut over) = (String::new(), vec![]);
    for (hz, rate) in (0..6).map(|i| ([30u64, 60][i / 3], [60u64, 120, 144][i % 3])) {
        let p = SECOND / rate;
        let bound = Duration::from_nanos(p * SECOND.div_ceil(hz * p));
        let ticks = (1..).map(|m| (m * SECOND).div_ceil(hz));
        let refreshes = (1..).map(|k| k * p);
        let boundaries = ticks
            .take_while(|t| *t < last)
            .chain(refreshes.take_while(|t| *t < last));
        let mut arrivals: Vec<u64> = boundaries
            .flat_map(|b| [b - 1, b, b + 1])
            .chain([0, 1])
            .collect();
        arrivals.sort();
        arrivals.dedup();
        let arrivals: Vec<Duration> = arrivals.into_iter().map(Duration::from_nanos).collect();
        let period = Duration::from_nanos(p);
        let got = match hz {
            30 => latencies::<Marked<30>>(seed, period, &arrivals)?,
            _ => latencies::<Marked<60>>(seed, period, &arrivals)?,
        };
        let (worst, most) = got
            .iter()
            .enumerate()
            .max_by_key(|(_, d)| **d)
            .map(|(i, d)| (i, *d))
            .unwrap();
        let ps = |d: Duration| d.as_secs_f64() * rate as f64;
        let later = got[1..].iter().max().copied().unwrap_or_default();
        let row = format!(
            "{hz} ticks/s at {rate} Hz: {} inputs, longest {:.3} periods ({:.3} ms, arrived at {:?}), after start-up {:?} under it, bound {:.3} (p + T {:.3})\n",
            got.len(),
            ps(most),
            most.as_secs_f64() * 1e3,
            arrivals[worst],
            bound.saturating_sub(later),
            ps(bound),
            1.0 + rate as f64 / hz as f64,
        );
        if most > bound {
            over.push(row.clone());
        }
        table += &row;
    }
    ensure!(over.is_empty(), "over the bound: {over:?}\n{table}");
    Ok(table)
}

#[test]
fn input_is_presented_within_a_display_period_and_a_tick_of_its_arrival() {
    eprintln!("{}", law(None).unwrap());
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_turn_that_waits_for_the_display_after_its_encode_is_refused() {
    let error = law(Some(Seed::WaitsAfterEncode)).expect_err("the old order was not refused");
    eprintln!("{error}");
    assert!(
        error.contains("over the bound"),
        "refused for another reason: {error}"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_host_that_stamps_input_a_tick_late_is_refused() {
    let error = law(Some(Seed::StampLate)).expect_err("a late stamp was not refused");
    eprintln!("{error}");
    assert!(
        error.contains("over the bound"),
        "refused for another reason: {error}"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_host_that_drops_input_is_refused() {
    let error = law(Some(Seed::InputDropped)).expect_err("dropped input was not refused");
    assert!(
        error.contains("pointer event 0, at 0ns, was never shown"),
        "refused for another reason: {error}"
    );
}

// 13 (of the fixes). Ordinary play keeps no growing record.

/// Ordinary play; `timing` is the seed: a world that keeps every frame's times.
fn record(timing: bool) -> Check {
    let count = Count::default();
    let mut world = world(DriftArgs::default(), None, Box::new(count.clone()))?;
    world.timing = timing;
    let summary = simulate(world, Simulated::new(Duration::from_millis(300), vec![]))?;
    ensure!(
        summary.frames > 5 && summary.times.is_empty(),
        "ordinary play kept {} frame times over {} frames",
        summary.times.len(),
        summary.frames
    );
    ensure!(
        count.asked.load(Ordering::SeqCst) == 0,
        "ordinary play had the display record its presents"
    );
    Ok(())
}

#[test]
fn ordinary_play_keeps_no_growing_record() {
    record(false).unwrap();
}

#[test]
fn seeded_play_that_keeps_every_frames_times_is_refused() {
    let error = record(true).expect_err("the seeded failure was not refused");
    assert!(
        error.contains("ordinary play kept"),
        "refused for another reason: {error}"
    );
}

// 14 (of the fixes). At rest the loop blocks: turns follow events, not time.

fn blocks(seed: Option<Seed>) -> Check {
    // The bound, stated before the run: at most one turn and one idle turn an
    // event, and four more to settle, whatever the time between them.
    for n in [15u64, 120] {
        // A redraw each millisecond from a second on, the world at rest by then.
        let redraw = |i| (Duration::from_millis(1000 + i), Event::Redraw);
        let time = Simulated::new(Duration::from_secs(2), (0..n).map(redraw).collect());
        let summary = simulate(world(STILL, seed, Box::new(Count::default()))?, time)?;
        let settled = summary.frames + 4;
        ensure!(
            summary.turns <= n + settled && summary.idle <= n + 4,
            "{n} events at rest took {} turns, {} idle",
            summary.turns,
            summary.idle
        );
    }
    Ok(())
}

#[test]
fn at_rest_the_loop_turns_once_an_event_at_two_workloads() {
    blocks(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_loop_that_polls_at_rest_is_refused() {
    refused(blocks(Some(Seed::PollsAtRest)), "events at rest took");
}

// 12 (of the fixes). A refused draw consumes nothing.

fn refused_draw(seed: Option<Seed>) -> Check {
    let mut world = world(STILL, seed, Box::new(Count::default()))?;
    let wrong = world.draw(2.0, false, &mut |_| ());
    ensure!(wrong.is_err(), "a draw at phase 2 was taken");
    world.draw(1.0, false, &mut |_| ()).map(drop)
}

#[test]
fn a_refused_draw_consumes_nothing() {
    refused_draw(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_draw_that_takes_before_it_checks_is_refused() {
    refused(refused_draw(Some(Seed::TakeBeforeCheck)), "never made");
}

// 9 (of the fixes). A world stops when nobody can reach it; the window outlives
// the surface.

fn unreachable(seed: Option<Seed>) -> Check {
    let (events, rx) = mpsc::channel::<Event>();
    drop(events);
    // Seeded, the world turns until the simulated time gives up on it.
    let mut world = world(DriftArgs::default(), seed, Box::new(Count::default()))?;
    let note = world.run_by(rx, Simulated::new(Duration::from_secs(10), vec![]));
    let turns = match &note {
        Note::Closed(summary) => summary.turns,
        _ => u64::MAX,
    };
    // The first turn waits for the display, and finds no sender there.
    ensure!(
        turns == 0,
        "a moving world whose senders were dropped turned {turns} times and ended with {note:?}"
    );
    Ok(())
}

#[test]
fn a_moving_world_ends_when_its_last_sender_is_dropped() {
    unreachable(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_world_that_ignores_a_closed_channel_is_refused() {
    refused(unreachable(Some(Seed::IgnoresDisconnect)), "ended");
}

/// Where and in what order things were dropped.
type Log = Arc<Mutex<Vec<String>>>;

struct Mark(&'static str, Log);

impl Drop for Mark {
    fn drop(&mut self) {
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        self.1
            .lock()
            .unwrap()
            .push(format!("{} on {thread}", self.0));
    }
}

/// How the main thread's side ends: by a panic while the world runs; after a
/// world whose display could not be made; or with a surface made again and never
/// taken.
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Panic,
    Unmade,
    Queued,
}

fn teardown(end: End, seed: Option<Seed>) -> Check {
    let log = Log::default();
    let (events, rx) = mpsc::channel();
    let (mut gpu, _, _, surfaces) = panel(Mark("surface", log.clone()), seed);
    let given = surfaces.clone();
    let world = std::thread::Builder::new()
        .name("world".into())
        .spawn(move || match end {
            End::Unmade => {
                let (ask, surface) = (Box::new(|_| {}), gpu.device().surface.take().unwrap());
                let renewal = Renewal {
                    ask,
                    surfaces: given,
                    seed,
                };
                drop(gpu);
                drop(
                    Gpu::<Panel<Mark>>::window(Err(("no device".into(), surface)), renewal)
                        .map(drop),
                );
            }
            _ => drop(world(STILL, None, Box::new(gpu)).unwrap().run(rx)),
        });
    let world = world.unwrap();
    let thread = std::thread::current().name().unwrap_or("?").to_string();
    let window = Mark("window", log.clone());
    let replacement = (end == End::Queued).then(|| Mark("replacement", log.clone()));
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let mut side = Side::new(events, Some(world), surfaces, window);
        side.seed = seed;
        if let Some(replacement) = replacement {
            side.close();
            side.renewed(Ok(replacement));
        }
        side.forward(Event::Redraw);
        panic!("the event side panics");
    }));
    ensure!(panicked.is_err(), "the event side did not panic");
    let log = log.lock().unwrap().clone();
    let mut want = vec![
        format!("surface on {thread}"),
        format!("window on {thread}"),
    ];
    if end == End::Queued {
        want.insert(1, format!("replacement on {thread}"));
    }
    ensure!(
        log == want,
        "after the {end:?} end, the drops were {log:?}, not {want:?}"
    );
    Ok(())
}

#[test]
fn a_panic_on_the_event_side_stops_and_joins_the_world_and_drops_the_surface_first() {
    teardown(End::Panic, None).unwrap();
}

#[test]
fn a_world_whose_display_was_not_made_gives_its_surface_back() {
    teardown(End::Unmade, None).unwrap();
}

#[test]
fn a_surface_made_again_and_never_taken_is_dropped_before_the_window() {
    teardown(End::Queued, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_event_side_that_does_not_join_is_refused() {
    refused(teardown(End::Panic, Some(Seed::NoJoin)), "the drops were");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_surface_dropped_where_its_display_was_not_made_is_refused() {
    refused(
        teardown(End::Unmade, Some(Seed::ConstructionDrops)),
        "the drops were",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_surface_never_taken_and_kept_past_the_window_is_refused() {
    refused(
        teardown(End::Queued, Some(Seed::QueuedKept)),
        "the drops were",
    );
}

// 8 (of the fixes). Pointer state on the main thread survives the platform.

fn pointer(seed: Option<Seed>) -> Check {
    let (events, rx) = mpsc::channel();
    let mut side = Side::new(events, None, shared::<()>(), ());
    side.seed = seed;
    let left = PointerButton::parse("MouseLeft").unwrap();
    side.moved([5.0, 6.0]);
    side.button(left, true, [5.0, 6.0]);
    side.focus(false);
    side.button(left, true, [7.0, 8.0]);
    side.moved([9.0, 10.0]);
    side.button(left, false, [9.0, 10.0]);
    drop(side);
    let got: Vec<Event> = rx.try_iter().collect();
    let at = |x, y, phase| Event::Pointer([x, y], phase);
    let button = |down| Event::Button(left, down);
    let want = vec![
        at(5.0, 6.0, PointerPhase::Move),
        at(5.0, 6.0, PointerPhase::Down),
        button(true),
        Event::Focus(false),
        at(7.0, 8.0, PointerPhase::Down),
        button(true),
        at(9.0, 10.0, PointerPhase::Move),
        at(9.0, 10.0, PointerPhase::Up),
        button(false),
        Event::Close,
    ];
    ensure!(
        got == want,
        "the main thread forwarded {got:?}, not {want:?}"
    );
    Ok(())
}

#[test]
fn hover_moves_are_forwarded_and_a_focus_loss_forgets_the_buttons_down() {
    pointer(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_focus_loss_that_keeps_the_buttons_down_is_refused() {
    refused(pointer(Some(Seed::FocusKeepsButtons)), "not");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_hover_moves_dropped_are_refused() {
    refused(pointer(Some(Seed::HoverDropped)), "not");
}

// A close asked for ends the loop at the world's summary: the notes before it (a
// surface asked for, surfaces given back as the world drops) do not end it.

fn closing(seed: Option<Seed>) -> Check {
    let (events, _rx) = mpsc::channel();
    let mut side = Side::new(events, None, shared::<()>(), ());
    side.seed = seed;
    ensure!(
        !side.close(),
        "a close was answered before the world closed"
    );
    for note in [Note::Renew, Note::Retired] {
        let (_, exit) = side.note(&note);
        ensure!(
            !exit,
            "after a close, {note:?} ended the loop before the world's summary"
        );
    }
    let (_, exit) = side.note(&Note::Closed(Summary::default()));
    ensure!(exit, "the world's summary did not end the loop");
    Ok(())
}

#[test]
fn after_a_close_only_the_worlds_summary_ends_the_loop() {
    closing(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_loop_ended_by_a_note_before_the_summary_is_refused() {
    refused(
        closing(Some(Seed::ClosesEarly)),
        "ended the loop before the world's summary",
    );
}

#[test]
fn early_size_refusal_in_spawn_drops_surface_on_main_thread_before_window() {
    let thread = std::thread::current().name().unwrap_or("?").to_string();
    for size in [Some([0.1, 0.1]), Some([10_000.0, 10_000.0])] {
        let log = Log::default();
        let window = Mark("window", log.clone());
        let surfaces = shared::<Mark>();
        let (_events, rx) = mpsc::channel();
        let renewal = Renewal {
            ask: Box::new(|_| {}),
            surfaces: surfaces.clone(),
            seed: None,
        };
        let handed = renewal.hold(Mark("surface", log.clone()));
        let display = move |_| {
            let (_surface, _renewal) = handed.take();
            Err("display must not run on invalid size".into())
        };
        let command = exact_game_native::Command {
            held: true,
            window: true,
            size,
            ..Default::default()
        };
        let spawned = exact_game_native::spawn(drift(STILL), &command, display, rx, None, |_| {});
        assert!(spawned.is_err(), "size {size:?} should be refused");
        drop(surfaces);
        drop(window);
        let got = log.lock().unwrap().clone();
        let want = vec![
            format!("surface on {thread}"),
            format!("window on {thread}"),
        ];
        assert_eq!(got, want, "size {size:?} dropped in wrong order or thread");
    }
}

#[cfg(debug_assertions)]
#[test]
fn early_world_thread_failure_before_display_retires_surface_to_main_thread() {
    struct PanickingSetup;
    impl Game for PanickingSetup {
        type Args = ();
        fn registration() -> exact_game_core::Registration {
            exact_game_core::Registration::new()
        }
        fn setup(_: &mut exact_game_core::World, _: &()) {
            panic!("early construction failure");
        }
        fn tick(_: &mut exact_game_core::World, _: &exact_game_core::Input, _: &()) {}
    }

    let thread = std::thread::current().name().unwrap_or("?").to_string();
    let log = Log::default();
    let window = Mark("window", log.clone());
    let surfaces = shared::<Mark>();
    let (events, rx) = mpsc::channel();
    let (notes, note_rx) = mpsc::channel();
    let renewal = Renewal {
        ask: Box::new(|_| {}),
        surfaces: surfaces.clone(),
        seed: None,
    };
    let handed = renewal.hold(Mark("surface", log.clone()));
    let display = move |_| {
        let (_surface, _renewal) = handed.take();
        Err("display should not run after early world failure".into())
    };
    let options = exact_game_native::Options {
        title: "early failure",
        start: exact_game_native::Start::<PanickingSetup>::new(
            exact_game_core::Identity::default(),
            (),
        ),
        bindings: None,
        size: [64.0, 64.0],
    };
    let command = exact_game_native::Command {
        held: true,
        window: true,
        seed: Some(Seed::HeldMakesTwice),
        ..Default::default()
    };
    let world = exact_game_native::spawn(options, &command, display, rx, None, move |n| {
        drop(notes.send(n));
    })
    .unwrap();
    let side = Side::new(events, Some(world), surfaces, window);
    let stopped = note_rx.recv().unwrap();
    assert!(
        matches!(stopped, Note::Stopped(_)),
        "expected Stopped, got {stopped:?}"
    );
    drop(side);
    let got = log.lock().unwrap().clone();
    let want = vec![
        format!("surface on {thread}"),
        format!("window on {thread}"),
    ];
    assert_eq!(got, want, "surface dropped on world thread or after window");
}

#[test]
fn suspension_forgets_held_buttons_like_focus_loss() {
    let (events, rx) = mpsc::channel();
    let mut side = Side::new(events, None, shared::<()>(), ());
    let left = PointerButton::parse("MouseLeft").unwrap();
    side.button(left, true, [5.0, 6.0]);
    side.suspend(true);
    side.suspend(false);
    side.button(left, true, [7.0, 8.0]);
    side.button(left, false, [9.0, 10.0]);
    drop(side);
    let got: Vec<Event> = rx.try_iter().collect();
    let at = |x, y, phase| Event::Pointer([x, y], phase);
    let button = |down| Event::Button(left, down);
    let want = vec![
        at(5.0, 6.0, PointerPhase::Down),
        button(true),
        Event::Suspend(true),
        Event::Suspend(false),
        at(7.0, 8.0, PointerPhase::Down),
        button(true),
        at(9.0, 10.0, PointerPhase::Up),
        button(false),
        Event::Close,
    ];
    assert_eq!(got, want);
}
