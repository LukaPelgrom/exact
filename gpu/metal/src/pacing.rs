//! Presentation paced by `CAMetalDisplayLink` on a thread the executor owns (LLP 1187 D4.2, D7).
use super::*;

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Why a layer without the link's class presents through `nextDrawable`.
pub(super) const LINK_ABSENT: &str = "CAMetalDisplayLink requires macOS 14, iOS 17 or tvOS 17";

/// Whether this system has `CAMetalDisplayLink`, by the platform's weak import of the class.
pub(super) fn link_class_available() -> bool {
    ffi::display_link_class_available()
}

/// Consecutive updates that no frame takes before the link pauses.
pub(super) const IDLE_UPDATES: u32 = 4;

/// One display-link update, as handed to the frame that presents its drawable.
/// Times are host seconds on `CACurrentMediaTime`'s clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayUpdate {
    pub serial: u64,
    pub arrived: f64,
    pub target: f64,
    pub target_presentation: f64,
    pub drawable_id: usize,
}

pub(super) const INSTRUMENT_FRAMES: usize = 600;

/// One presented handler's record: the submission that presented the drawable,
/// and the drawable's id and presented time, or why they could not be read.
#[derive(Clone, Debug, PartialEq)]
pub struct Presented {
    pub submission: SubmissionId,
    pub shown: Result<(usize, f64), String>,
}

/// How a layer's presentation is paced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pacing {
    DisplayLink,
    /// The layer's `nextDrawable`, with the reason the link is not used.
    NextDrawable(&'static str),
    /// A stopped link that has not yet let go of the layer, which acquires no
    /// drawable meanwhile; then `NextDrawable` with this reason.
    Stopping(&'static str),
    /// A link that could not be detached: the layer acquires no drawable
    /// until the host replaces it.
    Undetached,
}

/// Validates `CAMetalDisplayLink.preferredFrameLatency` (1.0..=2.0).
pub(super) fn validate_latency(latency: f32) -> Result<f32, String> {
    if latency.is_finite() && (1.0..=2.0).contains(&latency) {
        Ok(latency)
    } else {
        Err("preferredFrameLatency must be between 1.0 and 2.0; fix: pass a finite value in 1.0..=2.0".into())
    }
}

pub(super) struct Pending {
    pub drawable: Option<ffi::SendDrawable>,
    pub update: DisplayUpdate,
}

impl Pending {
    pub(super) fn matches(&self, [w, h]: [u32; 2]) -> Result<bool, String> {
        let Some(drawable) = &self.drawable else {
            return Ok(true);
        };
        ffi::native("read the pending drawable extent", || {
            ffi::drawable_texture(&drawable.0)
                .is_some_and(|t| (t.width(), t.height()) == (w as usize, h as usize))
        })
    }
}

pub(super) use ffi::Claim;

#[derive(Default)]
pub(super) struct Slot {
    pub pending: Option<Pending>,
    /// The frame returned this update because its extent is still ahead of layout.
    pub awaiting_resize: bool,
    pub idle: u32,
    pub paused: bool,
    pub delivered: u64,
    pub fault: Option<String>,
    /// Monotonic host timestamp (ns) of the latest delivered update.
    pub last_update_ns: u64,
    /// Monotonic host timestamp (ns) of when updates were last enabled/resumed.
    pub last_resumed_ns: u64,
    /// Frame thread parked in `MetalFrameExecutor::wait`, unparked on delivery or fault.
    pub frame_thread: Option<std::thread::Thread>,
    /// Callbacks begun, including retired ones.
    begun: u64,
    /// Raised by each resize: a callback begun before it is retired.
    generation: u64,
    stopping: bool,
    /// The pacing thread's report that the link let go of the layer, or why not.
    detached: Option<Result<(), String>>,
    /// The claim of a surface dropped before its link let go, which the pacing
    /// thread releases once it has.
    orphan: Option<Claim>,
}

#[derive(Default)]
pub(super) struct Shared {
    #[cfg(debug_assertions)]
    pub(super) link_created_on: std::sync::OnceLock<std::thread::ThreadId>,
    slot: Mutex<Slot>,
    arrived: Condvar,
    #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
    pub seed: pacing_tests::PacingSeed,
    #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
    pub hold: pacing_tests::Hold,
}

impl Shared {
    #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
    pub(super) fn seeded(seed: pacing_tests::PacingSeed) -> Self {
        Self {
            seed,
            ..Default::default()
        }
    }
    pub fn slot(&self) -> MutexGuard<'_, Slot> {
        self.slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
    /// On the pacing thread, first in each callback: its generation.
    pub fn begin_update(&self) -> u64 {
        let mut slot = self.slot();
        slot.begun += 1;
        slot.generation
    }
    pub fn updated(&self) -> bool {
        self.slot().begun > 0
    }
    /// On the pacing thread: an update of the current generation replaces the
    /// one no frame took. Whatever it replaces or retires is released after
    /// the slot is unlocked. An update that arrives while the executor has
    /// paused the source is dropped, stores nothing and wakes no frame.
    /// Returns whether the link should pause.
    pub fn deliver(
        &self,
        drawable: Option<ffi::SendDrawable>,
        mut update: DisplayUpdate,
        generation: u64,
    ) -> bool {
        let now_ns = ffi::host_time_ns();
        let mut slot = self.slot();
        let fresh = Pending { drawable, update };
        let mut released: [Option<Pending>; 2] = [None, None];
        let mut pause = false;
        let mut stored = false;
        #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
        let drops_paused = self.seed != pacing_tests::PacingSeed::DeliverWhilePaused;
        #[cfg(not(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions)))]
        let drops_paused = true;
        if slot.paused && drops_paused {
            released[0] = Some(fresh);
            pause = true;
        } else if slot.stopping || slot.generation != generation {
            released[0] = Some(fresh);
        } else {
            slot.awaiting_resize = false;
            slot.delivered += 1;
            slot.last_update_ns = now_ns;
            update.serial = slot.delivered;
            slot.idle = if slot.pending.is_some() {
                slot.idle + 1
            } else {
                0
            };
            released[0] = slot.pending.replace(Pending { update, ..fresh });
            pause = slot.idle >= IDLE_UPDATES;
            if pause {
                released[1] = slot.pending.take();
                slot.paused = true;
            } else {
                stored = true;
            }
        }
        let frame_thread = stored.then(|| slot.frame_thread.clone()).flatten();
        drop(slot);
        if stored {
            self.arrived.notify_all();
        }
        if let Some(thread) = frame_thread {
            thread.unpark();
        }
        #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
        if self.seed == pacing_tests::PacingSeed::HoldMissed {
            std::mem::forget(released);
            return pause;
        }
        drop(released);
        pause
    }
    pub fn fault(&self, reason: String) {
        let frame_thread = {
            let mut slot = self.slot();
            slot.fault.get_or_insert(reason);
            slot.frame_thread.clone()
        };
        self.arrived.notify_all();
        if let Some(thread) = frame_thread {
            thread.unpark();
        }
    }
    /// Only return the update if no newer callback has replaced it, even if
    /// the link has since discarded that callback's drawable to go idle.
    pub fn put_back(&self, pending: Pending, awaiting_resize: bool) {
        let mut slot = self.slot();
        if !slot.stopping && !slot.paused && slot.delivered == pending.update.serial {
            slot.awaiting_resize = awaiting_resize;
            slot.pending = Some(pending);
        }
    }
    /// The executor disables updates: callbacks already begun are retired and
    /// the update no frame took is returned, for release off the lock.
    pub fn pause(&self) -> Option<Pending> {
        let mut slot = self.slot();
        slot.paused = true;
        slot.generation += 1;
        slot.pending.take()
    }
    /// The executor enables updates at `now_ns`: callbacks begun while paused,
    /// before the link heard of the pause, are retired, and an update held from
    /// before is stale and returned, for release off the lock.
    pub fn resume(&self, now_ns: u64) -> Option<Pending> {
        let mut slot = self.slot();
        slot.idle = 0;
        slot.paused = false;
        slot.last_resumed_ns = now_ns;
        #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
        let retires = self.seed != pacing_tests::PacingSeed::ResumeKeepsGeneration;
        #[cfg(not(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions)))]
        let retires = true;
        if retires {
            slot.generation += 1;
        }
        slot.pending.take()
    }
    /// Retire callbacks already begun. Main may have resized a hosted layer
    /// before the pending callback arrived, so inspect its texture off the lock.
    pub fn retire(&self, hosted_extent: Option<[u32; 2]>) -> Result<(), String> {
        let pending = {
            let mut slot = self.slot();
            slot.generation += 1;
            slot.pending.take()
        };
        if let (Some(pending), Some(pixels)) = (pending, hosted_extent)
            && pending.matches(pixels)?
        {
            self.put_back(pending, false);
        }
        Ok(())
    }
    /// On the pacing thread, last: releases the claim of a surface already
    /// dropped once the link let go, then records whether it did. Both happen
    /// under the lock, so whoever reads the outcome finds the layer free.
    pub fn detached(&self, result: Result<(), String>, release: impl FnOnce(Claim)) {
        let mut slot = self.slot();
        if result.is_ok()
            && let Some(claim) = slot.orphan.take()
        {
            release(claim);
        }
        slot.detached = Some(result);
        drop(slot);
        self.arrived.notify_all();
    }
    /// Waits at most `bound` for the pacing thread's report that its link let
    /// go of the layer, and returns it, or `None` at the bound.
    pub fn await_detached(&self, bound: Duration) -> Option<Result<(), String>> {
        let deadline = Instant::now() + bound;
        let mut slot = self.slot();
        loop {
            if let Some(result) = &slot.detached {
                return Some(result.clone());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            slot = self
                .arrived
                .wait_timeout(slot, left.min(Duration::from_millis(5)))
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
    }
}

pub(super) struct Pacer {
    pub shared: Arc<Shared>,
    pub link: ffi::LinkThread,
    /// Whether the link let go of the layer, once the thread is joined.
    outcome: Option<Result<(), String>>,
}

impl Pacer {
    fn start(layer: &ffi::Layer, link: ffi::LinkConfig, shared: Shared) -> Result<Self, String> {
        let shared = Arc::new(shared);
        {
            let mut slot = shared.slot();
            slot.last_resumed_ns = ffi::host_time_ns();
            slot.paused = link.paused;
        }
        let link = ffi::LinkThread::start(layer.clone(), shared.clone(), link)?;
        Ok(Self {
            shared,
            link,
            outcome: None,
        })
    }
    pub fn control(&self) -> Arc<ffi::LinkControl> {
        self.link.control()
    }
    /// Waits for the next update no frame has taken, resuming a paused link.
    fn next(&self, timeout: Duration) -> Result<Option<Pending>, String> {
        let deadline = Instant::now() + timeout;
        let mut slot = self.shared.slot();
        slot.idle = 0;
        if std::mem::take(&mut slot.paused) {
            slot.last_resumed_ns = ffi::host_time_ns();
            self.link.resume()?;
        }
        loop {
            if let Some(reason) = &slot.fault {
                return Err(reason.clone());
            }
            if !slot.awaiting_resize
                && let Some(pending) = slot.pending.take()
            {
                return Ok(Some(pending));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            slot = self
                .shared
                .arrived
                .wait_timeout(slot, left)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
    }
    /// Retires the pending drawable and asks the pacing thread to invalidate its link.
    pub fn stop(&self) {
        let mut slot = self.shared.slot();
        slot.stopping = true;
        let pending = slot.pending.take();
        drop(slot);
        drop(pending);
        self.link.stop();
    }
    /// Whether the link has let go of the layer, once known; the thread is then joined.
    pub fn detached(&mut self) -> Option<Result<(), String>> {
        if self.outcome.is_none() {
            let report = self.shared.slot().detached.clone();
            self.outcome = match report {
                Some(result) => Some(self.link.join().and(result)),
                None if self.link.finished() => Some(self.link.join().and(Err(
                    "the Metal pacing thread ended without detaching its link".into(),
                ))),
                None => None,
            };
        }
        self.outcome.clone()
    }
    /// Waits at most `bound` for [`Pacer::detached`].
    pub fn wait_detached(&mut self, bound: Duration) -> Option<Result<(), String>> {
        let deadline = Instant::now() + bound;
        loop {
            if let Some(result) = self.detached() {
                return Some(result);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            let slot = self.shared.slot();
            if slot.detached.is_none() {
                let wait = left.min(Duration::from_millis(5));
                drop(self.shared.arrived.wait_timeout(slot, wait));
            }
        }
    }
    /// Hands `claim` to the pacing thread if its link has not let go yet;
    /// otherwise returns it with the outcome.
    pub fn orphan(&self, claim: Claim) -> Option<(Claim, bool)> {
        let mut slot = self.shared.slot();
        match &slot.detached {
            Some(result) => Some((claim, result.is_ok())),
            None => {
                slot.orphan = Some(claim);
                None
            }
        }
    }
    #[cfg(debug_assertions)]
    fn probe(&self) -> PacingProbe {
        PacingProbe {
            shared: Arc::downgrade(&self.shared),
            link: self.link.probe(),
            pacing_thread: self.link.thread_id(),
        }
    }
    #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
    pub fn seed(&self) -> pacing_tests::PacingSeed {
        self.shared.seed
    }
}

/// How a surface's drawables are chosen.
pub(super) enum Paced {
    /// The layer's `nextDrawable`, with the reason.
    Off(&'static str),
    Link(Pacer),
    /// A stopped link, with the reason the layer will present through `nextDrawable`.
    Stopping(Pacer, &'static str),
    /// A link that could not be detached, and why.
    Undetached(String),
}

impl Paced {
    pub fn pacing(&self) -> Pacing {
        match self {
            Paced::Off(reason) => Pacing::NextDrawable(reason),
            Paced::Link(_) => Pacing::DisplayLink,
            Paced::Stopping(pacer, reason) => match &pacer.shared.slot().detached {
                Some(Ok(())) => Pacing::NextDrawable(reason),
                Some(Err(_)) => Pacing::Undetached,
                None => Pacing::Stopping(reason),
            },
            Paced::Undetached(_) => Pacing::Undetached,
        }
    }
    /// Whether no link holds the layer, so its `nextDrawable` may be called.
    pub fn layer_free(&self) -> bool {
        match self {
            Paced::Off(_) => true,
            Paced::Stopping(pacer, _) => matches!(pacer.shared.slot().detached, Some(Ok(()))),
            Paced::Link(_) | Paced::Undetached(_) => false,
        }
    }
    pub fn pacer(&self) -> Option<&Pacer> {
        match self {
            Paced::Link(pacer) | Paced::Stopping(pacer, _) => Some(pacer),
            _ => None,
        }
    }
}

impl MetalDevice {
    /// Paces the attached layer by `CAMetalDisplayLink` where the system has it,
    /// at `rate` frames a second or the display's own. Elsewhere falls back to
    /// `CADisplayLink` on iOS 16 / tvOS 16, or leaves `nextDrawable` with its
    /// timeout enabled and returns the reason.
    pub fn pace_metal_layer(
        &mut self,
        surface: SurfaceId,
        rate: Option<f32>,
    ) -> Result<Pacing, String> {
        self.pace_metal_layer_inner(surface, rate, None, false)
    }

    /// Paces the attached layer with an explicit `CAMetalDisplayLink.preferredFrameLatency`
    /// in `1.0..=2.0`.
    pub fn pace_metal_layer_with_latency(
        &mut self,
        surface: SurfaceId,
        rate: Option<f32>,
        latency: f32,
    ) -> Result<Pacing, String> {
        let latency = validate_latency(latency)?;
        self.pace_metal_layer_inner(surface, rate, Some(latency), false)
    }

    /// Paces the layer for an executor whose updates may be disabled: a link
    /// started `paused` delivers nothing until the executor resumes it.
    pub(super) fn pace_metal_layer_inner(
        &mut self,
        surface: SurfaceId,
        rate: Option<f32>,
        latency: Option<f32>,
        paused: bool,
    ) -> Result<Pacing, String> {
        #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
        let seed = self.pacing_seed;
        let s = self
            .layers
            .get_mut(&surface)
            .ok_or("Metal layer is not attached")?;
        s.stop_link("CAMetalDisplayLink was replaced")?;
        match &s.pacing {
            Paced::Stopping(..) => {
                return Err(
                    "the layer's display link has not let go of it; fix: retry after the link stops"
                        .into(),
                );
            }
            Paced::Undetached(reason) => {
                return Err(format!(
                    "the layer's display link could not be detached ({reason}); fix: replace the layer"
                ));
            }
            _ => {}
        }
        let available = link_class_available();
        let ca_available = ffi::ca_display_link_class_available();
        #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
        let (available, ca_available) = match seed {
            pacing_tests::PacingSeed::LinkAbsent => (false, false),
            pacing_tests::PacingSeed::MetalLinkAbsent => (false, ca_available),
            _ => (available, ca_available),
        };
        let use_ca_link = !available && ca_available;
        if !available && !use_ca_link {
            s.fall_back(LINK_ABSENT)?;
            s.source = surface::NextDrawable::NextFromLayer;
            return Ok(Pacing::NextDrawable(LINK_ABSENT));
        }
        let shared = Shared {
            #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
            seed,
            ..Default::default()
        };
        let config = ffi::LinkConfig {
            rate,
            latency,
            use_ca_link,
            paused,
        };
        match Pacer::start(&s.layer, config, shared) {
            Ok(pacer) => {
                s.pacing = Paced::Link(pacer);
                s.source = surface::NextDrawable::DisplayLink(None);
                Ok(Pacing::DisplayLink)
            }
            Err(reason) if reason.contains("replace the layer") => {
                s.pacing = Paced::Undetached(reason.clone());
                s.source = surface::NextDrawable::DisplayLink(None);
                Err(reason)
            }
            Err(reason) => {
                s.fall_back("CAMetalDisplayLink did not start")?;
                s.source = surface::NextDrawable::NextFromLayer;
                Err(reason)
            }
        }
    }
    pub fn metal_pacing(&self, surface: SurfaceId) -> Option<Pacing> {
        Some(self.layers.get(&surface)?.pacing.pacing())
    }
    /// Retargets a paced layer's link to `rate` frames a second, or the
    /// display's own, and returns whether the link accepted it.
    pub fn set_metal_frame_rate(
        &mut self,
        surface: SurfaceId,
        rate: Option<f32>,
    ) -> Result<(), String> {
        self.pacer(surface)?.link.retarget(rate)
    }
    /// Updates `CAMetalDisplayLink.preferredFrameLatency` (`1.0..=2.0`) on a paced layer.
    pub fn set_metal_frame_latency(
        &mut self,
        surface: SurfaceId,
        latency: f32,
    ) -> Result<(), String> {
        let latency = validate_latency(latency)?;
        self.pacer(surface)?.link.set_latency(latency)
    }
    pub(super) fn pacer(&self, surface: SurfaceId) -> Result<&Pacer, String> {
        match &self
            .layers
            .get(&surface)
            .ok_or("Metal layer is not attached")?
            .pacing
        {
            Paced::Link(pacer) => Ok(pacer),
            _ => Err("Metal layer is not paced; fix: call pace_metal_layer".into()),
        }
    }
    /// Waits on the GPU thread for the paced layer's next update and hands its
    /// drawable to the next frame that presents the surface. The drawable an
    /// earlier update handed and no frame presented is released first. A hosted
    /// frame that skipped an update for its size can take that same update
    /// after applying its matching resize. A link that delivers nothing within
    /// `timeout` (a layer on no display, occluded or suspended) is stopped.
    /// The next frame presents nothing, and once the link has let go the layer
    /// returns to `nextDrawable` with its timeout enabled.
    pub fn next_display_update(
        &mut self,
        surface: SurfaceId,
        timeout: Duration,
    ) -> Result<Option<DisplayUpdate>, String> {
        self.pacer(surface)?;
        let s = self.layers.get_mut(&surface).expect("paced surface");
        s.check_size()?;
        s.source = surface::NextDrawable::DisplayLink(None);
        if !s.visible() {
            return Ok(None);
        }
        let Paced::Link(pacer) = &s.pacing else {
            unreachable!("checked above")
        };
        match pacer.next(timeout) {
            Ok(Some(pending)) => {
                let update = pending.update;
                s.source = surface::NextDrawable::Paced(pending);
                Ok(Some(update))
            }
            Ok(None) => {
                s.stop_link("CAMetalDisplayLink delivered no update in time")?;
                Ok(None)
            }
            Err(reason) => {
                s.stop_link("CAMetalDisplayLink faulted")
                    .map_err(|stop| format!("{reason}; {stop}"))?;
                Err(reason)
            }
        }
    }
    /// Updates the paced link has delivered, and whether it is paused.
    pub fn display_link_updates(&self, surface: SurfaceId) -> Result<(u64, bool), String> {
        let slot = self.pacer(surface)?.shared.slot();
        Ok((slot.delivered, slot.paused))
    }
    /// Keeps the most recent 600 drawable ids and times for the pacing instrument.
    pub fn record_presentations(&mut self, surface: SurfaceId) -> Result<(), String> {
        self.layers
            .get_mut(&surface)
            .ok_or("Metal layer is not attached")?
            .presentations
            .get_or_insert_with(|| {
                Arc::new(Mutex::new(VecDeque::with_capacity(INSTRUMENT_FRAMES)))
            });
        Ok(())
    }
    pub fn presentations(&self, surface: SurfaceId) -> Vec<Presented> {
        self.layers
            .get(&surface)
            .and_then(|s| s.presentations.as_ref())
            .map(|p| {
                p.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .iter()
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }
    /// The paced layer's pacing state and link, observed without retaining them.
    #[cfg(debug_assertions)]
    pub fn pacing_probe(&self, surface: SurfaceId) -> Result<PacingProbe, String> {
        self.layers
            .get(&surface)
            .ok_or("Metal layer is not attached")?
            .pacing
            .pacer()
            .map(Pacer::probe)
            .ok_or_else(|| "Metal layer is not paced; fix: call pace_metal_layer".into())
    }
}

/// Weak references to what a pacer owns; both are gone once it has stopped.
#[cfg(debug_assertions)]
pub struct PacingProbe {
    pacing_thread: Option<std::thread::ThreadId>,
    shared: std::sync::Weak<Shared>,
    link: Option<objc2::rc::Weak<objc2_quartz_core::CAMetalDisplayLink>>,
}

#[cfg(debug_assertions)]
impl PacingProbe {
    /// Whether the pacing thread itself initialized the display link.
    pub fn created_on_pacing_thread(&self) -> bool {
        self.shared.upgrade().is_some_and(|s| {
            s.link_created_on
                .get()
                .is_some_and(|id| Some(*id) == self.pacing_thread)
        })
    }

    /// How many of the pacing state, its pending drawable and the link are alive.
    pub fn alive(&self) -> usize {
        let shared = self.shared.upgrade();
        let pending = shared.as_ref().is_some_and(|s| s.slot().pending.is_some());
        let link_alive = self.link.as_ref().is_some_and(|weak| weak.load().is_some());
        usize::from(shared.is_some()) + usize::from(pending) + usize::from(link_alive)
    }
}
