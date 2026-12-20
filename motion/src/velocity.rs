//! A pointer-velocity estimate for hosts whose platform does not supply one.
//!
//! @ref LLP 1002 §2 (gestures: the platform recognizes; the engine follows)
//!
//! UIKit hands a pan its velocity; the DOM does not. A web host feeds pointer
//! samples here and reads a velocity at release to seed the spring. Recency-
//! weighted least squares over a short window: robust to a jittery last
//! sample, responsive to a flick.

use crate::property::Value;

/// How far back samples count, in seconds.
pub const WINDOW: f64 = 0.1;

const CAPACITY: usize = 16;

/// Recent `(time, x, y)` samples and the slope through them.
#[derive(Debug, Clone, Default)]
pub struct VelocityTracker {
    samples: Vec<(f64, f64, f64)>,
    head: usize,
}

impl VelocityTracker {
    /// Empty.
    pub fn new() -> VelocityTracker {
        VelocityTracker::default()
    }

    /// Forget every sample.
    pub fn reset(&mut self) {
        self.samples.clear();
        self.head = 0;
    }

    /// Record a sample. Non-finite or out-of-order samples are ignored; a
    /// second sample at the same time replaces the first (the value shown then).
    pub fn push(&mut self, time: f64, value: Value) {
        if !time.is_finite() || !value.is_finite() {
            return;
        }
        let len = self.samples.len();
        if len > 0 {
            let last_idx = (self.head + len - 1) & (CAPACITY - 1);
            let last = &mut self.samples[last_idx];
            if time < last.0 {
                return;
            }
            if last.0 == time {
                last.1 = value.x;
                last.2 = value.y;
                return;
            }
        }
        if len == CAPACITY {
            self.samples[self.head] = (time, value.x, value.y);
            self.head = (self.head + 1) & (CAPACITY - 1);
        } else {
            if len == 4 && self.samples.capacity() < CAPACITY {
                self.samples.reserve_exact(CAPACITY - len);
            }
            self.samples.push((time, value.x, value.y));
        }
    }

    /// Move every sample by `offset` when the origin they are measured from
    /// changes, so the next one continues them.
    pub(crate) fn shift(&mut self, offset: Value) {
        for (_, x, y) in &mut self.samples {
            *x += offset.x;
            *y += offset.y;
        }
    }

    /// Velocity at `now` in value units per second; zero with fewer than two
    /// samples inside the window.
    pub fn estimate(&self, now: f64) -> Value {
        if now.is_nan() {
            return Value::ZERO;
        }
        let len = self.samples.len();
        let mut start = 0;
        while start < len {
            let (t, _, _) = self.samples[(self.head + start) & (CAPACITY - 1)];
            if now - t <= WINDOW {
                break;
            }
            start += 1;
        }
        if len - start < 2 {
            return Value::ZERO;
        }
        // Weighted least-squares slope; weight decays linearly with age.
        let (mut sw, mut st, mut sx, mut sy) = (0.0, 0.0, 0.0, 0.0);
        for i in start..len {
            let (t, vx, vy) = self.samples[(self.head + i) & (CAPACITY - 1)];
            let w = 1.0 - (now - t) / WINDOW;
            sw += w;
            st += w * t;
            sx += w * vx;
            sy += w * vy;
        }
        let (mt, mx, my) = (st / sw, sx / sw, sy / sw);
        let (mut stt, mut stx, mut sty) = (0.0, 0.0, 0.0);
        for i in start..len {
            let (t, vx, vy) = self.samples[(self.head + i) & (CAPACITY - 1)];
            let w = 1.0 - (now - t) / WINDOW;
            let dt = t - mt;
            stt += w * dt * dt;
            stx += w * dt * (vx - mx);
            sty += w * dt * (vy - my);
        }
        if stt <= 0.0 {
            return Value::ZERO;
        }
        Value::new(stx / stt, sty / stt)
    }
}
