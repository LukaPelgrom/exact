//! Views (LLP 1183.000 F3): what only the host knows, read once a view at each
//! presented tick, and that view's own overlay of looks.
//!
//! The types here have no `Data` implementation, and nothing passed to `tick` or
//! `present` exposes one, so a size, a safe area, an anchor or a camera cannot
//! reach saved state.

use crate::looks::{Delta, Looks, Owner, RowKey};
use crate::math::{Pose, Vec2};
use crate::present::{Instance, Key, Run};
use crate::registry::Look;
use crate::{Lifetime, Read, Revision, Settings, Sim, Tick};
use exact_game_store::Entity;

/// A size in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

/// A box in a view, in points from its top left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// What a view keeps clear at each edge, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// How a camera projects. A lens is made by a constructor and read by matching
/// with `..`, so it can gain a field (a shift, a far plane) or a kind without
/// breaking a game that makes or reads one.
///
/// ```compile_fail,E0639
/// use exact_game_core::*;
///
/// let lens = Lens::Perspective { fov_y: 1.0, near: 0.1 };
/// ```
///
/// ```
/// use exact_game_core::*;
///
/// let lens = Lens::perspective(1.0, 0.1);
/// assert!(matches!(lens, Lens::Perspective { near, .. } if near == 0.1));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Lens {
    /// Parallel rays: `height` world units fill the view's height.
    #[non_exhaustive]
    Orthographic { height: f32, shift: Vec2 },
    /// Rays from a point: `fov_y` is the vertical field of view in radians, and
    /// `near` the distance of the nearest thing drawn.
    #[non_exhaustive]
    Perspective { fov_y: f32, near: f32, shift: Vec2 },
}

impl Lens {
    /// Parallel rays: `height` world units fill the view's height.
    pub fn orthographic(height: f32) -> Lens {
        Lens::Orthographic {
            height,
            shift: Vec2::ZERO,
        }
    }

    /// Rays from a point, with a vertical field of view of `fov_y` radians, that
    /// draw nothing nearer than `near`.
    pub fn perspective(fov_y: f32, near: f32) -> Lens {
        Lens::Perspective {
            fov_y,
            near,
            shift: Vec2::ZERO,
        }
    }
    /// Moves the optical centre by an NDC offset; refuses invalid lens fields.
    pub fn with_shift(self, value: Vec2) -> Self {
        self.shifted::<false>(value)
    }
    fn shifted<const SKIP: bool>(mut self, value: Vec2) -> Self {
        match &mut self {
            Self::Orthographic { shift, .. } | Self::Perspective { shift, .. } => *shift = value,
        }
        if !SKIP {
            self.validate();
        }
        self
    }
    /// Refuses every non-finite or out-of-range field, naming its value and repair.
    pub fn validate(&self) {
        let field = |name: &str, value: f32, valid: bool, repair: &str| {
            if !value.is_finite() || !valid {
                #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
                {
                    let _ = (name, value, repair);
                    panic!("E0001");
                }
                #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
                panic!("lens {name}={value}: use {repair}");
            }
        };
        let shift = match *self {
            Self::Orthographic { height, shift } => {
                field("height", height, height > 0., "a finite height > 0");
                shift
            }
            Self::Perspective { fov_y, near, shift } => {
                field(
                    "fov_y",
                    fov_y,
                    fov_y > 0. && fov_y < core::f32::consts::PI,
                    "a finite fov_y in (0, pi)",
                );
                field("near", near, near > 0., "a finite near > 0");
                shift
            }
        };
        field("shift.x", shift.x, true, "a finite shift.x offset");
        field("shift.y", shift.y, true, "a finite shift.y offset");
    }
    /// The optical centre's NDC offset.
    pub fn shift(&self) -> Vec2 {
        match self {
            Self::Orthographic { shift, .. } | Self::Perspective { shift, .. } => *shift,
        }
    }
}

/// A view's camera at one tick: where it is and how it projects. It belongs to the
/// view, like a size or an anchor: it has no encoding and is in no save and no hash.
///
/// It is made by [`Camera::new`], so it can gain a field without breaking a game:
///
/// ```compile_fail,E0639
/// use exact_game_core::*;
///
/// let (pose, lens) = (math::Pose::IDENTITY, Lens::orthographic(10.0));
/// let camera = Camera { pose, lens };
/// ```
///
/// ```
/// use exact_game_core::*;
///
/// let camera = Camera::new(math::Pose::IDENTITY, Lens::orthographic(10.0));
/// assert_eq!(camera.lens, Lens::orthographic(10.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Camera {
    pub pose: Pose,
    pub lens: Lens,
}

impl Camera {
    /// A camera at a pose; refuses non-finite or out-of-range lens fields.
    pub fn new(pose: Pose, lens: Lens) -> Camera {
        lens.validate();
        Camera { pose, lens }
    }
}

/// What a rig is told each tick besides the world.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RigTick {
    pub tick: Tick,
    pub size: Size,
    pub safe: Rect,
    pub settings: Settings,
}

impl RigTick {
    /// Creates the per-tick view facts passed to [`Rig::step`].
    pub fn new(tick: Tick, size: Size, safe: Rect, settings: Settings) -> Self {
        Self {
            tick,
            size,
            safe,
            settings,
        }
    }
}

/// What a step produced.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Shot {
    pub camera: Camera,
    /// Suppresses interpolation from the previous camera.
    pub cut: bool,
    /// The rig has motion pending even if the world stays unchanged.
    pub moving: bool,
}

impl Shot {
    /// Creates a shot with its camera, discontinuity flag, and pending-motion flag.
    pub fn new(camera: Camera, cut: bool, moving: bool) -> Self {
        Self {
            camera,
            cut,
            moving,
        }
    }
}

/// Camera behaviour owned by a view and stepped at each simulation tick.
/// Rigs transfer between host threads; their state must be `Send`.
/// ```compile_fail,E0277
/// use exact_game_core::{Rig, RigTick, Shot, Read};
/// #[derive(Clone)]
/// struct Local(std::rc::Rc<()>);
/// impl Rig for Local {
///     fn step(&mut self, _: &Read, _: &RigTick) -> Shot { unreachable!() }
///     fn cut(&mut self) {}
///     fn clone_rig(&self) -> Box<dyn Rig> { Box::new(self.clone()) }
/// }
/// ```
pub trait Rig: Send + 'static {
    /// Advances the rig once per simulation tick while attached.
    fn step(&mut self, w: &Read, at: &RigTick) -> Shot;
    /// Projects the current motion and configuration into new view geometry
    /// without advancing the tick. A rig returning `None` keeps its camera.
    /// A wrapper may ask a child for a projection before its first step.
    fn reframe(&self, _w: &Read, _at: &RigTick) -> Option<Camera> {
        None
    }
    /// Projects a stepped shot without advancing time. A rig can update its
    /// effective motion under new view settings while preserving the cut.
    fn reframe_shot(&self, w: &Read, at: &RigTick, previous: Shot) -> Shot {
        Shot {
            camera: self.reframe(w, at).unwrap_or(previous.camera),
            ..previous
        }
    }
    /// The next step starts from where the rig wants to be, with no motion carried over.
    fn cut(&mut self);
    /// A copy with the same configuration and the same motion, for a checkpoint.
    fn clone_rig(&self) -> Box<dyn Rig>;
}

impl Clone for Box<dyn Rig> {
    fn clone(&self) -> Self {
        (**self).clone_rig()
    }
}

impl Rig for Box<dyn Rig> {
    fn step(&mut self, w: &Read, at: &RigTick) -> Shot {
        (**self).step(w, at)
    }
    fn reframe(&self, w: &Read, at: &RigTick) -> Option<Camera> {
        (**self).reframe(w, at)
    }
    fn reframe_shot(&self, w: &Read, at: &RigTick, previous: Shot) -> Shot {
        (**self).reframe_shot(w, at, previous)
    }
    fn cut(&mut self) {
        (**self).cut();
    }
    fn clone_rig(&self) -> Box<dyn Rig> {
        (**self).clone_rig()
    }
}

#[derive(Clone)]
struct AnchorRevision(std::sync::Arc<()>);

impl PartialEq for AnchorRevision {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

type ReframeKey = (Size, Rect, f32, Revision, Settings, Option<AnchorRevision>);

trait RigSlot: Send {
    fn reframe_key(&mut self) -> &mut Option<ReframeKey>;
    fn any(&mut self) -> &mut dyn core::any::Any;
    fn copy(&self) -> Box<dyn RigSlot>;
    fn step(&mut self, w: &Read, at: &RigTick) -> Shot;
    fn reframe_shot(&self, w: &Read, at: &RigTick, previous: Shot) -> Shot;
    fn cut(&mut self);
}

#[derive(Clone)]
struct StoredRig<T>(T, Option<ReframeKey>);

impl<T: Rig + Clone> RigSlot for StoredRig<T> {
    fn reframe_key(&mut self) -> &mut Option<ReframeKey> {
        &mut self.1
    }

    fn any(&mut self) -> &mut dyn core::any::Any {
        &mut self.0
    }

    fn copy(&self) -> Box<dyn RigSlot> {
        Box::new(self.clone())
    }

    fn step(&mut self, w: &Read, at: &RigTick) -> Shot {
        self.0.step(w, at)
    }

    fn reframe_shot(&self, w: &Read, at: &RigTick, previous: Shot) -> Shot {
        self.0.reframe_shot(w, at, previous)
    }

    fn cut(&mut self) {
        self.0.cut();
    }
}
impl Clone for Box<dyn RigSlot> {
    fn clone(&self) -> Self {
        (**self).copy()
    }
}

/// A view's typed rig and camera history, kept beside a world checkpoint.
/// It has no encoding and cannot enter a save or hash.
#[derive(Clone, Default)]
pub struct KeptView {
    id: ViewId,
    generation: Option<Lifetime>,
    published: Option<Tick>,
    configured: Option<Tick>,
    rig: Option<Box<dyn RigSlot>>,
    shot: Option<Shot>,
    camera: Option<Camera>,
    before: Option<Camera>,
    moving: bool,
    tick: Option<Tick>,
    lifetime: Option<Lifetime>,
    cut: bool,
    #[cfg(all(test, debug_assertions))]
    unchecked_transfer: bool,
}

impl KeptView {
    /// Rebinds a view sidecar across two histories at the same saved boundary.
    /// It refuses a sidecar from another source boundary or unequal saves.
    pub fn transfer(mut self, from: &Sim, to: &Sim) -> Result<Self, &'static str> {
        if self.lifetime.as_ref() != Some(from.lifetime()) {
            return Err("history mismatch: transfer a keep from the source simulation");
        }
        #[cfg(all(test, debug_assertions))]
        let unchecked = self.unchecked_transfer;
        #[cfg(not(all(test, debug_assertions)))]
        let unchecked = false;
        if !unchecked
            && (self.generation.as_ref() != Some(&from.presentation)
                || self.configured != Some(from.tick()))
        {
            return Err(
                "boundary mismatch: keep the view at the source simulation's current boundary",
            );
        }
        if from.save() != to.save() {
            return Err("state mismatch: transfer between equal saved boundaries");
        }
        self.lifetime = Some(to.lifetime().clone());
        Ok(self)
    }
}

/// Which view of a world a `View` is. Its host gives it: the engine counts
/// nothing, so two hosts of one process number their views as they like. A
/// renderer keeps what it holds for a view under its id, so the views drawn by
/// one renderer have different ids.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewId(pub u32);

/// One view of a world: what the host knows about it, its overlay of looks and its
/// camera. A test builds one by hand.
#[derive(Default)]
pub struct View {
    linear_scene: Option<SceneCheck>,
    id: ViewId,
    size: Size,
    scale: f32,
    safe_area: Insets,
    anchors: Vec<(String, Rect)>,
    anchor_revision: Option<AnchorRevision>,
    looks: Looks,
    rows: Vec<RowKey>,
    /// Set while a run's declarations are applied. An application that a panic
    /// unwound out of leaves it set, and the one after it starts the overlay over.
    unfinished: bool,
    kept: KeptView,
    #[cfg(all(test, debug_assertions))]
    fault: Option<tests::Fault>,
}

type SceneCheck = fn(bool, fn() -> !);

impl View {
    /// Requests a linear float scene, encoded by a registered post producer.
    pub fn lit(mut self) -> Self {
        self.linear_scene = Some(|supported, refuse| {
            if !supported {
                refuse();
            }
        });
        self
    }

    /// Whether this view requests a linear float scene.
    pub fn linear_scene(&self) -> bool {
        self.linear_scene.is_some()
    }

    /// Checks an optional scene provider before the renderer consumes uploads.
    #[doc(hidden)]
    pub fn check_scene(&self, supported: bool, refuse: fn() -> !) {
        if let Some(check) = self.linear_scene {
            check(supported, refuse);
        }
    }

    /// The view `id`, of a size in points, at a number of pixels a point.
    pub fn new(id: ViewId, size: Size, scale: f32) -> View {
        View {
            id,
            size,
            scale,
            kept: KeptView {
                id,
                ..KeptView::default()
            },
            ..View::default()
        }
    }

    /// The id its host gave it.
    pub fn id(&self) -> ViewId {
        self.id
    }

    /// Changes the target's dimensions, keeping the overlay, camera and host facts.
    /// The host validates its size and scale before changing the surface.
    pub fn resize(&mut self, size: Size, scale: f32) {
        self.size = size;
        self.scale = scale;
    }

    /// Its size in pixels, each dimension rounded to the nearest: the size of the
    /// target a host draws it to.
    pub fn size_pixels(&self) -> [u32; 2] {
        let pixels = |points: f32| (points * self.scale + 0.5) as u32;
        [pixels(self.size.width), pixels(self.size.height)]
    }

    /// Pixels a point.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn with_safe_area(mut self, safe_area: Insets) -> View {
        self.set_safe_area(safe_area);
        self
    }

    /// The safe-area insets in points.
    pub fn safe_area(&self) -> Insets {
        self.safe_area
    }

    /// Updates the host's safe-area insets in points.
    pub fn set_safe_area(&mut self, safe_area: Insets) {
        self.safe_area = safe_area;
    }

    /// Names the box of something outside the world that the game points at.
    pub fn with_anchor(mut self, name: &str, rect: Rect) -> View {
        self.anchors.push((name.to_owned(), rect));
        self.anchor_revision = Some(AnchorRevision(std::sync::Arc::new(())));
        self
    }

    /// The overlay the game's `view` declared for this view at its last run.
    pub fn looks(&self) -> &Looks {
        &self.looks
    }

    /// The displayed camera and its predecessor, absent on a cut or at rest.
    pub fn camera(&self) -> Option<(&Camera, Option<&Camera>)> {
        let camera = self.kept.camera.as_ref()?;
        Some((
            camera,
            self.kept.before.as_ref().filter(|before| *before != camera),
        ))
    }

    /// Keeps an independent rig copy and its configuration, step and publication ticks.
    pub fn keep(&self) -> KeptView {
        let kept = self.kept.clone();
        #[cfg(all(test, debug_assertions))]
        let kept = {
            let mut kept = kept;
            kept.unchecked_transfer = self.fault == Some(tests::Fault::UncheckedTransfer);
            kept
        };
        kept
    }
    /// Restores a sidecar for this view and history, no later than the world's tick.
    /// Refuses a different view, history or future tick before changing this view.
    pub fn put_back(&mut self, sim: &Sim, mut kept: KeptView) -> Result<(), &'static str> {
        #[cfg(all(test, debug_assertions))]
        let unchecked = self.fault == Some(tests::Fault::UncheckedKeep);
        #[cfg(not(all(test, debug_assertions)))]
        let unchecked = false;
        if !unchecked {
            if kept.id != self.id {
                return Err("view mismatch: use this view's keep");
            }
            if kept.lifetime.as_ref() != Some(sim.lifetime()) {
                return Err("history mismatch: use a keep from this simulation's history");
            }
            if kept.tick.max(kept.published).max(kept.configured) > Some(sim.tick()) {
                return Err("future keep: use this view's keep at or before the world's tick");
            }
        }
        kept.configured = Some(sim.tick());
        #[cfg(all(test, debug_assertions))]
        if self.fault == Some(tests::Fault::UnstampedPutBack) {
            kept.configured = None;
        }
        kept.generation = Some(sim.presentation.clone());
        self.kept = kept;
        #[cfg(all(test, debug_assertions))]
        if self.fault == Some(tests::Fault::ForgetTick) {
            self.kept.tick = None;
        }
        #[cfg(all(test, debug_assertions))]
        if self.fault == Some(tests::Fault::ForgetType) {
            self.kept.rig = None;
        }
        Ok(())
    }
    /// Whether the displayed rig shot still has motion pending.
    pub fn rig_moving(&self) -> bool {
        self.kept.moving
    }
    /// The presentation generation this view is attached to.
    #[doc(hidden)]
    pub fn presentation_generation(&self) -> Option<&crate::Lifetime> {
        self.kept.generation.as_ref()
    }
    /// Resets rig motion and cuts the next displayed camera.
    pub fn cut_rig(&mut self) {
        if let Some(rig) = &mut self.kept.rig {
            rig.cut();
        }
        self.kept.camera = None;
        self.kept.before = None;
        self.kept.published = None;
        self.kept.moving = false;
        self.kept.tick = None;
        self.kept.shot = None;
        self.kept.cut = true;
    }
    #[cfg(all(test, debug_assertions))]
    pub(crate) fn seeded(&self, fault: tests::Fault) -> bool {
        self.fault == Some(fault)
    }
    pub(crate) fn attach(&mut self, sim: &Sim) -> bool {
        let stale = self.kept.generation.as_ref() != Some(&sim.presentation);
        #[cfg(all(test, debug_assertions))]
        let stale = stale && self.fault != Some(tests::Fault::StaleGeneration);
        #[cfg(all(test, debug_assertions))]
        let stale = stale || self.fault == Some(tests::Fault::OverCut);
        let ready = self.kept.configured.is_some() && !self.unfinished;
        #[cfg(all(test, debug_assertions))]
        let ready = ready || self.fault == Some(tests::Fault::PrematureAttach);
        if self.kept.lifetime.as_ref() == Some(sim.lifetime()) && !stale {
            #[cfg(all(test, debug_assertions))]
            if !ready && self.fault == Some(tests::Fault::RetryCut) {
                self.cut_rig();
                self.kept.configured = None;
            }
            return !ready;
        }
        self.cut_rig();
        self.kept.configured = None;
        self.kept.lifetime = Some(sim.lifetime().clone());
        self.kept.generation = Some(sim.presentation.clone());
        true
    }
    fn rig_tick(&self, tick: Tick, settings: Settings) -> RigTick {
        let (s, i) = (self.size, self.safe_area);
        RigTick::new(
            tick,
            s,
            Rect {
                x: i.left,
                y: i.top,
                width: (s.width - i.left - i.right).max(0.0),
                height: (s.height - i.top - i.bottom).max(0.0),
            },
            settings,
        )
    }
    fn shot(&mut self, read: &Read, settings: &Settings) -> Option<Shot> {
        self.kept.rig.as_ref()?;
        let at = self.rig_tick(read.tick(), *settings);
        let key = (
            at.size,
            at.safe,
            self.scale,
            read.revision(),
            at.settings,
            self.anchor_revision.clone(),
        );
        let collapsed = at.safe.width == 0.0 || at.safe.height == 0.0;
        let same_tick = self.kept.tick == Some(at.tick);
        let rig = self.kept.rig.as_mut()?;
        // A collapsed view holds its camera, so what it shows does not move; the
        // rig's own shot is kept for the view to reopen from.
        let held = |shot: Shot| Shot {
            moving: shot.moving && !collapsed,
            ..shot
        };
        let mut shot = if same_tick {
            if collapsed {
                *rig.reframe_key() = Some(key);
                return self.kept.shot.map(held);
            }
            if rig.reframe_key().as_ref() == Some(&key) {
                return None;
            }
            rig.reframe_shot(read, &at, self.kept.shot?)
        } else {
            let shot = rig.step(read, &at);
            #[cfg(all(test, debug_assertions))]
            if self.fault == Some(tests::Fault::DoubleStep) {
                rig.step(read, &at);
            }
            shot
        };
        self.validate_camera(shot.camera);
        if collapsed {
            if let Some(previous) = self.kept.shot {
                shot.camera = previous.camera;
            }
        }
        *self.kept.rig.as_mut().unwrap().reframe_key() = Some(key);
        self.kept.tick = Some(at.tick);
        self.kept.shot = Some(shot);
        Some(held(shot))
    }
    fn validate_camera(&self, camera: Camera) {
        #[cfg(all(test, debug_assertions))]
        if self.fault == Some(tests::Fault::UncheckedLens) {
            return;
        }
        camera.lens.validate();
    }
    fn show(&mut self, shot: Shot, tick: Tick) {
        #[cfg(all(test, debug_assertions))]
        let shot = Shot {
            cut: shot.cut && self.fault != Some(tests::Fault::DropCut),
            moving: shot.moving && self.fault != Some(tests::Fault::DropMoving),
            ..shot
        };
        let same_tick = self.kept.published == Some(tick);
        #[cfg(all(test, debug_assertions))]
        let same_tick = same_tick
            && !(self.fault == Some(tests::Fault::RepeatHand)
                && self.kept.camera == Some(shot.camera));
        self.kept.moving = shot.moving;
        if shot.cut || self.kept.cut {
            self.kept.before = None;
        } else if !same_tick {
            self.kept.before = self.kept.camera;
        }
        self.kept.published = Some(tick);
        self.kept.camera = Some(shot.camera);
        self.kept.cut = false;
    }
    pub(crate) fn step_rig(&mut self, read: &Read, settings: &Settings) {
        #[cfg(all(test, debug_assertions))]
        if self.fault == Some(tests::Fault::PresentedOnly) {
            return;
        }
        if let Some(shot) = self.shot(read, settings) {
            self.show(shot, read.tick());
        }
    }

    pub(crate) fn tick(&mut self) -> ViewTick<'_> {
        ViewTick {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            bake: None,
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            look_rows: None,
            view: self,
            run: Run::new((u32::MAX, u32::MAX)),
            ordered: 0,
            camera: None,
            cut: false,
        }
    }

    /// Replaces the overlay, clearing partial declarations after an unwound apply.
    pub(crate) fn apply(&mut self, run: Run, forget: bool, keeps: bool) -> ViewReport {
        if std::mem::replace(&mut self.unfinished, true) && !keeps {
            self.looks.clear();
            self.rows.clear();
        }
        if forget {
            self.kept.before = None;
        }
        let mut delta = Delta::default();
        self.looks.begin(Vec::new());
        self.rows = self.looks.apply(&self.rows, run.rows, &mut delta, false);
        self.unfinished = false;
        let Delta {
            added,
            changed,
            removed,
            kept,
        } = delta;
        ViewReport {
            added,
            changed,
            removed,
            kept,
        }
    }
}

/// What one run of `view` did to a view's overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewReport {
    pub added: u64,
    pub changed: u64,
    pub removed: u64,
    pub kept: u64,
}

/// What `view` reads and writes: one view's facts, and its retained overlay. What
/// it declares replaces what the last run declared. Overlay looks are exclusive
/// to this view but use its world camera; they are not a screen-space or always-on-top layer.
pub struct ViewTick<'a> {
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub(crate) bake: Option<crate::authoring::LookBake>,
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub(crate) look_rows: Option<&'a crate::LookRows>,
    view: &'a mut View,
    run: Run,
    ordered: u32,
    camera: Option<Camera>,
    cut: bool,
}

impl ViewTick<'_> {
    pub fn size_points(&self) -> Size {
        self.view.size
    }

    /// The view's size in pixels, each dimension rounded to the nearest.
    pub fn size_pixels(&self) -> [u32; 2] {
        self.view.size_pixels()
    }

    /// Pixels a point.
    pub fn scale(&self) -> f32 {
        self.view.scale
    }

    pub fn safe_area(&self) -> Insets {
        self.view.safe_area()
    }

    /// The box of a named anchor, if the host supplies one.
    pub fn anchor(&self, name: &str) -> Option<Rect> {
        self.view
            .anchors
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, rect)| *rect)
    }

    /// Sets a look on an entity, in this view alone.
    pub fn look<L: Look>(&mut self, entity: Entity, value: L) {
        self.run.set(Owner::Entity(entity), value);
    }

    /// A look instance of this view alone, under a key.
    pub fn instance<K: Key + ?Sized>(&mut self, key: &K) -> Instance<'_> {
        self.run.instance(key)
    }

    /// A look instance keyed by its place in this run's ordered declaration
    /// sequence. Omitting calls replaces the prior sequence; repeated look types
    /// remain distinct.
    pub fn ordered_instance(&mut self, channel: &str) -> Instance<'_> {
        let ordinal = self.ordered;
        self.ordered = self.ordered.wrapping_add(1);
        self.run.ordered_instance(channel, ordinal)
    }

    /// Installs this type once, retaining its motion on subsequent runs.
    /// Parameter changes land when `view` runs: on attachment and presented ticks.
    /// A change that must land on a particular tick belongs in a rig (a director).
    pub fn rig<T: Rig + Clone>(&mut self, make: impl FnOnce() -> T) -> &mut T {
        #[cfg(all(test, debug_assertions))]
        if self.view.fault == Some(tests::Fault::Reinstall) {
            self.clear_rig();
        }
        let kept = &mut self.view.kept;
        if !kept.rig.as_mut().is_some_and(|r| r.any().is::<T>()) {
            kept.cut |= kept.rig.is_some();
            #[cfg(all(test, debug_assertions))]
            if self.view.fault == Some(tests::Fault::FirstInstallCut) {
                kept.cut = true;
            }
            kept.rig = Some(Box::new(StoredRig(make(), None)));
            kept.tick = None;
            kept.shot = None;
        }
        kept.rig.as_mut().unwrap().any().downcast_mut().unwrap()
    }
    /// Removes the rig; a run with no hand camera then has no camera.
    pub fn clear_rig(&mut self) {
        self.view.kept.rig = None;
        self.view.kept.tick = None;
        self.view.kept.shot = None;
    }
    /// Cuts this run's hand-set camera.
    pub fn cut_camera(&mut self) {
        self.cut = true;
    }
    /// Shows a hand camera this tick while the attached rig continues stepping.
    pub fn camera(&mut self, camera: Camera) {
        self.view.validate_camera(camera);
        self.camera = Some(camera);
    }

    pub(crate) fn finish(self, read: &Read, settings: &Settings, step: bool) -> Run {
        let shot = if step {
            let shot = self.view.shot(read, settings);
            #[cfg(all(test, debug_assertions))]
            if shot.is_none() && self.view.fault == Some(tests::Fault::ForgetShot) {
                self.view.kept.shot = None;
            }
            shot.or(self.view.kept.shot)
        } else {
            None
        };
        #[cfg(all(test, debug_assertions))]
        let camera = self
            .camera
            .filter(|_| self.view.fault != Some(tests::Fault::DropHand));
        #[cfg(not(all(test, debug_assertions)))]
        let camera = self.camera;
        if let Some(camera) = camera {
            self.view
                .show(Shot::new(camera, self.cut, false), read.tick());
        } else if let Some(shot) = shot {
            self.view.show(shot, read.tick());
        } else if self.view.kept.rig.is_none() {
            self.view.kept.camera = None;
            self.view.kept.before = None;
            self.view.kept.moving = false;
        }
        self.view.kept.configured = Some(read.tick());
        #[cfg(all(test, debug_assertions))]
        if self.view.fault == Some(tests::Fault::Unstamped) {
            self.view.kept.configured = None;
        }
        self.run
    }
}

#[cfg(all(test, debug_assertions))]
#[path = "tests/rig.rs"]
pub(crate) mod tests;

#[cfg(test)]
mod reframing_tests {
    use super::*;
    use crate::{Game, Identity, Input, Registration, World};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    fn camera(x: f32) -> Camera {
        let mut pose = Pose::IDENTITY;
        pose.translation.x = x;
        Camera::new(pose, Lens::orthographic(10.0))
    }

    #[derive(Default)]
    struct Counter {
        counts: Arc<[AtomicU32; 2]>,
        position: f32,
    }

    impl Clone for Counter {
        fn clone(&self) -> Self {
            self.counts[1].fetch_add(1, Ordering::Relaxed);
            Self {
                counts: self.counts.clone(),
                position: self.position,
            }
        }
    }

    impl Rig for Counter {
        fn step(&mut self, _: &Read, _: &RigTick) -> Shot {
            self.counts[0].fetch_add(1, Ordering::Relaxed);
            self.position += 1.0;
            Shot::new(camera(self.position), false, true)
        }
        fn cut(&mut self) {
            self.position = 0.0;
        }
        fn clone_rig(&self) -> Box<dyn Rig> {
            Box::new(self.clone())
        }
    }

    #[derive(Clone)]
    struct InsetRig<const STALE: bool>(f32);

    impl<const STALE: bool> Rig for InsetRig<STALE> {
        fn step(&mut self, _: &Read, _: &RigTick) -> Shot {
            Shot::new(camera(self.0), false, false)
        }
        fn reframe(&self, _: &Read, _: &RigTick) -> Option<Camera> {
            Some(camera(if STALE { 0.0 } else { self.0 }))
        }
        fn cut(&mut self) {}
        fn clone_rig(&self) -> Box<dyn Rig> {
            Box::new(self.clone())
        }
    }

    struct Scene<const INSET: bool, const SEED: bool>;

    impl<const INSET: bool, const SEED: bool> Game for Scene<INSET, SEED> {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn view(read: &Read, view: &mut ViewTick) {
            if INSET {
                view.rig(|| InsetRig::<SEED>(0.0)).0 = view.safe_area().left;
            } else {
                let at = view.view.rig_tick(read.tick(), Settings::default());
                let rig = view.rig(Counter::default);
                if SEED && at.size.width > 50.0 {
                    rig.step(read, &at);
                }
            }
        }
    }

    fn size(width: f32) -> Size {
        Size {
            width,
            height: 50.0,
        }
    }

    fn resize_count<const SEED: bool>(resizes: u32) -> Result<(), &'static str> {
        let sim = Sim::new::<Scene<false, SEED>>((), 0, Identity::default()).unwrap();
        let mut v = View::new(ViewId(0), size(50.0), 1.0);
        sim.view(&mut v, &Settings::default());
        let counts = v.tick().rig(Counter::default).counts.clone();
        let start = std::time::Instant::now();
        for i in 1..=resizes {
            v.resize(size(50.0 + i as f32), 1.0);
            sim.view(&mut v, &Settings::default());
            if counts[0].load(Ordering::Relaxed) != 1 {
                return Err("same-tick resize stepped the rig");
            }
            if counts[1].load(Ordering::Relaxed) != 0 {
                return Err("view cloned a live rig");
            }
            assert_eq!(*v.camera().unwrap().0, camera(1.0));
        }
        eprintln!("{resizes} resizes: 1 step, 0 clones, {:?}", start.elapsed());
        Ok(())
    }

    #[test]
    fn same_tick_resize_does_not_step_a_custom_rig_again() {
        for resizes in [8, 64] {
            resize_count::<false>(resizes).unwrap();
            assert_eq!(
                resize_count::<true>(resizes),
                Err("same-tick resize stepped the rig")
            );
        }
    }

    #[test]
    fn scale_only_resize_reframes_on_the_same_tick() {
        struct Scaled;
        impl Game for Scaled {
            type Args = ();
            fn registration() -> Registration {
                Registration::new()
            }
            fn setup(_: &mut World, _: &()) {}
            fn tick(_: &mut World, _: &Input, _: &()) {}
            fn view(_: &Read, view: &mut ViewTick) {
                let scale = view.scale();
                view.rig(|| InsetRig::<false>(0.0)).0 = scale;
            }
        }
        let sim = Sim::new::<Scaled>((), 0, Identity::default()).unwrap();
        let mut v = View::new(ViewId(0), size(50.0), 1.0);
        sim.view(&mut v, &Settings::default());
        assert_eq!(*v.camera().unwrap().0, camera(1.0));
        v.resize(size(50.0), 2.0);
        sim.view(&mut v, &Settings::default());
        assert_eq!(*v.camera().unwrap().0, camera(2.0));
        assert_eq!(sim.tick(), Tick(0));
    }

    #[test]
    fn a_new_anchor_reframes_on_the_same_tick() {
        struct Anchored;
        impl Game for Anchored {
            type Args = ();
            fn registration() -> Registration {
                Registration::new()
            }
            fn setup(_: &mut World, _: &()) {}
            fn tick(_: &mut World, _: &Input, _: &()) {}
            fn view(_: &Read, view: &mut ViewTick) {
                let offset = view.anchor("wallet").map_or(0.0, |rect| rect.x);
                view.rig(|| InsetRig::<false>(0.0)).0 = offset;
            }
        }
        let sim = Sim::new::<Anchored>((), 0, Identity::default()).unwrap();
        let mut v = View::new(ViewId(0), size(50.0), 1.0);
        sim.view(&mut v, &Settings::default());
        assert_eq!(*v.camera().unwrap().0, camera(0.0));
        v = v.with_anchor(
            "wallet",
            Rect {
                x: 12.0,
                ..Rect::default()
            },
        );
        sim.view(&mut v, &Settings::default());
        assert_eq!(*v.camera().unwrap().0, camera(12.0));
        let mut other = View::new(v.id(), size(50.0), 1.0).with_anchor(
            "wallet",
            Rect {
                x: 24.0,
                ..Rect::default()
            },
        );
        other.put_back(&sim, v.keep()).unwrap();
        sim.view(&mut other, &Settings::default());
        assert_eq!(*other.camera().unwrap().0, camera(24.0));
        assert_eq!(sim.tick(), Tick(0));
    }

    fn inset_offset<const SEED: bool>() -> f32 {
        let sim = Sim::new::<Scene<true, SEED>>((), 0, Identity::default()).unwrap();
        let mut v = View::new(ViewId(0), size(50.0), 1.0);
        sim.view(&mut v, &Settings::default());
        assert_eq!(*v.camera().unwrap().0, camera(0.0));
        v.set_safe_area(Insets {
            left: 20.0,
            ..Insets::default()
        });
        sim.view(&mut v, &Settings::default());
        v.camera().unwrap().0.pose.translation.x
    }

    #[test]
    fn same_tick_reframe_reads_current_rig_configuration() {
        assert_eq!(inset_offset::<false>(), 20.0, "the rig offset is stale");
        assert_eq!(inset_offset::<true>(), 0.0);
    }
}

#[cfg(all(test, debug_assertions))]
mod machine_tests {
    include!("../tests/view_machine.rs");
    fn cached_shot(seed: bool) -> Result<(), &'static str> {
        let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
        let mut v = view().with_anchor("ready", Rect::default());
        v.fault = seed.then_some(super::tests::Fault::ForgetShot);
        sim.view(&mut v, &Settings::default());
        assert_eq!(*v.camera().unwrap().0, camera(9.0));
        let show_rig = |sim: &Sim, view: &mut View| {
            let mut tick = view.tick();
            tick.rig(Counter::default);
            let run = tick.finish(&sim.world(), &Settings::default(), true);
            view.apply(run, false, false);
        };
        show_rig(&sim, &mut v);
        let cached = (*v.camera().unwrap().0 == camera(1.0))
            .then_some(())
            .ok_or("removing the hand camera lost the cached shot");
        sim.step(1);
        show_rig(&sim, &mut v);
        assert_eq!(
            *v.camera().unwrap().0,
            camera(2.0),
            "the fresh shot remains available"
        );
        cached
    }

    #[test]
    fn same_geometry_hand_camera_can_reveal_the_cached_shot() {
        cached_shot(false).unwrap();
        hand_camera(|view| view.fault = Some(super::tests::Fault::ForgetShot));
        assert_eq!(
            cached_shot(true),
            Err("removing the hand camera lost the cached shot")
        );
    }

    #[test]
    fn seeded_view_machine_failures_are_refused() {
        let set = |v: &mut View| v.fault = Some(super::tests::Fault::RetryCut);
        assert!(catch_unwind(AssertUnwindSafe(|| overlay_retry(set))).is_err());
        for route in 0..2 {
            let set = |v: &mut View| v.fault = Some(super::tests::Fault::PrematureAttach);
            assert!(catch_unwind(AssertUnwindSafe(|| initialization(route, set))).is_err());
        }
    }
}

#[cfg(test)]
mod ordered_tests;
