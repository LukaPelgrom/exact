//! A session runs one stack of solver frames between mutation turns.
use crate::incremental::{finished, Held};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;
mod ask;
mod cold;
mod registry;
mod shaping;
use crate::no_std_collections::HashMap;
use alloc::{
    collections::{BTreeMap, LinkedList, VecDeque},
    rc::Rc,
};
pub(crate) use ask::Asking;
pub(crate) use cold::Shared;
pub use cold::{ColdContext, ColdObs};
use core::cell::RefCell;
pub(crate) use shaping::ShapeStore;

/// The current allowance of a suspended layout operation. Only its caller refills it.
#[derive(Default)]
pub struct LayoutCheckpoints(core::cell::Cell<Budget>);

impl LayoutCheckpoints {
    /// One poll of a suspended operation: one charge of `budget` at most, whatever the
    /// budget, so the run between two returns is one bounded part and a caller with
    /// more to spend polls again (LLP 1186 §3.1).
    pub fn poll<F: core::future::Future + ?Sized>(
        &self,
        task: core::pin::Pin<&mut F>,
        budget: &mut Budget,
    ) -> core::task::Poll<F::Output> {
        let withheld = budget.remaining.saturating_sub(1);
        budget.remaining -= withheld;
        self.0.set(*budget);
        let result = task.poll(&mut core::task::Context::from_waker(
            core::task::Waker::noop(),
        ));
        *budget = self.0.get();
        budget.remaining += withheld;
        result
    }

    pub async fn charge(&self) {
        self.advance(|budget| budget.charge(1).then_some(())).await
    }

    pub(crate) async fn advance<T>(&self, mut step: impl FnMut(&mut Budget) -> Option<T>) -> T {
        core::future::poll_fn(|_| {
            let mut budget = self.0.get();
            if budget.remaining == 0 {
                return core::task::Poll::Pending;
            }
            let result = step(&mut budget);
            self.0.set(budget);
            result.map_or(core::task::Poll::Pending, core::task::Poll::Ready)
        })
        .await
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Budget {
    pub remaining: u32,
    pub spent: u32,
    #[cfg(debug_assertions)]
    pub flex_paths: Option<FlexPathCounts>,
    #[cfg(debug_assertions)]
    pub layout_work: LayoutWork,
}
impl Budget {
    pub fn new(units: u32) -> Self {
        Self {
            remaining: units,
            spent: 0,
            #[cfg(debug_assertions)]
            flex_paths: None,
            #[cfg(debug_assertions)]
            layout_work: LayoutWork::default(),
        }
    }
    pub fn charge(&mut self, units: u32) -> bool {
        if units > self.remaining {
            return false;
        }
        self.remaining -= units;
        self.spent = self.spent.saturating_add(units);
        true
    }
}
#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlexPathCounts {
    pub node: NodeKey,
    pub stack: u32,
    pub general: u32,
}
/// Actual solver visits in a development layout budget.
#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutWork {
    pub line_boxes: u32,
    pub inline_pieces: u32,
    pub grid_ratio_items: u32,
    pub grid_limit_tracks: u32,
    pub flex_items: u32,
    /// Items read for a container's content width.
    pub content_width_items: u32,
    pub flex_baseline_items: u32,
    pub child_questions: u32,
    pub cyclic_leaf_maxima: u32,
    pub cyclic_leaf_preferred: u32,
    pub aligned_block_records: u32,
    pub scroll_rectangles: u32,
    pub exclusion_visits: u32,
    pub column_answers: u32,
    pub column_placements: u32,
    pub column_overflow_tracks: u32,
    pub column_static_probes: u32,
    pub column_static_anchors: u32,
    pub column_position_probes: u32,
    pub column_position_pieces: u32,
    /// Pieces of columns taken back from the container's column record.
    pub column_retained: u32,
    /// Siblings a block frame reads to keep positioned boxes in an inline
    /// run, and atomics of each line that holds one.
    pub positioned_place_reads: u32,
}
#[derive(Debug)]
pub struct AcceptedLayout {
    pub root: FragmentId,
    pub receipt: LayoutReceipt,
}
#[derive(Debug)]
pub enum Poll {
    Yielded,
    NeedsShaping(ShapeBatch),
    Done(AcceptedLayout),
    Refused(LayoutRefusal),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuestionKind {
    Layout(ConstraintSpace),
    Measure(ConstraintSpace),
    Intrinsic(IntrinsicInput),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameAnswer {
    Layout(FragmentId),
    Intrinsic(MinMaxSizes),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutRefusal {
    UnlinkedSolver(&'static str),
    UnsupportedSpace,
    UnsupportedFragmentation(&'static str),
    Busy,
    UnknownNode,
    UnsupportedWritingMode,
    MisplacedFlexItemKeywords,
    GridTrackLimit { maximum: usize },
    InvalidLength(UnitDiagnostic),
    Leaf(LeafFailure),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Solver {
    Block,
    Flex,
    Grid,
    Table,
    Sticky,
    Columns,
    Shapes,
    Balance,
}
#[derive(Clone, Debug)]
pub struct Question {
    pub solver: Solver,
    pub node: NodeKey,
    pub kind: QuestionKind,
}
pub type SolverFactory = fn(NodeKey, &QuestionKind) -> Result<Box<dyn SolverFrame>, LayoutRefusal>;
type LeafFrameFactory = fn(&QuestionKind, Option<Rc<dyn MeasureLeaf>>) -> Box<dyn SolverFrame>;
type LeafInlineAnswer = fn(
    &QuestionKind,
    Option<&dyn MeasureLeaf>,
    &StepContext<'_>,
    Epoch,
    &mut Pages<LeafMemo>,
    &mut Budget,
) -> Result<FrameAnswer, LayoutRefusal>;
struct LeafFactory {
    frame: LeafFrameFactory,
    answer: LeafInlineAnswer,
    apply_offer: fn(&dyn LayoutTree, NodeKey, &mut ConstraintSpace) -> Result<(), LayoutRefusal>,
}
type ConfiguredFactory = dyn Fn(&Question) -> Option<Result<Box<dyn SolverFrame>, LayoutRefusal>>;
pub struct SolverRegistry {
    pub block: SolverFactory,
    pub flex: SolverFactory,
    pub grid: SolverFactory,
    pub table: SolverFactory,
    pub sticky: SolverFactory,
    pub columns: SolverFactory,
    pub shapes: SolverFactory,
    pub balance: SolverFactory,
    configured: Option<Box<ConfiguredFactory>>,
    configured_active: Option<Box<dyn Fn() -> bool>>,
    leaf: Option<&'static LeafFactory>,
}
impl From<UnitDiagnostic> for LayoutRefusal {
    fn from(error: UnitDiagnostic) -> Self {
        Self::InvalidLength(error)
    }
}
impl From<UnitDiagnostic> for FrameStep {
    fn from(error: UnitDiagnostic) -> Self {
        Self::Refuse(LayoutRefusal::InvalidLength(error))
    }
}
pub trait SolverFrame {
    /// Keep a finished layout only when each direct child's offer is independent.
    fn finished_children(&self, _: CompletedChildren<'_>) {}
    /// Prepare a run from that layout under the same constraint space.
    fn resume(&mut self, _: &SavedChildren<'_>) -> bool {
        false
    }
    /// Release arena references and trim oversized scratch buffers before entering
    /// the current layout's reusable frame pool.
    fn prepare_for_pool(&mut self) -> bool {
        false
    }
    /// Reinitialize a pooled frame for a new node and question, reusing its heap
    /// allocation and scratch vectors.
    fn recycle(&mut self, _node: NodeKey, _kind: &QuestionKind) -> bool {
        false
    }
    /// Answers a simple empty box inline without popping or resetting the pooled frame.
    fn try_answer_inline(
        &self,
        _kind: &QuestionKind,
        _ctx: &StepContext<'_>,
        _budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        None
    }
    /// True only for built-in solvers whose box semantics match synchronous
    /// inline child evaluation; custom and reference frames return `false`.
    fn allows_cold_inline_dispatch(&self) -> bool {
        false
    }
    /// Synchronous fast-path for simple containers when per-child
    /// incremental observations are not being recorded.
    fn try_answer_cold_inline(
        &self,
        _kind: &QuestionKind,
        _ctx: &StepContext<'_>,
        _cold: &mut ColdContext<'_>,
        _budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        None
    }
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeFailure {
    Unavailable,
    SessionClosed,
    InvalidReply,
}
pub type ShapeResult = Result<Rc<ShapedRun>, ShapeFailure>;
pub struct StepContext<'a> {
    pub prior: Option<ChildAnswers<'a>>,
    pub tree: &'a dyn LayoutTree,
    pub arena: &'a FragmentArena,
    pub node: NodeKey,
    pub key: Option<(SpaceId, Epoch)>,
    /// Borrowed until the frame asks its next question or returns.
    pub child: Option<Result<FrameAnswer, LayoutRefusal>>,
    pub child_proof: Option<HeightProof>,
    pub provisional: Option<EstimateRevision>,
    /// Batch order, including any previously cached runs.
    pub shaping: &'a [ShapeResult],
    pub inline_cache: Option<&'a InlineCacheSlot>,
}
pub enum FrameStep {
    Continue,
    Ask(Question),
    Shape(Vec<(NodeKey, ShapeInput)>),
    /// A layout answer transfers one arena reference to the runner.
    Finish(FrameAnswer),
    Refuse(LayoutRefusal),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stale;
#[derive(Clone, Copy)]
pub(crate) enum CacheInput {
    Box(CacheKind, SpaceId, Epoch),
    Intrinsic(IntrinsicInput),
}
impl CacheInput {
    pub(crate) fn release(self, arena: &FragmentArena) {
        if let Self::Box(_, space, _) = self {
            arena.release_space(space);
        }
    }
}
pub(crate) struct ActiveFrame {
    pub(crate) poolable: bool,
    pub(crate) solver_id: Solver,
    pub(crate) node: NodeKey,
    pub(crate) caller: Option<Caller>,
    pub(crate) run_serial: u64,
    /// The serial it shares with an earlier run (`Caller::joined`).
    pub(crate) joins: Option<u64>,
    pub(crate) input: CacheInput,
    pub(crate) solver: Box<dyn SolverFrame>,
    pub(crate) shaping: Vec<ShapeResult>,
    pub(crate) provisional: Option<EstimateRevision>,
}
type Answer = Result<FrameAnswer, LayoutRefusal>;
type PendingShapes = BTreeMap<ShapeTicket, (usize, ShapeInput)>;
pub(crate) struct Posting {
    inputs: alloc::vec::IntoIter<(NodeKey, ShapeInput)>,
    batch: ShapeBatch,
    tickets: PendingShapes,
    shared_text: Option<(ShapeParagraph, ShapeParagraph)>,
    /// One comparison, kept whole from its first poll to its last: the input whose
    /// paragraph is being compared, the cached text of its hash it is compared with,
    /// and the bytes found equal so far, a part of the text a poll. The cached text is
    /// held here and not looked up again, since a reply to a cancelled batch may evict
    /// it from the cache between two polls.
    held: Option<(NodeKey, ShapeInput, ShapeParagraph, usize)>,
    /// A paragraph found to differ from the cached text of its hash.
    distinct: Option<ShapeParagraph>,
}

type RetiredWork = Rc<RefCell<LinkedList<Box<Work>>>>;

const MAX_POOLED_FRAMES: usize = 16;

#[derive(Default)]
pub(crate) struct Work {
    pub(crate) release: Option<RetiredWork>,
    pub(crate) stack: Vec<ActiveFrame>,
    pub(crate) frame_pool: [Vec<Box<dyn SolverFrame>>; 3],
    pub(crate) answer: Option<Answer>,
    pub(crate) answer_proof: Option<HeightProof>,
    pub(crate) pending_ask: Option<Question>,
    pub(crate) root_cold: Option<QuestionKind>,
    pub(crate) diff: Option<Box<ReceiptDiffJob>>,
    pub(crate) root: Option<FragmentId>,
    pub(crate) preserve_layout_root: bool,
    pub(crate) record_observations: bool,
    pub(crate) warm_same_space: bool,
    pub(crate) used_cold: bool,
    pub(crate) dirty_prev: Vec<(NodeKey, FragmentId)>,
    /// Nodes whose cold-inline path declined dynamically during this layout run.
    pub(crate) cold_declined: NodeMarks,
    pub(crate) intrinsic_memos: crate::pages::Pages<(bool, MinMaxSizes)>,
    /// The turn and the environment `intrinsic_memos` were read in.
    pub(crate) memos_of: (Epoch, EnvRevision),
    pub(crate) cold_obs: cold::ColdObsSink,
    /// What the box of the frame on top saved, while it is read: that frame waits. Only
    /// a solver that resumes knows its type.
    pub(crate) resuming: core::cell::Cell<Option<Box<dyn core::any::Any>>>,
    /// The serial the root's runs share.
    pub(crate) joins: Option<u64>,
    /// A question asked inside a cold run is being answered: an empty stack is not the root's.
    pub(crate) nested: bool,
    /// The levels a cold run may descend, less those of the cold runs it is asked inside.
    pub(crate) cold_depth: u8,
    pub(crate) next_run: u32,
    pub(crate) posting: Option<Box<dyn shaping::ShapePost>>,
    pub(crate) requested: usize,
    pub(crate) received: usize,
    /// The batch of queued writes this layout is applying, where one call did not
    /// apply it whole.
    pub(crate) batch: Option<Box<Batch>>,
}
/// A batch of queued writes a layout in flight applies over its polls: the oldest
/// `left` of the queue, counted when the batch begins. A write that arrives meanwhile
/// is behind the batch and no part of it, so a host that keeps writing does not keep
/// the layout from what follows its batch (LLP 1186 §3.3).
pub(crate) struct Batch {
    left: usize,
    /// The root's question, for a layout started behind the batch, which asks it when
    /// the batch is applied. A layout that finished ahead of its batch has none: it is
    /// accepted then.
    root: Option<Question>,
}
impl Drop for Work {
    fn drop(&mut self) {
        // A frame factory can unwind while its parent cursor is outside the job's current slot.
        if let Some(queue) = self.release.take() {
            queue
                .borrow_mut()
                .push_back(Box::new(core::mem::take(self)));
        }
    }
}
impl Work {
    /// Starts a run whose content widths hold for `of`, with those of the last run if `kept`.
    pub(crate) fn keep_memos(
        &mut self,
        arena: &FragmentArena,
        kept: bool,
        of: (Epoch, EnvRevision),
    ) {
        if !kept {
            core::mem::take(&mut self.intrinsic_memos).retire(arena);
        }
        self.memos_of = of;
    }

    #[inline]
    pub(crate) fn pool_slot(solver: Solver) -> Option<usize> {
        match solver {
            Solver::Block => Some(0),
            Solver::Flex => Some(1),
            Solver::Grid => Some(2),
            _ => None,
        }
    }
    #[inline]
    pub(crate) fn pop_pooled_frame(
        &mut self,
        solver: Solver,
        node: NodeKey,
        kind: &QuestionKind,
    ) -> Option<Box<dyn SolverFrame>> {
        let slot = Self::pool_slot(solver)?;
        let mut frame = self.frame_pool[slot].pop()?;
        if frame.recycle(node, kind) {
            Some(frame)
        } else {
            None
        }
    }
    #[inline]
    pub(crate) fn recycle_frame(&mut self, solver: Solver, mut frame: Box<dyn SolverFrame>) {
        if let Some(slot) = Self::pool_slot(solver) {
            if self.frame_pool[slot].len() < MAX_POOLED_FRAMES && frame.prepare_for_pool() {
                self.frame_pool[slot].push(frame);
            }
        }
    }
    pub(crate) fn clear_answer(&mut self, arena: &FragmentArena) {
        self.answer_proof = None;
        if let Some(Ok(FrameAnswer::Layout(id))) = self.answer.take() {
            arena.release(id)
        }
    }
    fn retire_one(&mut self, arena: &FragmentArena) -> bool {
        self.pending_ask = None;
        if let Some(posting) = self.posting.take() {
            posting.close(arena);
        }
        if self
            .stack
            .last_mut()
            .is_some_and(|f| f.shaping.pop().is_some())
        {
            return false;
        }
        if let Some(frame) = self.stack.pop() {
            frame.input.release(arena);
            return false;
        }
        if self.diff.take().is_some() {
            return false;
        }
        self.clear_answer(arena);
        if let Some(root) = self.root.take() {
            arena.release(root)
        }
        true
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "a tree can defer or refuse a write"]
pub enum WriteDisposition {
    /// The write has run: the tree holds it, and no layout is in flight.
    Applied,
    /// The write has not run. It waits, behind those queued before it: for the layout
    /// in flight to finish, for the batch that layout is applying, or, where more are
    /// queued than one call applies, for the calls that follow. `queued_writes` counts
    /// it until a call applies it.
    Queued,
    ReadOnly,
}
pub(crate) type Write<T> = Box<dyn FnOnce(&mut T)>;
/// The queued writes one call applies, and the removed boxes it forgets, at most,
/// whatever the call's budget: a queue of any length is applied a bounded part a call
/// (LLP 1186 §3.3).
const WRITES_A_CALL: usize = 64;
pub struct LayoutJob<T: LayoutTree = SimpleTree> {
    pub(crate) tree: T,
    pub(crate) registry: SolverRegistry,
    pub(crate) writes: VecDeque<Write<T>>,
    /// A batch of queued writes is part applied: its turn of the tree is begun and
    /// some of it, or of the boxes it removed, is left.
    pub(crate) applying: bool,
    pub(crate) state: JobState,
}

#[derive(Default)]
pub(crate) struct JobState {
    pub(crate) session: u64,
    pub(crate) generation: u64,
    pub(crate) serial: u64,
    pub(crate) arena: FragmentArena,
    pub(crate) caches: crate::pages::Pages<NodeCache>,
    pub(crate) leaf_memos: crate::pages::Pages<LeafMemo>,
    pub(crate) accepted_roots: Pages<(SpaceId, Solver, FragmentId)>,
    pub(crate) patched_live: crate::receipt::PatchedLive,
    /// What [`LayoutJob::accepted_fragment`] found, which each operation that can change the
    /// accepted layout or free a fragment of it empties.
    pub(crate) placed: RefCell<HashMap<NodeKey, Option<FragmentId>>>,
    /// For each node above a patched boundary, how many lie below it.
    pub(crate) patched_above: Pages<u32>,
    pub(crate) any_patched_descendant: bool,
    /// Whether a record may hold what a measuring frame asked.
    pub(crate) any_standing: bool,
    pub(crate) txn: crate::incremental::TxnState,
    pub(crate) bookmarks: crate::incremental::Bookmarks,
    pub(crate) pass_serial: u64,
    pub(crate) last_root_run_serial: u64,
    pub(crate) current: Option<Box<Work>>,
    pub(crate) spare_work: Option<Box<Work>>,
    pub(crate) cold_dispatch: [Option<Rc<dyn SolverFrame>>; 3],
    pub(crate) builtin_solvers: [u8; 3],
    pub(crate) retired: RetiredWork,
    pub(crate) reclaim_next: bool,
    pub(crate) accepted: Option<FragmentId>,
    pub(crate) last_layout_used_cold: bool,
    pub(crate) cancellations: u32,
    pub(crate) shaping: Option<Box<dyn ShapeStore>>,
    pub(crate) shaper: Option<Box<dyn Shaper>>,
    pub(crate) inline_cache: InlineCacheSlot,
    pub(crate) caches_peak: usize,
    pub(crate) deferred: crate::incremental::Deferred,
}

impl<T: LayoutTree> LayoutJob<T> {
    pub(crate) fn new(
        session: u64,
        generation: u64,
        mut tree: T,
        registry: SolverRegistry,
    ) -> Self {
        if let Some(edits) = tree.mutations() {
            edits.removed_nodes();
        }
        Self {
            tree,
            registry,
            writes: VecDeque::new(),
            applying: false,
            state: JobState::new(session, generation),
        }
    }
    pub fn arena(&self) -> &FragmentArena {
        &self.state.arena
    }
    /// The tree as the writes applied so far leave it. Between two calls that apply
    /// one batch it holds the batch's oldest writes and not the rest: a prefix of the
    /// batch, a whole number of writes in the order queued, `WRITES_A_CALL` more a
    /// call. That is by design, since the job owns the tree its host reads and a
    /// write is its host's code. `queued_writes` is nonzero until the last of them is
    /// applied, no root is asked over a part-applied batch and no poll answers `Done`
    /// over one.
    pub fn tree(&self) -> &T {
        &self.tree
    }
    /// Public for tests and the corpus: no product lays out outside a turn.
    pub fn accepted_root(&self) -> Option<FragmentId> {
        self.state.accepted
    }
    /// Public for tests.
    pub fn consecutive_cancellations(&self) -> u32 {
        self.state.cancellations
    }
    /// Starts a layout of `node`. The writes queued before this call are applied first,
    /// one batch, `WRITES_A_CALL` in this call; with more queued the polls apply the
    /// rest of the batch and then ask the root, and a refusal this call would have
    /// returned is that poll's. A write that arrives while the batch is applied waits
    /// behind it and delays the root by nothing.
    /// Public for tests and the corpus: no product lays out outside a turn.
    pub fn start(
        &mut self,
        node: NodeKey,
        space: ConstraintSpace,
        solver: Solver,
    ) -> Result<(), LayoutRefusal> {
        finished!(self, "start", "batch of writes", "layout");
        if self.state.current.is_some() {
            return Err(LayoutRefusal::Busy);
        }
        let mut left = self.writes.len();
        let applied = self.apply_writes(&mut left);
        self.state.serial = self
            .state
            .serial
            .checked_add(1)
            .expect("job counter exhausted");
        let mut work = self.state.work();
        work.keep_memos(&self.state.arena, false, Default::default());
        let root = Question {
            solver,
            node,
            kind: QuestionKind::Layout(space),
        };
        if applied {
            self.ask(&mut work, root, None)?;
        } else {
            let root = Some(root);
            work.batch = Some(Box::new(Batch { left, root }));
        }
        self.state.current = Some(work);
        Ok(())
    }
    /// Before `node` is laid out again: advances its own epoch, so that what it asks its
    /// children is recorded afresh and joins no earlier run.
    #[inline(never)]
    fn retire(&mut self, node: NodeKey) {
        self.state.save_observed_for_txn(node);
        self.state.caches.observation_mut(&node).unwrap().held = Held::Nothing;
        let old_epoch = self.tree.epoch(node);
        let edits = self.tree.mutations().expect("patched trees accept writes");
        if old_epoch != edits.turn() {
            if self.state.txn.active {
                let undo = crate::incremental::TxnUndo::Epoch {
                    key: node,
                    old_epoch,
                };
                self.state.txn.undo.push(undo);
            }
            edits.touch_local(node);
        }
    }

    pub(crate) fn ask(
        &mut self,
        work: &mut Work,
        q: Question,
        budget: Option<&mut Budget>,
    ) -> Result<(), LayoutRefusal> {
        if !self.state.renew(&self.tree, q.node) {
            self.retire(q.node);
        }
        self.asking().ask(work, q, budget)
    }
    /// The job as a question holds it: its tree is only read.
    #[inline]
    pub(crate) fn asking(&mut self) -> Asking<'_, T> {
        Asking {
            tree: &self.tree,
            registry: &self.registry,
            state: &mut self.state,
        }
    }
    /// Public for tests and the corpus: no product lays out outside a turn.
    pub fn cancel(&mut self) {
        self.state.deferred.collecting = None;
        if let Some(work) = self.state.abandoned() {
            self.state.retire(work);
            self.state.cancellations = self.state.cancellations.saturating_add(1)
        }
    }
    /// Call only for a layout- or text-affecting turn. Paint writes run independently.
    /// Public for tests.
    ///
    /// ```compile_fail
    /// #![deny(unused_must_use)]
    /// use exact_layout::{LayoutJob, LayoutTree};
    /// fn edit<T: LayoutTree>(job: &mut LayoutJob<T>) {
    ///     job.write(|_| ());
    /// }
    /// ```
    pub fn write(&mut self, edit: impl FnOnce(&mut T) + 'static) -> WriteDisposition {
        finished!(self, "write", "batch of writes", "layout");
        self.state.bookmarks.clear(&self.state.arena);
        if self.tree.mutations().is_none() {
            return WriteDisposition::ReadOnly;
        }
        self.writes.push_back(Box::new(edit));
        // A layout holds a write while it applies a batch, whatever led to it, and
        // after two cancellations while its solvers work.
        let protected = self.state.cancellations >= 2;
        if self.state.current.as_ref().is_some_and(|w| {
            w.batch.is_some() || protected && (w.posting.is_some() || w.requested == w.received)
        }) {
            return WriteDisposition::Queued;
        }
        self.cancel();
        let mut all = self.writes.len();
        // The answer is this write's own: it was the last queued, so it has run when
        // none is. Boxes it removed may be left for the calls that follow to forget.
        self.apply_writes(&mut all);
        if self.writes.is_empty() {
            WriteDisposition::Applied
        } else {
            WriteDisposition::Queued
        }
    }
    /// The writes still queued: those of a batch being applied that no call has
    /// reached, and those waiting behind it. At 0 the tree holds every write made.
    /// Public for tests.
    pub fn queued_writes(&self) -> usize {
        self.writes.len()
    }
    /// Applies the oldest queued writes, of the `batch` of them a caller counted and has
    /// still to apply: `WRITES_A_CALL` at most, and forgets as many of the boxes they
    /// removed. Whether the batch is whole, with none of it left to apply and none of
    /// its boxes to forget. A batch is one turn of the tree however many calls apply
    /// it, and a write queued behind it is not touched.
    pub(crate) fn apply_writes(&mut self, batch: &mut usize) -> bool {
        if *batch != 0 && !core::mem::replace(&mut self.applying, true) {
            self.tree
                .mutations()
                .expect("queued writes require a mutable tree")
                .begin_turn();
        }
        for _ in 0..WRITES_A_CALL.min(*batch) {
            *batch -= 1;
            let Some(edit) = self.writes.pop_front() else {
                *batch = 0;
                break;
            };
            edit(&mut self.tree)
        }
        let mut left = *batch != 0;
        if let Some(edits) = self.tree.mutations() {
            let removed = edits.removed_nodes();
            let from = removed.len().saturating_sub(WRITES_A_CALL);
            for node in removed.drain(from..) {
                self.state.discard_node_caches(node);
            }
            left |= from != 0;
        }
        if left {
            return false;
        }
        self.applying = false;
        let tree = &self.tree;
        self.state.arena.evict_column_records(|node| {
            tree.contains(node) && tree.style(node).establishes_columns()
        });
        true
    }
    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish_provisional(
        arena: &FragmentArena,
        cache: &mut NodeCache,
        solver_id: Solver,
        kind: CacheKind,
        id: FragmentId,
        space: SpaceId,
        epoch: Epoch,
        provisional: Option<EstimateRevision>,
        evict_older: bool,
    ) -> (HeightProof, Option<EstimateRevision>, FrameAnswer) {
        let (f_proof, f_prov) = arena.with(id, |f| {
            assert_eq!(f.key, (space, epoch));
            (f.proof, f.provisional)
        });
        let provisional = f_prov.or(provisional);
        let id = if provisional != f_prov {
            let cloned = arena.with(id, |f| Fragment {
                provisional,
                ..f.clone()
            });
            let stamped = arena.insert(cloned);
            arena.release(id);
            stamped
        } else {
            id
        };
        if evict_older && epoch.0 != 0 {
            cache.evict_older_epochs(epoch);
        }
        cache.store(solver_id, kind, id);
        arena.release_space(space);
        (f_proof, provisional, FrameAnswer::Layout(id))
    }

    pub fn drain_releases(&mut self, limit: usize) -> usize {
        self.state.drain_releases(limit)
    }
    fn refuse(&mut self, work: Box<Work>, error: LayoutRefusal) -> Poll {
        self.state.retire(work);
        Poll::Refused(error)
    }
    /// Accepts the layout `work` finished, whose receipt is `receipt`.
    fn accept(&mut self, mut work: Box<Work>, receipt: LayoutReceipt) -> Poll {
        let root = work.root.take().unwrap();
        self.state.last_layout_used_cold = work.used_cold;
        if let Some(old) = self.state.accepted.replace(root) {
            self.state.arena.release(old)
        }
        work.diff = None;
        self.state.recycle_work(work);
        self.state.cancellations = 0;
        Poll::Done(AcceptedLayout { root, receipt })
    }

    /// While waiting, subsequent polls issue an empty batch. An issued ticket is delivered once.
    ///
    /// A poll that answers `Done` has applied every write queued when its layout
    /// finished: where one call does not apply them all, the polls after it apply the
    /// rest of that batch and the last of them answers. A poll with no layout in
    /// flight applies what is queued.
    /// Public for tests and the corpus: no product lays out outside a turn.
    pub fn step(&mut self, budget: &mut Budget) -> Poll {
        finished!(self, "step", "batch of writes", "layout");
        while budget.remaining > 0 {
            if self
                .state
                .shaping
                .as_ref()
                .is_some_and(|s| !s.tables().checking.is_empty())
            {
                budget.charge(1);
                self.check_shape();
                continue;
            }
            let Some(w) = self.state.current.as_mut() else {
                let mut all = self.writes.len();
                let pending = all != 0 || self.applying;
                if budget.charge(1) && (!pending || self.apply_writes(&mut all)) {
                    self.drain_releases(RELEASE_PER_CHARGE);
                }
                return Poll::Yielded;
            };
            if w.batch.is_some()
                || w.posting.is_some()
                || w.received < w.requested
                || w.stack.is_empty()
                || w.diff.is_some()
            {
                let mut w = self.state.current.take().unwrap();
                if let Some(batch) = &mut w.batch {
                    budget.charge(1);
                    if self.apply_writes(&mut batch.left) {
                        match w.batch.take().and_then(|batch| batch.root) {
                            Some(root) => {
                                if let Err(e) = self.ask(&mut w, root, None) {
                                    return self.refuse(w, e);
                                }
                            }
                            None => {
                                let receipt = w.diff.as_mut().unwrap().kept();
                                return self.accept(w, receipt);
                            }
                        }
                    }
                    // One call applies one part of a queue, whatever budget it has left:
                    // the layout behind a batch goes on in the next poll, where it may
                    // finish and apply a part of the writes behind it.
                    self.state.current = Some(w);
                    return Poll::Yielded;
                }
                if w.posting.is_some() {
                    budget.charge(1);
                    if let Some(batch) = self.post(&mut w) {
                        if !batch.requests.is_empty() {
                            return self.await_post(w, batch);
                        }
                    }
                    self.state.current = Some(w);
                    continue;
                }
                if w.received < w.requested {
                    self.state.current = Some(w);
                    return Poll::NeedsShaping(ShapeBatch::default());
                }
                if w.stack.is_empty() && w.diff.is_none() {
                    let Some(Ok(FrameAnswer::Layout(root))) = w.answer.take() else {
                        unreachable!("root must answer a layout question")
                    };
                    w.root = Some(root);
                    w.diff = Some(Box::new(ReceiptDiffJob::new(
                        &self.state.arena,
                        self.state.accepted,
                        root,
                    )));
                }
                if let Some(diff) = &mut w.diff {
                    if let Some(receipt) = diff.step(budget) {
                        // The writes held behind the layout are its last batch. Where this
                        // call does not apply them all the diff keeps the receipt, and the
                        // poll that applies the last of them accepts the layout.
                        let mut left = self.writes.len();
                        if self.apply_writes(&mut left) {
                            return self.accept(w, receipt);
                        }
                        diff.keep(receipt);
                        w.batch = Some(Box::new(Batch { left, root: None }));
                        self.state.current = Some(w);
                        return Poll::Yielded;
                    }
                    self.state.current = Some(w);
                    return Poll::Yielded;
                }
                self.state.current = Some(w);
                continue;
            }
            if self.state.reclaim_next
                && (self.state.arena.has_pending_releases()
                    || !self.state.retired.borrow().is_empty())
            {
                budget.charge(1);
                self.drain_releases(RELEASE_PER_CHARGE);
                self.state.reclaim_next = false;
                continue;
            }
            if let Some(kind) = self.state.current.as_mut().unwrap().root_cold.take() {
                let mut w = self.state.current.take().unwrap();
                match self.asking().try_root_cold(&mut w, kind, budget) {
                    Some(Ok(())) => {
                        self.state.current = Some(w);
                        continue;
                    }
                    Some(Err(e)) => return self.refuse(w, e),
                    None => self.state.current = Some(w),
                }
            }
            self.state.reclaim_next = true;
            let next = self.state.step_frame(&self.tree, budget);
            match next {
                FrameStep::Continue => {}
                FrameStep::Ask(q) => {
                    #[cfg(debug_assertions)]
                    {
                        budget.layout_work.child_questions += 1;
                    }
                    let mut w = self.state.current.take().unwrap();
                    w.clear_answer(&self.state.arena);
                    if let Err(e) = self.ask(&mut w, q, Some(budget)) {
                        return self.refuse(w, e);
                    }
                    self.state.current = Some(w);
                }
                FrameStep::Refuse(error) => {
                    let w = self.state.current.take().unwrap();
                    return self.refuse(w, error);
                }
                FrameStep::Shape(inputs) => {
                    let mut w = self.state.current.take().unwrap();
                    self.start_post(&mut w, inputs);
                    if let Some(batch) = self.post(&mut w) {
                        if !batch.requests.is_empty() {
                            return self.await_post(w, batch);
                        }
                    }
                    self.state.current = Some(w);
                }
                FrameStep::Finish(mut answer) => {
                    let state = &mut self.state;
                    let w = state.current.as_mut().unwrap();
                    w.clear_answer(&state.arena);
                    let mut frame = w.stack.pop().unwrap();
                    if !frame.shaping.is_empty() {
                        state
                            .arena
                            .retire_values(core::mem::take(&mut frame.shaping));
                    }
                    let cache = state.caches.cache_for(&state.arena, frame.node);
                    let mut provisional = frame.provisional;
                    let mut proof = None;
                    match (answer, frame.input) {
                        (FrameAnswer::Layout(id), CacheInput::Box(kind, space, epoch)) => {
                            if provisional.is_none() {
                                let (f_proof, f_prov) = cache.store_finished(
                                    frame.solver_id,
                                    kind,
                                    id,
                                    space,
                                    epoch,
                                    !state.txn.active,
                                );
                                proof = Some(f_proof);
                                provisional = f_prov;
                            } else {
                                let (f_proof, f_prov, updated) = Self::finish_provisional(
                                    &state.arena,
                                    cache,
                                    frame.solver_id,
                                    kind,
                                    id,
                                    space,
                                    epoch,
                                    provisional,
                                    !state.txn.active,
                                );
                                proof = Some(f_proof);
                                provisional = f_prov;
                                answer = updated;
                            }
                        }
                        (FrameAnswer::Intrinsic(s), CacheInput::Intrinsic(k)) => {
                            if provisional.is_none() {
                                cache.store_intrinsic(frame.solver_id, k, s)
                            }
                        }
                        _ => panic!("solver answered a different question"),
                    }
                    if let Some(parent) = w.stack.last_mut() {
                        parent.provisional = parent.provisional.max(provisional)
                    }
                    if frame.poolable {
                        w.recycle_frame(frame.solver_id, frame.solver);
                    }
                    w.answer = Some(Ok(answer));
                    w.answer_proof = proof;
                }
            }
        }
        Poll::Yielded
    }
}
impl JobState {
    pub(crate) fn work(&mut self) -> Box<Work> {
        let mut work = self.spare_work.take().unwrap_or_default();
        work.release = Some(self.retired.clone());
        work.cold_depth = cold::COLD_DEPTH;
        work
    }
    pub(crate) fn recycle_work(&mut self, mut work: Box<Work>) {
        work.release = None;
        work.answer_proof = None;
        work.root_cold = None;
        work.joins = None;
        work.preserve_layout_root = false;
        work.record_observations = false;
        work.warm_same_space = false;
        work.used_cold = false;
        fn trim<T>(v: &mut Vec<T>, max: usize) {
            v.clear();
            if v.capacity() > max {
                *v = Vec::new();
            }
        }
        trim(&mut work.dirty_prev, 64);
        trim(&mut work.stack, 32);
        for slot in &mut work.frame_pool {
            slot.truncate(4);
            if slot.capacity() > 16 {
                slot.shrink_to(4);
            }
        }
        work.cold_declined.reclaim(&self.arena);
        work.cold_obs.recycle();
        work.next_run = 0;
        work.requested = 0;
        work.received = 0;
        self.spare_work = Some(work);
        if !self.txn.active {
            self.trim_post_burst();
        }
    }
    pub(crate) fn retire(&self, mut work: Box<Work>) {
        work.release = None;
        self.retired.borrow_mut().push_back(work)
    }
    /// The job owns the cursor throughout the call. Inlining leaves no extra unwind frame.
    #[inline(always)]
    pub(crate) fn step_frame(&mut self, tree: &dyn LayoutTree, budget: &mut Budget) -> FrameStep {
        let mut w = self.current.take().unwrap();
        let next = self.step_top(&mut w, tree, budget);
        self.current = Some(w);
        next
    }
    /// Steps the frame on top of `w`.
    #[inline(always)]
    pub(crate) fn step_top(
        &self,
        w: &mut Work,
        tree: &dyn LayoutTree,
        budget: &mut Budget,
    ) -> FrameStep {
        debug_assert!(
            w.resuming.get_mut().is_none(),
            "a frame stepped before what its box saved is read"
        );
        let frame = w.stack.last_mut().unwrap();
        let key = match frame.input {
            CacheInput::Box(_, s, e) => Some((s, e)),
            _ => None,
        };
        let proof = w.answer_proof;
        let mut ctx = StepContext {
            prior: w.record_observations.then_some(ChildAnswers {
                serial: frame.run_serial,
                caches: &self.caches,
            }),
            tree,
            arena: &self.arena,
            node: frame.node,
            key,
            child: w.answer,
            child_proof: proof,
            provisional: frame.provisional,
            shaping: &frame.shaping,
            inline_cache: Some(&self.inline_cache),
        };
        let remaining = budget.remaining;
        let next = frame.solver.step(&mut ctx, budget);
        if remaining == budget.remaining {
            budget.charge(1);
        }
        next
    }
    fn new(session: u64, generation: u64) -> Self {
        Self {
            session,
            generation,
            caches: Pages::with_first_page_capacity(64),
            leaf_memos: Pages::with_first_page_capacity(64),
            ..Default::default()
        }
    }
    pub fn drain_releases(&mut self, limit: usize) -> usize {
        let mut spent = 0;
        let mut retired = self.retired.borrow_mut();
        while spent < limit {
            let Some(work) = retired.front_mut() else {
                break;
            };
            if work.retire_one(&self.arena) {
                retired.pop_front();
            }
            spent += 1;
        }
        spent + self.arena.drain_releases_direct(limit - spent)
    }
}

pub trait Job {
    fn step(&mut self, budget: &mut Budget) -> Poll;
    fn deliver_shaping(
        &mut self,
        ticket: ShapeTicket,
        result: Result<ShapedRun, ShapeFailure>,
    ) -> Result<(), Stale>;
    fn cancel(self);
}
impl<T: LayoutTree> Job for &mut LayoutJob<T> {
    fn step(&mut self, budget: &mut Budget) -> Poll {
        LayoutJob::step(self, budget)
    }
    fn deliver_shaping(
        &mut self,
        ticket: ShapeTicket,
        result: Result<ShapedRun, ShapeFailure>,
    ) -> Result<(), Stale> {
        LayoutJob::deliver_shaping(self, ticket, result)
    }
    fn cancel(self) {
        LayoutJob::cancel(self)
    }
}
