//! Sound (LLP 1183.000 F2, C4; LLP 1183.001 A16): what a game writes to make a sound,
//! the one stream of commands everything audible goes through, and the mixer that
//! renders that stream with no device, so a test asserts on what a person would hear.
//!
//! - **A one-shot is a cue.** A tick writes [`play`]; the cue leaves the world once
//!   its tick is confirmed, and [`Commands::from_delivery`] makes its command.
//! - **What continues is a look.** `present` declares a [`Voice`] on an entity or an
//!   instance, and a [`Listener`] on the entity that hears. [`Commands::from_looks`]
//!   starts, changes and stops a voice as its look does, and
//!   [`Commands::from_poses`] follows the sources that moved. Neither is ever saved.
//! - **One stream.** Every sound is an [`AudioCommand`] stamped with a tick and a
//!   sample offset. The stream belongs to one history of a simulation; a [`Stream`]
//!   numbers its commands and hands them over in [`Batch`]es, which encode to bytes
//!   and back ([`encode`], [`decode`]).
//! - **One mixer.** [`Mixer`] renders a range of ticks to stereo samples and a
//!   timeline ([`Rendered`]) with the engine's math, so the samples are the same bits
//!   on every architecture. It refuses what it cannot play when it is pushed, and
//!   never panics on what it was given.
//!
//! A game that makes sound registers the crate's list
//! (`Registration::new().list(exact_game_audio::list())`).

#![forbid(unsafe_code)]
// A refusal holds its arguments in place, so making one on the audio thread allocates
// nothing; it is large, and moved only on the path that refuses.
#![allow(clippy::result_large_err)]

mod command;
pub mod facts;
mod ledger;
mod mixer;
pub mod modal;
mod refusal;
pub mod reverse;
mod sound;
mod voice;
mod wire;

pub use command::{
    tick_length, AudioCommand, AudioKind, Batch, Commands, Stream, VoiceKey, VoiceState,
};
pub use facts::{AudioExpect, AudioFacts, BandLevel};
pub use ledger::{Ledger, LEDGER};
pub use mixer::{Late, Level, Mixer, Rendered, SoundKey, Span};
pub use modal::{
    estimate_zero_crossing_hz, synthesize_modal_impact, MaterialProfile, ModalImpact, ModalMode,
};
pub use refusal::{Receipt, Refused, RECEIPT};
pub use reverse::PcmReverseRing;
pub use sound::{Audio, Distance, Envelope, Filter, Noise, Oscillator, Samples, Source, Wave};
pub use wire::{decode, decode_into, encode};

#[cfg(debug_assertions)]
pub use wire::decode_seeded;

use exact_game_core::data::fnv1a;
use exact_game_core::math::{round, Vec3};
use exact_game_core::{components, CueKind, Data, Entity, Track, World};

/// A registered sound: the hash of its name, as a component's id is. The id has
/// no waveform by itself; [`Audio::sound`] maps the same name to a [`Source`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
pub struct SoundId(pub u64);

impl SoundId {
    pub const fn named(name: &str) -> SoundId {
        SoundId(fnv1a(name.as_bytes()))
    }
}

/// A registered bus: the hash of its name. The master bus is always there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
pub struct BusId(pub u64);

impl BusId {
    /// The bus every other bus sums into, and what it renders.
    pub const MASTER: BusId = BusId::named("master");

    pub const fn named(name: &str) -> BusId {
        BusId(fnv1a(name.as_bytes()))
    }
}

/// One in fixed point: 65,536.
const ONE: f32 = 65_536.0;

/// A gain or a pitch, a cue's or a voice's, is below this: so no sum of what the
/// mixer admits leaves `f32`'s range.
pub(crate) const LIMIT: f32 = 256.0;

/// The fixed-point form of a ratio from zero to 256, refusing any other.
fn fixed(x: f32, what: &'static str) -> u32 {
    if !(0.0..LIMIT).contains(&x) {
        refusal::raise(refusal::ratio(what, x));
    }
    round(x * ONE) as u32
}

/// What a batch's bytes are refused for, by the offset the decode stopped at.
pub fn batch_refused(error: &exact_game_core::data::DecodeError) -> Refused {
    refusal::batch_bytes(refusal::at(error))
}

/// An amplitude in fixed point, 65,536 to one. A cue saves it as an integer, so two
/// hosts encode one cue alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
pub struct Gain(pub u32);

impl Gain {
    pub const UNITY: Gain = Gain(65_536);
    pub const ZERO: Gain = Gain(0);

    /// The nearest gain to an amplitude.
    ///
    /// # Panics
    /// When the amplitude is negative, not finite, or 256 or more.
    pub fn new(amplitude: f32) -> Gain {
        Gain(fixed(amplitude, "gain"))
    }

    pub fn to_f32(self) -> f32 {
        self.0 as f32 / ONE
    }
}

/// A playback rate in fixed point, 65,536 to one: two plays an octave up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
pub struct Pitch(pub u32);

impl Pitch {
    pub const UNITY: Pitch = Pitch(65_536);

    /// The nearest pitch to a rate.
    ///
    /// # Panics
    /// When the rate is negative, not finite, or 256 or more.
    pub fn new(rate: f32) -> Pitch {
        Pitch(fixed(rate, "pitch"))
    }

    pub fn to_f32(self) -> f32 {
        self.0 as f32 / ONE
    }
}

/// What a [`PLAY`] cue carries: a one-shot sound.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Play {
    pub sound: SoundId,
    pub bus: BusId,
    pub gain: Gain,
    pub pitch: Pitch,
    /// Where the cue's source was when the tick emitted it, so a delivery places it
    /// without reading the world. `None` is heard without a place.
    pub place: Option<Vec3>,
}

/// The cue kind of a one-shot sound.
pub const PLAY: CueKind = CueKind::named("exact.audio.play");

/// A sound that continues while `present` declares it, on an entity (whose world
/// pose places it) or on a keyed instance (heard without a place). It starts when it
/// appears, changes when its values do, and stops when its scope stops declaring it.
/// Gain and pitch are tracks, which the mixer evaluates at every sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Voice {
    pub sound: SoundId,
    pub bus: BusId,
    pub gain: Track<f32>,
    pub pitch: Track<f32>,
}

impl Voice {
    /// A voice of a sound on the master bus, at unity gain and pitch.
    pub fn new(sound: SoundId) -> Voice {
        Voice {
            sound,
            bus: BusId::MASTER,
            gain: Track::constant(1.0),
            pitch: Track::constant(1.0),
        }
    }

    pub fn bus(mut self, bus: BusId) -> Voice {
        self.bus = bus;
        self
    }

    pub fn gain(mut self, gain: f32) -> Voice {
        self.gain = Track::constant(gain);
        self
    }

    pub fn pitch(mut self, pitch: f32) -> Voice {
        self.pitch = Track::constant(pitch);
        self
    }

    pub fn gain_track(mut self, gain: Track<f32>) -> Voice {
        self.gain = gain;
        self
    }

    pub fn pitch_track(mut self, pitch: Track<f32>) -> Voice {
        self.pitch = pitch;
        self
    }
}

/// The entity that hears: placed sounds are attenuated by their distance from its
/// world pose and panned by their direction from it. Declared on an entity, by one
/// scope at a time. With none, the listener is at the origin, facing −z.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listener;

components! {
    looks: [Voice, Listener],
    cues: [PLAY],
}

/// A one-shot sound, emitted from a tick when this is dropped: at the end of the
/// statement that makes it, unless it is kept.
///
/// ```
/// use exact_game_audio::{self as audio, BusId, Gain, SoundId};
/// use exact_game_core::{Entity, World};
///
/// const THUD: SoundId = SoundId::named("thud");
/// const EFFECTS: BusId = BusId::named("effects");
///
/// fn landed(w: &mut World, body: Entity) {
///     audio::play(w, THUD).at(body).bus(EFFECTS).gain(Gain::new(0.5));
/// }
/// ```
pub struct Shot<'w> {
    world: &'w World,
    source: Option<Entity>,
    play: Play,
}

/// A one-shot sound on the master bus at unity gain and pitch, heard without a place.
pub fn play(w: &World, sound: SoundId) -> Shot<'_> {
    let play = Play {
        sound,
        bus: BusId::MASTER,
        gain: Gain::UNITY,
        pitch: Pitch::UNITY,
        place: None,
    };
    Shot {
        world: w,
        source: None,
        play,
    }
}

impl Shot<'_> {
    /// Makes an entity the cue's source, placed where it is in the world now: the
    /// translation of the world pose the step would give it for its chain as it is
    /// at this point of the tick ([`World::pose_now`]). A source without a
    /// transform is heard without a place. Its work is the source's ancestors.
    pub fn at(mut self, source: Entity) -> Self {
        self.source = Some(source);
        self.play.place = self.world.pose_now(source).map(|p| p.translation);
        self
    }

    /// As [`Shot::at`], broken by a seeded failure.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn at_seeded(mut self, source: Entity, seed: Fault) -> Self {
        self.source = Some(source);
        self.play.place = seeded_place(self.world, source, Some(seed));
        self
    }

    pub fn bus(mut self, bus: BusId) -> Self {
        self.play.bus = bus;
        self
    }

    pub fn gain(mut self, gain: Gain) -> Self {
        self.play.gain = gain;
        self
    }

    pub fn pitch(mut self, pitch: Pitch) -> Self {
        self.play.pitch = pitch;
        self
    }
}

/// A one-shot's place as a seeded failure misplaces it.
#[cfg(debug_assertions)]
fn seeded_place(w: &World, source: Entity, seed: Option<Fault>) -> Option<Vec3> {
    use exact_game_core::{math::Pose, Transform};
    let mut point = w.get::<Transform>(source)?.0.translation;
    match seed {
        Some(Fault::CueAtLocal) => return Some(point),
        Some(Fault::CueBottomUp) => {}
        _ => return w.pose_now(source).map(|p| p.translation),
    }
    let mut above = w.parent(source);
    while let Some(parent) = above {
        if let Some(t) = w.get::<Transform>(parent) {
            let rotation = t.0.rotation.unit();
            point = Pose { rotation, ..t.0 }.transform(point);
        }
        above = w.parent(parent);
    }
    Some(point)
}

impl Drop for Shot<'_> {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.world.cue(PLAY, self.source, self.play);
        }
    }
}

/// A way a piece is broken on purpose, for a check to refuse.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A voice whose look is gone keeps playing: no stop, and no rebuild.
    VoiceOutlivesScope,
    /// Every instance's voice is restated at every call, changed or not.
    RestateVoices,
    /// A bus's gain is taken as one.
    IgnoreBusGain,
    /// A placed sound is not attenuated by its distance.
    NoDistance,
    /// A gain is evaluated once a tick, at its start.
    GainPerTick,
    /// Sounds are summed in the reverse of their order.
    ReverseOrder,
    /// Each render allocates.
    AllocatePerRender,
    /// A player's refusal is made as the shared type, its arguments on the heap.
    RefusalAllocates,
    /// Each segment visits every slot, playing or not.
    MixIdleSlots,
    /// A stream with bytes after its last command decodes.
    AcceptTrailing,
    /// A zero-phase track is accepted in the longer fractional form.
    AcceptZeroPhase,
    /// A sequence the mixer took is protected from 64 commands on no longer.
    AgeOut,
    /// A rebuild drops no queued look command.
    RebuildKeepsQueued,
    /// A rebuild stops no voice that started after its tick.
    RebuildKeepsStarted,
    /// A one-shot whose samples never advance is queued.
    AcceptStuckShot,
    /// A voice's gain and pitch, and a listener's rotation, are not bounded.
    Unbounded,
    /// An offset past its tick's length is taken, when pushed or decoded.
    AcceptAnyOffset,
    /// A start past the slots is not reported.
    DropSilently,
    /// A second listener is taken, not refused.
    SecondListener,
    /// A rebuild does not restate the listener.
    ForgetListener,
    /// A voice whose source lost its world pose stays where it was.
    KeepLostPose,
    /// A voice that moves to another bus keeps its span on the first.
    SpanKeepsBus,
    /// A boundary is faded over one sample: a cut.
    NoFade,
    /// A render at another tick rate is taken without a new history.
    AnyRate,
    /// A command for a tick already rendered is dropped.
    DropLate,
    /// A bus's ramp left unfinished when a history begins is finished at the new tick's length.
    RampTakesNewTick,
    /// A ramp moves between gains the envelope already shaped, as a release ends under it.
    RampEnveloped,
    /// A render's bytes are not counted before its buffers are reserved.
    AnySize,
    /// A buffer that cannot be reserved panics, as `Vec::reserve` does.
    PanicOnAlloc,
    /// A render refused for its size or its allocation moves the clock as if it had rendered.
    RefusalMovesClock,
    /// `Stream::retry` numbers its batch after the refused one, as `Stream::batch` does.
    RetryKeepsNumbers,
    /// `Stream::retry` keeps the places the refused batch made.
    RetryKeepsPlaces,
    /// A command a shift began before the cursor is late, though its tick was not rendered.
    LateByInstant,
    /// A shift computes the next tick's end before it checks for a history, and an
    /// empty render's end is not held at the cursor.
    ShiftUnchecked,
    /// A command for a tick already rendered applies at its tick's instant as shifts
    /// moved it, and is late only by that.
    LateFollowsShift,
    /// A player sets its clock back to the history's origin at its first batch,
    /// pushed again or not.
    FirstBatchRestarts,
    /// A player's key ledger is kept across histories.
    LedgerKeepsHistory,
    /// A refused command's refusal does not name it.
    CommandUnnamed,
    /// A ledger takes a cue of the first entity spawned for one with no source.
    LedgerAliasesSource,
    /// A player's skip fades nothing out.
    SkipCuts,
    /// A player skips the whole gap in one render.
    SkipWhole,
    /// A one-shot's source is placed at its transform, relative to its parent.
    CueAtLocal,
    /// A listener whose entity lost its world pose stays where it was.
    KeepLostListener,
    /// A pose taken off looks for the listener among every look.
    ListenerByScan,
    /// A one-shot's source is placed by carrying its translation up its parents,
    /// one transform at a time from the source.
    CueBottomUp,
    /// A sound a history's end fades out reads its gain and pitch on the new clock.
    FadeTakesNewClock,
    /// A sound a history's end fades out holds its gain and pitch at their targets.
    FadeHoldsTarget,
    /// A low-pass's coefficient is its angular step itself, not `w / (1 + w)`.
    FilterLinear,
    /// A filtered sound plays unfiltered.
    FilterSkipped,
    /// A filter's state is forgotten at each render: it starts from rest again.
    FilterForgets,
    /// Whether a sound has a filter is asked at every sample, as one loop renders
    /// every sound.
    FilterPerSample,
    /// A rebuild puts a continuing voice's filter memory at rest, and keeps its phase.
    RebuildRestsFilter,
    /// A sound takes the filter memory of its key's sound fading out, and starts its
    /// phase from zero.
    FilterOutlivesHistory,
    /// A sound takes the phase of its key's sound fading out.
    PhaseOutlivesHistory,
    /// A sound takes the noise word of its key's sound fading out.
    NoiseOutlivesHistory,
    /// A source of two channels is filtered as one: its right takes its left's.
    FilterMonoStereo,
    /// A placed sound is heard by the default distance model whatever its own.
    DistanceDefault,
    /// A linear model is not held at its max: past it, the gain falls below zero.
    LinearUnclamped,
    /// The default model is the inverse's formula, which rounds apart from
    /// `1 / max(d, 1)` past 2^24.
    DefaultByFormula,
    /// An exponential model's ratio is taken in `f32`, where a far distance over a
    /// small reference is an infinity.
    RatioInSingle,
    /// A registration decodes each sound's filter and model as the defaults, and keeps
    /// the bytes they came in.
    DecodeDropsHeard,
}
