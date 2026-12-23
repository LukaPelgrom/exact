//! Offline deterministic audio mix facts for agent verification (LLP 1183.015 A3).
//!
//! [`AudioFacts`] reads pre-clamp master levels and onset times from [`Rendered`].
//! DC offset, loop seams and [`Rendered::band`] use the samples as rendered.

use crate::{BusId, Rendered};
use exact_game_core::math::ln;

mod band;
pub use band::BandLevel;

/// Summary of what a deterministic [`Rendered`] audio window actually produced.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioFacts {
    pub rate: u32,
    pub frame_count: usize,
    pub duration_seconds: f32,
    /// Maximum pre-clamp master peak amplitude across all rendered ticks.
    pub peak_linear: f32,
    /// Pre-clamp master peak in dBFS (`-120.0` when silent).
    pub peak_dbfs: f32,
    /// Maximum per-tick pre-clamp master RMS amplitude.
    pub rms_linear: f32,
    /// Master RMS in dBFS (`-120.0` when silent).
    pub rms_dbfs: f32,
    /// Total samples exceeding `|1.0|` on the master bus before output clamping.
    pub clipped_samples: u64,
    /// True when every rendered master tick was below the mixer's silence floor.
    pub silent: bool,
    /// Mean signed sample value across rendered stereo output.
    pub dc_offset: f32,
    /// Maximum channel jump between the last stereo frame and the first stereo frame.
    pub loop_seam_delta: f32,
    /// Earliest sound onset sample observed in this render, if any.
    pub first_onset_sample: Option<u64>,
    pub dropped_voices: usize,
    pub late_commands: usize,
}

fn linear_to_dbfs(amplitude: f32) -> f32 {
    if amplitude <= 1e-6 {
        -120.0
    } else {
        // 20 * log10(a) = 20 * ln(a) / ln(10)
        20.0 * ln(amplitude) / std::f32::consts::LN_10
    }
}

impl AudioFacts {
    /// Extracts deterministic mix health metrics from a [`Rendered`] buffer.
    pub fn from_rendered(rendered: &Rendered) -> Self {
        let samples = &rendered.samples;
        let (frames, _) = samples.as_chunks::<2>();
        let duration_seconds = match rendered.rate {
            0 => 0.0,
            rate => frames.len() as f32 / rate as f32,
        };

        let master_levels = rendered
            .levels
            .iter()
            .find(|(id, _)| *id == BusId::MASTER)
            .map(|(_, levels)| levels.as_slice())
            .unwrap_or_default();

        let mut peak_linear = 0.0_f32;
        let mut rms_linear = 0.0_f32;
        let mut clipped_samples = 0_u64;
        let mut silent = true;

        for level in master_levels {
            peak_linear = peak_linear.max(level.peak);
            rms_linear = rms_linear.max(level.rms);
            clipped_samples = clipped_samples.saturating_add(u64::from(level.clipped));
            silent &= level.silent;
        }
        if master_levels.is_empty() {
            peak_linear = samples.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
            silent = peak_linear <= 1.0 / 1_048_576.0;
        }

        let dc_offset = if samples.is_empty() {
            0.0
        } else {
            let sum: f64 = samples.iter().map(|&s| f64::from(s)).sum();
            (sum / samples.len() as f64) as f32
        };

        let loop_seam_delta = match frames {
            [[l0, r0], .., [l1, r1]] => (l1 - l0).abs().max((r1 - r0).abs()),
            _ => 0.0,
        };

        Self {
            rate: rendered.rate,
            frame_count: frames.len(),
            duration_seconds,
            peak_linear,
            peak_dbfs: linear_to_dbfs(peak_linear),
            rms_linear,
            rms_dbfs: linear_to_dbfs(rms_linear),
            clipped_samples,
            silent,
            dc_offset,
            loop_seam_delta,
            first_onset_sample: rendered.sounds.iter().map(|s| s.onset).min(),
            dropped_voices: rendered.dropped.len(),
            late_commands: rendered.late.len(),
        }
    }

    /// Checks this facts snapshot against declarative expectations, returning every
    /// violated rule with measured values.
    pub fn check(&self, expect: &AudioExpect) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        if expect.no_clipping && self.clipped_samples > 0 {
            errors.push(format!(
                "audio clipped {} samples pre-clamp (peak={:.3}, {:.1} dBFS)",
                self.clipped_samples, self.peak_linear, self.peak_dbfs
            ));
        }
        if expect.require_audible && self.silent {
            errors.push(format!(
                "audio mix was silent (peak={:.6}, {:.1} dBFS)",
                self.peak_linear, self.peak_dbfs
            ));
        }
        let seam = self.loop_seam_delta;
        if let Some(max) = expect.max_loop_seam.filter(|&max| seam > max) {
            errors.push(format!(
                "loop seam discontinuity {seam:.4} exceeds max {max:.4}"
            ));
        }
        let dc = self.dc_offset;
        if let Some(max) = expect.max_dc_offset.filter(|&max| dc.abs() > max) {
            errors.push(format!("dc offset {dc:.4} exceeds max {max:.4}"));
        }
        let dropped = self.dropped_voices;
        if let Some(max) = expect.max_dropped_voices.filter(|&max| dropped > max) {
            errors.push(format!("dropped {dropped} voices (max {max})"));
        }
        let late = self.late_commands;
        if let Some(max) = expect.max_late_commands.filter(|&max| late > max) {
            errors.push(format!("{late} late audio commands (max {max})"));
        }
        match (expect.max_onset_latency, self.first_onset_sample) {
            (Some(_), None) => errors.push("expected an audible onset span, found none".into()),
            (Some((trigger, max)), Some(onset)) => {
                let latency = onset.saturating_sub(trigger);
                if latency > max {
                    errors.push(format!("onset latency {latency} samples exceeds max {max}"));
                }
            }
            (None, _) => {}
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// Declarative assertions for [`AudioFacts::check`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioExpect {
    pub no_clipping: bool,
    pub require_audible: bool,
    pub max_loop_seam: Option<f32>,
    pub max_dc_offset: Option<f32>,
    pub max_dropped_voices: Option<usize>,
    pub max_late_commands: Option<usize>,
    pub max_onset_latency: Option<(u64, u64)>,
}

impl AudioExpect {
    /// Strict defaults for normal game audio checks: audible, zero clipping,
    /// zero dropped voices, zero late commands.
    pub fn clean_audible() -> Self {
        Self {
            no_clipping: true,
            require_audible: true,
            max_dc_offset: Some(0.05),
            max_dropped_voices: Some(0),
            max_late_commands: Some(0),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests;
