use super::*;
use exact_game_scenario::{drive_history, History};
use std::path::PathBuf;

/// A path of this test's own, removed when it ends.
struct Temporary(PathBuf);
impl Temporary {
    fn new(name: &str) -> Self {
        let name = format!("greybox-held-drive-{}-{name}", std::process::id());
        Temporary(std::env::temp_dir().join(name))
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The world's hash after a separate held run of the lines before `tick`.
fn held_hash(name: &str, script: &str, tick: u64) -> u64 {
    let input = Temporary::new(&format!("{name}-{tick}"));
    let before = |line: &&str| line.split(' ').next().unwrap().parse::<u64>().unwrap() < tick;
    let lines: Vec<&str> = script.lines().filter(before).collect();
    std::fs::write(&input.0, lines.join("\n")).unwrap();
    let command = Command {
        held: true,
        ticks: tick,
        input: Some(input.0.clone()),
        ..Command::default()
    };
    held::run(&window(), &command).unwrap().1.hash
}

fn worlds(drive: &Drive, history: History) -> Vec<u64> {
    let hashes = drive_history::<Greybox>(&drive.encode(), history).unwrap();
    hashes.iter().map(|pin| pin.world).collect()
}

#[test]
fn a_recorded_drive_reaches_the_pins_of_separate_held_runs() {
    let on_the_pin = "0 lock granted
0 pad 0 joined 0
4 key KeyW down
6 size 400x300 2
8 pad 0 axis GamepadLeftX 0.75
19 motion 1 0
20 key KeyD down
20 motion 3 3
59 motion 5 5";
    for (name, script) in [("trip", SCRIPT), ("on-the-pin", on_the_pin)] {
        let drive = record(&window(), script, &PINS).unwrap();
        // Both scripts turn just before the first pin. Its save must include the reset.
        let pin = drive.pins[0];
        assert!(
            drive.inputs[..pin.input_cursor as usize]
                .iter()
                .any(|input| input.enqueue < pin.tick && input.event.at == pin.tick),
            "{name} lost the pending motion reset"
        );
        let held = PINS.map(|tick| held_hash(name, script, tick));
        assert_ne!(held[0], held[1]);
        for history in History::ALL {
            assert_eq!(worlds(&drive, history), held, "{name}, {}", history.name());
        }
    }
}

#[test]
fn seeded_a_drive_that_changes_an_input_misses_a_held_pin() {
    let drive = record(&window(), SCRIPT, &PINS).unwrap();
    let held = worlds(&drive, History::Uninterrupted);
    // Motion's return to zero is queued a tick before it takes effect.
    let mut early = drive.clone();
    for input in &mut early.inputs {
        input.event.at = input.enqueue;
    }
    let mut short = drive.clone();
    short.inputs.pop();
    short.pins[1].input_cursor -= 1;
    let tap = "24 key Space down\n24 key Space up";
    assert!(SCRIPT.contains(tap));
    let swapped = SCRIPT.replace(tap, "24 key Space up\n24 key Space down");
    let swapped = record(&window(), &swapped, &PINS).unwrap();
    for changed in [early, short, swapped] {
        assert_ne!(worlds(&changed, History::Uninterrupted), held);
    }
}

#[test]
fn what_a_drive_cannot_hold_is_refused() {
    let refused = |script, pins: &[u64], why: &str| {
        let error = record(&window(), script, pins).unwrap_err();
        assert!(error.contains(why), "{error}");
    };
    refused(SCRIPT, &[], "at least one pin");
    refused(SCRIPT, &[60, 20], "increasing order");
    refused(SCRIPT, &[20], "tick 24 is not before the last pin");
    refused("60 key KeyW down", &PINS, "tick 60 is not before");
    refused("4 draw 0.5", &PINS, "tick 4: use only device events");
    refused("0 held key KeyW", &PINS, "tick 0: use only device events");
    refused("4 args 00", &PINS, "tick 4: use only device events");
    refused("4 key KeyQ down", &PINS, "no line reached a binding");
    refused("4 key Bogus down", &PINS, "script line 1");
}

#[test]
fn seeded_a_host_that_starts_elsewhere_is_refused() {
    let mut other = window();
    other.start = other.start.seed(SEED + 1);
    let error = record(&other, SCRIPT, &PINS).unwrap_err();
    assert!(error.contains("start both from the same"), "{error}");

    let paused = exact_game_greybox::Args {
        paused: true,
        ..Default::default()
    };
    let mut stopped = window();
    stopped.start = exact_game_native::Start::new(IDENTITY, paused).seed(SEED);
    let error = record(&stopped, SCRIPT, &PINS).unwrap_err();
    assert!(error.contains("paused at tick 0"), "{error}");

    let store = Temporary::new("store");
    let mut kept = window();
    kept.start = kept.start.store(&store.0);
    let ten = Command {
        held: true,
        ticks: 10,
        ..Command::default()
    };
    held::run(&kept, &ten).unwrap().0.persist().unwrap();
    let error = record(&kept, SCRIPT, &PINS).unwrap_err();
    assert!(error.contains("start without a store"), "{error}");
}
