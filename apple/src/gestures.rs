//! Opt-in session-scoped Apple gesture bridge (`LLP 1215.002` D2, P9, P12).
//!
//! Compiled only when `exact-apple-session` enables feature `gestures`; default
//! builds (including `Hello`) never link `exact-motion` and add 0 bytes.

use core::ffi::c_void;
use exact_motion::gesture::reorder::ReorderViewport;
use exact_motion::gesture::{
    EdgeDistances, GestureCommit, GestureCommitKind, GestureEventKind, GestureId,
    GestureProgramEvent, GestureRuntime, HapticCue, HapticKind, PlatformFeel, PointerPhase,
    PointerSample, ProgramId, ReorderHandleDesc, ReorderListDesc, ReorderPhase, ReorderSlot,
    ReorderStepAction, ScrollAxes,
};
use exact_motion::{
    Change, Engine, Property, TimingFunction, Transition, TransitionProperty, Transitions, Value,
};

/// Scroll arbitration bitmask returned to UIKit's `UIGestureRecognizerDelegate`.
pub const SCROLL_ALLOW_SIMULTANEOUS: u32 = 1 << 0;
/// Bit indicating the recognizer should require the ancestor `UIScrollView`'s pan to fail.
pub const SCROLL_REQUIRE_FAILURE: u32 = 1 << 1;
/// Bit indicating the recognizer should block ancestor scroll interception.
pub const SCROLL_BLOCK_INTERCEPT: u32 = 1 << 2;

/// State code returned to `ExactGestureBridge` (`UIGestureRecognizer.state`).
pub const BRIDGE_STATE_POSSIBLE: u32 = 0;
/// Recognizer entered `Began`.
pub const BRIDGE_STATE_BEGAN: u32 = 1;
/// Recognizer emitted `Changed`.
pub const BRIDGE_STATE_CHANGED: u32 = 2;
/// Recognizer terminated cleanly (`Ended`).
pub const BRIDGE_STATE_ENDED: u32 = 3;
/// Recognizer terminated via `Cancelled`.
pub const BRIDGE_STATE_CANCELLED: u32 = 4;

/// Session-owned Apple gesture runtime and motion engine (zero global mutable state, `P12`).
pub struct AppleGestureSession {
    engine: Engine,
    runtime: GestureRuntime,
    height_nodes: Vec<u64>,
    last_events: Vec<GestureProgramEvent>,
    pending_haptics: Vec<HapticCue>,
    pending_commits: Vec<GestureCommit>,
}

impl Default for AppleGestureSession {
    fn default() -> Self {
        Self::new()
    }
}

impl AppleGestureSession {
    /// Creates an empty session-scoped gesture bridge configured with iOS feel defaults.
    pub fn new() -> Self {
        let mut runtime = GestureRuntime::new();
        runtime.set_platform_feel(PlatformFeel::ios());
        Self {
            engine: Engine::new(),
            runtime,
            height_nodes: Vec::new(),
            last_events: Vec::new(),
            pending_haptics: Vec::new(),
            pending_commits: Vec::new(),
        }
    }

    /// Seeds or updates a node's observed property value in this session's `Engine`.
    pub fn observe(&mut self, node: u64, property: Property, value: Value, time_s: f64) -> bool {
        let t = time_s.max(self.engine.now());
        if self.engine.advance(t).is_err() {
            return false;
        }
        let ok = self
            .engine
            .observe(Change {
                node,
                property,
                value,
                velocity: None,
            })
            .is_ok();
        if ok {
            let _ = self.engine.frame();
        }
        ok
    }

    /// Registers a validated Contract `gesture="..."` DSL declaration on `node`,
    /// seeding unobserved transform/opacity slots and a default critically-damped
    /// iOS spring so UIKit views animate immediately out of the box.
    pub fn register_dsl(&mut self, node: u64, dsl: &str) -> Result<Vec<ProgramId>, String> {
        let now = self.engine.now();
        for (prop, val) in [
            (Property::Translate, Value::new(0.0, 0.0)),
            (Property::Scale, Value::new(1.0, 0.0)),
            (Property::Rotate, Value::new(0.0, 0.0)),
            (Property::Opacity, Value::new(1.0, 0.0)),
        ] {
            if self.engine.value(node, prop).is_none() {
                let _ = self.observe(node, prop, val, now);
            }
        }
        let spring = Transition::new(
            TransitionProperty::All,
            0.0,
            TimingFunction::Spring(PlatformFeel::ios().spring),
        );
        let _ = self.engine.set_transitions(node, Transitions(vec![spring]));
        let ids = self
            .runtime
            .register_dsl(node, dsl)
            .map_err(|e| e.to_string())?;
        self.sync_height_nodes();
        Ok(ids)
    }

    fn sync_height_nodes(&mut self) {
        self.height_nodes = self.runtime.height_program_nodes();
    }

    /// Advances the session's `Engine` to `now_s` and samples `[tx, ty, scale, rotate_deg, opacity, height]`
    /// (`height` is `NaN` unless `node` runs a `Property::Height` program), returning `true` while active.
    pub fn sample_transform(&mut self, node: u64, now_s: f64) -> ([f64; 6], bool) {
        let t = now_s.max(self.engine.now());
        let _ = self.engine.advance(t);
        let _ = self.engine.frame();
        let tr = self
            .engine
            .value(node, Property::Translate)
            .unwrap_or(Value::new(0.0, 0.0));
        let sc = self
            .engine
            .value(node, Property::Scale)
            .unwrap_or(Value::new(1.0, 0.0));
        let rot = self
            .engine
            .value(node, Property::Rotate)
            .unwrap_or(Value::new(0.0, 0.0));
        let op = self
            .engine
            .value(node, Property::Opacity)
            .unwrap_or(Value::new(1.0, 0.0));
        let h = if self.height_nodes.contains(&node) {
            self.engine
                .value(node, Property::Height)
                .map_or(f64::NAN, |v| v.x)
        } else {
            f64::NAN
        };
        let active = self.engine.settle_time().is_some()
            || Property::ALL.iter().any(|p| self.engine.is_held(node, *p));
        ([tr.x, tr.y, sc.x, rot.x, op.x, h], active)
    }

    /// Returns `(min_detent, max_detent)` when `node` declares a vertical `scroll=handoff` detent sheet.
    pub fn handoff_bounds(&self, node: u64) -> Option<(f64, f64)> {
        self.runtime.handoff_detent_bounds(node)
    }

    /// Returns the primary [`GestureId`] backing `pid`, if registered.
    pub fn primary_gesture_id(&self, pid: ProgramId) -> Option<GestureId> {
        self.runtime.primary_gesture_id(pid)
    }

    /// Unregisters a gesture program, cancelling any active hold cleanly.
    pub fn remove(&mut self, id: ProgramId) {
        let evs = self.runtime.unregister(id, &mut self.engine);
        self.sync_height_nodes();
        self.record_events(evs);
    }

    /// Queries native `UIGestureRecognizerDelegate` scroll arbitration bitmask for `(gesture_id, scroller_axes)`.
    pub fn scroll_arbitration(&self, gesture_id: GestureId, scroller_axes: ScrollAxes) -> u32 {
        let Some(d) = self
            .runtime
            .arena()
            .scroll_arbitration(gesture_id, scroller_axes)
        else {
            return 0;
        };
        let mut bits = 0u32;
        if d.allow_simultaneous {
            bits |= SCROLL_ALLOW_SIMULTANEOUS;
        }
        if d.require_scroll_failure {
            bits |= SCROLL_REQUIRE_FAILURE;
        }
        if d.block_scroll_intercept {
            bits |= SCROLL_BLOCK_INTERCEPT;
        }
        bits
    }

    /// Steps one UIKit touch sample through `GestureRuntime` and returns the highest lifecycle state code.
    pub fn step_pointer(
        &mut self,
        sample: PointerSample,
        hit_chain: &[u64],
    ) -> Result<u32, String> {
        let evs = if sample.phase == PointerPhase::Down {
            self.runtime
                .step_down(sample, hit_chain, &mut self.engine)
                .map_err(|e| e.to_string())?
        } else {
            self.runtime
                .step(sample, &mut self.engine)
                .map_err(|e| e.to_string())?
        };
        Ok(self.record_events(evs))
    }

    /// Advances active recognizer deadlines to `now_s`.
    pub fn advance(&mut self, now_s: f64) -> Result<u32, String> {
        let evs = self
            .runtime
            .advance(now_s, &mut self.engine)
            .map_err(|e| e.to_string())?;
        Ok(self.record_events(evs))
    }

    /// Earliest active deadline in seconds (`None` when idle).
    pub fn next_deadline(&self) -> Option<f64> {
        self.runtime.next_deadline()
    }

    /// Detaches all gesture programs on `node`.
    pub fn detach_node(&mut self, node: u64) {
        let evs = self.runtime.detach_node(node, &mut self.engine);
        self.engine.remove(node);
        self.height_nodes.retain(|&n| n != node);
        if self.height_nodes.is_empty() && self.height_nodes.capacity() > 8 {
            self.height_nodes = Vec::new();
        }
        self.pending_commits.retain(|commit| commit.node != node);
        self.pending_haptics.retain(|cue| cue.node != node);
        self.record_events(evs);
    }

    /// Observes an authored style update when `property` is not currently held by a gesture,
    /// returning `true` when the target changed and a display-link animation should wake (`LLP 1215.003` D4).
    pub fn observe_when_idle(
        &mut self,
        node: u64,
        property: Property,
        value: Value,
        now_s: f64,
    ) -> bool {
        if property == Property::Height && !self.height_nodes.contains(&node) {
            return false;
        }
        if self.engine.is_held(node, property) {
            return false;
        }
        if self.engine.target(node, property) == Some(value) {
            return false;
        }
        self.observe(node, property, value, now_s)
    }

    /// Takes all queued haptic cues in order.
    pub fn take_haptics(&mut self) -> Vec<HapticCue> {
        core::mem::take(&mut self.pending_haptics)
    }

    /// Drains queued committed gesture actions once (`LLP 1215.003` D3).
    pub fn take_commits(&mut self) -> Vec<GestureCommit> {
        core::mem::take(&mut self.pending_commits)
    }

    /// Borrows the last stepped [`GestureProgramEvent`] batch.
    pub fn last_events(&self) -> &[GestureProgramEvent] {
        &self.last_events
    }

    fn record_events(&mut self, evs: Vec<GestureProgramEvent>) -> u32 {
        let mut state = BRIDGE_STATE_POSSIBLE;
        for ev in &evs {
            match ev {
                GestureProgramEvent::Lifecycle { kind, .. } => {
                    state = match kind {
                        GestureEventKind::Began => BRIDGE_STATE_BEGAN,
                        GestureEventKind::Changed => BRIDGE_STATE_CHANGED,
                        GestureEventKind::Ended => BRIDGE_STATE_ENDED,
                        GestureEventKind::Cancelled => BRIDGE_STATE_CANCELLED,
                    };
                }
                GestureProgramEvent::Haptic(cue) => {
                    self.pending_haptics.push(*cue);
                }
                GestureProgramEvent::Commit(commit) => {
                    self.pending_commits.push(commit.clone());
                }
                GestureProgramEvent::Present { .. } => {}
            }
        }
        self.last_events = evs;
        state
    }
}

/// Allocates a new session-owned [`AppleGestureSession`].
#[no_mangle]
pub extern "C" fn exact_gesture_session_create() -> *mut c_void {
    Box::into_raw(Box::new(AppleGestureSession::new())).cast()
}

/// Frees a handle returned by [`exact_gesture_session_create`].
///
/// # Safety
/// `raw` must be null or an unfreed handle returned by [`exact_gesture_session_create`].
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_session_free(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<AppleGestureSession>()));
    }
}

/// Registers a UTF-8 `gesture="..."` DSL string on `node`; returns the first `ProgramId` (`0` on error).
///
/// # Safety
/// `raw` must be a live handle and `dsl_ptr` valid for `dsl_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_register_dsl(
    raw: *mut c_void,
    node: u64,
    dsl_ptr: *const u8,
    dsl_len: usize,
) -> u32 {
    if raw.is_null() || (dsl_len > 0 && dsl_ptr.is_null()) {
        return 0;
    }
    let session = &mut *raw.cast::<AppleGestureSession>();
    let bytes = if dsl_len == 0 {
        &[][..]
    } else {
        core::slice::from_raw_parts(dsl_ptr, dsl_len)
    };
    let Ok(dsl) = core::str::from_utf8(bytes) else {
        return 0;
    };
    session
        .register_dsl(node, dsl)
        .ok()
        .and_then(|ids| {
            ids.first()
                .and_then(|p| session.primary_gesture_id(*p).map(|g| g.0))
        })
        .unwrap_or(0)
}

/// Queries the `ScrollDecision` bitmask for `(gesture_id, scroller_axes)` (`0=None,1=H,2=V,3=Both`).
///
/// # Safety
/// `raw` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_scroll_arbitration(
    raw: *mut c_void,
    gesture_id: u32,
    scroller_axes: u32,
) -> u32 {
    if raw.is_null() {
        return 0;
    }
    let session = &*raw.cast::<AppleGestureSession>();
    let axes = match scroller_axes {
        1 => ScrollAxes::Horizontal,
        2 => ScrollAxes::Vertical,
        3 => ScrollAxes::Both,
        _ => ScrollAxes::None,
    };
    session.scroll_arbitration(GestureId(gesture_id), axes)
}

fn pointer_phase(phase: u32) -> Option<PointerPhase> {
    match phase {
        0 => Some(PointerPhase::Down),
        1 => Some(PointerPhase::Move),
        2 => Some(PointerPhase::Up),
        3 => Some(PointerPhase::Cancel),
        4 => Some(PointerPhase::LostCapture),
        _ => None,
    }
}

/// Steps one pointer sample; returns `BRIDGE_STATE_*` (`0..=4`).
///
/// # Safety
/// `raw` must be a live handle; if `hit_len > 0`, `hit_ptr` must be valid for `hit_len` `u64`s.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn exact_gesture_step_pointer(
    raw: *mut c_void,
    pointer_id: u32,
    phase: u32,
    x: f64,
    y: f64,
    time_s: f64,
    edge_leading: f64,
    edge_trailing: f64,
    hit_ptr: *const u64,
    hit_len: usize,
) -> u32 {
    if raw.is_null() || (hit_len > 0 && hit_ptr.is_null()) {
        return BRIDGE_STATE_POSSIBLE;
    }
    let Some(phase) = pointer_phase(phase) else {
        return BRIDGE_STATE_POSSIBLE;
    };
    let session = &mut *raw.cast::<AppleGestureSession>();
    let hit = if hit_len == 0 {
        &[][..]
    } else {
        core::slice::from_raw_parts(hit_ptr, hit_len)
    };
    let sample = PointerSample {
        pointer_id,
        phase,
        x,
        y,
        time_s,
        edge: EdgeDistances {
            leading: edge_leading,
            trailing: edge_trailing,
        },
    };
    session
        .step_pointer(sample, hit)
        .unwrap_or(BRIDGE_STATE_POSSIBLE)
}

/// Advances deadlines to `now_s`; returns `BRIDGE_STATE_*`.
///
/// # Safety
/// `raw` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_advance(raw: *mut c_void, now_s: f64) -> u32 {
    if raw.is_null() {
        return BRIDGE_STATE_POSSIBLE;
    }
    let session = &mut *raw.cast::<AppleGestureSession>();
    session.advance(now_s).unwrap_or(BRIDGE_STATE_POSSIBLE)
}

/// Returns the next deadline in seconds, or `-1.0` when idle.
///
/// # Safety
/// `raw` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_next_deadline(raw: *mut c_void) -> f64 {
    if raw.is_null() {
        return -1.0;
    }
    let session = &*raw.cast::<AppleGestureSession>();
    session.next_deadline().unwrap_or(-1.0)
}

/// Detaches all gestures on `node`.
///
/// # Safety
/// `raw` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_detach_node(raw: *mut c_void, node: u64) {
    if !raw.is_null() {
        let session = &mut *raw.cast::<AppleGestureSession>();
        session.detach_node(node);
    }
}

/// Advances the session's motion engine to `now_s` and writes `[tx, ty, scale, rotate_deg, opacity, height]`
/// into `out6`; returns `true` while a hold or spring is still active (`CADisplayLink` needed).
///
/// # Safety
/// `raw` must be a live handle and `out6` valid for 6 `f64`s.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_sample_transform(
    raw: *mut c_void,
    node: u64,
    now_s: f64,
    out6: *mut f64,
) -> bool {
    if raw.is_null() || out6.is_null() {
        return false;
    }
    let session = &mut *raw.cast::<AppleGestureSession>();
    let (vals, active) = session.sample_transform(node, now_s);
    core::slice::from_raw_parts_mut(out6, 6).copy_from_slice(&vals);
    active
}

/// Writes `(min_detent, max_detent)` for a vertical `scroll=handoff` detent sheet on `node`.
/// Returns `false` when `node` does not declare a `scroll=handoff` detent sheet.
///
/// # Safety
/// `raw` must be a live handle and `out_min`/`out_max` valid pointers when non-null.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_handoff_bounds(
    raw: *mut c_void,
    node: u64,
    out_min: *mut f64,
    out_max: *mut f64,
) -> bool {
    if raw.is_null() || out_min.is_null() || out_max.is_null() {
        return false;
    }
    let session = &*raw.cast::<AppleGestureSession>();
    let Some((lo, hi)) = session.handoff_bounds(node) else {
        return false;
    };
    *out_min = lo;
    *out_max = hi;
    true
}

/// Writes up to `cap` kinds (`0=Selection,1=Light,2=Medium,3=Commit`) and leaves the rest queued.
///
/// # Safety
/// `raw` must be a live handle and `out_kinds` valid for `cap` `u32`s when `cap > 0`.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_take_haptics(
    raw: *mut c_void,
    out_kinds: *mut u32,
    cap: usize,
) -> usize {
    if raw.is_null() || cap == 0 || out_kinds.is_null() {
        return 0;
    }
    let haptics = &mut (*raw.cast::<AppleGestureSession>()).pending_haptics;
    let n = haptics.len().min(cap);
    for (i, cue) in haptics.drain(..n).enumerate() {
        out_kinds.add(i).write(match cue.kind {
            HapticKind::Selection => 0,
            HapticKind::ImpactLight => 1,
            HapticKind::ImpactMedium => 2,
            HapticKind::Commit => 3,
        });
    }
    if haptics.is_empty() && haptics.capacity() > 16 {
        haptics.shrink_to(0);
    }
    n
}

/// Callback signature invoked once per drained gesture commit with its UTF-8 wire payload (`LLP 1215.004` D6).
pub type ExactGestureCommitEmit = extern "C" fn(
    ctx: *mut c_void,
    node: u64,
    wire_kind: u32,
    payload_ptr: *const u8,
    payload_len: usize,
);

/// Callback signature for sibling reorder offset sampling (`row_node`, `dy`).
pub type ExactReorderOffsetEmit = extern "C" fn(ctx: *mut c_void, row_node: u64, dy: f64);

/// Callback signature for VoiceOver cross-list move targets (`list_node`, `list_id_utf8`).
pub type ExactReorderTargetEmit =
    extern "C" fn(ctx: *mut c_void, list_node: u64, id_ptr: *const u8, id_len: usize);

struct StackBuf {
    bytes: [u8; 256],
    len: usize,
}
impl core::fmt::Write for StackBuf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.len + s.len();
        if end > self.bytes.len() {
            return Err(core::fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn with_commit_payload(kind: &GestureCommitKind, emit: impl FnOnce(&[u8])) -> bool {
    use core::fmt::Write;
    let mut buf = StackBuf {
        bytes: [0; 256],
        len: 0,
    };
    let ok = match kind {
        GestureCommitKind::SwipeRight
        | GestureCommitKind::SwipeLeft
        | GestureCommitKind::DoubleTap
        | GestureCommitKind::LongPress => true,
        GestureCommitKind::DetentRelease { target, velocity } => {
            write!(buf, "{target},{velocity}").is_ok()
        }
        GestureCommitKind::HeightRelease { height, velocity } => {
            write!(buf, "{height},{velocity}").is_ok()
        }
        GestureCommitKind::PanRelease { vx, vy } => write!(buf, "{vx},{vy}").is_ok(),
        GestureCommitKind::TransformRelease {
            x,
            y,
            scale,
            vx,
            vy,
            vscale,
        } => write!(buf, "{x},{y},{scale},{vx},{vy},{vscale}").is_ok(),
        GestureCommitKind::ReorderDrop(_) => {
            let s = kind.format_payload();
            if s.len() > exact_motion::gesture::REORDER_DROP_MAX_PAYLOAD_BYTES {
                return false;
            }
            emit(s.as_bytes());
            return true;
        }
    };
    if ok {
        emit(&buf.bytes[..buf.len]);
    }
    ok
}

/// Drains all queued gesture commits via UTF-8 callback (`LLP 1215.003` D3, `LLP 1215.004` D6).
///
/// # Safety
/// `raw` must be a live handle; `ctx` is passed through untouched to `emit`.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_take_commits(
    raw: *mut c_void,
    ctx: *mut c_void,
    emit: Option<ExactGestureCommitEmit>,
) -> usize {
    if raw.is_null() {
        return 0;
    }
    let session = &mut *raw.cast::<AppleGestureSession>();
    let commits = session.take_commits();
    let Some(emit) = emit else {
        return commits.len();
    };
    let mut emitted = 0usize;
    for c in commits {
        let wire = c.wire_id();
        if with_commit_payload(&c.kind, |bytes| {
            emit(ctx, c.node, wire, bytes.as_ptr(), bytes.len())
        }) {
            emitted += 1;
        }
    }
    emitted
}

/// Callback queried once per reorderable list to fill `[vp_x, vp_y, vp_w, vp_h, scroll_y, max_scroll_y, content_extent, document_x, top_clip]`.
pub type ExactReorderListQuery =
    extern "C" fn(ctx: *mut c_void, list_node: u32, out9: *mut f64) -> bool;

fn reorder_viewport(
    query: ExactReorderListQuery,
    ctx: *mut c_void,
    node: u32,
) -> Option<ReorderViewport> {
    let mut g = [0.; 9];
    if !query(ctx, node, g.as_mut_ptr())
        || !g.iter().all(|v| v.is_finite())
        || g[2] <= 0.
        || g[3] <= 0.
        || g[5] < 0.
        || g[6] < 0.
        || g[8] < 0.
    {
        return None;
    }
    Some(ReorderViewport {
        document_x: g[7],
        top_clip: g[8],
        origin: [g[0], g[1]],
        size: [g[2], g[3]],
        offset: g[4],
        maximum: g[5],
        extent: g[6],
    })
}

/// Callback invoked once per mounted reorder handle `(handle_node, disabled)`.
pub type ExactReorderHandleEmit = extern "C" fn(ctx: *mut c_void, handle_node: u32, disabled: bool);

/// Read rows through the snapshot's visitor and query UIKit once per list for live
/// geometry. Returns whether the session still owns a touch.
///
/// # Safety
/// `raw` must be a live `AppleGestureSession` handle, `snapshot_raw` must match the snapshot
/// implementation behind `visit`, and callbacks must remain valid for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_reorder_sync_snapshot(
    raw: *mut c_void,
    snapshot_raw: *const c_void,
    visit: Option<crate::ExactReorderVisit>,
    now_s: f64,
    ctx: *mut c_void,
    query_list: Option<ExactReorderListQuery>,
    emit_handle: Option<ExactReorderHandleEmit>,
) -> bool {
    if raw.is_null() || snapshot_raw.is_null() {
        return false;
    }
    let (Some(visit), Some(query_list)) = (visit, query_list) else {
        return false;
    };
    let session = &mut *raw.cast::<AppleGestureSession>();
    struct Collected {
        rows: Vec<(crate::ExactReorderRow, core::ops::Range<usize>)>,
        text: String,
        list_count: usize,
        handle_count: usize,
    }
    let mut collected = Collected {
        rows: Vec::new(),
        text: String::new(),
        list_count: 0,
        handle_count: 0,
    };
    unsafe extern "C" fn collect(
        ctx: *mut c_void,
        row: *const crate::ExactReorderRow,
        text: *const u8,
        text_len: usize,
    ) {
        if ctx.is_null() || row.is_null() {
            return;
        }
        let out = &mut *ctx.cast::<Collected>();
        let start = out.text.len();
        if text_len != 0 && !text.is_null() {
            let Ok(valid) = core::str::from_utf8(core::slice::from_raw_parts(text, text_len))
            else {
                return;
            };
            if (*row).role != 2 {
                out.text.push_str(valid);
            }
        }
        let r = *row;
        if r.role == 0 {
            out.list_count += 1;
        } else if r.role == 2 {
            out.handle_count += 1;
        }
        out.rows.push((r, start..out.text.len()));
    }
    visit(snapshot_raw, (&raw mut collected).cast(), Some(collect));
    if collected.rows.is_empty() && !session.runtime.reorder().has_lists() {
        return false;
    }
    let mut lists: Vec<ReorderListDesc> = Vec::with_capacity(collected.list_count);
    let mut handles: Vec<ReorderHandleDesc> = Vec::with_capacity(collected.handle_count);
    for (row, range) in &collected.rows {
        if row.role == 0 && row.row_y.is_finite() {
            // Keep covered lists mounted so a later input can measure them again.
            let port = reorder_viewport(query_list, ctx, row.node).unwrap_or_default();
            let text = &collected.text[range.clone()];
            let split = (row.id_len as usize).min(text.len());
            lists.push(ReorderListDesc {
                list_node: u64::from(row.node),
                list_id: text.get(..split).unwrap_or(text).to_owned(),
                group: text
                    .get(split..)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                document_x: port.document_x,
                top_clip: port.top_clip,
                first_y: f64::from(row.row_y),
                viewport_origin: port.origin,
                viewport_size: port.size,
                scroll_y: port.offset,
                max_scroll_y: port.maximum,
                content_extent: port.extent,
                total_count: row.index as usize,
                // Only mounted rows need slots. The logical count includes offscreen rows.
                slots: Vec::new(),
            });
        } else if row.role == 2 {
            let disabled = row.flags != 0;
            handles.push(ReorderHandleDesc {
                handle_node: u64::from(row.node),
                row_node: u64::from(row.row_node),
                list_node: u64::from(row.parent_list),
                disabled,
            });
        }
    }
    let mut last_list: Option<usize> = None;
    for (row, range) in collected.rows {
        if row.role != 1
            || !row.row_y.is_finite()
            || !row.row_height.is_finite()
            || row.row_height <= 0.0
        {
            continue;
        }
        let target = u64::from(row.parent_list);
        let idx = last_list
            .filter(|&i| lists[i].list_node == target)
            .or_else(|| lists.iter().position(|l| l.list_node == target));
        if let Some(i) = idx {
            last_list = Some(i);
            lists[i].slots.push(ReorderSlot {
                row_node: u64::from(row.row_node),
                logical_index: row.index as usize,
                key: collected.text[range].to_owned(),
                y: f64::from(row.row_y),
                height: f64::from(row.row_height),
            });
        }
    }
    for list in &mut lists {
        list.slots.sort_unstable_by_key(|s| s.logical_index);
    }
    if let Some(emit) = emit_handle {
        for handle in &handles {
            emit(ctx, handle.handle_node as u32, handle.disabled);
        }
    }
    let evs = session
        .runtime
        .reorder_mut()
        .sync_lists(lists, handles, &mut session.engine, now_s);
    session.record_events(evs);
    reorder_owns_touch(session.runtime.reorder().phase())
}

fn reorder_owns_touch(phase: ReorderPhase) -> bool {
    matches!(phase, ReorderPhase::Armed | ReorderPhase::Dragging)
}

/// Steps one root/window-space pointer sample through `ReorderSession`.
/// Returns zero on a rejected down. Otherwise bit 0 = `claimed`, bit 1 = `is_active`, bit 2 = `is_dragging`.
///
/// # Safety
/// The handle and hit slice must be valid. The synchronous row query must not reenter.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn exact_gesture_reorder_step_pointer(
    raw: *mut c_void,
    pointer_id: u32,
    phase: u32,
    root_x: f64,
    root_y: f64,
    time_s: f64,
    hit_ptr: *const u64,
    hit_len: usize,
    ctx: *mut c_void,
    row: Option<ExactReorderListQuery>,
) -> u32 {
    if raw.is_null() || (hit_len > 0 && hit_ptr.is_null()) {
        return 0;
    }
    let Some(phase) = pointer_phase(phase) else {
        return 0;
    };
    let hit = if hit_len == 0 {
        &[][..]
    } else {
        core::slice::from_raw_parts(hit_ptr, hit_len)
    };
    let session = &mut *raw.cast::<AppleGestureSession>();
    let slop = PlatformFeel::ios().slop;
    let (claimed, evs) = session.runtime.reorder_mut().step_pointer_root(
        pointer_id,
        phase,
        root_x,
        root_y,
        time_s,
        hit,
        slop,
        &mut session.engine,
    );
    session.record_events(evs);
    if let (PointerPhase::Down, Some(read)) = (phase, row) {
        session
            .runtime
            .reorder_mut()
            .measure_armed_row(|id| reorder_viewport(read, ctx, id as u32));
    }
    let rphase = session.runtime.reorder().phase();
    if phase == PointerPhase::Down && rphase != ReorderPhase::Armed {
        return 0;
    }
    let mut bits = u32::from(claimed);
    if session.runtime.reorder().is_active() {
        bits |= 1 << 1;
    }
    if rphase == ReorderPhase::Dragging {
        bits |= 1 << 2;
    }
    bits
}

/// Refresh geometry without revisiting the snapshot or installing handles.
/// Input carries the grip node. A display tick uses u64::MAX outside the u32 node space.
///
/// # Safety
/// The session must be live. The synchronous query must not reenter it.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_reorder_refresh(
    raw: *mut c_void,
    now_s: f64,
    input_handle: u64,
    ctx: *mut c_void,
    query: Option<ExactReorderListQuery>,
) -> bool {
    let (Some(session), Some(query)) = (raw.cast::<AppleGestureSession>().as_mut(), query) else {
        return false;
    };
    let reorder = session.runtime.reorder_mut();
    let Some(events) = reorder.refresh_viewports(
        |id| reorder_viewport(query, ctx, id as u32),
        (input_handle != u64::MAX).then_some(input_handle),
        now_s,
        &mut session.engine,
    ) else {
        if reorder_owns_touch(reorder.phase()) {
            let events = reorder.cancel(now_s, &mut session.engine);
            session.record_events(events);
        }
        return false;
    };
    session.record_events(events);
    true
}

/// Rejects an active post-drop hold immediately (e.g., when native drop input was refused).
///
/// # Safety
/// `raw` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_reorder_reject_hold(raw: *mut c_void, now_s: f64) {
    if let Some(session) = raw.cast::<AppleGestureSession>().as_mut() {
        let reorder = session.runtime.reorder_mut();
        let events = reorder.reject_hold(now_s, &mut session.engine);
        session.record_events(events);
    }
}

/// Cancels any active reorder interaction cleanly.
///
/// # Safety
/// `raw` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_reorder_cancel(raw: *mut c_void, now_s: f64) {
    if let Some(session) = raw.cast::<AppleGestureSession>().as_mut() {
        let reorder = session.runtime.reorder_mut();
        let events = reorder.cancel(now_s, &mut session.engine);
        session.record_events(events);
    }
}

/// Queries the active edge auto-scroll velocity hint (`false` when no edge scroll is needed).
///
/// # Safety
/// `raw` must be a live handle; output pointers valid when non-null.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_reorder_autoscroll(
    raw: *mut c_void,
    out_list_node: *mut u64,
    out_axis: *mut u32,
    out_vel: *mut f64,
) -> bool {
    if raw.is_null() || out_list_node.is_null() || out_axis.is_null() || out_vel.is_null() {
        return false;
    }
    let session = &*raw.cast::<AppleGestureSession>();
    let Some(hint) = session.runtime.reorder().autoscroll_hint() else {
        return false;
    };
    *out_list_node = hint.list_node;
    *out_axis = u32::from(hint.axis);
    *out_vel = hint.velocity_dp_s;
    true
}

/// Samples the elevated lifted overlay visual state (`out_nodes[4] = [origin_row, origin_list, hidden_row_or_0, target_list]`,
/// `out_vals[9] = [ox, oy, ow, oh, dx, dy, scale, elevation, opacity]`).
///
/// # Safety
/// `raw` must be a live handle; `out_nodes` valid for 4 `u64`s and `out_vals` valid for 9 `f64`s.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_reorder_lifted(
    raw: *mut c_void,
    now_s: f64,
    out_nodes: *mut u64,
    out_vals: *mut f64,
) -> bool {
    if raw.is_null() || out_nodes.is_null() || out_vals.is_null() {
        return false;
    }
    let session = &mut *raw.cast::<AppleGestureSession>();
    let t = now_s.max(session.engine.now());
    let reorder = session.runtime.reorder_mut();
    let evs = reorder.advance(t, &mut session.engine);
    session.record_events(evs);
    let Some(vis) = session.runtime.reorder().lifted_visual(&session.engine) else {
        return false;
    };
    let nodes = core::slice::from_raw_parts_mut(out_nodes, 4);
    nodes[0] = vis.origin_row_node;
    nodes[1] = vis.origin_list_node;
    nodes[2] = vis.hidden_row_node.unwrap_or(0);
    nodes[3] = vis.target_list_node;
    let vals = core::slice::from_raw_parts_mut(out_vals, 9);
    vals[..4].copy_from_slice(&vis.origin_rect);
    vals[4] = vis.dx;
    vals[5] = vis.dy;
    vals[6] = vis.scale;
    vals[7] = vis.elevation;
    vals[8] = vis.opacity;
    true
}

/// Emits additive vertical displacement `dy` for every active reorder sibling row via `emit`;
/// returns `true` while any reorder animation or drag remains active.
///
/// # Safety
/// `raw` must be a live handle; `ctx` is passed through untouched to `emit`.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_reorder_sibling_offsets(
    raw: *mut c_void,
    now_s: f64,
    ctx: *mut c_void,
    emit: Option<ExactReorderOffsetEmit>,
) -> bool {
    if raw.is_null() {
        return false;
    }
    let session = &mut *raw.cast::<AppleGestureSession>();
    let t = now_s.max(session.engine.now());
    let _ = session.engine.advance(t);
    let _ = session.engine.frame();
    let rows = session.runtime.reorder().active_sibling_nodes();
    if let Some(emit) = emit {
        for row in &rows {
            let dy = session
                .runtime
                .reorder()
                .sibling_offset(*row, &session.engine);
            emit(ctx, *row, dy);
        }
    }
    session.runtime.reorder().is_active() || session.engine.settle_time().is_some()
}

/// Queries available atomic screen-reader actions for `handle_node`.
/// Returns bitmask (`bit 0 = can_move_up`, `bit 1 = can_move_down`) and invokes `emit_target`
/// for each eligible cross-list destination.
///
/// # Safety
/// `raw` must be a live handle; `ctx` is passed through untouched to `emit_target`.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_reorder_available_actions(
    raw: *mut c_void,
    handle_node: u64,
    ctx: *mut c_void,
    emit_target: Option<ExactReorderTargetEmit>,
) -> u32 {
    if raw.is_null() {
        return 0;
    }
    let session = &*raw.cast::<AppleGestureSession>();
    let avail = session.runtime.reorder().available_actions(handle_node);
    if let Some(emit_target) = emit_target {
        for (list_node, list_id) in avail.target_lists {
            let bytes = list_id.as_bytes();
            emit_target(ctx, list_node, bytes.as_ptr(), bytes.len());
        }
    }
    u32::from(avail.can_move_up) | (u32::from(avail.can_move_down) << 1)
}

/// Executes an atomic screen-reader reorder action (`0=MoveUp, 1=MoveDown, 2=MoveToList`).
///
/// # Safety
/// `raw` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_reorder_step_action(
    raw: *mut c_void,
    handle_node: u64,
    kind: u32,
    target_list_node: u64,
    now_s: f64,
) -> bool {
    if raw.is_null() {
        return false;
    }
    let action = match kind {
        0 => ReorderStepAction::MoveUp,
        1 => ReorderStepAction::MoveDown,
        2 => ReorderStepAction::MoveToList(target_list_node),
        _ => return false,
    };
    let session = &mut *raw.cast::<AppleGestureSession>();
    let Some(ev) =
        session
            .runtime
            .reorder_mut()
            .step_action(handle_node, action, now_s, &mut session.engine)
    else {
        return false;
    };
    session.record_events(vec![ev]);
    true
}

/// Feeds an authored style change into the gesture engine when not held (`0=Translate,1=Scale,2=Rotate,3=Opacity,4=Height`).
///
/// # Safety
/// `raw` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn exact_gesture_observe_style(
    raw: *mut c_void,
    node: u64,
    prop_code: u32,
    x: f64,
    y: f64,
    now_s: f64,
) -> bool {
    if raw.is_null() || !x.is_finite() || !y.is_finite() {
        return false;
    }
    let Some(prop) = (match prop_code {
        0 => Some(Property::Translate),
        1 => Some(Property::Scale),
        2 => Some(Property::Rotate),
        3 => Some(Property::Opacity),
        4 => Some(Property::Height),
        _ => None,
    }) else {
        return false;
    };
    let session = &mut *raw.cast::<AppleGestureSession>();
    session.observe_when_idle(node, prop, Value::new(x, y), now_s)
}

#[cfg(test)]
#[path = "gestures_tests.rs"]
mod tests;
