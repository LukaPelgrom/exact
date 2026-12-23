//! Records a held script as a drive, which the proof's hosts run:
//! `game/scripts/architectures --histories exact-game-greybox held_drive`.
#![forbid(unsafe_code)]

use exact_game_core::{data, Tick};
use exact_game_greybox::{window, Greybox, IDENTITY, SEED};
use exact_game_native::{held, Command, Options};
use exact_game_scenario::{drive_program, Drive, DriveHash, DriveInput, DrivePin};
use std::process::ExitCode;

const SCRIPT: &str = include_str!("held_drive/trip.input");
const PINS: [u64; 2] = [20, 60];

/// Plays `script` in the held host. A pin reads the world as it reaches that tick,
/// before the script's lines there. The drive starts a new world from the
/// options' arguments and `SEED`. A host that started elsewhere is refused.
fn record(options: &Options<Greybox>, script: &str, pins: &[u64]) -> Result<Drive, String> {
    if pins.is_empty() || pins.windows(2).any(|p| p[0] >= p[1]) {
        return Err("give at least one pin, in increasing order".into());
    }
    let ready = Command {
        held: true,
        ..Command::default()
    };
    let (mut world, _) = held::run(options, &ready)?;
    let _recording = world.sim().record_inputs();
    let mut lines = held::script(script)?.into_iter().peekable();
    let mut drive = Drive {
        arguments: data::encode(options.start.args()),
        seed: SEED,
        identity: IDENTITY,
        inputs: vec![],
        pins: vec![],
    };
    let mut seen = vec![];
    for &pin in pins {
        loop {
            let line = lines.next_if(|(at, _)| *at < pin);
            let to = line.as_ref().map_or(pin, |(at, _)| *at);
            let now = world.sim().tick().0;
            let ticks = to
                .checked_sub(now)
                .ok_or("start without a store or a save")?;
            world.session.advance(ticks)?;
            let tick = world.sim().tick();
            if tick.0 != to {
                return Err(format!("the world paused at tick {}; start it unpaused and keep it running to the last pin", tick.0));
            }
            match line {
                Some((_, held::Line::Event(event))) => {
                    world.apply(event)?;
                    world.follow()?;
                }
                Some((at, _)) => return Err(format!("tick {at}: use only device events")),
                None => break,
            }
        }
        // Advancing admitted the pointer travel before this pin.
        drive.pins.push(DrivePin {
            tick: Tick(pin),
            input_cursor: world.sim().inputs_queued(0)?.len() as u64,
        });
        seen.push(DriveHash {
            tick: Tick(pin),
            world: world.sim().hash(),
            emitted: world.sim().emitted_digest(),
        });
    }
    if let Some((at, _)) = lines.next() {
        return Err(format!(
            "tick {at} is not before the last pin; add a later pin"
        ));
    }
    // An input can take effect after the tick that queues it. Keep both ticks.
    let log = world.sim().inputs_queued(0)?.into_iter();
    drive.inputs = log
        .map(|(enqueue, event)| DriveInput { enqueue, event })
        .collect();
    if drive.inputs.is_empty() {
        return Err("no line reached a binding; check the script's controls".into());
    }
    let replayed = exact_game_scenario::drive::<Greybox>(&drive.encode())?;
    if replayed != seen {
        return Err(format!(
            "the drive gives {replayed:?} and the held host {seen:?}; start both from the same arguments, seed and empty store"
        ));
    }
    Ok(drive)
}

fn write(file: &std::ffi::OsStr) -> Result<(), String> {
    let drive = record(&window(), SCRIPT, &PINS)?;
    std::fs::write(file, drive.encode()).map_err(|error| format!("{file:?}: {error}"))
}

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    match arguments.as_slice() {
        [mode, file] if mode == "write" => match write(file) {
            Ok(()) => ExitCode::SUCCESS,
            Err(refusal) => {
                eprintln!("{refusal}");
                ExitCode::from(2)
            }
        },
        _ => drive_program::<Greybox>(|| unreachable!("`write` is handled above")),
    }
}

#[cfg(test)]
#[path = "held_drive/tests.rs"]
mod tests;
