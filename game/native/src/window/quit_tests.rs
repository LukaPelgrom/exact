//! An application quit ends the process when `App::exiting` returns, so `quit`
//! there is the last chance for the world to write its store.
use super::{
    before_cleanup, quit, quit_channel, shared, telling, window_close, Event, Note, On, Side, Stop,
};
use crate::world::Summary;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

#[test]
fn only_a_mac_game_with_a_store_needs_a_quit_channel() {
    use exact_game_web_fixture::{Args, Drift, IDENTITY};

    let start = crate::Start::<Drift>::new(IDENTITY, Args::default());
    assert!(quit_channel(&start).is_none());
    assert_eq!(
        quit_channel(&start.store("saves")).is_some(),
        cfg!(target_os = "macos")
    );
}

/// A window's side and a thread that stands in for its world.
struct Run {
    side: Side<(), u8>,
    /// Lets the store's write end: true writes it, false refuses it.
    allow: Sender<bool>,
    last: Receiver<bool>,
    stop: Arc<Stop>,
    /// The notes the loop was sent.
    notes: Receiver<Note>,
    /// Gives the events taken before the close, and the events left.
    world: JoinHandle<(Vec<Event>, Receiver<Event>)>,
}

/// The thread takes events until a close, writes its store once allowed (a
/// slow store), and tells how it ended through `telling`, as a world's does.
fn run(writes: &Arc<AtomicUsize>) -> Run {
    let ((tx, events), (allow, store), (end, last)) = (channel(), channel(), channel());
    let (to_loop, notes) = channel();
    let stop = Arc::<Stop>::default();
    let tell = telling(stop.clone(), Some(end), move |note| {
        drop(to_loop.send(note))
    });
    let writes = writes.clone();
    let world = std::thread::spawn(move || {
        let before = events.iter().take_while(|e| *e != Event::Close).collect();
        let wrote = store.recv().unwrap_or(false);
        if wrote {
            writes.fetch_add(1, Ordering::SeqCst);
        }
        tell(Ok(match wrote {
            true => Note::Closed(Summary::default()),
            false => Note::Stopped("the store refused the write".into()),
        }));
        (before, events)
    });
    let side = Side::new(tx, None, shared(), ());
    Run {
        side,
        allow,
        last,
        stop,
        notes,
        world,
    }
}

/// What the loop's exit handler calls.
type Quit =
    fn(Option<&mut Side<(), u8>>, Option<&Receiver<bool>>, &Stop, Duration) -> Result<(), String>;
type Close = fn(&On, Option<&mut Side<(), u8>>) -> Option<bool>;

fn accepts_quit(quit: Quit) {
    let bound = Duration::from_secs(30);
    let writes = Arc::new(AtomicUsize::new(0));
    let closed = Note::Closed(Summary::default());

    // A quit after the window's close returns once the store is written. It
    // has taken the world's last note, and has sent no second close.
    let mut run = run(&writes);
    run.side.forward(Event::Key("KeyD".into(), true));
    let destroyed = window_close(&On::Destroyed, Some(&mut run.side));
    assert_eq!(destroyed, Some(false));
    run.allow.send(true).unwrap();
    assert_eq!(
        quit(Some(&mut run.side), Some(&run.last), &run.stop, bound),
        Ok(())
    );
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    let (before, left) = run.world.join().unwrap();
    assert_eq!(run.last.try_recv(), Err(TryRecvError::Disconnected));
    assert_eq!(run.notes.try_recv(), Ok(closed.clone()));
    assert_eq!(before, [Event::Key("KeyD".into(), true)]);
    assert_eq!(left.try_recv(), Err(TryRecvError::Empty));

    // A quit with no close before it asks for one, and the world writes only
    // after that. A refused write fails the run with nothing more to show.
    for wrote in [false, true] {
        let mut run = self::run(&writes);
        run.allow.send(wrote).unwrap();
        let ended = quit(Some(&mut run.side), Some(&run.last), &run.stop, bound);
        assert_eq!(ended, wrote.then_some(()).ok_or(String::new()));
        assert_eq!(writes.load(Ordering::SeqCst), 1 + usize::from(wrote));
        let (before, left) = run.world.join().unwrap();
        assert!(before.is_empty());
        assert_eq!(left.try_recv(), Err(TryRecvError::Empty));
    }

    // A world that does not end is not waited for past the bound.
    let mut run = self::run(&writes);
    let brief = Duration::from_millis(1);
    let refusal = quit(Some(&mut run.side), Some(&run.last), &run.stop, brief).unwrap_err();
    assert!(
        refusal.contains("did not close within 0.001 s"),
        "{refusal}"
    );
    run.allow.send(false).unwrap();
    run.world.join().unwrap();

    // A world's thread that ended without a last note is not waited for.
    let (tx, _) = channel();
    let mut side = Side::new(tx, None, shared(), ());
    let last = channel().1;
    let refusal = quit(Some(&mut side), Some(&last), &Stop::default(), bound).unwrap_err();
    assert!(refusal.contains("ended without a last note"), "{refusal}");
    assert_eq!(writes.load(Ordering::SeqCst), 2);
}

#[test]
fn a_quit_waits_for_the_worlds_store_and_no_longer_than_its_bound() {
    accepts_quit(quit);
}

/// The host before `quit`: the window's destruction asked the world to
/// close, and the process ended with status 0 without waiting for it.
#[test]
fn seeded_quit_that_does_not_wait_for_the_world_is_refused() {
    let seeded: Quit = |_, _, _, _| Ok(());
    assert!(std::panic::catch_unwind(|| accepts_quit(seeded)).is_err());
}

/// A window's side whose world stopped with an error and told it as a
/// world's thread does. `taken` is whether the loop has taken the note.
struct Stopped {
    side: Side<(), u8>,
    stop: Arc<Stop>,
    /// The store's channel, which holds the stop.
    last: Receiver<bool>,
    /// The events the side sent its world.
    events: Receiver<Event>,
}

fn stopped(taken: bool) -> Stopped {
    let ((tx, events), (to_loop, notes), (end, last)) = (channel(), channel(), channel());
    let stop = Arc::<Stop>::default();
    let tell = telling(stop.clone(), Some(end), move |note| {
        drop(to_loop.send(note))
    });
    tell(Ok(Note::Stopped("a panic".into())));
    let mut side = Side::new(tx, None, shared(), ());
    if taken {
        let shown = side.note(&notes.recv().unwrap());
        assert_eq!(shown, (Some("stopped: a panic".into()), false));
    }
    Stopped {
        side,
        stop,
        last,
        events,
    }
}

/// A stopped world fails its run. After a window close `run_app` returns and
/// the run is reported. On an application quit only the loop's exit handler
/// can report it, and that handler returns early once the loop was asked to
/// exit. No case here waits, so the bound is short.
fn accepts_stopped_quit(quit: Quit, close: Close) {
    let bound = Duration::from_millis(10);
    let mut run = stopped(true);
    let closed = close(&On::CloseRequested, Some(&mut run.side));
    assert_eq!(closed, Some(true));

    // A terminating application destroys the window before the exit handler
    // runs. The game has no store.
    let mut run = stopped(true);
    let destroyed = close(&On::Destroyed, Some(&mut run.side));
    let exits = Some(!cfg!(target_os = "macos"));
    assert_eq!(destroyed, exits, "a destroyed window");
    let ended = quit(Some(&mut run.side), None, &run.stop, bound);
    assert_eq!(ended, Err(String::new()), "no store");

    // The quit can arrive before the loop has taken the world's note.
    let mut run = stopped(false);
    let ended = quit(Some(&mut run.side), None, &run.stop, bound);
    assert_eq!(ended, Err(String::new()), "a note not yet taken");

    // With a store the stop alone fails the quit: it asks the world for no
    // close and does not read the store's channel.
    for taken in [true, false] {
        let mut run = stopped(taken);
        let ended = quit(Some(&mut run.side), Some(&run.last), &run.stop, bound);
        assert_eq!(ended, Err(String::new()));
        assert_eq!(run.last.try_recv(), Ok(false), "a store");
        assert_eq!(run.events.try_recv(), Err(TryRecvError::Empty));
    }

    // A running world with no store is not waited for, and its quit succeeds.
    let (tx, events) = channel();
    let mut side = Side::new(tx, None, shared(), ());
    let running = Stop::default();
    assert_eq!(quit(Some(&mut side), None, &running, bound), Ok(()));
    assert_eq!(events.try_recv(), Err(TryRecvError::Empty));
}

#[test]
fn a_quit_of_a_stopped_world_fails_as_its_window_close_does() {
    accepts_stopped_quit(quit, window_close);
}

fn refuses_stopped_quit(quit: Quit, close: Close, at: &str) {
    let refused = std::panic::catch_unwind(|| accepts_stopped_quit(quit, close)).unwrap_err();
    let message = refused.downcast_ref::<String>().expect("an assertion");
    assert!(message.contains(at), "{message}");
}

/// The host before: the exit handler returned at once for a game with no
/// store, and the process ended with status 0.
#[test]
fn seeded_quit_that_passes_a_stopped_world_with_no_store_is_refused() {
    let seeded: Quit = |side, last, stopped, wait| match last {
        Some(_) => quit(side, last, stopped, wait),
        None => Ok(()),
    };
    refuses_stopped_quit(seeded, window_close, "no store");
}

/// A quit that reads the stop only from the notes the loop has taken.
#[test]
fn seeded_quit_that_misses_a_stop_the_loop_has_not_taken_is_refused() {
    let seeded: Quit = |side, last, _, wait| {
        let taken = Stop {
            failed: AtomicBool::new(side.as_ref().is_some_and(|side| side.state.0)),
            ..Stop::default()
        };
        quit(side, last, &taken, wait)
    };
    refuses_stopped_quit(seeded, window_close, "a note not yet taken");
}

/// A quit that reads the store's channel for a world that has already stopped.
#[test]
fn seeded_quit_that_reads_a_stopped_worlds_store_is_refused() {
    let seeded: Quit = |side, last, stopped, wait| match last {
        Some(_) => quit(side, last, &Stop::default(), wait),
        None => quit(side, last, stopped, wait),
    };
    refuses_stopped_quit(seeded, window_close, "a store");
}

/// The host before: the destroyed window of a stopped world asked the loop to
/// exit, so the exit handler returned early.
#[cfg(target_os = "macos")]
#[test]
fn seeded_destruction_that_exits_the_loop_of_a_stopped_world_is_refused() {
    let seeded: Close = |event, side| {
        matches!(event, On::CloseRequested | On::Destroyed).then(|| side.is_none_or(Side::close))
    };
    refuses_stopped_quit(quit, seeded, "a destroyed window");
}

/// `App` handles the loop's exit, and its handler calls `quit`. `Both`
/// forwards it (`both_forwards_every_application_handler_method_implemented_by_app`).
#[test]
fn the_apps_exit_handler_calls_quit() {
    let app = include_str!("../window.rs")
        .split_once("ApplicationHandler<Note> for App<E, G> {")
        .expect("App ApplicationHandler impl")
        .1
        .split_once("\n}\n")
        .expect("end of App impl")
        .0;
    let exiting = app.split_once("fn exiting(").expect("App::exiting").1;
    let body = exiting.split("\n    fn ").next().unwrap();
    assert!(body.contains("quit("), "App::exiting does not call quit");
}

/// A failed frame stops the world. Observe a quit as the display is dropped,
/// before the thread can send its final note to the window.
fn check_quit_during_cleanup(mark_before_drop: bool) {
    use crate::{Command, Display, Options, Shown, Start};
    use exact_game_web_fixture::{Args, Drift, IDENTITY};

    struct FailingDisplay {
        stop: Arc<Stop>,
        result: Sender<Result<(), String>>,
    }
    impl Display for FailingDisplay {
        fn compiles_source(&self) -> bool {
            true
        }
        fn show(&mut self, _: exact_gpu_device::Frame, _: bool) -> Result<Shown, String> {
            Err("frame refused".into())
        }
        fn resize(&mut self, _: [u32; 2]) -> Result<(), String> {
            Ok(())
        }
        fn paced(&self) -> bool {
            false
        }
        fn describe(&self) -> String {
            "failing display".into()
        }
    }
    impl Drop for FailingDisplay {
        fn drop(&mut self) {
            let (tx, _events) = channel();
            let mut side = Side::<(), ()>::new(tx, None, shared(), ());
            let result = quit(Some(&mut side), None, &self.stop, Duration::ZERO);
            let _ = self.result.send(result);
        }
    }

    let options = Options {
        title: "Drift",
        start: Start::<Drift>::new(IDENTITY, Args::default()),
        bindings: None,
        size: [64.; 2],
    };
    let stop = Arc::<Stop>::default();
    let (result, observed) = channel();
    let display = FailingDisplay {
        stop: stop.clone(),
        result,
    };
    let (tx, events) = channel();
    let (send, notes) = channel();
    let tell = telling(stop.clone(), None, move |note| drop(send.send(note)));
    let mark = before_cleanup(&stop);
    let thread = crate::spawn_by::<Drift, ()>(
        options,
        &Command::default(),
        move |_, _| Ok(Box::new(display)),
        events,
        None,
        tell,
        move || {
            if mark_before_drop {
                mark();
            }
        },
        None,
        None,
    )
    .unwrap();
    let result = observed.recv_timeout(Duration::from_secs(30));
    drop(tx);
    thread.join().unwrap();
    assert_eq!(notes.try_recv(), Ok(Note::Stopped("frame refused".into())));
    assert_eq!(
        result.unwrap(),
        Err(String::new()),
        "quit during display cleanup"
    );
}

#[test]
fn a_quit_fails_before_the_world_releases_its_display() {
    check_quit_during_cleanup(true);
}

#[test]
#[should_panic(expected = "quit during display cleanup")]
fn seeded_stop_reported_only_after_cleanup_is_refused() {
    check_quit_during_cleanup(false);
}
