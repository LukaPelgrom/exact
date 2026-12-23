//! C-ABI FFI boundary connecting `WidgetRegion` (`X3WD`), `RemoteRegion` (`X3RS`),
//! validated runtime `VectorScene` chart lowering, and Tier 2b hardened webview detent sheets
//! to iOS Swift (`sdui/apple/SduiBridge.swift`) and Android JNI/Kotlin/Java
//! (`sdui/android/ExactSduiBridge.kt`) (`LLP 1210.000`, `LLP 1219.002`, `LLP 1220.000`,
//! `LLP 1222.000`, `LLP 1222.001`, `P9`, `P12`).
//!
//! Zero process-wide mutable state (`P12`): every host session owns one opaque `ExactSduiHost`.
//! Single-owner serial-queue confined (no concurrent calls on the same `ExactSduiHost*`).

use crate::remote_runtime::RemoteRegion;
use crate::runtime::{
    bump_revision, FilePoisonLedger, WidgetHost, WidgetRegion, WidgetRenderState,
};
use crate::scene_project::{push_json_str, ProjectedScene};
use crate::slot_delta::RecordedScene;
use exact_core::sub_arena::{SubArenaId, SubArenaProfile, SubArenaQuota};
use exact_pkg_webview::artifact_jail::{ArtifactSessionController, SheetDetent};
use exact_sdui_wire::{encode_length_prefixed_event, ScalarValue, WireError, MAX_STRING_BYTES};
use std::cell::OnceCell;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::slice;

pub const SDUI_OK: i32 = 0;
pub const SDUI_ERR_INVALID_ARG: i32 = -1;
pub const SDUI_ERR_PROFILE_MISMATCH: i32 = -2;
pub const SDUI_ERR_BUDGET_EXCEEDED: i32 = -3;
pub const SDUI_ERR_INVALID_DATA: i32 = -4;
pub const SDUI_ERR_BUFFER_TOO_SMALL: i32 = -5;
pub const SDUI_ERR_QUARANTINED: i32 = -6;

/// Session-owned opaque SDUI host handle (no global state, `P12`).
pub struct ExactSduiHost {
    host: WidgetHost,
    envelope_digest: u64,
    registered_components: BTreeSet<String>,
    allowed_actions: BTreeSet<String>,
    widgets: BTreeMap<u32, WidgetRegion>,
    remotes: BTreeMap<u32, RemoteRegion>,
    pending_widget_events: BTreeMap<u32, Vec<u8>>,
    artifact_ctl: ArtifactSessionController,
    last_texts: OnceCell<Vec<u8>>,
    projected_scenes: BTreeMap<u32, RecordedScene>,
    last_arena_id: Option<u32>,
}

fn texts_json<'a>(mut out: Vec<u8>, texts: impl Iterator<Item = &'a str>) -> Vec<u8> {
    out.clear();
    out.push(b'[');
    for (i, text) in texts.enumerate() {
        if i > 0 {
            out.push(b',');
        }
        push_json_str(&mut out, text);
    }
    out.push(b']');
    out
}

impl ExactSduiHost {
    fn new(session_id: u64, envelope_digest: u64, viewport_height_px: f32) -> Self {
        Self::with_host(
            WidgetHost::new(session_id),
            envelope_digest,
            viewport_height_px,
        )
    }

    fn with_host(host: WidgetHost, envelope_digest: u64, viewport_height_px: f32) -> Self {
        Self {
            host,
            envelope_digest,
            registered_components: BTreeSet::new(),
            allowed_actions: BTreeSet::new(),
            widgets: BTreeMap::new(),
            remotes: BTreeMap::new(),
            pending_widget_events: BTreeMap::new(),
            artifact_ctl: ArtifactSessionController::new(viewport_height_px, []),
            last_texts: OnceCell::from(b"[]".to_vec()),
            projected_scenes: BTreeMap::new(),
            last_arena_id: None,
        }
    }

    /// Attach a durable write-ahead widget quarantine ledger file to this session host
    /// (`LLP 1210.000` D2.3, `P12`). Preloads any prior unacknowledged crash attempts.
    pub fn set_quarantine_path(&mut self, path: impl Into<std::path::PathBuf>) {
        self.host
            .arenas
            .set_poison_ledger(Box::new(FilePoisonLedger::new(path)));
    }

    fn record_projection_owned(&mut self, arena_id: u32, texts: &[String], scene: ProjectedScene) {
        let buf = self.last_texts.take().unwrap_or_default();
        self.last_texts = OnceCell::from(texts_json(buf, texts.iter().map(String::as_str)));
        self.record_scene(arena_id, scene);
    }

    fn record_scene(&mut self, arena_id: u32, scene: ProjectedScene) {
        match self.projected_scenes.entry(arena_id) {
            Entry::Occupied(mut entry) => entry.get_mut().replace(scene),
            Entry::Vacant(entry) => {
                entry.insert(RecordedScene::new(scene));
            }
        }
        self.last_arena_id = Some(arena_id);
    }

    /// Record what a remote region committed since `prev_revision`, copying only the nodes it
    /// changed when it kept the scene.
    fn record_remote(&mut self, arena_id: u32, prev_revision: u32) {
        let remote = self.remotes.get_mut(&arena_id).unwrap();
        if remote.revision == prev_revision {
            return;
        }
        match (
            self.projected_scenes.get_mut(&arena_id),
            remote.changed_nodes.take(),
        ) {
            (Some(recorded), Some(changed)) => {
                recorded.patch(&remote.projected, changed);
                self.last_arena_id = Some(arena_id);
            }
            _ => {
                let scene = remote.projected.clone();
                self.record_scene(arena_id, scene);
            }
        }
        self.last_texts.take();
        let _ = self.host.acknowledge_committed_revision();
    }

    // The length query and the subsequent copy read the same encoded bytes.
    fn last_texts_json(&self) -> &[u8] {
        self.last_texts.get_or_init(|| {
            let id = self.last_arena_id.expect("remote projection recorded");
            texts_json(Vec::new(), self.projected_scenes[&id].scene().text_iter())
        })
    }

    fn set_widget_cell(&mut self, arena_id: u32, cell_idx: u16, value: ScalarValue) -> i32 {
        let Some(region) = self.widgets.get_mut(&arena_id) else {
            return SDUI_ERR_INVALID_ARG;
        };
        match region.set_cell_if_changed(&mut self.host, cell_idx, value) {
            Ok(Some(outcome)) => {
                let _ = self.host.acknowledge_committed_revision();
                self.record_projection_owned(arena_id, &outcome.rendered_texts, outcome.projected);
                SDUI_OK
            }
            Ok(None) => SDUI_OK,
            Err(e) => wire_err_code(e),
        }
    }

    fn ensure_remote(&mut self, arena_id: u32) -> Result<&mut RemoteRegion, i32> {
        if self.widgets.contains_key(&arena_id)
            || self
                .host
                .arenas
                .profile(SubArenaId(arena_id))
                .is_some_and(|p| p != SubArenaProfile::FirstParty)
        {
            return Err(SDUI_ERR_PROFILE_MISMATCH);
        }
        if self.remotes.contains_key(&arena_id) {
            return Ok(self.remotes.get_mut(&arena_id).unwrap());
        }
        let digest = self.envelope_digest;
        let comps = self.registered_components.clone();
        let actions = self.allowed_actions.clone();
        Ok(self
            .remotes
            .entry(arena_id)
            .or_insert_with(|| RemoteRegion::new(SubArenaId(arena_id), digest, comps, actions)))
    }
}

fn ffi_guard_i32(f: impl FnOnce() -> i32) -> i32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(SDUI_ERR_INVALID_DATA)
}

fn wire_err_code(err: WireError) -> i32 {
    match err {
        WireError::ProfileMismatch => SDUI_ERR_PROFILE_MISMATCH,
        WireError::BudgetExceeded | WireError::OpLimitExceeded => SDUI_ERR_BUDGET_EXCEEDED,
        _ => SDUI_ERR_INVALID_DATA,
    }
}

unsafe fn read_bytes<'a>(ptr: *const u8, len: usize) -> Option<&'a [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    if ptr.is_null() {
        return None;
    }
    Some(unsafe { slice::from_raw_parts(ptr, len) })
}

unsafe fn read_str<'a>(ptr: *const u8, len: usize) -> Option<&'a str> {
    let bytes = unsafe { read_bytes(ptr, len)? };
    core::str::from_utf8(bytes).ok()
}

/// Allocate a session-owned `ExactSduiHost`. Caller releases via `exact_sdui_host_destroy`.
#[unsafe(no_mangle)]
pub extern "C" fn exact_sdui_host_create(
    session_id: u64,
    envelope_digest: u64,
    viewport_height_px: f32,
) -> *mut ExactSduiHost {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let height = if viewport_height_px.is_finite() && viewport_height_px > 0.0 {
            viewport_height_px
        } else {
            800.0
        };
        Box::into_raw(Box::new(ExactSduiHost::new(
            session_id,
            envelope_digest,
            height,
        )))
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// Configure a session-owned durable quarantine ledger file path on an `ExactSduiHost`
/// (`LLP 1210.000` D2.3, `P12`). Call before mounting `X3WD` widgets so prior unacknowledged
/// crash attempts survive process restarts.
///
/// # Safety
/// `host` must be valid; `path_ptr..path_ptr+path_len` must be readable non-empty UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_set_quarantine_path(
    host: *mut ExactSduiHost,
    path_ptr: *const u8,
    path_len: usize,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(path) = (unsafe { read_str(path_ptr, path_len) }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        if path.is_empty() {
            return SDUI_ERR_INVALID_ARG;
        }
        h.set_quarantine_path(path);
        SDUI_OK
    })
}

/// Destroy an `ExactSduiHost` created by `exact_sdui_host_create`. Null is a safe no-op.
///
/// # Safety
/// `host` must be null or a live pointer returned by `exact_sdui_host_create` not yet destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_host_destroy(host: *mut ExactSduiHost) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if !host.is_null() {
            drop(unsafe { Box::from_raw(host) });
        }
    }));
}

/// Register a pre-compiled `.contract` Client `ComponentDef` island name on this host session.
///
/// # Safety
/// `host` must be a valid `ExactSduiHost` pointer; `name_ptr..name_ptr+name_len` must be readable UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_register_component(
    host: *mut ExactSduiHost,
    name_ptr: *const u8,
    name_len: usize,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(name) = (unsafe { read_str(name_ptr, name_len) }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        h.registered_components.insert(name.to_owned());
        for remote in h.remotes.values_mut() {
            remote.register_component(name);
        }
        SDUI_OK
    })
}

/// Register an allowed Server Action or outbound `WidgetEvent` action name.
///
/// # Safety
/// `host` must be a valid `ExactSduiHost` pointer; `name_ptr..name_ptr+name_len` must be readable UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_register_action(
    host: *mut ExactSduiHost,
    name_ptr: *const u8,
    name_len: usize,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(name) = (unsafe { read_str(name_ptr, name_len) }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        h.allowed_actions.insert(name.to_owned());
        h.artifact_ctl.allowed_actions.insert(name.to_owned());
        for remote in h.remotes.values_mut() {
            remote.allowed_actions.insert(name.to_owned());
        }
        SDUI_OK
    })
}

/// Mount or remount a sealed `Sandboxed` (`X3WD`) widget skeleton inside `arena_id` (`LLP 1222.000` D4).
/// - Refuses `FirstParty` arenas/frames with `SDUI_ERR_PROFILE_MISMATCH (-2)` without touching them.
/// - Reuses `mounted_slots` and migrates matching `(name, kind)` live cells when `message_id` matches.
/// - Returns `SDUI_ERR_QUARANTINED (-6)` when refused by poison-pill quarantine.
///
/// # Safety
/// `host` must be valid; byte slices must be readable for their lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_mount_x3wd_widget(
    host: *mut ExactSduiHost,
    arena_id: u32,
    message_id: u64,
    widget_hash: u64,
    frame_ptr: *const u8,
    frame_len: usize,
    fallback_ptr: *const u8,
    fallback_len: usize,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(frame) = (unsafe { read_bytes(frame_ptr, frame_len) }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(fallback) = (unsafe { read_str(fallback_ptr, fallback_len) }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        if h.remotes.contains_key(&arena_id)
            || h.host
                .arenas
                .profile(SubArenaId(arena_id))
                .is_some_and(|p| p != SubArenaProfile::Sandboxed)
        {
            return SDUI_ERR_PROFILE_MISMATCH;
        }

        if let Some(existing) = h.widgets.get_mut(&arena_id) {
            let res = existing.remount_preserving(
                &mut h.host,
                message_id,
                widget_hash,
                frame,
                fallback,
                SubArenaQuota::SANDBOXED_DEFAULT,
            );
            return match res {
                Ok(Ok(outcome)) => {
                    let _ = h.host.acknowledge_and_bless(message_id, widget_hash);
                    h.pending_widget_events.remove(&arena_id);
                    h.record_projection_owned(arena_id, &outcome.rendered_texts, outcome.projected);
                    SDUI_OK
                }
                Ok(Err(_quarantined_reason)) => SDUI_ERR_QUARANTINED,
                Err(e) => wire_err_code(e),
            };
        }

        let mut region = WidgetRegion::new(SubArenaId(arena_id), message_id, widget_hash, fallback);
        match region.mount_skeleton_frame(&mut h.host, frame, SubArenaQuota::SANDBOXED_DEFAULT) {
            Ok(outcome) => {
                if matches!(region.state, WidgetRenderState::FallbackQuarantined { .. }) {
                    h.pending_widget_events.remove(&arena_id);
                    h.record_projection_owned(arena_id, &outcome.rendered_texts, outcome.projected);
                    return SDUI_ERR_QUARANTINED;
                }
                let _ = h.host.acknowledge_and_bless(message_id, widget_hash);
                h.pending_widget_events.remove(&arena_id);
                h.record_projection_owned(arena_id, &outcome.rendered_texts, outcome.projected);
                h.widgets.insert(arena_id, region);
                SDUI_OK
            }
            Err(e) => wire_err_code(e),
        }
    })
}

/// Evict and unregister `arena_id`, releasing all slots (with revision ack) and clearing cached
/// scenes, regions, and pending events (`LLP 1222.000` D1, D4). Idempotent if absent.
///
/// # Safety
/// `host` must be a valid `ExactSduiHost` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_unmount_arena(host: *mut ExactSduiHost, arena_id: u32) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let sub_id = SubArenaId(arena_id);
        if let Some(profile) = h.host.arenas.profile(sub_id) {
            if h.host
                .arenas
                .evict_checked(&mut h.host.session, sub_id, profile)
                .is_err()
            {
                return SDUI_ERR_INVALID_DATA;
            }
            let _ = h.host.acknowledge_committed_revision();
            if h.host.arenas.unregister(sub_id).is_err() {
                return SDUI_ERR_INVALID_DATA;
            }
        }
        h.widgets.remove(&arena_id);
        h.remotes.remove(&arena_id);
        h.pending_widget_events.remove(&arena_id);
        if h.last_arena_id == Some(arena_id) {
            // The last texts remain readable after their arena is gone.
            h.last_texts_json();
            h.last_arena_id = None;
        }
        h.projected_scenes.remove(&arena_id);
        SDUI_OK
    })
}

/// Update a numeric scalar State Cell on a mounted `X3WD` widget (e.g., slider drag).
///
/// # Safety
/// `host` must be a valid `ExactSduiHost` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_widget_set_number_cell(
    host: *mut ExactSduiHost,
    arena_id: u32,
    cell_idx: u16,
    value: f64,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        h.set_widget_cell(arena_id, cell_idx, ScalarValue::Number(value))
    })
}

/// Update a boolean scalar State Cell on a mounted `X3WD` widget (e.g., native switch).
///
/// # Safety
/// `host` must be a valid `ExactSduiHost` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_widget_set_bool_cell(
    host: *mut ExactSduiHost,
    arena_id: u32,
    cell_idx: u16,
    value: bool,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        h.set_widget_cell(arena_id, cell_idx, ScalarValue::Bool(value))
    })
}

/// Update a bounded (`<= 1,024 B` UTF-8) string State Cell on a mounted `X3WD` widget (e.g., input).
///
/// # Safety
/// `host` must be a valid `ExactSduiHost` pointer; `value_ptr..value_ptr+value_len` must be readable UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_widget_set_string_cell(
    host: *mut ExactSduiHost,
    arena_id: u32,
    cell_idx: u16,
    value_ptr: *const u8,
    value_len: usize,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(value) = (unsafe { read_str(value_ptr, value_len) }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(region) = h.widgets.get_mut(&arena_id) else {
            return SDUI_ERR_INVALID_ARG;
        };
        if value.len() > MAX_STRING_BYTES {
            return SDUI_ERR_BUDGET_EXCEEDED;
        }
        if let Some(graph) = &mut region.graph {
            if matches!(graph.cell_value(cell_idx), Some(ScalarValue::Str(s)) if s == value) {
                graph.last_turn_ops = 0;
                return SDUI_OK;
            }
        }
        h.set_widget_cell(arena_id, cell_idx, ScalarValue::Str(value.to_owned()))
    })
}

/// Trigger a button press on a mounted `X3WD` widget with explicit user-activation flag.
/// Captures any emitted canonical `WidgetEvent` for single-shot retrieval via `exact_sdui_widget_take_event`.
///
/// # Safety
/// `host` must be a valid `ExactSduiHost` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_widget_press_node(
    host: *mut ExactSduiHost,
    arena_id: u32,
    node_idx: u32,
    user_gesture: bool,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(region) = h.widgets.get_mut(&arena_id) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let prev_rev = region.revision;
        match region.press_node(&mut h.host, node_idx as usize, user_gesture) {
            Ok(outcome) => {
                let changed = region.revision != prev_rev;
                if changed {
                    let _ = h.host.acknowledge_committed_revision();
                    h.record_projection_owned(arena_id, &outcome.rendered_texts, outcome.projected);
                }
                if let Some((action, payload)) = outcome.emitted_event {
                    match encode_length_prefixed_event(&action, &payload) {
                        Ok(framed) => {
                            h.pending_widget_events.insert(arena_id, framed);
                        }
                        Err(e) => return wire_err_code(e),
                    }
                }
                SDUI_OK
            }
            Err(e) => wire_err_code(e),
        }
    })
}

/// Retrieve and clear the pending length-prefixed `WidgetEvent` for `arena_id` (`LLP 1222.000` D4).
/// Format: `[u16_le action_len][action_utf8][u32_le payload_len][payload_utf8]`.
/// Returns `0` with `*out_len = 0` when none is pending; returns `SDUI_ERR_BUFFER_TOO_SMALL (-5)`
/// (writing required length to `*out_len` WITHOUT consuming the event) when `out_cap` is too small.
///
/// # Safety
/// `host` and `out_len` must be valid; `out_ptr..out_ptr+out_cap` must be writable when `out_cap > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_widget_take_event(
    host: *mut ExactSduiHost,
    arena_id: u32,
    out_ptr: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(len_ref)) = (unsafe { host.as_mut() }, unsafe { out_len.as_mut() })
        else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(bytes) = h.pending_widget_events.get(&arena_id) else {
            *len_ref = 0;
            return SDUI_OK;
        };
        *len_ref = bytes.len();
        if bytes.len() > out_cap || out_ptr.is_null() {
            return SDUI_ERR_BUFFER_TOO_SMALL;
        }
        let bytes = h.pending_widget_events.remove(&arena_id).unwrap();
        if !bytes.is_empty() {
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, bytes.len()) };
        }
        SDUI_OK
    })
}

/// Lower chart `chart_idx` from a mounted `X3WD` widget into validated binary `VectorRecord` bytes
/// for UIKit `VectorRecord.decodeRuntime` or Android HWUI `HwuiVectorScene::decode`.
///
/// # Safety
/// `host` and `out_len` must be valid; `out_ptr..out_ptr+out_cap` must be writable when `out_cap > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_widget_lower_chart(
    host: *mut ExactSduiHost,
    arena_id: u32,
    chart_idx: u32,
    viewport_w: f32,
    viewport_h: f32,
    out_ptr: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(out_len_ref)) = (unsafe { host.as_ref() }, unsafe { out_len.as_mut() })
        else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(region) = h.widgets.get(&arena_id) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let charts = match region.lower_charts(viewport_w, viewport_h) {
            Ok(c) => c,
            Err(e) => return wire_err_code(e),
        };
        let Some(chart) = charts.get(chart_idx as usize) else {
            return SDUI_ERR_INVALID_ARG;
        };
        *out_len_ref = chart.wire.len();
        if chart.wire.len() > out_cap {
            return SDUI_ERR_BUFFER_TOO_SMALL;
        }
        if !chart.wire.is_empty() {
            if out_ptr.is_null() {
                return SDUI_ERR_INVALID_ARG;
            }
            unsafe {
                std::ptr::copy_nonoverlapping(chart.wire.as_ptr(), out_ptr, chart.wire.len())
            };
        }
        SDUI_OK
    })
}

/// Deliver a `FirstParty` (`X3RS`) skeleton or slot-delta frame into `arena_id`.
/// Refuses `Sandboxed` (`X3WD`) frames with `SDUI_ERR_PROFILE_MISMATCH`.
///
/// # Safety
/// `host` must be valid; `frame_ptr..frame_ptr+frame_len` must be readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_deliver_x3rs_frame(
    host: *mut ExactSduiHost,
    arena_id: u32,
    stream_id: u64,
    frame_ptr: *const u8,
    frame_len: usize,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(frame) = (unsafe { read_bytes(frame_ptr, frame_len) }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        if let Err(code) = h.ensure_remote(arena_id) {
            return code;
        }
        let ExactSduiHost {
            host: whost,
            remotes,
            ..
        } = h;
        let remote = remotes.get_mut(&arena_id).unwrap();
        let prev_rev = remote.revision;
        let rev_counter = &mut whost.next_revision;
        let mut rev_gen = || bump_revision(rev_counter);
        let res = remote.apply_frame(
            &mut whost.session,
            &mut whost.arenas,
            stream_id,
            frame,
            &mut rev_gen,
        );
        match res {
            Ok(()) => {
                h.record_remote(arena_id, prev_rev);
                SDUI_OK
            }
            Err(e) => wire_err_code(e),
        }
    })
}

/// Decode and apply a bounded finite length-prefixed `[u32_le len][frame]` `X3RS` stream into `arena_id`.
///
/// # Safety
/// `host` must be valid; `stream_ptr..stream_ptr+stream_len` must be readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_deliver_x3rs_stream(
    host: *mut ExactSduiHost,
    arena_id: u32,
    stream_id: u64,
    stream_ptr: *const u8,
    stream_len: usize,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(stream) = (unsafe { read_bytes(stream_ptr, stream_len) }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        if let Err(code) = h.ensure_remote(arena_id) {
            return code;
        }
        let ExactSduiHost {
            host: whost,
            remotes,
            ..
        } = h;
        let remote = remotes.get_mut(&arena_id).unwrap();
        let prev_rev = remote.revision;
        match whost.feed_screen(remote, stream_id, stream) {
            Ok(_) => {
                h.record_remote(arena_id, prev_rev);
                SDUI_OK
            }
            Err(e) => wire_err_code(e),
        }
    })
}

/// Begin a new persistent binary `X3RS` push connection for `arena_id` (`LLP 1222.001` D3–D4).
/// Refuses non-monotonic `stream_id <= active_stream_gen` or already-cancelled stream IDs,
/// resets `PushStreamDecoder`, and stages `epoch` without overwriting the committed `push_epoch`
/// until a cold sync or delta commits.
///
/// # Safety
/// `host` must be a valid `ExactSduiHost` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_remote_push_begin(
    host: *mut ExactSduiHost,
    arena_id: u32,
    stream_id: u64,
    epoch: u64,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let remote = match h.ensure_remote(arena_id) {
            Ok(r) => r,
            Err(code) => return code,
        };
        match remote.begin_push_connection(stream_id, epoch) {
            Ok(()) => SDUI_OK,
            Err(e) => wire_err_code(e),
        }
    })
}

/// Feed a raw byte chunk from a persistent binary `X3RS` push stream (`LLP 1222.001` D3–D4).
/// Always writes `*out_applied` (state-advancing commits only) and `*out_keepalives` even on error.
///
/// # Safety
/// `host`, `out_applied`, and `out_keepalives` must be valid; `chunk_ptr..chunk_ptr+chunk_len` readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_remote_push_feed(
    host: *mut ExactSduiHost,
    arena_id: u32,
    stream_id: u64,
    chunk_ptr: *const u8,
    chunk_len: usize,
    out_applied: *mut u32,
    out_keepalives: *mut u32,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(app_ref), Some(ka_ref)) = (
            unsafe { host.as_mut() },
            unsafe { out_applied.as_mut() },
            unsafe { out_keepalives.as_mut() },
        ) else {
            return SDUI_ERR_INVALID_ARG;
        };
        *app_ref = 0;
        *ka_ref = 0;
        let Some(chunk) = (unsafe { read_bytes(chunk_ptr, chunk_len) }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        if let Err(code) = h.ensure_remote(arena_id) {
            return code;
        }
        let ExactSduiHost {
            host: whost,
            remotes,
            ..
        } = h;
        let remote = remotes.get_mut(&arena_id).unwrap();
        let prev_rev = remote.revision;
        let mut applied = 0usize;
        let mut keepalives = 0usize;
        let rev_counter = &mut whost.next_revision;
        let mut rev_gen = || bump_revision(rev_counter);
        let res = remote.feed_push_chunk_detailed(
            &mut whost.session,
            &mut whost.arenas,
            stream_id,
            chunk,
            &mut applied,
            &mut keepalives,
            &mut rev_gen,
        );
        *app_ref = u32::try_from(applied).unwrap_or(u32::MAX);
        *ka_ref = u32::try_from(keepalives).unwrap_or(u32::MAX);
        h.record_remote(arena_id, prev_rev);
        match res {
            Ok(()) => SDUI_OK,
            Err(e) => wire_err_code(e),
        }
    })
}

/// Read the committed resumable push cursor `(has_skeleton, epoch, skeleton_id, last_seq)` for `arena_id`.
///
/// # Safety
/// All pointer arguments must be valid and writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_remote_resume_cursor(
    host: *const ExactSduiHost,
    arena_id: u32,
    out_has_skeleton: *mut u8,
    out_epoch: *mut u64,
    out_skeleton_id: *mut u64,
    out_last_seq: *mut u64,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(hs), Some(ep), Some(sk), Some(sq)) = (
            unsafe { host.as_ref() },
            unsafe { out_has_skeleton.as_mut() },
            unsafe { out_epoch.as_mut() },
            unsafe { out_skeleton_id.as_mut() },
            unsafe { out_last_seq.as_mut() },
        ) else {
            return SDUI_ERR_INVALID_ARG;
        };
        if let Some(remote) = h.remotes.get(&arena_id) {
            let (has_skel, epoch, skel_id, seq) = remote.resume_cursor();
            *hs = u8::from(has_skel);
            *ep = epoch;
            *sk = skel_id;
            *sq = seq;
        } else {
            *hs = 0;
            *ep = 0;
            *sk = 0;
            *sq = 0;
        }
        SDUI_OK
    })
}

/// Authorize a `FirstParty` Server Action click on `node_idx` against `envelope_digest` and
/// `allowed_actions` (`LLP 1222.000` D4). Native renderers MUST invoke this before dispatching.
///
/// # Safety
/// `host`, `out_name_len`, and `out_digest` must be valid; `out_name_ptr` writable for `out_name_cap`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_remote_invoke_server_action(
    host: *mut ExactSduiHost,
    arena_id: u32,
    node_idx: u32,
    out_name_ptr: *mut u8,
    out_name_cap: usize,
    out_name_len: *mut usize,
    out_digest: *mut u64,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(len_ref), Some(dig_ref)) = (
            unsafe { host.as_mut() },
            unsafe { out_name_len.as_mut() },
            unsafe { out_digest.as_mut() },
        ) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(remote) = h.remotes.get(&arena_id) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let dispatched = match remote.invoke_server_action(node_idx as usize) {
            Ok(d) => d,
            Err(e) => return wire_err_code(e),
        };
        *dig_ref = dispatched.envelope_digest;
        let name_bytes = dispatched.action_name.as_bytes();
        *len_ref = name_bytes.len();
        if name_bytes.len() > out_name_cap {
            return SDUI_ERR_BUFFER_TOO_SMALL;
        }
        if !name_bytes.is_empty() {
            if out_name_ptr.is_null() {
                return SDUI_ERR_INVALID_ARG;
            }
            unsafe {
                std::ptr::copy_nonoverlapping(name_bytes.as_ptr(), out_name_ptr, name_bytes.len())
            };
        }
        SDUI_OK
    })
}

/// Mutate numeric local state inside a mounted Client `ComponentDef` island (survives X3RS refreshes).
///
/// # Safety
/// `host` and UTF-8 string pointers must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_remote_set_island_number(
    host: *mut ExactSduiHost,
    arena_id: u32,
    comp_ptr: *const u8,
    comp_len: usize,
    slot_ptr: *const u8,
    slot_len: usize,
    key_ptr: *const u8,
    key_len: usize,
    value: f64,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let (Some(comp), Some(slot), Some(key)) = (
            unsafe { read_str(comp_ptr, comp_len) },
            unsafe { read_str(slot_ptr, slot_len) },
            unsafe { read_str(key_ptr, key_len) },
        ) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(remote) = h.remotes.get_mut(&arena_id) else {
            return SDUI_ERR_INVALID_ARG;
        };
        match remote.set_island_local_state(comp, slot, key, ScalarValue::Number(value)) {
            Ok(()) => SDUI_OK,
            Err(e) => wire_err_code(e),
        }
    })
}

/// Read numeric local state from a mounted Client `ComponentDef` island.
///
/// # Safety
/// `host`, string pointers, and `out_value` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_remote_get_island_number(
    host: *const ExactSduiHost,
    arena_id: u32,
    comp_ptr: *const u8,
    comp_len: usize,
    slot_ptr: *const u8,
    slot_len: usize,
    key_ptr: *const u8,
    key_len: usize,
    out_value: *mut f64,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(out)) = (unsafe { host.as_ref() }, unsafe { out_value.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let (Some(comp), Some(slot), Some(key)) = (
            unsafe { read_str(comp_ptr, comp_len) },
            unsafe { read_str(slot_ptr, slot_len) },
            unsafe { read_str(key_ptr, key_len) },
        ) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(remote) = h.remotes.get(&arena_id) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(inst) = remote.islands.get(&(comp.to_owned(), slot.to_owned())) else {
            return SDUI_ERR_INVALID_DATA;
        };
        match inst.local_state.get(key) {
            Some(ScalarValue::Number(v)) => {
                *out = *v;
                SDUI_OK
            }
            _ => SDUI_ERR_INVALID_DATA,
        }
    })
}

/// Open the single ephemeral Tier 2b hardened webview detent sheet (`0` live WebViews in chat rows).
///
/// # Safety
/// `host` and `id_ptr..id_ptr+id_len` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_open_artifact_sheet(
    host: *mut ExactSduiHost,
    id_ptr: *const u8,
    id_len: usize,
    large_detent: bool,
) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(id) = (unsafe { read_str(id_ptr, id_len) }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let detent = if large_detent {
            SheetDetent::Large
        } else {
            SheetDetent::Medium
        };
        h.artifact_ctl.open_detent_sheet(id, detent);
        SDUI_OK
    })
}

/// Dismiss the active Tier 2b artifact sheet, releasing the ephemeral WebView process.
///
/// # Safety
/// `host` must be a valid `ExactSduiHost` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_dismiss_artifact_sheet(host: *mut ExactSduiHost) -> i32 {
    ffi_guard_i32(|| {
        let Some(h) = (unsafe { host.as_mut() }) else {
            return SDUI_ERR_INVALID_ARG;
        };
        h.artifact_ctl.dismiss_sheet();
        SDUI_OK
    })
}

/// Copy the latest UTF-8 JSON array of projected visible texts into caller-owned buffer.
///
/// # Safety
/// `host` and `out_len` must be valid; `out_ptr..out_ptr+out_cap` must be writable when `out_cap > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_copy_last_texts_json(
    host: *const ExactSduiHost,
    out_ptr: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(len_ref)) = (unsafe { host.as_ref() }, unsafe { out_len.as_mut() })
        else {
            return SDUI_ERR_INVALID_ARG;
        };
        let json = h.last_texts_json();
        *len_ref = json.len();
        if json.len() > out_cap {
            return SDUI_ERR_BUFFER_TOO_SMALL;
        }
        if !json.is_empty() {
            if out_ptr.is_null() {
                return SDUI_ERR_INVALID_ARG;
            }
            unsafe {
                std::ptr::copy_nonoverlapping(json.as_ptr(), out_ptr, json.len());
            }
        }
        SDUI_OK
    })
}

/// Copy the latest UTF-8 JSON `ProjectedScene` tree into caller-owned buffer.
///
/// # Safety
/// `host` and `out_len` must be valid; `out_ptr..out_ptr+out_cap` must be writable when `out_cap > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_copy_projected_scene_json(
    host: *const ExactSduiHost,
    out_ptr: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(len_ref)) = (unsafe { host.as_ref() }, unsafe { out_len.as_mut() })
        else {
            return SDUI_ERR_INVALID_ARG;
        };
        let bytes = h
            .last_arena_id
            .and_then(|id| {
                h.projected_scenes
                    .get(&id)
                    .map(|recorded| recorded.scene().to_json_bytes())
            })
            .unwrap_or_else(|| b"{}".to_vec());
        *len_ref = bytes.len();
        if bytes.len() > out_cap {
            return SDUI_ERR_BUFFER_TOO_SMALL;
        }
        if !bytes.is_empty() {
            if out_ptr.is_null() {
                return SDUI_ERR_INVALID_ARG;
            }
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, bytes.len());
            }
        }
        SDUI_OK
    })
}

/// Copy the UTF-8 JSON `ProjectedScene` tree for a specific `arena_id` (`LLP 1219.002` D1).
///
/// # Safety
/// `host` and `out_len` must be valid; `out_ptr..out_ptr+out_cap` must be writable when `out_cap > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_copy_arena_projected_scene_json(
    host: *const ExactSduiHost,
    arena_id: u32,
    out_ptr: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(len_ref)) = (unsafe { host.as_ref() }, unsafe { out_len.as_mut() })
        else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(recorded) = h.projected_scenes.get(&arena_id) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let bytes = recorded.scene().to_json_bytes();
        *len_ref = bytes.len();
        if bytes.len() > out_cap {
            return SDUI_ERR_BUFFER_TOO_SMALL;
        }
        if !bytes.is_empty() {
            if out_ptr.is_null() {
                return SDUI_ERR_INVALID_ARG;
            }
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, bytes.len());
            }
        }
        SDUI_OK
    })
}

/// Copy compact binary `PRJ1` projection bytes for `arena_id` (`LLP 1220.000` D1, `LLP 1222.000` D3).
/// Fails closed with `SDUI_ERR_BUDGET_EXCEEDED (-3)` if scene exceeds profile node ceiling.
///
/// # Safety
/// `host` and `out_len` must be valid; `out_ptr..out_ptr+out_cap` must be writable when `out_cap > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_copy_arena_projected_scene_bin(
    host: *const ExactSduiHost,
    arena_id: u32,
    since_revision: u32,
    out_ptr: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(len_ref)) = (unsafe { host.as_ref() }, unsafe { out_len.as_mut() })
        else {
            return SDUI_ERR_INVALID_ARG;
        };
        let Some(recorded) = h.projected_scenes.get(&arena_id) else {
            return SDUI_ERR_INVALID_ARG;
        };
        let bytes = match recorded.to_prj1_bytes(since_revision) {
            Ok(b) => b,
            Err(e) => {
                *len_ref = 0;
                return wire_err_code(e);
            }
        };
        *len_ref = bytes.len();
        if bytes.len() > out_cap {
            return SDUI_ERR_BUFFER_TOO_SMALL;
        }
        if !bytes.is_empty() {
            if out_ptr.is_null() {
                return SDUI_ERR_INVALID_ARG;
            }
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, bytes.len());
            }
        }
        SDUI_OK
    })
}

/// Lower a `<math>` or `<diagram>` leaf node inside `arena_id` (widget or remote) into a
/// validated binary `SDV1` vector + positioned native text overlay scene (`LLP 1210.000` D6.1).
///
/// # Safety
/// `host` and `out_len` must be valid; `out_ptr..out_ptr+out_cap` must be writable when `out_cap > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exact_sdui_copy_arena_leaf_scene(
    host: *const ExactSduiHost,
    arena_id: u32,
    node_idx: u32,
    font_size_pt: f32,
    out_ptr: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_guard_i32(|| {
        let (Some(h), Some(len_ref)) = (unsafe { host.as_ref() }, unsafe { out_len.as_mut() })
        else {
            return SDUI_ERR_INVALID_ARG;
        };
        let node = h
            .widgets
            .get(&arena_id)
            .and_then(|w| w.nodes.get(node_idx as usize))
            .or_else(|| {
                h.remotes
                    .get(&arena_id)
                    .and_then(|r| r.nodes.get(node_idx as usize))
            });
        let Some(node) = node else {
            return SDUI_ERR_INVALID_ARG;
        };
        let bytes = match crate::leaf_scene::lower_node_leaf_scene(node, font_size_pt) {
            Ok(b) => b,
            Err(e) => {
                *len_ref = 0;
                return wire_err_code(e);
            }
        };
        *len_ref = bytes.len();
        if bytes.len() > out_cap {
            return SDUI_ERR_BUFFER_TOO_SMALL;
        }
        if !bytes.is_empty() {
            if out_ptr.is_null() {
                return SDUI_ERR_INVALID_ARG;
            }
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, bytes.len());
            }
        }
        SDUI_OK
    })
}
