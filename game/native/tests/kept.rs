use exact_game_core::{self as core, Game, Identity, Player};
use exact_game_durable::Store;
use exact_game_native::{
    held, Bindings, Command, DirectoryStore, Event, Note, Options, Start, World,
};
use exact_game_session::PlayerSettings;
use exact_game_web_fixture::{Args, Drift, IDENTITY};
use std::path::{Path, PathBuf};

struct Directory(PathBuf);
impl Directory {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("exact-game-kept-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rebound() -> Bindings {
    let mut bindings = Bindings::new();
    bindings.bind_action(Player(0), "right", "KeyD").unwrap();
    bindings
}

fn options(path: &Path) -> Options<Drift> {
    options_for(path, IDENTITY)
}

fn options_for(path: &Path, identity: Identity) -> Options<Drift> {
    Options {
        title: "kept",
        start: Start::new(identity, Args::default()).store(path),
        bindings: Some(exact_game_drift::bindings()),
        size: [64.0; 2],
    }
}

fn store(path: &Path) -> DirectoryStore {
    DirectoryStore::open(path).unwrap()
}

fn spawned<G: Game<Args: Send>>(build: Options<G>, command: &Command) -> Vec<Note> {
    use std::sync::mpsc;

    let (events, rx) = mpsc::channel();
    let (notes, result) = mpsc::channel();
    events.send(Event::Close).unwrap();
    let display = |_| Ok(Box::new(()) as Box<dyn exact_game_native::Display>);
    let tell = move |note| notes.send(note).unwrap();
    let world = exact_game_native::spawn(build, command, display, rx, None, tell).unwrap();
    world.join().unwrap();
    result.try_iter().collect()
}

#[cfg(windows)]
#[test]
fn a_keyboard_only_world_starts_without_xinput() {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;

    let directory = Directory::new("keyboard");
    let command = Command {
        window: true,
        ..Command::default()
    };
    let told = spawned(options(&directory.0), &command);
    assert!(matches!(told.last(), Some(Note::Closed(_))), "{told:?}");
    for name in [c"xinput1_4.dll", c"xinput9_1_0.dll"] {
        // SAFETY: the name is terminated and we never use the borrowed handle.
        let module = unsafe { GetModuleHandleA(name.as_ptr().cast()) };
        assert!(module.is_null(), "{name:?} was loaded at startup");
    }
}

#[test]
fn a_refused_final_save_reports_the_cause_and_fix() {
    // Capture the host's stderr without redirecting the other tests' diagnostics.
    const CHILD: &str = "EXACT_GAME_FINAL_SAVE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "a_refused_final_save_reports_the_cause_and_fix",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{log}");
        assert!(
            log.contains("the durable save has another format") && log.contains("fix:"),
            "{log}"
        );
        return;
    }

    let directory = Directory::new("final-save");
    let (world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    // The final save must read the committed settings before replacing the blob.
    store(&directory.0).put("whole-save", b"damaged").unwrap();
    let (events, rx) = std::sync::mpsc::channel();
    events.send(Event::Close).unwrap();
    assert!(matches!(world.run(rx), Note::Stopped(_)));
}

#[test]
fn timed_input_refuses_a_store_before_restore_can_change_it() {
    let directory = Directory::new("timed");
    // Restoring an unreadable save would discard it.
    store(&directory.0).put("whole-save", b"truncated").unwrap();
    let input = directory.0.join("input");
    std::fs::write(&input, "0 key KeyD down").unwrap();
    let command = Command {
        seconds: Some(1.0),
        input: Some(input),
        ..Command::default()
    };
    let notes = spawned(options(&directory.0), &command);
    let saved = store(&directory.0).get("whole-save").unwrap();
    assert_eq!(saved.as_deref(), Some(b"truncated".as_slice()));
    assert!(
        matches!(&notes[..], [Note::Stopped(why)] if why.contains("persistent save")),
        "{notes:?}"
    );
}

#[test]
fn a_new_host_opens_the_world_and_settings_with_no_key_held() {
    let directory = Directory::new("survives");
    let command = Command {
        held: true,
        ticks: 2,
        ..Command::default()
    };
    let (hash, save) = {
        let (mut world, _) = held::run(&options(&directory.0), &command).unwrap();
        world.apply(Event::Rebind(rebound())).unwrap();
        world.apply(Event::Key("KeyD".into(), true)).unwrap();
        world.volume(7, 425).unwrap();
        let pair = (world.session.hash().unwrap(), world.session.save().unwrap());
        world.persist().unwrap();
        pair
    };
    assert_eq!(
        DirectoryStore::open(&directory.0).unwrap().names().unwrap(),
        ["whole-save"]
    );
    let (mut world, _) = held::run(
        &options(&directory.0),
        &Command {
            held: true,
            ..Command::default()
        },
    )
    .unwrap();
    assert_eq!(world.session.hash().unwrap(), hash);
    assert_eq!(world.session.save().unwrap(), save);
    assert_eq!(
        world.session.settings().bindings().unwrap().to_text(),
        rebound().to_text()
    );
    assert_eq!(world.session.settings().volumes()[0].level, 425);
    assert!(!world
        .held()
        .iter()
        .any(|held| matches!(held, exact_game_native::Held::Key(code) if code == "KeyD")));
}

/// A new host opens the kept world with its named action released.
#[test]
fn a_hosted_action_needs_a_press_from_the_new_host() {
    let directory = Directory::new("hosted");
    let name = "open inventory";
    let hash = {
        let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
        let action = exact_game_session::DeviceEvent::Action(name.into(), true);
        world.session.device(action).unwrap();
        world.persist().unwrap();
        world.session.hash().unwrap()
    };
    let command = Command {
        held: true,
        ..Command::default()
    };
    let (mut world, _) = held::run(&options(&directory.0), &command).unwrap();
    assert_eq!(world.session.hash().unwrap(), hash);
    assert_eq!(store(&directory.0).names().unwrap(), ["whole-save"]);
    assert!(!world
        .held()
        .iter()
        .any(|held| matches!(held, exact_game_native::Held::Action(held) if held == name)));
}

#[test]
fn a_setting_changed_after_a_keep_survives_with_the_kept_world() {
    settings_after_keep(false);
}

fn settings_after_keep(capture: bool) {
    let directory = Directory::new(if capture {
        "captured-setting"
    } else {
        "settings-after-keep"
    });
    let command = Command {
        held: true,
        ticks: 2,
        ..Command::default()
    };
    let (save, hash) = {
        let (mut world, _) = held::run(&options(&directory.0), &command).unwrap();
        world.persist().unwrap();
        let kept = (world.session.save().unwrap(), world.session.hash().unwrap());
        world.session.advance(1).unwrap();
        world.apply(Event::Rebind(rebound())).unwrap();
        world.volume(7, 725).unwrap();
        if capture {
            world.persist().unwrap();
        }
        kept
    };
    let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    assert_eq!(world.session.save().unwrap(), save);
    assert_eq!(world.session.hash().unwrap(), hash);
    assert_eq!(
        world.session.settings().bindings().unwrap().to_text(),
        rebound().to_text()
    );
    assert_eq!(world.session.settings().volumes()[0].level, 725);
}

#[test]
fn a_truncated_save_is_dropped_and_a_fresh_game_starts() {
    let directory = Directory::new("truncated");
    store(&directory.0).put("whole-save", &[1, 2]).unwrap();
    held::run(&options(&directory.0), &Command::default()).unwrap();
    assert!(store(&directory.0).names().unwrap().is_empty());
}

fn other() -> Identity {
    Identity {
        logic: IDENTITY.logic.wrapping_add(1),
        ..IDENTITY
    }
}

fn stopping(path: &Path, identity: Identity) -> Options<Drift> {
    let mut options = options_for(path, identity);
    options.start = options.start.stop_on_refused_save();
    options
}

const KEPT_FIX: &str = "; the stored save is kept; fix: open it with a build that reads it, or \
                        start without Start::stop_on_refused_save to discard it with its settings";

fn refused(options: &Options<Drift>, command: &Command) -> String {
    let Err(why) = held::run(options, command) else {
        panic!("the start opened a world");
    };
    assert!(why.ends_with(KEPT_FIX), "{why}");
    assert_eq!(why.matches("; fix: ").count(), 1, "{why}");
    why
}

fn refused_identity(options: &Options<Drift>, command: &Command) {
    let why = refused(options, command);
    assert!(why.starts_with("E0116: "), "{why}");
}

/// Save two ticks with a rebound key and a volume level. Return the world hash and stored bytes.
fn keep(path: &Path) -> (u64, Vec<u8>) {
    let command = Command {
        held: true,
        ticks: 2,
        ..Command::default()
    };
    let (mut world, _) = held::run(&options(path), &command).unwrap();
    world.apply(Event::Rebind(rebound())).unwrap();
    world.volume(7, 425).unwrap();
    world.persist().unwrap();
    (world.session.hash().unwrap(), stored_blob(path))
}

fn stored_blob(path: &Path) -> Vec<u8> {
    let store = store(path);
    assert_eq!(store.names().unwrap(), ["whole-save"]);
    store.get("whole-save").unwrap().unwrap()
}

/// A build of another identity that stops on a refused save opens the
/// directory three times, the last with a save file to load. The build that
/// wrote the kept world still opens it with its settings, and keeps it again.
#[test]
fn another_identity_leaves_the_kept_world_for_the_build_that_wrote_it() {
    another_identity(true);
}

fn another_identity(stops: bool) {
    let directory = Directory::new(if stops {
        "identity-kept"
    } else {
        "seeded-kept"
    });
    let (hash, blob) = keep(&directory.0);
    let build = match stops {
        true => stopping(&directory.0, other()),
        false => options_for(&directory.0, other()),
    };
    refused_identity(&build, &Command::default());
    let build = Options {
        start: build.start.clone(),
        ..build
    };
    refused_identity(&build, &Command::default());
    // A save file this build can load does not let it past the stored one.
    let mut session = Start::<Drift>::new(other(), Args::default())
        .session(None)
        .unwrap();
    let path = directory.0.join("save");
    std::fs::write(&path, session.save().unwrap()).unwrap();
    let load = Command {
        held: true,
        load: Some(path),
        ..Command::default()
    };
    refused_identity(&build, &load);
    assert_eq!(stored_blob(&directory.0), blob);

    let writer = stopping(&directory.0, IDENTITY);
    let (mut world, _) = held::run(&writer, &Command::default()).unwrap();
    assert_eq!(
        (world.sim().tick().0, world.session.hash().unwrap()),
        (2, hash)
    );
    assert_eq!(
        world.session.settings().bindings().unwrap().to_text(),
        rebound().to_text()
    );
    assert_eq!(world.session.settings().volumes()[0].level, 425);
    world.session.advance(1).unwrap();
    world.persist().unwrap();
    let (world, _) = held::run(&writer, &Command::default()).unwrap();
    assert_eq!(world.sim().tick().0, 3);
}

/// A start that does not stop on a refused save discards the kept world, which
/// the check above refuses.
#[test]
#[should_panic(expected = "the start opened a world")]
fn seeded_another_identity_discarding_the_kept_world_is_refused() {
    another_identity(false);
}

/// Every stored blob this build cannot open is kept whole: one of another
/// envelope, one whose world does not load and one whose settings are invalid.
#[test]
fn a_blob_that_cannot_be_opened_is_kept_whole() {
    let directory = Directory::new("unopened-kept");
    let (_, blob) = keep(&directory.0);
    let save_len = u64::from_le_bytes(blob[9..17].try_into().unwrap()) as usize;
    let build = stopping(&directory.0, IDENTITY);
    for (at, cause) in [
        (8, "E0743: the durable save has another format"),
        (25, "E0114: the bytes are not a save of this engine"),
        (25 + 8, "E0114: the save's format is version 255"),
        (25 + save_len, "E0184: player settings are invalid"),
    ] {
        let mut changed = blob.clone();
        changed[at] = 0xff;
        store(&directory.0).put("whole-save", &changed).unwrap();
        let why = refused(&build, &Command::default());
        assert_eq!(stored_blob(&directory.0), changed);
        assert!(why.starts_with(cause), "{why}");
    }
}

/// Drift as a newer build whose registration continues the saves of `IDENTITY`.
struct Continued;
impl Game for Continued {
    type Args = Args;
    fn registration() -> core::Registration {
        Drift::registration().continues(other(), IDENTITY, vec![])
    }
    fn setup(w: &mut core::World, args: &Args) {
        Drift::setup(w, args);
    }
    fn tick(w: &mut core::World, input: &core::Input, args: &Args) {
        Drift::tick(w, input, args);
    }
    fn present(w: &core::Read, p: &mut core::Present, settings: &core::Settings) {
        Drift::present(w, p, settings);
    }
    fn view(w: &core::Read, v: &mut core::ViewTick) {
        Drift::view(w, v);
    }
}

fn continued(path: &Path) -> Options<Continued> {
    let mut bindings = exact_game_drift::bindings();
    bindings.bind_action(Player(0), "gear", "KeyI").unwrap();
    Options {
        title: "kept",
        start: Start::new(other(), Args::default())
            .store(path)
            .stop_on_refused_save(),
        bindings: Some(bindings),
        size: [64.0; 2],
    }
}

#[test]
fn a_continued_save_opens_and_the_older_build_leaves_what_the_newer_kept() {
    let directory = Directory::new("continued");
    let (_, original) = keep(&directory.0);
    let (mut world, _) = held::run(&continued(&directory.0), &Command::default()).unwrap();
    assert_eq!(world.sim().tick().0, 2);
    let mut merged = rebound();
    merged.bind_action(Player(0), "gear", "KeyI").unwrap();
    assert_eq!(world.session.settings().bindings(), Some(&merged));
    assert_eq!(world.session.settings().volumes()[0].level, 425);
    assert_eq!(stored_blob(&directory.0), original);

    world.persist().unwrap();
    let kept = stored_blob(&directory.0);
    refused_identity(&stopping(&directory.0, IDENTITY), &Command::default());
    assert_eq!(stored_blob(&directory.0), kept);
}

/// A start that stops on a refused save starts as any other where nothing is
/// refused: with no store, with an empty one and with a save it wrote.
#[test]
fn a_start_that_stops_on_a_refused_save_opens_what_it_can() {
    let directory = Directory::new("stopping-opens");
    let storeless = Options {
        start: Start::new(IDENTITY, Args::default()).stop_on_refused_save(),
        ..options(&directory.0)
    };
    held::run(&storeless, &Command::default()).unwrap();
    assert!(store(&directory.0).names().unwrap().is_empty());
    let build = stopping(&directory.0, IDENTITY);
    let (mut world, _) = held::run(&build, &Command::default()).unwrap();
    world.session.advance(2).unwrap();
    world.persist().unwrap();
    let (world, _) = held::run(&build, &Command::default()).unwrap();
    assert_eq!(world.sim().tick().0, 2);
}

/// The reset is a start that does not stop: it discards a save of another
/// identity, the world and the settings together, and starts from the defaults.
#[test]
fn a_start_that_does_not_stop_resets_a_refused_save_and_its_settings() {
    let directory = Directory::new("reset");
    keep(&directory.0);
    refused_identity(&stopping(&directory.0, other()), &Command::default());
    let fresh = Directory::new("reset-fresh");
    let (reset, _) = held::run(&options_for(&directory.0, other()), &Command::default()).unwrap();
    assert!(store(&directory.0).names().unwrap().is_empty());
    let (fresh, _) = held::run(&options_for(&fresh.0, other()), &Command::default()).unwrap();
    assert_eq!(reset.session.settings(), fresh.session.settings());
    assert_eq!(reset.sim().tick().0, 0);
}

#[test]
fn a_spawned_world_stops_on_a_refused_save_and_keeps_one_it_opens() {
    let directory = Directory::new("spawned-kept");
    let (_, blob) = keep(&directory.0);
    let command = Command::default();
    let told = spawned(stopping(&directory.0, other()), &command);
    let kept = |why: &String| why.starts_with("E0116: ") && why.ends_with(KEPT_FIX);
    assert!(
        matches!(&told[..], [Note::Stopped(why)] if kept(why)),
        "{told:?}"
    );
    assert_eq!(stored_blob(&directory.0), blob);

    // Only the close writes the new identity, even if no tick runs.
    let told = spawned(continued(&directory.0), &command);
    let Some(Note::Closed(summary)) = told.last() else {
        panic!("{told:?}");
    };
    let (world, _) = held::run(&stopping(&directory.0, other()), &command).unwrap();
    assert!(summary.ticks >= 2, "{summary:?}");
    assert_eq!(world.sim().tick().0, summary.ticks);
    assert_eq!(world.session.settings().volumes()[0].level, 425);
}

#[test]
fn malformed_embedded_settings_are_dropped_and_defaults_start() {
    let directory = Directory::new("settings");
    let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    world.persist().unwrap();
    drop(world);
    let mut storage = store(&directory.0);
    let mut blob = storage.get("whole-save").unwrap().unwrap();
    let save_len = u64::from_le_bytes(blob[9..17].try_into().unwrap()) as usize;
    blob[25 + save_len] = 0xff;
    storage.put("whole-save", &blob).unwrap();
    held::run(&options(&directory.0), &Command::default()).unwrap();
    assert!(store(&directory.0).names().unwrap().is_empty());
}

#[test]
fn settings_without_a_keep_relaunch_at_a_fresh_world() {
    let directory = Directory::new("settings-only");
    let (mut world, _) = held::run(
        &options(&directory.0),
        &Command {
            ticks: 3,
            ..Command::default()
        },
    )
    .unwrap();
    world.apply(Event::Rebind(rebound())).unwrap();
    world.volume(7, 725).unwrap();
    drop(world);
    let (world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    assert_eq!(world.sim().tick().0, 0);
    assert_eq!(
        world.session.settings().bindings().unwrap().to_text(),
        rebound().to_text()
    );
    assert_eq!(world.session.settings().volumes()[0].level, 725);
}

#[test]
fn successive_keeps_and_settings_preserve_the_last_keep() {
    let directory = Directory::new("successive");
    let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    world.session.advance(2).unwrap();
    world.persist().unwrap();
    world.session.advance(1).unwrap();
    world.persist().unwrap();
    world.session.advance(1).unwrap();
    world.volume(7, 725).unwrap();
    drop(world);
    let (world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    assert_eq!(world.sim().tick().0, 3);
    assert_eq!(world.session.settings().volumes()[0].level, 725);
}

#[test]
fn forget_preserves_settings_and_later_settings_cannot_restore_the_world() {
    forgotten(false);
}

fn forgotten(retain: bool) {
    let directory = Directory::new(if retain {
        "retained-world"
    } else {
        "forgotten"
    });
    let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    world.session.advance(2).unwrap();
    world.volume(7, 425).unwrap();
    world.persist().unwrap();
    let cached = store(&directory.0).get("whole-save").unwrap().unwrap();
    world.forget().unwrap();
    let (fresh, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    assert_eq!(fresh.sim().tick().0, 0);
    assert_eq!(fresh.session.settings().volumes()[0].level, 425);
    drop(fresh);
    world.volume(7, 725).unwrap();
    if retain {
        let mut storage = store(&directory.0);
        let latest = storage.get("whole-save").unwrap().unwrap();
        let save_len = u64::from_le_bytes(cached[9..17].try_into().unwrap()) as usize;
        let old_settings = u64::from_le_bytes(cached[17..25].try_into().unwrap()) as usize;
        let mut blob = cached[..17].to_vec();
        blob.extend_from_slice(&latest[17..25]);
        blob.extend_from_slice(&cached[25..25 + save_len]);
        blob.extend_from_slice(&latest[25..]);
        blob.extend_from_slice(&cached[25 + save_len + old_settings..]);
        storage.put("whole-save", &blob).unwrap();
    }
    drop(world);
    let (fresh, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    assert_eq!(fresh.sim().tick().0, 0);
    assert_eq!(fresh.session.settings().volumes()[0].level, 725);
}

#[test]
#[cfg(debug_assertions)]
fn seeded_settings_capturing_the_current_world_are_refused() {
    assert!(std::panic::catch_unwind(|| settings_after_keep(true)).is_err());
}

#[test]
#[cfg(debug_assertions)]
fn seeded_settings_restoring_a_forgotten_world_are_refused() {
    assert!(std::panic::catch_unwind(|| forgotten(true)).is_err());
}

#[test]
fn a_new_window_starts_without_the_old_turn_or_wheel_fraction() {
    use exact_game_core::InputKind;
    let directory = Directory::new("pending-travel");
    let open = || {
        held::run(&options(&directory.0), &Command::default())
            .unwrap()
            .0
    };
    let mut live = open();
    let mut bindings = rebound();
    bindings
        .bind_axis(Player(0), "look", "PointerMotion", Default::default())
        .unwrap();
    bindings
        .bind_action(Player(0), "right", "WheelDown")
        .unwrap();
    live.apply(Event::Rebind(bindings)).unwrap();
    live.apply(Event::PointerLock(true)).unwrap();
    live.apply(Event::Wheel([0.0, 0.75])).unwrap();
    live.session.advance(1).unwrap();
    live.apply(Event::Motion([0.0625, -2.0])).unwrap();
    live.persist().unwrap();
    let mut loaded = open();

    loaded.apply(Event::PointerLock(true)).unwrap();
    for (world, continued) in [(&mut live, true), (&mut loaded, false)] {
        let _recording = world.sim().record_inputs();
        world.apply(Event::Wheel([0.0, 0.25])).unwrap();
        world.session.advance(1).unwrap();
        let queued = world.sim().inputs_queued(0).unwrap();
        assert_eq!(continued,queued.iter().any(
            |(_, e)| matches!(&e.kind, InputKind::Axis(n,v) if n == "look" && *v == [0.0625, 2.0])
        ));
        assert_eq!(
            continued,
            queued
                .iter()
                .any(|(_, e)| matches!(&e.kind, InputKind::Pressed(n) if n == "right"))
        );
    }
    assert_ne!(live.session.hash().unwrap(), loaded.session.hash().unwrap());
}

#[test]
fn volume_preserves_held_input_and_a_failed_write_keeps_the_last_level() {
    let directory = Directory::new("volume");
    let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    world.apply(Event::Rebind(rebound())).unwrap();
    world.apply(Event::Key("KeyD".into(), true)).unwrap();
    let keys = world.held().to_vec();
    assert!(keys
        .iter()
        .any(|held| matches!(held, exact_game_native::Held::Key(code) if code == "KeyD")));
    let before = (world.session.hash().unwrap(), world.session.save().unwrap());
    world.volume(7, 350).unwrap();
    assert_eq!(world.held(), keys);
    assert_eq!(
        (world.session.hash().unwrap(), world.session.save().unwrap()),
        before
    );

    let mut storage = store(&directory.0);
    storage.put("whole-save", b"truncated").unwrap();
    assert!(world.volume(7, 0).is_err());
    assert_eq!(world.session.settings().volumes()[0].level, 350);
    assert_eq!(storage.get("whole-save").unwrap().unwrap(), b"truncated");
    assert_eq!(world.held(), keys);
}

/// The game at `path`, stating `text` as its bindings.
fn stating(path: &Path, text: &str) -> Options<Drift> {
    Options {
        bindings: Some(Bindings::parse(text).unwrap()),
        ..options(path)
    }
}

/// Opens the game, then taps each key in turn; the actions the taps pressed.
fn taps(options: &Options<Drift>, keys: &[&str]) -> (World, Vec<String>) {
    use exact_game_core::InputKind;
    let (mut world, _) = held::run(options, &Command::default()).unwrap();
    let recording = world.sim().record_inputs();
    for key in keys {
        for down in [true, false] {
            world.apply(Event::Key((*key).into(), down)).unwrap();
            world.session.advance(1).unwrap();
        }
    }
    let queued = world.sim().inputs_queued(0).unwrap();
    drop(recording);
    let pressed = queued
        .into_iter()
        .filter_map(|(_, event)| match event.kind {
            InputKind::Pressed(name) => Some(name),
            _ => None,
        });
    (world, pressed.collect())
}

/// The settings the store holds.
fn stored(path: &Path) -> PlayerSettings {
    let blob = store(path).get("whole-save").unwrap().unwrap();
    let save = u64::from_le_bytes(blob[9..17].try_into().unwrap()) as usize;
    PlayerSettings::decode(&blob[25 + save..]).unwrap()
}

/// The table an earlier build stated, for two players.
const STATED: &str = "p0 action walk KeyW\np0 action right KeyD\n\
    p1 action walk KeyW\np1 action right KeyD\n";

/// The table a player of that build kept: player zero walks with KeyB.
const OLDER: &str = "p0 action walk KeyB\np0 action right KeyD\n\
    p1 action walk KeyW\np1 action right KeyD\n";

/// A game kept by the earlier build with the table `OLDER` and two volumes.
fn keep_older(path: &Path) {
    let (mut world, _) = held::run(&stating(path, STATED), &Command::default()).unwrap();
    world.session.advance(2).unwrap();
    let older = Bindings::parse(OLDER).unwrap();
    world.apply(Event::Rebind(older)).unwrap();
    world.volume(7, 485).unwrap();
    world.volume(9, 120).unwrap();
    world.persist().unwrap();
}

/// A later build states two more actions. A fresh game takes every stated key.
/// A game kept by the earlier build takes the keys its table leaves free, the
/// used key keeps its action, and two more launches leave both players' rows
/// and the volumes as they were.
#[test]
fn added_actions_take_only_free_keys_and_every_launch_agrees() {
    let added = "p0 action gear KeyI\np0 action gear KeyG\np1 action gear KeyI\n";
    let journal = "p0 action journal KeyB\np0 action journal Tab\n";
    let text = format!("{STATED}{added}{journal}");
    let keys = ["KeyI", "KeyG", "Tab", "KeyB"];
    let fresh = Directory::new("added-fresh");
    let (_, pressed) = taps(&stating(&fresh.0, &text), &keys);
    assert_eq!(pressed, ["gear", "gear", "journal", "journal"]);

    let directory = Directory::new("added-two-players");
    keep_older(&directory.0);
    let later = stating(&directory.0, &text);
    let merged = format!("{OLDER}{added}p0 action journal Tab\n");
    let merged = Bindings::parse(&merged).unwrap();

    // The same merge over the stored settings gives the lines the host prints.
    let before = stored(&directory.0);
    let mut expected = before.clone();
    assert_eq!(
        expected.add_stated(later.bindings.as_ref().unwrap()),
        ["p0 `journal` is not bound to `KeyB`: the kept bindings give `KeyB` to `walk`; fix: rebind `walk` to free `KeyB`, or state `journal` on another control"]
    );
    assert_eq!(expected.bindings(), Some(&merged));

    for _ in 0..3 {
        let (world, pressed) = taps(&later, &keys);
        assert_eq!(pressed, ["gear", "gear", "journal", "walk"]);
        let settings = world.session.settings();
        assert_eq!(settings, expected);
        let volumes = settings.volumes().iter().map(|v| (v.bus, v.level));
        assert_eq!(volumes.collect::<Vec<_>>(), [(7, 485), (9, 120)]);
        // Opening the game writes nothing.
        assert_eq!(stored(&directory.0), before);
    }
}

/// The merged table reaches the store with the next settings write. An added
/// action the player then removes stays removed, and the record of it is kept.
#[test]
fn a_merged_table_is_stored_and_an_added_action_the_player_removes_stays_out() {
    let directory = Directory::new("added-then-removed");
    keep_older(&directory.0);
    let added = "p0 action gear KeyI\np0 action journal Tab\n";
    let later = stating(&directory.0, &format!("{STATED}{added}"));
    let merged = Bindings::parse(&format!("{OLDER}{added}")).unwrap();
    {
        let (mut world, _) = taps(&later, &[]);
        world.persist().unwrap();
        world.volume(9, 300).unwrap();
        assert_eq!(stored(&directory.0), world.session.settings());
        assert_eq!(stored(&directory.0).bindings(), Some(&merged));

        let without = format!("{OLDER}p0 action journal Tab\n");
        let without = Bindings::parse(&without).unwrap();
        world.apply(Event::Rebind(without)).unwrap();
    }
    let removed = stored(&directory.0);
    for _ in 0..2 {
        let (mut world, pressed) = taps(&later, &["KeyI", "Tab"]);
        assert_eq!(pressed, ["journal"]);
        assert_eq!(world.session.settings(), removed);
        world.persist().unwrap();
        world.volume(9, 300).unwrap();
        assert_eq!(stored(&directory.0), removed);
    }
}

/// An action that got none of its keys is in no table and no record, so it takes
/// its key at the first launch after the player frees it.
#[test]
fn an_action_left_out_takes_its_key_once_the_player_frees_it() {
    let directory = Directory::new("added-after-freeing");
    keep_older(&directory.0);
    let later = stating(&directory.0, &format!("{STATED}p0 action map KeyB\n"));
    {
        let (mut world, pressed) = taps(&later, &["KeyB"]);
        assert_eq!(pressed, ["walk"]);
        let freed = OLDER.replacen("walk KeyB", "walk KeyW", 1);
        world
            .apply(Event::Rebind(Bindings::parse(&freed).unwrap()))
            .unwrap();
    }
    let (_, pressed) = taps(&later, &["KeyB", "KeyW"]);
    assert_eq!(pressed, ["map", "walk"]);
}

/// A game that states no bindings keeps the kept table as it is. A game kept
/// with no table takes the whole table a later build states.
#[test]
fn only_a_game_that_states_bindings_adds_to_the_kept_table() {
    let directory = Directory::new("added-none-stated");
    keep_older(&directory.0);
    let unstated = Options {
        bindings: None,
        ..options(&directory.0)
    };
    let (world, _) = held::run(&unstated, &Command::default()).unwrap();
    assert_eq!(world.session.settings(), stored(&directory.0));

    let directory = Directory::new("added-to-no-table");
    let unstated = Options {
        bindings: None,
        ..options(&directory.0)
    };
    let (mut world, _) = held::run(&unstated, &Command::default()).unwrap();
    world.persist().unwrap();
    drop(world);
    assert_eq!(stored(&directory.0).bindings(), None);
    let (world, pressed) = taps(&stating(&directory.0, STATED), &["KeyW"]);
    assert_eq!(pressed, ["walk"]);
    let later = Bindings::parse(STATED).unwrap();
    assert_eq!(world.session.settings().bindings(), Some(&later));
}
