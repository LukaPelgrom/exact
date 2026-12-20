//! Real `CoreSession` / `SubArena` node projection for `X3WD` (`Sandboxed`) and `X3RS`
//! (`FirstParty`) trees (`LLP 1210.000` D1–D6).
//!
//! Instead of reducing widgets or remote screens to bare string arrays, every visible
//! `WireNode` owns one real `CoreSession` `SlotId` carrying its `SemanticTag`, `Id`,
//! `Label`, `Value`, `Placeholder`, accessibility `Role`, and display `Text`, alongside
//! structured `ProjectedNode` metadata for native UIKit/HWUI/Web host binding.

use exact_core::scene_delta::StringProperty;
use exact_core::sub_arena::{SubArenaId, SubArenaProfile, SubArenaQuota, SubArenaTable};
use exact_core::{CoreSession, SlotId};
use exact_sdui_wire::{
    FormulaExpr, NodeAction, NodeAttr, NodeKind, NumFmt, ScalarValue, StylePresetTable,
    WidgetCellGraph, WireError, WireNode,
};
use std::collections::{BTreeMap, BTreeSet};

/// Accessibility role ordinals written into `CoreSession` (`Turn::set_role`).
pub const ROLE_REGION: u32 = 1;
pub const ROLE_TEXT: u32 = 2;
pub const ROLE_BUTTON: u32 = 3;
pub const ROLE_SLIDER: u32 = 4;
pub const ROLE_SWITCH: u32 = 5;
pub const ROLE_TEXTBOX: u32 = 6;
pub const ROLE_COMBOBOX: u32 = 7;
pub const ROLE_TABLIST: u32 = 8;
pub const ROLE_TABLE: u32 = 9;
pub const ROLE_IMG: u32 = 10;

pub fn semantic_tag(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Column => "column",
        NodeKind::Row => "row",
        NodeKind::Card => "card",
        NodeKind::Grid => "grid",
        NodeKind::Text => "text",
        NodeKind::Kpi => "kpi",
        NodeKind::Button => "button",
        NodeKind::Slider => "slider",
        NodeKind::Switch => "switch",
        NodeKind::Input => "input",
        NodeKind::Select => "select",
        NodeKind::Tabs => "tabs",
        NodeKind::TableView => "table",
        NodeKind::Each => "each",
        NodeKind::Chart => "chart",
        NodeKind::Math => "math",
        NodeKind::Diagram => "diagram",
        NodeKind::PreviewCard => "preview-card",
        NodeKind::ComponentIsland => "component-island",
        NodeKind::DeferredSlot => "deferred-slot",
    }
}

pub fn role_for_kind(kind: NodeKind) -> Option<u32> {
    match kind {
        NodeKind::Column
        | NodeKind::Row
        | NodeKind::Card
        | NodeKind::Grid
        | NodeKind::PreviewCard => Some(ROLE_REGION),
        NodeKind::Text | NodeKind::Kpi => Some(ROLE_TEXT),
        NodeKind::Button => Some(ROLE_BUTTON),
        NodeKind::Slider => Some(ROLE_SLIDER),
        NodeKind::Switch => Some(ROLE_SWITCH),
        NodeKind::Input => Some(ROLE_TEXTBOX),
        NodeKind::Select => Some(ROLE_COMBOBOX),
        NodeKind::Tabs => Some(ROLE_TABLIST),
        NodeKind::TableView => Some(ROLE_TABLE),
        NodeKind::Chart | NodeKind::Math | NodeKind::Diagram => Some(ROLE_IMG),
        NodeKind::Each | NodeKind::ComponentIsland | NodeKind::DeferredSlot => Some(ROLE_REGION),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectedAction {
    None,
    Local {
        assignment_count: usize,
        emit_action: Option<String>,
    },
    ServerAction {
        action_name: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectedChartSpec {
    pub mark: u8,
    pub series_idx: u16,
    pub fmt: NumFmt,
    /// Host-only FNV-1a hash over canonical series point bits (`LLP 1222.000` D3).
    /// Omitted from JSON and `PRJ1` binary (decoded as `0`); ensures `cur != old`
    /// emits changed chart nodes in `PRJ1` Delta frames with zero wire overhead.
    pub series_hash: u64,
}

/// One live projected UI node anchored to a real `CoreSession` `SlotId`.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedNode {
    pub node_idx: u16,
    pub parent_idx: Option<u16>,
    pub slot_id: SlotId,
    pub kind: NodeKind,
    pub semantic_tag: &'static str,
    pub style: u32,
    pub text: String,
    pub label: Option<String>,
    pub value: Option<String>,
    pub number_value: Option<f64>,
    pub bool_value: Option<bool>,
    pub placeholder: Option<String>,
    pub aria_label: Option<String>,
    pub bound_cell: Option<u16>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub action: ProjectedAction,
    pub island: Option<(String, String)>,
    pub chart: Option<ProjectedChartSpec>,
    pub chart_index: Option<u32>,
}

/// Structured live UI tree committed into a single `SubArenaId`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectedScene {
    pub arena_id: SubArenaId,
    pub profile: &'static str,
    pub skeleton_id: u64,
    pub revision: u32,
    pub nodes: Vec<ProjectedNode>,
}

impl ProjectedNode {
    pub(crate) fn append_visible_texts(&self, out: &mut Vec<String>) {
        if !self.text.is_empty() {
            out.push(self.text.clone());
        }
        if let Some(l) = &self.label {
            if !l.is_empty() && l != &self.text {
                out.push(l.clone());
            }
        }
        if let Some(v) = &self.value {
            if !v.is_empty() && v != &self.text && self.label.as_deref() != Some(v.as_str()) {
                out.push(v.clone());
            }
        }
    }
}

impl ProjectedScene {
    /// Collect all non-empty visible display strings in tree order.
    pub fn visible_texts(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(self.nodes.len());
        for n in &self.nodes {
            n.append_visible_texts(&mut out);
        }
        out
    }

    /// Serialize the full typed projected node tree to UTF-8 JSON for C-ABI / Swift / Kotlin / Web.
    pub fn to_json_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(96 + self.nodes.len() * 224);
        out.extend_from_slice(b"{\"arenaId\":");
        push_u64_dec(&mut out, u64::from(self.arena_id.0));
        out.extend_from_slice(b",\"nodes\":[");
        for (idx, n) in self.nodes.iter().enumerate() {
            if idx > 0 {
                out.push(b',');
            }
            write_projected_node_json(n, &mut out);
        }
        out.extend_from_slice(b"],\"profile\":");
        push_json_str(&mut out, self.profile);
        out.extend_from_slice(b",\"revision\":");
        push_u64_dec(&mut out, u64::from(self.revision));
        out.extend_from_slice(b",\"skeletonId\":\"");
        push_u64_dec(&mut out, self.skeleton_id);
        out.extend_from_slice(b"\"}");
        out
    }

    /// Encode this `ProjectedScene` into compact little-endian `PRJ1` binary format
    /// (`LLP 1220.000` D1, `LLP 1222.000` D3), automatically emitting a `Delta` (`frame_kind = 2`)
    /// with only changed nodes when `since_revision` matches `prev` (or `self.revision`) and
    /// topology is unchanged. Refuses scenes exceeding the profile node ceiling (`512` Sandboxed,
    /// `4,096` FirstParty) with `WireError::BudgetExceeded` instead of truncating.
    pub fn to_prj1_bytes(
        &self,
        prev: Option<&ProjectedScene>,
        since_revision: u32,
    ) -> Result<Vec<u8>, WireError> {
        let max_nodes = prj1_max_nodes_for_profile(self.profile);
        if self.nodes.len() > max_nodes {
            return Err(WireError::BudgetExceeded);
        }
        let same_rev = since_revision != 0 && since_revision == self.revision;
        let can_delta = same_rev
            || prev.is_some_and(|p| {
                since_revision != 0
                    && p.revision == since_revision
                    && p.arena_id == self.arena_id
                    && p.profile == self.profile
                    && p.skeleton_id == self.skeleton_id
                    && p.nodes.len() == self.nodes.len()
                    && p.nodes.iter().zip(self.nodes.iter()).all(|(a, b)| {
                        a.node_idx == b.node_idx && a.parent_idx == b.parent_idx && a.kind == b.kind
                    })
            });

        let frame_kind = if can_delta {
            PRJ1_KIND_DELTA
        } else {
            PRJ1_KIND_FULL
        };
        let profile_byte = match self.profile {
            "first_party" => PRJ1_PROFILE_FIRST_PARTY,
            _ => PRJ1_PROFILE_SANDBOXED,
        };
        let mut out = if same_rev {
            Vec::with_capacity(25)
        } else if can_delta {
            Vec::with_capacity(25 + 256)
        } else {
            Vec::with_capacity(25 + self.nodes.len() * 64)
        };
        out.extend_from_slice(&PRJ1_MAGIC);
        out.push(PRJ1_VERSION);
        out.push(frame_kind);
        out.push(profile_byte);
        out.extend_from_slice(&self.arena_id.0.to_le_bytes());
        out.extend_from_slice(&self.skeleton_id.to_le_bytes());
        out.extend_from_slice(&self.revision.to_le_bytes());
        let initial_count = if same_rev || can_delta {
            0u16
        } else {
            self.nodes.len() as u16
        };
        out.extend_from_slice(&initial_count.to_le_bytes());
        if !same_rev {
            if can_delta {
                let p = prev.expect("prev checked above");
                let mut count = 0usize;
                for (cur, old) in self.nodes.iter().zip(p.nodes.iter()) {
                    if cur != old {
                        count += 1;
                        if count > max_nodes {
                            return Err(WireError::BudgetExceeded);
                        }
                        encode_prj1_node(cur, &mut out);
                    }
                }
                out[23..25].copy_from_slice(&(count as u16).to_le_bytes());
            } else {
                for node in &self.nodes {
                    encode_prj1_node(node, &mut out);
                }
            }
        }
        Ok(out)
    }

    /// Decode and validate a `PRJ1` binary projection payload (`LLP 1220.000` D1, `LLP 1222.000` D3).
    /// Returns `(is_delta, ProjectedScene)`.
    pub fn from_prj1_bytes(bytes: &[u8]) -> Result<(bool, Self), WireError> {
        if bytes.len() < 25 {
            return Err(WireError::Truncated);
        }
        if bytes[0..4] != PRJ1_MAGIC {
            return Err(WireError::InvalidTag);
        }
        if bytes[4] != PRJ1_VERSION {
            return Err(WireError::BadVersion);
        }
        let is_delta = match bytes[5] {
            PRJ1_KIND_FULL => false,
            PRJ1_KIND_DELTA => true,
            _ => return Err(WireError::InvalidTag),
        };
        let profile = match bytes[6] {
            PRJ1_PROFILE_FIRST_PARTY => "first_party",
            PRJ1_PROFILE_SANDBOXED => "sandboxed",
            _ => return Err(WireError::ProfileMismatch),
        };
        let arena_id = SubArenaId(u32::from_le_bytes(bytes[7..11].try_into().unwrap()));
        let skeleton_id = u64::from_le_bytes(bytes[11..19].try_into().unwrap());
        let revision = u32::from_le_bytes(bytes[19..23].try_into().unwrap());
        let node_count = usize::from(u16::from_le_bytes(bytes[23..25].try_into().unwrap()));
        let max_nodes = prj1_max_nodes_for_profile(profile);
        if node_count > max_nodes {
            return Err(WireError::BudgetExceeded);
        }
        let mut cur = 25usize;
        let mut nodes = Vec::with_capacity(node_count);
        for _ in 0..node_count {
            let node = decode_prj1_node(bytes, &mut cur, profile == "sandboxed")?;
            nodes.push(node);
        }
        if cur != bytes.len() {
            return Err(WireError::TrailingBytes);
        }
        Ok((
            is_delta,
            Self {
                arena_id,
                profile,
                skeleton_id,
                revision,
                nodes,
            },
        ))
    }
}

pub const PRJ1_MAGIC: [u8; 4] = *b"PRJ1";
pub const PRJ1_VERSION: u8 = 1;
pub const PRJ1_KIND_FULL: u8 = 1;
pub const PRJ1_KIND_DELTA: u8 = 2;
pub const PRJ1_PROFILE_FIRST_PARTY: u8 = 1;
pub const PRJ1_PROFILE_SANDBOXED: u8 = 2;
pub const PRJ1_MAX_NODES: usize = 512;
pub const PRJ1_MAX_NODES_SANDBOXED: usize = 512;
pub const PRJ1_MAX_NODES_FIRST_PARTY: usize = 4_096;

pub fn prj1_max_nodes_for_profile(profile: &str) -> usize {
    if profile == "first_party" {
        PRJ1_MAX_NODES_FIRST_PARTY
    } else {
        PRJ1_MAX_NODES_SANDBOXED
    }
}

fn hash_series_points(points: Option<&[exact_sdui_wire::SeriesPoint]>) -> u64 {
    let Some(pts) = points else {
        return 0;
    };
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut mix = |bytes: [u8; 8]| {
        for b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    mix((pts.len() as u64).to_le_bytes());
    for p in pts {
        let x = if p.x == 0.0 { 0.0f64 } else { p.x };
        let y = if p.y == 0.0 { 0.0f64 } else { p.y };
        mix(x.to_bits().to_le_bytes());
        mix(y.to_bits().to_le_bytes());
    }
    h
}

const PRJ1_FLAG_TEXT: u32 = 1 << 0;
const PRJ1_FLAG_LABEL: u32 = 1 << 1;
const PRJ1_FLAG_VALUE: u32 = 1 << 2;
const PRJ1_FLAG_NUMBER_VALUE: u32 = 1 << 3;
const PRJ1_FLAG_BOOL_VALUE: u32 = 1 << 4;
const PRJ1_FLAG_PLACEHOLDER: u32 = 1 << 5;
const PRJ1_FLAG_ARIA_LABEL: u32 = 1 << 6;
const PRJ1_FLAG_BOUND_CELL: u32 = 1 << 7;
const PRJ1_FLAG_RANGE: u32 = 1 << 8;
const PRJ1_FLAG_ISLAND: u32 = 1 << 9;
const PRJ1_FLAG_CHART: u32 = 1 << 10;
const PRJ1_FLAG_ACTION_LOCAL: u32 = 1 << 11;
const PRJ1_FLAG_ACTION_SERVER: u32 = 1 << 12;

const DEC_PAIR: &[u8; 200] = b"\
00010203040506070809\
10111213141516171819\
20212223242526272829\
30313233343536373839\
40414243444546474849\
50515253545556575859\
60616263646566676869\
70717273747576777879\
80818283848586878889\
90919293949596979899";

#[inline]
fn push_u64_dec(out: &mut Vec<u8>, mut n: u64) {
    if n < 10 {
        out.push(b'0' + n as u8);
        return;
    }
    let mut buf = [0u8; 20];
    let mut pos = buf.len();
    while n >= 100 {
        let rem = ((n % 100) as usize) * 2;
        n /= 100;
        pos -= 2;
        buf[pos] = DEC_PAIR[rem];
        buf[pos + 1] = DEC_PAIR[rem + 1];
    }
    if n >= 10 {
        let rem = (n as usize) * 2;
        pos -= 2;
        buf[pos] = DEC_PAIR[rem];
        buf[pos + 1] = DEC_PAIR[rem + 1];
    } else {
        pos -= 1;
        buf[pos] = b'0' + n as u8;
    }
    out.extend_from_slice(&buf[pos..]);
}

#[inline]
pub(crate) fn push_json_str(out: &mut Vec<u8>, s: &str) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push(b'"');
    let bytes = s.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b >= 0x20 && b != b'"' && b != b'\\' {
            i += 1;
            continue;
        }
        if start < i {
            out.extend_from_slice(&bytes[start..i]);
        }
        match b {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0c => out.extend_from_slice(b"\\f"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            _ => {
                out.extend_from_slice(&[
                    b'\\',
                    b'u',
                    b'0',
                    b'0',
                    HEX[(b >> 4) as usize],
                    HEX[(b & 0x0f) as usize],
                ]);
            }
        }
        i += 1;
        start = i;
    }
    if start < bytes.len() {
        out.extend_from_slice(&bytes[start..]);
    }
    out.push(b'"');
}

#[inline]
fn push_json_f64(out: &mut Vec<u8>, v: f64) {
    if !v.is_finite() {
        out.extend_from_slice(b"null");
        return;
    }
    serde_json::to_writer(out, &v).expect("write number to memory");
}

/// Emit one `ProjectedNode` as a JSON object with keys in exact lexicographical order,
/// matching `serde_json::Map` (`BTreeMap`) byte for byte without intermediate DOM allocations.
fn write_projected_node_json(n: &ProjectedNode, out: &mut Vec<u8>) {
    out.push(b'{');
    let mut first = true;
    let mut key = |out: &mut Vec<u8>, k: &[u8]| {
        if !first {
            out.push(b',');
        }
        first = false;
        out.extend_from_slice(k);
    };
    match &n.action {
        ProjectedAction::None => {}
        ProjectedAction::Local {
            assignment_count,
            emit_action,
        } => {
            key(out, b"\"action\":{\"assignments\":");
            push_u64_dec(out, *assignment_count as u64);
            out.extend_from_slice(b",\"emit\":");
            match emit_action {
                Some(emit) => push_json_str(out, emit),
                None => out.extend_from_slice(b"null"),
            }
            out.extend_from_slice(b",\"kind\":\"local\"}");
        }
        ProjectedAction::ServerAction { action_name } => {
            key(out, b"\"action\":{\"kind\":\"server\",\"name\":");
            push_json_str(out, action_name);
            out.push(b'}');
        }
    }
    if let Some(aria) = &n.aria_label {
        key(out, b"\"ariaLabel\":");
        push_json_str(out, aria);
    }
    if let Some(bv) = n.bool_value {
        key(out, b"\"boolValue\":");
        out.extend_from_slice(if bv { b"true" } else { b"false" });
    }
    if let Some(cell) = n.bound_cell {
        key(out, b"\"boundCell\":");
        push_u64_dec(out, u64::from(cell));
    }
    if let Some(chart) = n.chart {
        key(out, b"\"chart\":{\"mark\":");
        push_u64_dec(out, u64::from(chart.mark));
        out.extend_from_slice(b",\"seriesIdx\":");
        push_u64_dec(out, u64::from(chart.series_idx));
        out.push(b'}');
    }
    if let Some(chart_idx) = n.chart_index {
        key(out, b"\"chartIndex\":");
        push_u64_dec(out, u64::from(chart_idx));
    }
    if let Some((comp, slot)) = &n.island {
        key(out, b"\"island\":{\"component\":");
        push_json_str(out, comp);
        out.extend_from_slice(b",\"slot\":");
        push_json_str(out, slot);
        out.push(b'}');
    }
    if let Some(label) = &n.label {
        key(out, b"\"label\":");
        push_json_str(out, label);
    }
    if let Some(max) = n.max {
        key(out, b"\"max\":");
        push_json_f64(out, max);
    }
    if let Some(min) = n.min {
        key(out, b"\"min\":");
        push_json_f64(out, min);
    }
    key(out, b"\"nodeIdx\":");
    push_u64_dec(out, u64::from(n.node_idx));
    if let Some(nv) = n.number_value {
        if nv.is_finite() {
            key(out, b"\"numberValue\":");
            push_json_f64(out, nv);
        }
    }
    key(out, b"\"parentIdx\":");
    match n.parent_idx {
        Some(p) => push_u64_dec(out, u64::from(p)),
        None => out.extend_from_slice(b"null"),
    }
    if let Some(ph) = &n.placeholder {
        key(out, b"\"placeholder\":");
        push_json_str(out, ph);
    }
    key(out, b"\"slot\":");
    push_u64_dec(out, u64::from(n.slot_id.slot));
    if let Some(step) = n.step {
        key(out, b"\"step\":");
        push_json_f64(out, step);
    }
    if n.style != 0 {
        key(out, b"\"style\":");
        push_u64_dec(out, u64::from(n.style));
    }
    key(out, b"\"tag\":");
    push_json_str(out, n.semantic_tag);
    if !n.text.is_empty() {
        key(out, b"\"text\":");
        push_json_str(out, &n.text);
    }
    if let Some(value) = &n.value {
        key(out, b"\"value\":");
        push_json_str(out, value);
    }
    out.push(b'}');
}

fn push_prj1_str(out: &mut Vec<u8>, s: &str) {
    let mut len = s.len().min(u16::MAX as usize);
    while len > 0 && !s.is_char_boundary(len) {
        len -= 1;
    }
    out.extend_from_slice(&(len as u16).to_le_bytes());
    out.extend_from_slice(&s.as_bytes()[..len]);
}

fn read_prj1_u8(buf: &[u8], cur: &mut usize) -> Result<u8, WireError> {
    let b = *buf.get(*cur).ok_or(WireError::Truncated)?;
    *cur += 1;
    Ok(b)
}

fn read_prj1_u16(buf: &[u8], cur: &mut usize) -> Result<u16, WireError> {
    let end = cur.checked_add(2).ok_or(WireError::Truncated)?;
    let slice = buf.get(*cur..end).ok_or(WireError::Truncated)?;
    *cur = end;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_prj1_u32(buf: &[u8], cur: &mut usize) -> Result<u32, WireError> {
    let end = cur.checked_add(4).ok_or(WireError::Truncated)?;
    let slice = buf.get(*cur..end).ok_or(WireError::Truncated)?;
    *cur = end;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_prj1_f64(buf: &[u8], cur: &mut usize) -> Result<f64, WireError> {
    let end = cur.checked_add(8).ok_or(WireError::Truncated)?;
    let slice = buf.get(*cur..end).ok_or(WireError::Truncated)?;
    *cur = end;
    Ok(f64::from_le_bytes(slice.try_into().unwrap()))
}

fn read_prj1_str(buf: &[u8], cur: &mut usize) -> Result<String, WireError> {
    let len = usize::from(read_prj1_u16(buf, cur)?);
    let end = cur.checked_add(len).ok_or(WireError::Truncated)?;
    let slice = buf.get(*cur..end).ok_or(WireError::Truncated)?;
    *cur = end;
    std::str::from_utf8(slice)
        .map(str::to_owned)
        .map_err(|_| WireError::InvalidUtf8)
}

fn encode_prj1_node(n: &ProjectedNode, out: &mut Vec<u8>) {
    let mut flags = 0u32;
    if !n.text.is_empty() {
        flags |= PRJ1_FLAG_TEXT;
    }
    if n.label.is_some() {
        flags |= PRJ1_FLAG_LABEL;
    }
    if n.value.is_some() {
        flags |= PRJ1_FLAG_VALUE;
    }
    if n.number_value.is_some_and(|v| v.is_finite()) {
        flags |= PRJ1_FLAG_NUMBER_VALUE;
    }
    if n.bool_value.is_some() {
        flags |= PRJ1_FLAG_BOOL_VALUE;
    }
    if n.placeholder.is_some() {
        flags |= PRJ1_FLAG_PLACEHOLDER;
    }
    if n.aria_label.is_some() {
        flags |= PRJ1_FLAG_ARIA_LABEL;
    }
    if n.bound_cell.is_some() {
        flags |= PRJ1_FLAG_BOUND_CELL;
    }
    if n.min.is_some() || n.max.is_some() || n.step.is_some() {
        flags |= PRJ1_FLAG_RANGE;
    }
    if n.island.is_some() {
        flags |= PRJ1_FLAG_ISLAND;
    }
    if n.chart.is_some() || n.chart_index.is_some() {
        flags |= PRJ1_FLAG_CHART;
    }
    match &n.action {
        ProjectedAction::None => {}
        ProjectedAction::Local { .. } => flags |= PRJ1_FLAG_ACTION_LOCAL,
        ProjectedAction::ServerAction { .. } => flags |= PRJ1_FLAG_ACTION_SERVER,
    }

    let mut hdr = [0u8; 17];
    hdr[0..2].copy_from_slice(&n.node_idx.to_le_bytes());
    hdr[2..4].copy_from_slice(&n.parent_idx.unwrap_or(u16::MAX).to_le_bytes());
    hdr[4..8].copy_from_slice(&n.slot_id.slot.to_le_bytes());
    hdr[8] = n.kind as u8;
    hdr[9..13].copy_from_slice(&n.style.to_le_bytes());
    hdr[13..17].copy_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&hdr);

    if flags & PRJ1_FLAG_TEXT != 0 {
        push_prj1_str(out, &n.text);
    }
    if let Some(label) = &n.label {
        push_prj1_str(out, label);
    }
    if let Some(value) = &n.value {
        push_prj1_str(out, value);
    }
    if let Some(nv) = n.number_value.filter(|v| v.is_finite()) {
        out.extend_from_slice(&nv.to_le_bytes());
    }
    if let Some(bv) = n.bool_value {
        out.push(u8::from(bv));
    }
    if let Some(ph) = &n.placeholder {
        push_prj1_str(out, ph);
    }
    if let Some(aria) = &n.aria_label {
        push_prj1_str(out, aria);
    }
    if let Some(cell) = n.bound_cell {
        out.extend_from_slice(&cell.to_le_bytes());
    }
    if flags & PRJ1_FLAG_RANGE != 0 {
        out.extend_from_slice(&n.min.unwrap_or(0.0).to_le_bytes());
        out.extend_from_slice(&n.max.unwrap_or(100.0).to_le_bytes());
        out.extend_from_slice(&n.step.unwrap_or(1.0).to_le_bytes());
    }
    if let Some((comp, slot)) = &n.island {
        push_prj1_str(out, comp);
        push_prj1_str(out, slot);
    }
    if flags & PRJ1_FLAG_CHART != 0 {
        let mark = n.chart.map(|c| c.mark).unwrap_or(0);
        let series_idx = n.chart.map(|c| c.series_idx).unwrap_or(0);
        let chart_idx = n.chart_index.unwrap_or(0);
        out.push(mark);
        out.extend_from_slice(&series_idx.to_le_bytes());
        out.extend_from_slice(&chart_idx.to_le_bytes());
    }
    match &n.action {
        ProjectedAction::None => {}
        ProjectedAction::Local {
            assignment_count,
            emit_action,
        } => {
            out.extend_from_slice(
                &((*assignment_count).min(u16::MAX as usize) as u16).to_le_bytes(),
            );
            push_prj1_str(out, emit_action.as_deref().unwrap_or(""));
        }
        ProjectedAction::ServerAction { action_name } => {
            push_prj1_str(out, action_name);
        }
    }
}

fn decode_prj1_node(
    buf: &[u8],
    cur: &mut usize,
    sandboxed: bool,
) -> Result<ProjectedNode, WireError> {
    let hdr_end = cur.checked_add(9).ok_or(WireError::Truncated)?;
    let hdr = buf.get(*cur..hdr_end).ok_or(WireError::Truncated)?;
    *cur = hdr_end;
    let node_idx = u16::from_le_bytes([hdr[0], hdr[1]]);
    let raw_parent = u16::from_le_bytes([hdr[2], hdr[3]]);
    let parent_idx = (raw_parent != u16::MAX).then_some(raw_parent);
    let slot = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
    let kind_tag = hdr[8];
    let kind = NodeKind::from_tag(kind_tag).ok_or(WireError::InvalidTag)?;
    if sandboxed && kind_tag >= 128 {
        return Err(WireError::ProfileMismatch);
    }
    let style = read_prj1_u32(buf, cur)?;
    let flags = read_prj1_u32(buf, cur)?;
    if flags & !((1u32 << 13) - 1) != 0 {
        return Err(WireError::InvalidTag);
    }

    let text = if flags & PRJ1_FLAG_TEXT != 0 {
        read_prj1_str(buf, cur)?
    } else {
        String::new()
    };
    let label = if flags & PRJ1_FLAG_LABEL != 0 {
        Some(read_prj1_str(buf, cur)?)
    } else {
        None
    };
    let value = if flags & PRJ1_FLAG_VALUE != 0 {
        Some(read_prj1_str(buf, cur)?)
    } else {
        None
    };
    let number_value = if flags & PRJ1_FLAG_NUMBER_VALUE != 0 {
        Some(read_prj1_f64(buf, cur)?)
    } else {
        None
    };
    let bool_value = if flags & PRJ1_FLAG_BOOL_VALUE != 0 {
        Some(read_prj1_u8(buf, cur)? != 0)
    } else {
        None
    };
    let placeholder = if flags & PRJ1_FLAG_PLACEHOLDER != 0 {
        Some(read_prj1_str(buf, cur)?)
    } else {
        None
    };
    let aria_label = if flags & PRJ1_FLAG_ARIA_LABEL != 0 {
        Some(read_prj1_str(buf, cur)?)
    } else {
        None
    };
    let bound_cell = if flags & PRJ1_FLAG_BOUND_CELL != 0 {
        Some(read_prj1_u16(buf, cur)?)
    } else {
        None
    };
    let (min, max, step) = if flags & PRJ1_FLAG_RANGE != 0 {
        (
            Some(read_prj1_f64(buf, cur)?),
            Some(read_prj1_f64(buf, cur)?),
            Some(read_prj1_f64(buf, cur)?),
        )
    } else {
        (None, None, None)
    };
    let island = if flags & PRJ1_FLAG_ISLAND != 0 {
        if sandboxed {
            return Err(WireError::ProfileMismatch);
        }
        Some((read_prj1_str(buf, cur)?, read_prj1_str(buf, cur)?))
    } else {
        None
    };
    let (chart, chart_index) = if flags & PRJ1_FLAG_CHART != 0 {
        let mark = read_prj1_u8(buf, cur)?;
        let series_idx = read_prj1_u16(buf, cur)?;
        let cidx = read_prj1_u32(buf, cur)?;
        (
            Some(ProjectedChartSpec {
                mark,
                series_idx,
                fmt: NumFmt::Plain,
                series_hash: 0,
            }),
            Some(cidx),
        )
    } else {
        (None, None)
    };
    let action = if flags & PRJ1_FLAG_ACTION_LOCAL != 0 {
        let assignment_count = usize::from(read_prj1_u16(buf, cur)?);
        let emit = read_prj1_str(buf, cur)?;
        ProjectedAction::Local {
            assignment_count,
            emit_action: (!emit.is_empty()).then_some(emit),
        }
    } else if flags & PRJ1_FLAG_ACTION_SERVER != 0 {
        if sandboxed {
            return Err(WireError::ProfileMismatch);
        }
        ProjectedAction::ServerAction {
            action_name: read_prj1_str(buf, cur)?,
        }
    } else {
        ProjectedAction::None
    };

    Ok(ProjectedNode {
        node_idx,
        parent_idx,
        slot_id: SlotId {
            slot,
            generation: 0,
        },
        kind,
        semantic_tag: semantic_tag(kind),
        style,
        text,
        label,
        value,
        number_value,
        bool_value,
        placeholder,
        aria_label,
        bound_cell,
        min,
        max,
        step,
        action,
        island,
        chart,
        chart_index,
    })
}

fn project_action(action: &NodeAction) -> ProjectedAction {
    match action {
        NodeAction::None => ProjectedAction::None,
        NodeAction::Local { assignments, emit } => ProjectedAction::Local {
            assignment_count: assignments.len(),
            emit_action: emit.as_ref().map(|(name, _)| name.clone()),
        },
        NodeAction::ServerAction { action_name, .. } => ProjectedAction::ServerAction {
            action_name: action_name.clone(),
        },
    }
}

/// Evaluate visible `X3WD` nodes against `graph` into structured `ProjectedNode` descriptors.
/// Cascades container visibility in one forward pass (`parent < index` guaranteed by wire acyclicity).
pub fn build_widget_nodes(
    nodes: &[WireNode],
    graph: &WidgetCellGraph,
    style_presets: &StylePresetTable,
) -> Result<Vec<ProjectedNode>, WireError> {
    let mut out = Vec::with_capacity(nodes.len());
    let mut stack_vis = [false; 512];
    let use_heap_vis = nodes.len() > stack_vis.len();
    let mut heap_vis = if use_heap_vis {
        Vec::with_capacity(nodes.len())
    } else {
        Vec::new()
    };
    let mut next_chart_idx: u32 = 0;
    for (idx, node) in nodes.iter().enumerate() {
        let parent_visible = if node.parent == u16::MAX {
            true
        } else {
            let p = usize::from(node.parent);
            if use_heap_vis {
                heap_vis.get(p).copied().unwrap_or(false)
            } else if p < idx {
                stack_vis[p]
            } else {
                false
            }
        };
        let mut own_visible = true;
        if parent_visible {
            for attr in &node.attrs {
                if let NodeAttr::Visibility(expr) = attr {
                    own_visible = graph.eval(expr)?.as_bool();
                }
            }
        }
        let visible = parent_visible && own_visible;
        if use_heap_vis {
            heap_vis.push(visible);
        } else {
            stack_vis[idx] = visible;
        }
        if !visible {
            continue;
        }
        let mut text = String::new();
        let mut label = None;
        let mut value = None;
        let mut number_value = None;
        let mut bool_value = None;
        let mut placeholder = None;
        let mut aria_label = None;
        let mut bound_cell = None;
        let mut min = None;
        let mut max = None;
        let mut step = None;
        let mut chart_raw = None;
        let mut fmt = NumFmt::Plain;
        for attr in &node.attrs {
            match attr {
                NodeAttr::TextSink { sink, expr } => {
                    let evaluated = graph.eval(expr)?;
                    match *sink {
                        0 => text = evaluated.into_display(),
                        1 => label = Some(evaluated.into_display()),
                        2 => value = Some(evaluated.into_display()),
                        3 => placeholder = Some(evaluated.into_display()),
                        4 => aria_label = Some(evaluated.into_display()),
                        5 => {
                            if text.is_empty() {
                                text = evaluated.into_display();
                            }
                        }
                        _ => {}
                    }
                }
                NodeAttr::NumericProp { prop, value: v } => match *prop {
                    0 => min = Some(*v),
                    1 => max = Some(*v),
                    2 => step = Some(*v),
                    _ => {}
                },
                NodeAttr::BindingCell(c) => {
                    bound_cell = Some(*c);
                    if let Some(sv) = graph.cell_value(*c) {
                        if value.is_none() {
                            value = Some(sv.to_display());
                        }
                        match sv {
                            ScalarValue::Number(v) if v.is_finite() => number_value = Some(*v),
                            ScalarValue::Bool(b) => bool_value = Some(*b),
                            _ => {}
                        }
                    }
                }
                NodeAttr::FormatHint(f) => fmt = *f,
                NodeAttr::ChartSpec { mark, series_idx } => chart_raw = Some((*mark, *series_idx)),
                _ => {}
            }
        }
        let (chart, chart_index) = match chart_raw {
            Some((mark, series_idx)) => {
                let ci = next_chart_idx;
                next_chart_idx = next_chart_idx.saturating_add(1);
                let series_hash = hash_series_points(graph.series_points(series_idx));
                (
                    Some(ProjectedChartSpec {
                        mark,
                        series_idx,
                        fmt,
                        series_hash,
                    }),
                    Some(ci),
                )
            }
            None => (None, None),
        };
        out.push(ProjectedNode {
            node_idx: idx as u16,
            parent_idx: (node.parent != u16::MAX).then_some(node.parent),
            slot_id: SlotId {
                slot: 0,
                generation: 0,
            },
            kind: node.kind,
            semantic_tag: semantic_tag(node.kind),
            style: style_presets.get_word(node.style_rule),
            text,
            label,
            value,
            number_value,
            bool_value,
            placeholder,
            aria_label,
            bound_cell,
            min,
            max,
            step,
            action: project_action(&node.action),
            island: None,
            chart,
            chart_index,
        });
    }
    Ok(out)
}

/// Evaluate visible `X3RS` nodes into structured `ProjectedNode` descriptors, honoring
/// registered Client `ComponentDef` islands, active fallback subtrees, and `SlotDelta` overrides.
pub fn build_remote_nodes(
    nodes: &[WireNode],
    registered_components: &BTreeSet<String>,
    slot_values: &BTreeMap<u16, ScalarValue>,
    style_presets: &StylePresetTable,
) -> Vec<ProjectedNode> {
    let mut out = Vec::with_capacity(nodes.len());
    visit_remote_nodes(
        nodes,
        registered_components,
        slot_values,
        style_presets,
        |node| out.push(node),
    );
    out
}

pub(crate) fn visit_remote_nodes(
    nodes: &[WireNode],
    registered_components: &BTreeSet<String>,
    slot_values: &BTreeMap<u16, ScalarValue>,
    style_presets: &StylePresetTable,
    mut visit: impl FnMut(ProjectedNode),
) {
    const FB_OWNED: u8 = 1;
    const FB_ACTIVE: u8 = 2;
    const FB_HIDDEN: u8 = 4;
    let mut fallback_flags: Vec<u8> = Vec::new();
    for node in nodes {
        if node.kind == NodeKind::ComponentIsland {
            for attr in &node.attrs {
                if let NodeAttr::IslandRef {
                    component_id,
                    fallback_node: Some(fb),
                    ..
                } = attr
                {
                    let fb_idx = usize::from(*fb);
                    if fb_idx < nodes.len() {
                        if fallback_flags.is_empty() {
                            fallback_flags.resize(nodes.len(), 0);
                        }
                        fallback_flags[fb_idx] |= FB_OWNED;
                        if !registered_components.contains(component_id) {
                            fallback_flags[fb_idx] |= FB_ACTIVE;
                        }
                    }
                }
            }
        }
    }
    for (idx, node) in nodes.iter().enumerate() {
        let idx16 = idx as u16;
        if !fallback_flags.is_empty() {
            let own = fallback_flags[idx];
            let own_hidden = (own & FB_OWNED != 0) && (own & FB_ACTIVE == 0);
            let parent_hidden = node.parent != u16::MAX
                && usize::from(node.parent) < fallback_flags.len()
                && (fallback_flags[usize::from(node.parent)] & FB_HIDDEN != 0);
            if own_hidden || parent_hidden {
                fallback_flags[idx] |= FB_HIDDEN;
                continue;
            }
        }
        let mut text = String::new();
        let mut text_overridden = false;
        let mut label = None;
        let mut label_overridden = false;
        let mut value = None;
        let mut placeholder = None;
        let mut aria_label = None;
        let mut island = None;
        if let Some(val) = slot_values.get(&idx16) {
            match node.kind {
                NodeKind::DeferredSlot | NodeKind::Text | NodeKind::Kpi => {
                    text = val.to_display();
                    text_overridden = true;
                }
                NodeKind::Button => {
                    label = Some(val.to_display());
                    label_overridden = true;
                }
                _ => {}
            }
        }
        for attr in &node.attrs {
            match attr {
                NodeAttr::TextSink { sink, expr } => {
                    if let FormulaExpr::Lit(v) = expr {
                        match *sink {
                            0 if !text_overridden && text.is_empty() => text = v.to_display(),
                            1 if !label_overridden && label.is_none() => {
                                label = Some(v.to_display())
                            }
                            2 => value = Some(v.to_display()),
                            3 => placeholder = Some(v.to_display()),
                            4 => aria_label = Some(v.to_display()),
                            _ => {}
                        }
                    }
                }
                NodeAttr::IslandRef {
                    component_id,
                    slot_name,
                    ..
                } if registered_components.contains(component_id) => {
                    island = Some((component_id.clone(), slot_name.clone()));
                }
                _ => {}
            }
        }
        visit(ProjectedNode {
            node_idx: idx16,
            parent_idx: (node.parent != u16::MAX).then_some(node.parent),
            slot_id: SlotId {
                slot: 0,
                generation: 0,
            },
            kind: node.kind,
            semantic_tag: semantic_tag(node.kind),
            style: style_presets.get_word(node.style_rule),
            text,
            label,
            value,
            number_value: None,
            bool_value: None,
            placeholder,
            aria_label,
            bound_cell: None,
            min: None,
            max: None,
            step: None,
            action: project_action(&node.action),
            island,
            chart: None,
            chart_index: None,
        });
    }
}

fn primary_text_for(node: &ProjectedNode) -> &str {
    if !node.text.is_empty() {
        node.text.as_str()
    } else if let Some(l) = &node.label {
        l.as_str()
    } else if let Some(v) = &node.value {
        v.as_str()
    } else {
        ""
    }
}

fn effective_label_for(node: &ProjectedNode) -> Option<&str> {
    node.label.as_deref().or(node.aria_label.as_deref())
}

fn format_x3n_id(node_idx: u16, buf: &mut [u8; 10]) -> &str {
    buf[0..4].copy_from_slice(b"x3n-");
    let mut n = node_idx;
    let mut digits = [0u8; 5];
    let mut d = digits.len();
    loop {
        d -= 1;
        digits[d] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let len = digits.len() - d;
    buf[4..4 + len].copy_from_slice(&digits[d..]);
    std::str::from_utf8(&buf[..4 + len]).unwrap()
}

/// Atomically commit `nodes` into `CoreSession` via `SubArenaTable::run_turn`, keying slot reuse
/// stably by `node_idx`, removing obsolete slots first (for quota-neutral replacements), and
/// writing only changed fields relative to `prev` (`P1`, `LLP 1219.002` D1, `LLP 1222.000` D2).
#[allow(clippy::too_many_arguments)]
pub fn commit_projected_scene(
    session: &mut CoreSession,
    arenas: &mut SubArenaTable,
    arena_id: SubArenaId,
    profile: SubArenaProfile,
    quota: SubArenaQuota,
    skeleton_id: u64,
    revision: u32,
    old_slots: &BTreeMap<u16, SlotId>,
    prev: Option<&ProjectedScene>,
    mut nodes: Vec<ProjectedNode>,
) -> Result<(BTreeMap<u16, SlotId>, ProjectedScene), WireError> {
    let newly_registered = match arenas.profile(arena_id) {
        None => {
            arenas
                .register(arena_id, profile, quota)
                .map_err(|_| WireError::BudgetExceeded)?;
            true
        }
        Some(existing) if existing != profile => {
            return Err(WireError::ProfileMismatch);
        }
        Some(_) => false,
    };
    let nodes_sorted = nodes.windows(2).all(|w| w[0].node_idx < w[1].node_idx);
    let next_indices: Option<BTreeSet<u16>> = if nodes_sorted || old_slots.is_empty() {
        None
    } else {
        Some(nodes.iter().map(|n| n.node_idx).collect())
    };
    let prev_nodes = prev.map(|p| p.nodes.as_slice());
    let prev_sorted =
        prev_nodes.is_some_and(|pn| pn.windows(2).all(|w| w[0].node_idx < w[1].node_idx));
    let prev_by_idx: Option<BTreeMap<u16, &ProjectedNode>> = if prev_sorted {
        None
    } else {
        prev_nodes.map(|pn| pn.iter().map(|n| (n.node_idx, n)).collect())
    };

    let turn_res = arenas.run_turn(session, arena_id, profile, |turn| {
        // Release obsolete slots first inside the rollbackable turn so quota-neutral
        // replacements at full slot/byte capacity succeed cleanly (`LLP 1222.000` D2).
        if !old_slots.is_empty() {
            if let Some(ref set) = next_indices {
                for (&old_idx, &old_slot) in old_slots {
                    if !set.contains(&old_idx) {
                        turn.remove(old_slot)?;
                    }
                }
            } else {
                let mut cursor = 0usize;
                for (&old_idx, &old_slot) in old_slots {
                    while cursor < nodes.len() && nodes[cursor].node_idx < old_idx {
                        cursor += 1;
                    }
                    if cursor >= nodes.len() || nodes[cursor].node_idx != old_idx {
                        turn.remove(old_slot)?;
                    }
                }
            }
        }
        // Apply updated quota atomically inside the turn after obsolete slots are removed
        // so tightened remount quotas are enforced and rolled back on refusal (`LLP 1222.000`).
        turn.set_quota(quota)?;
        let mut next = BTreeMap::new();
        let mut prev_cursor = 0usize;
        let mut old_iter = old_slots.iter().peekable();
        let mut id_buf = [0u8; 10];
        for node in &nodes {
            let primary_text = primary_text_for(node);
            let eff_label = effective_label_for(node);
            let prev_node = if let Some(ref map) = prev_by_idx {
                map.get(&node.node_idx).copied()
            } else if let Some(pn) = prev_nodes {
                if nodes_sorted {
                    while prev_cursor < pn.len() && pn[prev_cursor].node_idx < node.node_idx {
                        prev_cursor += 1;
                    }
                    pn.get(prev_cursor).filter(|p| p.node_idx == node.node_idx)
                } else {
                    pn.binary_search_by_key(&node.node_idx, |p| p.node_idx)
                        .ok()
                        .map(|i| &pn[i])
                }
            } else {
                None
            };
            let existing_slot = if nodes_sorted {
                while let Some(&(&k, _)) = old_iter.peek() {
                    if k < node.node_idx {
                        old_iter.next();
                    } else {
                        break;
                    }
                }
                match old_iter.peek() {
                    Some(&(&k, &s)) if k == node.node_idx => {
                        old_iter.next();
                        Some(s)
                    }
                    _ => None,
                }
            } else {
                old_slots.get(&node.node_idx).copied()
            };
            if let Some(existing) = existing_slot {
                let same_kind = prev_node.is_some_and(|p| p.kind == node.kind);
                if !prev_node.is_some_and(|p| primary_text_for(p) == primary_text) {
                    turn.set_text(existing, primary_text)?;
                }
                if !same_kind {
                    turn.set_string_property(
                        existing,
                        StringProperty::SemanticTag,
                        node.semantic_tag,
                    )?;
                    let id_str = format_x3n_id(node.node_idx, &mut id_buf);
                    turn.set_string_property(existing, StringProperty::Id, id_str)?;
                    turn.set_role(existing, role_for_kind(node.kind))?;
                }
                if prev_node.and_then(effective_label_for) != eff_label {
                    if let Some(l) = eff_label {
                        turn.set_string_property(existing, StringProperty::Label, l)?;
                    } else {
                        turn.clear_string_property(existing, StringProperty::Label)?;
                    }
                }
                if prev_node.and_then(|p| p.value.as_deref()) != node.value.as_deref() {
                    if let Some(val) = &node.value {
                        turn.set_string_property(existing, StringProperty::Value, val)?;
                    } else {
                        turn.clear_string_property(existing, StringProperty::Value)?;
                    }
                }
                if prev_node.and_then(|p| p.placeholder.as_deref()) != node.placeholder.as_deref() {
                    if let Some(ph) = &node.placeholder {
                        turn.set_string_property(existing, StringProperty::Placeholder, ph)?;
                    } else {
                        turn.clear_string_property(existing, StringProperty::Placeholder)?;
                    }
                }
                next.insert(node.node_idx, existing);
            } else {
                let slot = turn.create_text(primary_text)?;
                turn.set_string_property(slot, StringProperty::SemanticTag, node.semantic_tag)?;
                let id_str = format_x3n_id(node.node_idx, &mut id_buf);
                turn.set_string_property(slot, StringProperty::Id, id_str)?;
                if let Some(l) = eff_label {
                    turn.set_string_property(slot, StringProperty::Label, l)?;
                }
                if let Some(val) = &node.value {
                    turn.set_string_property(slot, StringProperty::Value, val)?;
                }
                if let Some(ph) = &node.placeholder {
                    turn.set_string_property(slot, StringProperty::Placeholder, ph)?;
                }
                turn.set_role(slot, role_for_kind(node.kind))?;
                next.insert(node.node_idx, slot);
            }
        }
        Ok(next)
    });
    let slots = match turn_res {
        Ok(s) => s,
        Err(_) => {
            if newly_registered {
                let _ = arenas.unregister(arena_id);
            }
            return Err(WireError::BudgetExceeded);
        }
    };
    if nodes_sorted && slots.len() == nodes.len() {
        for (node, &slot) in nodes.iter_mut().zip(slots.values()) {
            node.slot_id = slot;
        }
    } else {
        for node in &mut nodes {
            if let Some(&slot) = slots.get(&node.node_idx) {
                node.slot_id = slot;
            }
        }
    }
    let profile_str = match profile {
        SubArenaProfile::FirstParty => "first_party",
        SubArenaProfile::Sandboxed => "sandboxed",
    };
    Ok((
        slots,
        ProjectedScene {
            arena_id,
            profile: profile_str,
            skeleton_id,
            revision,
            nodes,
        },
    ))
}
