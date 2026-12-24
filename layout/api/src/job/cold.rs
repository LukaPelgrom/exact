//! Session-scoped cold inline dispatch across registered solvers.
use super::*;
use core::num::NonZeroU64;

impl LayoutCheckpoints {
    /// Drive a checkpointed operation synchronously to completion without per-unit
    /// yields, spending up to `budget.remaining` in one pass. Callers that need
    /// bounded-turn preemption must use [`Self::poll`].
    pub fn run_to_completion<F: core::future::Future + ?Sized>(
        &self,
        mut task: core::pin::Pin<&mut F>,
        budget: &mut Budget,
    ) -> F::Output {
        self.0.set(*budget);
        let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
        loop {
            match task.as_mut().poll(&mut cx) {
                core::task::Poll::Ready(out) => {
                    *budget = self.0.get();
                    return out;
                }
                core::task::Poll::Pending => {
                    let cur = self.0.get();
                    assert!(cur.remaining > 0, "checkpointed operation exhausted budget");
                }
            }
        }
    }
}

impl SolverRegistry {
    /// Supply a configured factory that is inactive whenever `active()` returns `false`,
    /// preserving built-in pooling and cold-inline fast paths while no overrides exist.
    pub fn with_guarded_configured_factory(
        mut self,
        active: impl Fn() -> bool + 'static,
        factory: impl Fn(&Question) -> Option<Result<Box<dyn SolverFrame>, LayoutRefusal>> + 'static,
    ) -> Self {
        self.configured = Some(Box::new(factory));
        self.configured_active = Some(Box::new(active));
        self
    }
}

/// One child answer observed by a parent during a synchronous cold-inline run under `TX`.
/// Holds no arena refcounts during the run.
#[derive(Clone, Copy)]
pub struct ColdObs {
    pub parent: NodeKey,
    pub parent_solver: Solver,
    pub parent_run: u64,
    pub child: NodeKey,
    pub child_solver: Solver,
    /// `Some(serial)` when `child` was solved fresh inside this cold-inline pass (store
    /// in `NodeCache` and assign `obs.run_serial`); `None` when reused verbatim from `prev`/cache.
    pub child_run: Option<NonZeroU64>,
    /// Its space is the question.
    pub fragment: FragmentId,
    /// True if the parent depended on child content beyond that question.
    pub ineligible: bool,
    /// True if the parent also measured this child with an unconstrained block axis
    /// (`fixed[1] = None`, `available[1] = MaxContent`, `ignore_own_size[1] = true`)
    /// and observed the same fragment summary.
    pub measure_unconstrained_block: bool,
    /// Intrinsic widths used to size the child along the main axis of a row
    /// or the cross axis of a column.
    pub intrinsic_sizes: Option<MinMaxSizes>,
    /// The parent read only the max-content width, and `intrinsic_sizes` holds the
    /// lower bound for min-content that a max-content-only question answers.
    pub max_content_only: bool,
    /// Set for a record that holds its fragment while a resize waits to be recorded.
    pub held: bool,
}

#[derive(Default)]
pub(crate) struct ColdObsSink {
    pub(crate) records: Vec<ColdObs>,
    pub(crate) bookmarks: Vec<(NodeKey, FragmentId, u64)>,
    pub(crate) pass_serial: u64,
    pub(crate) last_serial: u64,
    pub(crate) drained_questions: u32,
    #[cfg(debug_assertions)]
    pub(crate) drained_leaf_questions: u32,
}

impl ColdObsSink {
    #[inline]
    pub(crate) fn reset(&mut self, pass_serial: u64) {
        self.records.clear();
        self.bookmarks.clear();
        self.pass_serial = pass_serial;
        self.last_serial = 0;
    }

    #[inline]
    pub(crate) fn recycle(&mut self) {
        self.records.clear();
        if self.records.capacity() > 64 {
            self.records = Vec::new();
        }
        self.bookmarks.clear();
        if self.bookmarks.capacity() > 32 {
            self.bookmarks = Vec::new();
        }
        self.last_serial = 0;
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.records.clear();
        self.bookmarks.clear();
        self.last_serial = 0;
    }

    #[inline]
    pub(crate) fn take_counts(&mut self) -> (u32, u32) {
        let q = core::mem::take(&mut self.drained_questions);
        #[cfg(debug_assertions)]
        let leaf = core::mem::take(&mut self.drained_leaf_questions);
        #[cfg(not(debug_assertions))]
        let leaf = 0;
        (q, leaf)
    }
}

/// How deep cold solvers recurse on the native stack before frames take over.
pub(super) const COLD_DEPTH: u8 = 48;

/// The least budget that means the whole layout is wanted in one call.
const UNBOUNDED: u32 = u32::MAX / 2;

/// Answers a question with frames, inside a cold run.
type General<'a> =
    dyn Fn(&mut JobState, &mut Work, Question, &mut Budget) -> Option<FrameAnswer> + 'a;

/// Mutable session context for synchronous cold inline fast paths.
/// Uses the job's existing `SolverRegistry` and shared stateless dispatch frames,
/// so unused solvers link no code (P9) and deep recursion allocates no frames.
pub struct ColdContext<'a> {
    /// The job's memos, out of `state` while the context lives.
    pub leaf_memos: &'a mut Pages<LeafMemo>,
    /// The run's memos, out of `work` while the context lives.
    pub intrinsic_memos: &'a mut Pages<(bool, MinMaxSizes)>,
    pub prev: Option<FragmentId>,
    transient_decline: bool,
    recording: bool,
    /// Whether boundaries patched in place since `prev` was accepted are looked for.
    patches: bool,
    bookmarks: bool,
    registry: &'a SolverRegistry,
    state: &'a mut JobState,
    work: &'a mut Work,
    general: Option<&'a General<'a>>,
    /// The box being solved has no given width, so no child of it is answered generally.
    pub general_held: bool,
    /// Answers so far that this run's cold solvers did not work out themselves.
    pub answers_taken: u32,
    /// Whether `prev` may hold such an answer. An edit starts from an accepted layout, whose
    /// boxes were proved to stand at their sizes.
    pub prev_holds_taken: bool,
    /// Whether `prev` was made in this run, whose observations are not yet applied.
    pub prev_of_this_run: bool,
}

impl<'a> ColdContext<'a> {
    /// Whether the general solver can answer a child this run's solvers decline: the run
    /// records nothing and its budget has no end, so no answer waits for another poll.
    #[inline]
    pub fn answers_generally(&self) -> bool {
        self.general.is_some()
    }

    /// Holds general answers back while `hold` or an outer hold lasts; returns the outer
    /// one, for `general_held` afterwards.
    #[inline]
    pub fn hold_general(&mut self, hold: bool) -> bool {
        let outer = self.general_held;
        self.general_held |= hold;
        outer
    }

    /// Whether the turn only resizes a root.
    #[inline]
    pub fn resizes(&self) -> bool {
        self.state.deferred.collecting.is_some()
    }

    /// The levels this run's solvers may descend.
    #[inline]
    pub fn depth(&self) -> u8 {
        self.work.cold_depth
    }

    /// The general solver's answer for `node`, a child of a box solved `depth` levels above
    /// the deepest a cold run goes, or `None` where the asking box must decline.
    #[inline(never)]
    pub fn answer_generally(
        &mut self,
        node: NodeKey,
        solver: Solver,
        kind: QuestionKind,
        depth: u8,
        budget: &mut Budget,
    ) -> Option<FrameAnswer> {
        let general = self.general?;
        self.answers_taken += 1;
        core::mem::swap(self.leaf_memos, &mut self.state.leaf_memos);
        core::mem::swap(self.intrinsic_memos, &mut self.work.intrinsic_memos);
        let levels = core::mem::replace(&mut self.work.cold_depth, depth.saturating_sub(2));
        let q = Question { solver, node, kind };
        let answer = general(self.state, self.work, q, budget);
        self.work.cold_depth = levels;
        core::mem::swap(self.leaf_memos, &mut self.state.leaf_memos);
        core::mem::swap(self.intrinsic_memos, &mut self.work.intrinsic_memos);
        answer
    }

    /// Caches a child's layout for a later question of this run.
    #[inline(never)]
    pub fn keep_layout(&mut self, node: NodeKey, solver: Solver, id: FragmentId) {
        let arena = &self.state.arena;
        let cache = self.state.caches.cache_for(arena, node);
        cache.store(solver, CacheKind::Layout, id);
    }

    #[inline]
    fn obs(&self) -> Option<&ColdObsSink> {
        self.recording.then_some(&self.work.cold_obs)
    }
    #[inline]
    fn obs_mut(&mut self) -> Option<&mut ColdObsSink> {
        self.recording.then_some(&mut self.work.cold_obs)
    }

    /// Exact `(first, end)` dirty child index range recorded by `TX` bookmarks for
    /// `node` against `prev`, or `None` when no matching bookmark exists.
    #[inline]
    pub fn bookmark_dirty(&self, node: NodeKey, prev: FragmentId) -> Option<(usize, usize)> {
        let mark = self.state.bookmarks.get(&node).filter(|_| self.bookmarks)?;
        (mark.fragment == prev).then(|| mark.dirty_range())
    }

    /// Child indices in `node` whose fragments were patched in place (short-circuited
    /// with unchanged outer geometry) since `prev` was accepted.
    #[inline]
    pub fn bookmark_overlays(
        &self,
        node: NodeKey,
        prev: FragmentId,
    ) -> Option<&alloc::collections::BTreeSet<usize>> {
        let mark = self.state.bookmarks.get(&node).filter(|_| self.bookmarks)?;
        (mark.fragment == prev).then_some(&mark.overlays)
    }

    /// Latest accepted/patched fragment for an overlay child `node` (not retained).
    #[inline]
    pub fn patched_fragment(&self, node: NodeKey) -> Option<FragmentId> {
        let live = self.state.patched_live.get(&node).filter(|_| self.patches);
        live.map(|v| v.0)
            .or_else(|| self.state.caches.observation(&node)?.accepted())
    }

    /// Whether `node` is a boundary that held, or has one below that its answers do not hold.
    #[inline]
    pub fn has_patched(&self, node: NodeKey) -> bool {
        self.patches
            && (self.state.patched_live.contains_key(&node) || self.state.holds_patched(node))
    }

    /// Whether `fragment`, which an earlier layout placed for `node`, holds a layout that a
    /// boundary has replaced.
    #[inline]
    pub(crate) fn outdated(&self, node: NodeKey, fragment: FragmentId) -> bool {
        self.has_patched(node)
            || self.patches
                && (self.state.caches.observation(&node))
                    .is_some_and(|o| o.held == Held::Renewed && o.accepted() != Some(fragment))
    }

    /// Whether `node` stands as a layout of its container at `placed` put it, in `fragment`.
    /// A new inset moves a relative box, whose own layout keeps its epoch.
    #[inline]
    pub fn stands(
        &self,
        ctx: &StepContext<'_>,
        node: NodeKey,
        fragment: FragmentId,
        placed: Epoch,
    ) -> bool {
        let epoch = ctx.tree.epoch(node);
        ctx.tree.style_epoch(node) <= placed
            && !self.outdated(node, fragment)
            && (ctx.arena).with(fragment, |f| f.node == node && f.key.1 == epoch)
    }

    /// True iff this cold-inline pass must record `TX` observations for incremental revalidation.
    #[inline]
    pub fn recording_obs(&self) -> bool {
        self.recording
    }

    /// Asks a question whose answer no observation of this run rests on.
    #[inline]
    pub fn unrecorded<R>(&mut self, ask: impl FnOnce(&mut Self) -> R) -> R {
        let recording = core::mem::replace(&mut self.recording, false);
        let answer = ask(self);
        self.recording = recording;
        answer
    }

    /// Snapshot current `(records, bookmarks)` lengths for rollback on cold decline.
    #[inline]
    pub fn obs_mark(&self) -> (usize, usize) {
        self.obs()
            .map_or((0, 0), |s| (s.records.len(), s.bookmarks.len()))
    }

    /// Roll back recorded cold observations to `mark` after a solver declines.
    #[inline]
    pub fn truncate_obs(&mut self, mark: (usize, usize)) {
        if let Some(s) = self.obs_mut() {
            s.records.truncate(mark.0);
            s.bookmarks.truncate(mark.1);
        }
    }

    /// Allocate a fresh nonzero `run_serial` for a container or leaf solved during `TX`.
    #[inline]
    pub fn alloc_serial(&mut self) -> u64 {
        let Some(s) = self.obs_mut() else {
            return 0;
        };
        s.pass_serial = s.pass_serial.wrapping_add(1).max(1);
        s.pass_serial
    }

    /// Publish the `run_serial` assigned to the container that just completed.
    #[inline]
    pub fn set_last_serial(&mut self, serial: u64) {
        if let Some(s) = self.obs_mut() {
            s.last_serial = serial;
        }
    }

    /// Read the `run_serial` published by the child container that just completed.
    #[inline]
    pub fn last_serial(&self) -> u64 {
        self.obs().map_or(0, |s| s.last_serial)
    }

    /// Record one child answer observed during a `TX` cold-inline pass.
    #[inline]
    pub fn record_obs(&mut self, obs: ColdObs) {
        if let Some(s) = self.obs_mut() {
            s.records.push(obs);
        }
    }

    /// Keep a block bookmark for `node` when this `TX` cold-inline pass completes.
    #[inline]
    pub fn record_bookmark(&mut self, node: NodeKey, fragment: FragmentId, serial: u64) {
        if let Some(s) = self.obs_mut() {
            if serial != 0 {
                s.bookmarks.push((node, fragment, serial));
            }
        }
    }

    /// Whether this pass records each run anew, so that no serial of an earlier one stands.
    #[inline]
    pub(crate) fn records_anew(&self) -> bool {
        self.prev_of_this_run || self.state.deferred.over_waiting()
    }

    /// The serial of the run that made `node`'s `prev`, or `None` when no observation of
    /// that run is applied, or a later run has replaced them: `prev` can be an older answer
    /// that a parent found again.
    #[inline]
    pub fn prev_serial(&self, node: NodeKey) -> Option<u64> {
        if self.records_anew() {
            return None;
        }
        // Every child records anew what a run asks that shares another serial.
        let joins = self.work.joins.filter(|_| self.work.stack.is_empty());
        self.state
            .caches
            .observation(&node)
            .filter(|o| o.accepted() == self.prev && !o.mixed())
            .map(|o| o.run_serial)
            .filter(|&s| s != 0 && (joins.is_none_or(|run| run == s)))
    }

    /// Whether the child's observation from the container's last run records all that `obs`
    /// does. Both name the same layout, which the container may now read more of.
    pub fn observed(&self, obs: &ColdObs) -> bool {
        if !obs.ineligible && obs.intrinsic_sizes.is_none() && !obs.measure_unconstrained_block {
            return true;
        }
        self.state.caches.observation(&obs.child).is_some_and(|o| {
            // Another layout may have been asked with other sizes.
            if o.several_layouts() {
                return false;
            }
            let asked = |found: fn(&ObservedEntry, &ColdObs) -> bool| {
                o.questions.iter().any(|q| found(q, obs))
            };
            o.missed != Missed::Nothing
                || !obs.ineligible
                    && (!obs.measure_unconstrained_block
                        || asked(|q, _| matches!(q, ObservedEntry::Box(CacheKind::Measure, ..))))
                    && (obs.intrinsic_sizes.is_none()
                        || asked(|q, obs| match q {
                            ObservedEntry::Intrinsic(_, a) => {
                                obs.max_content_only || !a.input().max_content_only
                            }
                            ObservedEntry::Box(..) => false,
                        }))
        })
    }

    /// True iff this cold-inline pass has any cached node entries to probe.
    #[inline]
    pub fn has_caches(&self) -> bool {
        !self.state.caches.is_empty()
    }

    /// Whether an answer for `node` may be cached.
    #[inline]
    pub fn has_cache(&self, node: NodeKey) -> bool {
        self.has_caches() && self.state.caches.contains_key(&node)
    }

    /// Look up an already-cached `Layout` fragment for `node` in `space`,
    /// returning a retained `FragmentId` on hit (e.g. a boundary already revalidated in `TX`).
    #[inline]
    pub fn lookup_cached(
        &mut self,
        ctx: &StepContext<'_>,
        (node, info): (NodeKey, &NodeInfo<'_>),
        space: &ConstraintSpace,
    ) -> Option<FragmentId> {
        let arena = ctx.arena;
        self.state.renew(ctx.tree, node);
        let cache = self.state.caches.get(&node)?;
        let id = cache.layout_in(info.style.display.child_solver(), info, space)?;
        arena.retain(id);
        Some(id)
    }

    /// True if `node` already dynamically declined cold-inline during this layout run.
    #[inline(always)]
    pub fn is_declined(&self, node: NodeKey) -> bool {
        !self.work.cold_declined.is_empty() && self.work.cold_declined.contains(&node)
    }

    /// Record that `node` dynamically declined cold-inline during this layout run.
    #[inline]
    pub fn mark_declined(&mut self, node: NodeKey) {
        self.work.cold_declined.insert(node);
    }

    /// Signal that the current cold decline was transient (budget or recursion depth),
    /// so the caller should not mark this node declined for the rest of the run.
    #[inline]
    pub fn mark_transient_decline(&mut self) {
        self.transient_decline = true;
    }

    #[inline]
    pub fn take_transient_decline(&mut self) -> bool {
        core::mem::replace(&mut self.transient_decline, false)
    }

    /// True iff `solver` is registered with a built-in frame that permits
    /// synchronous inline child evaluation (never true for custom, reference,
    /// configured, or unlinked solvers).
    #[inline(always)]
    pub fn has_builtin(&mut self, solver: Solver) -> bool {
        check_builtin(self.registry, self.state, solver)
    }

    /// True iff default measured leaves are registered with no configured
    /// per-job override.
    #[inline(always)]
    pub fn has_builtin_leaf(&self) -> bool {
        self.registry.is_default() && self.registry.has_leaf_factory()
    }

    /// Ask `solver` to answer `kind` synchronously via its cold inline fast path,
    /// optionally reusing clean children from `prev`.
    /// Returns `None` when the solver declines or is not registered.
    #[inline]
    pub fn try_answer(
        &mut self,
        solver: Solver,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        prev: Option<FragmentId>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        if ctx.provisional.is_some()
            || !self.has_builtin(solver)
            || (!self.work.cold_declined.is_empty() && self.work.cold_declined.contains(&ctx.node))
        {
            return None;
        }
        let slot = Work::pool_slot(solver)?;
        let frame = self.state.cold_dispatch[slot].as_ref()?.clone();
        let saved_prev = core::mem::replace(&mut self.prev, prev);
        let saved_transient = core::mem::replace(&mut self.transient_decline, false);
        let obs_mark = self.obs_mark();
        let res = frame.try_answer_cold_inline(kind, ctx, self, budget);
        let transient = core::mem::replace(&mut self.transient_decline, saved_transient);
        self.prev = saved_prev;
        if !matches!(res, Some(Ok(_))) {
            self.truncate_obs(obs_mark);
        }
        if res.is_none() && !transient && can_memo_decline(kind) {
            self.work.cold_declined.insert(ctx.node);
        }
        res
    }
}

#[inline]
fn can_memo_decline(kind: &QuestionKind) -> bool {
    matches!(
        kind,
        QuestionKind::Layout(sp) | QuestionKind::Measure(sp)
            if sp.available[0] != Available::MinContent
                && sp.available[1] != Available::MinContent
    )
}

#[inline]
fn check_builtin(registry: &SolverRegistry, state: &mut JobState, solver: Solver) -> bool {
    if !registry.is_default() {
        return false;
    }
    let Some(slot) = Work::pool_slot(solver) else {
        return false;
    };
    if state.builtin_solvers[slot] != 0 {
        return state.builtin_solvers[slot] == 2;
    }
    probe_builtin(registry, state, solver, slot)
}

#[cold]
#[inline(never)]
fn probe_builtin(
    registry: &SolverRegistry,
    state: &mut JobState,
    solver: Solver,
    slot: usize,
) -> bool {
    let q = Question {
        solver,
        node: NodeKey::default(),
        kind: QuestionKind::Layout(ConstraintSpace::default()),
    };
    let ok = match registry.frame_non_leaf(&q) {
        Ok(mut f) => {
            let allowed = f.allows_cold_inline_dispatch();
            if f.prepare_for_pool() {
                state.cold_dispatch[slot] = Some(Rc::from(f));
            }
            allowed && state.cold_dispatch[slot].is_some()
        }
        Err(_) => false,
    };
    state.builtin_solvers[slot] = if ok { 2 } else { 1 };
    ok
}

/// For each run of a cold pass, which counted on from this serial, the serial it shares with
/// an earlier run of its box, or 0.
#[derive(Clone, Copy)]
pub(crate) struct Shared<'a>(pub(crate) u64, pub(crate) &'a [u64]);

impl Shared<'_> {
    fn with(self, run: u64) -> Option<u64> {
        let at = run.checked_sub(self.0 + 1)?;
        self.1.get(at as usize).copied().filter(|&run| run != 0)
    }
}

impl<T: LayoutTree> Asking<'_, T> {
    #[inline]
    pub(crate) fn has_builtin_solver(&mut self, solver: Solver) -> bool {
        check_builtin(self.registry, self.state, solver)
    }

    #[inline(never)]
    pub(crate) fn drain_cold_observations(
        &mut self,
        work: &mut Work,
        (layout, kind): (FragmentId, CacheKind),
        joins: Option<u64>,
    ) -> u64 {
        let serial = work.cold_obs.last_serial;
        if serial == 0 {
            return if let Some(run) = joins {
                run
            } else if kind == CacheKind::Layout {
                self.state.pass_serial = self.state.pass_serial.wrapping_add(1).max(1);
                self.state.pass_serial
            } else {
                0
            };
        }
        work.cold_obs.last_serial = 0;
        let mut records = core::mem::take(&mut work.cold_obs.records);
        let base = self.state.pass_serial;
        self.state.pass_serial = work.cold_obs.pass_serial;
        // The records of a pass that waits join nothing, so a resize looks for nothing to join.
        let waits = self.state.deferred.collecting.is_some();
        let shared = if joins.is_some() || self.state.any_standing && !waits {
            self.shared_runs(&records, base, joins.map(|joins| (serial, joins)))
        } else {
            Vec::new()
        };
        let shared = Shared(base, &shared);
        let asked = &mut work.cold_obs.drained_questions;
        *asked = asked.saturating_add(records.len() as u32);
        #[cfg(debug_assertions)]
        {
            let leaves = records
                .iter()
                .filter(|rec| self.tree.node_info(rec.child).has_leaf);
            let asked = &mut work.cold_obs.drained_leaf_questions;
            *asked = asked.saturating_add(leaves.count() as u32);
        }
        if let Some(root) = self.state.deferred.collecting {
            self.keep_records(root, (layout, serial), base, records);
        } else {
            self.apply_records(&records, shared);
            records.clear();
            if records.capacity() <= 64 {
                work.cold_obs.records = records;
            }
        }
        let mut bookmarks = core::mem::take(&mut work.cold_obs.bookmarks);
        for (bnode, bfrag, bserial) in bookmarks.drain(..) {
            self.state.bookmarks.keep(
                &self.state.arena,
                bnode,
                bfrag,
                shared.with(bserial).unwrap_or(bserial),
            );
        }
        if bookmarks.capacity() <= 64 {
            work.cold_obs.bookmarks = bookmarks;
        }
        shared.with(serial).unwrap_or(serial)
    }

    /// Whether a fast run of `node` recorded less of a child than it read of it. An edit below
    /// such a child goes on to `node`.
    pub(crate) fn leaves_gaps(&self, node: NodeKey) -> bool {
        self.state
            .caches
            .observation(&node)
            .is_some_and(|obs| obs.gaps())
    }

    /// Records what the boxes of a cold pass asked.
    pub(crate) fn apply_records(&mut self, records: &[ColdObs], shared: Shared<'_>) {
        let mut last_parent: Option<(NodeKey, Epoch)> = None;
        for rec in records {
            let info = self.tree.node_info(rec.child);
            if rec.child_run.is_some() {
                let cache = self.state.caches.cache_for(&self.state.arena, rec.child);
                cache.store(rec.child_solver, CacheKind::Layout, rec.fragment);
            }
            let parent_epoch = match last_parent {
                Some((p, ep)) if p == rec.parent => ep,
                _ => {
                    let ep = self.tree.epoch(rec.parent);
                    last_parent = Some((rec.parent, ep));
                    ep
                }
            };
            if rec.ineligible {
                if let Some(obs) = self.state.caches.observation_mut(&rec.parent) {
                    obs.set_gaps();
                }
            }
            let joins = shared.with(rec.parent_run);
            let caller = Some(&Caller {
                node: rec.parent,
                solver: rec.parent_solver,
                epoch: parent_epoch,
                run: joins.unwrap_or(rec.parent_run),
                joined: joins.is_some(),
                earlier: joins.is_some_and(|run| run <= self.state.txn.run_before),
                measuring: false,
            });
            let run = rec.child_run.map(NonZeroU64::get);
            let child_run = run.map(|run| shared.with(run).unwrap_or(run));
            let space_id = self.state.arena.with(rec.fragment, |f| f.key.0);
            let space = (rec.intrinsic_sizes.is_some() || rec.measure_unconstrained_block)
                .then(|| self.state.arena.space(space_id));
            let intrinsic_input = rec.intrinsic_sizes.map(|sizes| {
                let space = space.unwrap();
                let inp = IntrinsicInput {
                    writing: info.style.writing,
                    env: space.env,
                    percent_basis: space.percent_basis,
                    orthogonal_flow: space.orthogonal_flow,
                    epoch: info.epoch,
                    max_content_only: rec.max_content_only,
                    ..Default::default()
                }
                .normalize_for(
                    rec.child_solver,
                    info.deps,
                    info.hints,
                    info.style,
                    info.has_leaf,
                );
                (inp, sizes)
            });
            let measure_space = rec.measure_unconstrained_block.then(|| {
                let mut msp = space.unwrap();
                msp.fixed[1] = None;
                msp.available[1] = Available::MaxContent;
                msp.ignore_own_size[1] = true;
                self.state
                    .arena
                    .intern_space_for(&msp, info.deps, info.hints)
            });
            let child_epoch = info.epoch;
            if let Some((inp, sizes)) = intrinsic_input {
                self.record_observation_inner(
                    caller,
                    rec.child,
                    rec.child_solver,
                    CacheInput::Intrinsic(inp),
                    FrameAnswer::Intrinsic(sizes),
                    None,
                    rec.ineligible,
                );
            }
            if let Some(ms_id) = measure_space {
                self.record_observation_inner(
                    caller,
                    rec.child,
                    rec.child_solver,
                    CacheInput::Box(CacheKind::Measure, ms_id, child_epoch),
                    FrameAnswer::Layout(rec.fragment),
                    None,
                    rec.ineligible,
                );
                self.state.arena.release_space(ms_id);
            }
            self.record_observation_inner(
                caller,
                rec.child,
                rec.child_solver,
                CacheInput::Box(CacheKind::Layout, space_id, child_epoch),
                FrameAnswer::Layout(rec.fragment),
                child_run,
                rec.ineligible,
            );
            #[cfg(debug_assertions)]
            if rec.ineligible {
                let obs = self.state.caches.observation(&rec.child);
                let stops = obs.is_some_and(|obs| obs.missed == Missed::Nothing);
                assert!(!stops, "{:?} has a gap and is a boundary", rec.child);
            }
        }
    }

    /// What `Shared` holds for a pass that counted on from `base`. `own` is the pass's own run
    /// and the serial it shares.
    #[inline(never)]
    fn shared_runs(&self, records: &[ColdObs], base: u64, own: Option<(u64, u64)>) -> Vec<u64> {
        let at = |run: u64| run.checked_sub(base + 1).map(|at| at as usize);
        let mut shared = alloc::vec![0; (self.state.pass_serial - base) as usize];
        if let Some((at, joins)) = own.and_then(|(run, joins)| Some((at(run)?, joins))) {
            shared[at] = joins;
        }
        // A box's answer is recorded after what it asked.
        for rec in records.iter().rev() {
            let Some(run) = rec.child_run.and_then(|run| at(run.get())) else {
                continue;
            };
            let joins = at(rec.parent_run).map(|at| shared[at]);
            // A caller that shares nothing holds only what stands.
            if joins == Some(0)
                && (self.state.caches.observation(&rec.child)).is_none_or(|o| o.standing == 0)
            {
                continue;
            }
            let joins = joins.filter(|&run| run != 0);
            let caller = Caller {
                node: rec.parent,
                solver: rec.parent_solver,
                epoch: self.tree.epoch(rec.parent),
                run: joins.unwrap_or(rec.parent_run),
                joined: joins.is_some(),
                earlier: joins.is_some_and(|run| run <= self.state.txn.run_before),
                measuring: false,
            };
            if let Some(joins) = self.state.joins(rec.child, &caller) {
                shared[run] = joins;
            }
        }
        shared
    }

    #[inline]
    pub(crate) fn try_ask_inline(
        &mut self,
        work: &mut Work,
        q: &Question,
        input: CacheInput,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        let slot = Work::pool_slot(q.solver)?;
        if self.state.builtin_solvers[slot] == 0 {
            probe_builtin(self.registry, self.state, q.solver, slot);
        }
        let frame = self.state.cold_dispatch[slot].as_ref()?.clone();
        let key = match input {
            CacheInput::Box(_, s, e) => Some((s, e)),
            _ => None,
        };
        let record_tx_cold = work.record_observations
            && budget.remaining > 1
            && match input {
                CacheInput::Box(CacheKind::Layout, ..) => {
                    !self.state.patched_live.contains_key(&q.node) || !self.leaves_gaps(q.node)
                }
                _ => false,
            };
        let any_patched = self.state.any_patched_descendant || !self.state.patched_live.is_empty();
        let whole = !work.record_observations && !any_patched && budget.remaining >= UNBOUNDED;
        let prev_for_node = if record_tx_cold {
            self.state
                .caches
                .observation(&q.node)
                .and_then(|o| o.accepted())
        } else if work.dirty_prev.is_empty() {
            // Asked again in a run that records nothing, a box reuses what its last answer can.
            whole
                .then(|| {
                    self.state
                        .caches
                        .get(&q.node)?
                        .latest_layout(self.tree.epoch(q.node))
                })
                .flatten()
        } else {
            work.dirty_prev
                .iter()
                .find(|(n, _)| *n == q.node)
                .map(|(_, id)| *id)
        };
        let allow_cold = self.state.builtin_solvers[slot] == 2
            && (!work.record_observations || record_tx_cold)
            && (matches!(q.kind, QuestionKind::Intrinsic(_))
                || !work.cold_declined.contains(&q.node));
        let arena = self.state.arena.clone();
        let ctx = StepContext {
            prior: None,
            tree: self.tree,
            arena: &arena,
            node: q.node,
            key,
            child: None,
            child_proof: None,
            provisional: None,
            shaping: &[],
            inline_cache: None,
        };
        // A turn that lays out in slices also applies its records as it goes.
        if budget.remaining < UNBOUNDED {
            self.state.deferred.collecting = None;
        }
        if record_tx_cold && allow_cold {
            work.cold_obs.reset(self.state.pass_serial);
            if self.state.deferred.over_waiting() {
                let last = self.state.deferred.waiting.last().map(|r| r.records.len());
                work.cold_obs.records.reserve_exact(last.unwrap_or(0));
            }
        } else {
            work.cold_obs.clear();
        }
        let general = |state: &mut JobState, work: &mut Work, q, budget: &mut Budget| {
            let (tree, registry) = (self.tree, self.registry);
            let mut asking = Asking {
                tree,
                registry,
                state,
            };
            asking.answer_whole(work, q, budget)
        };
        let mut leaf_memos = core::mem::take(&mut self.state.leaf_memos);
        let mut intrinsic_memos = core::mem::take(&mut work.intrinsic_memos);
        let mut cold = ColdContext {
            leaf_memos: &mut leaf_memos,
            intrinsic_memos: &mut intrinsic_memos,
            prev: prev_for_node,
            transient_decline: false,
            recording: record_tx_cold && allow_cold,
            patches: any_patched,
            bookmarks: true,
            registry: self.registry,
            state: self.state,
            work,
            general: whole.then_some(&general),
            general_held: false,
            answers_taken: 0,
            prev_holds_taken: !(record_tx_cold && allow_cold),
            prev_of_this_run: false,
        };
        let mut used_cold = false;
        let inline_res = frame.try_answer_inline(&q.kind, &ctx, budget).or_else(|| {
            if !allow_cold {
                return None;
            }
            let res = frame.try_answer_cold_inline(&q.kind, &ctx, &mut cold, budget);
            let transient = cold.take_transient_decline();
            match &res {
                Some(Ok(_)) => used_cold = true,
                None if !transient && can_memo_decline(&q.kind) => cold.mark_declined(q.node),
                _ => {}
            }
            res
        });
        self.state.leaf_memos = leaf_memos;
        work.intrinsic_memos = intrinsic_memos;
        if used_cold {
            work.used_cold = true;
        } else {
            work.cold_obs.clear();
        }
        inline_res
    }

    #[cold]
    #[inline(never)]
    fn seed_caches_along_dirty_path(
        &mut self,
        root_frag: FragmentId,
        seed_caches: bool,
        dirty_prev: &mut Vec<(NodeKey, FragmentId)>,
    ) {
        let mut stack = Vec::with_capacity(8);
        let mut children = Vec::new();
        stack.push(root_frag);
        while let Some(fid) = stack.pop() {
            children.clear();
            self.state.arena.with(fid, |f| {
                children.extend(f.children.iter().map(|c| c.fragment));
            });
            for &cid in &children {
                let (cnode, cspace, cepoch, cprov, has_children) =
                    self.state.arena.with(cid, |f| {
                        (
                            f.node,
                            f.key.0,
                            f.key.1,
                            f.provisional,
                            !f.children.is_empty(),
                        )
                    });
                if !self.tree.contains(cnode) || cprov.is_some() || cspace == SpaceId::default() {
                    continue;
                }
                if self.tree.epoch(cnode) != cepoch {
                    if has_children {
                        if dirty_prev.len() < 64 {
                            dirty_prev.push((cnode, cid));
                        }
                        stack.push(cid);
                    }
                    continue;
                }
                if !seed_caches {
                    continue;
                }
                let cs = self.tree.style(cnode);
                if cs.position == Position::Sticky || cs.establishes_columns() {
                    continue;
                }
                let solver = match cs.display {
                    Display::Flex | Display::InlineFlex => Solver::Flex,
                    Display::Grid
                    | Display::InlineGrid
                    | Display::GridLanes
                    | Display::InlineGridLanes => Solver::Grid,
                    Display::Block => Solver::Block,
                    _ => continue,
                };
                let cache = self.state.caches.cache_for(&self.state.arena, cnode);
                if cache
                    .lookup(solver, CacheKind::Layout, (cspace, cepoch))
                    .is_none()
                {
                    cache.store(solver, CacheKind::Layout, cid);
                }
            }
        }
    }

    #[inline]
    pub(crate) fn tx_root_cold_ok(&self, work: &Work, q: &Question, input: CacheInput) -> bool {
        !work.record_observations
            || (q.solver == Solver::Grid
                && matches!(
                    input,
                    CacheInput::Box(CacheKind::Layout | CacheKind::Measure, ..)
                )
                && !self.state.patched_live.contains_key(&q.node)
                && (self.state.bookmarks.get(&q.node).is_none()
                    || self.tree.style(q.node).display.is_grid_lanes()))
    }

    #[inline(never)]
    pub(crate) fn try_root_cold(
        &mut self,
        w: &mut Work,
        kind: QuestionKind,
        budget: &mut Budget,
    ) -> Option<Result<(), LayoutRefusal>> {
        if !self.registry.is_default() || budget.remaining <= 1 {
            return None;
        }
        let top = w.stack.pop()?;
        let is_tx_grid_box = w.record_observations
            && top.solver_id == Solver::Grid
            && matches!(
                top.input,
                CacheInput::Box(CacheKind::Layout | CacheKind::Measure, ..)
            )
            && !self.state.patched_live.contains_key(&top.node);
        let record_tx_cold =
            is_tx_grid_box && matches!(top.input, CacheInput::Box(CacheKind::Layout, ..));
        if (w.record_observations && !is_tx_grid_box)
            || top.provisional.is_some()
            || !top.solver.allows_cold_inline_dispatch()
        {
            w.stack.push(top);
            return None;
        }
        let key = match top.input {
            CacheInput::Box(_, s, e) => Some((s, e)),
            _ => None,
        };
        let prev_root = if is_tx_grid_box {
            self.state
                .caches
                .observation(&top.node)
                .and_then(|o| o.accepted())
        } else if !self.state.txn.active && !self.state.any_patched_descendant {
            self.state
                .accepted
                .filter(|&p| self.state.arena.with(p, |f| f.node == top.node))
        } else {
            None
        };
        if record_tx_cold {
            w.cold_obs.reset(self.state.pass_serial);
        } else {
            w.cold_obs.clear();
        }
        let any_patched = self.state.any_patched_descendant || !self.state.patched_live.is_empty();
        let arena = self.state.arena.clone();
        let ctx = StepContext {
            prior: None,
            tree: self.tree,
            arena: &arena,
            node: top.node,
            key,
            child: None,
            child_proof: None,
            provisional: top.provisional,
            shaping: &[],
            inline_cache: None,
        };
        let mut leaf_memos = core::mem::take(&mut self.state.leaf_memos);
        let mut intrinsic_memos = core::mem::take(&mut w.intrinsic_memos);
        let mut cold = ColdContext {
            leaf_memos: &mut leaf_memos,
            intrinsic_memos: &mut intrinsic_memos,
            prev: prev_root,
            transient_decline: false,
            recording: record_tx_cold,
            patches: is_tx_grid_box && any_patched,
            bookmarks: is_tx_grid_box,
            registry: self.registry,
            state: self.state,
            work: w,
            general: None,
            general_held: false,
            answers_taken: 0,
            prev_holds_taken: !record_tx_cold,
            prev_of_this_run: false,
        };
        let res = top
            .solver
            .try_answer_cold_inline(&kind, &ctx, &mut cold, budget);
        self.state.leaf_memos = leaf_memos;
        w.intrinsic_memos = intrinsic_memos;
        match res {
            Some(Ok(answer)) => {
                w.used_cold = true;
                w.recycle_frame(top.solver_id, top.solver);
                self.finish_inline_answer(
                    w,
                    top.caller.as_ref(),
                    top.node,
                    top.solver_id,
                    top.input,
                    answer,
                );
                Some(Ok(()))
            }
            Some(Err(e)) => {
                w.cold_obs.clear();
                if let CacheInput::Box(_, id, _) = top.input {
                    self.state.arena.release_space(id);
                }
                Some(Err(e))
            }
            None => {
                w.cold_obs.clear();
                if budget.remaining > 1 {
                    w.cold_declined.insert(top.node);
                }
                if !is_tx_grid_box {
                    if let Some(prev) = prev_root {
                        let (prev_space, prev_epoch) =
                            self.state.arena.with(prev, |f| (f.key.0, f.key.1));
                        if key.is_some_and(|(s, e)| s == prev_space && e != prev_epoch) {
                            w.warm_same_space = true;
                            let seed_caches = self.state.last_layout_used_cold;
                            self.seed_caches_along_dirty_path(prev, seed_caches, &mut w.dirty_prev);
                            if seed_caches {
                                self.state.last_layout_used_cold = false;
                            }
                        }
                    }
                }
                w.stack.push(top);
                None
            }
        }
    }

    #[inline(never)]
    pub(crate) fn finish_inline_answer(
        &mut self,
        work: &mut Work,
        caller: Option<&Caller>,
        node: NodeKey,
        solver: Solver,
        input: CacheInput,
        answer: FrameAnswer,
    ) {
        if !self.state.bookmarks.is_empty() {
            self.state.bookmarks.remove(&self.state.arena, &node);
        }
        let layout = matches!(input, CacheInput::Box(CacheKind::Layout, ..));
        let joins = match caller {
            Some(caller) if layout => self.state.joins(node, caller),
            Some(_) => None,
            None => work.joins,
        };
        if layout && joins.is_none() && !self.state.txn.isolated.is_empty() {
            self.state.txn.isolated.remove(&node);
        }
        match (answer, input) {
            (FrameAnswer::Layout(id), CacheInput::Box(kind, space, epoch)) => {
                let cache = self.state.caches.cache_for(&self.state.arena, node);
                let (proof, f_prov) = cache.store_finished(
                    solver,
                    kind,
                    id,
                    space,
                    epoch,
                    !self.state.txn.active && !work.record_observations,
                );
                if work.record_observations {
                    let serial = self.drain_cold_observations(work, (id, kind), joins);
                    if work.stack.is_empty() {
                        self.state.last_root_run_serial = serial;
                    } else {
                        self.record_observation(caller, node, solver, input, answer, Some(serial));
                    }
                }
                if let Some(parent) = work.stack.last_mut() {
                    parent.provisional = parent.provisional.max(f_prov);
                }
                work.answer = Some(Ok(answer));
                work.answer_proof = Some(proof);
            }
            (FrameAnswer::Intrinsic(s), CacheInput::Intrinsic(k)) => {
                self.state
                    .caches
                    .cache_for(&self.state.arena, node)
                    .store_intrinsic(solver, k, s);
                if work.record_observations && !work.stack.is_empty() {
                    self.record_observation(caller, node, solver, input, answer, Some(0));
                }
                work.answer = Some(Ok(answer));
            }
            _ => panic!("solver answered a different question"),
        }
    }
}
