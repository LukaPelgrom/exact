//! Canonical pure-Rust gesture commit projection (`LLP 1215.003` D2, P11).
//!
//! Every host (Web, Apple, Android) consumes [`GestureCommit`] emitted by
//! [`super::GestureRuntime`] on committed `Up` release, eliminating per-host
//! direction heuristics, velocity fallbacks, and multi-event coalescing drift.

use core::fmt;

/// Native scene wire ID for `NativeEvent::SwipeRight`.
pub const COMMIT_WIRE_SWIPE_RIGHT: u32 = 9;
/// Native scene wire ID for `NativeEvent::SwipeLeft`.
pub const COMMIT_WIRE_SWIPE_LEFT: u32 = 10;
/// Native scene wire ID for `NativeEvent::DetentRelease`.
pub const COMMIT_WIRE_DETENT_RELEASE: u32 = 11;
/// Native scene wire ID for `NativeEvent::HeightRelease`.
pub const COMMIT_WIRE_HEIGHT_RELEASE: u32 = 12;
/// Native scene wire ID for `NativeEvent::TransformRelease`.
pub const COMMIT_WIRE_TRANSFORM_RELEASE: u32 = 13;
/// Native scene wire ID for `NativeEvent::DoubleTap`.
pub const COMMIT_WIRE_DOUBLE_TAP: u32 = 14;
/// Native scene wire ID for `NativeEvent::LongPress`.
pub const COMMIT_WIRE_LONG_PRESS: u32 = 15;
/// Native scene wire ID for `NativeEvent::PanRelease`.
pub const COMMIT_WIRE_PAN_RELEASE: u32 = 16;
/// Native scene wire ID for `NativeEvent::ReorderDrop`.
pub const COMMIT_WIRE_REORDER_DROP: u32 = 17;
/// Maximum UTF-8 byte length of a serialized `ReorderDrop` payload (`LLP 1215.004` D2).
pub const REORDER_DROP_MAX_PAYLOAD_BYTES: usize = 1024;

/// Boxed payload for [`GestureCommitKind::ReorderDrop`] (`8 B` inline, `LLP 1215.004`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReorderDropCommit {
    /// Raw string key of the moved row (decoded, without `"s:"` prefix).
    pub item_key: String,
    /// Insertion-before raw string key (`None` denotes logical end of target list).
    pub before_key: Option<String>,
    /// Authored `id` of the source list.
    pub from_list_id: String,
    /// Authored `id` of the destination list.
    pub to_list_id: String,
}

/// Committed gesture action kind emitted on pointer release (`LLP 1215.003` D2).
#[derive(Debug, Clone, PartialEq)]
pub enum GestureCommitKind {
    /// Positive-direction committed swipe (`swiperight`).
    SwipeRight,
    /// Negative-direction committed swipe (`swipeleft`).
    SwipeLeft,
    /// Committed translate detent release (`detentrelease(target, velocity)`).
    DetentRelease {
        /// Settled detent anchor in logical px.
        target: f64,
        /// Signed release velocity in logical px/s.
        velocity: f64,
    },
    /// Committed height drag or height detent release (`heightrelease(height, velocity)`).
    HeightRelease {
        /// Settled non-negative height in logical px.
        height: f64,
        /// Signed release velocity in logical px/s.
        velocity: f64,
    },
    /// Coalesced `photo-transform` release (`transformrelease(x, y, scale, vx, vy, vscale)`).
    TransformRelease {
        /// Target X translation in logical px.
        x: f64,
        /// Target Y translation in logical px.
        y: f64,
        /// Positive clamped target scale (`> 0.0`).
        scale: f64,
        /// Release X velocity in logical px/s.
        vx: f64,
        /// Release Y velocity in logical px/s.
        vy: f64,
        /// Release scale velocity in scale units/s.
        vscale: f64,
    },
    /// Multi-tap recognizer commit (`dblclick` from `tap(taps=2)`).
    DoubleTap,
    /// Long-press recognizer commit (`longpress` from `long-press(...)`).
    LongPress,
    /// Standalone or sequenced pan recognizer release (`panrelease(vx, vy)`).
    PanRelease {
        /// Release X velocity in logical px/s.
        vx: f64,
        /// Release Y velocity in logical px/s.
        vy: f64,
    },
    /// Drag-to-reorder drop commit (`reorderdrop(item, before, ReorderEvent)`, `LLP 1215.004`).
    ReorderDrop(Box<ReorderDropCommit>),
}

/// One committed gesture outcome bound to `node` (`LLP 1215.003` D2).
#[derive(Debug, Clone, PartialEq)]
pub struct GestureCommit {
    /// Node that owns the gesture program.
    pub node: u64,
    /// Typed commit kind and validated finite payload.
    pub kind: GestureCommitKind,
}

impl GestureCommit {
    /// Returns the `NativeEvent` wire ID (`9..=13`) matching `scene/tables/scene.json`.
    pub fn wire_id(&self) -> u32 {
        self.kind.wire_id()
    }

    /// Formats the canonical UTF-8 payload for native event intake.
    pub fn format_payload(&self) -> String {
        self.kind.format_payload()
    }

    /// Returns `true` when every numeric payload component is finite and in domain.
    pub fn is_valid(&self) -> bool {
        self.kind.is_valid()
    }
}

impl GestureCommitKind {
    /// Returns the `NativeEvent` wire ID (`9..=13`) matching `scene/tables/scene.json`.
    pub fn wire_id(&self) -> u32 {
        match self {
            Self::SwipeRight => COMMIT_WIRE_SWIPE_RIGHT,
            Self::SwipeLeft => COMMIT_WIRE_SWIPE_LEFT,
            Self::DetentRelease { .. } => COMMIT_WIRE_DETENT_RELEASE,
            Self::HeightRelease { .. } => COMMIT_WIRE_HEIGHT_RELEASE,
            Self::TransformRelease { .. } => COMMIT_WIRE_TRANSFORM_RELEASE,
            Self::DoubleTap => COMMIT_WIRE_DOUBLE_TAP,
            Self::LongPress => COMMIT_WIRE_LONG_PRESS,
            Self::PanRelease { .. } => COMMIT_WIRE_PAN_RELEASE,
            Self::ReorderDrop(_) => COMMIT_WIRE_REORDER_DROP,
        }
    }

    /// Formats the canonical UTF-8 payload consumed by `runner::Event` / `exact_scene` parsers.
    pub fn format_payload(&self) -> String {
        if let Self::ReorderDrop(drop) = self {
            return format_reorder_drop_payload(
                &drop.item_key,
                drop.before_key.as_deref(),
                &drop.from_list_id,
                &drop.to_list_id,
            );
        }
        self.payload().to_string()
    }

    /// Lends the same wire representation to hosts with a bounded output buffer.
    pub fn payload(&self) -> impl fmt::Display + '_ {
        fmt::from_fn(move |out| match self {
            Self::SwipeRight | Self::SwipeLeft | Self::DoubleTap | Self::LongPress => Ok(()),
            Self::DetentRelease { target, velocity } => write!(out, "{target},{velocity}"),
            Self::HeightRelease { height, velocity } => write!(out, "{height},{velocity}"),
            Self::PanRelease { vx, vy } => write!(out, "{vx},{vy}"),
            Self::TransformRelease {
                x,
                y,
                scale,
                vx,
                vy,
                vscale,
            } => write!(out, "{x},{y},{scale},{vx},{vy},{vscale}"),
            Self::ReorderDrop(drop) => write_reorder_drop_payload(
                out,
                &drop.item_key,
                drop.before_key.as_deref(),
                &drop.from_list_id,
                &drop.to_list_id,
            ),
        })
    }

    /// Returns `true` when all numeric values are finite and within domain (`height >= 0`, `scale > 0`).
    pub fn is_valid(&self) -> bool {
        match self {
            Self::SwipeRight | Self::SwipeLeft | Self::DoubleTap | Self::LongPress => true,
            Self::DetentRelease { target, velocity } => target.is_finite() && velocity.is_finite(),
            Self::PanRelease { vx, vy } => vx.is_finite() && vy.is_finite(),
            Self::HeightRelease { height, velocity } => {
                height.is_finite()
                    && *height >= 0.0
                    && *height <= f32::MAX as f64
                    && velocity.is_finite()
            }
            Self::TransformRelease {
                x,
                y,
                scale,
                vx,
                vy,
                vscale,
            } => {
                x.is_finite()
                    && y.is_finite()
                    && scale.is_finite()
                    && *scale > 0.0
                    && (*scale as f32).is_finite()
                    && (*scale as f32) > 0.0
                    && vx.is_finite()
                    && vy.is_finite()
                    && vscale.is_finite()
            }
            Self::ReorderDrop(drop) => {
                !drop.from_list_id.is_empty()
                    && !drop.to_list_id.is_empty()
                    && drop.before_key.as_deref() != Some(drop.item_key.as_str())
                    && reorder_drop_payload_len(
                        &drop.item_key,
                        drop.before_key.as_deref(),
                        &drop.from_list_id,
                        &drop.to_list_id,
                    ) <= REORDER_DROP_MAX_PAYLOAD_BYTES
            }
        }
    }
}

/// Formats a `ReorderDrop` wire payload as a strict RFC 8259 JSON 4-tuple
/// `[item_key, before_key_or_null, from_list_id, to_list_id]` without extra crates (`P9`).
pub fn format_reorder_drop_payload(
    item_key: &str,
    before_key: Option<&str>,
    from_list_id: &str,
    to_list_id: &str,
) -> String {
    let mut out = String::with_capacity(
        item_key.len()
            + before_key.map_or(4, str::len)
            + from_list_id.len()
            + to_list_id.len()
            + 16,
    );
    write_reorder_drop_payload(&mut out, item_key, before_key, from_list_id, to_list_id)
        .expect("writing to a String cannot fail");
    out
}

fn write_reorder_drop_payload(
    out: &mut impl fmt::Write,
    item_key: &str,
    before_key: Option<&str>,
    from_list_id: &str,
    to_list_id: &str,
) -> fmt::Result {
    out.write_char('[')?;
    write_json_string(out, item_key)?;
    out.write_char(',')?;
    match before_key {
        Some(before) => write_json_string(out, before)?,
        None => out.write_str("null")?,
    }
    out.write_char(',')?;
    write_json_string(out, from_list_id)?;
    out.write_char(',')?;
    write_json_string(out, to_list_id)?;
    out.write_char(']')
}

fn json_string_len(s: &str) -> usize {
    let mut len = 2;
    for ch in s.chars() {
        len += match ch {
            '"' | '\\' | '\u{08}' | '\u{0C}' | '\n' | '\r' | '\t' => 2,
            c if (c as u32) < 0x20 => 6,
            c => c.len_utf8(),
        };
    }
    len
}

fn reorder_drop_payload_len(
    item_key: &str,
    before_key: Option<&str>,
    from_list_id: &str,
    to_list_id: &str,
) -> usize {
    5 + json_string_len(item_key)
        + before_key.map_or(4, json_string_len)
        + json_string_len(from_list_id)
        + json_string_len(to_list_id)
}

fn write_json_string(out: &mut impl fmt::Write, s: &str) -> fmt::Result {
    out.write_char('"')?;
    let mut start = 0;
    for (i, byte) in s.bytes().enumerate() {
        if byte >= b' ' && byte != b'"' && byte != b'\\' {
            continue;
        }
        out.write_str(&s[start..i])?;
        match byte {
            b'"' => out.write_str("\\\""),
            b'\\' => out.write_str("\\\\"),
            8 => out.write_str("\\b"),
            12 => out.write_str("\\f"),
            b'\n' => out.write_str("\\n"),
            b'\r' => out.write_str("\\r"),
            b'\t' => out.write_str("\\t"),
            _ => write!(out, "\\u{byte:04x}"),
        }?;
        start = i + 1;
    }
    out.write_str(&s[start..])?;
    out.write_char('"')
}

/// Drives a standalone or compound recognizer clause (`tap(taps=2)`, `long-press`, `pan`,
/// `sequence(long-press, pan)`) against `engine` and emits typed [`GestureCommit`] events.
pub(crate) fn apply_recognizer_event(
    pid: super::ProgramId,
    node: u64,
    active: &mut Option<crate::HoldStart>,
    ev: super::GestureEvent,
    now_s: f64,
    engine: &mut crate::Engine,
    out: &mut Vec<super::GestureProgramEvent>,
) -> Result<(), super::GestureError> {
    use super::{GestureEventKind, GesturePayload, GestureProgramEvent, HapticCue, HapticKind};
    use crate::{Change, HoldEnd, Property, Value};

    let moved = |caught: Value, by: [f64; 2]| Value {
        x: caught.x + by[0],
        y: caught.y + by[1],
        ..caught
    };
    let push_life = |out: &mut Vec<GestureProgramEvent>,
                     kind,
                     committed_target: Option<Value>,
                     velocity: [f64; 2]| {
        out.push(GestureProgramEvent::Lifecycle {
            program_id: pid,
            node,
            property: Property::Translate,
            kind,
            committed_target,
            committed: committed_target.is_some(),
            velocity,
        });
    };
    let clamp_vel = |v: f64| {
        if v.is_finite() {
            v.clamp(-12_000.0, 12_000.0)
        } else {
            0.0
        }
    };
    match ev.payload {
        GesturePayload::Tap { taps, .. } if ev.kind == GestureEventKind::Ended && taps >= 2 => {
            out.push(GestureProgramEvent::Commit(GestureCommit {
                node,
                kind: GestureCommitKind::DoubleTap,
            }));
        }
        GesturePayload::LongPress { .. } if ev.kind == GestureEventKind::Began => {
            push_life(out, GestureEventKind::Began, None, [0.0, 0.0]);
            out.push(GestureProgramEvent::Haptic(HapticCue {
                node,
                kind: HapticKind::ImpactMedium,
            }));
            out.push(GestureProgramEvent::Commit(GestureCommit {
                node,
                kind: GestureCommitKind::LongPress,
            }));
        }
        GesturePayload::Pan {
            translation,
            velocity,
            ..
        } => match ev.kind {
            GestureEventKind::Began | GestureEventKind::Changed => {
                let start = if ev.kind == GestureEventKind::Began {
                    if engine.value(node, Property::Translate).is_none() {
                        let _ = engine.advance(now_s);
                        let _ = engine.observe(Change {
                            node,
                            property: Property::Translate,
                            value: Value::new(0.0, 0.0),
                            velocity: None,
                        });
                    }
                    engine
                        .begin_hold(node, Property::Translate, now_s, None)
                        .ok()
                        .flatten()
                        .inspect(|&s| *active = Some(s))
                } else {
                    *active
                };
                if let Some(start) = start {
                    let val = moved(start.value, translation);
                    let _ = engine.update_hold(start.token, now_s, val);
                    push_life(out, ev.kind, None, velocity);
                    out.push(GestureProgramEvent::Present {
                        program_id: pid,
                        node,
                        property: Property::Translate,
                        value: val,
                    });
                }
            }
            GestureEventKind::Ended => {
                let (vx, vy) = (clamp_vel(velocity[0]), clamp_vel(velocity[1]));
                if let Some(start) = active.take() {
                    let _ = engine.advance(now_s);
                    let _ = engine.observe(Change {
                        node,
                        property: Property::Translate,
                        value: Value::new(0.0, 0.0),
                        velocity: None,
                    });
                    let _ = engine.end_hold_with_fallback(
                        start.token,
                        now_s,
                        HoldEnd::Release {
                            velocity: Value::new(vx, vy),
                        },
                        Some(crate::SpringConfig::default()),
                    );
                    push_life(
                        out,
                        GestureEventKind::Ended,
                        Some(Value::new(0.0, 0.0)),
                        [vx, vy],
                    );
                }
                out.push(GestureProgramEvent::Commit(GestureCommit {
                    node,
                    kind: GestureCommitKind::PanRelease { vx, vy },
                }));
            }
            GestureEventKind::Cancelled => {
                if let Some(start) = active.take() {
                    let _ = engine.end_hold(start.token, now_s, HoldEnd::Cancel);
                }
                push_life(out, GestureEventKind::Cancelled, None, [0.0, 0.0]);
            }
        },
        _ => {}
    }
    Ok(())
}
