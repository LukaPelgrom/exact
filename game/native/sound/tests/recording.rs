//! A held recording says where its new play begins, so recordings that start from
//! saves join there. A `seeded_` test is a failure a check refuses.
mod common;

use common::*;
use exact_game_audio::Audio;
use exact_game_core::{data, InputEvent, InputKind, Player};
use exact_game_native::{Consume, World};
use exact_game_native_sound::{Count, Format, Heard, Recorder, Seed};
use exact_game_session::Reader;
use exact_game_web_sounding::{sounds, Args};

/// A world heard on a recording that keeps its samples.
struct Recording {
    world: World,
    recorder: Recorder,
    reader: Reader,
    heard: Heard,
}

impl Recording {
    fn new(bank: &Audio, from: &[u8], format: Format) -> Result<Recording, String> {
        let mut world = world()?;
        world.session.load(from)?;
        let (recorder, reader) = (Recorder::new(Some(format)), world.reader());
        recorder.tape().keep = true;
        let heard = Heard::held(bank, reader.clone(), recorder.clone());
        Ok(Recording {
            world,
            recorder,
            reader,
            heard,
        })
    }

    fn serve(&mut self) -> Check {
        let heard = &mut self.heard;
        self.world.read(&self.reader, &mut |sim, unread| {
            drop(heard.take(sim, unread))
        })
    }

    /// Serves the world as it is, then each of `ticks` ticks.
    fn run(&mut self, ticks: u64) -> Check {
        self.serve()?;
        for _ in 0..ticks {
            self.world.session.advance(1)?;
            self.serve()?;
        }
        Ok(())
    }

    fn new_play(&self) -> Option<(u64, u64)> {
        self.recorder
            .tape()
            .new_play
            .map(|new| (new.tick.0, new.frames))
    }

    fn arguments(&mut self, paused: bool) -> Check {
        let args = Args {
            bodies: 64,
            paused,
            ..Args::default()
        };
        let event = InputEvent {
            at: self.world.sim().tick(),
            player: Player(0),
            kind: InputKind::Arguments(data::encode(&args)),
        };
        Ok(self.world.session.input(event)?)
    }
}

/// The save a run of `tick` ticks writes. Its reader takes the cues, which a save
/// would otherwise hold for the next run to play.
fn save_at(tick: u64) -> Result<Vec<u8>, String> {
    let mut world = world()?;
    let _reader = world.reader();
    world.session.advance(tick)?;
    Ok(world.session.save()?)
}

/// Recordings from each save to the next, joined where their new play begins, are the
/// samples of one recording that never stopped. No one-shot plays across a cut: the
/// clicks of ticks 0 and 120 and the blips of 30 and 90 last under two ticks.
fn joined(format: Format, seed: Option<Seed>) -> Check {
    let (bank, channels) = (one_shots(), usize::from(format.channels));
    let mut whole = Recording::new(&bank, &save_at(0)?, format)?;
    whole.run(130)?;
    let whole = std::mem::take(&mut whole.recorder.tape().kept);
    let mut joined = vec![];
    for (from, to) in [(0, 20), (20, 20), (20, 63), (63, 110), (110, 130)] {
        let mut part = Recording::new(&bank, &save_at(from)?, format)?;
        part.heard.seed = seed;
        part.run(to - from)?;
        let tape = part.recorder.tape();
        let new = tape.new_play.ok_or("a recording marks no new play")?;
        let first = |tick: u64| tick * u64::from(format.rate) / 60;
        let repeated = first(from) - first(from.saturating_sub(1));
        ensure!(
            (new.tick.0, new.frames) == (from, repeated),
            "a recording from tick {from} marks {new:?}, after {repeated} repeated frames"
        );
        joined.extend_from_slice(&tape.kept[new.frames as usize * channels..]);
    }
    ensure!(
        whole.iter().any(|x| x.abs() > 0.01) && joined == whole,
        "the joined recordings hold {} samples and the whole recording {}, and they differ",
        joined.len(),
        whole.len()
    );
    Ok(())
}

/// At 32,000 frames a second a tick is 533 or 534 frames long.
#[test]
fn recordings_joined_at_their_new_play_are_one() -> Check {
    joined(stereo(48_000), None)?;
    joined(stereo(32_000), None)?;
    joined(
        Format {
            rate: 22_050,
            channels: 1,
        },
        None,
    )
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_repeated_tick_counted_as_new_play_is_refused() {
    let error = joined(stereo(48_000), Some(Seed::Unmarked)).expect_err("the seed was not refused");
    assert!(error.contains("a recording from tick 20 marks"), "{error}");
}

/// A paused player renders nothing until the world resumes, and then the repeated
/// tick first.
#[test]
fn a_paused_save_counts_the_tick_it_has_yet_to_repeat() -> Check {
    let mut paused = Recording::new(&sounds(), &save_at(20)?, stereo(48_000))?;
    paused.arguments(true)?;
    paused.run(1)?;
    ensure!(paused.world.sim().is_paused(), "the world runs");
    let from = paused.world.session.save()?;
    let tick = paused.world.sim().tick().0;
    let mut part = Recording::new(&sounds(), &from, stereo(48_000))?;
    part.run(0)?;
    let rendered = part.recorder.tape().kept.len();
    let marked = part.new_play();
    ensure!(
        (rendered, marked) == (0, Some((tick, 800))),
        "paused at {tick}, a recording holds {rendered} samples and marks {marked:?}"
    );
    part.arguments(false)?;
    part.run(1)?;
    let ran = part.world.sim().tick().0 - tick;
    let rendered = part.recorder.tape().kept.len() / 2;
    ensure!(
        ran == 1 && rendered == 1600 && part.new_play() == marked,
        "resumed for {ran} ticks, the recording holds {rendered} frames and marks {:?}",
        part.new_play()
    );
    Ok(())
}

/// An output that opens late begins at the tick its first batch arrives; a load
/// during the recording leaves the mark; and a refused batch marks nothing.
#[test]
fn the_first_batch_a_player_takes_marks_new_play() -> Check {
    let save = save_at(20)?;
    let mut late = Recording::new(&sounds(), &save, stereo(48_000))?;
    late.recorder.tape().deferred = true;
    late.run(3)?;
    ensure!(late.new_play().is_none(), "marked before the output opened");
    late.recorder.complete();
    late.run(1)?;
    let kept = late.recorder.tape().kept.len() / 2;
    ensure!(
        late.new_play() == Some((23, 800)) && kept == 1600,
        "opened late, a recording holds {kept} frames and marks {:?}",
        late.new_play()
    );
    late.world.session.load(&save)?;
    late.run(1)?;
    ensure!(late.new_play() == Some((23, 800)), "{:?}", late.new_play());

    let mut refused = Recording::new(&Audio::new(), &save, stereo(48_000))?;
    refused.run(1)?;
    ensure!(refused.new_play().is_none(), "{:?}", refused.new_play());
    Ok(())
}

#[test]
fn a_suspended_output_waits_for_the_player_to_accept_the_batch() -> Check {
    let save = save_at(20)?;
    for (bank, expected) in [(sounds(), Some((20, 800))), (Audio::new(), None)] {
        let mut part = Recording::new(&bank, &save, stereo(48_000))?;
        part.recorder.tape().deferred = true;
        part.serve()?;
        part.heard.suspend(true);
        part.recorder.complete();
        part.serve()?;
        ensure!(
            part.new_play().is_none(),
            "marked a queued batch while suspended: {:?}",
            part.new_play()
        );
        part.heard.suspend(false);
        part.world.session.advance(1)?;
        part.serve()?;
        let refusals = part.heard.counts().player(Count::Refusals);
        ensure!(
            part.new_play() == expected && refusals == u64::from(expected.is_none()),
            "on resume expected {expected:?}, got {:?} with {refusals} refusals",
            part.new_play()
        );
    }
    Ok(())
}
