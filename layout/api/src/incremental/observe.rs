//! Parent-observed answers and per-node observation recording for incremental revalidation.
use super::*;
use crate::fragment::CompactIntrinsicKey;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

pub(super) const MAX_QUESTIONS: usize = 6;
const NO_FRAGMENT: FragmentId = FragmentId(u32::MAX);

/// The run of a box's solver that asks a question.
#[derive(Clone, Copy)]
pub(crate) struct Caller {
    pub(crate) node: NodeKey,
    pub(crate) solver: Solver,
    pub(crate) epoch: Epoch,
    /// 0 in a measuring frame that joins no run.
    pub(crate) run: u64,
    /// The run shares its serial with an earlier one whose answer the box above still
    /// holds: the children keep what that one asked.
    pub(crate) joined: bool,
    /// The run is of an earlier turn. It vouches only for the children whose records are of it:
    /// what became of another's is not known.
    pub(crate) earlier: bool,
    pub(crate) measuring: bool,
}

struct Kept {
    /// How many of the recorded questions stay, from the first.
    questions: usize,
    /// Those questions are of the caller's run, or of one that shares its serial.
    same_run: bool,
    /// Another run or parent replaced what an earlier run of the caller's serial asked.
    replaced: bool,
}

/// Whether a boundary held below a box since the box was laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Held {
    #[default]
    Nothing,
    /// The box's answers hold the layout that the boundary replaced.
    Below,
    /// Its accepted layout and its cache have what the boundary answered. A layout of its
    /// parent can still hold an earlier one.
    Renewed,
}

/// Whether the recorded questions are all that the parent asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Missed {
    #[default]
    Nothing,
    /// A run asked more than is recorded.
    Asked,
    /// So did a measuring frame: a later run's list is not complete either.
    Standing,
}

/// One question a parent solver asked a child during the parent's most recent run,
/// together with the answer the parent observed. Packs `Solver` into the variant so
/// each entry stays 16 bytes on 64-bit targets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ObservedEntry {
    Box(CacheKind, Solver, SpaceId, FragmentId),
    Intrinsic(Solver, alloc::rc::Rc<IntrinsicAnswer>),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct IntrinsicAnswer {
    pub(super) input: CompactIntrinsicKey,
    pub(super) sizes: MinMaxSizes,
}

impl IntrinsicAnswer {
    #[inline(always)]
    pub(crate) fn new(solver: Solver, input: IntrinsicInput, sizes: MinMaxSizes) -> Self {
        Self {
            input: CompactIntrinsicKey::pack(solver, input),
            sizes,
        }
    }
    #[inline(always)]
    pub(crate) fn input(&self) -> IntrinsicInput {
        self.input.unpack_input()
    }
}

const _: () = assert!(core::mem::size_of::<ObservedEntry>() <= 16);
const _: () = assert!(core::mem::size_of::<IntrinsicAnswer>() <= 40);

impl ObservedEntry {
    #[inline(always)]
    pub(crate) fn solver(&self) -> Solver {
        match *self {
            Self::Box(_, solver, _, _) | Self::Intrinsic(solver, _) => solver,
        }
    }
    pub(crate) fn retain(&self, arena: &FragmentArena) {
        if let Self::Box(_, _, space, fragment) = *self {
            arena.retain_space(space);
            arena.retain(fragment);
        }
    }
    pub(crate) fn release(&self, arena: &FragmentArena) {
        if let Self::Box(_, _, space, fragment) = *self {
            arena.release_space(space);
            arena.release(fragment);
        }
    }
    /// The layout whose run asked the children, if the answer was one.
    #[inline]
    pub(crate) fn layout(&self) -> Option<FragmentId> {
        match *self {
            Self::Box(CacheKind::Layout | CacheKind::MeasuredByLayout, _, _, id) => Some(id),
            _ => None,
        }
    }
}

/// Inline-2 question list: single- and two-question nodes pay zero heap allocations
/// before spilling to `Vec`.
#[derive(Clone, Default)]
pub(crate) enum ObservedQuestions {
    #[default]
    Empty,
    One(ObservedEntry),
    Two([ObservedEntry; 2]),
    Many(Vec<ObservedEntry>),
}

const _: () = assert!(core::mem::size_of::<ObservedQuestions>() <= 32);

impl ObservedQuestions {
    fn from_vec(mut list: Vec<ObservedEntry>) -> Self {
        match list.len() {
            0 => Self::Empty,
            1 => Self::One(list.pop().unwrap()),
            2 => {
                let b = list.pop().unwrap();
                let a = list.pop().unwrap();
                Self::Two([a, b])
            }
            _ => Self::Many(list),
        }
    }
    #[inline(always)]
    pub(crate) fn as_slice(&self) -> &[ObservedEntry] {
        match self {
            Self::Empty => &[],
            Self::One(entry) => core::slice::from_ref(entry),
            Self::Two(pair) => pair.as_slice(),
            Self::Many(list) => list.as_slice(),
        }
    }
    #[inline(always)]
    pub(crate) fn len(&self) -> usize {
        self.as_slice().len()
    }
    #[inline(always)]
    pub(crate) fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }
    #[inline(always)]
    pub(crate) fn iter(&self) -> core::slice::Iter<'_, ObservedEntry> {
        self.as_slice().iter()
    }
    pub(crate) fn replace_at(&mut self, index: usize, entry: ObservedEntry) -> ObservedEntry {
        match self {
            Self::One(slot) => core::mem::replace(slot, entry),
            Self::Two(pair) => core::mem::replace(&mut pair[index], entry),
            Self::Many(list) => core::mem::replace(&mut list[index], entry),
            Self::Empty => unreachable!("replace_at on empty questions"),
        }
    }
    pub(crate) fn push(&mut self, entry: ObservedEntry) {
        *self = match core::mem::take(self) {
            Self::Empty => Self::One(entry),
            Self::One(first) => Self::Two([first, entry]),
            Self::Two([a, b]) => {
                let mut list = Vec::with_capacity(4);
                list.push(a);
                list.push(b);
                list.push(entry);
                Self::Many(list)
            }
            Self::Many(mut list) => {
                if list.len() == list.capacity() {
                    list.reserve_exact(2);
                }
                list.push(entry);
                Self::Many(list)
            }
        };
    }
    pub(crate) fn move_to(&mut self, from: usize, to: usize) {
        match self {
            Self::Two(pair) if from != to => pair.swap(from, to),
            Self::Many(list) => {
                let item = list.remove(from);
                list.insert(to, item);
            }
            _ => {}
        }
    }
    pub(crate) fn drain_from(&mut self, start: usize, arena: &FragmentArena) {
        match core::mem::take(self) {
            Self::Empty => {}
            Self::One(entry) => {
                if start == 0 {
                    entry.release(arena);
                } else {
                    *self = Self::One(entry);
                }
            }
            Self::Two([a, b]) => match start {
                0 => {
                    a.release(arena);
                    b.release(arena);
                }
                1 => {
                    b.release(arena);
                    *self = Self::One(a);
                }
                _ => *self = Self::Two([a, b]),
            },
            Self::Many(mut list) => {
                for entry in list.drain(start..) {
                    entry.release(arena);
                }
                *self = Self::from_vec(list);
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct ObservedNode {
    parent_raw: NodeKey,
    pub(crate) parent_epoch: Epoch,
    pub(crate) parent_run: u64,
    pub(crate) run_serial: u64,
    /// What the parent asked at its epoch: first the `standing` questions of its
    /// measuring frames, whose answers it holds across layout runs, then those of
    /// every layout run of the serial `parent_run`.
    pub(crate) questions: ObservedQuestions,
    accepted_raw: FragmentId,
    pub(crate) standing: u8,
    pub(crate) missed: Missed,
    pub(crate) held: Held,
    flags: u8,
}

const _: () = assert!(core::mem::size_of::<ObservedNode>() <= 72);

impl Default for ObservedNode {
    #[inline]
    fn default() -> Self {
        Self {
            parent_raw: NO_NODE,
            parent_epoch: Epoch(0),
            parent_run: 0,
            run_serial: 0,
            questions: ObservedQuestions::Empty,
            accepted_raw: NO_FRAGMENT,
            standing: 0,
            missed: Missed::Nothing,
            held: Held::Nothing,
            flags: 0,
        }
    }
}

const MIXED: u8 = 1;
const GAPS: u8 = 2;
const NAMELESS: u8 = 4;

impl ObservedNode {
    /// Whether the layouts among the answers are not all of the run `run_serial`, so that
    /// the records of the children do not cover them.
    #[inline(always)]
    pub(crate) fn mixed(&self) -> bool {
        self.flags & (MIXED | NAMELESS) != 0
    }
    /// Sets the serial of the run that made the accepted layout. Where that run is not known
    /// the serial is a new one, which no child's record has until another run answers.
    pub(super) fn set_run(&mut self, serial: u64, known: bool) {
        if serial != self.run_serial {
            self.run_serial = serial;
            self.flags = self.flags & !NAMELESS | if known { 0 } else { NAMELESS };
        }
    }
    #[inline(always)]
    pub(crate) fn set_mixed(&mut self, mixed: bool) {
        self.flags = self.flags & !MIXED | u8::from(mixed);
    }
    /// Whether a fast run of the box recorded less of a child than it read. It stays set.
    #[inline(always)]
    pub(crate) fn gaps(&self) -> bool {
        self.flags & GAPS != 0
    }
    #[inline(always)]
    pub(crate) fn set_gaps(&mut self) {
        self.flags |= GAPS;
    }
    #[inline(always)]
    pub(crate) fn parent(&self) -> Option<NodeKey> {
        (self.parent_raw != NO_NODE).then_some(self.parent_raw)
    }
    #[inline(always)]
    pub(crate) fn set_parent(&mut self, parent: Option<NodeKey>) {
        self.parent_raw = parent.unwrap_or(NO_NODE);
    }
    #[inline(always)]
    pub(crate) fn accepted(&self) -> Option<FragmentId> {
        (self.accepted_raw != NO_FRAGMENT).then_some(self.accepted_raw)
    }
    #[inline(always)]
    pub(crate) fn replace_accepted(&mut self, next: Option<FragmentId>) -> Option<FragmentId> {
        let old = self.accepted();
        self.accepted_raw = next.unwrap_or(NO_FRAGMENT);
        old
    }
    fn set_accepted(&mut self, arena: &FragmentArena, frag: FragmentId) {
        if self.accepted() != Some(frag) {
            arena.retain(frag);
            if let Some(old) = self.replace_accepted(Some(frag)) {
                arena.release(old);
            }
        }
    }
    pub(super) fn clone_retaining(&self, arena: &FragmentArena) -> Self {
        for entry in self.questions.iter() {
            entry.retain(arena);
        }
        if let Some(id) = self.accepted() {
            arena.retain(id);
        }
        self.clone()
    }
    pub(crate) fn clear_questions(&mut self, arena: &FragmentArena) {
        self.questions.drain_from(0, arena);
        self.standing = 0;
    }
    /// What a question of `caller` leaves in the record. `pending` is a run that has asked
    /// the first of its questions again, in order.
    #[inline(always)]
    fn kept_for(&self, caller: &Caller, pending: Option<(Epoch, u64, u8)>) -> Kept {
        if self.parent() != Some(caller.node) {
            return Kept {
                questions: 0,
                same_run: false,
                replaced: caller.joined && self.parent().is_some(),
            };
        }
        let (epoch, run) = pending
            .map_or((self.parent_epoch, self.parent_run), |(epoch, run, _)| {
                (epoch, run)
            });
        let same_epoch = epoch == caller.epoch;
        let same_run = run == caller.run && (same_epoch || caller.joined);
        // A record with standing questions has no pending run.
        let questions = match pending {
            _ if !same_run && !same_epoch => 0,
            _ if !same_run && !caller.measuring => usize::from(self.standing),
            Some((.., asked)) => usize::from(asked),
            None => self.questions.len(),
        };
        Kept {
            questions,
            same_run,
            replaced: caller.joined
                && !same_run
                && (caller.earlier || run == 0 || run > caller.run),
        }
    }
    fn miss(&mut self, stands: bool) {
        self.missed = match self.missed {
            Missed::Standing => Missed::Standing,
            _ if stands => Missed::Standing,
            _ => Missed::Asked,
        };
    }
    /// Whether `run_serial` made `layout`.
    fn made(&self, layout: FragmentId) -> bool {
        self.accepted() == Some(layout) || !self.mixed() && self.layouts().any(|id| id == layout)
    }
    pub(crate) fn layouts(&self) -> impl Iterator<Item = FragmentId> + '_ {
        self.questions.iter().filter_map(ObservedEntry::layout)
    }
    pub(crate) fn release_all(&mut self, arena: &FragmentArena) {
        self.clear_questions(arena);
        if let Some(id) = self.replace_accepted(None) {
            arena.release(id);
        }
    }
}

/// The layout asked for last, which the parent placed.
fn last_layout(asked: &[ObservedEntry]) -> Option<FragmentId> {
    asked.iter().rev().find_map(|e| match *e {
        ObservedEntry::Box(CacheKind::Layout, _, _, id) => Some(id),
        _ => None,
    })
}

/// Every fragment field a parent solver can observe from a child's layout or measure answer.
pub(crate) fn parent_summary_eq(style: &BoxStyle, a: &Fragment, b: &Fragment) -> bool {
    if a.size != b.size || a.index != b.index || a.baselines != b.baselines {
        return false;
    }
    let edges_observable = style.leaf_sizing == LeafSizing::Button
        || (style.display == Display::Block
            && style.overflow[0] == Overflow::Visible
            && style.overflow[1] == Overflow::Visible)
        || a.break_token.is_some()
        || b.break_token.is_some();
    a.overflow_for_parent(style) == b.overflow_for_parent(style)
        && (!edges_observable || (a.padding == b.padding && a.border == b.border))
        && a.bfc_block_offset == b.bfc_block_offset
        && a.self_collapsing == b.self_collapsing
        && a.end_margin_strut == b.end_margin_strut
        && a.exclusions_out == b.exclusions_out
        && a.break_token == b.break_token
        && a.out_of_flow == b.out_of_flow
        && a.proof == b.proof
        && a.provisional == b.provisional
}

impl crate::job::JobState {
    /// The serial of the run that made `layout`, if the box saved it or a revalidation
    /// of the box itself asked for it.
    fn saved_by(&self, tree: &dyn LayoutTree, node: NodeKey, layout: FragmentId) -> Option<u64> {
        if let Some(mark) = self.bookmarks.get(&node).filter(|m| m.fragment == layout) {
            return Some(mark.serial);
        }
        let &serial = self.txn.isolated.get(&node)?;
        (self.arena.with(layout, |f| f.key.1) == tree.epoch(node)).then_some(serial)
    }
    /// The serial a layout run of `node` for `caller` shares with the runs whose layouts
    /// `caller` still holds: the records of the children then cover them all.
    pub(crate) fn joins(&self, node: NodeKey, caller: &Caller) -> Option<u64> {
        let obs = self.caches.observation(&node)?;
        let pending = self.txn.pending_obs.get(&node).copied();
        let kept = obs.kept_for(caller, pending).questions;
        (!obs.mixed()
            && obs.run_serial != 0
            && obs.missed == Missed::Nothing
            && obs
                .questions
                .iter()
                .take(kept)
                .any(|e| e.layout().is_some()))
        .then_some(obs.run_serial)
    }
}

impl crate::job::JobState {
    /// Before a question to `node`: where a boundary held below it, puts what its children now
    /// answer in the layouts its parent asked for, and forgets its other answers. `false`
    /// where that takes too long: all are forgotten, and the box is laid out again.
    #[inline]
    pub(crate) fn renew(&mut self, tree: &dyn LayoutTree, node: NodeKey) -> bool {
        !(self.any_patched_descendant && self.holds_patched(node))
            || self.renew_or_forget(tree, node)
    }

    #[inline(never)]
    fn renew_or_forget(&mut self, tree: &dyn LayoutTree, node: NodeKey) -> bool {
        let renewed = self.renew_within(tree, node, &mut { 512 });
        if !renewed {
            let cache = self.caches.cache_for(&self.arena, node);
            cache.evict_older_epochs(Epoch(u64::MAX));
        }
        renewed
    }

    /// Whether a boundary held below `node` since its accepted layout was made.
    pub(crate) fn holds_patched(&self, node: NodeKey) -> bool {
        (self.caches.observation(&node)).is_some_and(|o| o.held == Held::Below)
    }

    /// `left` counts the children still to visit; a box or a child that changes takes 16.
    fn renew_within(&mut self, tree: &dyn LayoutTree, node: NodeKey, left: &mut usize) -> bool {
        let accepted = (self.caches.observation(&node)).and_then(ObservedNode::accepted);
        let renewed = accepted.and_then(|old| Some((old, self.renewed(tree, old, left)?)));
        let Some((old, new)) = renewed else {
            return false;
        };
        self.save_observed_for_txn(node);
        let arena = self.arena.clone();
        let cache = self.caches.cache_for(&arena, node);
        cache.evict_older_epochs(Epoch(u64::MAX));
        let solver = tree.style(node).display.child_solver();
        cache.store(solver, CacheKind::Layout, new);
        for i in 0..cache.observed.as_ref().unwrap().questions.len() {
            let cache = self.caches.cache_for(&arena, node);
            let obs = cache.observed.as_ref().unwrap();
            let (kind, solver, space, asked) = match obs.questions.as_slice()[i] {
                ObservedEntry::Box(kind, solver, space, id) => (kind, solver, space, id),
                ObservedEntry::Intrinsic(solver, ref answer) => {
                    let (input, sizes) = (answer.input(), answer.sizes);
                    cache.store_intrinsic(solver, input, sizes);
                    continue;
                }
            };
            // Nobody reads the boxes inside a measure.
            let measure = kind == CacheKind::Measure;
            let answer = if asked == old || measure {
                let answer = if asked == old { new } else { asked };
                arena.retain(answer);
                answer
            } else if let Some(answer) = self.renewed(tree, asked, left) {
                answer
            } else {
                continue;
            };
            let cache = self.caches.cache_for(&arena, node);
            cache.store(
                solver,
                if measure { kind } else { CacheKind::Layout },
                answer,
            );
            let entry = ObservedEntry::Box(kind, solver, space, answer);
            entry.retain(&arena);
            let questions = &mut cache.observed.as_mut().unwrap().questions;
            questions.replace_at(i, entry).release(&arena);
            arena.release(answer);
        }
        let obs = self.caches.observation_mut(&node).unwrap();
        obs.set_accepted(&arena, new);
        obs.held = Held::Renewed;
        arena.release(new);
        if let Some(mark) = self.bookmarks.get_mut(&node).filter(|m| m.fragment == old) {
            mark.fragment = new;
        }
        true
    }

    /// `layout` with what each child now answers to the same question, for the caller to
    /// release. `None` where a child has no such answer.
    fn renewed(
        &mut self,
        tree: &dyn LayoutTree,
        layout: FragmentId,
        left: &mut usize,
    ) -> Option<FragmentId> {
        let arena = self.arena.clone();
        *left = left.checked_sub(16 + arena.with(layout, |f| f.children.len()))?;
        let mut renewed = arena.with(layout, Fragment::clone);
        if renewed.key.1 != tree.epoch(renewed.node) || renewed.provisional.is_some() {
            return None;
        }
        let mut changed = false;
        for i in 0..renewed.children.len() {
            let placed = *renewed.children.get(i).unwrap();
            let (child, space) = arena.with(placed.fragment, |f| (f.node, f.key.0));
            let Some(obs) = self.caches.observation(&child) else {
                continue;
            };
            if obs.held == Held::Below && !self.renew_within(tree, child, left) {
                return None;
            }
            let cache = self.caches.get(&child)?;
            let accepted = cache.observed.as_ref()?.accepted()?;
            if accepted == placed.fragment {
                continue;
            }
            let key = (space, tree.epoch(child));
            let fragment = if arena.with(accepted, |f| f.key == key && f.index == 0) {
                accepted
            } else {
                let solver = tree.style(child).display.child_solver();
                cache.lookup(solver, CacheKind::Layout, key)?.0
            };
            if fragment != placed.fragment {
                changed = true;
                *left = left.checked_sub(16)?;
                let placed = PlacedChild { fragment, ..placed };
                renewed.children.replace(&arena, i, placed);
            }
        }
        Some(if changed {
            arena.insert(renewed)
        } else {
            arena.retain(layout);
            layout
        })
    }
}

impl<T: LayoutTree> crate::job::Asking<'_, T> {
    /// Record an answer observed by `caller` (or layout root when `None`) for `node`.
    #[inline(never)]
    pub(crate) fn record_observation(
        &mut self,
        caller: Option<&Caller>,
        node: NodeKey,
        solver: Solver,
        kind: CacheInput,
        answer: FrameAnswer,
        node_run: Option<u64>,
    ) {
        self.record_observation_inner(caller, node, solver, kind, answer, node_run, false);
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_observation_inner(
        &mut self,
        caller: Option<&Caller>,
        node: NodeKey,
        solver: Solver,
        kind: CacheInput,
        answer: FrameAnswer,
        node_run: Option<u64>,
        force_ineligible: bool,
    ) {
        if node.is_anonymous_text() || caller.is_some_and(|c| c.node == node) {
            return;
        }
        let style_ineligible = |ps: Solver, s: &BoxStyle| {
            s.display == Display::Contents
                || (s.display == Display::Inline
                    && !matches!(s.position, Position::Absolute | Position::Fixed)
                    && !matches!(ps, Solver::Flex | Solver::Grid))
        };
        // Fast path for unchanged siblings during a parent re-run: match questions in order
        // and advance `(parent_epoch, parent_run)` via `TxnUndo::ObservedHeader` once all
        // match, avoiding `ObservedNode` cloning and arena refcount churn.
        if node_run.is_none() && !force_ineligible {
            if let Some(caller) = caller {
                let &Caller {
                    solver: parent_solver,
                    epoch: parent_epoch,
                    run: parent_run,
                    ..
                } = caller;
                if !caller.measuring
                    && parent_solver != Solver::Columns
                    && !style_ineligible(parent_solver, self.tree.style(node))
                {
                    let serial_unchanged = match (kind, answer) {
                        (CacheInput::Box(CacheKind::Layout, _, _), FrameAnswer::Layout(frag)) => {
                            !self
                                .state
                                .bookmarks
                                .get(&node)
                                .is_some_and(|m| m.fragment == frag)
                                && (self.state.txn.isolated.is_empty()
                                    || !self.state.txn.isolated.contains_key(&node))
                        }
                        _ => true,
                    };
                    if serial_unchanged {
                        let matches_entry = |entry: &ObservedEntry| {
                            entry.solver() == solver
                                && match (kind, answer, entry) {
                                    (
                                        CacheInput::Box(ck, space, _),
                                        FrameAnswer::Layout(frag),
                                        ObservedEntry::Box(ok, _, os, of),
                                    ) => *ok == ck && *os == space && *of == frag,
                                    (
                                        CacheInput::Intrinsic(input),
                                        FrameAnswer::Intrinsic(sizes),
                                        ObservedEntry::Intrinsic(_, ia),
                                    ) => ia.input.matches(solver, input) && ia.sizes == sizes,
                                    _ => false,
                                }
                        };
                        if let Some(obs) = self.state.caches.observation_mut(&node) {
                            let qs = obs.questions.as_slice();
                            let pending = (!self.state.txn.pending_obs.is_empty())
                                .then(|| self.state.txn.pending_obs.get(&node).copied())
                                .flatten();
                            let kept = obs.kept_for(caller, pending);
                            let asked_again = |asked: &[ObservedEntry], accepted| {
                                let layout = matches!(kind, CacheInput::Box(CacheKind::Layout, ..));
                                asked.iter().any(|e| {
                                    matches_entry(e) && (!layout || e.layout() == accepted)
                                })
                            };
                            if obs.parent() == Some(caller.node)
                                && obs.missed == Missed::Nothing
                                && obs.standing == 0
                                && !qs.is_empty()
                                && !kept.replaced
                                && last_layout(qs).is_none_or(|id| obs.accepted() == Some(id))
                            {
                                if pending.is_none() && kept.same_run {
                                    if asked_again(qs, obs.accepted()) {
                                        return;
                                    }
                                } else {
                                    // Of a pending run, or none.
                                    let matched = pending.map_or(0, |_| kept.questions);
                                    if matched < qs.len() && matches_entry(&qs[matched]) {
                                        let next = matched + 1;
                                        if next == qs.len() {
                                            let old_epoch = obs.parent_epoch;
                                            let old_run = obs.parent_run;
                                            obs.parent_epoch = parent_epoch;
                                            obs.parent_run = parent_run;
                                            if matched > 0 {
                                                self.state.txn.pending_obs.remove(&node);
                                            }
                                            if self.state.txn.active
                                                && !self.state.txn.inserted(node)
                                                && !self.state.txn.observed_saved.contains(&node)
                                            {
                                                self.state.txn.undo.push(TxnUndo::ObservedHeader {
                                                    key: node,
                                                    parent_epoch: old_epoch,
                                                    parent_run: old_run,
                                                });
                                            }
                                        } else {
                                            self.state.txn.pending_obs.insert(
                                                node,
                                                (parent_epoch, parent_run, next as u8),
                                            );
                                        }
                                        return;
                                    } else if asked_again(
                                        &qs[..matched],
                                        last_layout(&qs[..matched]),
                                    ) {
                                        return;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        self.state.save_observed_for_txn(node);
        let pending = (!self.state.txn.pending_obs.is_empty())
            .then(|| self.state.txn.pending_obs.remove(&node))
            .flatten();
        let layout = match (kind, answer) {
            (
                CacheInput::Box(ck @ (CacheKind::Layout | CacheKind::MeasuredByLayout), ..),
                FrameAnswer::Layout(id),
            ) => Some((id, ck == CacheKind::Layout)),
            _ => None,
        };
        // The run that made the layout, where it is known.
        let made = layout
            .and_then(|(id, _)| node_run.or_else(|| self.state.saved_by(self.tree, node, id)));
        let arena = &self.state.arena;
        let tree = &self.tree;
        let obs = self
            .state
            .caches
            .cache_for(&self.state.arena, node)
            .observed
            .get_or_insert_with(Box::default);
        let kept = caller.map(|caller| obs.kept_for(caller, pending));
        let left = kept.as_ref().map_or(0, |kept| kept.questions);
        let had =
            left > 0 && (obs.questions.as_slice()[..left].iter()).any(|e| e.layout().is_some());
        let mut mixed = had && obs.mixed();
        if let Some((id, placed)) = layout {
            let made = made.or_else(|| obs.made(id).then_some(obs.run_serial));
            if node_run.is_some() && obs.held == Held::Below {
                obs.held = Held::Renewed;
            }
            mixed |= made.is_none_or(|run| run != obs.run_serial && (had || !placed));
            if placed {
                let serial = made.unwrap_or_else(|| {
                    self.state.pass_serial = self.state.pass_serial.wrapping_add(1).max(1);
                    self.state.pass_serial
                });
                obs.set_run(serial, made.is_some());
            }
        }
        obs.set_mixed(mixed);
        match caller {
            None => {
                obs.set_parent(None);
                obs.parent_epoch = Epoch(0);
                obs.parent_run = 0;
                obs.clear_questions(arena);
                obs.missed = Missed::Nothing;
                if let FrameAnswer::Layout(frag) = answer {
                    obs.set_accepted(arena, frag);
                }
            }
            Some(&Caller {
                node: parent,
                solver: parent_solver,
                epoch: parent_epoch,
                run: parent_run,
                measuring: stands,
                ..
            }) => {
                let Kept {
                    same_run, replaced, ..
                } = kept.expect("of the caller");
                let same_epoch = obs.parent() == Some(parent)
                    && pending.map_or(obs.parent_epoch, |p| p.0) == parent_epoch;
                if !obs.questions.is_empty() && left < obs.questions.len() {
                    obs.questions.drain_from(left, arena);
                    obs.standing = obs.standing.min(left as u8);
                    // What the parent asked for last is the last layout left.
                    if let Some(id) = last_layout(obs.questions.as_slice()).filter(|_| !mixed) {
                        obs.set_accepted(arena, id);
                    }
                }
                if let Some((_, run, _)) = pending {
                    obs.parent_run = run;
                }
                if !same_run && !(stands && same_epoch) {
                    obs.parent_run = parent_run;
                    if !(same_epoch && obs.missed == Missed::Standing) {
                        obs.missed = Missed::Nothing;
                    }
                }
                if replaced && obs.missed == Missed::Nothing {
                    obs.missed = Missed::Asked;
                }
                obs.set_parent(Some(parent));
                obs.parent_epoch = parent_epoch;
                let style = tree.style(node);
                if force_ineligible
                    || parent_solver == Solver::Columns
                    || style_ineligible(parent_solver, style)
                {
                    obs.miss(false);
                }
                if let (CacheInput::Box(CacheKind::Layout, _, _), FrameAnswer::Layout(frag)) =
                    (kind, answer)
                {
                    obs.set_accepted(arena, frag);
                }
                if obs.missed != Missed::Nothing {
                    obs.miss(stands);
                    return;
                }
                let asked = obs.questions.as_slice();
                let already = asked.iter().position(|a| match (kind, a) {
                    (CacheInput::Box(ck, sp, _), ObservedEntry::Box(ak, s, asp, _)) => {
                        *s == solver && *ak == ck && *asp == sp
                    }
                    (CacheInput::Intrinsic(inp), ObservedEntry::Intrinsic(s, ia)) => {
                        *s == solver && ia.input.matches(solver, inp)
                    }
                    _ => false,
                });
                let at = already.unwrap_or(asked.len());
                if at >= MAX_QUESTIONS {
                    obs.miss(stands);
                    return;
                }
                let unchanged = match (asked.get(at), answer) {
                    (Some(ObservedEntry::Box(_, _, _, old)), FrameAnswer::Layout(f)) => *old == f,
                    (Some(ObservedEntry::Intrinsic(_, old)), FrameAnswer::Intrinsic(s)) => {
                        old.sizes == s
                    }
                    _ => false,
                };
                if !unchanged {
                    let entry = match (kind, answer) {
                        (CacheInput::Box(ck, sp, _), FrameAnswer::Layout(f)) => {
                            ObservedEntry::Box(ck, solver, sp, f)
                        }
                        (CacheInput::Intrinsic(input), FrameAnswer::Intrinsic(sizes)) => {
                            ObservedEntry::Intrinsic(
                                solver,
                                alloc::rc::Rc::new(IntrinsicAnswer::new(solver, input, sizes)),
                            )
                        }
                        _ => return,
                    };
                    entry.retain(arena);
                    if let Some(idx) = already {
                        obs.questions.replace_at(idx, entry).release(arena);
                    } else {
                        obs.questions.push(entry);
                    }
                }
                if stands && at >= usize::from(obs.standing) {
                    obs.questions.move_to(at, usize::from(obs.standing));
                    obs.standing += 1;
                    self.state.any_standing = true;
                }
            }
        }
    }
}
