//! Incremental subtree boundary revalidation and O(touched) transactional rollback
//! over `LayoutJob` (LLP 1190 / LLP 1186).
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;
use alloc::collections::BinaryHeap;

mod children;
mod deferred;
pub(crate) use children::Bookmarks;
pub use children::{ChildAnswers, ChildResume, CompletedChildren, SavedChildren};
pub(crate) use deferred::Deferred;
mod observe;
pub(crate) use observe::{
    parent_summary_eq, Caller, Held, IntrinsicAnswer, Missed, ObservedEntry, ObservedNode,
};
mod revalidate;
mod rollback;
mod state;
mod unfinished;
pub(crate) use unfinished::{finished, in_turn};

/// Summary of one incremental revalidation pass.
#[derive(Debug, Default)]
pub struct RevalidationResult {
    /// Diff receipts for every re-laid-out root or short-circuited subtree.
    /// Each `(root, is_layout_root, receipt)` names the root node of that diff;
    /// when `is_layout_root` is `false`, `root`'s own placement in its parent did not change.
    pub receipts: Vec<(NodeKey, bool, LayoutReceipt)>,
    /// The boxes of a layout whose root the turn removed or gave a parent. No
    /// receipt names them: a scene retires each before it applies the receipts.
    pub retired: Vec<SceneKey>,
    pub full_roots: u32,
    pub short_circuits: u32,
    pub nodes_revalidated: u32,
    pub spent: u32,
    pub child_questions: u32,
    #[cfg(debug_assertions)]
    pub measured_leaf_questions: u32,
}

impl RevalidationResult {
    /// Adds a receipt with `queued` boxes still to revalidate. Each of those yields at
    /// most one receipt, so the list takes its room with its first receipt and no later
    /// one moves those before it.
    fn receive(&mut self, queued: usize, receipt: (NodeKey, bool, LayoutReceipt)) {
        if self.receipts.len() == self.receipts.capacity() {
            self.receipts.reserve_exact(queued + 1);
        }
        self.receipts.push(receipt);
    }
}

type Displaced = (NodeKey, Option<NodeCache>, Option<LeafMemo>);

const NO_NODE: NodeKey = NodeKey {
    index: u32::MAX,
    generation: u32::MAX,
};

pub(crate) struct ReparentUndo {
    pub(crate) key: NodeKey,
    pub(crate) old_parent: Option<NodeKey>,
    pub(crate) old_index: Option<usize>,
    pub(crate) old_parent_epoch: Option<Epoch>,
    pub(crate) new_parent: NodeKey,
    pub(crate) new_parent_epoch: Epoch,
}

pub(crate) struct RemoveUndo {
    pub(crate) removed: crate::style::RemovedNode,
    pub(crate) observed: Option<Box<ObservedNode>>,
    pub(crate) accepted_root: Option<(SpaceId, Solver, FragmentId)>,
}

pub(crate) enum TxnUndo {
    Insert {
        key: NodeKey,
        grew_slots: bool,
        displaced: Option<Box<Displaced>>,
        parent: NodeKey,
        parent_epoch: Epoch,
    },
    Fields {
        key: NodeKey,
        snapshot: Box<crate::style::NodeFieldsSnapshot>,
    },
    TextField {
        key: NodeKey,
        field: crate::style::TextFieldUndo,
        old_epoch: Epoch,
    },
    Leaf {
        key: NodeKey,
        epoch: Epoch,
    },
    Epoch {
        key: NodeKey,
        old_epoch: Epoch,
    },
    Reparent(Box<ReparentUndo>),
    Remove(Box<RemoveUndo>),
    Observed {
        key: NodeKey,
        old: Option<Box<ObservedNode>>,
    },
    ObservedHeader {
        key: NodeKey,
        parent_epoch: Epoch,
        parent_run: u64,
    },
    AcceptedRoot {
        key: NodeKey,
        old: Option<(SpaceId, Solver, FragmentId)>,
    },
    PatchedLive {
        key: NodeKey,
        old: Option<Box<(FragmentId, Vec<NodeKey>)>>,
    },
    /// The held boundary answers with another fragment than this one, on the same chain.
    PatchedFragment(NodeKey, FragmentId),
    /// A `PatchedLive` record part of the way through its rollback: the boundary has
    /// its fragment back, and is counted again on as many of these boxes, from the
    /// first, as its entry's chain holds.
    PatchedChain(Box<(NodeKey, Vec<NodeKey>)>),
    AcceptedLegacy(Option<FragmentId>),
}

const _: () = assert!(core::mem::size_of::<TxnUndo>() <= 40);

impl TxnUndo {
    pub(crate) fn release(self, arena: &FragmentArena) {
        match self {
            TxnUndo::Observed {
                old: Some(mut obs), ..
            } => obs.release_all(arena),
            TxnUndo::Remove(rm) => {
                if let Some(mut obs) = rm.observed {
                    obs.release_all(arena);
                }
                if let Some((s, _, f)) = rm.accepted_root {
                    arena.release_space(s);
                    arena.release(f);
                }
            }
            TxnUndo::AcceptedRoot {
                old: Some((s, _, f)),
                ..
            } => {
                arena.release_space(s);
                arena.release(f);
            }
            TxnUndo::PatchedLive { old: Some(old), .. } => arena.release(old.0),
            TxnUndo::AcceptedLegacy(Some(f)) | TxnUndo::PatchedFragment(_, f) => arena.release(f),
            _ => {}
        }
    }
}

/// The records one chunk of a turn's list holds.
const CHUNK: usize = 64;

/// The levels a revalidation walks above a box for one charge, and the boxes of a held
/// boundary's chain a commit or a rollback takes back or puts back for one record.
/// Each of the five charged walks keeps its place across the checkpoint, so none
/// grows a poll with the depth of the tree; a refusal of the chain is one walk with
/// no charge, in the poll that asks the root (LLP 1186 §3.4). A tree less deep takes
/// no charge for a walk.
pub(crate) const LEVELS: usize = 64;

/// A list a turn grows with the boxes it touches, written in chunks of `CHUNK`: a record
/// pushed moves none before it, and the list takes and gives back its room a chunk at a
/// time whatever the turn's size (LLP 1186 §3.3).
pub(crate) struct Chunked<T> {
    full: Vec<Vec<T>>,
    top: Vec<T>,
}
impl<T> Default for Chunked<T> {
    fn default() -> Self {
        Self {
            full: Vec::new(),
            top: Vec::new(),
        }
    }
}
impl<T> Chunked<T> {
    #[inline(never)]
    pub(crate) fn push(&mut self, value: T) {
        if self.top.len() == CHUNK {
            let full = core::mem::replace(&mut self.top, Vec::with_capacity(CHUNK));
            self.full.push(full);
        }
        self.top.push(value);
    }
    #[inline(never)]
    pub(crate) fn pop(&mut self) -> Option<T> {
        if self.top.is_empty() {
            self.top = self.full.pop()?;
        }
        self.top.pop()
    }
    pub(crate) fn last_mut(&mut self) -> Option<&mut T> {
        match self.top.is_empty() {
            true => self.full.last_mut()?.last_mut(),
            false => self.top.last_mut(),
        }
    }
    pub(crate) fn len(&self) -> usize {
        self.full.len() * CHUNK + self.top.len()
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.top.is_empty() && self.full.is_empty()
    }
    /// An emptied list gives back the directory a bulk turn grew.
    fn settle(&mut self) {
        debug_assert!(self.is_empty());
        if self.full.capacity() > CHUNK {
            self.full = Vec::new();
            self.top = Vec::new();
        }
    }
}

#[derive(Default)]
pub(crate) struct TxnState {
    ending: Option<TxnEnd>,
    ancestor_undo: Option<Box<crate::style::AncestorUndo>>,
    pub(crate) validating: bool,
    pub(crate) active: bool,
    pub(crate) turn_begun: bool,
    pub(crate) flushed_since_turn: bool,
    pub(crate) dirty: Chunked<NodeKey>,
    other_dirty: bool,
    pub(crate) dirty_set: NodeMarks,
    pub(crate) undo: Chunked<TxnUndo>,
    pub(crate) observed_saved: NodeMarks,
    pub(crate) roots_saved: NodeMarks,
    pub(crate) patched_saved: NodeMarks,
    pub(crate) legacy_saved: bool,
    pub(crate) removed_on_commit: Vec<NodeKey>,
    /// The calculation table's length when the turn began: what a rollback cuts it to.
    pub(crate) calculations: usize,
    /// An insertion undoes the new box's fields and observations. A reused
    /// slot lies below the original length, so remember its new generation.
    initial_slots: usize,
    recycled: NodeMarks,
    /// Boxes of layouts that lost their root, until a revalidation reports them.
    pub(crate) retired: Vec<SceneKey>,
    /// The walk that finds them: a stack of the fragments and child lists still to
    /// read, above the root each walk holds a reference to.
    pub(crate) retiring: Vec<Retiring>,
    /// A removal whose box is out of the tree and whose children are being orphaned.
    removing: Option<Removing>,
    /// A boundary's newly solved layout that changed its parent summary. The
    /// parent can take it from cache in this flush with the very same child observations.
    /// A change that goes up a chain adds a box a level: the table grows a page at a
    /// time, and no poll moves what it holds.
    pub(crate) isolated: crate::pages::Pages<u64>,
    scratch_heap: BinaryHeap<(usize, NodeKey)>,
    scratch_queued: NodeMarks,
    /// A box known to be isolated, if it is the next one read. Its walk to the root is the
    /// rest of the walk made for the box below it. That box's run wrote no record above
    /// itself, and the epoch the edit gave this box is read only in the step from below.
    /// With `true` its height follows the box below, which changed its own: it is not laid
    /// out alone, and the box above it is next.
    walked: Option<(NodeKey, bool)>,
    /// Transient partial multi-question prefix matches during one revalidation pass.
    pub(crate) pending_obs: crate::no_std_collections::HashMap<NodeKey, (Epoch, u64, u8)>,
    /// The last run before the turn.
    pub(crate) run_before: u64,
}

pub(crate) enum Retiring {
    Held(FragmentId),
    Fragment(FragmentId),
    Children(crate::child_list::Released),
    /// A held boundary, forgotten once the fragment it answered with has been read.
    Boundary(NodeKey),
}

impl Retiring {
    /// Drops one part of a walk unread.
    pub(crate) fn release(self, arena: &FragmentArena) {
        if let Self::Held(root) = self {
            arena.release(root);
        }
    }
}

struct Removing {
    undo: Box<RemoveUndo>,
    crossed: Vec<NodeKey>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TxnEnd {
    Commit,
    Rollback(usize),
}

// Reuse small turn buffers. A retirement can still be waiting for its next receipt.
const KEPT: usize = 64;

fn release_empty<T>(buffer: &mut Vec<T>) {
    if buffer.is_empty() && buffer.capacity() > KEPT {
        *buffer = Vec::new();
    }
}

impl TxnState {
    /// Leaves an unfinished removal as a record of the turn, for its job's retirement.
    pub(crate) fn abandon_removal(&mut self) {
        if let Some(removing) = self.removing.take() {
            self.undo.push(TxnUndo::Remove(removing.undo));
        }
    }
    /// Whether the turn still has to save the record of `key`, once.
    fn saves_observed(&mut self, key: NodeKey) -> bool {
        self.active && !self.inserted(key) && self.observed_saved.insert(key)
    }
    fn inserted(&self, key: NodeKey) -> bool {
        key.index as usize >= self.initial_slots || self.recycled.contains(&key)
    }

    fn mark_dirty(&mut self, node: NodeKey) {
        self.other_dirty = true;
        self.queue(node);
    }
    fn queue(&mut self, node: NodeKey) {
        if self.dirty_set.insert(node) {
            self.dirty.push(node);
        }
    }

    pub(crate) fn reclaim_marks(&mut self, arena: &FragmentArena) {
        for marks in [
            &mut self.scratch_queued,
            &mut self.dirty_set,
            &mut self.recycled,
            &mut self.observed_saved,
            &mut self.roots_saved,
            &mut self.patched_saved,
        ] {
            marks.reclaim(arena);
        }
    }

    fn clear(&mut self) {
        debug_assert!(self.undo.is_empty());
        self.ending = None;
        self.validating = false;
        self.undo.settle();
        self.dirty.settle();
        self.other_dirty = false;
        self.removed_on_commit.clear();
        release_empty(&mut self.removed_on_commit);
        release_empty(&mut self.retired);
        release_empty(&mut self.retiring);
        if self.scratch_heap.capacity() > KEPT {
            self.scratch_heap = BinaryHeap::new();
        }
        self.pending_obs.clear();
        if self.pending_obs.capacity() > KEPT {
            self.pending_obs = Default::default();
        }
        self.legacy_saved = false;
        self.active = false;
        self.turn_begun = false;
        // A revalidation's end and a rollback's beginning gave the table to the arena.
        debug_assert!(self.isolated.is_empty());
        self.flushed_since_turn = false;
    }
}

impl crate::job::JobState {
    pub(crate) fn discard_node_caches(&mut self, key: NodeKey) {
        self.leaf_memos.remove(&key);
        // A flex or grid item's anonymous text box has no removal record of its own.
        for node in [key, key.anonymous_text()] {
            self.caches.remove(&node);
            self.inline_cache.evict_node(node, &self.arena);
            self.arena.clear_natural(&node);
        }
    }
}

impl LayoutJob {
    fn clear_txn(&mut self) {
        if let Some(removed) = &mut self.tree.removed {
            removed.clear();
            release_empty(removed);
        }
        if self.writes.is_empty() && self.writes.capacity() > KEPT {
            self.writes = alloc::collections::VecDeque::new();
        }
        self.state.txn.clear();
        self.state.txn.run_before = self.state.pass_serial;
        self.tree.clear_shared_dependencies();
        if let Some(table) = &mut self.tree.leaves {
            table.clear_saved(KEPT);
        }
    }
    /// Hands the answers a revalidation kept for the boxes above them to the arena,
    /// which frees them a page a step: boxes whose keys share no page hold a page
    /// each, and no call frees them all (LLP 1186 §3.3).
    pub(crate) fn retire_isolated(&mut self) {
        core::mem::take(&mut self.state.txn.isolated).retire(&self.state.arena);
    }
    pub fn intern_calc(&mut self, expr: CalcExpression) -> CalcId {
        finished!(self, "intern_calc", "turn", "batch of writes", "layout");
        let calc = &mut self.tree.calc;
        calc.find(&[expr]).unwrap_or_else(|| calc.insert(expr))
    }

    /// Adds `added` to a length, whose own pixels count as no less than `least`. `auto` counts
    /// as none, and a sizing keyword stays as it is.
    pub fn add_length(
        &mut self,
        value: LengthValue,
        added: LayoutUnit,
        least: LayoutUnit,
    ) -> LengthValue {
        let calc = &self.tree.calc;
        let own = match value {
            _ if added == LayoutUnit::ZERO => return value,
            LengthValue::Px(_) => resolve_length(value, None, calc).ok().flatten(),
            LengthValue::Calc(id) if calc.get(id).fraction.is_infinite() => {
                let sum = self.tree.calc.add_to_comparison(id, added.to_f64());
                return LengthValue::Calc(sum);
            }
            _ => None,
        };
        let mut sum = match value.sum(calc) {
            Some(sum) => sum,
            None if value == LengthValue::Auto => CalcExpression::default(),
            None => return value,
        };
        sum.px = own.map_or(sum.px, |own| own.max(least).to_f64()) + added.to_f64();
        // Single precision holds no 1/64 px from 262,144 px on.
        match LengthValue::Px(sum.px as f32) {
            px if px.sum(calc) == Some(sum) => px,
            _ => LengthValue::Calc(self.intern_calc(sum)),
        }
    }

    /// Intern a general CSS calculation or comparison tree (`min()`, `max()`, `clamp()`).
    pub fn intern_calc_value(&mut self, value: crate::CalcValue) -> CalcId {
        finished!(self, "intern_calc", "turn", "batch of writes", "layout");
        self.tree.calc.insert_value(value)
    }
}

impl crate::job::JobState {
    pub(crate) fn save_observed_for_txn(&mut self, key: NodeKey) {
        if !self.txn.saves_observed(key) {
            return;
        }
        let obs = self.caches.observation(&key);
        let old = obs.map(|o| Box::new(o.clone_retaining(&self.arena)));
        self.txn.undo.push(TxnUndo::Observed { key, old });
    }
}

impl LayoutJob {
    fn save_accepted_root_for_txn(&mut self, key: NodeKey) {
        if !self.state.txn.active || !self.state.txn.roots_saved.insert(key) {
            return;
        }
        let old = self
            .state
            .accepted_roots
            .get(&key)
            .copied()
            .map(|(s, sol, f)| {
                self.state.arena.retain_space(s);
                self.state.arena.retain(f);
                (s, sol, f)
            });
        self.state.txn.undo.push(TxnUndo::AcceptedRoot { key, old });
    }

    fn save_patched_for_txn(&mut self, key: NodeKey) {
        if !self.state.txn.active || !self.state.txn.patched_saved.insert(key) {
            return;
        }
        let old = self.state.patched_live.get(&key).map(|(f, chain)| {
            self.state.arena.retain(*f);
            Box::new((*f, chain.clone()))
        });
        self.state.txn.undo.push(TxnUndo::PatchedLive { key, old });
    }

    /// Records the fragment a held boundary answers with, and counts the boundary on
    /// every box above it. The entry is made before the walk and a box joins its chain
    /// as it is counted, so a walk abandoned at a checkpoint leaves an entry whose chain
    /// is the boxes counted: the rollback that follows takes back those and no others.
    async fn record_patched_live(
        &mut self,
        node: NodeKey,
        frag: FragmentId,
        mut parent: Option<NodeKey>,
        slices: &LayoutCheckpoints,
    ) {
        self.state.arena.retain(frag);
        if let Some((live, _)) = self.state.patched_live.get_mut(&node) {
            let undo = TxnUndo::PatchedFragment(node, core::mem::replace(live, frag));
            let txn = &mut self.state.txn;
            match txn.active && !txn.patched_saved.contains(&node) {
                true => txn.undo.push(undo),
                false => undo.release(&self.state.arena),
            }
            return;
        }
        self.save_patched_for_txn(node);
        self.state.patched_live.insert(
            node,
            (frag, Vec::with_capacity(usize::from(parent.is_some()) * 8)),
        );
        let mut walked = 0;
        while let Some(p) = parent {
            *self.state.patched_above.get_or_insert_with(p, || 0) += 1;
            self.state
                .patched_live
                .get_mut(&node)
                .expect("the entry made above")
                .1
                .push(p);
            parent = self
                .state
                .caches
                .observation(&p)
                .and_then(|obs| obs.parent());
            walked += 1;
            if walked % LEVELS == 0 {
                slices.charge().await;
            }
        }
    }

    /// Takes the held boundary `key` off `LEVELS` more of the boxes it is counted on, from
    /// the top of its chain, and forgets it once it is counted on none; whether it is
    /// forgotten. A box leaves the chain as its count is taken back, so the entry holds
    /// the boxes still counted at every return.
    pub(super) fn forget_patched(&mut self, key: NodeKey) -> bool {
        let state = &mut self.state;
        let Some((_, chain)) = state.patched_live.get_mut(&key) else {
            return true;
        };
        for _ in 0..LEVELS {
            let Some(above) = chain.pop() else {
                break;
            };
            if let Some(count) = state.patched_above.get_mut(&above) {
                *count -= 1;
                if *count == 0 {
                    state.patched_above.remove(&above);
                }
            }
        }
        if !chain.is_empty() {
            return false;
        }
        let (fragment, _) = state.patched_live.remove(&key).expect("read above");
        state.arena.release(fragment);
        true
    }

    async fn consume_patched_live(&mut self, consumed: Vec<NodeKey>, slices: &LayoutCheckpoints) {
        for (i, key) in consumed.into_iter().enumerate() {
            if i % 32 == 0 {
                slices.charge().await;
            }
            if self.state.patched_live.contains_key(&key) {
                self.save_patched_for_txn(key);
                while !self.forget_patched(key) {
                    slices.charge().await;
                }
            }
        }
    }

    fn save_legacy_accepted_for_txn(&mut self) {
        if !self.state.txn.active || self.state.txn.legacy_saved {
            return;
        }
        self.state.txn.legacy_saved = true;
        if let Some(id) = self.state.accepted {
            self.state.arena.retain(id);
        }
        self.state
            .txn
            .undo
            .push(TxnUndo::AcceptedLegacy(self.state.accepted));
    }

    fn ensure_txn_turn(&mut self) {
        if !self.state.txn.turn_begun || self.state.txn.flushed_since_turn {
            self.tree.begin_turn();
            self.state.txn.turn_begun = true;
            self.state.txn.flushed_since_turn = false;
        }
    }

    /// Before the turn's edit of a box below a root.
    fn begin_edit(&mut self) {
        self.state.placed.get_mut().clear();
        self.asking().apply_waiting();
        self.ensure_txn_turn();
    }

    /// Begin a transactional turn. All `txn_*` mutations and `txn_revalidate_roots`
    /// calls until `commit_txn` or `rollback_txn` can be undone in O(touched).
    pub fn begin_txn(&mut self) {
        finished!(self, "begin_txn", "layout");
        self.cancel();
        self.settle();
        self.state.txn.run_before = self.state.pass_serial;
        self.state.txn.active = true;
        self.state.txn.turn_begun = false;
        self.state.txn.flushed_since_turn = false;
        self.state.txn.calculations = self.tree.calc.expressions.len();
        self.state.txn.initial_slots = self.tree.slot_count();
    }

    /// Report every box of an accepted layout whose root is one no longer, reading
    /// each held boundary's live fragment. No root's receipt would name them. The
    /// walk is queued here, holding the root, and made by `retire_one`.
    fn retire_layout(&mut self, root: FragmentId) {
        self.state.arena.retain(root);
        let walk = [Retiring::Held(root), Retiring::Fragment(root)];
        self.state.txn.retiring.extend(walk);
    }

    /// Reads one fragment, or one chunk of 32 children, of the queued walks; whether
    /// there was one. A revalidation makes the walks before it reports the boxes and
    /// a commit before it ends; a rollback drops them, with `report` unset.
    pub(crate) fn retire_one(&mut self, report: bool) -> bool {
        match self.state.txn.retiring.pop() {
            None => return false,
            Some(Retiring::Held(root)) => self.state.arena.release(root),
            Some(_) if !report => (),
            Some(Retiring::Fragment(id)) => {
                let (key, inline, chunks) = self.state.arena.with(id, |f| {
                    let inline = f.children.inline_slice();
                    let ids = inline.unwrap_or_default();
                    let ids: [_; 4] = core::array::from_fn(|i| Some(ids.get(i)?.fragment));
                    let chunked = inline.is_none() && !f.children.is_empty();
                    let chunks = chunked.then(|| Retiring::Children(f.children.released()));
                    ((f.node, f.index), ids, chunks)
                });
                self.state.txn.retired.push(key);
                self.state.txn.retiring.extend(chunks);
                for child in inline.into_iter().flatten() {
                    self.retire_child(child);
                }
            }
            Some(Retiring::Children(mut children)) => {
                let chunk = children
                    .take_last_chunk()
                    .expect("a queued list has a chunk");
                if !children.is_empty() {
                    self.state.txn.retiring.push(Retiring::Children(children));
                }
                for child in chunk.iter() {
                    self.retire_child(child.fragment);
                }
            }
            Some(Retiring::Boundary(key)) => {
                self.save_patched_for_txn(key);
                if !self.forget_patched(key) {
                    self.state.txn.retiring.push(Retiring::Boundary(key));
                }
            }
        }
        true
    }

    /// Queues a child of a retired fragment. A box moved to another root is laid out
    /// there from nothing, so what a boundary of the retired layout held must not be
    /// compared with it.
    fn retire_child(&mut self, mut fragment: FragmentId) {
        let node = self.state.arena.with(fragment, |f| f.node);
        if let Some(&(live, _)) = self.state.patched_live.get(&node) {
            fragment = live;
            self.state.txn.retiring.push(Retiring::Boundary(node));
        }
        self.state.txn.retiring.push(Retiring::Fragment(fragment));
    }

    pub fn txn_insert(&mut self, parent: Option<NodeKey>, style: BoxStyle) -> NodeKey {
        self.txn_insert_shared(parent, alloc::rc::Rc::new(style))
    }

    /// As [`Self::txn_insert`], the box sharing a style other boxes may hold: the rows
    /// of a list are handed one.
    pub fn txn_insert_shared(
        &mut self,
        parent: Option<NodeKey>,
        style: alloc::rc::Rc<BoxStyle>,
    ) -> NodeKey {
        in_turn!(self, "txn_insert");
        self.begin_edit();
        let grew_slots = self.tree.will_grow_slots();
        let (undo_parent, undo_parent_epoch) = match parent {
            Some(p) => {
                if let Some(mark) = self.state.bookmarks.get_mut(&p) {
                    mark.changed(self.tree.children(p).len(), usize::MAX);
                }
                (p, self.tree.epoch(p))
            }
            None => (NO_NODE, Epoch(0)),
        };
        let txn = &mut self.state.txn;
        let key = self
            .tree
            .insert_box(parent, style, Some(&mut |anc| txn.mark_dirty(anc)));
        if self.state.txn.active {
            let displaced = if grew_slots {
                None
            } else {
                if (key.index as usize) < self.state.txn.initial_slots {
                    self.state.txn.recycled.insert(key);
                }
                if self.state.txn.removed_on_commit.is_empty() {
                    None
                } else {
                    // Removal advanced the generation once. Keep both generations out of overflow.
                    let old = NodeKey {
                        generation: key.generation - 1,
                        ..key
                    };
                    let cache = self.state.caches.remove(&old);
                    let memo = self.state.leaf_memos.remove(&old);
                    (cache.is_some() || memo.is_some()).then(|| Box::new((old, cache, memo)))
                }
            };
            self.state.txn.undo.push(TxnUndo::Insert {
                key,
                grew_slots,
                displaced,
                parent: undo_parent,
                parent_epoch: undo_parent_epoch,
            });
        }
        self.state.txn.mark_dirty(key);
        if let Some(p) = parent {
            self.state.txn.mark_dirty(p);
        }
        key
    }

    fn save_fields(&mut self, key: NodeKey, touches_parent: bool) {
        if !self.state.txn.active || self.state.txn.inserted(key) {
            return;
        }
        let parent_epoch = if touches_parent {
            self.tree.parent(key).map(|p| (p, self.tree.epoch(p)))
        } else {
            None
        };
        let snapshot = Box::new(self.tree.snapshot_fields(key, parent_epoch));
        self.state.txn.undo.push(TxnUndo::Fields { key, snapshot });
    }

    pub fn txn_set_style(&mut self, key: NodeKey, style: BoxStyle) {
        self.txn_set_shared_style(key, alloc::rc::Rc::new(style));
    }

    /// As [`Self::txn_set_style`], the box sharing a style other boxes may hold.
    pub fn txn_set_shared_style(&mut self, key: NodeKey, style: alloc::rc::Rc<BoxStyle>) {
        if *self.tree.style(key) == *style {
            return;
        }
        in_turn!(self, "txn_set_style");
        self.state.placed.get_mut().clear();
        if self.state.deferred.waiting.iter().all(|r| r.root != key) {
            self.asking().apply_waiting();
        }
        let observed = self.state.caches.observation(&key);
        let placed_by = observed.and_then(|o| o.parent());
        let prev_size = observed
            .and_then(|o| o.accepted())
            .map(|fid| self.state.arena.with(fid, |f| f.size));
        self.ensure_txn_turn();
        self.state
            .bookmarks
            .restyle(&self.state.arena, &self.tree, key, &style);
        self.save_fields(key, true);
        let txn = &mut self.state.txn;
        let change = self.tree.set_shared_style_inner(
            key,
            style,
            prev_size,
            Some(&mut |anc| txn.mark_dirty(anc)),
        );
        if change != crate::style::StyleChangeKind::SelfOnly {
            self.child_changed(key);
        }
        if change != crate::style::StyleChangeKind::PlacementOnly {
            self.state.txn.mark_dirty(key);
        }
        if change != crate::style::StyleChangeKind::SelfOnly {
            if let Some(p) = self.tree.parent(key) {
                self.state.txn.mark_dirty(p);
                // A static parent passes an absolute box through unchanged. The
                // containing block reads its offsets and must place it again
                // even if both boxes return their previous sizes.
                if matches!(
                    self.tree.style(key).position,
                    Position::Absolute | Position::Fixed
                ) {
                    if let Some(owner) = placed_by.filter(|&owner| owner != p) {
                        self.state.txn.mark_dirty(owner);
                    }
                }
            }
        }
    }

    pub fn txn_set_leaf(&mut self, key: NodeKey, source: Option<alloc::rc::Rc<dyn MeasureLeaf>>) {
        #[cfg(debug_assertions)]
        if !self.tree.has_source(key, source.as_ref()) {
            in_turn!(self, "txn_set_leaf");
        }
        self.begin_edit();
        self.state.bookmarks.remove(&self.state.arena, &key);
        self.state.leaf_memos.remove(&key);
        // Replacing a source can withdraw the guarantee under which flex reused
        // its natural answer as final. Its parent must establish a new contract.
        let prior = self.tree.measured_leaf(key);
        let contract_changed = prior
            .zip(source.as_ref())
            .map(|(a, b)| a.natural_block_is_final() != b.natural_block_is_final());
        // A posted replacement under the same contract changes only the source and epoch.
        if contract_changed == Some(false) && self.state.txn.active && !self.state.txn.inserted(key)
        {
            let epoch = self.tree.epoch(key);
            assert!(self.tree.leaves.as_mut().unwrap().save(key));
            self.state.txn.undo.push(TxnUndo::Leaf { key, epoch });
            self.state.txn.queue(key);
        } else {
            self.save_fields(key, true);
            self.state.txn.mark_dirty(key);
        }
        let added = source.is_some();
        let local_only = self.tree.replace_measured_leaf_local(key, source);
        if !local_only {
            self.changed_leaf_membership(key, added);
        } else if contract_changed == Some(true) {
            if let Some(p) = self.tree.parent(key) {
                self.state.bookmarks.remove(&self.state.arena, &p);
                self.touch_local_with_undo(p);
                self.state.txn.mark_dirty(p);
            }
        }
    }

    /// Update a node's inline `TextStyle` inside a turn, recording undo state.
    pub fn txn_set_text_style(&mut self, key: NodeKey, mut style: TextStyle) {
        style.font.font = style.font.font.at_size(style.font.size);
        if *self.tree.text_style(key) == style {
            return;
        }
        in_turn!(self, "txn_set_text_style");
        self.begin_edit();
        self.state.bookmarks.remove(&self.state.arena, &key);
        self.state.leaf_memos.remove(&key);
        if self.state.txn.active && !self.state.txn.inserted(key) {
            if !self.tree.has_measured_leaf(key) {
                self.state.txn.undo.push(TxnUndo::TextField {
                    key,
                    field: crate::style::TextFieldUndo::TextStyle(self.tree.stored_text_style(key)),
                    old_epoch: self.tree.epoch(key),
                });
            } else {
                self.save_fields(key, false);
            }
        }
        let txn = &mut self.state.txn;
        self.tree
            .set_text_style_inner(key, style, Some(&mut |anc| txn.mark_dirty(anc)));
        self.state.txn.mark_dirty(key);
    }

    /// Update a node's paragraph line-clamp limit inside a turn, recording undo state.
    pub fn txn_set_paragraph_limit(&mut self, key: NodeKey, limit: Option<core::num::NonZeroU32>) {
        if self.tree.paragraph_limit(key) == limit {
            return;
        }
        in_turn!(self, "txn_set_paragraph_limit");
        self.begin_edit();
        self.state.bookmarks.remove(&self.state.arena, &key);
        self.state.leaf_memos.remove(&key);
        if self.state.txn.active && !self.state.txn.inserted(key) {
            self.state.txn.undo.push(TxnUndo::TextField {
                key,
                field: crate::style::TextFieldUndo::ParagraphLimit(self.tree.paragraph_limit(key)),
                old_epoch: self.tree.epoch(key),
            });
        }
        self.tree.set_paragraph_limit_local(key, limit);
        self.state.txn.mark_dirty(key);
    }

    /// Public for tests.
    pub fn txn_set_text(&mut self, key: NodeKey, text: String) {
        if self.tree.text(key) == text {
            return;
        }
        in_turn!(self, "txn_set_text");
        self.begin_edit();
        self.state.bookmarks.remove(&self.state.arena, &key);
        self.state.leaf_memos.remove(&key);
        if self.state.txn.active && !self.state.txn.inserted(key) {
            self.state.txn.undo.push(TxnUndo::TextField {
                key,
                field: crate::style::TextFieldUndo::Text(self.tree.stored_text(key)),
                old_epoch: self.tree.epoch(key),
            });
        }
        let txn = &mut self.state.txn;
        self.tree
            .set_text_inner(key, text, Some(&mut |anc| txn.mark_dirty(anc)));
        self.state.txn.mark_dirty(key);
    }

    pub fn txn_reparent(&mut self, key: NodeKey, parent: NodeKey, index: usize) {
        in_turn!(self, "txn_reparent");
        self.begin_edit();
        let old_parent = self.tree.parent(key);
        let old_index = self.tree.child_index(key);
        if let (Some(old), Some(i)) = (old_parent, old_index) {
            if let Some(mark) = self.state.bookmarks.get_mut(&old) {
                mark.changed(
                    i.min(if old == parent { index } else { i }),
                    if old == parent {
                        i.max(index) + 1
                    } else {
                        usize::MAX
                    },
                );
            }
        }
        if old_parent != Some(parent) {
            self.forget_parent_run(key);
            if let Some(mark) = self.state.bookmarks.get_mut(&parent) {
                mark.changed(index, usize::MAX);
            }
        }
        let old_parent_epoch = old_parent.map(|p| self.tree.epoch(p));
        let new_parent_epoch = self.tree.epoch(parent);
        if self.state.txn.active {
            self.state
                .txn
                .undo
                .push(TxnUndo::Reparent(Box::new(ReparentUndo {
                    key,
                    old_parent,
                    old_index,
                    old_parent_epoch,
                    new_parent: parent,
                    new_parent_epoch,
                })));
        }
        if old_parent.is_none() && self.state.accepted_roots.contains_key(&key) {
            // A root given a parent: its layout as a root is retired, so that being a
            // root again later is a first layout and not a change from this one.
            self.save_accepted_root_for_txn(key);
            if let Some((space, _, fragment)) = self.state.accepted_roots.remove(&key) {
                self.retire_layout(fragment);
                self.state.arena.release_space(space);
                self.state.arena.release(fragment);
            }
        }
        let txn = &mut self.state.txn;
        self.tree
            .reparent_inner(key, parent, index, Some(&mut |anc| txn.mark_dirty(anc)));
        self.state.txn.mark_dirty(parent);
        if let Some(op) = old_parent {
            if op != parent {
                self.state.txn.mark_dirty(op);
            }
        }
    }

    /// Takes `key` out of the tree; its children stay as boxes without a parent once
    /// `txn_remove_step` has orphaned them. Until that reports the removal complete, the
    /// job takes no other call. A box is removed by these calls alone: the interface has
    /// no call that removes one and runs to completion (LLP 1186 §3.3).
    pub fn txn_remove_begin(&mut self, key: NodeKey) {
        in_turn!(self, "txn_remove_begin");
        self.begin_edit();
        let parent = self.tree.parent(key);
        let mut crossed = Vec::new();
        let removed = self
            .tree
            .remove_one_capturing(key, &mut crossed, self.state.txn.active);
        self.state.bookmarks.remove(&self.state.arena, &key);
        if let (Some(p), Some(i)) = (parent, removed.index) {
            if let Some(mark) = self.state.bookmarks.get_mut(&p) {
                mark.changed(i, usize::MAX);
            }
        }
        let observed = self.state.caches.take_observation(&key);
        let accepted_root = self.state.accepted_roots.remove(&key);
        if let Some((_, _, fragment)) = accepted_root {
            self.retire_layout(fragment);
        }
        if let Some(p) = parent {
            self.state.txn.mark_dirty(p);
        }
        self.state.txn.removing = Some(Removing {
            undo: Box::new(RemoveUndo {
                removed,
                observed,
                accepted_root,
            }),
            crossed,
        });
    }

    /// Orphans up to 64 of the removed box's children; whether the removal is complete.
    pub fn txn_remove_step(&mut self) -> bool {
        finished!(self, "txn_remove_step", "turn", "removal");
        let Some(mut removing) = self.state.txn.removing.take() else {
            return true;
        };
        for &c in self.tree.orphan_children(&mut removing.undo.removed) {
            self.state.txn.mark_dirty(c);
        }
        if !removing.undo.removed.orphaned() {
            self.state.txn.removing = Some(removing);
            return false;
        }
        let Removing { undo, crossed } = removing;
        let key = undo.removed.key;
        if self.state.txn.active {
            self.state.txn.undo.push(TxnUndo::Remove(undo));
            self.state.txn.removed_on_commit.push(key);
        } else {
            self.state.discard_node_caches(key);
            if let Some(mut obs) = undo.observed {
                obs.release_all(&self.state.arena);
            }
            if let Some((s, _, f)) = undo.accepted_root {
                self.state.arena.release_space(s);
                self.state.arena.release(f);
            }
        }
        for anc in crossed {
            self.state.txn.mark_dirty(anc);
        }
        true
    }

    pub fn mark_dirty(&mut self, key: NodeKey) {
        finished!(self, "mark_dirty", "turn");
        self.asking().apply_waiting();
        self.state.bookmarks.remove(&self.state.arena, &key);
        self.child_changed(key);
        self.state.txn.mark_dirty(key);
    }

    fn touch_local_with_undo(&mut self, key: NodeKey) {
        let old_epoch = self.tree.epoch(key);
        let turn = self.tree.turn();
        if old_epoch != turn {
            if self.state.txn.active {
                self.state.txn.undo.push(TxnUndo::Epoch { key, old_epoch });
            }
            self.tree.touch_local(key);
        }
    }
}

impl LayoutJob {
    /// Records the layout a root's last run accepted.
    fn record_root(&mut self, node: NodeKey, solver: Solver, space: SpaceId, id: FragmentId) {
        let input = CacheInput::Box(CacheKind::Layout, space, self.tree.epoch(node));
        let run = self.state.last_root_run_serial;
        let run = (run != 0).then_some(run);
        let answer = FrameAnswer::Layout(id);
        self.asking()
            .record_observation(None, node, solver, input, answer, run);
    }

    /// Run a single isolated question on `node` (preserving `space.layout_root`) without
    /// updating `self.state.accepted` or running `ReceiptDiffJob`. `joins` is the
    /// serial its run shares with those of the parent's other questions.
    fn run_isolated<'a>(
        &'a mut self,
        node: NodeKey,
        solver: Solver,
        kind: QuestionKind,
        joins: Option<u64>,
        slices: &'a LayoutCheckpoints,
        counts: &'a mut RevalidationResult,
    ) -> impl core::future::Future<Output = Result<FrameAnswer, LayoutRefusal>> + 'a {
        // The question is asked here: the future would hold its space as long as it runs.
        let asked = self.ask_isolated(Question { solver, node, kind }, joins);
        async move {
            asked?;
            let step = |budget: &mut Budget| {
                let before = budget.spent;
                let answer = self.step_until_answer(budget, counts);
                counts.spent = counts.spent.saturating_add(budget.spent - before);
                answer.transpose()
            };
            slices.advance(step).await
        }
    }

    fn ask_isolated(&mut self, root_q: Question, joins: Option<u64>) -> Result<(), LayoutRefusal> {
        let node = root_q.node;
        self.state.last_root_run_serial = 0;
        let mut work = self.state.work();
        work.joins = joins;
        work.preserve_layout_root = true;
        // A root's first layout records nothing below it, nor does any layout of it
        // until it settles (LLP 1186.006 D2).
        let deferred = self.state.deferred.roots.contains(&node);
        work.record_observations = !deferred
            && (self.state.accepted_roots.contains_key(&node)
                || self.state.caches.observation(&node).is_some());
        if !work.record_observations && !deferred {
            self.state.deferred.roots.push(node);
        }
        let env = match &root_q.kind {
            QuestionKind::Layout(space) | QuestionKind::Measure(space) => space.env,
            QuestionKind::Intrinsic(input) => input.env,
        };
        let turn = self.tree.turn();
        let (made, made_env) = work.memos_of;
        // A turn that only resizes a root changes the content width of no other box.
        let resizes = self.state.deferred.collecting.is_some() && made.0 + 1 == turn.0;
        let kept = env == made_env && (made == turn || resizes);
        work.keep_memos(&self.state.arena, kept, (turn, env));
        if resizes {
            work.intrinsic_memos.remove(&node);
        }
        if self.state.bookmarks.get(&node).is_some()
            && !self.tree.style(node).display.is_grid_lanes()
        {
            self.ask(&mut work, root_q, None)?;
        } else {
            work.pending_ask = Some(root_q);
        }
        self.state.current = Some(work);
        Ok(())
    }

    /// Step an isolated `Work` until its root stack finishes and yields `FrameAnswer`.
    fn step_until_answer(
        &mut self,
        budget: &mut Budget,
        counts: &mut RevalidationResult,
    ) -> Result<Option<FrameAnswer>, LayoutRefusal> {
        while budget.remaining > 0 {
            let Some(w) = self.state.current.as_mut() else {
                return Err(LayoutRefusal::UnsupportedSpace);
            };
            if w.pending_ask.is_some() {
                let mut w = self.state.current.take().unwrap();
                let q = w.pending_ask.take().unwrap();
                if let Err(e) = self.ask(&mut w, q, Some(budget)) {
                    self.state.retire(w);
                    return Err(e);
                }
                let (cold_q, cold_leaf) = w.cold_obs.take_counts();
                if cold_q != 0 {
                    counts.child_questions = counts.child_questions.saturating_add(cold_q);
                    #[cfg(debug_assertions)]
                    {
                        budget.layout_work.child_questions =
                            budget.layout_work.child_questions.saturating_add(cold_q);
                        counts.measured_leaf_questions =
                            counts.measured_leaf_questions.saturating_add(cold_leaf);
                    }
                    #[cfg(not(debug_assertions))]
                    let _ = cold_leaf;
                }
                if w.stack.is_empty() {
                    let ans = w.answer.take().expect("isolated question answered")?;
                    self.state.recycle_work(w);
                    return Ok(Some(ans));
                }
                self.state.current = Some(w);
                continue;
            }
            if w.stack.is_empty() {
                let mut w = self.state.current.take().unwrap();
                let ans = w.answer.take().expect("isolated question answered")?;
                self.state.recycle_work(w);
                return Ok(Some(ans));
            }
            // A frame that waits for what its box saved takes a charge for each part read.
            if w.resuming.get_mut().is_some() {
                let mut w = self.state.current.take().unwrap();
                budget.charge(1);
                self.state.enter(&self.tree, &mut w);
                self.state.current = Some(w);
                continue;
            }
            let next = self.state.step_frame(&self.tree, budget);
            match next {
                FrameStep::Continue => {}
                FrameStep::Ask(q) => {
                    counts.child_questions = counts.child_questions.saturating_add(1);
                    #[cfg(debug_assertions)]
                    {
                        budget.layout_work.child_questions += 1;
                        counts.measured_leaf_questions +=
                            u32::from(self.tree.has_measured_leaf(q.node));
                    }
                    // Consume the previous answer now, even if the next question
                    // has to wait for a fresh budget.
                    let w = self.state.current.as_mut().unwrap();
                    w.clear_answer(&self.state.arena);
                    w.pending_ask = Some(q);
                }
                FrameStep::Refuse(error) => {
                    let w = self.state.current.take().unwrap();
                    self.state.retire(w);
                    return Err(error);
                }
                FrameStep::Shape(inputs) => {
                    let mut w = self.state.current.take().unwrap();
                    if self.shape_sync(&mut w, inputs) {
                        self.state.current = Some(w);
                    } else {
                        self.state.retire(w);
                        return Err(LayoutRefusal::UnlinkedSolver("shaping"));
                    }
                }
                FrameStep::Finish(answer) => {
                    let mut w = self.state.current.take().unwrap();
                    self.asking().finish_frame(&mut w, answer);
                    if w.stack.is_empty() {
                        let answer = w.answer.take().unwrap()?;
                        self.state.recycle_work(w);
                        return Ok(Some(answer));
                    }
                    self.state.current = Some(w);
                }
            }
        }
        Ok(None)
    }

    async fn depth_of(&self, mut node: NodeKey, slices: &LayoutCheckpoints) -> usize {
        let mut depth = 0usize;
        while let Some(p) = self.tree.parent(node) {
            depth += 1;
            node = p;
            if depth % LEVELS == 0 {
                slices.charge().await;
            }
        }
        depth
    }

    /// Mark every box above a boundary that held. The walk does not stop at a marked
    /// box: a box asked since its mark is unmarked while boxes above it still are.
    async fn mark_patched_ancestors(
        &mut self,
        child: NodeKey,
        mut node: Option<NodeKey>,
        slices: &LayoutCheckpoints,
    ) {
        // The overlay looks the parent's bookmark up, once.
        if let (Some(parent), Some(i)) = (node, self.tree.child_index(child)) {
            self.state.bookmarks.overlay(&parent, i);
        }
        let mut walked = 0;
        while let Some(id) = node {
            self.child_changed(id);
            let Some(obs) = self.state.caches.observation(&id) else {
                break;
            };
            node = obs.parent();
            if obs.held != Held::Below {
                self.state.save_observed_for_txn(id);
                self.state.any_patched_descendant = true;
                self.state.caches.observation_mut(&id).unwrap().held = Held::Below;
            }
            walked += 1;
            if walked % LEVELS == 0 {
                slices.charge().await;
            }
        }
    }

    /// Read the currently accepted fragment for `node` (works for both layout roots and
    /// short-circuited subtrees). Public for tests.
    ///
    /// What is recorded of the box can be of another layout: one that its parent tried, or one
    /// from before the parent answered from an earlier layout. So it is found in the layout of
    /// the box above it, and kept with those above until the next operation: reading many
    /// boxes takes a step for each, whatever their depth.
    /// A box moved or given another `position` in the open turn can have none until its layout.
    pub fn accepted_fragment(&self, node: NodeKey) -> Option<FragmentId> {
        if !self.tree.contains(node) {
            return None;
        }
        let mut placed = self.state.placed.borrow_mut();
        let (mut path, mut at) = (alloc::vec![], node);
        while !placed.contains_key(&at) {
            if let Some(root) = self.state.accepted_roots.get(&at) {
                placed.insert(at, Some(root.2));
                break;
            }
            path.push(at);
            at = self.tree.parent(at)?;
        }
        for &next in path.iter().rev() {
            let found = self.placed_above(next, &placed);
            placed.insert(next, found);
        }
        placed[&node]
    }

    /// Finds `node` in the layout of the nearest box above it that has one, or, if it is
    /// positioned, of any box above it: its containing block places it.
    fn placed_above(
        &self,
        node: NodeKey,
        placed: &crate::no_std_collections::HashMap<NodeKey, Option<FragmentId>>,
    ) -> Option<FragmentId> {
        let arena = self.arena();
        let position = self.tree.style(node).position;
        let mut index = self.tree.child_index(node);
        let mut above = self.tree.parent(node);
        while let Some(at) = above {
            if let Some(&Some(fragment)) = placed.get(&at) {
                let found = arena.with(fragment, |f| {
                    let is = |placed: &PlacedChild| {
                        let child = self.published_child(placed.fragment);
                        arena.with(child, |c| c.node == node).then_some(child)
                    };
                    // Hidden boxes before it are not in the list.
                    let before = |i| (0..=i).rev().filter_map(|i| f.children.get(i));
                    let near = index.and_then(|i| before(i).find_map(is));
                    near.or_else(|| f.children.iter().find_map(is))
                });
                if found.is_some() || !matches!(position, Position::Absolute | Position::Fixed) {
                    return found;
                }
            }
            index = None;
            above = self.tree.parent(at);
        }
        None
    }
}
