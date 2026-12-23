//! Check [`Mixer`]'s "One bus alone" example against the full mix's levels,
//! timeline and dropped sounds. A silent copy of the hum lets us compare samples.

#[macro_use]
mod common;

use common::*;
use exact_game_audio::*;
use exact_game_core::{math::sin, CueKey, Tick, Track};
use std::ops::Range;

const TICKS: u64 = 48;
/// When the hum voice leaves the music bus for the effects bus, and when it returns.
const CROSSED: Range<u64> = 30..37;

#[derive(Clone, Copy, PartialEq)]
enum Wrong {
    /// The other buses are left at unity.
    Unmuted,
    /// The mute starts on the first game tick.
    MutedLate,
    /// Sounds on the master bus stay there.
    MasterStays,
    /// The other buses share one muted bus.
    Shared,
}

/// A charge that loops every 18 ticks, an impact, a filtered hiss, and a low hum,
/// which is `hum` times full scale.
fn bank(hum: f32) -> Audio {
    let wave = |frames: u32, step: f32, peak: f32| {
        let frame = |i| {
            let x = sin(i as f32 * step) * peak * 32_767.0;
            [x as i16, (x * -0.6) as i16]
        };
        Source::Samples(Samples::stereo(
            RATE,
            (0..frames).flat_map(frame).collect::<Vec<_>>(),
        ))
    };
    let hiss = Noise {
        seconds: 0.2,
        envelope: Envelope::default(),
    };
    Audio::new()
        .bus("music")
        .bus("effects")
        .sound("charge", wave(14_400, 0.041, 0.6))
        .sound("impact", wave(7_000, 0.102, 0.9))
        .sound("hiss", Source::Noise(hiss))
        .filter("hiss", Filter::low_pass(2_000.0))
        .sound("hum", wave(9_600, 0.0065, hum))
}

/// The charge stops where it wraps as the impact starts. The hum's gain falls, and
/// before that ramp is done the hum crosses the master bus to the effects bus. Both
/// buses change gain, and more one-shots start at tick 46 than there are slots, the
/// last of them on the master bus.
fn fight() -> Batch {
    let at = |tick, kind| AudioCommand::at(Tick(tick), kind);
    let voice = |name, bus, gain| VoiceState {
        sound: SoundId::named(name),
        bus,
        gain: Track::constant(gain),
        pitch: Track::constant(1.0),
        place: None,
    };
    let play = |tick, n, name, bus, gain| {
        let key = CueKey {
            tick: Tick(tick),
            kind: PLAY.id,
            source: None,
            n,
        };
        let play = Play {
            sound: SoundId::named(name),
            bus,
            gain: Gain::new(gain),
            pitch: Pitch::new(1.13),
            place: None,
        };
        at(tick, AudioKind::Play { key, play })
    };
    let gain = |bus, gain| AudioKind::BusGain {
        bus,
        gain: Gain::new(gain),
    };
    let (charge, hum) = (VoiceKey::Instance(1), VoiceKey::Instance(2));
    let moved = |tick, offset, bus, gain| AudioCommand {
        at: Tick(tick),
        offset,
        kind: AudioKind::Change {
            key: hum,
            voice: voice("hum", bus, gain),
        },
    };
    let start = |key, voice| AudioKind::Start { key, voice };
    let mut charging = voice("charge", EFFECTS, 0.8);
    charging.gain.target = 0.1;
    charging.gain.ticks = 1;
    let mut commands = vec![
        at(0, start(charge, charging)),
        at(0, start(hum, voice("hum", MUSIC, 0.8))),
        at(5, gain(EFFECTS, 0.5)),
        at(9, gain(MUSIC, 1.5)),
        at(18, AudioKind::Stop { key: charge }),
        play(18, 0, "impact", EFFECTS, 0.7),
        play(20, 0, "hiss", EFFECTS, 0.3),
        play(22, 0, "hum", BusId::MASTER, 0.4),
        moved(CROSSED.start, 0, MUSIC, 0.2),
        moved(CROSSED.start, 300, BusId::MASTER, 0.2),
        moved(CROSSED.start, 500, EFFECTS, 0.2),
        moved(CROSSED.end, 0, MUSIC, 0.8),
    ];
    commands.extend((0..300).map(|n| match n % 3 {
        0 => play(46, n, "impact", EFFECTS, 0.01),
        1 => play(46, n, "hum", MUSIC, 0.01),
        _ => play(46, n, "hum", BusId::MASTER, 0.01),
    }));
    Stream::begin(1, Tick(0), RATE, HZ).batch(commands)
}

fn prepare(bank: &Audio, commands: impl IntoIterator<Item = AudioCommand>) -> Mixer {
    let mut mixer = Mixer::new(RATE, bank);
    let mut before = Stream::begin(0, Tick(0), RATE, HZ);
    mixer.push(&before.batch(commands)).unwrap();
    rendered(&mut mixer, 0..1).unwrap();
    mixer
}

/// A mixer that plays `batch` and is heard on `bus` alone.
fn alone(bus: BusId, batch: &Batch, wrong: Option<Wrong>) -> Mixer {
    let bank = bank(0.7);
    let others: Vec<_> = bank
        .buses()
        .filter(|(other, _)| *other != bus)
        .map(|(other, name)| (other, format!("muted {name}")))
        .collect();
    let with_muted = others.iter().fold(bank, |bank, (_, name)| bank.bus(name));
    let gain = match wrong {
        Some(Wrong::Unmuted) => Gain::UNITY,
        _ => Gain::ZERO,
    };
    let mutes = others.iter().map(|(_, name)| {
        let bus = BusId::named(name);
        AudioCommand::at(Tick(0), AudioKind::BusGain { bus, gain })
    });
    let mut only = batch.clone();
    let mut mixer = if wrong == Some(Wrong::MutedLate) {
        only.commands.splice(1..1, mutes);
        prepare(&with_muted, [])
    } else {
        prepare(&with_muted, mutes)
    };
    for command in &mut only.commands {
        let on = match &mut command.kind {
            AudioKind::Play { play, .. } => &mut play.bus,
            AudioKind::Start { voice, .. } | AudioKind::Change { voice, .. } => &mut voice.bus,
            _ => continue,
        };
        if *on == BusId::MASTER && wrong == Some(Wrong::MasterStays) {
            continue;
        }
        if let Some((_, name)) = others.iter().find(|(other, _)| other == on) {
            *on = match wrong {
                Some(Wrong::Shared) => BusId::named(&others[0].1),
                _ => BusId::named(name),
            };
        }
    }
    mixer.push(&only).unwrap();
    mixer
}

fn unclamped(mixer: &mut Mixer, ticks: Range<u64>) -> Rendered {
    let mut out = Rendered::default();
    let ticks = Tick(ticks.start)..Tick(ticks.end);
    mixer.render_unclamped(ticks, HZ, &mut out).unwrap();
    out
}

fn full(hum: f32, batch: &Batch) -> Mixer {
    let mut mixer = prepare(&bank(hum), []);
    mixer.push(batch).unwrap();
    mixer
}

fn heard_alone(wrong: Option<Wrong>) -> Check {
    let batch = fight();
    let mix = unclamped(&mut full(0.7, &batch), 0..TICKS);
    ensure!(!mix.dropped.is_empty(), "no start was dropped");
    let effects = unclamped(&mut alone(EFFECTS, &batch, wrong), 0..TICKS);
    let music = unclamped(&mut alone(MUSIC, &batch, wrong), 0..TICKS);
    for (bus, one) in [(EFFECTS, &effects), (MUSIC, &music)] {
        let levels = mix.bus(bus);
        ensure!(one.master().len() == levels.len(), "the tick counts differ");
        for (tick, (a, b)) in one.master().iter().zip(levels).enumerate() {
            ensure!(a == b, "levels differ on {bus:?} at tick {tick}");
        }
        let time = |s: &Span| (s.key, s.sound, s.onset, s.from, s.end);
        ensure!(
            one.first == mix.first && one.sounds.iter().map(time).eq(mix.sounds.iter().map(time)),
            "the timelines differ"
        );
        ensure!(one.dropped == mix.dropped, "the drops differ");
    }
    // With a silent hum, all else in the full mix is on the effects bus.
    let control = unclamped(&mut full(0.0, &batch), 0..TICKS);
    ensure!(
        effects.samples.len() == control.samples.len(),
        "the frame counts differ"
    );
    let pairs = effects.samples.iter().zip(&control.samples).enumerate();
    let mut differs = pairs.filter(|(_, (a, b))| a.to_bits() != b.to_bits());
    let differs = differs.find(|(i, _)| !CROSSED.contains(&(*i as u64 / 2 / TICK)));
    ensure!(differs.is_none(), "a sample differs at {differs:?}");
    // Two parts joined where the charge wraps are the whole.
    let mut parts = alone(EFFECTS, &batch, wrong);
    let mut joined = unclamped(&mut parts, 0..18).samples;
    joined.extend(unclamped(&mut parts, 18..TICKS).samples);
    ensure!(joined == effects.samples, "the joined parts differ");
    Ok(())
}

#[test]
fn a_bus_is_heard_alone_as_it_is_in_the_mix() {
    heard_alone(None).unwrap();
}

#[test]
fn shortening_the_first_tick_keeps_the_gain_tracks_in_step() {
    let batch = fight();
    let shortened = |mut mixer: Mixer| {
        mixer.shift(-200).unwrap();
        unclamped(&mut mixer, 0..1)
    };
    let mix = shortened(full(0.7, &batch));
    let effects = shortened(alone(EFFECTS, &batch, None));
    assert_eq!(effects.master(), mix.bus(EFFECTS));

    // Without the silent tick the full mixer clips the tick's start at frame zero.
    let mut unprepared = Mixer::new(RATE, &bank(0.7));
    unprepared.push(&batch).unwrap();
    assert_ne!(effects.master(), shortened(unprepared).bus(EFFECTS));
}

#[test]
fn seeded_other_buses_left_unmuted_are_refused() {
    refused(heard_alone(Some(Wrong::Unmuted)), "at tick 0");
}

#[test]
fn seeded_other_buses_muted_in_the_games_history_are_refused() {
    refused(heard_alone(Some(Wrong::MutedLate)), "at tick 0");
}

#[test]
fn seeded_sounds_left_on_the_master_bus_are_refused() {
    refused(heard_alone(Some(Wrong::MasterStays)), "at tick 22");
}

#[test]
fn seeded_one_muted_bus_for_all_the_others_is_refused() {
    refused(heard_alone(Some(Wrong::Shared)), "at tick 30");
}
