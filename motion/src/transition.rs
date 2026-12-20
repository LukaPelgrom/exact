//! `transition`: the declaration, and CSS's rules for running one.
//!
//! @ref LLP 1002 §2; CSS Transitions Level 1 §3 ("Starting of transitions")
//!
//! A [`Transitions`] list is the value of a node's `transition` style row in
//! the kernel — the same row a web host emits as CSS. The rest of this module
//! is what a browser does with that row: start a transition when the target
//! changes, interrupt it from the current value when the target changes
//! again, and shorten it when the change reverses (§3.2's reversing-adjusted
//! start value and reversing shortening factor), so a hover-off halfway
//! through a hover-on takes half the time on every platform, not just the web.

use crate::easing::{Easing, EasingError};
use crate::property::{Property, Value};
use crate::spring::{SpringConfig, SpringError};

/// Most transitions one node may declare.
pub const MAX_TRANSITIONS: usize = 8;

/// What a transition applies to (`transition-property`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionProperty {
    /// `all`.
    All,
    /// One named property; `box-shadow` names its colour half too.
    Property(Property),
    /// `border-color`, CSS's shorthand for the four sides' colours.
    BorderColor,
    /// CSS `filter`. Only the web plays it; the engine has no slot for it.
    Filter,
}

impl TransitionProperty {
    /// Whether this declaration covers `property`.
    pub fn covers(self, property: Property) -> bool {
        match self {
            TransitionProperty::All => true,
            TransitionProperty::Property(Property::BoxShadow) => {
                matches!(property, Property::BoxShadow | Property::ShadowColor)
            }
            TransitionProperty::Property(p) => p == property,
            TransitionProperty::BorderColor => matches!(
                property,
                Property::BorderTopColor
                    | Property::BorderRightColor
                    | Property::BorderBottomColor
                    | Property::BorderLeftColor
            ),
            TransitionProperty::Filter => false,
        }
    }

    /// From a `transition-property` name.
    pub fn from_name(name: &str) -> Option<TransitionProperty> {
        match name {
            "all" => Some(TransitionProperty::All),
            "border-color" => Some(TransitionProperty::BorderColor),
            "filter" => Some(TransitionProperty::Filter),
            // A path's `d` transitions (LLP 1055.000 D15); no keyframe names it.
            "d" => Some(TransitionProperty::Property(Property::D)),
            name => Property::from_author_name(name).map(TransitionProperty::Property),
        }
    }

    /// The name a browser knows it by ([`Property::css_name`]).
    pub fn css_name(self) -> &'static str {
        match self {
            TransitionProperty::All => "all",
            TransitionProperty::Property(p) => p.css_name(),
            TransitionProperty::BorderColor => "border-color",
            TransitionProperty::Filter => "filter",
        }
    }
}

/// How a transition progresses (`transition-timing-function`).
#[derive(Debug, Clone, PartialEq)]
pub enum TimingFunction {
    /// A CSS easing over the authored duration.
    Easing(Easing),
    /// A spring; the duration is derived from the spring, not authored.
    Spring(SpringConfig),
}

/// One `transition` declaration: property, duration, delay, timing function.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    /// What it applies to.
    pub property: TransitionProperty,
    /// `transition-duration`, seconds. Must be `0` for a spring.
    pub duration: f64,
    /// `transition-delay`, seconds. Negative starts partway through (easing
    /// only).
    pub delay: f64,
    /// The curve.
    pub timing: TimingFunction,
}

/// Why a transition declaration was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionError {
    /// More declarations than [`MAX_TRANSITIONS`].
    TooMany,
    /// A duration or delay was infinite or NaN: which one.
    NonFinite(&'static str),
    /// `transition-duration` was negative.
    NegativeDuration,
    /// A spring transition authored a duration; a spring's duration is derived.
    SpringDeclaresDuration,
    /// A spring transition authored a negative delay.
    SpringNegativeDelay,
    /// The easing was invalid.
    Easing(EasingError),
    /// The spring parameters were invalid.
    Spring(SpringError),
}

impl std::fmt::Display for TransitionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransitionError::TooMany => {
                write!(f, "a node takes at most {MAX_TRANSITIONS} transitions")
            }
            TransitionError::NonFinite(what) => write!(f, "a transition's {what} is finite"),
            TransitionError::NegativeDuration => f.write_str("a duration is 0 or more"),
            TransitionError::SpringDeclaresDuration => f.write_str(
                "a spring's duration follows from its stiffness, damping and mass, and the first time beside `-exact-spring()` is a duration: write no time, or `0s` and then the delay (`opacity 0s -exact-spring() 200ms`)",
            ),
            TransitionError::SpringNegativeDelay => f.write_str("a spring's delay is 0 or more"),
            TransitionError::Easing(e) => e.fmt(f),
            TransitionError::Spring(e) => e.fmt(f),
        }
    }
}

impl Transition {
    /// CSS's initial transition: covers every property but starts nothing.
    pub const INITIAL: Self = Self {
        property: TransitionProperty::All,
        duration: 0.0,
        delay: 0.0,
        timing: TimingFunction::Easing(Easing::Ease),
    };

    /// A transition with no delay.
    pub fn new(property: TransitionProperty, duration: f64, timing: TimingFunction) -> Transition {
        Transition {
            property,
            duration,
            delay: 0.0,
            timing,
        }
    }

    /// Check every rule the evaluator relies on.
    pub fn validate(&self) -> Result<(), TransitionError> {
        if !self.duration.is_finite() {
            return Err(TransitionError::NonFinite("duration"));
        }
        if !self.delay.is_finite() {
            return Err(TransitionError::NonFinite("delay"));
        }
        if self.duration < 0.0 {
            return Err(TransitionError::NegativeDuration);
        }
        match &self.timing {
            TimingFunction::Easing(easing) => easing.validate().map_err(TransitionError::Easing),
            TimingFunction::Spring(config) => {
                if self.duration != 0.0 {
                    return Err(TransitionError::SpringDeclaresDuration);
                }
                if self.delay < 0.0 {
                    return Err(TransitionError::SpringNegativeDelay);
                }
                config.validate().map_err(TransitionError::Spring)
            }
        }
    }

    /// Whether every number in the declaration is finite.
    pub fn is_finite(&self) -> bool {
        self.duration.is_finite()
            && self.delay.is_finite()
            && match &self.timing {
                TimingFunction::Easing(e) => e.is_finite(),
                TimingFunction::Spring(s) => s.is_finite(),
            }
    }

    /// The declaration as it governs `property`. A spring on a property no
    /// spring drives as physics ([`Property::springs`]: paint, a path's
    /// stroke) is its curve from rest, a `linear()` easing over its settle
    /// time: the web's CSS plays those properties itself, and CSS interrupts
    /// an easing from where it is (LLP 1062 D3).
    pub fn governing(&self, property: Property) -> Transition {
        match &self.timing {
            TimingFunction::Spring(config) if !property.springs() => {
                let (duration, easing) = config.easing();
                Transition {
                    duration,
                    timing: TimingFunction::Easing(easing),
                    ..self.clone()
                }
            }
            _ => self.clone(),
        }
    }

    /// Whether a change under this declaration starts a transition at all.
    /// CSS: the combined duration (`max(duration, 0) + delay`) must be
    /// positive. A spring's combined duration is its settle time, never zero.
    pub fn starts(&self) -> bool {
        match &self.timing {
            TimingFunction::Easing(_) => self.duration.max(0.0) + self.delay > 0.0,
            TimingFunction::Spring(_) => true,
        }
    }
}

/// A node's `transition` row: zero to [`MAX_TRANSITIONS`] declarations.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Transitions(pub Vec<Transition>);

impl Transitions {
    /// Explicit `transition: none`: covers no property.
    pub const NONE: Transitions = Transitions(Vec::new());

    /// An unset declaration: `all 0s ease 0s` still covers running transitions.
    pub fn initial() -> Self {
        Self(vec![Transition::INITIAL])
    }

    /// The declaration governing `property`, if any. When several cover it,
    /// the last wins (CSS Transitions §2.1: "the last one is used"). A
    /// spring on paint plays as [`Transition::governing`] says.
    pub fn matching(&self, property: Property) -> Option<&Transition> {
        self.0.iter().rev().find(|t| t.property.covers(property))
    }

    /// Validate every declaration and the count.
    pub fn validate(&self) -> Result<(), TransitionError> {
        if self.0.len() > MAX_TRANSITIONS {
            return Err(TransitionError::TooMany);
        }
        self.0.iter().try_for_each(Transition::validate)
    }

    /// Whether every number in every declaration is finite.
    pub fn is_finite(&self) -> bool {
        self.0.iter().all(Transition::is_finite)
    }
}

/// A transition in flight for one property of one node.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Running {
    /// Value at the start of the transition.
    pub from: Value,
    /// Value at the end (the current target).
    pub to: Value,
    /// Clock time the transition starts moving (change time plus delay).
    pub start: f64,
    /// The curve and its effective duration.
    pub curve: Curve,
    /// CSS §3.2: the value a reversal is measured against.
    pub reversing_adjusted_start: Value,
    /// CSS §3.2: how much of the authored duration this transition uses.
    pub reversing_shortening: f64,
    /// While it waits for the first presented frame (LLP 1003.001 D1), the
    /// engine time it began: every reading is at that time, so it does not
    /// move until the frame starts it.
    pub pending: Option<f64>,
}

/// The shape of a running transition's progress.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Curve {
    /// Eased over `duration` seconds (after any shortening).
    Easing { easing: Easing, duration: f64 },
    /// A spring released at `from` with `velocity`, which ends `settle`
    /// seconds after it starts: an underdamped spring passes through rest
    /// before then, so a sample at rest does not end it (LLP 1003 §4, §7).
    Spring {
        config: SpringConfig,
        velocity: Value,
        settle: f64,
    },
}

/// What a running transition looks like at one instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RunningSample {
    pub value: Value,
    pub velocity: Value,
    pub done: bool,
}

impl Running {
    /// Start a transition under `declaration` at `now`.
    pub fn start(
        declaration: &Transition,
        (from, velocity): (Value, Value),
        to: Value,
        now: f64,
        reversing_adjusted_start: Value,
        reversing_shortening: f64,
        translate_box: Option<(f64, f64)>,
    ) -> Running {
        let (curve, delay) = match &declaration.timing {
            TimingFunction::Easing(easing) => (
                Curve::Easing {
                    easing: easing.clone(),
                    duration: declaration.duration * reversing_shortening,
                },
                // CSS §3.2: a negative delay is scaled by the shortening factor.
                if declaration.delay >= 0.0 {
                    declaration.delay
                } else {
                    declaration.delay * reversing_shortening
                },
            ),
            TimingFunction::Spring(config) => (
                Curve::Spring {
                    config: *config,
                    velocity,
                    settle: 0.0,
                },
                declaration.delay,
            ),
        };
        // A modern colour at either end moves both in Oklab (CSS Color 4 §12.1).
        let (from, to, reversing_adjusted_start, curve) = if from.oklab != to.oklab {
            let curve = match curve {
                Curve::Spring { config, .. } => Curve::Spring {
                    config,
                    velocity: Value::oklab(0.0, 0.0, 0.0, 0.0),
                    settle: 0.0,
                },
                easing => easing,
            };
            (
                from.to_oklab(),
                to.to_oklab(),
                reversing_adjusted_start.to_oklab(),
                curve,
            )
        } else {
            (from, to, reversing_adjusted_start, curve)
        };
        let curve = match curve {
            Curve::Spring {
                config, velocity, ..
            } => Curve::Spring {
                config,
                velocity,
                settle: settle_time(&config, from - to, velocity, translate_box),
            },
            easing => easing,
        };
        Running {
            from,
            to,
            start: now + delay,
            curve,
            reversing_adjusted_start,
            reversing_shortening,
            pending: None,
        }
    }

    /// The easing's output progress at `now` (CSS §3.2 "timing function
    /// output"). A spring has no such number; it reports `1`.
    pub fn easing_progress(&self, now: f64) -> f64 {
        let now = self.pending.unwrap_or(now);
        match &self.curve {
            Curve::Easing { easing, duration } => {
                if now <= self.start {
                    easing.progress(0.0)
                } else if *duration <= 0.0 {
                    1.0
                } else {
                    easing.progress((now - self.start) / duration)
                }
            }
            Curve::Spring { .. } => 1.0,
        }
    }

    /// Sample value and completion without computing easing slope velocity.
    #[inline]
    pub fn sample_value(&self, now: f64) -> (Value, bool) {
        let s = self.sample_inner(now, false);
        (s.value, s.done)
    }

    /// Sample at `now`. Before `start` (in the delay) the value is `from`;
    /// while pending, at the time it began.
    #[inline]
    pub fn sample(&self, now: f64) -> RunningSample {
        self.sample_inner(now, true)
    }

    #[inline(always)]
    fn sample_inner(&self, now: f64, with_velocity: bool) -> RunningSample {
        let now = self.pending.unwrap_or(now);
        match &self.curve {
            Curve::Easing { easing, duration } => {
                if now < self.start {
                    return RunningSample {
                        value: self.from,
                        velocity: Value::ZERO,
                        done: false,
                    };
                }
                if *duration <= 0.0 || now - self.start >= *duration {
                    return RunningSample {
                        value: self.to,
                        velocity: Value::ZERO,
                        done: true,
                    };
                }
                let progress = easing.progress((now - self.start) / duration);
                let velocity = if with_velocity {
                    // Velocity by a central difference over one sample step; only
                    // a spring started from this value reads it.
                    let step = 1.0 / crate::spring::SAMPLE_RATE;
                    let before = easing.progress(((now - self.start) - step).max(0.0) / duration);
                    let after =
                        easing.progress(((now - self.start) + step).min(*duration) / duration);
                    let slope = (after - before) / (2.0 * step);
                    (self.to - self.from).map(|d| d * slope)
                } else {
                    Value::ZERO
                };
                RunningSample {
                    value: self.from.lerp(self.to, progress),
                    velocity,
                    done: false,
                }
            }
            Curve::Spring {
                config,
                velocity,
                settle,
            } => {
                if now < self.start {
                    return RunningSample {
                        value: self.from,
                        velocity: *velocity,
                        done: false,
                    };
                }
                let elapsed = now - self.start;
                if elapsed >= *settle {
                    return RunningSample {
                        value: self.to,
                        velocity: Value::ZERO,
                        done: true,
                    };
                }
                let (moved, speed) = spring(config, self.from - self.to, *velocity, elapsed);
                RunningSample {
                    value: self.to + moved,
                    velocity: speed,
                    done: false,
                }
            }
        }
    }

    /// A running spring, lowered: its values on the [`SAMPLE_RATE`] grid from
    /// release to rest, evenly spaced, the last exactly `to`. `None` for an
    /// easing (CSS plays those itself). Each value is the same bits
    /// [`Running::sample`] would return at that grid time, so a host that
    /// plays these with linear interpolation shows the native curve.
    ///
    /// [`SAMPLE_RATE`]: crate::spring::SAMPLE_RATE
    pub fn spring_frames(&self) -> Option<(f64, Vec<Value>)> {
        let Curve::Spring {
            config, velocity, ..
        } = &self.curve
        else {
            return None;
        };
        let duration = self.end_time() - self.start;
        if duration <= 0.0 {
            return Some((0.0, vec![self.from, self.to]));
        }
        let displacement = self.from - self.to;
        let count = (duration * crate::spring::SAMPLE_RATE).round() as usize;
        let mut values = Vec::with_capacity(count + 1);
        let to = self.to;
        config.push_component_frames(
            displacement.components(),
            velocity.components(),
            count,
            |c| values.push(to + Value::four(c[0], c[1], c[2], c[3])),
        );
        values.push(to);
        Some((duration, values))
    }

    /// When the transition ends if the frame at `now` starts it: its own end,
    /// or a pending one's moved by the wait (LLP 1003.001 D1).
    pub fn end_at(&self, now: f64) -> f64 {
        self.end_time() + self.wait(now)
    }

    /// When it starts moving if the frame at `now` starts it.
    pub fn start_at(&self, now: f64) -> f64 {
        self.start + self.wait(now)
    }

    fn wait(&self, now: f64) -> f64 {
        self.pending.map_or(0.0, |begin| (now - begin).max(0.0))
    }

    /// When the transition ends, on the clock. A spring's end is its settle
    /// time on the sample grid.
    pub fn end_time(&self) -> f64 {
        match &self.curve {
            Curve::Easing { duration, .. } => self.start + duration.max(0.0),
            Curve::Spring { settle, .. } => self.start + settle,
        }
    }
}

/// Seconds until a spring released at `displacement` with `velocity`
/// settles: the latest of its components' settle times on the sample grid.
fn settle_time(
    config: &SpringConfig,
    displacement: Value,
    velocity: Value,
    translate_box: Option<(f64, f64)>,
) -> f64 {
    // Rest thresholds are in points. Keep the original four components for sampling.
    let resolved = |value: Value| match translate_box {
        Some((width, height)) => [
            value.x + value.z * (width / 100.0),
            value.y + value.w * (height / 100.0),
            0.0,
            0.0,
        ],
        None => value.components(),
    };
    let (d, v) = (resolved(displacement), resolved(velocity));
    (0..4)
        .filter(|&i| d[i] != 0.0 || v[i] != 0.0)
        .map(|i| config.settle_time(d[i], v[i]))
        .fold(0.0, f64::max)
}

/// A spring's displacement and velocity per component at `t`. A component
/// neither displaced nor moving stays exactly zero, and costs nothing.
fn spring(config: &SpringConfig, displacement: Value, velocity: Value, t: f64) -> (Value, Value) {
    let (moved, speed) =
        config.sample_components(displacement.components(), velocity.components(), t);
    (
        Value::four(moved[0], moved[1], moved[2], moved[3]),
        Value::four(speed[0], speed[1], speed[2], speed[3]),
    )
}
