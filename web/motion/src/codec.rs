//! Target-independent ABI codec and validation for `motion.wasm` Gesture Programs (`LLP 1215.001` D4).
//!
//! Kept outside `#[cfg(target_arch = "wasm32")]` so native `cargo test -p exact-web-js-motion`
//! exercises every wire tag, node-ID check, and status bitmask directly.

use exact_motion::gesture::{
    CommitDirection, GestureCommitKind, GestureEventKind, GestureProgramEvent, HapticKind,
    PointerPhase, TouchAction,
};
use exact_motion::Property;

/// Maximum `f64` elements accepted via `m_in_f64`.
pub const MAX_F64_IN: usize = 64;

/// Maximum exact integer representable in IEEE-754 `f64` (`2^53 - 1`).
pub const MAX_SAFE_JS_INT: f64 = 9_007_199_254_740_991.0;

/// Event stream tag for `GestureProgramEvent::Lifecycle` (10 floats).
pub const TAG_LIFECYCLE: f64 = 1.0;
/// Event stream tag for `GestureProgramEvent::Present` (6 floats).
pub const TAG_PRESENT: f64 = 2.0;
/// Event stream tag for `GestureProgramEvent::Haptic` (3 floats).
pub const TAG_HAPTIC: f64 = 3.0;
/// Event stream tag for `GestureProgramEvent::Commit` (9 floats: `[tag, node, wire_id, v0..v5]`).
pub const TAG_COMMIT: f64 = 4.0;

/// Status bitmask returned by `m_gp_pointer` / `m_gp_advance` / `m_gp_cancel_node`.
pub const STATUS_ACCEPTED: u32 = 1 << 0;
/// Status bit indicating `GP_EVENTS` is non-empty.
pub const STATUS_HAS_EVENTS: u32 = 1 << 1;
/// Status bit indicating at least one `Ended` or `Cancelled` lifecycle event occurred.
pub const STATUS_RELEASED: u32 = 1 << 2;

/// Validates and converts a JS `f64` node ID into `u64`, refusing `NaN`, infinities,
/// negative values, fractional numbers, and values beyond `Number.MAX_SAFE_INTEGER`.
#[inline]
pub fn node_from_f64(raw: f64) -> Option<u64> {
    if !raw.is_finite() || raw < 0.0 || raw > MAX_SAFE_JS_INT || raw.fract() != 0.0 {
        return None;
    }
    Some(raw as u64)
}

/// Decodes a hit-test chain from `F64_IN` into a stack buffer without heap allocation,
/// returning the decoded length or `None` if the slice exceeds `MAX_F64_IN` or has an invalid entry.
pub fn decode_hit_chain_into(buf: &[f64], out: &mut [u64; MAX_F64_IN]) -> Option<usize> {
    if buf.len() > MAX_F64_IN {
        return None;
    }
    for (slot, &raw) in out.iter_mut().zip(buf) {
        *slot = node_from_f64(raw)?;
    }
    Some(buf.len())
}

/// Decodes a hit-test chain from `F64_IN`, failing closed if any entry is invalid.
pub fn decode_hit_chain(buf: &[f64]) -> Option<Vec<u64>> {
    if buf.len() > MAX_F64_IN {
        return None;
    }
    let mut out = Vec::with_capacity(buf.len());
    for &raw in buf {
        out.push(node_from_f64(raw)?);
    }
    Some(out)
}

/// Maps wire property code `0..=4` to [`Property`].
#[inline]
pub fn property_from_u32(code: u32) -> Option<Property> {
    match code {
        4 => Some(Property::Height),
        _ => super::TARGETS.get(code as usize).copied(),
    }
}

/// Maps a gesture property to its wire code. Unsupported properties use -1.
#[inline]
pub fn property_to_f64(property: Property) -> f64 {
    if property > Property::Height {
        -1.0
    } else {
        super::property_index(property)
    }
}

/// Maps wire commit direction code `0..=2` to [`CommitDirection`].
#[inline]
pub fn commit_direction_from_u32(code: u32) -> Option<CommitDirection> {
    match code {
        0 => Some(CommitDirection::Positive),
        1 => Some(CommitDirection::Negative),
        2 => Some(CommitDirection::Either),
        _ => None,
    }
}

/// Maps wire pointer phase code `0..=4` to [`PointerPhase`].
#[inline]
pub fn pointer_phase_from_u32(code: u32) -> Option<PointerPhase> {
    match code {
        0 => Some(PointerPhase::Down),
        1 => Some(PointerPhase::Move),
        2 => Some(PointerPhase::Up),
        3 => Some(PointerPhase::Cancel),
        4 => Some(PointerPhase::LostCapture),
        _ => None,
    }
}

/// Encodes [`GestureEventKind`] to its wire float code `0.0..=3.0`.
#[inline]
pub fn event_kind_to_f64(kind: GestureEventKind) -> f64 {
    match kind {
        GestureEventKind::Began => 0.0,
        GestureEventKind::Changed => 1.0,
        GestureEventKind::Ended => 2.0,
        GestureEventKind::Cancelled => 3.0,
    }
}

/// Encodes [`HapticKind`] to its wire float code `0.0..=3.0`.
#[inline]
pub fn haptic_kind_to_f64(kind: HapticKind) -> f64 {
    match kind {
        HapticKind::Selection => 0.0,
        HapticKind::ImpactLight => 1.0,
        HapticKind::ImpactMedium => 2.0,
        HapticKind::Commit => 3.0,
    }
}

/// Encodes a 6-bit [`TouchAction`] mask into `u32`.
#[inline]
pub fn touch_action_to_u32(ta: TouchAction) -> u32 {
    u32::from(ta.bits())
}

#[inline]
fn event_wire_len(ev: &GestureProgramEvent) -> usize {
    match ev {
        GestureProgramEvent::Lifecycle { .. } => 10,
        GestureProgramEvent::Present { .. } => 6,
        GestureProgramEvent::Haptic(_) => 3,
        GestureProgramEvent::Commit(_) => 9,
    }
}

/// Writes the events and records release status as each lifecycle event is encoded.
pub fn encode_program_events_with_status(
    events: &[GestureProgramEvent],
    out: &mut Vec<f64>,
) -> u32 {
    out.clear();
    let mut bits = STATUS_ACCEPTED;
    if events.is_empty() {
        return bits;
    }
    bits |= STATUS_HAS_EVENTS;
    // Warm buffers usually fit even the longest record for each event.
    if out.capacity() < events.len() * 10 {
        out.reserve(events.iter().map(event_wire_len).sum());
    }
    for ev in events {
        match ev {
            GestureProgramEvent::Lifecycle {
                program_id,
                node,
                property,
                kind,
                committed_target,
                velocity,
                ..
            } => {
                if matches!(kind, GestureEventKind::Ended | GestureEventKind::Cancelled) {
                    bits |= STATUS_RELEASED;
                }
                let (has_target, tx, ty) = match committed_target {
                    Some(v) => (1.0, v.x, v.y),
                    None => (0.0, 0.0, 0.0),
                };
                out.extend_from_slice(&[
                    TAG_LIFECYCLE,
                    f64::from(program_id.0),
                    *node as f64,
                    property_to_f64(*property),
                    event_kind_to_f64(*kind),
                    has_target,
                    tx,
                    ty,
                    velocity[0],
                    velocity[1],
                ]);
            }
            GestureProgramEvent::Present {
                program_id,
                node,
                property,
                value,
            } => {
                out.extend_from_slice(&[
                    TAG_PRESENT,
                    f64::from(program_id.0),
                    *node as f64,
                    property_to_f64(*property),
                    value.x,
                    value.y,
                ]);
            }
            GestureProgramEvent::Haptic(cue) => {
                out.extend_from_slice(&[TAG_HAPTIC, cue.node as f64, haptic_kind_to_f64(cue.kind)]);
            }
            GestureProgramEvent::Commit(commit) => {
                let (v0, v1, v2, v3, v4, v5) = match &commit.kind {
                    GestureCommitKind::SwipeRight
                    | GestureCommitKind::SwipeLeft
                    | GestureCommitKind::DoubleTap
                    | GestureCommitKind::LongPress
                    | GestureCommitKind::ReorderDrop(_) => (0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
                    GestureCommitKind::DetentRelease { target, velocity } => {
                        (*target, *velocity, 0.0, 0.0, 0.0, 0.0)
                    }
                    GestureCommitKind::HeightRelease { height, velocity } => {
                        (*height, *velocity, 0.0, 0.0, 0.0, 0.0)
                    }
                    GestureCommitKind::PanRelease { vx, vy } => (*vx, *vy, 0.0, 0.0, 0.0, 0.0),
                    GestureCommitKind::TransformRelease {
                        x,
                        y,
                        scale,
                        vx,
                        vy,
                        vscale,
                    } => (*x, *y, *scale, *vx, *vy, *vscale),
                };
                out.extend_from_slice(&[
                    TAG_COMMIT,
                    commit.node as f64,
                    f64::from(commit.wire_id()),
                    v0,
                    v1,
                    v2,
                    v3,
                    v4,
                    v5,
                ]);
            }
        }
    }
    bits
}

/// Encodes [`GestureProgramEvent`] items into the self-framing `GP_EVENTS` `f64` stream (`LLP 1215.001` D4).
pub fn encode_program_events(events: &[GestureProgramEvent], out: &mut Vec<f64>) {
    let _ = encode_program_events_with_status(events, out);
}

/// Computes the status bitmask for an accepted gesture-program call.
pub fn status_bitmask(events: &[GestureProgramEvent]) -> u32 {
    let mut bits = STATUS_ACCEPTED;
    if !events.is_empty() {
        bits |= STATUS_HAS_EVENTS;
    }
    if events.iter().any(|e| {
        matches!(
            e,
            GestureProgramEvent::Lifecycle {
                kind: GestureEventKind::Ended | GestureEventKind::Cancelled,
                ..
            }
        )
    }) {
        bits |= STATUS_RELEASED;
    }
    bits
}
