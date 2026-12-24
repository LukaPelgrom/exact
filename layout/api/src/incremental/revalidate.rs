//! Revalidate the dirty boundaries against their accepted questions.
use super::observe::{ObservedQuestions, MAX_QUESTIONS};
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

impl LayoutJob {
    /// Incrementally revalidate all dirty nodes against `roots`.
    /// Stops at the lowest relayout boundary whose parent-observable outputs did not change,
    /// and only walks the changed subtrees to build diff receipts.
    pub fn txn_revalidate_roots<'a>(
        &'a mut self,
        roots: &'a [(NodeKey, ConstraintSpace, Solver)],
        slices: &'a LayoutCheckpoints,
    ) -> core::pin::Pin<
        Box<dyn core::future::Future<Output = Result<RevalidationResult, LayoutRefusal>> + 'a>,
    > {
        Box::pin(async move {
            finished!(self, "txn_revalidate_roots", "turn");
            self.state.placed.get_mut().clear();
            self.state.txn.validating = true;
            let result = self.validate(roots, slices).await;
            self.state.txn.validating = false;
            result
        })
    }

    /// Queues the box `above` that asked `node`, whose answer may be another now.
    async fn queue_above(
        &mut self,
        (depth, node): (usize, NodeKey),
        above: NodeKey,
        heap: &mut BinaryHeap<(usize, NodeKey)>,
        slices: &LayoutCheckpoints,
    ) {
        self.child_changed(node);
        self.touch_local_with_undo(above);
        if self.state.txn.scratch_queued.insert(above) {
            let depth = if self.tree.parent(node) == Some(above) {
                depth - 1
            } else {
                self.depth_of(above, slices).await
            };
            heap.push((depth, above));
        }
    }

    /// Whether `above` changes its height whenever `node` in it does: it adds up its children,
    /// and nothing limits the sum. An edit may miss such a box, or take another for one: both
    /// only cost it a layout.
    fn height_follows(&self, node: NodeKey, above: NodeKey) -> bool {
        use LengthValue::{Auto, Px};
        let style = self.tree.style(above);
        let only = self.tree.children(above).len() == 1;
        (style.display == Display::Block
            || style.display == Display::Flex && (only || style.flex_direction.is_column()))
            && in_flow(self.tree.style(node))
            && style.size[1] == Auto
            && matches!(style.min_size[1], Auto | Px(0.))
            && style.max_size[1] == Auto
            && self.state.caches.observation(&above).is_some_and(|obs| {
                !obs.questions.iter().any(|q| {
                    matches!(q, ObservedEntry::Box(_, _, space, _)
                        if self.state.arena.space(*space).fixed[1].is_some())
                })
            })
    }

    async fn validate(
        &mut self,
        roots: &[(NodeKey, ConstraintSpace, Solver)],
        slices: &LayoutCheckpoints,
    ) -> Result<RevalidationResult, LayoutRefusal> {
        // The boxes of the layouts the turn's edits retired, 256 a charge at most.
        while !self.state.txn.retiring.is_empty() {
            slices.charge().await;
            for _ in 0..8 {
                self.retire_one(true);
            }
        }
        let mut out = RevalidationResult {
            retired: core::mem::take(&mut self.state.txn.retired),
            ..Default::default()
        };
        // Check if any root is newly added or changed its ConstraintSpace/Solver.
        for &(r, ref space, solver) in roots {
            slices.charge().await;
            if !self.tree.contains(r) {
                continue;
            }
            let changed = match self.state.accepted_roots.get(&r) {
                None => true,
                Some(&(old_space, old_solver, _)) => {
                    if old_solver != solver {
                        true
                    } else {
                        let mut root_space = *space;
                        root_space.layout_root = true;
                        root_space.normalize_in_place(self.tree.deps(r), self.tree.hints(r));
                        self.state.arena.space(old_space) != root_space
                    }
                }
            };
            if changed {
                self.state.txn.mark_dirty(r);
            }
        }
        if self.state.txn.dirty.is_empty() {
            return Ok(out);
        }
        self.ensure_txn_turn();
        let mut heap = core::mem::take(&mut self.state.txn.scratch_heap);
        heap.clear();
        // Only a turn of distinct source replacements has a saved source for each
        // dirty node in the same order. A repeated post or another edit takes the full path.
        let posts =
            !self.state.txn.other_dirty && self.state.txn.dirty.len() == self.state.txn.undo.len();
        self.state.txn.walked = None;
        let mut single_root = None;
        let mut resized = false;
        if self.state.txn.dirty.len() == 1 && !posts {
            let node = self.state.txn.dirty.pop().unwrap();
            if self.tree.contains(node) {
                if roots.iter().any(|(r, ..)| *r == node) {
                    single_root = Some(node);
                    resized = self.tree.parent(node).is_none()
                        && self.state.accepted_roots.contains_key(&node)
                        && !self.state.deferred.roots.contains(&node);
                } else if self.state.txn.scratch_queued.insert(node) {
                    let depth = self.depth_of(node, slices).await;
                    heap.push((depth, node));
                }
            }
        } else {
            // The queue takes its room once, a place for each edited box, so a box queued
            // moves none before it.
            heap.reserve(self.state.txn.dirty.len());
            // The edited boxes are read from the last: the queue orders them by depth and
            // box, whatever order they enter it in.
            while let Some(node) = self.state.txn.dirty.pop() {
                if self.state.txn.dirty.len() % 32 == 0 {
                    slices.charge().await;
                }
                if !self.tree.contains(node) {
                    continue;
                }
                if posts && self.isolates(node, slices).await {
                    self.state.txn.walked = Some((node, false));
                    let leaves = self.tree.leaves.as_ref().unwrap();
                    let old = leaves.saved(self.state.txn.dirty.len());
                    if let Some(size) = old.text_offer(None).map_err(LayoutRefusal::Leaf)? {
                        slices.charge().await;
                        let new = self.tree.measured_leaf(node).unwrap();
                        if new.text_offer(Some(size[0])).map_err(LayoutRefusal::Leaf)? == Some(size)
                        {
                            continue;
                        }
                    }
                }
                // A newly mounted child has no accepted question to revalidate.
                // Its dirty parent will ask for the first answer in source order.
                if self.state.txn.inserted(node)
                    && self.tree.epoch(node) == self.tree.turn()
                    && self.state.caches.observation(&node).is_none()
                    && self.tree.parent(node).is_some_and(|p| {
                        self.state.txn.dirty_set.contains(&p)
                            && self.tree.epoch(p) == self.tree.turn()
                    })
                    && !roots.iter().any(|(r, ..)| *r == node)
                {
                    continue;
                }
                // Every push marks the node for the whole flush, even after it
                // leaves the heap. Rollback or retirement clears abandoned marks.
                if self.state.txn.scratch_queued.insert(node) {
                    let depth = self.depth_of(node, slices).await;
                    heap.push((depth, node));
                }
            }
        }
        self.state.txn.dirty_set.reclaim(&self.state.arena);
        let result: Result<(), LayoutRefusal> = async {
            while let Some((depth, node)) = single_root.take().map(|n| (0, n)).or_else(|| heap.pop()) {
                slices.charge().await;
                let walked = self.state.txn.walked.take().filter(|w| w.0 == node).map(|w| w.1);
                if !self.tree.contains(node) {
                    continue;
                }
                // If this node is a root:
                if let Some(&(_, ref space, solver)) = roots.iter().find(|(k, ..)| *k == node) {
                    self.touch_local_with_undo(node);
                    let old_root = self.state.accepted_roots.get(&node).map(|&(_, _, f)| f);
                    let root_space = || ConstraintSpace {
                        layout_root: true,
                        ..*space
                    };
                    self.state.deferred.collecting = resized.then_some(node);
                    let kind = QuestionKind::Layout(root_space());
                    let answer = self
                        .run_isolated(node, solver, kind, None, slices, &mut out)
                        .await;
                    self.state.deferred.collecting = None;
                    let new_frag = match answer? {
                        FrameAnswer::Layout(id) => id,
                        FrameAnswer::Intrinsic(_) => unreachable!(),
                    };
                    let _held = HeldFragment(self.state.arena.clone(), new_frag);
                    out.nodes_revalidated += 1;
                    out.full_roots += 1;
                    let (receipt, mut consumed) = ReceiptDiffJob::diff_with_patches(
                        &self.state.arena,
                        old_root,
                        new_frag,
                        &self.state.patched_live,
                        &self.state.patched_above,
                        resized,
                        slices,
                    )
                    .await;
                    if !self.state.patched_live.is_empty() {
                        consumed.push(node);
                        self.consume_patched_live(consumed, slices).await;
                    }
                    let space_id = if !self.tree.has_measured_leaf(node)
                        && !(solver == Solver::Grid && space.available[1] == Available::MinContent)
                    {
                        self.state.arena.retain_fragment_space(new_frag)
                    } else {
                        self.state.arena.intern_space_for(
                            &root_space(),
                            self.tree.deps(node),
                            self.tree.hints(node),
                        )
                    };
                    self.save_accepted_root_for_txn(node);
                    self.state.arena.retain(new_frag);
                    if let Some((old_s, _, old_f)) = self
                        .state
                        .accepted_roots
                        .insert(node, (space_id, solver, new_frag))
                    {
                        self.state.arena.release_space(old_s);
                        self.state.arena.release(old_f);
                    }
                    if roots.len() == 1 {
                        self.save_legacy_accepted_for_txn();
                        self.state.arena.retain(new_frag);
                        if let Some(old) = self.state.accepted.replace(new_frag) {
                            self.state.arena.release(old);
                        }
                    }
                    self.record_root(node, solver, space_id, new_frag);
                    out.receive(heap.len(), (node, true, receipt));
                    continue;
                }

                // Non-root node: check if we can revalidate in isolation at this boundary.
                let isolated = self.state.caches.observation(&node).and_then(|obs| {
                    let parent = obs.parent()?;
                    let refused = walked == Some(true)
                        || obs.missed != Missed::Nothing
                        || obs.questions.is_empty()
                        || !self.tree.contains(parent)
                        || self.tree.style(node).display == Display::None
                        || self.state.txn.scratch_queued.contains(&parent)
                        // A flex parent may consume sizing keywords that are
                        // invalid when this child is asked as a root.
                        || self.tree.has_unread_keywords(node)
                        // Its parent measured no content of a box without children.
                        || !self.tree.children(node).is_empty()
                            && obs.accepted().is_some_and(|id| {
                                self.state.arena.with(id, |f| f.children.is_empty())
                            })
                        // The parent asks for it at a given height as well, now that its
                        // content can be another there.
                        || breaks_at_content_height(&self.tree, &self.state.arena, node)
                            && !obs.questions.iter().any(|q| {
                                matches!(q, ObservedEntry::Box(_, _, space, _)
                                    if self.state.arena.space(*space).fixed[1].is_some_and(|f| f.1.0))
                            });
                    debug_assert!(walked.is_none() || self.asked_by_accepted_layout(node, obs, true));
                    (!refused).then_some(parent)
                });
                let parent = match isolated {
                    Some(parent) if walked.is_some() || self.isolates(node, slices).await => {
                        Some(parent)
                    }
                    _ => None,
                };
                let Some(parent) = parent else {
                    let obs = self.state.caches.observation(&node);
                    let asked_by = obs.and_then(ObservedNode::parent);
                    let parent = asked_by.or_else(|| self.tree.parent(node));
                    self.touch_local_with_undo(node);
                    if let Some(p) = parent.filter(|&p| self.tree.contains(p)) {
                        if walked == Some(true) {
                            self.state.txn.walked = Some((p, self.height_follows(node, p)));
                        }
                        self.queue_above((depth, node), p, &mut heap, slices).await;
                    }
                    continue;
                };

                // Try isolated revalidation of every question `parent` observed from `node`.
                self.touch_local_with_undo(node);
                out.nodes_revalidated += 1;
                let node_epoch = self.tree.epoch(node);
                let mut layout_diff: Option<(FragmentId, FragmentId)> = None;
                let mut layout_run_serial: u64 = 0;
                let obs = self.state.caches.observation(&node).expect("read above");
                let accepted = obs.accepted();
                let above = self.state.caches.observation(&parent);
                let several = obs.several_layouts() || above.is_some_and(|o| o.several_layouts());
                // The runs of several questions share a serial: the children's records
                // then hold what they all ask.
                let joins = (obs.questions.len() > 1).then(|| {
                    self.state.pass_serial = self.state.pass_serial.wrapping_add(1).max(1);
                    self.state.pass_serial
                });
                let mut updated = HeldAnswers::new(&self.state.arena, &obs.questions);
                for ans in updated.answers.iter_mut().flatten() {
                    let solver = ans.solver();
                    let qkind = match *ans {
                        ObservedEntry::Box(CacheKind::Layout, _, space, _) => {
                            QuestionKind::Layout(self.state.arena.space(space))
                        }
                        ObservedEntry::Box(_, _, space, _) => {
                            QuestionKind::Measure(self.state.arena.space(space))
                        }
                        ObservedEntry::Intrinsic(_, ref old) => {
                            let mut input = old.input();
                            input.epoch = node_epoch;
                            QuestionKind::Intrinsic(input)
                        }
                    };
                    let new_ans = self
                        .run_isolated(node, solver, qkind, joins, slices, &mut out)
                        .await?;
                    let style = self.tree.style(node);
                    *ans = match (&*ans, new_ans) {
                        (
                            ObservedEntry::Box(ck, _, space, old_frag),
                            FrameAnswer::Layout(new_frag),
                        ) => {
                            let layout = *ck == CacheKind::Layout;
                            let equal = self.state.arena.with_pair(*old_frag, new_frag, |a, b| {
                                parent_summary_eq(style, a, b)
                            });
                            if layout && self.state.last_root_run_serial != 0 {
                                layout_run_serial = self.state.last_root_run_serial;
                            }
                            // One layout answered two questions, and now two do. The parent
                            // knows which it places.
                            let placed = layout && Some(*old_frag) == accepted;
                            let differs = placed && layout_diff.is_some_and(|d| d.1 != new_frag);
                            if !equal || differs {
                                if placed
                                    && self.state.arena.with_pair(*old_frag, new_frag, |a, b| {
                                        a.size.height != b.size.height
                                    })
                                {
                                    let follows = self.height_follows(node, parent);
                                    self.state.txn.walked = Some((parent, follows));
                                }
                                self.state.arena.release(new_frag);
                                break;
                            }
                            self.state.arena.retain_space(*space);
                            if placed {
                                layout_diff = Some((*old_frag, new_frag));
                            }
                            ObservedEntry::Box(*ck, solver, *space, new_frag)
                        }
                        (ObservedEntry::Intrinsic(_, old), FrameAnswer::Intrinsic(new_sizes)) => {
                            if new_sizes != old.sizes {
                                break;
                            }
                            let mut input = old.input();
                            input.epoch = node_epoch;
                            ObservedEntry::Intrinsic(
                                solver,
                                alloc::rc::Rc::new(IntrinsicAnswer::new(solver, input, new_sizes)),
                            )
                        }
                        (_, FrameAnswer::Layout(id)) => {
                            self.state.arena.release(id);
                            break;
                        }
                        _ => break,
                    };
                    updated.held += 1;
                }

                if updated.held == updated.asked {
                    // Boundary holds! Nothing outside `node` can move or resize.
                    out.short_circuits += 1;
                    let has_patched_inside = self.state.patched_above.contains_key(&node);
                    if let Some((old_frag, new_frag)) = layout_diff {
                        // A measured leaf can change its text without changing
                        // any geometry. It still accepts its new fragment below.
                        let unchanged = !has_patched_inside
                            && (old_frag == new_frag
                                || self.tree.has_measured_leaf(node)
                                    && !self.state.patched_live.contains_key(&node)
                                    && self.state.arena.with_pair(old_frag, new_frag, |a, b| {
                                        a.node == b.node
                                            && a.index == b.index
                                            && a.scroll.is_none()
                                            && b.scroll.is_none()
                                            && a.children.is_empty()
                                            && b.children.is_empty()
                                            && Geometry::from(a) == Geometry::from(b)
                                    }));
                        if !unchanged {
                            let (receipt, consumed) = ReceiptDiffJob::diff_with_patches(
                                &self.state.arena,
                                Some(old_frag),
                                new_frag,
                                &self.state.patched_live,
                                &self.state.patched_above,
                                false,
                                slices,
                            )
                            .await;
                            let emitted = !receipt.ops.is_empty();
                            // An equal leaf still owns its current answer. Only a
                            // difference from the published subtree needs a substitute
                            // in the next receipt comparison.
                            let keep = emitted
                                || !consumed.is_empty()
                                || self.state.patched_live.contains_key(&node)
                                || several
                                || !self.tree.has_measured_leaf(node);
                            if emitted {
                                out.receive(heap.len(), (node, false, receipt));
                            }
                            self.consume_patched_live(consumed, slices).await;
                            if keep {
                                self.record_patched_live(node, new_frag, Some(parent), slices)
                                    .await;
                            }
                        }
                    }
                    // The record as it was keeps its references for a rollback.
                    let moved = self.state.txn.saves_observed(node);
                    let obs = self.state.caches.observation_mut(&node).unwrap();
                    if moved {
                        let old = Some(Box::new(obs.clone()));
                        let undo = TxnUndo::Observed { key: node, old };
                        self.state.txn.undo.push(undo);
                    }
                    // Replay replaces each answer in order, including the standing prefix.
                    updated.install_into(&mut obs.questions, moved);
                    if layout_run_serial != 0 {
                        obs.set_run(layout_run_serial, true);
                        obs.set_mixed(false);
                    }
                    if let Some((_, new_frag)) = layout_diff {
                        self.state.arena.retain(new_frag);
                        if let Some(old) = obs.replace_accepted(Some(new_frag)).filter(|_| !moved) {
                            self.state.arena.release(old);
                        }
                    } else if let Some(accepted) = obs.accepted().filter(|_| moved) {
                        self.state.arena.retain(accepted);
                    }
                    self.mark_patched_ancestors(node, Some(parent), slices)
                        .await;
                } else {
                    drop(updated);
                    if layout_run_serial != 0 && !self.tree.children(node).is_empty() {
                        self.state.txn.isolated.insert(node, layout_run_serial);
                    }
                    self.queue_above((depth, node), parent, &mut heap, slices)
                        .await;
                    self.state.txn.walked.get_or_insert((parent, false));
                }
            }
            Ok(())
        }
        .await;
        if heap.capacity() > KEPT {
            heap = Default::default();
        } else {
            heap.clear();
        }
        self.state.txn.scratch_queued.reclaim(&self.state.arena);
        self.state.txn.scratch_heap = heap;
        self.state.txn.flushed_since_turn = true;
        self.retire_isolated();
        result?;
        Ok(out)
    }
}

struct HeldFragment(FragmentArena, FragmentId);
impl Drop for HeldFragment {
    fn drop(&mut self) {
        self.0.release(self.1);
    }
}

/// Replay overwrites each question with its new answer. Only the completed
/// prefix owns arena references if a poll is abandoned or the boundary fails.
struct HeldAnswers {
    arena: FragmentArena,
    answers: [Option<ObservedEntry>; MAX_QUESTIONS],
    asked: u32,
    held: u32,
}
impl HeldAnswers {
    fn new(arena: &FragmentArena, questions: &ObservedQuestions) -> Self {
        let entries = questions.as_slice();
        debug_assert!(entries.len() <= MAX_QUESTIONS);
        Self {
            arena: arena.clone(),
            answers: core::array::from_fn(|i| entries.get(i).cloned()),
            asked: entries.len() as u32,
            held: 0,
        }
    }
    /// `moved`: the answers replaced still belong to the turn's record.
    fn install_into(mut self, target: &mut ObservedQuestions, moved: bool) {
        debug_assert_eq!(self.held as usize, target.len());
        for (i, slot) in self.answers[..self.held as usize].iter_mut().enumerate() {
            let old = target.replace_at(i, slot.take().unwrap());
            if !moved {
                old.release(&self.arena);
            }
        }
    }
}
impl Drop for HeldAnswers {
    fn drop(&mut self) {
        for answer in self.answers[..self.held as usize].iter().flatten() {
            answer.release(&self.arena);
        }
    }
}
