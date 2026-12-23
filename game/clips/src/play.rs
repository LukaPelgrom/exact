//! A clip run by the tick: its saved state, one tick of it, and every run in a world.

use crate::blend::{self, Fading};
use crate::clip::{value_at, Clip, Value};
use crate::library::{ClipId, Library};
use crate::sample::Sampled;
use crate::{seeded, Seeded};
use exact_game_core::math::Vec3;
use exact_game_core::{Data, Entity, Transform, World};

/// A rate of one tick a tick, in 16.16 fixed point.
pub const ONE: i32 = 1 << 16;

/// What a run does at its clip's ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
#[data(name = "clips.Mode")]
pub enum Mode {
    /// It stops at the end, which it reaches once.
    Once,
    /// It wraps from the end to the start.
    Loop,
    /// It turns at each end and comes back.
    PingPong,
}

/// A clip a tick runs, saved: where it is and how fast it moves, in ticks in 16.16
/// fixed point. A negative rate runs the clip toward its start. Its state changes
/// through [`Playing::seek`], [`Playing::set_rate`] and [`Playing::set_mode`], so its
/// parts stay in step.
///
/// A tick's travel crosses every marker in the half-open stretch it moves over, in
/// the order it meets them; markers at one tick in the order given, and in reverse
/// on the way back. A loop crosses its seam as the end, then the start; a ping-pong
/// crosses a turning point once; a once run reaches its end once, and crosses what
/// is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
#[data(name = "clips.Playing")]
pub struct Playing {
    clip: ClipId,
    /// Ticks from the clip's start, at most its length.
    phase: u32,
    rate: i32,
    mode: Mode,
    /// A ping-pong run is coming back, against its rate.
    back: bool,
    /// The markers at its phase are crossed: a once run that reached an end.
    crossed: bool,
}

/// A marker a run crossed: the entity, the clip and the marker's index in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crossed {
    /// The entity whose saved run crossed the marker.
    pub entity: Entity,
    /// The run's clip, resolved through [`Library::clip`].
    pub clip: ClipId,
    /// The index in [`Clip::markers`](crate::Clip::markers).
    pub marker: u32,
}

/// Where a run is along its clip, in 16.16 fixed point. A loop or a ping-pong that
/// lands on an end stays there until it travels past it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub pos: u64,
    pub back: bool,
    /// The markers at `pos` are crossed, so travel from it leaves them behind.
    pub crossed: bool,
}

impl Run {
    pub fn at(pos: u64) -> Run {
        Run {
            pos,
            back: false,
            crossed: false,
        }
    }

    /// A once run at its end along its travel, having crossed what is there.
    pub fn done(self, end: u64, mode: Mode, ahead: bool) -> bool {
        mode == Mode::Once && self.crossed && self.pos == if ahead { end } else { 0 }
    }

    /// Where a run is after travelling `d` from here, in closed form: its travel
    /// unfolded into laps (a loop) or legs (a ping-pong) and folded back.
    pub fn after(self, end: u64, mode: Mode, ahead: bool, d: u128) -> Run {
        if d == 0 || self.done(end, mode, ahead) {
            return self;
        }
        let end = end as u128;
        let x0 = if ahead {
            self.pos as u128
        } else {
            end - self.pos as u128
        };
        let s = d + if self.back { 2 * end - x0 } else { x0 };
        let (x, back, crossed) = match mode {
            Mode::Once => (s.min(end), false, s >= end),
            Mode::Loop => ((s - 1) % end + 1, false, false),
            Mode::PingPong => match (s - 1) % (2 * end) + 1 {
                r if r <= end => (r, false, false),
                r => (2 * end - r, true, false),
            },
        };
        let pos = if ahead { x } else { end - x } as u64;
        Run { pos, back, crossed }
    }
}

/// Passes on the markers between `from` and `to`, travelling up or down the clip: the
/// start when `fresh`, the end when the travel `reaches` it.
#[allow(clippy::too_many_arguments)]
fn emit(
    clip: &Clip,
    out: &mut dyn FnMut(u32),
    from: u64,
    to: u64,
    up: bool,
    fresh: bool,
    reaches: bool,
) {
    let markers = clip.markers();
    let before = |at: u64, inclusive: bool| {
        markers.partition_point(|m| {
            let pos = (m.tick as u64) << 16;
            pos < at || (!inclusive && pos == at)
        })
    };
    if up {
        let (first, past) = (before(from, fresh), before(to, !reaches));
        (first..past).for_each(|i| out(i as u32));
    } else {
        let (first, past) = (before(to, reaches), before(from, !fresh));
        (first..past).rev().for_each(|i| out(i as u32));
    }
}

/// Moves a run `t` along its clip, toward the end when `ahead` and not coming back.
/// Passes each marker it crosses to `crossed`, in travel order, and returns its root
/// channel's change over each stretch travelled.
pub(crate) fn travel<'f>(
    clip: &Clip,
    run: &mut Run,
    mut t: u128,
    (ahead, mode): (bool, Mode),
    mut crossed: Option<&mut (dyn FnMut(u32) + 'f)>,
    seeded: Seeded,
) -> Vec3 {
    let end = clip.end();
    let root = |pos| {
        clip.root()
            .map_or(Vec3::ZERO, |c| Vec3::unpack(value_at(c, pos, seeded).0))
    };
    let fresh = !run.crossed || seeded!(seeded, Recrosses);
    let (first, mut moved, mut fresh) = (run.pos, Vec3::ZERO, fresh);
    while t > 0 {
        let up = ahead != run.back;
        let q = if up { run.pos } else { end - run.pos };
        let room = (end - q) as u128;
        let reaches = t > room || (t == room && mode == Mode::Once);
        let q_to = q + t.min(room) as u64;
        let to = if up { q_to } else { end - q_to };
        if let Some(out) = crossed.as_deref_mut() {
            emit(clip, out, run.pos, to, up, fresh, reaches);
        }
        if clip.root().is_some() {
            moved += root(to) - root(run.pos);
        }
        (run.pos, run.crossed) = (to, false);
        if !reaches {
            break;
        }
        t -= room;
        match mode {
            Mode::Once => {
                run.crossed = true;
                break;
            }
            Mode::Loop => {
                run.pos = if up { 0 } else { end };
                if let Some(out) = crossed
                    .as_deref_mut()
                    .filter(|_| seeded!(seeded, SeamTwice))
                {
                    emit(clip, out, run.pos, run.pos, up, true, true);
                }
            }
            Mode::PingPong => {
                run.back = !run.back;
                fresh = false;
                continue;
            }
        }
        fresh = true;
    }
    match seeded!(seeded, RootSkipsWrap) {
        true => root(run.pos) - root(first),
        false => moved,
    }
}

impl Playing {
    /// A run from the clip's start at one tick a tick.
    pub fn new(clip: ClipId, mode: Mode) -> Playing {
        Playing {
            clip,
            phase: 0,
            rate: ONE,
            mode,
            back: false,
            crossed: false,
        }
    }

    pub fn clip(&self) -> ClipId {
        self.clip
    }

    /// Ticks from the clip's start, in 16.16 fixed point.
    pub fn phase(&self) -> u32 {
        self.phase
    }

    /// Ticks a tick, in 16.16 fixed point.
    pub fn rate(&self) -> i32 {
        self.rate
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// A ping-pong run coming back, against its rate.
    pub fn back(&self) -> bool {
        self.back
    }

    /// A once run that reached the end its rate runs to, and stays there.
    pub fn done(&self) -> bool {
        let at_end = if self.rate >= 0 {
            self.phase != 0
        } else {
            self.phase == 0
        };
        self.mode == Mode::Once && self.crossed && at_end
    }

    /// Moves the run to a phase, in 16.16 fixed point, at most its clip's length. It
    /// crosses no marker between the old phase and the new; the next tick starts there
    /// and crosses what is there.
    pub fn seek(&mut self, phase: u32) {
        (self.phase, self.crossed) = (phase, false);
    }

    /// Sets the rate from the next tick on. The phase does not move. A once run that
    /// finished and is turned back leaves its end without crossing it again.
    pub fn set_rate(&mut self, rate: i32) {
        self.rate = rate;
    }

    /// Sets what the run does at its ends from the next tick on. The phase does not
    /// move, and only a ping-pong keeps coming back. A finished once run set to loop
    /// or ping-pong goes on from its end without crossing it again.
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.back &= mode == Mode::PingPong;
    }

    /// Moves the run one tick, as [`advance`] does: appends the index of each marker
    /// it crossed, in travel order, and returns its root channel's change.
    ///
    /// # Panics
    /// When its phase is past its clip's length.
    pub fn step(&mut self, library: &Library, crossed: &mut Vec<u32>) -> Vec3 {
        self.step_seeded(library, &mut |m| crossed.push(m), library.seed())
    }

    fn run(&self, clip: &Clip) -> Run {
        if self.phase as u64 > clip.end() {
            let tick = f64::from(self.phase) / f64::from(ONE);
            crate::refusal::play_phase(clip.name().to_owned(), tick, clip.length());
        }
        Run {
            pos: self.phase as u64,
            back: self.back && self.mode == Mode::PingPong,
            crossed: self.crossed,
        }
    }

    pub(crate) fn step_seeded(
        &mut self,
        library: &Library,
        crossed: &mut dyn FnMut(u32),
        seeded: Seeded,
    ) -> Vec3 {
        let clip = library.clip(self.clip);
        let mut run = self.run(clip);
        let how = (self.rate >= 0, self.mode);
        let speed = self.rate.unsigned_abs() as u128;
        let moved = travel(clip, &mut run, speed, how, Some(crossed), seeded);
        (self.phase, self.back, self.crossed) = (run.pos as u32, run.back, run.crossed);
        moved
    }

    /// Where the run is `phase` of the way to the next tick, in 16.16 fixed point.
    pub(crate) fn ahead(&self, clip: &Clip, phase: f32) -> u64 {
        let d = (fraction(phase) as u128 * self.rate.unsigned_abs() as u128) >> 16;
        let run = self.run(clip);
        run.after(clip.end(), self.mode, self.rate >= 0, d).pos
    }

    /// The clip as presentation sees it between this tick and the next, `phase` of
    /// the way.
    pub fn sample<'l>(&self, library: &'l Library, phase: f32) -> Sampled<'l> {
        let clip = library.clip(self.clip);
        Sampled::one(clip, self.ahead(clip, phase), library.seed())
    }
}

/// A phase in `0..1` as a fraction of 2^16.
pub(crate) fn fraction(phase: f32) -> u64 {
    (exact_game_core::data::refusal::clamp_f32(phase, 0.0, 1.0) * 65536.0) as u64
}

/// Moves an entity's `Transform` by a root channel's change, turned and scaled by it,
/// when it runs a clip with a root: `rooted` names one.
pub(crate) fn walk(w: &World, entity: Entity, rooted: Option<&str>, moved: Vec3) {
    let Some(name) = rooted else {
        return;
    };
    let mut transform = w.get_mut::<Transform>(entity).unwrap_or_else(|| {
        crate::refusal::missing_transform(entity.index, entity.generation, name.to_owned())
    });
    if moved != Vec3::ZERO {
        let pose = transform.0;
        transform.0.translation += pose.rotation.rotate(moved * pose.scale);
    }
}

/// Moves every [`Playing`] in the world one tick, as [`advance_into`] does, and
/// returns the crossed markers grouped by entity and then by run, in travel order
/// within each run. A crossfade's source run precedes its destination run, and an
/// entity's ordinary runs precede its blend-space run.
pub fn advance(w: &World) -> Vec<Crossed> {
    let mut out = Vec::new();
    advance_into(w, &mut out);
    out
}

/// Moves every [`Playing`] in the world one tick, in entity order, with the crossfade
/// each has ([`crate::Fading`]); then every [`crate::Blending`]. Appends the markers
/// each crossed to `out`, grouped by entity and then by run, in travel order within a
/// run: a fade's source run before its destination, and ordinary runs before a blend.
/// A run whose
/// state does not change is not written, so a world whose runs are finished or at
/// rate zero is not marked. A root channel moves its entity's `Transform` by the
/// change over the tick, weighted in a blend, turned by its rotation, as a continuous
/// write. It allocates only when `out` grows.
///
/// # Panics
/// When a clip with a root channel runs on an entity without a `Transform`, or a
/// blend's parameter is not finite.
pub fn advance_into(w: &World, out: &mut Vec<Crossed>) {
    let library = w.resource::<Library>();
    let seeded = library.seed();
    let start = out.len();
    w.query::<&mut Playing>().for_each_entity(|e, mut playing| {
        let mut next = *playing;
        #[cfg(debug_assertions)]
        if seeded!(seeded, PhaseOutside) {
            next.phase = *library
                .outside
                .borrow()
                .get(&e.index)
                .unwrap_or(&next.phase);
        }
        let mut moved = Vec3::ZERO;
        let fading = w.get::<Fading>(e).map(|f| *f).filter(|f| !f.done());
        let mut weight = 1.0;
        if let Some(mut fade) = fading {
            let clip = fade.from.clip;
            let from = match seeded!(seeded, FadeFreezesFirst) {
                true => Vec3::ZERO,
                false => fade.from.step_seeded(
                    &library,
                    &mut |marker| {
                        out.push(Crossed {
                            entity: e,
                            clip,
                            marker,
                        })
                    },
                    seeded,
                ),
            };
            fade.elapsed += 1;
            let [a, b] = fade.weights();
            (moved, weight) = (from * a, b);
            w.require_mut::<Fading>(e).set_if_neq(fade);
        }
        let clip = next.clip;
        let crossed = &mut |marker| {
            out.push(Crossed {
                entity: e,
                clip,
                marker,
            })
        };
        moved += next.step_seeded(&library, crossed, seeded) * weight;
        #[cfg(debug_assertions)]
        if seeded!(seeded, PhaseOutside) {
            library.outside.borrow_mut().insert(e.index, next.phase);
            next.phase = playing.phase;
        }
        if seeded!(seeded, WriteFinished) {
            let _ = &mut *playing;
        }
        playing.set_if_neq(next);
        let rooted = |id| Some(library.clip(id)).filter(|c| c.root().is_some());
        let rooted = rooted(clip).or_else(|| rooted(fading?.from.clip));
        walk(w, e, rooted.map(Clip::name), moved);
    });
    let runs = out.len() - start;
    blend::advance(w, &library, out);
    merge(&mut out[start..], runs);
}

/// Merges, in place, the markers of runs (`[..mid]`) and of blends (`[mid..]`), each
/// in entity order, into one in entity order: an entity's runs' before its blend's.
fn merge(out: &mut [Crossed], mut mid: usize) {
    let mut at = 0;
    while mid < out.len() {
        at += out[at..mid].partition_point(|c| c.entity.index <= out[mid].entity.index);
        if at == mid {
            return;
        }
        let next = out[at].entity.index;
        let n = out[mid..].partition_point(|c| c.entity.index < next);
        out[at..mid + n].rotate_right(n);
        (at, mid) = (at + n, mid + n);
    }
}
