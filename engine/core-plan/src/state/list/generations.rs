//! Collection view numbers and core slots have separate lifetimes. A mount takes the
//! generation after the one most lately retired: a row's content then its wrapper, then
//! the spacers, and last the departed subtrees retire in the order they left.
use super::*;

#[cfg(not(exact_core_no_std))]
pub(super) type LiveMap =
    std::collections::HashMap<SlotId, u32, core::hash::BuildHasherDefault<exact_schema::IdHasher>>;
#[cfg(exact_core_no_std)]
pub(super) type LiveMap = BTreeMap<SlotId, u32>;

#[derive(Clone, Default)]
pub(in crate::state) struct Mounts {
    retired: Vec<u32>,
    pub(in crate::state) live: LiveMap,
}

#[derive(Default)]
pub(super) struct Walk {
    pending: Vec<SlotId>,
}

impl Walk {
    pub(super) fn subtree<'a, 's>(
        &'a mut self,
        turn: &'a Turn<'s>,
        root: SlotId,
    ) -> impl Iterator<Item = SlotId> + use<'a, 's> {
        self.pending.clear();
        self.pending.push(root);
        core::iter::from_fn(move || {
            let node = self.pending.pop()?;
            if let Some(children) = turn.collection(node) {
                let start = self.pending.len();
                self.pending.extend(children.iter());
                self.pending[start..].reverse();
            }
            Some(node)
        })
    }
}

impl Mounts {
    pub(super) fn keep_or_take(&mut self, node: SlotId) {
        if !self.live.contains_key(&node) {
            self.take(node);
        }
    }

    /// The generation after the last is 1, and never zero: no mount is refused for its
    /// number.
    fn take(&mut self, node: SlotId) {
        let generation = match self.retired.pop().unwrap_or(0).wrapping_add(1) {
            0 => 1,
            next => next,
        };
        self.live.insert(node, generation);
    }
    fn retire(&mut self, removed: &[SlotId]) {
        for node in removed {
            self.retired.push(self.live.remove(node).unwrap_or(1));
        }
    }
    pub(super) fn exchange(
        &mut self,
        mounted: &mut [Mounted],
        mut inserted: Vec<SlotId>,
        retired: &[SlotId],
        walk: &mut Walk,
        turn: &Turn<'_>,
    ) {
        // Inserts follow the final order of children without a slot. Keep
        // the spacers in the receipt until the rows have their generations.
        let mut vacant = mounted.iter_mut().filter(|m| m.slot.is_none());
        inserted.retain(|&id| {
            let m = vacant.next().expect("inserted wrapper");
            m.slot = Some(id);
            if matches!(m.child, Child::Space(..)) {
                return true;
            }
            for node in walk.subtree(turn, id).skip(1) {
                self.take(node);
            }
            self.take(id);
            false
        });
        debug_assert!(vacant.next().is_none());
        for id in inserted {
            self.take(id);
        }
        self.retire(retired);
        // A later scroll copies this table, including its spare buckets.
        #[cfg(not(exact_core_no_std))]
        if self.live.capacity() > 64 && self.live.len() * 4 < self.live.capacity() {
            self.live.shrink_to(16);
        }
        if self.retired.capacity() > 64 && self.retired.len() * 4 < self.retired.capacity() {
            self.retired.shrink_to(self.retired.len().max(16));
        }
    }
}

#[cfg(test)]
mod tests;
