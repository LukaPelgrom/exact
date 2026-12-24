//! Packed position-only delta encoding (`POSN`, `0x4E534F50`) for `android/hybrid`.
//!
//! When a revision only moves already-sent nodes in `(x, y)` with unchanged generation,
//! kind, role, flags, parent, size, geometry bits, and side tables, the host packs them
//! as `(id: u32, x: f32, y: f32)` (12 bytes/node) instead of 36-byte `MASK_GEOM` records.
//! Per-node geometry signatures (`Session::sent_geom`) are populated lazily on the first
//! position-only candidate revision so static apps allocate nothing per node (`P9`).

use super::{push_f32, push_u32, wire_role, MASK_GEOM};
use crate::{
    Session, FLAG_AX_CHECKED, FLAG_AX_COLLAPSED, FLAG_AX_EXPANDED, FLAG_AX_HIDDEN, FLAG_AX_INVALID,
    FLAG_AX_LIVE_ASSERTIVE, FLAG_AX_LIVE_OFF, FLAG_AX_LIVE_POLITE, FLAG_AX_PRESSED,
    FLAG_AX_SELECTED, FLAG_AX_VALUED, FLAG_COVERED, FLAG_DIALOG_ROOT, FLAG_FIELD_BARE,
    NODE_WIRE_FLAGS_MASK,
};
use exact_scene::{flag, state, Authored, Kind, Revision, Role};

/// Little-endian magic tag `"POSN"` identifying a packed position-only delta frame.
pub const POSN_MAGIC: u32 = 0x4E53_4F50;

/// Non-position geometry signature cached per sent node so a subsequent incremental delta
/// can detect pure `(x, y)` moves without re-sending the 31-byte `MASK_GEOM` payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SentGeom {
    pub generation: u32,
    pub wire_kind: u8,
    pub role: u8,
    pub wire_flags: u32,
    pub parent: u32,
    pub w_bits: u32,
    pub h_bits: u32,
    pub geometry: u8,
    pub x_bits: u32,
    pub y_bits: u32,
}

impl SentGeom {
    #[inline]
    pub(crate) fn same_non_pos(&self, other: &Self) -> bool {
        self.generation == other.generation
            && self.wire_kind == other.wire_kind
            && self.role == other.role
            && self.wire_flags == other.wire_flags
            && self.parent == other.parent
            && self.w_bits == other.w_bits
            && self.h_bits == other.h_bits
            && self.geometry == other.geometry
    }
}

impl Session {
    pub(crate) fn node_sent_geom(
        &self,
        id: u32,
        n: &exact_scene::Node,
        feedback: Option<(f32, f32, bool)>,
    ) -> (SentGeom, bool, u32) {
        let role = wire_role(self.snapshot.role(id).unwrap_or(Role::None));
        let parent = self.snapshot.parent(id).unwrap_or(0);
        let (ax, ax_value) = self
            .snapshot
            .row::<Authored>(id)
            .map_or((0, 0), |(a, _)| (a.state, a.value));
        #[cfg(all(exact_native, exact_dialogs))]
        let is_dialog_root = self.dialogs.hidden_roots.contains(&id);
        #[cfg(not(all(exact_native, exact_dialogs)))]
        let is_dialog_root = false;
        let covered = self.cover_roots.contains(&id) || ax & state::DISPLAYNONE != 0;
        let valued = ax & state::VALUED != 0;
        let bare = n.flags & flag::FIELDBARE != 0;
        let mut wire_flags = (n.flags & (NODE_WIRE_FLAGS_MASK & !FLAG_FIELD_BARE))
            | if bare { FLAG_FIELD_BARE } else { 0 }
            | if covered { FLAG_COVERED } else { 0 }
            | if is_dialog_root { FLAG_DIALOG_ROOT } else { 0 };
        #[cfg(all(exact_native, feature = "material-tabs"))]
        {
            wire_flags = crate::material::tab_flags(&self.engine, &self.snapshot, id, wire_flags);
        }
        for &(src_bit, dst_bit) in &[
            (state::SELECTED, FLAG_AX_SELECTED),
            (state::CHECKED, FLAG_AX_CHECKED),
            (state::PRESSED, FLAG_AX_PRESSED),
            (state::EXPANDED, FLAG_AX_EXPANDED),
            (state::HIDDEN, FLAG_AX_HIDDEN),
            (state::INVALID, FLAG_AX_INVALID),
            (state::VALUED, FLAG_AX_VALUED),
        ] {
            if ax & src_bit != 0 {
                wire_flags |= dst_bit;
            }
        }
        if ax & state::LIVEOFF != 0 {
            wire_flags |= FLAG_AX_LIVE_OFF;
        } else if ax & state::LIVEASSERTIVE != 0 {
            wire_flags |= FLAG_AX_LIVE_ASSERTIVE;
        } else if ax & state::LIVEPOLITE != 0 {
            wire_flags |= FLAG_AX_LIVE_POLITE;
        }
        if ax & state::EXPANDED == 0 && ax & state::COLLAPSED != 0 {
            wire_flags |= FLAG_AX_COLLAPSED;
        }
        let wire_kind = if n.kind == Kind::Video as u32 {
            super::KIND_VIDEO
        } else {
            match n.kind {
                k if k == Kind::Box as u32 => 0,
                k if k == Kind::Text as u32 => 1,
                k if k == Kind::Pressable as u32 => 2,
                k if k == Kind::Button as u32 => 3,
                #[cfg(all(exact_native, exact_date_input))]
                k if k == Kind::Date as u32 => 3,
                k if k == Kind::Field as u32 => 4,
                k if k == Kind::Scroll as u32 => 5,
                #[cfg(exact_dynamic_colours)]
                k if k == Kind::Progress as u32 => 10,
                #[cfg(exact_canvas_images)]
                k if k == Kind::Image as u32 => 6,
                #[cfg(exact_vectors)]
                k if k == Kind::Svg as u32 => super::KIND_SVG,
                #[cfg(all(exact_native, exact_native_views))]
                k if k == Kind::NativeView as u32
                    && crate::native_views::live_native_view_payload(&self.snapshot, id)
                        .is_some() =>
                {
                    super::KIND_NATIVE_VIEW
                }
                _ => 0,
            }
        };
        let authored_inert = self.sent_inert.contains(&id);
        debug_assert_eq!(authored_inert, self.snapshot.authored_inert(id));
        let across = feedback.is_some_and(|(_, _, across)| across);
        let windowed =
            cfg!(exact_list_reveals) && feedback.is_some() && self.engine.list_rows(id).is_some();
        let geometry = u8::from(covered || authored_inert)
            | (u8::from(windowed) << 7)
            | (u8::from(across) << 1)
            | (u8::from(n.flags & flag::AUTOFOCUS != 0) << 4);
        (
            SentGeom {
                generation: n.generation,
                wire_kind,
                role,
                wire_flags,
                parent,
                w_bits: n.width.to_bits(),
                h_bits: n.height.to_bits(),
                geometry,
                x_bits: n.x.to_bits(),
                y_bits: n.y.to_bits(),
            },
            valued,
            ax_value,
        )
    }

    /// Release `sent_geom` entries and backing capacity when a whole scene or reset drops it.
    pub(crate) fn clear_sent_geom(&mut self) {
        if self.sent_geom.capacity() > 0 {
            self.sent_geom = std::collections::HashMap::new();
        }
    }

    /// Inspect `rev.nodes` against the pre-apply `self.snapshot` (before `snapshot.apply` mutates
    /// coordinates) to check whether at least one already-sent non-scrolling node actually changed
    /// only `(x, y)` with unchanged size, kind, flags, and generation. Prevents a width/height-only
    /// revision from entering the `sent_geom` population walk when no node moved.
    pub(crate) fn rev_has_pure_position_move(&self, rev: &Revision) -> bool {
        if rev.nodes.is_empty() || !rev.removals.is_empty() {
            return false;
        }
        let mut any_moved = false;
        for next in &rev.nodes {
            let Some(prev_item) = self.snapshot.item(next.node) else {
                return false;
            };
            let prev = &prev_item.node;
            if next.generation != prev.generation
                || next.kind != prev.kind
                || next.flags != prev.flags
                || next.flags & flag::SCROLLS != 0
                || next.width.to_bits() != prev.width.to_bits()
                || next.height.to_bits() != prev.height.to_bits()
                || self.sent_nodes.get(&next.node) != Some(&next.generation)
            {
                return false;
            }
            if next.x.to_bits() != prev.x.to_bits() || next.y.to_bits() != prev.y.to_bits() {
                any_moved = true;
            }
        }
        any_moved
    }

    /// Attempt to encode an incremental revision as a packed `POSN` frame when every
    /// updated node changed only its `(x, y)` coordinates and no tails/metadata/scrollables
    /// need emission. Returns `true` if encoded into `self.delta_buf`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn try_encode_positions_only(
        &mut self,
        revision: u64,
        generation: u32,
        _rev: &Revision,
        roots_changed: bool,
        removed: &[u32],
        renewed: &[u32],
        node_entries: &[(u32, u8)],
        gesture_updates: &[(u32, String)],
        removed_gestures: &[u32],
        rev_has_pos_only_move: bool,
    ) -> bool {
        if !rev_has_pos_only_move
            || roots_changed
            || !removed.is_empty()
            || !renewed.is_empty()
            || node_entries.is_empty()
            || !gesture_updates.is_empty()
            || !removed_gestures.is_empty()
            || !self.gesture_nodes.is_empty()
            || !self.snapshot.entries().is_empty()
            || !self.transport.started.is_empty()
            || !self.transport.aborted.is_empty()
        {
            return false;
        }
        #[cfg(exact_android_open_url)]
        if !self.open_urls.1.is_empty() {
            return false;
        }
        #[cfg(exact_native)]
        if !_rev.transforms.is_empty()
            || !_rev.gestures.is_empty()
            || !_rev.scroll_positions.is_empty()
            || !_rev.snapports.is_empty()
            || !_rev.snapareas.is_empty()
            || !_rev.viewports.is_empty()
            || !_rev.removals.is_empty()
            || !self.snapshot.rows::<exact_scene::Reorder>().is_empty()
        {
            return false;
        }
        #[cfg(all(exact_native, exact_dialogs))]
        if self.dialogs.pending_tail_sync
            || self.dialogs.projection_dirty
            || !self.dialogs.open.is_empty()
            || !self.dialogs.deferred_invokers.is_empty()
        {
            return false;
        }
        #[cfg(any(exact_list_reveals, exact_field_commands))]
        if !self.host_commands.is_empty() {
            return false;
        }
        #[cfg(all(exact_native, exact_android_placement))]
        if !self.snapshot.rows::<exact_scene::ScrollExtent>().is_empty() {
            return false;
        }
        #[cfg(all(exact_native, exact_native_views))]
        if !self.live_native_views.is_empty() || !_rev.native_views.is_empty() {
            return false;
        }
        #[cfg(all(exact_native, exact_video))]
        if !self.live_videos.is_empty() || !_rev.videos.is_empty() {
            return false;
        }
        #[cfg(exact_vectors)]
        if !self.live_vectors.is_empty() || !_rev.vectors.is_empty() {
            return false;
        }
        #[cfg(all(exact_native, exact_gradients))]
        if !_rev.gradients.is_empty() {
            return false;
        }
        #[cfg(all(feature = "tier2-text", exact_tier2_text))]
        if !_rev.glyph_lines.is_empty() {
            return false;
        }

        // Validate every entry is a non-scrolling MASK_GEOM-only update for an already-sent node
        // before lazily building `sent_geom`, so static apps or non-position updates retain zero
        // per-node signatures (`P9`).
        for &(id, mask) in node_entries {
            if mask != MASK_GEOM {
                return false;
            }
            let Some(item) = self.snapshot.item(id) else {
                return false;
            };
            let n = &item.node;
            if n.flags & flag::SCROLLS != 0 || self.sent_nodes.get(&id) != Some(&n.generation) {
                return false;
            }
        }
        if self.sent_geom.is_empty() {
            // First position-only candidate after boot or whole-snapshot reset: build signatures
            // from the current snapshot and let this revision emit normally so the baseline `(x, y)`
            // and non-position fields are recorded against what Kotlin actually received.
            self.populate_sent_geom_from_snapshot();
            return false;
        }

        let mut moved: Vec<(u32, f32, f32)> = Vec::with_capacity(node_entries.len());
        for &(id, _) in node_entries {
            let Some(item) = self.snapshot.item(id) else {
                return false;
            };
            let n = &item.node;
            let Some(&prev) = self.sent_geom.get(&id) else {
                return false;
            };
            let (cur, valued, _) = self.node_sent_geom(id, n, None);
            if valued || !prev.same_non_pos(&cur) {
                return false;
            }
            if prev.x_bits != cur.x_bits || prev.y_bits != cur.y_bits {
                moved.push((id, n.x, n.y));
            }
        }
        for &(id, x, y) in &moved {
            if let Some(prev) = self.sent_geom.get_mut(&id) {
                prev.x_bits = x.to_bits();
                prev.y_bits = y.to_bits();
            }
        }
        self.encode_positions_frame(revision, generation, &moved);
        true
    }

    fn populate_sent_geom_from_snapshot(&mut self) {
        self.sent_geom_walks += 1;
        self.sent_geom.reserve(self.sent_nodes.len());
        for id in self.snapshot.all_reading_order() {
            let Some(item) = self.snapshot.item(id) else {
                continue;
            };
            if self.sent_nodes.get(&id) != Some(&item.node.generation) {
                continue;
            }
            let n = &item.node;
            let feedback = (n.flags & flag::SCROLLS != 0).then(|| {
                self.prev_quiet
                    .get(&id)
                    .copied()
                    .unwrap_or_else(|| self.scroll_feedback(id))
            });
            let (sg, _, _) = self.node_sent_geom(id, n, feedback);
            self.sent_geom.insert(id, sg);
        }
    }

    /// Encode a packed `POSN` frame from `(id, x, y)` entries into `self.delta_buf`.
    /// Header matches the standard 13-byte prefix (`rev: u64, gen: u32, whole: u8 = 2`)
    /// so flight settlement reads `(rev, gen, whole)` uniformly, followed by `POSN_MAGIC`,
    /// `count: u32`, and `count` packed `(id: u32, x: f32, y: f32)` tuples.
    pub(crate) fn encode_positions_frame(
        &mut self,
        revision: u64,
        generation: u32,
        positions: &[(u32, f32, f32)],
    ) {
        let mut buf = std::mem::take(&mut self.delta_buf);
        buf.clear();
        buf.reserve(21 + positions.len() * 12);
        buf.extend_from_slice(&revision.to_le_bytes());
        push_u32(&mut buf, generation);
        buf.push(2); // packed POSN frame tag (not whole)
        push_u32(&mut buf, POSN_MAGIC);
        push_u32(&mut buf, positions.len() as u32);
        for &(id, x, y) in positions {
            push_u32(&mut buf, id);
            push_f32(&mut buf, x);
            push_f32(&mut buf, y);
        }
        self.delta_buf = buf;
    }

    #[doc(hidden)]
    pub fn sent_geom_len_for_test(&self) -> usize {
        self.sent_geom.len()
    }

    #[doc(hidden)]
    pub fn sent_geom_capacity_for_test(&self) -> usize {
        self.sent_geom.capacity()
    }

    #[doc(hidden)]
    pub fn sent_geom_walks_for_test(&self) -> u64 {
        self.sent_geom_walks
    }
}
