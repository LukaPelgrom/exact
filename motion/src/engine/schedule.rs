//! The sampled executor's next wake, in the engine's seconds.
use super::{base, Curve, Engine};
use crate::animation::properties_in_mask;
use crate::Easing;

impl Engine {
    /// Next time a sampled value can change. The current sample time means
    /// continuous motion; a future time lets the host stop its display pump.
    /// Lowered, paused and finished animations do not request display frames.
    pub fn next_change(&self) -> Option<f64> {
        (self.links.next_change)(self)
    }

    pub(super) fn next_change_full(&self) -> Option<f64> {
        let now = self.sample_time();
        if self.clock_pending() {
            return Some(now);
        }
        let mut best: Option<f64> = None;
        for key in &self.running {
            let Some(run) = self.slots.get(key).and_then(super::Slot::running) else {
                continue;
            };
            let next = if run.pending.is_some() {
                now
            } else if now < run.start {
                run.start
            } else {
                match &run.curve {
                    Curve::Easing {
                        easing: Easing::Steps { count, .. },
                        duration,
                    } if *duration > 0.0 => {
                        let step = ((now - run.start) / duration * *count as f64).floor() + 1.0;
                        (run.start + step / *count as f64 * duration).min(run.end_at(now))
                    }
                    _ => now,
                }
            };
            if next <= now {
                return Some(now);
            }
            best = Some(best.map_or(next, |b| b.min(next)));
        }
        for &node in &self.animating {
            let culled = self.culled.contains(&node);
            let forced = self.forced.contains(&node);
            for play in &self.animations[&node] {
                if play.hold.is_some() || (culled && !play.animation.end_time().is_finite()) {
                    continue;
                }
                let mask = play.animation.keyframes.property_mask();
                for property in properties_in_mask(mask) {
                    if !forced && self.lowered[property as usize] {
                        continue;
                    }
                    if play.pending.is_some() {
                        return Some(now);
                    }
                    let Some(underlying) = self.target(node, property).or_else(|| base(property))
                    else {
                        continue;
                    };
                    if let Some(local) =
                        play.animation
                            .next_change(play.local(now), property, underlying, play.dark)
                    {
                        let next = (play.start + local).max(now);
                        if next <= now {
                            return Some(now);
                        }
                        best = Some(best.map_or(next, |b| b.min(next)));
                    }
                }
            }
        }
        best
    }
}
