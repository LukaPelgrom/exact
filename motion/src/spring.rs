//! The spring: the one timing function CSS does not have.
//!
//! @ref LLP 1002 §2 (declared deviation: `-exact-spring()`)
//!
//! A damped harmonic oscillator in closed form, sampled at true elapsed time
//! from its anchor, so a sample depends on the clock and never on the frame
//! cadence that reached it. Its duration is not authored; it is derived from
//! when the spring comes to rest.
//!
//! On the web the same closed form is *lowered*, not evaluated per frame: the
//! evaluator samples it once into keyframes ([`keyframes`]) and the browser
//! plays them through the Web Animations API. One curve, two executors.

use crate::math;

/// A spring's physical parameters, `-exact-spring(stiffness, damping, mass)`.
/// WebKit's own `spring()` takes mass first and an initial velocity, which
/// here comes from the value's motion at start (LLP 1081 §1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringConfig {
    /// Spring constant. Larger pulls harder toward the target.
    pub stiffness: f64,
    /// Damping coefficient. `2·sqrt(stiffness·mass)` is critical damping.
    pub damping: f64,
    /// Mass of the animated body. Larger responds more slowly.
    pub mass: f64,
}

impl Default for SpringConfig {
    fn default() -> Self {
        SpringConfig {
            stiffness: 100.0,
            damping: 10.0,
            mass: 1.0,
        }
    }
}

/// Why a spring configuration was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpringError {
    /// A parameter was infinite or NaN: which one.
    NonFinite(&'static str),
    /// Stiffness must be positive.
    NonPositiveStiffness,
    /// Damping must be nonnegative.
    NegativeDamping,
    /// Mass must be positive.
    NonPositiveMass,
    /// Finite parameters produced coefficients or samples outside f64's range.
    OutOfRange,
}

impl std::fmt::Display for SpringError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SpringError::NonFinite("stiffness") => "a spring's stiffness is finite",
            SpringError::NonFinite("damping") => "a spring's damping is finite",
            SpringError::NonFinite(_) => "a spring's mass is finite",
            SpringError::NonPositiveStiffness => "a spring's stiffness is above 0",
            SpringError::NegativeDamping => "a spring's damping is 0 or more",
            SpringError::NonPositiveMass => "a spring's mass is above 0",
            SpringError::OutOfRange => {
                "the spring's stiffness or damping is too large for its mass to compute its motion: use a larger mass, or a smaller stiffness or damping"
            }
        })
    }
}

/// Below this displacement and speed, the spring is at rest. Absolute, in the
/// property's own units — a thousandth of a point, degree, or opacity.
pub const REST_THRESHOLD: f64 = 1e-3;

/// Longest a spring may run before it is snapped to its target.
pub const MAX_DURATION: f64 = 10.0;

/// Samples per second when lowering to keyframes or scanning for rest.
pub const SAMPLE_RATE: f64 = 240.0;

/// One sample: the spring's state relative to its target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringSample {
    /// Distance from the target.
    pub displacement: f64,
    /// Rate of change of displacement.
    pub velocity: f64,
}

impl SpringSample {
    /// Whether both displacement and speed are under [`REST_THRESHOLD`].
    pub fn at_rest(self) -> bool {
        self.displacement.abs() < REST_THRESHOLD && self.velocity.abs() < REST_THRESHOLD
    }
}

impl SpringConfig {
    /// Check the parameters. Validated once, at the boundary.
    pub fn validate(&self) -> Result<(), SpringError> {
        for (value, name) in [
            (self.stiffness, "stiffness"),
            (self.damping, "damping"),
            (self.mass, "mass"),
        ] {
            if !value.is_finite() {
                return Err(SpringError::NonFinite(name));
            }
        }
        if self.stiffness <= 0.0 {
            return Err(SpringError::NonPositiveStiffness);
        }
        if self.damping < 0.0 {
            return Err(SpringError::NegativeDamping);
        }
        if self.mass <= 0.0 {
            return Err(SpringError::NonPositiveMass);
        }
        let alpha = self.damping / (2.0 * self.mass);
        let omega_squared = self.stiffness / self.mass;
        let discriminant = alpha * alpha - omega_squared;
        if !alpha.is_finite() || !omega_squared.is_finite() || !discriminant.is_finite() {
            return Err(SpringError::OutOfRange);
        }
        for elapsed in [0.0, 1.0 / SAMPLE_RATE, MAX_DURATION] {
            for velocity in [f32::MAX as f64, -(f32::MAX as f64)] {
                let sample = self.sample(f32::MAX as f64, velocity, elapsed);
                if !sample.displacement.is_finite() || !sample.velocity.is_finite() {
                    return Err(SpringError::OutOfRange);
                }
            }
        }
        Ok(())
    }

    /// Whether every parameter is finite.
    pub fn is_finite(&self) -> bool {
        self.stiffness.is_finite() && self.damping.is_finite() && self.mass.is_finite()
    }

    /// The state at `elapsed` seconds after being released at `displacement`
    /// from the target with `velocity`. Closed form in all three regimes.
    pub fn sample(&self, displacement: f64, velocity: f64, elapsed: f64) -> SpringSample {
        let regime = Regime::new(self);
        Lane::new(regime, displacement, velocity).sample_at(
            regime.at(elapsed),
            self,
            displacement,
            velocity,
            elapsed,
        )
    }

    fn sample_extreme(&self, displacement: f64, velocity: f64, elapsed: f64) -> SpringSample {
        if elapsed == 0.0 {
            return SpringSample {
                displacement,
                velocity,
            };
        }
        let scale = displacement.abs().max(velocity.abs());
        if scale > f32::MAX as f64 {
            // The oscillator is linear in both initial values. Evaluate a
            // unit-sized release, then bound a result beyond f64's range.
            let unit = self.sample_unscaled(displacement / scale, velocity / scale, elapsed);
            let restore = |value: f64| {
                let scaled = value * scale;
                if scaled.is_infinite() {
                    f64::MAX.copysign(scaled)
                } else {
                    scaled
                }
            };
            return SpringSample {
                displacement: restore(unit.displacement),
                velocity: restore(unit.velocity),
            };
        }
        self.sample_unscaled(displacement, velocity, elapsed)
    }

    fn sample_unscaled(&self, displacement: f64, velocity: f64, elapsed: f64) -> SpringSample {
        let alpha = self.damping / (2.0 * self.mass);
        let omega_squared = self.stiffness / self.mass;
        let discriminant = alpha * alpha - omega_squared;
        let epsilon = omega_squared * 1.0e-12;
        let (x, v) = if discriminant < -epsilon {
            let decay = math::exp(-alpha * elapsed);
            let omega_d = math::sqrt(-discriminant);
            let a = displacement;
            let b = (velocity + alpha * displacement) / omega_d;
            let phase = omega_d * elapsed;
            let cosine = math::cos(phase);
            let sine = math::sin(phase);
            if b.is_finite() {
                (
                    decay * (a * cosine + b * sine),
                    decay
                        * ((-alpha * a + b * omega_d) * cosine + (-alpha * b - a * omega_d) * sine),
                )
            } else {
                // The coefficient can overflow for a tiny frequency even
                // though its product with sin(omega_d * elapsed) is finite.
                let sine_over_omega = sine / omega_d;
                (
                    decay * (a * cosine + velocity * sine_over_omega + alpha * a * sine_over_omega),
                    decay
                        * (velocity * cosine
                            - alpha * velocity * sine_over_omega
                            - omega_squared * a * sine_over_omega),
                )
            }
        } else if discriminant.abs() <= epsilon {
            let decay = math::exp(-alpha * elapsed);
            let a = displacement;
            let b = velocity + alpha * displacement;
            (
                decay * (a + b * elapsed),
                decay * (b - alpha * (a + b * elapsed)),
            )
        } else {
            let root = math::sqrt(discriminant);
            let r1 = -omega_squared / (alpha + root);
            let r2 = -alpha - root;
            let e1 = math::exp(r1 * elapsed);
            let e2 = math::exp(r2 * elapsed);
            let phi = -e1 * math::expm1((r2 - r1) * elapsed) / (r1 - r2);
            let moving = velocity - r1 * displacement;
            (
                displacement * e1 + moving * phi,
                r1 * displacement * e1 + moving * (r1 * phi + e2),
            )
        };
        SpringSample {
            displacement: x,
            velocity: v,
        }
    }

    /// Evaluate active components of a 4-lane value sharing this config at
    /// `elapsed` seconds, computing time-dependent transcendentals once.
    pub(crate) fn sample_components(
        &self,
        d: [f64; 4],
        v: [f64; 4],
        elapsed: f64,
    ) -> ([f64; 4], [f64; 4]) {
        let regime = Regime::new(self);
        let time = regime.at(elapsed);
        let (mut moved, mut speed) = ([0.0; 4], [0.0; 4]);
        for i in 0..4 {
            if d[i] != 0.0 || v[i] != 0.0 {
                let s = Lane::new(regime, d[i], v[i]).sample_at(time, self, d[i], v[i], elapsed);
                (moved[i], speed[i]) = (s.displacement, s.velocity);
            }
        }
        (moved, speed)
    }

    /// Lower a 4-lane spring displacement onto the `SAMPLE_RATE` grid for
    /// `0..count`, computing regime and per-lane coefficients once.
    pub(crate) fn push_component_frames(
        &self,
        d: [f64; 4],
        v: [f64; 4],
        count: usize,
        mut push: impl FnMut([f64; 4]),
    ) {
        let regime = Regime::new(self);
        let lanes: [Option<Lane>; 4] = std::array::from_fn(|i| {
            (d[i] != 0.0 || v[i] != 0.0).then(|| Lane::new(regime, d[i], v[i]))
        });
        for n in 0..count {
            let t = n as f64 / SAMPLE_RATE;
            let time = regime.at(t);
            let mut moved = [0.0; 4];
            for i in 0..4 {
                if let Some(lane) = lanes[i] {
                    moved[i] = lane.sample_at(time, self, d[i], v[i], t).displacement;
                }
            }
            push(moved);
        }
    }

    /// Seconds until the spring released at `displacement` with `velocity`
    /// first samples at rest on the [`SAMPLE_RATE`] grid, capped at
    /// [`MAX_DURATION`]. Zero when it is already at rest.
    pub fn settle_time(&self, displacement: f64, velocity: f64) -> f64 {
        let regime = Regime::new(self);
        Lane::new(regime, displacement, velocity).settle_time(regime, self, displacement, velocity)
    }
}

#[derive(Clone, Copy)]
enum Regime {
    Under { alpha: f64, omega_d: f64 },
    Crit(f64),
    Over { r1: f64, r2: f64 },
}

#[derive(Clone, Copy)]
enum TimeEval {
    Under(f64, f64, f64),
    Crit(f64, f64),
    Over(f64, f64),
}

impl Regime {
    #[inline]
    fn new(config: &SpringConfig) -> Self {
        let alpha = config.damping / (2.0 * config.mass);
        let omega_squared = config.stiffness / config.mass;
        let disc = alpha * alpha - omega_squared;
        let eps = omega_squared * 1.0e-12;
        if disc < -eps {
            Self::Under {
                alpha,
                omega_d: math::sqrt(-disc),
            }
        } else if disc.abs() <= eps {
            Self::Crit(alpha)
        } else {
            let root = math::sqrt(disc);
            Self::Over {
                r1: -alpha + root,
                r2: -alpha - root,
            }
        }
    }

    #[inline]
    fn at(self, t: f64) -> TimeEval {
        match self {
            Self::Under { alpha, omega_d } => {
                let phase = omega_d * t;
                TimeEval::Under(math::exp(-alpha * t), math::cos(phase), math::sin(phase))
            }
            Self::Crit(alpha) => TimeEval::Crit(math::exp(-alpha * t), t),
            Self::Over { r1, r2 } => TimeEval::Over(math::exp(r1 * t), math::exp(r2 * t)),
        }
    }
}

/// Time-invariant per-lane coefficients for repeated evaluation of one spring release.
#[derive(Clone, Copy)]
struct Lane {
    a: f64,
    b: f64,
    vc: f64,
    vs: f64,
}

impl Lane {
    #[inline]
    fn new(regime: Regime, d: f64, v: f64) -> Self {
        match regime {
            Regime::Under { alpha, omega_d } => {
                let b = (v + alpha * d) / omega_d;
                Self {
                    a: d,
                    b,
                    vc: -alpha * d + b * omega_d,
                    vs: -alpha * b - d * omega_d,
                }
            }
            Regime::Crit(alpha) => Self {
                a: d,
                b: v + alpha * d,
                vc: alpha,
                vs: 0.0,
            },
            Regime::Over { r1, r2 } => {
                let c1 = (v - r2 * d) / (r1 - r2);
                let c2 = d - c1;
                Self {
                    a: c1,
                    b: c2,
                    vc: c1 * r1,
                    vs: c2 * r2,
                }
            }
        }
    }

    #[inline]
    fn sample_at(
        self,
        time: TimeEval,
        config: &SpringConfig,
        d: f64,
        v: f64,
        t: f64,
    ) -> SpringSample {
        let (x, vel) = match time {
            TimeEval::Under(decay, cos, sin) => (
                decay * (self.a * cos + self.b * sin),
                decay * (self.vc * cos + self.vs * sin),
            ),
            TimeEval::Crit(decay, elapsed) => {
                let pos = self.a + self.b * elapsed;
                (decay * pos, decay * (self.b - self.vc * pos))
            }
            TimeEval::Over(e1, e2) => (self.a * e1 + self.b * e2, self.vc * e1 + self.vs * e2),
        };
        if x.is_finite() && vel.is_finite() {
            SpringSample {
                displacement: x,
                velocity: vel,
            }
        } else {
            config.sample_extreme(d, v, t)
        }
    }

    fn settle_time(self, regime: Regime, config: &SpringConfig, d: f64, v: f64) -> f64 {
        for n in 0..(MAX_DURATION * SAMPLE_RATE) as u32 {
            let t = n as f64 / SAMPLE_RATE;
            if self.sample_at(regime.at(t), config, d, v, t).at_rest() {
                return t;
            }
        }
        MAX_DURATION
    }
}

impl SpringConfig {
    /// The spring's curve from a unit displacement at rest, as a CSS
    /// `linear()` easing over its settle time (seconds): sixty stops a
    /// second, each at the f32 its CSS text carries, so a browser playing
    /// the text and an engine playing the value agree to the bit. How a
    /// property no spring drives as physics plays one (LLP 1062 D3), and
    /// how the web writes a `-exact-layout-transition` spring (LLP 1063).
    pub fn easing(&self) -> (f64, crate::easing::Easing) {
        use crate::easing::{Easing, LinearStop};
        let regime = Regime::new(self);
        let lane = Lane::new(regime, 1.0, 0.0);
        let duration = lane.settle_time(regime, self, 1.0, 0.0);
        let f32 = |v: f64| v as f32 as f64;
        let count = (duration * SAMPLE_RATE).round() as usize;
        let frames_len = count + 1;
        let step = (frames_len / (duration * 60.0).ceil().max(1.0) as usize).max(1);
        let mut stops = Vec::with_capacity(count / step + 2);
        for i in (0..count).step_by(step) {
            let t = i as f64 / SAMPLE_RATE;
            let value = lane.sample_at(regime.at(t), self, 1.0, 0.0, t).displacement;
            stops.push(LinearStop {
                input: f32(t / duration),
                output: f32(1.0 - value),
            });
        }
        stops.push(LinearStop {
            input: 1.0,
            output: 1.0,
        });
        (duration, Easing::PiecewiseLinear(stops))
    }
}

/// One keyframe of a lowered spring: an offset in `[0, 1]` and the absolute
/// value there. Consecutive keyframes interpolate linearly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyframe {
    /// Position within the animation, `0` at start and `1` at the end.
    pub offset: f64,
    /// The property value at that offset.
    pub value: f64,
}

/// Lower a spring from `from` (moving at `velocity`) to `to` into keyframes
/// sampled at [`SAMPLE_RATE`]. Returns the duration in seconds and the
/// frames; the last frame is exactly `to` at offset `1`.
///
/// This is how the web plays a spring: the host hands the frames to
/// `Element.animate` with a `linear` easing, and the browser's compositor
/// interpolates the same curve the native evaluator would sample.
pub fn keyframes(config: &SpringConfig, from: f64, velocity: f64, to: f64) -> (f64, Vec<Keyframe>) {
    let displacement = from - to;
    let regime = Regime::new(config);
    let lane = Lane::new(regime, displacement, velocity);
    let first = lane.sample_at(regime.at(0.0), config, displacement, velocity, 0.0);
    if first.at_rest() {
        return (
            0.0,
            vec![
                Keyframe {
                    offset: 0.0,
                    value: from,
                },
                Keyframe {
                    offset: 1.0,
                    value: to,
                },
            ],
        );
    }
    // Reserve from the decay envelope. Only the sampled curve decides when to stop.
    let (rate, margin) = match regime {
        Regime::Under { alpha, .. } => (alpha, 1.15),
        Regime::Crit(alpha) => (alpha, 1.40),
        Regime::Over { r1, .. } => (-r1, 1.15),
    };
    let est_secs = if rate > 0.0 {
        let scale = displacement.abs().max(velocity.abs() / rate).max(1.0);
        (math::ln(scale / REST_THRESHOLD) * margin / rate).clamp(0.25, MAX_DURATION)
    } else {
        MAX_DURATION
    };
    let est_cap = ((est_secs * SAMPLE_RATE).ceil() as usize + 16)
        .min((MAX_DURATION * SAMPLE_RATE) as usize + 1);
    let mut frames = Vec::with_capacity(est_cap);
    frames.push(Keyframe {
        offset: 0.0,
        value: to + first.displacement,
    });
    let mut n = 1u32;
    let duration = loop {
        let t = n as f64 / SAMPLE_RATE;
        if t >= MAX_DURATION {
            break MAX_DURATION;
        }
        let sample = lane.sample_at(regime.at(t), config, displacement, velocity, t);
        if sample.at_rest() {
            break t;
        }
        frames.push(Keyframe {
            offset: t,
            value: to + sample.displacement,
        });
        n += 1;
    };
    for frame in &mut frames[1..] {
        frame.offset /= duration;
    }
    frames.push(Keyframe {
        offset: 1.0,
        value: to,
    });
    (duration, frames)
}
