use super::{period_from_millihertz, MonitorState};
use std::cell::{Cell, RefCell};
use std::time::Duration;

#[test]
fn destruction_closes_the_world_and_a_late_renewal_makes_no_surface() {
    use super::{shared, window_close, Event, Note, On, Side};
    let surfaces = shared();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut side = Side::new(tx, None, surfaces.clone(), ());
    assert_eq!(window_close(&On::RedrawRequested, Some(&mut side)), None);
    assert!(side.surface_note(Note::Renew, |_| Ok(1)).is_none());
    assert_eq!(surfaces.lock().unwrap().made.take(), Some(Ok(1)));
    assert_eq!(rx.try_recv(), Ok(Event::Redraw));

    assert_eq!(window_close(&On::Destroyed, Some(&mut side)), Some(false));
    assert_eq!(rx.try_recv(), Ok(Event::Close));
    assert!(side
        .surface_note(Note::Renew, |_| panic!("made a surface after close"))
        .is_none());
    assert!(surfaces.lock().unwrap().made.is_none());
    assert!(rx.try_recv().is_err());
}

fn accepts_refresh(convert: impl Fn(Option<u32>) -> Option<Duration>) {
    assert_eq!(convert(None), None);
    assert_eq!(convert(Some(0)), None);
    assert_eq!(
        convert(Some(60_000)),
        Some(Duration::from_nanos(16_666_666))
    );
}

#[test]
fn a_zero_refresh_is_unavailable() {
    accepts_refresh(period_from_millihertz);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_zero_refresh_clamped_to_one_millihertz_is_refused() {
    let seeded = |refresh: Option<u32>| {
        refresh.map(|refresh| Duration::from_nanos(1_000_000_000_000 / u64::from(refresh.max(1))))
    };
    assert!(std::panic::catch_unwind(|| accepts_refresh(seeded)).is_err());
}

struct Monitor {
    identity: Cell<u8>,
    period: Cell<Duration>,
    reads: Cell<usize>,
    forwarded: RefCell<Vec<Duration>>,
}

fn wake(state: &mut MonitorState<u8>, monitor: &Monitor, refresh: bool) {
    let identity = Some(monitor.identity.get());
    if refresh {
        state.refresh(
            identity,
            |_| {
                monitor.reads.set(monitor.reads.get() + 1);
                Some(monitor.period.get())
            },
            |period| monitor.forwarded.borrow_mut().push(period),
        );
    } else {
        state.about_to_wait(
            identity,
            |_| {
                monitor.reads.set(monitor.reads.get() + 1);
                Some(monitor.period.get())
            },
            |period| monitor.forwarded.borrow_mut().push(period),
        );
    }
}

fn accepts_monitor(query_every_wake: bool) {
    let (fast, slow) = (
        Duration::from_nanos(8_333_333),
        Duration::from_nanos(16_666_666),
    );
    for wakes in [8, 64] {
        let monitor = Monitor {
            identity: Cell::new(1),
            period: Cell::new(fast),
            reads: Cell::new(0),
            forwarded: RefCell::new(vec![]),
        };
        let mut state = MonitorState::default();
        wake(&mut state, &monitor, true);
        monitor.reads.set(0);
        monitor.forwarded.borrow_mut().clear();
        for _ in 0..wakes {
            wake(&mut state, &monitor, query_every_wake);
        }
        assert_eq!(monitor.reads.get(), 0, "{wakes} unchanged wakes");
        monitor.identity.set(2);
        monitor.period.set(slow);
        wake(&mut state, &monitor, query_every_wake);
        assert_eq!(monitor.reads.get(), 1, "identity change after {wakes}");
        assert_eq!(monitor.forwarded.borrow().as_slice(), [slow]);
    }
}

#[test]
fn unchanged_wakes_read_no_period_and_an_identity_change_reaches_pacing() {
    accepts_monitor(false);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_monitor_period_queried_on_every_wake_is_refused() {
    assert!(std::panic::catch_unwind(|| accepts_monitor(true)).is_err());
}

#[test]
fn the_event_loop_wake_calls_the_counted_monitor_path() {
    let source = include_str!("../window.rs");
    assert!(source.contains(
        "fn about_to_wait(&mut self, _: &ActiveEventLoop) {\n        self.follow_monitor(false);"
    ));
}
