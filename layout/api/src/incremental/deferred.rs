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
use core::num::NonZeroU64;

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
    /// The layout the last pass gave the root. It holds the fragments of the records that
    /// do not hold their own.
    pub(crate) layout: FragmentId,
    /// Of earlier passes, those below a layout that the last pass reused.
    pub(crate) below: Vec<ColdObs>,
    /// Of the last pass.
    pub(crate) records: Vec<ColdObs>,
    /// A rollback drops it.
    pub(crate) of_turn: bool,
}

impl Resize {
    /// Every record. A box's answer comes after what it asked.
    pub(crate) fn records(&self) -> impl Iterator<Item = &ColdObs> {
        self.below.iter().chain(&self.records)
    }

    fn release(&self, arena: &FragmentArena) {
        arena.release(self.layout);
        for rec in self.records().filter(|rec| rec.held) {
            arena.release(rec.fragment);
        }
    }
}

/// A set of runs, most of them of one pass, which numbered its own from after `base` on.
struct Runs {
    base: u64,
    new: Vec<bool>,
    /// A box laid out again in the space of its last layout keeps that run's number.
    old: HashSet<u64>,
}

impl Runs {
    fn insert(&mut self, run: u64) {
        if run > self.base {
            self.new[(run - self.base - 1) as usize] = true;
        } else {
            self.old.insert(run);
        }
    }

    fn contains(&self, run: u64) -> bool {
        if run > self.base {
            self.new[(run - self.base - 1) as usize]
        } else {
            self.old.contains(&run)
        }
    }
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
        while let Some(i) = self.waiting.iter().position(|resize| resize.of_turn) {
            self.waiting.swap_remove(i).release(arena);
        }
    }

    /// Drops one waiting record, or a resize that has none left. Returns whether one waited.
    pub(crate) fn retire_waiting(&mut self, arena: &FragmentArena) -> bool {
        let Some(resize) = self.waiting.last_mut() else {
            return false;
        };
        if let Some(rec) = resize.records.pop().or_else(|| resize.below.pop()) {
            if rec.held {
                arena.release(rec.fragment);
            }
        } else {
            arena.release(resize.layout);
            self.waiting.pop();
        }
        true
    }
}

impl JobState {
    /// Puts `newer`, the root's next pass, in the place of `older`. A layout that `newer`
    /// reused keeps the run that made it and the records below it. Returns the room of
    /// `older`'s records.
    fn replace_records(&self, older: Resize, newer: &mut Resize) -> Vec<ColdObs> {
        let mut reused = HashMap::new();
        let made = older.records().any(|rec| rec.child_run.is_some());
        for (i, rec) in newer.records().enumerate().filter(|_| made) {
            let recorded = || self.caches.observation(&rec.child)?.accepted();
            if rec.child_run.is_none() && recorded() != Some(rec.fragment) {
                reused.insert(rec.fragment, i);
            }
        }
        if reused.is_empty() {
            older.release(&self.arena);
            return older.records;
        }
        self.arena.release(older.layout);
        let mut runs = HashSet::new();
        // The run of the last record, and whether it is kept.
        let mut last = (0, false);
        // A box's answer is recorded after what it asked.
        let mut keeps = |rec: &ColdObs| {
            if let Some((run, &i)) = rec.child_run.zip(reused.get(&rec.fragment)) {
                let at = i.checked_sub(newer.below.len());
                at.map_or_else(|| &mut newer.below[i], |i| &mut newer.records[i])
                    .child_run = Some(run);
                runs.insert(run.get());
            }
            if rec.parent_run != last.0 {
                last = (rec.parent_run, runs.contains(&rec.parent_run));
            }
            if last.1 {
                runs.extend(rec.child_run.map(NonZeroU64::get));
            } else if rec.held {
                self.arena.release(rec.fragment);
            }
            last.1
        };
        let mut below = older.below;
        let from = below.len();
        below.extend(older.records.iter().rev().filter(|rec| keeps(rec)));
        below[from..].reverse();
        let mut stay = (below[..from].iter().rev().map(keeps)).collect::<Vec<_>>();
        if stay.contains(&false) {
            below.retain(|_| stay.pop().unwrap_or(true));
        }
        below.append(&mut newer.below);
        newer.below = below;
        older.records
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
            let mut room = self.replace_records(older, &mut resize);
            if let Some(work) = self.spare_work.as_mut().filter(|_| room.capacity() <= 64) {
                room.clear();
                work.cold_obs.records = room;
            }
        }
        resize.of_turn = false;
        self.deferred.waiting.push(resize);
        true
    }
}

impl<T: LayoutTree> Asking<'_, T> {
    /// Keeps the records of the root's cold pass, its run `serial`, until the next edit
    /// below it. The pass numbered its runs from after `base` on. The root's layout holds the
    /// fragments of each run it consists of.
    pub(crate) fn keep_records(
        &mut self,
        root: NodeKey,
        (layout, serial): (FragmentId, u64),
        base: u64,
        mut records: Vec<ColdObs>,
    ) {
        let state = &mut *self.state;
        state.arena.retain(layout);
        // Zeroed memory costs more to ask for than to fill, short as the list is.
        let mut new = Vec::new();
        new.resize((state.pass_serial - base) as usize, false);
        let mut runs = Runs {
            base,
            new,
            old: HashSet::new(),
        };
        runs.insert(serial);
        let mut last = (0, false);
        // A box's answer is recorded after what it asked.
        for rec in records.iter_mut().rev() {
            if rec.parent_run != last.0 {
                last = (rec.parent_run, runs.contains(rec.parent_run));
            }
            if last.1 {
                if let Some(run) = rec.child_run {
                    runs.insert(run.get());
                }
                continue;
            }
            // The parent was laid out again. The next pass does not find what this run
            // asked in the parent's last layout, so the caches keep it.
            rec.held = true;
            state.arena.retain(rec.fragment);
            if rec.child_run.is_some() {
                let cache = state.caches.cache_for(&state.arena, rec.child);
                cache.store(rec.child_solver, CacheKind::Layout, rec.fragment);
            }
        }
        let mut resize = Resize {
            root,
            layout,
            below: Vec::new(),
            records,
            of_turn: true,
        };
        let waiting = &mut self.state.deferred.waiting;
        let same = |r: &Resize| r.of_turn && r.root == root;
        if let Some(i) = waiting.iter().position(same) {
            let older = waiting.swap_remove(i);
            self.state.replace_records(older, &mut resize);
        }
        self.state.deferred.waiting.push(resize);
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
            self.apply_records(&resize.below, Shared(0, &[]));
            self.apply_records(&resize.records, Shared(0, &[]));
            resize.release(&self.state.arena);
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
            if cfg!(debug_assertions) {
                // Where the solvers differ, the host would keep the first layout.
                let mut diff = ReceiptDiffJob::new(&self.state.arena, Some(old_frag), new_frag);
                let receipt = core::iter::repeat_with(|| diff.step(&mut Budget::new(u32::MAX)));
                let differs = receipt.flatten().next().unwrap().ops.into_iter().next();
                assert_eq!(
                    differs, None,
                    "a box of {node:?} has another layout than its host"
                );
            }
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
