//! The occurrences that read each cell. The index is persistent: a turn stages the readers
//! it leaves beside those that stand, copying only the paths it writes, and installing them
//! is a move, which allocates nothing.
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::{rc::Rc, vec::Vec};
use exact_core::Ordered;

#[derive(Clone, Default)]
pub(in crate::state) struct Readers(
    Ordered<usize, Ordered<Rc<str>, ()>>,
    #[cfg(test)] core::cell::Cell<usize>,
);

impl Readers {
    /// The identities that read `cell`.
    pub fn ids(&self, cell: usize) -> impl Iterator<Item = &str> {
        let ids = self
            .0
            .get(&cell)
            .into_iter()
            .flat_map(|ids| ids.keys().map(|id| &**id));
        #[cfg(test)]
        let ids = ids.inspect(|_| self.1.set(self.1.get() + 1));
        ids
    }

    #[cfg(test)]
    pub(super) fn visited(&self) -> usize {
        self.1.get()
    }

    pub fn contains(&self, cell: usize) -> bool {
        self.0.contains_key(&cell)
    }

    pub fn count(&self, cell: usize) -> usize {
        self.0.get(&cell).map_or(0, |ids| ids.len())
    }

    /// Every cell some occurrence reads, in order.
    pub fn cells(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.keys().copied()
    }

    #[cfg(test)]
    pub fn add(&mut self, cell: usize, id: &str) {
        Edits(BTreeMap::from([(cell, Vec::from([(Rc::from(id), true)]))])).apply(self);
    }
}

/// Apply all changes to one cell before putting its reader tree back.
#[derive(Default)]
pub(super) struct Edits(BTreeMap<usize, Vec<(Rc<str>, bool)>>);

impl Edits {
    pub fn change(&mut self, id: &Rc<str>, before: &BTreeSet<usize>, after: &BTreeSet<usize>) {
        let mut push = |cell, add| self.0.entry(cell).or_default().push((id.clone(), add));
        if before.is_empty() {
            after.iter().for_each(|&c| push(c, true));
        } else if after.is_empty() {
            before.iter().for_each(|&c| push(c, false));
        } else {
            before
                .symmetric_difference(after)
                .for_each(|&c| push(c, after.contains(&c)));
        }
    }

    pub fn stage(self, base: &Readers, reset: bool) -> Option<Readers> {
        (reset || !self.0.is_empty()).then(|| {
            let mut next = if reset {
                Readers::default()
            } else {
                base.clone()
            };
            self.apply(&mut next);
            next
        })
    }

    pub fn apply(self, readers: &mut Readers) {
        for (cell, ops) in self.0 {
            let existing = readers.0.get(&cell);
            let existed = existing.is_some();
            let mut ids = existing.cloned().unwrap_or_default();
            for (id, reads) in ops {
                if reads {
                    ids.insert(id, ());
                } else {
                    ids.remove(&*id);
                }
            }
            if !ids.is_empty() {
                readers.0.insert(cell, ids);
            } else if existed {
                readers.0.remove(&cell);
            }
        }
    }
}
