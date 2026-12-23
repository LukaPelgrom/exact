//! Keep a page moving after the fingers that scrolled it lift.
use super::display::Travel;
use super::interaction::Amount;
use super::*;

/// How quickly a moving page slows, per second.
const FRICTION: f64 = 4.;
/// Only motion this recent sets the speed, in milliseconds.
const RECENT: u32 = 100;
/// Pixels per second below which a page stops.
const SLOWEST: f64 = 20.;

/// Recent steps of the fingers, by the compositor's clock.
#[derive(Default)]
pub(super) struct Track {
    port: Option<Target>,
    steps: std::collections::VecDeque<(u32, f64)>,
}

impl Track {
    fn add(&mut self, now: u32, dy: f64, port: Option<Target>) {
        self.port = port;
        self.steps.push_back((now, dy));
        let old = |(t, _): &(u32, f64)| now.wrapping_sub(*t) > RECENT;
        while self.steps.front().is_some_and(old) {
            self.steps.pop_front();
        }
    }

    // The first step only marks when the motion began.
    fn speed(&self, now: u32) -> f64 {
        let ends = self.steps.front().zip(self.steps.back());
        let Some((first, last)) = ends.filter(|_| self.steps.len() > 2) else {
            return 0.;
        };
        let span = now.wrapping_sub(first.0);
        if span == 0 || now.wrapping_sub(last.0) > RECENT / 2 {
            return 0.;
        }
        self.steps.iter().skip(1).map(|(_, dy)| dy).sum::<f64>() * 1000. / f64::from(span)
    }
}

pub(super) struct Fling {
    port: Target,
    start: Instant,
    speed: f64,
    /// How far the page has already coasted.
    done: f64,
}

impl Fling {
    fn step(&mut self, now: Instant) -> Option<f64> {
        let slowed = (-FRICTION * (now - self.start).as_secs_f64()).exp();
        if (self.speed * slowed).abs() < SLOWEST {
            return None;
        }
        let to = self.speed / FRICTION * (1. - slowed);
        let step = to - self.done;
        self.done = to;
        Some(step)
    }
}

impl Model {
    pub fn wheel(&mut self, x: f32, y: f32, travel: Travel) {
        if travel.pixels != 0. || travel.notches != 0. {
            self.fling = None;
        }
        if travel.notches != 0. && !travel.finger {
            self.scroll_by(x, y, Amount::Notches(travel.notches));
        } else if travel.pixels != 0. {
            let port = self.scroll_by(x, y, Amount::Pixels(travel.pixels));
            if travel.finger {
                self.fingers.add(travel.time, travel.pixels.into(), port);
            }
        }
        if travel.ended {
            self.release(travel.time);
        }
    }

    pub fn drag(&mut self, x: f32, y: f32, dy: f32, time: u32) {
        self.fling = None;
        let port = self.scroll_by(x, y, Amount::Pixels(dy));
        self.fingers.add(time, dy.into(), port);
    }

    /// The last finger lifted.
    pub fn release(&mut self, time: u32) {
        let track = std::mem::take(&mut self.fingers);
        let speed = track.speed(time);
        self.fling = track
            .port
            .filter(|_| speed.abs() >= SLOWEST)
            .map(|port| Fling {
                port,
                start: Instant::now(),
                speed,
                done: 0.,
            });
    }

    /// Move a coasting page to where it belongs in the next frame.
    pub fn coast(&mut self) {
        let Some(mut fling) = self.fling.take() else {
            return;
        };
        let from = self.offsets.get(&fling.port).copied();
        if let Some((from, step)) = from.zip(fling.step(Instant::now())) {
            self.scroll_to(fling.port, from + step);
            // A page that no longer moves has reached its end.
            let moved = self.offsets.get(&fling.port) != Some(&from);
            self.fling = moved.then_some(fling);
        }
    }
}

#[cfg(test)]
#[path = "momentum_tests.rs"]
mod tests;
