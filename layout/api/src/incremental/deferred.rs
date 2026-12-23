//! A root's first layout records no observation below it, so a first pixel costs
//! no bookkeeping. The root settles before an edit: it is laid out again, recording.
//! A resize keeps what it would record until the next edit of a box below the root
//! (LLP 1186.006).
use super::*;
use crate::job::{Asking, ColdObs, JobState, Shared};
use crate::no_std_collections::{HashMap, HashSet};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

#[derive(Default)]
pub(crate) struct Deferred {
    /// Roots whose accepted layout recorded nothing below them.
    pub(crate) roots: Vec<NodeKey>,
    /// The root being laid out, where nothing below it changed: its cold pass waits.
    pub(crate) collecting: Option<NodeKey>,
    /// Resizes not recorded yet: one a root, and one more that the open turn made.
    pub(crate) waiting: Vec<Resize>,
}

/// What the last layout of a root at a new size asked of each box.
pub(crate) struct Resize {
    pub(crate) root: NodeKey,
    /// Of the last pass, and of the earlier ones those below a layout it reused. Each
    /// holds its fragment.
    pub(crate) records: Vec<ColdObs>,
    /// A rollback drops it.
    pub(crate) of_turn: bool,
}

impl Deferred {
    /// Whether this pass follows one not recorded yet. It then asks as if nothing were
    /// recorded, so what it records is complete.
    #[inline]
    pub(crate) fn over_waiting(&self) -> bool {
        self.collecting.is_some() && !self.waiting.is_empty()
    }

    /// Drops the resizes of a turn that rolls back.
    pub(crate) fn drop_turn(&mut self, arena: &FragmentArena) {
        self.waiting.retain(|resize| {
            if resize.of_turn {
                arena.release_all(resize.records.iter().map(|rec| rec.fragment));
            }
            !resize.of_turn
        });
    }

    /// Takes one waiting record's reference to its fragment.
    pub(crate) fn pop_waiting(&mut self) -> Option<FragmentId> {
        while let Some(resize) = self.waiting.last_mut() {
            if let Some(rec) = resize.records.pop() {
                return Some(rec.fragment);
            }
            self.waiting.pop();
        }
        None
    }
}

impl JobState {
    /// Puts `newer`, the root's next pass, in the place of `older`. A layout that `newer`
    /// reused keeps the run that made it and the records below it.
    fn replace_records(&self, mut older: Vec<ColdObs>, newer: &mut Vec<ColdObs>) {
        let mut reused = HashMap::new();
        let made = older.iter().any(|rec| rec.child_run.is_some());
        for (i, rec) in newer.iter().enumerate().filter(|_| made) {
            let recorded = || self.caches.observation(&rec.child)?.accepted();
            if rec.child_run.is_none() && recorded() != Some(rec.fragment) {
                reused.insert(rec.fragment, i);
            }
        }
        if reused.is_empty() {
            return self.arena.release_all(older.iter().map(|rec| rec.fragment));
        }
        let mut runs = HashSet::new();
        let mut kept = alloc::vec![false; older.len()];
        // A box's answer is recorded after what it asked.
        for (rec, kept) in older.iter().zip(&mut kept).rev() {
            if let Some((run, &i)) = rec.child_run.zip(reused.get(&rec.fragment)) {
                newer[i].child_run = Some(run);
                runs.insert(run);
            }
            *kept = runs.contains(&rec.parent_run);
            runs.extend(rec.child_run.filter(|_| *kept));
        }
        let mut kept = kept.into_iter();
        older.retain(|rec| {
            let keeps = kept.next() == Some(true);
            if !keeps {
                self.arena.release(rec.fragment);
            }
            keeps
        });
        older.append(newer);
        *newer = older;
    }

    /// Keeps the records of a resize the turn made as the turn commits; whether there
    /// was one.
    pub(crate) fn keep_resize_of_turn(&mut self) -> bool {
        let waiting = &mut self.deferred.waiting;
        let Some(i) = waiting.iter().position(|r| r.of_turn) else {
            return false;
        };
        let mut resize = waiting.swap_remove(i);
        if let Some(i) = waiting.iter().position(|r| r.root == resize.root) {
            let older = waiting.swap_remove(i);
            self.replace_records(older.records, &mut resize.records);
        }
        resize.of_turn = false;
        self.deferred.waiting.push(resize);
        true
    }
}

impl<T: LayoutTree> Asking<'_, T> {
    /// Keeps the records of the root's cold pass until the next edit below it.
    pub(crate) fn keep_records(&mut self, root: NodeKey, mut records: Vec<ColdObs>) {
        let state = &mut *self.state;
        state
            .arena
            .retain_all(records.iter().map(|rec| rec.fragment));
        // The next pass finds a box's answers in its parent's last layout, or in the cache
        // where this pass laid the parent out twice.
        let mut runs: HashMap<NodeKey, u64> = HashMap::with_capacity(records.len());
        let mut twice = HashSet::new();
        let mut last = 0;
        for rec in &records {
            if rec.parent_run != last {
                last = rec.parent_run;
                if *runs.entry(rec.parent).or_insert(last) != last {
                    twice.insert(rec.parent);
                }
            }
        }
        if !twice.is_empty() {
            for rec in &records {
                if rec.child_run.is_some() && twice.contains(&rec.parent) {
                    let cache = state.caches.cache_for(&state.arena, rec.child);
                    cache.store(rec.child_solver, CacheKind::Layout, rec.fragment);
                }
            }
        }
        let waiting = &mut self.state.deferred.waiting;
        let same = |r: &Resize| r.of_turn && r.root == root;
        if let Some(i) = waiting.iter().position(same) {
            let older = waiting.swap_remove(i);
            self.state.replace_records(older.records, &mut records);
        }
        self.state.deferred.waiting.push(Resize {
            root,
            records,
            of_turn: true,
        });
    }

    /// Records the resizes that wait. Those of earlier turns are not the open turn's to
    /// undo: it has recorded nothing yet below a root.
    pub(crate) fn apply_waiting(&mut self) {
        if self.state.deferred.waiting.is_empty() {
            return;
        }
        let mut waiting = core::mem::take(&mut self.state.deferred.waiting);
        waiting.sort_by_key(|resize| resize.of_turn);
        let active = self.state.txn.active;
        for resize in waiting {
            self.state.txn.active = active && resize.of_turn;
            self.apply_records(&resize.records, Shared(0, &[]));
            let arena = &self.state.arena;
            arena.release_all(resize.records.iter().map(|rec| rec.fragment));
        }
        self.state.txn.active = active;
    }
}

impl LayoutJob {
    /// Lays out again, recording, each root whose accepted layout recorded nothing
    /// below it, and accepts the result without a receipt: the geometry is the same.
    /// A host calls it between turns, as when idle after a first frame; a turn that
    /// begins first calls it (LLP 1186.006 D3).
    pub fn settle(&mut self) {
        let between = !self.state.txn.active && self.unfinished().is_none();
        if self.state.deferred.roots.is_empty() || !between {
            return;
        }
        self.state.placed.get_mut().clear();
        for node in core::mem::take(&mut self.state.deferred.roots) {
            let Some(&(space_id, solver, _)) = self.state.accepted_roots.get(&node) else {
                continue;
            };
            if !self.tree.contains(node) {
                continue;
            }
            // An answer cached without its questions below would stand in a recorded
            // layout for one whose questions were recorded.
            let mut below = alloc::vec![node];
            while let Some(key) = below.pop() {
                for key in [key, key.anonymous_text()] {
                    if let Some(cache) = self.state.caches.get_mut(&key) {
                        cache.evict_older_epochs(Epoch(u64::MAX));
                    }
                }
                below.extend_from_slice(self.tree.children(key));
            }
            let kind = QuestionKind::Layout(self.state.arena.space(space_id));
            let slices = LayoutCheckpoints::default();
            let mut counts = RevalidationResult::default();
            let answer = {
                let mut task = core::pin::pin!(self.run_isolated(
                    node,
                    solver,
                    kind,
                    None,
                    &slices,
                    &mut counts
                ));
                loop {
                    let mut budget = Budget::new(u32::MAX);
                    match slices.poll(task.as_mut(), &mut budget) {
                        core::task::Poll::Ready(answer) => break Some(answer),
                        // Waiting on the host, as for a shaping reply: the next turn
                        // lays the root out whole instead.
                        core::task::Poll::Pending if budget.spent == 0 => break None,
                        core::task::Poll::Pending => {}
                    }
                }
            };
            let Some(Ok(FrameAnswer::Layout(new_frag))) = answer else {
                self.cancel();
                continue;
            };
            // The run's reference to the new layout passes to the accepted roots.
            let Some(entry) = self.state.accepted_roots.get_mut(&node) else {
                unreachable!()
            };
            let old_frag = core::mem::replace(&mut entry.2, new_frag);
            if self.state.accepted == Some(old_frag) {
                self.state.arena.retain(new_frag);
                self.state.accepted = Some(new_frag);
                self.state.arena.release(old_frag);
            }
            self.state.arena.release(old_frag);
            self.record_root(node, solver, space_id, new_frag);
        }
        // The layouts it replaced, which no host holds.
        self.state.drain_releases(usize::MAX);
    }
}
