//! Scene delta wire encoding for [`Session`].

use exact_scene::{
    flag, ClipRect, Font, Heading, Kind, Label, Paint, Revision, Role, Snapshot, Table, Text,
    TextColour, TextStyle,
};
#[cfg(exact_native)]
use exact_scene::{ButtonFace, Effect, FieldHints, Gesture, ScrollPosition, SnapArea, SnapPort};
#[cfg(exact_canvas_images)]
use exact_scene::{ImageSource, ImageStyle};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[cfg(any(
    exact_dynamic_colours,
    all(exact_native, any(exact_material_backdrop, not(target_os = "android")))
))]
use crate::dynamic_colours;
#[cfg(exact_native)]
use crate::{fields::uses_insets, material};
use crate::{Session, AX_VALUE_MAX, AX_VALUE_TAIL_MAGIC, MAX_SCENE_DEPTH};

pub(crate) use positions::SentGeom;
pub use positions::POSN_MAGIC;

pub(crate) const MASK_GEOM: u8 = 1 << 0;
pub(crate) const KIND_VIDEO: u8 = 7;
#[cfg(exact_vectors)]
pub(crate) const KIND_SVG: u8 = 8;
#[cfg(all(exact_native, exact_native_views))]
pub(crate) const KIND_NATIVE_VIEW: u8 = 9;
pub(crate) const MASK_PAINT: u8 = 1 << 1;
pub(crate) const MASK_TEXT_STYLE: u8 = 1 << 2;
pub(crate) const MASK_CLIP: u8 = 1 << 3;
pub(crate) const MASK_SCROLL: u8 = 1 << 4;
pub(crate) const MASK_CHILDREN: u8 = 1 << 5;
pub(crate) const MASK_TEXT_STR: u8 = 1 << 6;
pub(crate) const MASK_META_STR: u8 = 1 << 7;
pub(crate) const MASK_ALL: u8 = 0xFF;

#[inline]
fn child_authored_inert(
    snapshot: &Snapshot,
    entry_nodes: &BTreeSet<u32>,
    id: u32,
    parent_inert: bool,
) -> bool {
    snapshot.item(id).is_some_and(|item| {
        item.node.flags & flag::AUTHOREDINERT != 0
            || (parent_inert && (!entry_nodes.contains(&id) || snapshot.authored_inert(id)))
    })
}

fn update_inert(sent: &mut BTreeSet<u32>, id: u32, inert: bool) -> bool {
    if inert {
        sent.insert(id)
    } else {
        sent.remove(&id)
    }
}

impl Session {
    fn rebuild_sent_inert(&mut self) {
        self.sent_inert.clear();
        self.sent_entry_nodes.clear();
        if !self.snapshot.has_authored_inert() {
            return;
        }
        for (e, _) in self.snapshot.entries() {
            self.sent_entry_nodes.insert(e.node);
        }
        let mut stack: Vec<(u32, bool)> = self
            .snapshot
            .roots()
            .iter()
            .rev()
            .map(|&id| (id, false))
            .collect();
        while let Some((id, parent_inert)) = stack.pop() {
            let Some(item) = self.snapshot.item(id) else {
                continue;
            };
            let eff =
                child_authored_inert(&self.snapshot, &self.sent_entry_nodes, id, parent_inert);
            if eff {
                self.sent_inert.insert(id);
            }
            for &cid in item.children.iter().rev() {
                stack.push((cid, eff));
            }
        }
    }

    #[inline]
    pub(crate) fn default_on_surface_argb(&self, dark: bool) -> u32 {
        #[cfg(exact_dynamic_colours)]
        if let Some(p) = self.dynamic_colours.palette {
            return p.role(dynamic_colours::MaterialRole::OnSurface, dark);
        }
        if dark {
            0xFFF8FAFC
        } else {
            0xFF0F172A
        }
    }

    #[inline]
    fn placeholder_role_argb(&self, _dark: bool) -> Option<u32> {
        #[cfg(exact_dynamic_colours)]
        if let Some(p) = self.dynamic_colours.palette {
            return Some(p.role(dynamic_colours::MaterialRole::OnSurfaceVariant, _dark));
        }
        None
    }

    // A theme refresh and a full revision use the same scene order and metadata.
    fn whole_entries(&mut self, _gestures: &mut Vec<(u32, String)>) -> Vec<(u32, u8)> {
        self.sent_nodes.clear();
        self.clear_sent_geom();
        self.sent_children.clear();
        self.test_ids.clear();
        self.prev_quiet.clear();
        #[cfg(all(exact_native, exact_scene_admission))]
        self.sent_scopes.clear();
        #[cfg(any(
            exact_dynamic_colours,
            all(exact_native, any(exact_material_backdrop, not(target_os = "android")))
        ))]
        self.dynamic_colours.clear_accent_text();
        self.rebuild_sent_inert();
        let snapshot = &self.snapshot;
        let order = snapshot.all_reading_order();
        let mut node_ids = Vec::with_capacity(order.len());
        for id in order {
            node_ids.push((id, MASK_ALL));
            #[cfg(exact_native)]
            if let Some((_, spec)) = snapshot.row::<Gesture>(id) {
                if !spec.is_empty() {
                    _gestures.push((id, spec.clone()));
                }
            }
            #[cfg(all(exact_native, exact_scene_admission))]
            material::record_whole_scope(snapshot, id, &mut self.sent_scopes);
            #[cfg(any(
                exact_dynamic_colours,
                all(exact_native, any(exact_material_backdrop, not(target_os = "android")))
            ))]
            dynamic_colours::update_surface_chain(snapshot, id, &mut self.dynamic_colours);
        }
        node_ids
    }

    pub(crate) fn encode_whole_from_snapshot(&mut self, rev: u64, generation: u32) {
        self.cover_roots = self.snapshot.cover_roots().collect();
        let mut gestures = Vec::new();
        let ids = self.whole_entries(&mut gestures);
        #[cfg(all(exact_native, exact_dialogs))]
        let _ = self.dialogs.update_hidden_roots(&self.snapshot, None, true);
        self.encode_nodes(rev, generation, true, None, &[], &[], &ids, &gestures, &[]);
    }

    pub(crate) fn encode_tail_only(&mut self, revision: u64, generation: u32) {
        self.encode_nodes(revision, generation, false, None, &[], &[], &[], &[], &[]);
    }

    fn scroll_feedback(&self, id: u32) -> (f32, f32, bool) {
        if let Some((lo, hi)) = self.quiet_interval(id) {
            return (lo, hi, false);
        }
        let across = self.engine().reports_scroll_x(id);
        (f32::INFINITY, f32::NEG_INFINITY, across)
    }

    pub(crate) fn encode_delta_with_ids(
        &mut self,
        rev: &Revision,
        renewed: &[u32],
        renamed: &[u32],
        force_whole: bool,
        rev_has_pos_only_move: bool,
    ) {
        let whole = rev.header.whole != 0 || force_whole;
        let removed: Vec<u32> = rev
            .removals
            .iter()
            .filter(|r| r.table == Table::Node as u32)
            .map(|r| r.key as u32)
            .collect();
        let mut inert_toggled: BTreeMap<u32, bool> = BTreeMap::new();
        #[cfg(all(exact_native, exact_scene_admission))]
        let had_sent_scopes = !whole && !self.sent_scopes.is_empty();
        let mut gesture_updates = Vec::new();
        let mut node_entries = Vec::new();
        if whole {
            node_entries = self.whole_entries(&mut gesture_updates);
        } else {
            let was_inert = !self.sent_inert.is_empty();
            for &id in &removed {
                self.sent_nodes.remove(&id);
                self.sent_geom.remove(&id);
                self.test_ids.remove(&id);
                self.sent_children.remove(&id);
                // A same-ID replacement needs the old inert and scope state of its subtree.
                if self.snapshot.item(id).is_none() {
                    self.sent_inert.remove(&id);
                    self.sent_entry_nodes.remove(&id);
                    #[cfg(all(exact_native, exact_scene_admission))]
                    self.sent_scopes.remove(&id);
                }
                self.prev_quiet.remove(&id);
            }
            for n in &rev.nodes {
                if n.flags & flag::SCROLLS != 0 {
                    self.prev_quiet.entry(n.node).or_default();
                } else {
                    self.prev_quiet.remove(&n.node);
                }
            }
            let inert_active = self.snapshot.has_authored_inert() || was_inert;
            if inert_active {
                let mut record_inert = |id| {
                    let inert = self.snapshot.authored_inert(id);
                    if update_inert(&mut self.sent_inert, id, inert) {
                        inert_toggled.insert(id, inert);
                    }
                };
                let entries_touched = !rev.entries.is_empty()
                    || rev.removals.iter().any(|r| r.table == Table::Entry as u32);
                if entries_touched || !was_inert {
                    let cur_entries: BTreeSet<u32> = self
                        .snapshot
                        .entries()
                        .into_iter()
                        .map(|(e, _)| e.node)
                        .collect();
                    if was_inert {
                        for &id in self.sent_entry_nodes.union(&cur_entries) {
                            if self.snapshot.item(id).is_some() {
                                record_inert(id);
                            }
                        }
                    }
                    self.sent_entry_nodes = cur_entries;
                }
                // `Snapshot::apply` requires every reparented node to carry a record in `rev.nodes`
                // (`E17`), so checking `rev.nodes` catches both flag toggles and moved subtrees.
                for n in &rev.nodes {
                    record_inert(n.node);
                }
            }
        }

        let covered = self.snapshot.cover_roots().collect();
        #[cfg(all(exact_native, exact_dialogs))]
        let flipped_dialogs = self
            .dialogs
            .update_hidden_roots(&self.snapshot, Some(rev), whole);
        let snapshot = &self.snapshot;
        let mut masks: HashMap<u32, u8> = HashMap::with_capacity(rev.nodes.len() + 16);
        let mut order: Vec<u32> = Vec::with_capacity(rev.nodes.len() + 16);
        let mut add_mask = |id: u32, bit: u8| {
            let Some(_item) = snapshot.item(id) else {
                return;
            };
            let entry = masks.entry(id).or_insert_with(|| {
                order.push(id);
                0
            });
            *entry |= bit;
            // Geometry carries the button role and state. The radio radius also follows its size.
            #[cfg(exact_native)]
            if crate::core_engine::CHOICES
                && bit & MASK_GEOM != 0
                && _item.node.kind == Kind::Button as u32
            {
                *entry |= MASK_PAINT;
            }
            // Each calendar button caption combines the ISO value and current bounds.
            #[cfg(all(exact_native, exact_date_input))]
            if _item.node.kind == Kind::Date as u32 && bit & (MASK_TEXT_STR | MASK_META_STR) != 0 {
                *entry |= MASK_META_STR | MASK_TEXT_STR;
            }
        };

        if !whole {
            for &id in self.cover_roots.symmetric_difference(&covered) {
                add_mask(id, MASK_GEOM);
            }
            #[cfg(all(exact_native, exact_native_views))]
            if (!self.live_native_views.is_empty()
                || !rev.native_views.is_empty()
                || rev.nodes.iter().any(|n| n.kind == Kind::NativeView as u32))
                && (self.cover_roots != covered
                    || !inert_toggled.is_empty()
                    || crate::native_views::rev_touches_native_view_paths(
                        snapshot,
                        &self.live_native_views,
                        &self.live_native_view_flags,
                        rev,
                    ))
            {
                for id in crate::native_views::collect_native_view_flag_updates(
                    snapshot,
                    &covered,
                    Some(rev),
                    &self.live_native_views,
                    &self.live_native_view_flags,
                ) {
                    add_mask(id, MASK_GEOM);
                }
            }
            #[cfg(all(exact_native, exact_dialogs))]
            for id in flipped_dialogs {
                add_mask(id, MASK_GEOM);
            }
            for &id in renewed {
                add_mask(id, MASK_ALL);
            }
            for &id in renamed {
                add_mask(id, MASK_META_STR);
            }
            // Only re-encode scrollables whose descendants changed, after removals, or when quiet
            // intervals shifted; avoids walking unchanged subtrees on unrelated single-node edits.
            let mut touched_scrolls: BTreeSet<u32> = BTreeSet::new();
            if removed.is_empty() {
                for n in &rev.nodes {
                    let mut cur = n.node;
                    for _ in 0..MAX_SCENE_DEPTH {
                        if let Some(item) = snapshot.item(cur) {
                            if item.node.flags & flag::SCROLLS != 0 {
                                touched_scrolls.insert(cur);
                            }
                        }
                        match snapshot.parent(cur) {
                            Some(parent) if parent != 0 => cur = parent,
                            _ => break,
                        }
                    }
                }
            }
            touched_scrolls.extend(rev.scroll_extents.iter().map(|row| row.node));
            let mut feedback = std::mem::take(&mut self.prev_quiet);
            for (&id, previous) in &mut feedback {
                let current = self.scroll_feedback(id);
                if previous.2 != current.2 {
                    add_mask(id, MASK_GEOM);
                }
                if !removed.is_empty() || *previous != current || touched_scrolls.contains(&id) {
                    add_mask(id, MASK_SCROLL);
                }
                *previous = current;
            }
            self.prev_quiet = feedback;
            for n in &rev.nodes {
                add_mask(n.node, MASK_GEOM | MASK_CHILDREN);
                #[cfg(all(exact_native, exact_dynamic_colours))]
                if n.kind == Kind::Button as u32 && snapshot.row::<ButtonFace>(n.node).is_some() {
                    add_mask(n.node, MASK_PAINT | MASK_TEXT_STYLE);
                }
            }
            if !inert_toggled.is_empty() {
                let mut visited: BTreeSet<u32> = inert_toggled.keys().copied().collect();
                for (&root, &root_inert) in &inert_toggled {
                    add_mask(root, MASK_GEOM);
                    let mut stack = vec![(root, root_inert)];
                    while let Some((cur, cur_inert)) = stack.pop() {
                        if let Some(item) = snapshot.item(cur) {
                            for &cid in &item.children {
                                if !visited.insert(cid) {
                                    continue;
                                }
                                let cid_inert = child_authored_inert(
                                    snapshot,
                                    &self.sent_entry_nodes,
                                    cid,
                                    cur_inert,
                                );
                                if update_inert(&mut self.sent_inert, cid, cid_inert) {
                                    add_mask(cid, MASK_GEOM);
                                    stack.push((cid, cid_inert));
                                }
                            }
                        }
                    }
                }
            }
            if self.sent_inert.is_empty() && !snapshot.has_authored_inert() {
                self.sent_entry_nodes.clear();
            }
            macro_rules! mark_rows {
                ($table:ident, $mask:expr) => {
                    for row in &rev.$table {
                        add_mask(row.node, $mask);
                    }
                };
            }
            #[cfg(exact_native)]
            mark_rows!(scroll_positions, MASK_GEOM);
            #[cfg(exact_native)]
            if crate::core_engine::SNAP {
                mark_rows!(snapports, MASK_GEOM);
                mark_rows!(snapareas, MASK_GEOM);
            }
            mark_rows!(roles, MASK_GEOM);
            #[cfg(exact_native)]
            if crate::core_engine::TABS {
                #[cfg(feature = "material-tabs")]
                material::tab_changes(rev, snapshot, &mut add_mask);
                mark_rows!(tab_bar_items, MASK_PAINT);
            }
            #[cfg(all(exact_native, any(feature = "status-bar", not(target_os = "android"))))]
            mark_rows!(system_bars, MASK_META_STR);
            #[cfg(all(exact_native, any(feature = "box-shadows", not(target_os = "android"))))]
            mark_rows!(shadows, MASK_META_STR);
            mark_rows!(paints, MASK_PAINT);
            mark_rows!(colours, MASK_TEXT_STYLE);
            mark_rows!(fonts, MASK_TEXT_STYLE);
            mark_rows!(headings, MASK_TEXT_STYLE);
            mark_rows!(typography, MASK_TEXT_STYLE);
            #[cfg(exact_native)]
            mark_rows!(effects, MASK_TEXT_STYLE);
            #[cfg(exact_native)]
            mark_rows!(materials, MASK_PAINT);
            #[cfg(exact_native)]
            mark_rows!(button_faces, MASK_PAINT | MASK_META_STR | MASK_TEXT_STYLE);
            #[cfg(all(exact_native, exact_scene_admission))]
            let track_scopes =
                had_sent_scopes || !self.sent_scopes.is_empty() || !rev.scopes.is_empty();
            #[cfg(not(all(exact_native, exact_scene_admission)))]
            let track_scopes = false;
            #[cfg(any(
                exact_dynamic_colours,
                all(exact_native, any(exact_material_backdrop, not(target_os = "android")))
            ))]
            let has_surface = !self.dynamic_colours.accent_text_nodes.is_empty();
            #[cfg(not(any(
                exact_dynamic_colours,
                all(exact_native, any(exact_material_backdrop, not(target_os = "android")))
            )))]
            let has_surface = false;
            let _reparented_roots = {
                let mut moved: Vec<u32> = Vec::new();
                if !self.sent_nodes.is_empty() && (track_scopes || has_surface) {
                    // Treat the root list as the children of a virtual parent.
                    let mut collect_moved = |prev: &[u32], next: &[u32]| {
                        if prev == next {
                            return;
                        }
                        let prior: Option<std::collections::HashSet<u32>> =
                            (prev.len() > 8).then(|| prev.iter().copied().collect());
                        for &id in next {
                            let retained = match &prior {
                                Some(set) => set.contains(&id),
                                None => prev.contains(&id),
                            };
                            if !retained
                                && snapshot.item(id).is_some_and(|item| {
                                    self.sent_nodes.get(&id) == Some(&item.node.generation)
                                })
                            {
                                moved.push(id);
                            }
                        }
                    };
                    let root_count = (rev.header.roots as usize).min(rev.children.len());
                    collect_moved(&self.roots, &rev.children[..root_count]);
                    for n in &rev.nodes {
                        if let Some(item) = snapshot.item(n.node) {
                            let prev = self.sent_children.get(&n.node).map(Vec::as_slice);
                            collect_moved(prev.unwrap_or_default(), &item.children);
                        }
                    }
                }
                moved
            };
            #[cfg(not(all(exact_native, exact_scene_admission)))]
            let _scope_changed: [u32; 0] = [];
            #[cfg(all(exact_native, exact_scene_admission))]
            let _scope_changed = {
                let scope_reparent = if track_scopes {
                    _reparented_roots.as_slice()
                } else {
                    &[]
                };
                let inv = material::collect_scope_invalidations(
                    snapshot,
                    rev,
                    scope_reparent,
                    &mut self.sent_scopes,
                );
                #[cfg(exact_caret_color)]
                for id in inv.caret {
                    add_mask(id, MASK_META_STR);
                }
                for &id in &inv.scheme {
                    add_mask(id, MASK_PAINT | MASK_TEXT_STYLE | MASK_META_STR);
                }
                #[cfg(exact_dynamic_colours)]
                for &id in &inv.accent {
                    add_mask(id, MASK_PAINT | MASK_TEXT_STYLE);
                }
                let scheme = inv.scheme;
                #[cfg(exact_dynamic_colours)]
                let scheme = scheme.into_iter().chain(inv.accent);
                scheme
            };
            #[cfg(any(
                exact_dynamic_colours,
                all(exact_native, any(exact_material_backdrop, not(target_os = "android")))
            ))]
            for (id, mask) in dynamic_colours::collect_role_invalidations(
                snapshot,
                rev,
                _scope_changed,
                &_reparented_roots,
                &mut self.dynamic_colours,
            ) {
                add_mask(id, mask);
            }
            #[cfg(exact_canvas_images)]
            mark_rows!(images, MASK_META_STR | MASK_TEXT_STYLE);
            #[cfg(all(exact_native, exact_date_input))]
            for row in &rev.form_controls {
                if crate::fields::is_date(snapshot, row.node) {
                    add_mask(row.node, MASK_META_STR);
                }
            }
            mark_rows!(clips, MASK_CLIP);
            mark_rows!(texts, MASK_TEXT_STR);
            mark_rows!(labels, MASK_META_STR);
            #[cfg(exact_native)]
            mark_rows!(fields, MASK_META_STR);
            #[cfg(exact_native)]
            for row in &rev.field_insets {
                if uses_insets(snapshot, row.node) {
                    add_mask(row.node, MASK_META_STR);
                }
            }
            #[cfg(exact_canvas_images)]
            mark_rows!(imagery, MASK_TEXT_STYLE);
            #[cfg(any(exact_android_child_order, not(target_os = "android")))]
            children::restack(snapshot, rev, &mut self.sent_children, &mut add_mask);
            for r in &rev.removals {
                let id = r.key as u32;
                let bit = match Table::of(r.table) {
                    Some(Table::Authored) => MASK_GEOM,
                    #[cfg(all(exact_native, feature = "material-tabs"))]
                    Some(Table::TabBar) if crate::core_engine::TABS => MASK_GEOM,
                    #[cfg(exact_native)]
                    Some(Table::TabBarItem) if crate::core_engine::TABS => MASK_PAINT,
                    #[cfg(exact_native)]
                    Some(Table::ScrollPosition) => MASK_GEOM,
                    Some(Table::ScrollExtent) if self.prev_quiet.contains_key(&id) => MASK_SCROLL,
                    #[cfg(exact_native)]
                    Some(Table::SnapPort | Table::SnapArea) if crate::core_engine::SNAP => {
                        MASK_GEOM
                    }
                    #[cfg(all(
                        exact_native,
                        any(feature = "status-bar", not(target_os = "android"))
                    ))]
                    Some(Table::SystemBars) => MASK_META_STR,
                    #[cfg(all(
                        exact_native,
                        any(feature = "box-shadows", not(target_os = "android"))
                    ))]
                    Some(Table::BoxShadow) => MASK_META_STR,
                    Some(Table::Paint) => MASK_PAINT,
                    Some(Table::TextColour | Table::Font | Table::Heading | Table::TextStyle) => {
                        MASK_TEXT_STYLE
                    }
                    #[cfg(exact_native)]
                    Some(Table::Effect) => MASK_TEXT_STYLE,
                    #[cfg(exact_native)]
                    Some(Table::Material) => MASK_PAINT,
                    #[cfg(exact_native)]
                    Some(Table::ButtonFace) => MASK_PAINT | MASK_META_STR | MASK_TEXT_STYLE,
                    #[cfg(exact_dynamic_colours)]
                    Some(Table::ColourRoles) => MASK_PAINT | MASK_TEXT_STYLE,
                    #[cfg(exact_canvas_images)]
                    Some(Table::ImageStyle) => MASK_TEXT_STYLE,
                    Some(Table::ClipRect) => MASK_CLIP,
                    Some(Table::Text) => MASK_TEXT_STR,
                    Some(Table::Label) => MASK_META_STR,
                    #[cfg(exact_native)]
                    Some(Table::FieldHints) => MASK_META_STR,
                    #[cfg(exact_native)]
                    Some(Table::FieldInsets) if uses_insets(snapshot, id) => MASK_META_STR,
                    #[cfg(all(exact_native, exact_date_input))]
                    Some(Table::FormControl) => MASK_META_STR,
                    #[cfg(exact_canvas_images)]
                    Some(Table::ImageSource) => MASK_META_STR | MASK_TEXT_STYLE,
                    _ => continue,
                };
                add_mask(id, bit);
            }
        }
        self.cover_roots = covered;

        let root_count = (rev.header.roots as usize).min(rev.children.len());
        let next_roots = &rev.children[..root_count];
        let roots_changed = self.roots.as_slice() != next_roots;
        if roots_changed {
            self.roots.clear();
            self.roots.extend_from_slice(next_roots);
        }

        if !whole {
            node_entries.reserve(order.len());
            #[cfg(test)]
            let force_full = self.seed_force_full_delta;
            #[cfg(not(test))]
            let force_full = false;
            for id in order {
                let Some(item) = self.snapshot.item(id) else {
                    continue;
                };
                let mut mask = masks.get(&id).copied().unwrap_or(0);
                let is_new = self.sent_nodes.get(&id) != Some(&item.node.generation);
                if force_full || is_new {
                    mask = MASK_ALL;
                } else {
                    if mask & MASK_CHILDREN != 0
                        && self.sent_children.get(&id).map(Vec::as_slice)
                            == Some(item.children.as_slice())
                    {
                        mask &= !MASK_CHILDREN;
                    }
                    if item.node.flags & flag::SCROLLS != 0 {
                        mask |= MASK_SCROLL;
                    }
                    #[cfg(exact_native)]
                    if (mask & MASK_GEOM) != 0
                        && self
                            .snapshot
                            .row::<ButtonFace>(id)
                            .is_some_and(|(face, _)| {
                                (face.corner_style == 5
                                    || cfg!(exact_dynamic_colours)
                                        && matches!(face.style, 2..=4 | 6..=8))
                                    && (face.flags & (1 << 5)) == 0
                            })
                    {
                        mask |= MASK_PAINT;
                    }
                }
                if mask != 0 {
                    node_entries.push((id, mask));
                }
            }
        }

        #[allow(unused_mut)]
        let mut removed_gestures: Vec<u32> = Vec::new();
        #[cfg(exact_native)]
        if !whole {
            let mut g_seen: BTreeSet<u32> = BTreeSet::new();
            for row in &rev.gestures {
                if g_seen.insert(row.node) {
                    if let Some((_, spec)) = self.snapshot.row::<Gesture>(row.node) {
                        gesture_updates.push((row.node, spec.clone()));
                    }
                }
            }
            for &(id, mask) in &node_entries {
                if mask == MASK_ALL && g_seen.insert(id) {
                    if let Some((_, spec)) = self.snapshot.row::<Gesture>(id) {
                        if !spec.is_empty() {
                            gesture_updates.push((id, spec.clone()));
                        }
                    }
                }
            }
            for r in &rev.removals {
                if r.table == Table::Gesture as u32 {
                    let id = r.key as u32;
                    if self.snapshot.row::<Gesture>(id).is_none() {
                        removed_gestures.push(id);
                    }
                }
            }
        }

        #[cfg(test)]
        let force_full = self.seed_force_full_delta;
        #[cfg(not(test))]
        let force_full = false;
        if !whole
            && !force_full
            && self.try_encode_positions_only(
                rev.header.revision,
                rev.header.generation,
                rev,
                roots_changed,
                &removed,
                renewed,
                &node_entries,
                &gesture_updates,
                &removed_gestures,
                rev_has_pos_only_move,
            )
        {
            return;
        }

        self.encode_nodes(
            rev.header.revision,
            rev.header.generation,
            whole,
            Some(rev),
            &removed,
            renewed,
            &node_entries,
            &gesture_updates,
            &removed_gestures,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_nodes(
        &mut self,
        revision: u64,
        generation: u32,
        whole: bool,
        _rev: Option<&Revision>,
        removed: &[u32],
        renewed: &[u32],
        node_entries: &[(u32, u8)],
        gesture_updates: &[(u32, String)],
        removed_gestures: &[u32],
    ) {
        let host_dark = self.dark;
        #[cfg(test)]
        let ignore_colour_scope = self.seed_ignore_colour_scope;
        #[cfg(not(test))]
        let ignore_colour_scope = false;
        let mut buf = std::mem::take(&mut self.delta_buf);
        buf.clear();
        buf.extend_from_slice(&revision.to_le_bytes());
        push_u32(&mut buf, generation);
        buf.push(u8::from(whole));

        push_ids(&mut buf, &self.roots);
        push_ids(&mut buf, removed);
        push_ids(&mut buf, renewed);

        push_u32(&mut buf, node_entries.len() as u32);
        #[cfg(all(exact_native, any(exact_material_backdrop, not(target_os = "android"))))]
        let mut backdrops = Vec::new();
        let mut valued_entries = Vec::new();
        for &(id, mask) in node_entries {
            let Some(item) = self.snapshot.item(id) else {
                continue;
            };
            let n = &item.node;
            self.sent_nodes.insert(id, n.generation);
            if mask & MASK_CHILDREN != 0 {
                self.sent_children.insert(id, item.children.clone());
            }

            if whole && n.flags & flag::SCROLLS != 0 {
                self.prev_quiet.insert(id, self.scroll_feedback(id));
            }
            let feedback = (n.flags & flag::SCROLLS != 0).then(|| {
                let prior = self.prev_quiet.get(&id).copied();
                prior.unwrap_or_else(|| self.scroll_feedback(id))
            });
            push_u32(&mut buf, id);
            buf.push(mask);
            let dark = if mask & (MASK_PAINT | MASK_TEXT_STYLE | MASK_META_STR) != 0 {
                #[cfg(exact_native)]
                {
                    material::effective_dark(&self.snapshot, id, host_dark, ignore_colour_scope)
                }
                #[cfg(not(exact_native))]
                {
                    let _ = ignore_colour_scope;
                    host_dark
                }
            } else {
                host_dark
            };

            let shade = |light, night| if dark { night } else { light };
            let bare = n.flags & flag::FIELDBARE != 0;
            if mask & MASK_GEOM != 0 {
                let (sg, valued, ax_value) = self.node_sent_geom(id, n, feedback);
                push_u32(&mut buf, sg.generation);
                buf.push(sg.wire_kind);
                buf.push(sg.role);
                push_u32(&mut buf, sg.wire_flags);
                push_u32(&mut buf, sg.parent);
                push_floats(&mut buf, [n.x, n.y, n.width, n.height]);
                #[cfg(exact_native)]
                let flags_at = buf.len();
                buf.push(sg.geometry);
                if !self.sent_geom.is_empty() {
                    self.sent_geom.insert(id, sg);
                }
                #[cfg(exact_native)]
                if let Some((request, _)) =
                    feedback.and_then(|_| self.snapshot.row::<ScrollPosition>(id))
                {
                    buf[flags_at] |= (request.axes as u8) << 2;
                    if request.axes & 1 != 0 {
                        push_f32(&mut buf, request.left);
                    }
                    if request.axes & 2 != 0 {
                        push_f32(&mut buf, request.top);
                    }
                }
                #[cfg(exact_native)]
                if crate::core_engine::SNAP {
                    if let Some((p, _)) = self.snapshot.row::<SnapPort>(id) {
                        buf[flags_at] |= 1 << 5;
                        buf.extend([p.axes as u8, p.mandatory as u8]);
                        push_floats(
                            &mut buf,
                            [
                                p.padding_top,
                                p.padding_right,
                                p.padding_bottom,
                                p.padding_left,
                            ],
                        );
                    }
                    if let Some((a, _)) = self.snapshot.row::<SnapArea>(id) {
                        buf[flags_at] |= 1 << 6;
                        push_u32(&mut buf, a.owner);
                        buf.extend([a.x_align as u8, a.y_align as u8, a.stop_always as u8]);
                        push_floats(&mut buf, [a.x, a.y, a.width, a.height]);
                    }
                }
                if valued {
                    valued_entries.push([id, ax_value.min(AX_VALUE_MAX)]);
                }
            }

            if mask & MASK_PAINT != 0 {
                let p = self
                    .snapshot
                    .row::<Paint>(id)
                    .map_or_else(Paint::default, |(p, _)| *p);
                let mut bg = shade(p.background_light, p.background_dark);
                #[allow(unused_mut)]
                let mut widths = [p.top, p.right, p.bottom, p.left];
                #[allow(unused_mut)]
                let mut borders = [
                    shade(p.top_light, p.top_dark),
                    shade(p.right_light, p.right_dark),
                    shade(p.bottom_light, p.bottom_dark),
                    shade(p.left_light, p.left_dark),
                ];
                #[allow(unused_mut)]
                let mut corners = [
                    p.top_left_x,
                    p.top_right_x,
                    p.bottom_right_x,
                    p.bottom_left_x,
                ];
                #[cfg(exact_dynamic_colours)]
                {
                    let mut channels = dynamic_colours::PaintChannels { bg, borders };
                    dynamic_colours::apply_paint_roles(
                        &self.snapshot,
                        id,
                        dark,
                        host_dark,
                        self.dynamic_colours.palette.as_ref(),
                        &mut channels,
                    );
                    bg = channels.bg;
                    borders = channels.borders;
                }
                #[cfg(exact_native)]
                let _blur = material::apply_paint_fallbacks(
                    &self.snapshot,
                    id,
                    n,
                    dark,
                    &mut bg,
                    &mut widths,
                    &mut borders,
                    &mut corners,
                );
                if (bg & 0xFF) == 0 && !bare && crate::fields::field_surface(n.kind) {
                    #[cfg(exact_dynamic_colours)]
                    let fallback = self.dynamic_colours.palette.map(|p| {
                        dynamic_colours::argb_to_rgba(
                            p.role(dynamic_colours::MaterialRole::SurfaceContainerHighest, dark),
                        )
                    });
                    #[cfg(not(exact_dynamic_colours))]
                    let fallback: Option<u32> = None;
                    bg = fallback.unwrap_or(if dark { 0x1E29_3BFF } else { 0xF1F5_F9FF });
                }
                #[cfg(exact_native)]
                if crate::core_engine::CHOICES {
                    self.apply_choice_paint(
                        n,
                        dark,
                        &mut bg,
                        &mut corners,
                        &mut widths[2],
                        &mut borders[2],
                    );
                }
                #[cfg(all(exact_native, any(exact_material_backdrop, not(target_os = "android"))))]
                if _blur > 0.0 && (1..255).contains(&(bg & 0xff)) {
                    let solid = self.glass_surface(id, dark, host_dark);
                    backdrops.push([id, _blur.to_bits(), solid]);
                }
                push_u32(&mut buf, rgba_to_argb(bg));
                push_floats(&mut buf, widths);
                for color in borders {
                    push_u32(&mut buf, rgba_to_argb(color));
                }
                push_floats(&mut buf, corners);
            }

            if mask & MASK_TEXT_STYLE != 0 {
                #[cfg(exact_canvas_images)]
                let (is_symbol, is_raster_image) = if n.kind == Kind::Image as u32 {
                    let sym = self
                        .snapshot
                        .row::<ImageSource>(id)
                        .is_some_and(|(src, _)| src.kind == 2);
                    (sym, !sym)
                } else {
                    (false, false)
                };
                #[cfg(not(exact_canvas_images))]
                let (_is_symbol, is_raster_image) = (false, false);
                #[cfg(all(not(exact_canvas_images), exact_dynamic_colours))]
                let is_symbol = _is_symbol;
                let mut text_color_opt = if !is_raster_image {
                    self.snapshot
                        .row::<TextColour>(id)
                        .map(|(c, _)| rgba_to_argb(shade(c.light, c.dark)))
                } else {
                    None
                };
                let heading = self.snapshot.row::<Heading>(id).map(|(h, _)| h);
                let font = self.snapshot.row::<Font>(id).map(|(f, _)| f.size);
                let font_size = font.or_else(|| heading.map(|h| h.size)).unwrap_or_default();
                let mut font_weight = heading.map_or(400, |h| h.weight as u16);
                let mut text_align = 0u8;
                #[allow(unused_mut)]
                let mut text_flags = 0u8;
                #[allow(unused_mut)]
                let mut opacity = 1.0f32;
                #[allow(unused_mut)]
                let (mut line_height, mut font_family, mut spacing, mut max_lines) = (0., 0, 0., 0);
                #[cfg(exact_canvas_images)]
                let object_fit = self.snapshot.row::<ImageStyle>(id).map_or(0u8, |(s, _)| {
                    if s.tint != 0 {
                        text_color_opt = Some(rgba_to_argb(shade(s.light, s.dark)));
                    }
                    s.fit.saturating_sub(1) as u8
                });
                #[cfg(exact_dynamic_colours)]
                dynamic_colours::apply_text_roles(
                    &self.snapshot,
                    id,
                    dark,
                    host_dark,
                    self.dynamic_colours.palette.as_ref(),
                    is_symbol,
                    &mut text_color_opt,
                );
                #[cfg(exact_dynamic_colours)]
                let caption = (is_symbol || n.kind == Kind::Text as u32)
                    && self
                        .snapshot
                        .parent(id)
                        .and_then(|pid| self.snapshot.item(pid))
                        .is_some_and(|item| item.node.kind == Kind::Button as u32);
                #[cfg(not(exact_dynamic_colours))]
                let caption = false;
                #[cfg(exact_canvas_images)]
                if !caption && text_color_opt.is_none() && is_symbol {
                    text_color_opt = Some(self.default_on_surface_argb(dark));
                }
                #[cfg(not(exact_canvas_images))]
                let object_fit = 0u8;

                if let Some((ts, _)) = self.snapshot.row::<TextStyle>(id) {
                    if ts.weight != 0 {
                        font_weight = ts.weight as u16;
                    }
                    // EditText distinguishes explicit left from the paragraph's leading edge.
                    text_align = match ts.alignment {
                        1 if !cfg!(exact_text_root) && n.kind == Kind::Field as u32 => 3,
                        2 => 1,
                        3 | 6 => 2,
                        _ => 0,
                    };
                    #[cfg(exact_typography)]
                    {
                        if ts.line_height_set != 0 {
                            line_height = ts.line_height;
                        }
                        text_flags = (ts.numeric & 1) as u8 | (u8::from(ts.slant != 0) << 1);
                        if cfg!(exact_text_decoration) {
                            text_flags |= ((ts.decoration & 3) as u8) << 2;
                        }
                        max_lines = crate::measure::line_limit(ts.whitespace, ts.clamp);
                        // Bit 7 without bit 6 announces a multiline limit after font_family.
                        text_flags |= match max_lines {
                            0 => 0,
                            1 if ts.clamp != 1 && ts.overflow == 0 => 0x40,
                            1 => 0xc0,
                            _ => 0x80,
                        };
                        spacing = ts.spacing;
                        font_family = ts.family.min(u32::from(u16::MAX)) as u16;
                    }
                }
                #[cfg(exact_native)]
                if let Some((ef, _)) = self.snapshot.row::<Effect>(id) {
                    opacity = ef.opacity;
                    if ef.interactive == 0 {
                        text_flags |= 1 << 5;
                    }
                }
                if !caption
                    && text_color_opt.is_none()
                    && (n.kind == Kind::Text as u32
                        || crate::fields::field_surface(n.kind)
                        || cfg!(exact_dynamic_colours) && n.kind == Kind::Button as u32)
                {
                    text_color_opt = Some(self.default_on_surface_argb(dark));
                }
                let has_text_color = u8::from(text_color_opt.is_some());

                push_u32(&mut buf, text_color_opt.unwrap_or(0));
                push_f32(&mut buf, font_size);
                push_u16(&mut buf, font_weight);
                push_f32(&mut buf, line_height);
                // The alignment byte announces an optional spacing after the line limit.
                buf.push(text_align | (u8::from(spacing != 0.) << 7));
                // Bits 2 and 3 carry underline and line-through.
                buf.push(text_flags | (has_text_color << 4));
                push_f32(&mut buf, opacity);
                buf.push(object_fit);
                push_u16(&mut buf, font_family);
                if max_lines > 1 {
                    push_u32(&mut buf, max_lines);
                }
                if spacing != 0. {
                    push_f32(&mut buf, spacing);
                }
            }

            if mask & MASK_CLIP != 0 {
                let clip = self.snapshot.row::<ClipRect>(id);
                buf.push(u8::from(clip.is_some()));
                push_floats(
                    &mut buf,
                    clip.map_or([0.; 4], |(c, _)| [c.x, c.y, c.width, c.height]),
                );
            }

            if mask & MASK_SCROLL != 0 {
                let scroll = if let Some((lo, hi, _)) = feedback {
                    let (ew, eh) = scroll_extent(&self.snapshot, item);
                    [ew.max(n.width), eh.max(n.height), lo, hi]
                } else {
                    [0.0, 0.0, f32::INFINITY, f32::NEG_INFINITY]
                };
                push_floats(&mut buf, scroll);
            }

            if mask & MASK_CHILDREN != 0 {
                #[cfg(any(exact_android_child_order, not(target_os = "android")))]
                children::encode(&mut buf, &self.snapshot, &item.children);
                #[cfg(all(target_os = "android", not(exact_android_child_order)))]
                push_ids(&mut buf, &item.children);
            }

            if mask & MASK_TEXT_STR != 0 {
                push_row_str(&mut buf, self.snapshot.row::<Text>(id));
            }

            if mask & MASK_META_STR != 0 {
                push_row_str(&mut buf, self.snapshot.row::<Label>(id));
                let name = self.engine.test_identifier(id);
                push_str(&mut buf, name.unwrap_or_default());
                if let Some(name) = name {
                    self.test_ids.insert(id, name.to_owned());
                } else {
                    self.test_ids.remove(&id);
                }
                #[cfg(exact_canvas_images)]
                let image_url = match self.snapshot.row::<ImageSource>(id) {
                    Some((src, s)) if src.kind == 2 => crate::symbols::encode_symbol(s)
                        .unwrap_or_else(|| format!("symbol:{s}"))
                        .into(),
                    // Only resolved symbols use the vector prefix. Escape a leading
                    // colon too so distinct invalid sources stay distinct.
                    Some((_, s))
                        if s.starts_with(crate::symbols::VECTOR_PREFIX) || s.starts_with(':') =>
                    {
                        format!(":{s}").into()
                    }
                    Some((_, s)) => std::borrow::Cow::Borrowed(s.as_str()),
                    None => "".into(),
                };
                #[cfg(not(exact_canvas_images))]
                let image_url = "";
                push_str(&mut buf, &image_url);
                #[cfg(exact_native)]
                push_row_str(&mut buf, self.snapshot.row::<FieldHints>(id));
                #[cfg(not(exact_native))]
                push_str(&mut buf, "");
                // Optional paint records precede the field tag (0..=7). Missing records
                // clear earlier values, including when only the effective scheme changed.
                #[cfg(all(exact_native, any(feature = "status-bar", not(target_os = "android"))))]
                if let Some((bars, _)) = self.snapshot.row::<exact_scene::SystemBars>(id) {
                    match bars.style {
                        1 => buf.push(0x40 | u8::from(dark)),
                        2 => buf.push(0x41),
                        3 => buf.push(0x40),
                        _ => {}
                    }
                }
                #[cfg(all(exact_native, any(feature = "box-shadows", not(target_os = "android"))))]
                if let Some((_, wire)) = self.snapshot.row::<exact_scene::BoxShadow>(id) {
                    let layers =
                        exact_scene::shadow::decode_base64_wire(wire).expect("scene shadow");
                    if let [layer] = layers.as_slice() {
                        if !layer.inset {
                            let rgba = shade(layer.light_rgba, layer.dark_rgba);
                            buf.push(0x80);
                            push_floats(
                                &mut buf,
                                [layer.offset_x, layer.offset_y, layer.blur, layer.spread],
                            );
                            push_u32(&mut buf, rgba_to_argb(rgba));
                        }
                    }
                }
                crate::fields::encode_field_hints(
                    &mut buf,
                    &self.snapshot,
                    id,
                    dark,
                    false,
                    self.placeholder_role_argb(dark),
                );
            }
        }

        #[cfg(exact_native)]
        encode_motion(
            &mut buf,
            &self.snapshot,
            if whole { None } else { _rev },
            node_entries,
        );
        crate::gestures::encode_gesture_tail(
            &mut buf,
            whole,
            removed,
            gesture_updates,
            removed_gestures,
            &mut self.gesture_nodes,
            &mut self.prev_gesture_styles,
            &self.snapshot,
        );
        #[cfg(any(exact_back_fence, not(target_os = "android")))]
        if !self.snapshot.entries().is_empty() {
            #[cfg(not(exact_native))]
            let selected_orders = self.snapshot_selected_orders.clone();
            #[cfg(exact_native)]
            let selected_orders = None;
            let mut entry_rows = crate::entries_delta::extract_entries_with(
                &self.snapshot,
                &self.snapshot_col_rects,
                selected_orders,
                self.snapshot_back_top,
            );
            #[cfg(all(exact_native, exact_dialogs))]
            for r in &mut entry_rows {
                if r.node_id != 0 && self.dialogs.hidden_roots.contains(&r.node_id) {
                    r.is_back_top = false;
                }
            }
            #[cfg(exact_native)]
            if let Some(top) = entry_rows.iter_mut().find(|r| r.is_back_top) {
                top.back_guarded = self.snapshot_back_guarded;
            }
            #[cfg(exact_native)]
            let tabbed = self
                .snapshot
                .entries()
                .iter()
                .any(|(e, _)| e.stack().is_some());
            #[cfg(not(exact_native))]
            let tabbed = self.snapshot_selected_orders.is_some();
            crate::entries_delta::mark_back_incoming(
                &mut entry_rows,
                &self.snapshot_back_popped,
                &self.snapshot_col_rects,
                tabbed,
            );
            #[cfg(all(exact_native, exact_dialogs))]
            for r in &mut entry_rows {
                if r.node_id != 0 && self.dialogs.hidden_roots.contains(&r.node_id) {
                    r.is_back_incoming = false;
                }
            }
            crate::entries_delta::encode_entries_tail(&mut buf, &entry_rows);
        }
        push_records(&mut buf, AX_VALUE_TAIL_MAGIC, &valued_entries);
        #[cfg(all(exact_native, any(exact_material_backdrop, not(target_os = "android"))))]
        push_records(&mut buf, u32::from_le_bytes(*b"BLUR"), &backdrops);
        #[cfg(all(feature = "tier2-text", exact_tier2_text))]
        crate::tier2_text::encode_glyph_lines_tail(
            &mut buf,
            whole,
            _rev,
            &self.snapshot,
            &self.engine,
            &node_entries,
            &mut self.tier2_delta,
        );
        #[cfg(all(exact_native, exact_video))]
        crate::video::encode_video_tail(
            &mut buf,
            whole,
            _rev,
            &self.snapshot,
            &node_entries,
            &mut self.live_videos,
        );
        #[cfg(exact_vectors)]
        crate::vectors::encode_vector_tail(
            &mut buf,
            whole,
            _rev,
            &self.snapshot,
            node_entries,
            host_dark,
            ignore_colour_scope,
            &mut self.live_vectors,
        );
        #[cfg(all(exact_native, exact_transforms))]
        crate::transforms::encode_transform_tail(
            &mut buf,
            whole,
            _rev,
            &self.snapshot,
            node_entries,
            &mut self.live_transforms,
        );
        #[cfg(all(exact_native, exact_gradients))]
        self.encode_gradient_tail(&mut buf, whole, _rev, node_entries, ignore_colour_scope);
        #[cfg(all(exact_native, exact_backdrop_blur))]
        self.encode_backdrop_tail(&mut buf, whole);
        #[cfg(all(exact_native, exact_dialogs))]
        crate::dialogs::encode_dialog_tail(
            &self.engine,
            &mut buf,
            whole,
            &self.snapshot,
            &self.test_ids,
            &mut self.dialogs,
        );
        #[cfg(any(exact_list_reveals, exact_field_commands))]
        commands::encode(&mut buf, &mut self.host_commands);
        #[cfg(all(exact_native, exact_android_placement))]
        self.encode_placements(&mut buf);
        #[cfg(all(exact_native, exact_native_views))]
        {
            let live_set_changed = crate::native_views::encode_native_views_tail(
                &mut buf,
                whole,
                _rev,
                &self.snapshot,
                node_entries,
                &mut self.live_native_views,
            );
            if self.live_native_views.is_empty() {
                self.live_native_view_flags.clear();
            } else {
                let nv_flags_need_refresh = whole
                    || live_set_changed
                    || self.live_native_view_flags.is_empty()
                    || _rev.is_some_and(|r| {
                        crate::native_views::rev_touches_native_view_paths(
                            &self.snapshot,
                            &self.live_native_views,
                            &self.live_native_view_flags,
                            r,
                        )
                    });
                if nv_flags_need_refresh {
                    crate::native_views::record_native_view_path_flags(
                        &self.snapshot,
                        &self.cover_roots,
                        &self.live_native_views,
                        &mut self.live_native_view_flags,
                    );
                }
            }
        }
        self.delta_buf = buf;
    }
}

fn scroll_extent(snap: &Snapshot, item: &exact_scene::Item) -> (f32, f32) {
    let (w, h) = snap
        .row::<exact_scene::ScrollExtent>(item.node.node)
        .map_or((0., 0.), |(e, _)| (e.width, e.height));
    if w > 0. && h > 0. {
        return (w, h);
    }
    let (iw, ih) = child_extent(snap, &item.children, 0., 0.);
    (if w > 0. { w } else { iw }, if h > 0. { h } else { ih })
}

fn child_extent(snap: &Snapshot, ids: &[u32], ox: f32, oy: f32) -> (f32, f32) {
    let mut mw = 0.0f32;
    let mut mh = 0.0f32;
    for &id in ids {
        let Some(item) = snap.item(id) else {
            continue;
        };
        let x = ox + item.node.x;
        let y = oy + item.node.y;
        mw = mw.max(x + item.node.width);
        mh = mh.max(y + item.node.height);
        if item.node.flags & flag::SCROLLS == 0 && !item.children.is_empty() {
            let (iw, ih) = child_extent(snap, &item.children, x, y);
            mw = mw.max(iw);
            mh = mh.max(ih);
        }
    }
    (mw, mh)
}

#[inline]
pub fn wire_role(role: Role) -> u8 {
    role as u8
}

#[inline]
pub(crate) fn rgba_to_argb(rgba: u32) -> u32 {
    rgba.rotate_right(8)
}

#[inline]
fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

#[inline]
fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_records<const N: usize>(buf: &mut Vec<u8>, magic: u32, entries: &[[u32; N]]) {
    if !entries.is_empty() {
        push_u32(buf, magic);
        push_u32(buf, entries.len() as u32);
        for &value in entries.iter().flatten() {
            push_u32(buf, value);
        }
    }
}

fn push_ids(buf: &mut Vec<u8>, ids: &[u32]) {
    push_u32(buf, ids.len() as u32);
    for &id in ids {
        push_u32(buf, id);
    }
}

#[inline]
fn push_f32(buf: &mut Vec<u8>, v: f32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_floats<const N: usize>(buf: &mut Vec<u8>, values: [f32; N]) {
    for value in values {
        push_f32(buf, value);
    }
}

fn push_row_str<R>(buf: &mut Vec<u8>, row: Option<&(R, String)>) {
    push_str(buf, row.map_or("", |(_, s)| s.as_str()));
}

#[inline]
fn push_str(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    push_u32(buf, bytes.len() as u32);
    buf.extend_from_slice(bytes);
}

// LLP 1215.005.000 D1. A height handle has an empty DSL. Keep its event
// identity and ancestor distance independent of the optional string table.
#[cfg(exact_native)]
fn encode_motion(
    buf: &mut Vec<u8>,
    snapshot: &Snapshot,
    patch: Option<&Revision>,
    nodes: &[(u32, u8)],
) {
    use exact_scene::{NativeEvent, Transform};

    let mut keys = BTreeSet::new();
    if let Some(rev) = patch {
        keys.extend(rev.transforms.iter().map(|row| row.node));
        keys.extend(rev.gestures.iter().map(|row| row.node));
        for r in &rev.removals {
            if r.table == Table::Transform as u32 || r.table == Table::Gesture as u32 {
                keys.insert(r.key as u32);
            }
        }
    }
    for &(id, mask) in nodes {
        if (patch.is_none() || mask == MASK_ALL)
            && (snapshot.row::<Transform>(id).is_some()
                || snapshot
                    .row::<Gesture>(id)
                    .is_some_and(|(g, _)| g.target_depth > 0))
        {
            keys.insert(id);
        }
    }
    keys.retain(|id| snapshot.item(*id).is_some());
    if keys.is_empty() {
        return;
    }
    buf.extend_from_slice(b"MOTN");
    push_u32(buf, keys.len() as u32);
    for id in keys {
        let (kind, depth) = match snapshot.row::<Gesture>(id) {
            Some((g, spec)) if g.target_depth > 0 => {
                let kind = if spec.is_empty() {
                    NativeEvent::HeightRelease
                } else {
                    NativeEvent::TransformGeometry
                };
                (kind as u32, g.target_depth)
            }
            _ => (0, 0),
        };
        let t = snapshot.row::<Transform>(id).map(|(t, _)| t);
        for word in [id, kind, depth, t.map_or(0, |t| t.touch_action)] {
            push_u32(buf, word);
        }
        push_floats(buf, t.map_or([0., 0., 1.], |t| [t.tx, t.ty, t.scale]));
        let timed = |bit| t.filter(|t| t.transitions & bit != 0);
        let style = |bit| timed(bit).filter(|_| !cfg!(exact_no_gestures));
        // A bound transition keeps its property bits when the selected arm is none.
        let scale = style(1).filter(|t| t.scale_timing.curve != u32::MAX);
        let layout = timed(16).filter(|_| cfg!(exact_layout_motion));
        let opacity = style(2);
        let translate = style(4);
        // Untimed observations keep the starting values for the next timed change.
        let flag = |curve, bit| if curve == u32::MAX { bit << 2 } else { bit };
        let flags = u32::from(scale.is_some())
            | (u32::from(layout.is_some()) << 1)
            | opacity.map_or(0, |t| flag(t.opacity_timing.curve, 4))
            | translate.map_or(0, |t| flag(t.translate_timing.curve, 8));
        push_u32(buf, flags);
        encode_timing(buf, scale.map(|t| t.scale_timing).unwrap_or_default());
        if let Some(t) = layout {
            encode_timing(buf, t.layout_timing);
        }
        if let Some(t) = opacity.filter(|_| flags & 4 != 0) {
            encode_timing(buf, t.opacity_timing);
        }
        if let Some(t) = translate {
            if flags & 8 != 0 {
                encode_timing(buf, t.translate_timing);
            }
            push_floats(buf, [t.tx_pct, t.ty_pct]);
        }
    }
}

#[cfg(exact_native)]
fn encode_timing(buf: &mut Vec<u8>, curve: exact_scene::TransitionTiming) {
    push_u32(buf, curve.curve);
    push_floats(buf, [curve.duration, curve.delay]);
    if curve.curve == 6 {
        push_floats(buf, [curve.x1, curve.y1, curve.x2, curve.y2]);
    } else {
        push_floats(buf, [curve.stiffness, curve.damping, curve.mass]);
    }
}

#[cfg(any(exact_android_child_order, not(target_os = "android")))]
mod children;
#[cfg(any(exact_list_reveals, exact_field_commands))]
mod commands;
mod positions;
