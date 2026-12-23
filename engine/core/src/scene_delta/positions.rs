//! An immutable presentation column. Pending retains the first base across coalesced turns.
use super::*;
use alloc::rc::Rc;

#[derive(Clone, Default, PartialEq)]
pub struct Positions {
    pub first: u32,
    pub values: Rc<Vec<[f32; 2]>>,
}

impl crate::Turn<'_> {
    /// Only a contiguous run of initial slots can use this representation.
    pub fn stage_positions(&mut self, base: &Positions, values: Vec<[f32; 2]>) {
        self.table_work()
            .count(|c| c.bindings_run += values.len() as u64);
        let old = self.session.scene.reader.positions.as_ref().unwrap_or(base);
        if old.first != base.first || *old.values != values {
            let next = Positions {
                first: base.first,
                values: Rc::new(values),
            };
            self.session.scratch.positions = Some((old.clone(), next));
        }
    }

    pub fn retire_positions(&mut self) {
        let old = self.session.scene.reader.positions.clone();
        self.session.scratch.positions = old.map(|old| (old, Positions::default()));
    }
}

impl crate::CoreSession {
    pub(crate) fn prepare_positions(
        &mut self,
        reader: &mut ReaderProjection,
        pending: &mut Pending,
    ) -> bool {
        let Some((old, next)) = self.scratch.positions.take() else {
            return false;
        };
        let base = pending.positions.get_or_insert(old);
        if *base == next {
            pending.positions = None;
        }
        reader.positions = (!next.values.is_empty()).then_some(next);
        true
    }

    pub fn position(&self, id: SlotId) -> Option<[f32; 2]> {
        let column = self.scene.reader.positions.as_ref()?;
        if id.generation != 0 {
            return None;
        }
        column
            .values
            .get(id.slot.checked_sub(column.first)? as usize)
            .copied()
    }

    /// A walk found the head equal to the published scene. Without this, a column retired
    /// at its published offsets would ask for another walk at every take.
    pub fn settle_positions(&mut self) {
        if !self.scene.pending.has_rows() {
            self.scene.pending.positions = None;
        }
    }

    /// A missing second column requires an ordinary walk of the head.
    pub fn pending_positions(&self) -> Option<(&Positions, Option<&Positions>)> {
        let pending = &self.scene.pending;
        let old = pending.positions.as_ref()?;
        let next = self.scene.reader.positions.as_ref();
        let direct = next.filter(|n| !pending.has_rows() && old.first == n.first);
        Some((old, direct))
    }
}
