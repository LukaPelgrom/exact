//! Asking one question of the job, and the frames that answer it.
use super::*;

/// The parts of a job a question reads and writes. The tree is only read, so a cold run
/// that borrows it can ask a question of its own.
pub(crate) struct Asking<'a, T> {
    pub(crate) tree: &'a T,
    pub(crate) registry: &'a SolverRegistry,
    pub(crate) state: &'a mut JobState,
}

impl<T: LayoutTree> Asking<'_, T> {
    #[inline(never)]
    pub(crate) fn ask(
        &mut self,
        work: &mut Work,
        mut q: Question,
        budget: Option<&mut Budget>,
    ) -> Result<(), LayoutRefusal> {
        if !self.tree.contains(q.node) {
            return Err(LayoutRefusal::UnknownNode);
        }
        let root = work.stack.is_empty() && !work.nested;
        if root && self.tree.has_unread_keywords(q.node) {
            return Err(LayoutRefusal::MisplacedFlexItemKeywords);
        }
        let writing = match &q.kind {
            QuestionKind::Layout(space) | QuestionKind::Measure(space) => space.writing,
            QuestionKind::Intrinsic(input) => input.writing,
        };
        if writing.mode.is_unsupported() {
            return Err(LayoutRefusal::UnsupportedWritingMode);
        }
        self.tree.check_subtree(q.node)?;
        // A column container and the block flow it measures at the same
        // node answer different questions, including on a cache hit.
        if q.solver == Solver::Block
            && self.tree.style(q.node).establishes_columns()
            && !work
                .stack
                .last()
                .is_some_and(|caller| caller.node == q.node)
        {
            q.solver = Solver::Columns;
        }
        let caller = work
            .record_observations
            .then(|| {
                work.stack.last().map(|f| Caller {
                    node: f.node,
                    solver: f.solver_id,
                    epoch: self.tree.epoch(f.node),
                    run: f.joins.unwrap_or(f.run_serial),
                    joined: f.joins.is_some(),
                    earlier: f.joins.is_some_and(|run| run <= self.state.txn.run_before),
                    measuring: f.run_serial == 0,
                })
            })
            .flatten();
        let kind = if matches!(q.kind, QuestionKind::Measure(_)) {
            CacheKind::Measure
        } else {
            CacheKind::Layout
        };
        if let QuestionKind::Layout(space) | QuestionKind::Measure(space) = &mut q.kind {
            if !(work.preserve_layout_root && root) {
                space.layout_root = root;
            }
            if let Some(leaf) = self
                .registry
                .leaf
                .filter(|_| self.tree.has_measured_leaf(q.node))
            {
                (leaf.apply_offer)(self.tree, q.node, space)?;
            }
        }
        let epoch = self.tree.epoch(q.node);
        let input = match &mut q.kind {
            QuestionKind::Layout(space) | QuestionKind::Measure(space) => {
                let deps = self.tree.deps(q.node);
                // The grid's row sizing reads the minimum offer even without a percentage.
                let grid_reads;
                let deps =
                    if q.solver == Solver::Grid && space.available[1] == Available::MinContent {
                        grid_reads = SubtreeDeps {
                            available_block: 1,
                            ..*deps
                        };
                        &grid_reads
                    } else {
                        deps
                    };
                space.normalize_in_place(deps, self.tree.hints(q.node));
                let flex_measure_hit = kind == CacheKind::Measure
                    && q.solver == Solver::Flex
                    && self.has_builtin_solver(Solver::Flex);
                let cached = (!self.state.caches.is_empty())
                    .then(|| self.state.caches.get(&q.node))
                    .flatten()
                    .filter(|cache| cache.may_answer(epoch))
                    .and_then(|cache| {
                        Some((cache, self.state.arena.lookup_normalized_space(space)?))
                    });
                let id = if let Some((cache, id)) = cached {
                    let find = |kind| Some((cache.lookup(q.solver, kind, (id, epoch))?, kind));
                    let hit = find(kind).or_else(|| {
                        let (hit, _) = find(CacheKind::Layout).filter(|_| flex_measure_hit)?;
                        Some((hit, CacheKind::MeasuredByLayout))
                    });
                    if let Some(((frag_id, proof), kind)) = hit {
                        let answer = FrameAnswer::Layout(frag_id);
                        if work.record_observations && caller.is_some() {
                            let input = CacheInput::Box(kind, id, epoch);
                            self.record_observation(
                                caller.as_ref(),
                                q.node,
                                q.solver,
                                input,
                                answer,
                                None,
                            );
                        }
                        self.state.arena.retain(frag_id);
                        work.answer = Some(Ok(answer));
                        work.answer_proof = Some(proof);
                        return Ok(());
                    }
                    self.state.arena.retain_space(id);
                    id
                } else {
                    self.state.arena.intern_normalized_space(space)
                };
                CacheInput::Box(kind, id, epoch)
            }
            QuestionKind::Intrinsic(i) => {
                i.epoch = epoch;
                *i = i.normalize_for(
                    q.solver,
                    self.tree.deps(q.node),
                    self.tree.hints(q.node),
                    self.tree.style(q.node),
                    self.tree.has_measured_leaf(q.node),
                );
                if let Some(sizes) = self
                    .state
                    .caches
                    .get(&q.node)
                    .and_then(|cache| cache.intrinsic(q.solver, *i))
                {
                    let answer = FrameAnswer::Intrinsic(sizes);
                    if work.record_observations && caller.is_some() {
                        let input = CacheInput::Intrinsic(*i);
                        self.record_observation(
                            caller.as_ref(),
                            q.node,
                            q.solver,
                            input,
                            answer,
                            None,
                        );
                    }
                    work.answer = Some(Ok(answer));
                    return Ok(());
                }
                CacheInput::Intrinsic(*i)
            }
        };
        let started = self.start(work, &q, input, caller, budget);
        if started.is_err() {
            input.release(&self.state.arena);
        }
        started
    }

    /// Answers a question that no cache answers within `budget`, or puts its frame on the
    /// stack. The caller releases the input of a refused one.
    fn start(
        &mut self,
        work: &mut Work,
        q: &Question,
        input: CacheInput,
        caller: Option<Caller>,
        budget: Option<&mut Budget>,
    ) -> Result<(), LayoutRefusal> {
        let leaf_source = if self.tree.has_leaf_storage()
            && matches!(q.solver, Solver::Block | Solver::Flex | Solver::Grid)
        {
            self.tree.leaf_source(q.node)
        } else {
            None
        };
        let (solver, poolable) = if let Some(source) = leaf_source {
            let leaf = self
                .registry
                .leaf
                .ok_or(LayoutRefusal::UnlinkedSolver("measured leaf"))?;
            if let Some(budget) = budget.filter(|b| b.remaining > 0) {
                budget.charge(1);
                let key = match input {
                    CacheInput::Box(_, s, e) => Some((s, e)),
                    _ => None,
                };
                let ctx = StepContext {
                    prior: None,
                    tree: self.tree,
                    arena: &self.state.arena,
                    node: q.node,
                    key,
                    child: None,
                    child_proof: None,
                    provisional: None,
                    shaping: &[],
                    inline_cache: None,
                };
                let answer = (leaf.answer)(
                    &q.kind,
                    source.map(Rc::as_ref),
                    &ctx,
                    self.tree.epoch(q.node),
                    &mut self.state.leaf_memos,
                    budget,
                )?;
                self.finish_inline_answer(work, caller.as_ref(), q.node, q.solver, input, answer);
                return Ok(());
            }
            ((leaf.frame)(&q.kind, source.cloned()), false)
        } else {
            let save_root_cold = budget.is_none()
                && work.stack.is_empty()
                && self.registry.is_default()
                && self.tx_root_cold_ok(work, q, input)
                && Work::pool_slot(q.solver).is_some();
            if self.registry.is_default() {
                if let Some(budget) = budget.filter(|b| {
                    b.remaining > 0
                        && (!work.record_observations
                            || self.state.bookmarks.get(&q.node).is_none()
                            || (q.solver == Solver::Grid
                                && self.tree.style(q.node).display.is_grid_lanes()))
                }) {
                    if let Some(outcome) = self.try_ask_inline(work, q, input, budget) {
                        self.finish_inline_answer(
                            work,
                            caller.as_ref(),
                            q.node,
                            q.solver,
                            input,
                            outcome?,
                        );
                        return Ok(());
                    }
                }
            }
            let framed = if let Some(framed) = self.registry.configured_frame(q) {
                (framed?, false)
            } else {
                let pooled = work.pop_pooled_frame(q.solver, q.node, &q.kind);
                let build = || self.registry.factory(q.solver)(q.node, &q.kind);
                (pooled.map_or_else(build, Ok)?, true)
            };
            if save_root_cold {
                work.root_cold = Some(q.kind.clone());
            }
            framed
        };
        // Frames read the records of the layout before.
        if work.record_observations {
            self.state.deferred.collecting = None;
            self.apply_waiting();
        }
        work.stack.push(ActiveFrame {
            poolable,
            solver_id: q.solver,
            node: q.node,
            caller,
            run_serial: 0,
            joins: None,
            input,
            solver,
            shaping: Vec::new(),
            provisional: None,
        });
        self.state.enter(self.tree, work);
        Ok(())
    }

    /// Keeps the answer of the frame on top of the stack and hands it to the frame below.
    pub(crate) fn finish_frame(&mut self, w: &mut Work, mut answer: FrameAnswer) {
        w.clear_answer(&self.state.arena);
        let frame = w.stack.pop().unwrap();
        let cache = self.state.caches.cache_for(&self.state.arena, frame.node);
        let mut provisional = frame.provisional;
        let mut proof = None;
        match (answer, frame.input) {
            (FrameAnswer::Layout(id), CacheInput::Box(kind, space, epoch)) => {
                let id = if provisional.is_none() {
                    let (f_proof, f_prov) =
                        cache.store_finished(frame.solver_id, kind, id, space, epoch, false);
                    proof = Some(f_proof);
                    provisional = f_prov;
                    id
                } else {
                    let (f_proof, f_prov, updated) = LayoutJob::<T>::finish_provisional(
                        &self.state.arena,
                        cache,
                        frame.solver_id,
                        kind,
                        id,
                        space,
                        epoch,
                        provisional,
                        false,
                    );
                    proof = Some(f_proof);
                    provisional = f_prov;
                    answer = updated;
                    let FrameAnswer::Layout(id) = updated else {
                        unreachable!()
                    };
                    id
                };
                frame.finished_children(&mut self.state.bookmarks, &self.state.arena, id);
                if w.stack.is_empty() {
                    self.state.last_root_run_serial = frame.run_serial;
                }
            }
            (FrameAnswer::Intrinsic(s), CacheInput::Intrinsic(k)) => {
                if provisional.is_none() {
                    cache.store_intrinsic(frame.solver_id, k, s);
                }
            }
            _ => panic!("solver answered a different question"),
        }
        if w.record_observations && !w.stack.is_empty() {
            self.record_observation(
                frame.caller.as_ref(),
                frame.node,
                frame.solver_id,
                frame.input,
                answer,
                Some(frame.run_serial),
            );
        }
        if let Some(parent) = w.stack.last_mut() {
            parent.provisional = parent.provisional.max(provisional);
        }
        if frame.poolable {
            w.recycle_frame(frame.solver_id, frame.solver);
        }
        w.answer = Some(Ok(answer));
        w.answer_proof = proof;
    }

    /// Answers `q` whole, with the frames above those already on the stack, for a run that
    /// records nothing and whose budget has no end. `None` when the answer is refused or
    /// provisional: the box that asked is then answered by a frame itself.
    #[inline(never)]
    pub(super) fn answer_whole(
        &mut self,
        work: &mut Work,
        q: Question,
        budget: &mut Budget,
    ) -> Option<FrameAnswer> {
        let base = work.stack.len();
        let outer = core::mem::replace(&mut work.nested, true);
        let mut next = Some(q);
        loop {
            let refused = match next.take() {
                Some(q) => self.ask(work, q, Some(budget)).is_err(),
                None if work.stack.len() == base => break,
                None => match self.state.step_top(work, self.tree, budget) {
                    FrameStep::Continue => false,
                    FrameStep::Ask(q) => {
                        work.clear_answer(&self.state.arena);
                        next = Some(q);
                        false
                    }
                    FrameStep::Finish(answer) => {
                        self.finish_frame(work, answer);
                        false
                    }
                    FrameStep::Refuse(_) | FrameStep::Shape(_) => true,
                },
            };
            if refused {
                work.clear_answer(&self.state.arena);
                while work.stack.len() > base {
                    let frame = work.stack.pop().unwrap();
                    frame.input.release(&self.state.arena);
                }
                break;
            }
        }
        work.nested = outer;
        work.answer_proof = None;
        let answer = work.answer.take()?.ok()?;
        if let FrameAnswer::Layout(id) = answer {
            if self.state.arena.with(id, |f| f.provisional.is_some()) {
                self.state.arena.release(id);
                return None;
            }
        }
        Some(answer)
    }
}
