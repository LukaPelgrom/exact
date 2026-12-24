//! Completing a turn a bounded group of undo records or release edges at a time.
use super::{finished, TxnEnd, TxnUndo, NO_NODE};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{style::AncestorUndo, *};
use core::cmp::Ordering;

impl TxnUndo {
    fn edited_nodes(&self) -> [Option<NodeKey>; 2] {
        match self {
            Self::Insert { parent, .. } => [(*parent != NO_NODE).then_some(*parent), None],
            Self::Fields { key, snapshot } => [Some(*key), snapshot.parent_epoch.map(|(p, _)| p)],
            Self::TextField { key, .. }
            | Self::Epoch { key, .. }
            | Self::Leaf { key, .. }
            | Self::Observed { key, .. }
            | Self::AcceptedRoot { key, .. } => [Some(*key), None],
            Self::Reparent(r) => [r.old_parent, Some(r.new_parent)],
            Self::Remove(rm) => [rm.removed.parent, None],
            _ => [None, None],
        }
    }
}

impl LayoutJob {
    /// Each unit discards up to 32 records. Poll until the committed turn is closed.
    #[must_use]
    pub fn commit_txn(&mut self, budget: &mut Budget) -> bool {
        finished!(self, "commit_txn", "turn", "commit");
        self.state.placed.get_mut().clear();
        if !self.state.txn.active {
            return true;
        }
        self.state.txn.ending = Some(TxnEnd::Commit);
        let mut last_evicted = None;
        while budget.charge(1) {
            for _ in 0..32 {
                // A turn that asked for no layout after an edit retired one.
                if self.retire_one(true) {
                    continue;
                }
                if let Some(&key) = self.state.txn.removed_on_commit.last() {
                    // A removed boundary is taken off the boxes above it first, 64 a
                    // record.
                    if !self.forget_patched(key) {
                        continue;
                    }
                    self.state.txn.removed_on_commit.pop();
                    self.state.discard_node_caches(key);
                    if let Some((s, _, f)) = self.state.accepted_roots.remove(&key) {
                        self.state.arena.release_space(s);
                        self.state.arena.release(f);
                    }
                } else if let Some(item) = self.state.txn.undo.pop() {
                    self.evict_stale(item.edited_nodes(), Ordering::Less, &mut last_evicted);
                    item.release(&self.state.arena);
                } else if self.state.keep_resize_of_turn() {
                    // The records of a resize wait for the next edit.
                } else if self.state.txn.dirty.pop().is_some() {
                    // A box of an edit no layout was asked for.
                } else if !self
                    .tree
                    .leaves
                    .as_mut()
                    .is_some_and(|table| table.retire_saved())
                {
                    if self.drain_turn_releases() {
                        self.clear_txn();
                        return true;
                    }
                    break;
                }
            }
        }
        false
    }

    fn drain_turn_releases(&mut self) -> bool {
        self.state.txn.reclaim_marks(&self.state.arena);
        let burst = self.state.trim_post_burst();
        let commit = self.state.txn.ending == Some(TxnEnd::Commit);
        self.tree.trim_post_burst(burst, commit) && self.drain_releases(RELEASE_PER_CHARGE) == 0
    }

    /// A suspended rollback resumes at its next undo record. Epochs remain monotone.
    #[must_use]
    pub fn rollback_txn(&mut self, budget: &mut Budget) -> Option<usize> {
        finished!(self, "rollback_txn", "turn", "revalidation", "rollback");
        self.state.placed.get_mut().clear();
        if !self.state.txn.active {
            return Some(0);
        }
        let replayed = match self.state.txn.ending {
            Some(TxnEnd::Rollback(count)) => count,
            _ => {
                // A refused burst can reach its peak before any committed layout sees it.
                let state = &mut self.state;
                state.caches_peak = state.caches_peak.max(state.caches.len());
                self.cancel();
                self.state.txn.retired.clear();
                self.state.deferred.drop_turn(&self.state.arena);
                if let Some(work) = &mut self.state.spare_work {
                    work.memos_of = Default::default();
                }
                // What an abandoned revalidation kept goes with the turn's releases.
                self.retire_isolated();
                let count = self.state.txn.undo.len();
                self.state.txn.ending = Some(TxnEnd::Rollback(count));
                count
            }
        };
        let mut suspended = self.state.txn.ancestor_undo.take();
        let mut local = AncestorUndo::default();
        let walk = suspended.as_deref_mut().unwrap_or(&mut local);
        let mut last_evicted: Option<(NodeKey, Epoch)> = None;
        while budget.charge(1) {
            let mut ancestors = super::LEVELS;
            for record in 0..32 {
                if !walk.advance(&mut self.tree, &mut ancestors) {
                    break;
                }
                // A removed box's children are restored 64 a record, before it is.
                if let Some(TxnUndo::Remove(rm)) = self.state.txn.undo.last_mut() {
                    if self.tree.restore_children(&mut rm.removed) {
                        continue;
                    }
                }
                // A held boundary is put back on the boxes above it 64 a record.
                if !self.restore_patched() {
                    continue;
                }
                if let Some(item) = self.state.txn.undo.last_mut() {
                    let wide = Self::wide_order_undo(&self.tree, item);
                    if wide && (record != 0 || ancestors < super::LEVELS) {
                        break;
                    }
                    let item = self.state.txn.undo.pop().unwrap();
                    let edited = item.edited_nodes();
                    if let TxnUndo::Insert {
                        displaced: Some(_), ..
                    } = &item
                    {
                        last_evicted = None;
                    }
                    self.undo_record(item, walk);
                    self.evict_stale(edited, Ordering::Greater, &mut last_evicted);
                    if wide {
                        break;
                    }
                } else if self.state.txn.dirty.pop().is_some() {
                    // A box the turn edited and no layout read.
                } else if self.retire_one(false) {
                    // The walks of the layouts the turn retired, dropped unread.
                } else if self.tree.calc.expressions.len() > self.state.txn.calculations {
                    self.tree.calc.expressions.pop();
                } else {
                    if self.drain_turn_releases() {
                        self.clear_txn();
                        return Some(replayed);
                    }
                    break;
                }
            }
        }
        self.state.txn.ancestor_undo =
            suspended.or_else(|| local.pending().then(|| Box::new(local)));
        None
    }

    /// One part of putting back the held boundary the record at the top of the log
    /// saved, 64 boxes of a chain at most; whether the record is spent, as every
    /// record of another kind is. The boundary is first taken off the boxes it is
    /// counted on now, then given the fragment it held, and then counted on the boxes
    /// it was counted on, in their order: at every return its entry's chain is the
    /// boxes it is counted on, as a revalidation's walk leaves it, so a rollback
    /// polled a unit at a time puts back what one polled whole does.
    fn restore_patched(&mut self) -> bool {
        let key = match self.state.txn.undo.last_mut() {
            Some(TxnUndo::PatchedLive { key, .. }) => *key,
            Some(TxnUndo::PatchedChain(boxed)) => {
                let (key, chain) = &**boxed;
                let live = self.state.patched_live.get_mut(key);
                let live = &mut live.expect("the entry its fragment was given to").1;
                for &above in chain[live.len()..].iter().take(super::LEVELS) {
                    *self.state.patched_above.get_or_insert_with(above, || 0) += 1;
                    live.push(above);
                }
                return live.len() == chain.len();
            }
            _ => return true,
        };
        if !self.forget_patched(key) {
            return false;
        }
        let Some(TxnUndo::PatchedLive { old, .. }) = self.state.txn.undo.last_mut() else {
            unreachable!("read above")
        };
        let Some(boxed) = old.take() else {
            return true;
        };
        let (fragment, chain) = *boxed;
        let live = (fragment, Vec::with_capacity(chain.len()));
        self.state.patched_live.insert(key, live);
        *self.state.txn.undo.last_mut().unwrap() = TxnUndo::PatchedChain(Box::new((key, chain)));
        false
    }

    /// Reordering a wide sibling list takes a charge of its own.
    #[inline(never)]
    fn wide_order_undo(tree: &SimpleTree, item: &TxnUndo) -> bool {
        let wide = |parent, added| tree.children(parent).len() + added >= 128;
        match item {
            TxnUndo::Insert { key, .. } => tree.parent(*key).is_some_and(|p| wide(p, 0)),
            // Moved in or detached from the parent it was given, or else attached to
            // the parent it had.
            TxnUndo::Reparent(r) => match tree.parent(r.key) {
                Some(_) => wide(r.new_parent, 0),
                None => r.old_parent.is_some_and(|p| wide(p, 1)),
            },
            TxnUndo::Remove(rm) => rm.removed.parent.is_some_and(|p| wide(p, 1)),
            _ => false,
        }
    }

    #[inline(never)]
    fn restore_observation(&mut self, key: NodeKey, old: Option<Box<super::ObservedNode>>) {
        let current = match old {
            Some(obs) => self
                .state
                .caches
                .cache_for(&self.state.arena, key)
                .observed
                .replace(obs),
            None => self.state.caches.take_observation(&key),
        };
        if let Some(mut obs) = current {
            obs.release_all(&self.state.arena);
        }
        // An edit held below the box leaves its epoch, so a later layout of the turn may have
        // cached answers at the epoch it has again.
        if let Some(cache) = self.state.caches.get_mut(&key) {
            cache.evict_older_epochs(Epoch(u64::MAX));
        }
    }

    #[inline(never)]
    fn restore_root(&mut self, key: NodeKey, old: Option<(SpaceId, Solver, FragmentId)>) {
        let current = match old {
            Some(root) => self.state.accepted_roots.insert(key, root),
            None => self.state.accepted_roots.remove(&key),
        };
        if let Some((space, _, fragment)) = current {
            self.state.arena.release_space(space);
            self.state.arena.release(fragment);
        }
    }

    #[inline(never)]
    fn restore_epoch_if_live(&mut self, key: NodeKey, epoch: Epoch) {
        if self.tree.contains(key) {
            self.tree.set_epoch(key, epoch);
        }
    }

    // The cursor has reached the end of its paths and can hold the next repair.
    #[inline(never)]
    fn undo_record(&mut self, item: TxnUndo, walk: &mut AncestorUndo) {
        match item {
            TxnUndo::Insert {
                key,
                grew_slots,
                displaced,
                parent,
                parent_epoch,
            } => {
                self.tree.undo_insert(key, grew_slots, walk);
                self.state.bookmarks.remove(&self.state.arena, &key);
                if parent != NO_NODE {
                    self.restore_epoch_if_live(parent, parent_epoch);
                }
                self.state.discard_node_caches(key);
                self.restore_root(key, None);
                if let Some(saved) = displaced {
                    let (old, cache, memo) = *saved;
                    if let Some(cache) = cache {
                        self.state.caches.insert(old, cache);
                    }
                    if let Some(memo) = memo {
                        self.state.leaf_memos.insert(old, memo);
                    }
                }
            }
            TxnUndo::Fields { key, snapshot } => {
                let parent_epoch = snapshot.parent_epoch;
                self.state.leaf_memos.remove(&key);
                self.tree.restore_fields(key, *snapshot, walk);
                if let Some((p, ep)) = parent_epoch {
                    self.restore_epoch_if_live(p, ep);
                }
            }
            TxnUndo::TextField {
                key,
                field,
                old_epoch,
            } => {
                self.state.leaf_memos.remove(&key);
                self.tree.restore_text_field(key, field, old_epoch, walk);
            }
            TxnUndo::Leaf { key, epoch } => {
                self.state.leaf_memos.remove(&key);
                self.tree.leaves.as_mut().unwrap().restore(key, true);
                self.tree.set_epoch(key, epoch);
            }
            TxnUndo::Epoch { key, old_epoch } => self.restore_epoch_if_live(key, old_epoch),
            TxnUndo::Reparent(r) => {
                if !self
                    .tree
                    .undo_reparent(r.key, r.old_parent.zip(r.old_index), walk)
                {
                    // Attached to its former parent by the record's next step.
                    self.state.txn.undo.push(TxnUndo::Reparent(r));
                    return;
                }
                if let Some((parent, epoch)) = r.old_parent.zip(r.old_parent_epoch) {
                    self.tree.set_epoch(parent, epoch);
                }
                self.restore_epoch_if_live(r.new_parent, r.new_parent_epoch);
            }
            TxnUndo::Remove(rm) => {
                let key = rm.removed.key;
                self.tree.restore_removed(rm.removed, walk);
                if rm.observed.is_some() {
                    self.restore_observation(key, rm.observed);
                }
                if rm.accepted_root.is_some() {
                    self.restore_root(key, rm.accepted_root);
                }
            }
            TxnUndo::Observed { key, old } => self.restore_observation(key, old),
            TxnUndo::ObservedHeader {
                key,
                parent_epoch,
                parent_run,
            } => {
                if let Some(obs) = self.state.caches.observation_mut(&key) {
                    obs.parent_epoch = parent_epoch;
                    obs.parent_run = parent_run;
                }
                self.state.txn.pending_obs.remove(&key);
            }
            TxnUndo::AcceptedRoot { key, old } => self.restore_root(key, old),
            TxnUndo::PatchedFragment(key, old) => {
                let live = self.state.patched_live.get_mut(&key);
                let now = core::mem::replace(&mut live.expect("a held boundary").0, old);
                self.state.arena.release(now);
            }
            // Put back a part at a time before it is taken off the log.
            TxnUndo::PatchedLive { .. } | TxnUndo::PatchedChain(..) => {}
            TxnUndo::AcceptedLegacy(old) => {
                if let Some(cur) = self.state.accepted.take() {
                    self.state.arena.release(cur);
                }
                self.state.accepted = old;
            }
        }
    }

    fn evict_stale(
        &mut self,
        edited: [Option<NodeKey>; 2],
        order: Ordering,
        last: &mut Option<(NodeKey, Epoch)>,
    ) {
        for key in edited.into_iter().flatten() {
            if self.tree.contains(key) {
                let ep = self.tree.epoch(key);
                if *last != Some((key, ep)) {
                    *last = Some((key, ep));
                    if let Some(cache) = self.state.caches.get_mut(&key) {
                        cache.evict_epochs(ep, order);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "rollback_tests.rs"]
mod tests;
