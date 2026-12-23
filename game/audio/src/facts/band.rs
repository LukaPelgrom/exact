//! The level of one frequency band in a window of a render, in stereo and after
//! averaging the channels: whether a sound keeps its bass on a device that plays
//! `(left + right) / 2`, which peak and RMS over both channels cannot show.

use crate::Rendered;
use exact_game_core::math::sin_cos;
use std::ops::{Range, RangeInclusive};

/// The RMS amplitude of one frequency band over a window of a [`Rendered`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandLevel {
    /// Of both channels: the root of the mean of the left and right mean squares.
    pub stereo: f32,
    /// Of `(left + right) / 2`, frame by frame. Below `stereo` when the channels
    /// cancel, and zero when one is the other negated.
    pub mono: f32,
}

impl Rendered {
    /// The RMS of the band `hz` over `frames`, counted from the start of the mix like
    /// [`crate::Span`], so the whole render is `first..first + samples.len() / 2`.
    ///
    /// The window is rectangular. The band holds the DFT bins of exactly these `n`
    /// frames whose frequency `k * rate / n`, from 0 to the Nyquist frequency, lies in
    /// `hz`, ends included. The bins are weighted so that all of them together read
    /// the RMS of the window: bin 0, and bin `n / 2` when `n` is even, count once, the
    /// others twice. A sine of amplitude `a` on any other bin reads `a / √2`.
    ///
    /// Bins are `rate / n` Hz apart, and a tone that does not complete whole cycles
    /// in the window spreads into its neighbours, so leave a margin around it. A bin
    /// is compared with the ends in `f64`, exactly for windows of up to 2^28 frames,
    /// more than [`crate::Mixer::render`] writes, at rates below 2^26 Hz. Silence
    /// reads zero; a sample that is not finite makes the levels not finite.
    ///
    /// It measures `samples` as they are: clamped to ±1 by [`crate::Mixer::render`],
    /// or not by [`crate::Mixer::render_unclamped`]. It computes with the software
    /// sine and cosine of `exact_game_core::math`, IEEE arithmetic and `f64` sums, in
    /// time proportional to frames × bins in the band (a full band is quadratic in
    /// the window) and 8 bytes a frame.
    ///
    /// ```
    /// use exact_game_audio::{BandLevel, Rendered};
    /// // 50 Hz on the left, negated on the right: 400 ms at 48 kHz, from frame 1,000.
    /// let wave = |i: u32| 0.4 * (std::f32::consts::TAU * 50.0 * i as f32 / 48_000.0).sin();
    /// let samples = (0..19_200).flat_map(|i| [wave(i), -wave(i)]).collect();
    /// let mix = Rendered { rate: 48_000, first: 1_000, samples, ..Rendered::default() };
    /// let BandLevel { stereo, mono } = mix.band(1_000..20_200, 35.0..=110.0);
    /// assert!((stereo - 0.2828).abs() < 0.001 && mono < 0.001);
    /// ```
    ///
    /// # Panics
    /// When `frames` is empty or not within the render, the rate is zero, an end of
    /// `hz` is negative or not finite, `hz` is reversed, or no bin lies in `hz`.
    pub fn band(&self, frames: Range<u64>, hz: RangeInclusive<f32>) -> BandLevel {
        let (samples, _) = self.samples.as_chunks::<2>();
        let held = self.first..self.first.saturating_add(samples.len() as u64);
        let inside = held.start <= frames.start && frames.end <= held.end;
        assert!(
            inside && frames.start < frames.end,
            "frames {frames:?} are not a window of the render's {held:?}"
        );
        let (lo, hi) = (f64::from(*hz.start()), f64::from(*hz.end()));
        assert!(
            0.0 <= lo && lo <= hi && hi.is_finite(),
            "{hz:?} is not a band"
        );
        assert!(self.rate > 0, "the render has no rate");
        let at = |frame: u64| (frame - self.first) as usize;
        let window = &samples[at(frames.start)..at(frames.end)];
        let n = window.len();
        let rate = f64::from(self.rate);
        let bins = (0..=n / 2).filter(|&k| (lo..=hi).contains(&(k as f64 * rate / n as f64)));
        let mut bins = bins.peekable();
        assert!(
            bins.peek().is_some(),
            "no bin of the {n}-frame window lies in {hz:?}: bins are {} Hz apart",
            rate / n as f64
        );

        let turn = |j: usize| sin_cos((std::f64::consts::TAU * j as f64 / n as f64) as f32);
        let table: Vec<(f32, f32)> = (0..n).map(turn).collect();
        let mut squares = [0.0_f64; 3];
        for k in bins {
            let mut sums = [[0.0_f64; 2]; 3];
            let mut phase = 0;
            for frame in window {
                let (sin, cos) = table[phase];
                let [left, right] = frame.map(f64::from);
                // Average before summing so a loud pair that cancels cannot mask a quiet frame.
                let signals = [left, right, (left + right) / 2.0];
                for ([re, im], sample) in sums.iter_mut().zip(signals) {
                    *re += sample * f64::from(cos);
                    *im += sample * f64::from(sin);
                }
                phase += k;
                phase -= if phase >= n { n } else { 0 };
            }
            let weight = if k == 0 || 2 * k == n { 1.0 } else { 2.0 };
            for (square, [re, im]) in squares.iter_mut().zip(sums) {
                *square += weight * (re * re + im * im);
            }
        }
        let [left, right, mono] = squares;
        let mean = |squares: f64| (squares / (n as f64 * n as f64)).sqrt() as f32;
        BandLevel {
            stereo: mean((left + right) / 2.0),
            mono: mean(mono),
        }
    }
}

#[cfg(test)]
mod tests;
