use super::*;
use crate::{
    Audio, AudioCommand, AudioFacts, AudioKind, BusId, Gain, Mixer, Pitch, Play, Samples, SoundId,
    Source, Stream, PLAY,
};
use exact_game_core::{CueKey, Tick};
use std::f64::consts::TAU;
use std::panic::{catch_unwind, AssertUnwindSafe};

const RATE: u32 = 48_000;
/// 400 ms: bins 2.5 Hz apart, the band 35 to 110 Hz bins 14 to 44.
const FRAMES: u64 = 19_200;
const BASS: RangeInclusive<f32> = 35.0..=110.0;

fn sine(hz: f64, amplitude: f64, i: u64) -> f32 {
    (amplitude * (TAU * hz * i as f64 / f64::from(RATE)).sin()) as f32
}

/// `frames` stereo frames from `first`, each made by `frame` from its index.
fn render(first: u64, frames: u64, frame: impl FnMut(u64) -> [f32; 2]) -> Rendered {
    Rendered {
        rate: RATE,
        first,
        samples: (0..frames).flat_map(frame).collect(),
        ..Rendered::default()
    }
}

type Frame = fn(u64) -> [f32; 2];

/// Three fixtures, each 0.4 at its peak, with the stereo and mono RMS of
/// their 35 to 110 Hz band: 50 Hz on both channels, 50 Hz with the right negated,
/// and 500 Hz on both.
fn fixtures() -> [(f64, f64, Frame); 3] {
    let full = 0.4 / 2.0_f64.sqrt();
    [
        (full, full, |i| [sine(50.0, 0.4, i); 2]),
        (full, 0.0, |i| [sine(50.0, 0.4, i), -sine(50.0, 0.4, i)]),
        (0.0, 0.0, |i| [sine(500.0, 0.4, i); 2]),
    ]
}

/// The band's mean square of one signal by the DFT's definition, with the host's
/// trigonometry: the reference the table-driven sum answers to.
fn reference(signal: &[f64], rate: f64, hz: RangeInclusive<f64>) -> f64 {
    let n = signal.len();
    let mut squares = 0.0;
    for k in (0..=n / 2).filter(|&k| hz.contains(&(k as f64 * rate / n as f64))) {
        let angle = |j: usize| TAU * (k * j % n) as f64 / n as f64;
        let re: f64 = signal
            .iter()
            .enumerate()
            .map(|(j, x)| x * angle(j).cos())
            .sum();
        let im: f64 = signal
            .iter()
            .enumerate()
            .map(|(j, x)| x * angle(j).sin())
            .sum();
        squares += if k == 0 || 2 * k == n { 1.0 } else { 2.0 } * (re * re + im * im);
    }
    squares / (n * n) as f64
}

fn close(got: BandLevel, stereo: f64, mono: f64, within: f64) {
    let (ds, dm) = (f64::from(got.stereo) - stereo, f64::from(got.mono) - mono);
    assert!(
        ds.abs() <= within && dm.abs() <= within,
        "{got:?}, expected stereo {stereo} and mono {mono} within {within}"
    );
}

#[test]
fn cancellation_is_told_from_missing_bass() {
    for (stereo, mono, frame) in fixtures() {
        let mix = render(0, FRAMES, frame);
        close(mix.band(0..FRAMES, BASS), stereo, mono, 0.001);

        let channel = |c: usize| mix.samples.iter().skip(c).step_by(2).map(|&x| f64::from(x));
        let (left, right): (Vec<f64>, Vec<f64>) = (channel(0).collect(), channel(1).collect());
        let mono: Vec<f64> = left
            .iter()
            .zip(&right)
            .map(|(l, r)| (l + r) / 2.0)
            .collect();
        let hz = 35.0..=110.0;
        let stereo =
            (reference(&left, 48e3, hz.clone()) + reference(&right, 48e3, hz.clone())) / 2.0;
        close(
            mix.band(0..FRAMES, BASS),
            stereo.sqrt(),
            reference(&mono, 48e3, hz).sqrt(),
            1e-6,
        );
    }
}

#[test]
fn the_same_window_reads_the_same_wherever_it_lies() {
    for (_, _, frame) in fixtures() {
        let alone = render(0, FRAMES, frame).band(0..FRAMES, BASS);
        // 4,800 frames of silence before it, a render that starts at frame 1,000, and
        // a loud note after it: a low one and a high one.
        let shifted = render(1_000, 4_800 + FRAMES + 4_800, |i| match i {
            0..4_800 => [0.0; 2],
            i if i < 4_800 + FRAMES => frame(i - 4_800),
            i => [
                sine(70.0, 0.9, i + 100) + sine(500.0, 0.9, i + 10),
                -sine(70.0, 0.9, i + 100),
            ],
        });
        assert_eq!(shifted.band(5_800..5_800 + FRAMES, BASS), alone);
        assert_ne!(shifted.band(5_801..5_801 + FRAMES, BASS), alone);
    }
}

#[test]
fn unequal_channels_average_to_their_mean() {
    let mix = render(0, FRAMES, |i| [sine(50.0, 0.4, i), sine(50.0, 0.2, i)]);
    let (stereo, mono) = ((0.08_f64 + 0.02) / 2.0, 0.3 / 2.0_f64.sqrt());
    close(mix.band(0..FRAMES, BASS), stereo.sqrt(), mono, 1e-5);
}

#[test]
fn every_bin_together_is_the_rms_of_odd_and_even_windows() {
    // Bin 0 and the Nyquist bin of an even window count once; the highest bin of an
    // odd window, 2 of 5, counts twice like every other.
    let cosine = |k: f64, n: f64| move |i: u64| [(TAU * k * i as f64 / n).cos() as f32; 2];
    let five = Rendered {
        rate: 5,
        ..render(0, 5, cosine(2.0, 5.0))
    };
    close(
        five.band(0..5, 2.0..=2.0),
        0.5_f64.sqrt(),
        0.5_f64.sqrt(),
        1e-6,
    );
    let six = Rendered {
        rate: 6,
        ..render(0, 6, cosine(3.0, 6.0))
    };
    close(six.band(0..6, 3.0..=3.0), 1.0, 1.0, 1e-6);
    close(
        render(0, 1, |_| [0.25, -0.5]).band(0..1, 0.0..=0.0),
        0.395_284_7,
        0.125,
        1e-6,
    );

    let mut seed = 7_u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1 << 24) as f32 - 0.5
    };
    for n in [7, 8, 255, 256] {
        let mix = render(0, n, |_| [noise(), noise()]);
        let squares = |f: fn(&[f32]) -> f32| {
            let sum: f64 = mix.samples.chunks(2).map(|x| f64::from(f(x)).powi(2)).sum();
            (sum / n as f64).sqrt()
        };
        let stereo = squares(|x| x[0]).hypot(squares(|x| x[1])) / 2.0_f64.sqrt();
        close(
            mix.band(0..n, 0.0..=24_000.0),
            stereo,
            squares(|x| (x[0] + x[1]) / 2.0),
            1e-6,
        );
    }
}

#[test]
fn band_ends_are_included_and_silence_reads_zero() {
    let mix = render(0, FRAMES, |i| [sine(50.0, 0.4, i); 2]);
    close(mix.band(0..FRAMES, 50.0..=50.0), 0.2828, 0.2828, 1e-4);
    let past = f32::from_bits(50.0_f32.to_bits() + 1);
    close(mix.band(0..FRAMES, past..=60.0), 0.0, 0.0, 1e-6);
    // A band that crosses the Nyquist frequency measures the bins below it.
    let top = render(0, 2, |i| [if i == 0 { 1.0 } else { -1.0 }; 2]);
    close(top.band(0..2, 1.0..=f32::MAX), 1.0, 1.0, 1e-6);
    let silence = render(0, FRAMES, |_| [0.0; 2]).band(0..FRAMES, BASS);
    assert_eq!(
        silence,
        BandLevel {
            stereo: 0.0,
            mono: 0.0
        }
    );
    let fast = Rendered {
        rate: u32::MAX,
        ..render(0, 3, |_| [0.5; 2])
    };
    close(fast.band(0..3, 0.0..=0.0), 0.5, 0.5, 1e-6);
    // 50 Hz is bin 11 of 10,560 frames, and 24 kHz bin 79 of 158, exactly: neither
    // is lost to rounding the spacing of the bins.
    let tone = render(0, 10_560, |i| [sine(50.0, 0.4, i); 2]);
    close(tone.band(0..10_560, 50.0..=50.0), 0.2828, 0.2828, 1e-4);
    let nyquist = render(0, 158, |i| [if i % 2 == 0 { 0.5 } else { -0.5 }; 2]);
    close(nyquist.band(0..158, 0.0..=24_000.0), 0.5, 0.5, 1e-6);
    close(nyquist.band(0..158, 24_000.0..=24_000.0), 0.5, 0.5, 1e-6);
}

#[test]
fn a_large_sample_does_not_hide_the_average_of_a_later_frame() {
    // Averaged frame by frame, the channels are 0 and then 1: a level of 0.5 at 0 Hz.
    let mix = render(0, 2, |i| if i == 0 { [2e16, -2e16] } else { [1.0, 1.0] });
    assert_eq!(mix.band(0..2, 0.0..=0.0).mono, 0.5);
}

#[test]
fn a_sample_that_is_not_finite_spoils_the_level() {
    for bad in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
        let mut mix = render(0, 64, |i| [sine(3_000.0, 0.4, i); 2]);
        mix.samples[11] = bad;
        let level = mix.band(0..64, 0.0..=24_000.0);
        assert!(
            !level.stereo.is_finite() && !level.mono.is_finite(),
            "{level:?}"
        );
        // Not if it lies outside the window.
        let level = mix.band(6..64, 0.0..=24_000.0);
        assert!(
            level.stereo.is_finite() && level.mono.is_finite(),
            "{level:?}"
        );
    }
}

#[test]
fn a_window_or_band_that_cannot_be_measured_is_refused() {
    let mix = render(100, 1_000, |i| [sine(50.0, 0.4, i); 2]);
    let refused = |frames: Range<u64>, hz: RangeInclusive<f32>, mix: &Rendered| {
        let caught = catch_unwind(AssertUnwindSafe(|| mix.band(frames.clone(), hz.clone())));
        assert!(caught.is_err(), "{frames:?} {hz:?} was measured");
    };
    let start_past_end = Range {
        start: 600,
        end: 500,
    };
    for frames in [100..100, start_past_end, 99..500, 100..1_101, 0..u64::MAX] {
        refused(frames, 0.0..=100.0, &mix);
    }
    for hz in [
        f32::NAN..=100.0,
        0.0..=f32::NAN,
        -1.0..=100.0,
        0.0..=f32::INFINITY,
    ] {
        refused(100..1_100, hz, &mix);
    }
    let reversed = RangeInclusive::new(100.0, 50.0);
    refused(100..1_100, reversed, &mix);
    // Bins are 48 Hz apart; none lies between 50 and 90 Hz or above 24 kHz.
    refused(100..1_100, 50.0..=90.0, &mix);
    refused(100..1_100, 24_001.0..=30_000.0, &mix);
    refused(
        100..1_100,
        0.0..=100.0,
        &Rendered {
            rate: 0,
            ..mix.clone()
        },
    );

    // A render whose last frames reach the end of the count, and one with half a frame.
    let late = render(u64::MAX - 10, 10, |_| [0.5; 2]);
    close(
        late.band(u64::MAX - 10..u64::MAX, 0.0..=0.0),
        0.5,
        0.5,
        1e-6,
    );
    refused(u64::MAX - 11..u64::MAX, 0.0..=0.0, &late);
    let mut odd = render(0, 3, |_| [0.5; 2]);
    odd.samples.pop();
    close(odd.band(0..2, 0.0..=0.0), 0.5, 0.5, 1e-6);
    refused(0..3, 0.0..=0.0, &odd);
}

/// Plays `samples` at frame 300 of tick 1 at `gain`, and renders ticks 0 to 29.
fn mixed(samples: Vec<i16>, gain: f32, clamp: bool) -> Rendered {
    let bank = Audio::new().sound("hit", Source::Samples(Samples::stereo(RATE, samples)));
    let mut mixer = Mixer::new(RATE, &bank);
    let mut stream = Stream::begin(1, Tick(0), RATE, 60);
    let key = CueKey {
        tick: Tick(1),
        kind: PLAY.id,
        source: None,
        n: 0,
    };
    let sound = SoundId::named("hit");
    let play = Play {
        sound,
        bus: BusId::MASTER,
        gain: Gain::new(gain),
        pitch: Pitch::UNITY,
        place: None,
    };
    let kind = AudioKind::Play { key, play };
    mixer
        .push(&stream.batch([AudioCommand {
            at: Tick(1),
            offset: 300,
            kind,
        }]))
        .unwrap();
    let mut out = Rendered::default();
    match clamp {
        true => mixer.render(Tick(0)..Tick(30), 60, &mut out),
        false => mixer.render_unclamped(Tick(0)..Tick(30), 60, &mut out),
    }
    .unwrap();
    out
}

#[test]
fn a_mix_that_cancels_on_one_speaker_keeps_its_peak_rms_and_clipping() {
    let wave = |sign: f64| {
        let frame = move |i: u64| {
            [0.4, 0.4 * sign]
                .map(|a| (a * (TAU * 50.0 * i as f64 / 48e3).sin() * 32_767.0).round() as i16)
        };
        (0..FRAMES + 2_000).flat_map(frame).collect::<Vec<_>>()
    };
    let (same, opposite) = (mixed(wave(1.0), 1.0, true), mixed(wave(-1.0), 1.0, true));
    let facts = |mix: &Rendered| {
        let f = AudioFacts::from_rendered(mix);
        (
            f.peak_linear,
            f.rms_linear,
            f.clipped_samples,
            f.silent,
            f.first_onset_sample,
        )
    };
    assert_eq!(facts(&same), facts(&opposite));
    assert_eq!(same.master(), opposite.master());

    let onset = same.sounds[0].onset;
    assert_eq!(onset, 800 + 300);
    let (heard, cancelled) = (
        same.band(onset..onset + FRAMES, BASS),
        opposite.band(onset..onset + FRAMES, BASS),
    );
    assert!(
        heard.mono > 0.28 && (heard.stereo - heard.mono).abs() < 1e-6,
        "{heard:?}"
    );
    assert!(
        cancelled.stereo > 0.28 && cancelled.mono < 1e-6,
        "{cancelled:?}"
    );
    assert_eq!(heard.stereo, cancelled.stereo);
    // Before the sound began, nothing.
    assert_eq!(
        same.band(0..onset, BASS),
        BandLevel {
            stereo: 0.0,
            mono: 0.0
        }
    );

    // Three times as loud: clamped, the level falls short of three times; not clamped,
    // it is three times.
    let (clamped, loud) = (mixed(wave(1.0), 3.0, true), mixed(wave(1.0), 3.0, false));
    let window = onset + 1_000..onset + 1_000 + FRAMES;
    let quiet = same.band(window.clone(), BASS);
    let (clamped, loud) = (clamped.band(window.clone(), BASS), loud.band(window, BASS));
    assert!(
        (loud.stereo / quiet.stereo - 3.0).abs() < 1e-4,
        "{loud:?} {quiet:?}"
    );
    assert!(clamped.stereo < loud.stereo - 0.05, "{clamped:?} {loud:?}");
}
