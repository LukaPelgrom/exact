//! A signal ends the process, so each case runs in a child: this test binary
//! again, which runs worlds with a store offscreen, one of which signals its
//! own process from a tick.
use super::{first, hangup_ignored, saved, Slot, Watched};
use crate::{live_world, offscreen_by, run_saving_on_signals, Command, Display, Options, Start};
use exact_game_core::{Game, Input, Present, Read, Registration, Settings, Sim, ViewTick, World};
use exact_game_session::Unread;
use exact_game_web_fixture::{Args, Drift, IDENTITY};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// The case, the signal's name and the store's directory, given to the child.
const CHILD: &str = "EXACT_GAME_SIGNAL_CHILD";
/// The tick that signals: the watch starts before the world does.
const AT: u64 = 2;
/// How a child whose own handler took SIGTERM exits.
const HANDLED: i32 = 7;

/// Drift, signalling its own process at tick `AT` with the signal `CHILD` names.
struct Signalling;

impl Game for Signalling {
    type Args = Args;
    fn registration() -> Registration {
        Drift::registration()
    }
    fn setup(w: &mut World, args: &Args) {
        Drift::setup(w, args)
    }
    fn tick(w: &mut World, input: &Input, args: &Args) {
        if w.tick().0 == AT {
            let child = std::env::var(CHILD).unwrap();
            let mut parts = child.split(' ');
            let (case, name) = (parts.next().unwrap(), parts.next().unwrap());
            // The handler has run for the first signal when `raise` returns.
            let pair = match case {
                "twice" => Some([SIGHUP, SIGHUP]),
                "mixed" => Some([SIGTERM, SIGHUP]),
                "forced" => Some([SIGHUP, SIGTERM]),
                _ => None,
            };
            if let Some(signals) = pair {
                for signal in signals {
                    signal_hook::low_level::raise(signal).unwrap();
                }
            } else {
                let pid = std::process::id().to_string();
                let mut kill = std::process::Command::new("kill");
                assert!(kill.args(["-s", name, &pid]).status().unwrap().success());
            }
        }
        Drift::tick(w, input, args)
    }
    fn present(w: &Read, p: &mut Present, settings: &Settings) {
        Drift::present(w, p, settings)
    }
    fn view(w: &Read, v: &mut ViewTick) {
        Drift::view(w, v)
    }
}

/// A store's directory, removed however the test ends.
struct Store(PathBuf);

impl Store {
    fn new(case: &str, signal: &str) -> Store {
        let path = format!("exact-game-signal-{}-{case}-{signal}", std::process::id());
        let store = Store(std::env::temp_dir().join(path));
        let _ = std::fs::remove_dir_all(&store.0);
        std::fs::create_dir(&store.0).unwrap();
        store
    }

    /// The store of a run before the signalled one.
    fn first(&self) -> PathBuf {
        self.0.with_extension("first")
    }

    /// The tick the store reopens at.
    fn reopened(path: &Path) -> u64 {
        let game = options::<Drift>(path);
        let world = live_world(&game, Box::new(()), game.size, 1.0, None).unwrap();
        world.sim().tick().0
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_dir_all(self.first());
    }
}

fn options<G: Game<Args = Args>>(store: &Path) -> Options<G> {
    Options {
        title: "signals",
        start: Start::new(IDENTITY, Args::default()).store(store),
        bindings: None,
        size: [64.0; 2],
    }
}

/// An offscreen run on a unit display, closed after `seconds` or never.
fn offscreen<G: Game<Args = Args>>(
    options: Options<G>,
    seconds: Option<f64>,
) -> Result<(), String> {
    let display = |_| Ok(Box::new(()) as Box<dyn Display>);
    let command = Command {
        offscreen: true,
        seconds,
        ..Command::default()
    };
    offscreen_by(options, command, Instant::now(), display)
}

/// The signalling world under the entry, which only the signal ends.
fn watched(store: &Path) -> ! {
    run_saving_on_signals(options::<Signalling>(store), |options| {
        crate::ended(offscreen(options, None))
    })
}

/// The child's case, if this process is a child.
fn child() -> Option<(String, PathBuf)> {
    let child = std::env::var(CHILD).ok()?;
    if let Some(request) = child.strip_prefix("default ") {
        // Exec resets a caught signal to its default action. It would
        // preserve an ignored SIGHUP inherited from the test runner.
        signal_hook::flag::register(SIGHUP, Arc::new(AtomicBool::new(false))).unwrap();
        assert!(!hangup_ignored().unwrap());
        let error = std::process::Command::new(std::env::current_exe().unwrap())
            .args(std::env::args_os().skip(1))
            .env(CHILD, request)
            .exec();
        panic!("could not restart with default SIGHUP: {error}");
    }
    let mut parts = child.splitn(3, ' ');
    let case = parts.next().unwrap().to_owned();
    Some((case, parts.nth(1).unwrap().into()))
}

fn run_child(case: &str, store: &Path) -> ! {
    match case {
        "watched" | "twice" | "mixed" | "forced" => watched(store),
        "ignored" => {
            assert!(hangup_ignored().unwrap(), "SIGHUP did not read as ignored");
            run_saving_on_signals(options::<Signalling>(store), |options| {
                crate::ended(offscreen(options, Some(0.3)))
            })
        }
        "after" => {
            offscreen(options::<Drift>(&store.with_extension("first")), Some(0.3)).unwrap();
            watched(store)
        }
        "cleanup" => run_saving_on_signals(options::<Drift>(store), |mut game| {
            let first = Options {
                start: game.start.clone().store(store.with_extension("first")),
                bindings: None,
                ..game
            };
            offscreen(first, Some(0.3)).unwrap();
            game.start = game.start.consumer(|_, _| {
                let cleanup = SignalDuringCleanup;
                Box::new(move |_: &Sim, _: Unread<'_>| {
                    let _ = &cleanup;
                })
            });
            crate::ended(offscreen(game, Some(0.3)))
        }),
        "ordinary" => {
            let ended = offscreen(options::<Signalling>(store), None);
            panic!("the run returned: {ended:?}")
        }
        "handler" => {
            let taken = Arc::new(AtomicBool::new(false));
            signal_hook::flag::register(SIGTERM, taken.clone()).unwrap();
            offscreen(options::<Drift>(store), Some(0.3)).unwrap();
            signal_hook::low_level::raise(SIGTERM).unwrap();
            let limit = Instant::now() + Duration::from_secs(5);
            while !taken.load(Ordering::SeqCst) {
                assert!(Instant::now() < limit, "the handler never ran");
                std::thread::sleep(Duration::from_millis(10));
            }
            std::process::exit(HANDLED)
        }
        "files" => {
            let mut open = Vec::new();
            while let Ok(file) = std::fs::File::open("/dev/null") {
                open.push(file);
            }
            watched(store)
        }
        _ => unreachable!("{case}"),
    }
}

/// Runs `case` of `test` in a child, with no more than 64 open files for
/// `files`. Returns its status and standard error.
fn spawn(test: &str, case: &str, signal: &str, store: &Path) -> (ExitStatus, String) {
    let name = format!("signals::tests::{test}");
    let exe = std::env::current_exe().unwrap();
    let mut command = std::process::Command::new("sh");
    let script = match case {
        "files" => r#"ulimit -n 64 && exec "$0" "$@""#,
        // As `nohup` does: a signal ignored before exec stays ignored.
        "ignored" => r#"trap '' HUP && exec "$0" "$@""#,
        _ => r#"exec "$0" "$@""#,
    };
    command.args(["-c", script]).arg(exe);
    let mut child = command
        .args(["--exact", &name, "--nocapture"])
        .env(CHILD, format!("{case} {signal} {}", store.display()))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // A child that ignores the signal would never end.
    let limit = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > limit {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("{case} with SIG{signal} did not end within 30 s");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut log = String::new();
    std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut log).unwrap();
    (status, log)
}

#[test]
fn a_signal_saves_a_watched_world_and_then_ends_the_process_by_that_signal() {
    if let Some((case, store)) = child() {
        assert!(!hangup_ignored().unwrap());
        run_child(&case, &store);
    }
    let test = "a_signal_saves_a_watched_world_and_then_ends_the_process_by_that_signal";
    for (case, signal, number) in [
        ("watched", "TERM", SIGTERM),
        ("watched", "INT", SIGINT),
        ("watched", "HUP", SIGHUP),
        ("twice", "HUP", SIGHUP),
        ("mixed", "TERM", SIGTERM),
        ("forced", "TERM", SIGTERM),
    ] {
        let store = Store::new(case, signal);
        let (status, log) = spawn(test, &format!("default {case}"), signal, &store.0);
        assert_eq!(
            status.signal(),
            Some(number),
            "{case} SIG{signal}: {status}\n{log}"
        );
        let tick = Store::reopened(&store.0);
        if case == "forced" {
            assert_eq!(tick, 0, "SIGTERM should interrupt the SIGHUP save\n{log}");
        } else {
            assert!(
                tick >= AT,
                "{case} SIG{signal} left the store at tick {tick}\n{log}"
            );
        }
    }
}

/// Under `nohup` the entry leaves SIGHUP ignored, so the run goes on.
#[test]
fn an_ignored_sighup_stays_ignored() {
    if let Some((case, store)) = child() {
        run_child(&case, &store);
    }
    let store = Store::new("ignored", "HUP");
    let test = "an_ignored_sighup_stays_ignored";
    let (status, log) = spawn(test, "ignored", "HUP", &store.0);
    assert_eq!(status.code(), Some(0), "{status}\n{log}");
    let tick = Store::reopened(&store.0);
    assert!(tick > AT, "the run stopped at tick {tick}\n{log}");
}

#[test]
fn a_pending_sigterm_or_sigint_came_before_a_pending_sighup() {
    assert_eq!(first([SIGHUP, SIGTERM].into_iter()), Some(SIGTERM));
    assert_eq!(first([SIGHUP, SIGINT].into_iter()), Some(SIGINT));
    assert_eq!(first([SIGHUP].into_iter()), Some(SIGHUP));
    assert_eq!(first(std::iter::empty()), None);
}

/// An ordinary run before the entry leaves the signals as it found them, so
/// the watched world after it still saves.
#[test]
fn a_run_before_the_entry_leaves_the_signals_to_it() {
    if let Some((case, store)) = child() {
        run_child(&case, &store);
    }
    let store = Store::new("after", "TERM");
    let (status, log) = spawn(
        "a_run_before_the_entry_leaves_the_signals_to_it",
        "after",
        "TERM",
        &store.0,
    );
    assert_eq!(status.signal(), Some(15), "{status}\n{log}");
    assert!(
        Store::reopened(&store.first()) > 0,
        "the timed run did not save\n{log}"
    );
    let tick = Store::reopened(&store.0);
    assert!(
        tick >= AT,
        "SIGTERM left the second store at tick {tick}\n{log}"
    );
}

/// Hold the second world in teardown until the signal ends the child.
struct SignalDuringCleanup;

impl Drop for SignalDuringCleanup {
    fn drop(&mut self) {
        signal_hook::low_level::raise(SIGTERM).unwrap();
        loop {
            std::thread::park();
        }
    }
}

#[test]
fn a_signal_during_the_second_worlds_cleanup_sees_its_save() {
    if let Some((case, store)) = child() {
        run_child(&case, &store);
    }
    let store = Store::new("cleanup", "TERM");
    let (status, log) = spawn(
        "a_signal_during_the_second_worlds_cleanup_sees_its_save",
        "cleanup",
        "TERM",
        &store.0,
    );
    assert_eq!(status.signal(), Some(SIGTERM), "{status}\n{log}");
    assert!(Store::reopened(&store.first()) > 0, "first world\n{log}");
    assert!(Store::reopened(&store.0) > 0, "second world\n{log}");
}

#[test]
fn sigint_in_a_returning_consumer_preserves_the_save_result() {
    struct Interrupt;
    impl Drop for Interrupt {
        fn drop(&mut self) {
            signal_hook::low_level::raise(SIGINT).unwrap();
        }
    }

    if let Some((_, store)) = child() {
        let mut game = options::<Drift>(&store);
        game.start = game.start.consumer(|_, _| {
            let (case, store) = child().unwrap();
            if case == "refused" {
                // Move the open directory so the final write fails even as root.
                std::fs::rename(&store, store.with_extension("moved")).unwrap();
            }
            let interrupt = Interrupt;
            Box::new(move |_: &Sim, _: Unread<'_>| {
                let _ = &interrupt;
            })
        });
        run_saving_on_signals(game, |game| crate::ended(offscreen(game, Some(0.3))));
    }

    let test = "sigint_in_a_returning_consumer_preserves_the_save_result";
    for case in ["saved", "refused"] {
        let store = Store::new(case, "INT");
        let path = store.0.join("store");
        let (status, log) = spawn(test, case, "INT", &path);
        if case == "refused" {
            assert_eq!(status.code(), Some(1), "{status}\n{log}");
            assert!(log.contains("E0741"), "{log}");
            assert_eq!(Store::reopened(&path.with_extension("moved")), 0, "{log}");
        } else {
            assert_eq!(status.signal(), Some(SIGINT), "{status}\n{log}");
            assert!(Store::reopened(&path) > 0, "{log}");
        }
    }
}

#[test]
fn sigint_after_settlement_overrides_the_callback_status() {
    if let Some((failed, store)) = child() {
        run_saving_on_signals(options::<Drift>(&store), |game| {
            let run = |name: &str| {
                let mut start = game.start.clone().store(store.join(name));
                if name == failed {
                    start = start.consumer(|_, _| {
                        let (failed, store) = child().unwrap();
                        std::fs::rename(store.join(failed), store.join("moved")).unwrap();
                        Box::new(|_: &Sim, _: Unread<'_>| {})
                    });
                }
                let world = Options {
                    start,
                    bindings: None,
                    ..game
                };
                let result = offscreen(world, Some(0.2));
                assert_eq!(result.is_err(), name == failed);
                crate::ended(result)
            };
            let _ = run("first");
            let status = run("second");
            let watch = game.start.watch.as_ref().unwrap();
            // Keep the reader from claiming the idle slot until the callback returns.
            let slot = watch.slot();
            assert!(matches!(*slot, Slot::Idle));
            signal_hook::low_level::raise(SIGINT).unwrap();
            assert!(watch.1.load(Ordering::SeqCst));
            status
        });
    }

    let test = "sigint_after_settlement_overrides_the_callback_status";
    for (failed, saved) in [("first", "second"), ("second", "first")] {
        let store = Store::new(failed, "INT");
        let (status, log) = spawn(test, failed, "INT", &store.0);
        assert_eq!(
            status.signal(),
            Some(SIGINT),
            "{failed} failed: {status}\n{log}"
        );
        assert!(log.contains("E0741"), "{log}");
        assert_eq!(Store::reopened(&store.0.join("moved")), 0);
        assert!(Store::reopened(&store.0.join(saved)) > 0);
    }
}

/// Without the entry, a signal ends a run with a store at once, and a run
/// leaves the process's own handler in place.
#[test]
fn the_ordinary_host_neither_watches_nor_changes_the_signals() {
    if let Some((case, store)) = child() {
        run_child(&case, &store);
    }
    let test = "the_ordinary_host_neither_watches_nor_changes_the_signals";
    let store = Store::new("ordinary", "TERM");
    let (status, log) = spawn(test, "ordinary", "TERM", &store.0);
    assert_eq!(status.signal(), Some(15), "{status}\n{log}");
    let tick = Store::reopened(&store.0);
    assert_eq!(tick, 0, "an unwatched run saved on SIGTERM\n{log}");
    let store = Store::new("handler", "TERM");
    let (status, log) = spawn(test, "handler", "TERM", &store.0);
    assert_eq!(status.code(), Some(HANDLED), "{status}\n{log}");
}

/// With no file to spare for its pipe, the entry refuses before it takes
/// any signal, and runs nothing.
#[test]
fn a_watch_that_cannot_start_refuses_the_run() {
    if let Some((case, store)) = child() {
        run_child(&case, &store);
    }
    let store = Store::new("files", "TERM");
    let (status, log) = spawn(
        "a_watch_that_cannot_start_refuses_the_run",
        "files",
        "TERM",
        &store.0,
    );
    assert_eq!(status.code(), Some(1), "{status}\n{log}");
    assert!(
        log.contains("cannot watch SIGTERM, SIGINT and SIGHUP"),
        "{log}"
    );
    assert_eq!(Store::reopened(&store.0), 0, "{log}");
}

/// A signal claims exactly one world. Neither a refused start nor a
/// completed run may release that claim.
#[test]
fn a_claimed_world_leaves_the_end_of_the_process_to_its_signal() {
    let armed = Arc::new(AtomicBool::new(false));
    let watched = Arc::new(Watched(Mutex::new(Slot::Idle), armed.clone()));
    let (tx, rx) = mpsc::channel();
    let tx = Arc::new(tx);
    let events = crate::Wake::new(&tx);
    let (_, live) = watched.live(&events, "").unwrap();
    assert!(watched.live(&events, "").is_err());
    live.settle();
    let (end, live) = watched.live(&events, "").unwrap();
    armed.store(true, Ordering::SeqCst);
    assert!(!watched.release(), "lost a pending signal's save");
    let Slot::Live(wake, last, _) = watched.claim() else {
        panic!("the live world was not in the slot");
    };
    wake.close();
    assert_eq!(rx.try_recv(), Ok(crate::Event::Close));
    end.send(true).unwrap();
    assert_eq!(last.try_recv(), Ok(true));
    drop(live);
    assert!(
        watched.live(&events, "").is_err(),
        "a refusal released a claim"
    );
    assert!(!watched.release(), "the world took termination back");
}

#[test]
fn a_world_that_never_tells_is_reported_once_the_wait_ends() {
    let (told, last) = mpsc::channel::<bool>();
    drop(told);
    let started = Instant::now();
    let error = saved(&last, Duration::from_millis(100), "SIGTERM", "Fix.").unwrap_err();
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_millis(100) && waited < Duration::from_secs(5),
        "{waited:?}"
    );
    assert_eq!(
        error,
        "the world ended without telling how it closed after SIGTERM. The last save is unconfirmed. Fix."
    );
    let (told, last) = mpsc::channel();
    told.send(true).unwrap();
    assert_eq!(saved(&last, Duration::from_secs(10), "SIGINT", ""), Ok(()));
}
