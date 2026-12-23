//! The driver's tables and its job written out whole, for a check that compares them
//! before and after a turn that is rolled back (LLP 1190 C5).
use super::*;
use core::fmt::Write;

impl CoreLayoutDriver {
    /// The solver box for a mounted slot, for comparing its accepted layout with a fresh job.
    pub fn solver_box(&self, slot: SlotId) -> Option<(&LayoutJob, NodeKey)> {
        Some((&self.job, self.key_of(slot)?))
    }

    /// Every member of the driver, each named here so that a member added later is
    /// written or stated before this compiles: every box's record, the roots in order,
    /// the boxes placed outside their parent, the button rules, the slots by key, the
    /// shared styles and the turn's own state; then the job. Not written: the text
    /// source and the count of host questions, each set anew by every flush.
    pub fn state_text(&self) -> String {
        let CoreLayoutDriver {
            job,
            key_to_slot,
            nodes,
            roots,
            abs_nodes,
            buttons,
            measurer: _,
            asked: _,
            txn_active,
            rollback_count: _,
            releafed,
            root_specs: _, // Empty between flushes.
            undo,
            meta_saved,
            text_saved,
            dirty_seen: _,
            styled,
            styled_before,
            default_viewport: _,
            intrinsic,
            reservations,
            viewport_space,
            viewport_space_before,
            safe_area: _,
            safe_area_before: _,
            env: _,
            env_before: _,
            covered: _,
            math,
            math_slot: _,
            inset_changes: _,
            observations: _,
            observations_before: _,
            tables,
            tables_before,
            terminal_tables: _,
            native_button_sizing: _,
            dirty_buttons: _,
            unmounting: _, // Complete before any other call.
            columns: _,
            typography: _,
            text_edit: _,
            text_runs,
            late_shaper: _,
            inline,
        } = self;
        let mut out = String::new();
        let slot = |bits: u128| SlotId {
            slot: bits as u32,
            generation: (bits >> 32) as u32,
        };
        let mut nodes: Vec<_> = nodes
            .iter()
            .map(|(bits, value)| (slot(bits), value))
            .collect();
        nodes.sort_by_key(|(slot, _)| *slot);
        for (slot, n) in nodes {
            // The leaf's own cell holds its last measurement, kept or not: the box's
            // record holds the one a flush read.
            let first_line = n
                .key
                .and_then(|key| job.tree().measured_leaf(key))
                .map(|leaf| alloc::rc::Rc::as_ptr(leaf).cast::<()>());
            let first_line = (first_line, n.first_baseline);
            let _ = writeln!(
                out,
                "box {slot:?} key {:?} parent {:?} kind {:?} text {:?} space {:?} viewport {:?} caption {} children {:?} placed in {:?} at {:?} size {:?} baseline {:?} interior {:?} participates {} first line {first_line:?} published {:?}\n  {:?}",
                n.key,
                n.parent,
                n.kind,
                n.text,
                n.root_space(),
                n.viewport(),
                n.is_caption,
                n.captions,
                n.placed_parent,
                n.placed_offset,
                n.size,
                n.baseline,
                n.interior,
                n.participates,
                n.last_delta.as_ref().map(|d| d.to_delta(slot)),
                n.style,
            );
        }
        let mut slots: Vec<_> = key_to_slot
            .iter()
            .map(|(bits, slot)| {
                (
                    NodeKey {
                        index: bits as u32,
                        generation: (bits >> 32) as u32,
                    },
                    slot,
                )
            })
            .collect();
        slots.sort();
        let mut rules = Vec::new();
        if let Some(map) = buttons {
            rules.extend(map.borrow().iter().map(|(key, rule)| (*key, *rule)));
        }
        rules.sort_by_key(|(key, _)| *key);
        let _ = writeln!(
            out,
            "roots {roots:?}\noutside parent {abs_nodes:?}\nbuttons {rules:?}\nslots {slots:?}\nturn {txn_active} releafed {releafed:?} undo {} saved {} labels {}",
            undo.len(),
            meta_saved.len(),
            text_saved.len(),
        );
        let _ = writeln!(
            out,
            "intrinsic {intrinsic:?} reservations {reservations:?} viewport {viewport_space:?} kept {} tables {tables:?} kept {} text_runs {} styles kept {}",
            viewport_space_before.is_some(),
            tables_before.is_some(),
            text_runs.len(),
            styled_before.is_some()
        );
        if let Some(math) = math {
            let _ = writeln!(
                out,
                "box math root {:?} kept {:?} readers {:?}",
                math.root, math.before, math.nodes
            );
        }
        if let Some(inline) = inline {
            let _ = writeln!(
                out,
                "lines {:?} runs {:?}",
                inline.lines, inline.run_children
            );
        }
        for (kind, computed, solved) in styled {
            let _ = writeln!(out, "styled {kind:?} {computed:?}\n  {solved:?}");
        }
        out.push_str(&job.state_text());
        out
    }
}

pub(crate) struct FlushMarks(pub(crate) NodeMarks, pub(crate) FragmentArena);

impl FlushMarks {
    // Small flushes can search the output itself. Larger queues seed the
    // index in the budgeted pass over slots that preceded the receipts.
    pub(crate) const LIMIT: usize = 16;

    pub(crate) fn push(&mut self, slots: &mut Vec<SlotId>, slot: SlotId) {
        if self.0.is_empty() {
            if slots.contains(&slot) {
                return;
            }
            if slots.len() < Self::LIMIT {
                slots.push(slot);
                return;
            }
            debug_assert_eq!(slots.len(), Self::LIMIT);
            for &prev in slots.iter() {
                self.0.insert(slot_key(prev));
            }
        }
        if self.0.insert(slot_key(slot)) {
            slots.push(slot);
        }
    }
}

impl Drop for FlushMarks {
    fn drop(&mut self) {
        self.0.reclaim(&self.1);
    }
}

pub(crate) struct Receipts(
    pub(crate) Vec<(NodeKey, bool, LayoutReceipt)>,
    pub(crate) FragmentArena,
);
impl Drop for Receipts {
    fn drop(&mut self) {
        self.1.retire_values(core::mem::take(&mut self.0));
    }
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct PublishedDelta {
    pub(crate) rect: Rect,
    pub(crate) baseline: i32,
    pub(crate) first_line: i32,
    pub(crate) interior: Option<Rc<LayoutInterior>>,
    pub(crate) participates: bool,
}

const _: () = assert!(core::mem::size_of::<Option<PublishedDelta>>() <= 40);

impl PublishedDelta {
    pub(crate) fn to_delta(&self, id: SlotId) -> LayoutDelta {
        LayoutDelta {
            id,
            rect: self.rect,
            baseline: self.baseline,
            first_line: self.first_line,
            participates: self.participates,
            interior: self.interior.as_deref().copied(),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct RootMeta {
    pub(crate) space: Option<Constraints>,
    /// A root's viewport: the box the solvers place it in, which no slot names.
    pub(crate) viewport: Option<NodeKey>,
}

impl super::NodeMeta {
    pub(crate) fn root(
        space: Option<Constraints>,
        viewport: Option<NodeKey>,
    ) -> Option<Box<RootMeta>> {
        (space.is_some() || viewport.is_some()).then(|| Box::new(RootMeta { space, viewport }))
    }
    pub(crate) fn root_space(&self) -> Option<Constraints> {
        self.root.as_ref().and_then(|root| root.space)
    }
    pub(crate) fn viewport(&self) -> Option<NodeKey> {
        self.root.as_ref().and_then(|root| root.viewport)
    }
    pub(crate) fn root_mut(&mut self) -> &mut RootMeta {
        self.root.get_or_insert_with(Default::default)
    }
}
