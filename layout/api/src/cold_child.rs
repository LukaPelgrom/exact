//! What the solvers' cold paths share: asking a child, publishing its fragment, and
//! recording what the parent read of it.
use crate::*;

/// What a parent reads of a child's fragment.
#[derive(Clone, Copy, Default)]
pub struct ChildSummary {
    pub size: LayoutSize,
    /// The overflow that reaches the parent.
    pub overflow: LayoutRect,
    pub baselines: Baselines,
    pub self_collapsing: bool,
    pub end_margin_strut: MarginStrut,
    pub bfc_block_offset: Option<LayoutUnit>,
    pub proof: HeightProof,
}

/// The border box of a box `size` large, in its own coordinates.
#[inline]
pub fn border_box(size: LayoutSize) -> LayoutRect {
    LayoutRect {
        width: size.width,
        height: size.height,
        ..Default::default()
    }
}

/// Whether a child whose own overflow is `ov` stays inside its parent, `size` large, at `off`.
#[inline]
pub fn rect_fits_in_box(ov: LayoutRect, off: LayoutPoint, size: LayoutSize) -> bool {
    i64::from(off.x.raw()) + i64::from(ov.x.raw()) >= 0
        && i64::from(off.y.raw()) + i64::from(ov.y.raw()) >= 0
        && i64::from(off.x.raw()) + i64::from(ov.x.raw()) + i64::from(ov.width.raw())
            <= i64::from(size.width.raw())
        && i64::from(off.y.raw()) + i64::from(ov.y.raw()) + i64::from(ov.height.raw())
            <= i64::from(size.height.raw())
}

fn has_tracks(s: &BoxStyle) -> [bool; 2] {
    let grid = matches!(s.display, Display::Grid | Display::GridLanes);
    let repeats = &s.grid_container.auto_repeat;
    [
        grid && (!s.grid.columns.is_empty() || repeats[0].is_some()),
        grid && (!s.grid.rows.is_empty() || repeats[1].is_some()),
    ]
}

/// Whether a box without children still has content size in each axis: the explicit
/// tracks of a grid, which exist without items (CSS Grid 2 §7.1). The rows of empty grid
/// lanes give it no height, as in Chromium.
pub fn sized_by_tracks(s: &BoxStyle) -> [bool; 2] {
    let [columns, rows] = has_tracks(s);
    [columns, rows && s.display == Display::Grid]
}

/// Whether only the grid solver can lay out a box without children: its rows give it a
/// height, or it scrolls to its tracks.
pub fn childless_needs_tracks(s: &BoxStyle) -> bool {
    sized_by_tracks(s)[1] || s.is_scroll_container() && has_tracks(s).contains(&true)
}

impl FragmentArena {
    /// Reads the answer `id` for a parent that forwards no out-of-flow box and no float.
    /// Releases it and returns `None` when it has one.
    #[inline(always)]
    pub fn read_child(&self, id: FragmentId, style: &BoxStyle) -> Option<ChildSummary> {
        let (child, contained) = self.with(id, |f| {
            let child = ChildSummary {
                size: f.size,
                overflow: f.overflow_for_parent(style),
                baselines: f.baselines,
                self_collapsing: f.self_collapsing,
                end_margin_strut: f.end_margin_strut,
                bfc_block_offset: f.bfc_block_offset,
                proof: f.proof,
            };
            let contained = f.out_of_flow.is_empty() && f.exclusions_out.is_none();
            (child, contained)
        });
        if !contained {
            self.release(id);
            return None;
        }
        Some(child)
    }

    /// Whether the children of `list` overflow neither edge of a patched box that got shorter,
    /// to `height`. What they overflowed was inside it, and the later ones have moved up.
    pub fn holds_overflow(
        &self,
        tree: &dyn LayoutTree,
        list: &ChildList,
        height: LayoutUnit,
    ) -> bool {
        list.iter().all(|c| {
            let overflow = self.with(c.fragment, |f| f.overflow_for_parent(tree.style(f.node)));
            let above = i64::from(c.offset.y.raw()) + i64::from(overflow.y.raw());
            above >= 0 && above + i64::from(overflow.height.raw()) <= i64::from(height.raw())
        })
    }

    /// Inserts `fragment` under the runner's `key`, or under `space` when the parent asked
    /// without one.
    #[inline(always)]
    pub fn insert_box(
        &self,
        key: Option<(SpaceId, Epoch)>,
        space: &ConstraintSpace,
        info: &NodeInfo<'_>,
        mut fragment: Fragment,
    ) -> FragmentId {
        if let Some(key) = key {
            fragment.key = key;
            return self.insert(fragment);
        }
        self.insert_in_space(space, info.deps, info.hints, info.epoch, fragment)
    }

    /// Inserts the fragment of a box without child fragments: a leaf, an empty box, or a
    /// scroll container whose scrollport is its whole content.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    pub fn insert_childless(
        &self,
        (node, info): (NodeKey, &NodeInfo<'_>),
        space: &ConstraintSpace,
        size: LayoutSize,
        padding: LayoutSides,
        baselines: Baselines,
        bfc_block_offset: Option<LayoutUnit>,
        proof: HeightProof,
    ) -> FragmentId {
        let style = info.style;
        if !style.is_scroll_container() {
            return self.insert_leaf_in_space(
                space,
                info.deps,
                info.hints,
                info.epoch,
                node,
                size,
                padding,
                style.border,
                baselines,
                bfc_block_offset,
                proof,
            );
        }
        let fragment = Fragment {
            node,
            size,
            overflow: border_box(size),
            scroll: ScrollContent::default().finish(style, size, [false; 2]),
            padding,
            border: style.border,
            baselines,
            bfc_block_offset,
            proof,
            ..Default::default()
        };
        self.insert_in_space(space, info.deps, info.hints, info.epoch, fragment)
    }
}

impl ColdObs {
    /// A parent's one `Layout` question to a child, answered by `fragment`. Each side is
    /// its node, solver and run; the child's run is 0 when its answer was reused.
    #[inline]
    pub fn layout(
        (parent, parent_solver, parent_run): (NodeKey, Solver, u64),
        (child, child_solver, child_run): (NodeKey, Solver, u64),
        fragment: FragmentId,
    ) -> Self {
        Self {
            parent,
            parent_solver,
            parent_run,
            child,
            child_solver,
            child_run: core::num::NonZeroU64::new(child_run),
            fragment,
            ineligible: false,
            measure_unconstrained_block: false,
            intrinsic_sizes: None,
            max_content_only: false,
            held: false,
        }
    }
}

impl ColdContext<'_> {
    /// The serial of `node`'s run, 0 when nothing is recorded, and whether it is the run
    /// that made `prev`. That run's observations stand for each child reused in its slot.
    #[inline(always)]
    pub fn start_run(
        &mut self,
        ctx: &StepContext<'_>,
        node: (NodeKey, &NodeInfo<'_>),
        space: &ConstraintSpace,
        children: usize,
    ) -> (u64, bool) {
        if !self.recording_obs() {
            return (0, false);
        }
        core::hint::cold_path();
        if self.records_anew() {
            return (self.alloc_serial(), false);
        }
        match self.kept_run(ctx, node, space, children) {
            Some(serial) => (serial, true),
            None => (self.alloc_serial(), false),
        }
    }

    fn kept_run(
        &self,
        ctx: &StepContext<'_>,
        (node, info): (NodeKey, &NodeInfo<'_>),
        space: &ConstraintSpace,
        children: usize,
    ) -> Option<u64> {
        let prev = self.prev?;
        let same = ctx.arena.with_space(prev, |f, kept| {
            f.node == node
                && f.children.len() == children
                && f.out_of_flow.is_empty()
                && f.provisional == ctx.provisional
                && kept.answers(space, info)
        });
        same.then(|| self.prev_serial(node)).flatten()
    }

    /// An earlier answer to the same question, retained: from `slot` of a previous
    /// parent, which returns `true`, or from the cache. Without one, the child's layout
    /// in `slot`.
    #[inline(always)]
    pub fn reuse_child(
        &mut self,
        ctx: &StepContext<'_>,
        slot: Option<(FragmentId, usize)>,
        child: (NodeKey, &NodeInfo<'_>),
        space: &ConstraintSpace,
    ) -> Result<(FragmentId, bool), Option<FragmentId>> {
        // A first layout has neither, and asks this of every box.
        if slot.is_none() && !self.has_caches() {
            return Err(None);
        }
        self.find_child(ctx, slot, child, space)
    }

    /// The layout in `slot`, an earlier layout and a child's place in it, where the child still
    /// answers so. The caller releases it.
    #[inline(always)]
    pub fn reuse_slot(
        &self,
        arena: &FragmentArena,
        slot: Option<(FragmentId, usize)>,
        child: (NodeKey, &NodeInfo<'_>),
        space: &ConstraintSpace,
    ) -> Option<FragmentId> {
        let slot = slot?;
        core::hint::cold_path();
        self.reuse_at(arena, slot, child, space).ok()
    }

    #[inline(never)]
    fn reuse_at(
        &self,
        arena: &FragmentArena,
        (parent, index): (FragmentId, usize),
        child: (NodeKey, &NodeInfo<'_>),
        space: &ConstraintSpace,
    ) -> Result<FragmentId, Option<FragmentId>> {
        let id = arena.reuse_child_at(parent, index, child, space)?;
        if self.outdated(child.0, id) {
            arena.release(id);
            return Err(Some(id));
        }
        Ok(id)
    }

    fn find_child(
        &mut self,
        ctx: &StepContext<'_>,
        slot: Option<(FragmentId, usize)>,
        child: (NodeKey, &NodeInfo<'_>),
        space: &ConstraintSpace,
    ) -> Result<(FragmentId, bool), Option<FragmentId>> {
        let in_slot = slot.map_or(Err(None), |at| self.reuse_at(ctx.arena, at, child, space));
        in_slot.map(|id| (id, true)).or_else(|earlier| {
            let id = self.lookup_cached(ctx, child, space).ok_or(earlier)?;
            Ok((id, false))
        })
    }

    /// Lays out a child through its solver's cold path, and returns its run.
    #[inline(always)]
    pub fn ask_child(
        &mut self,
        ctx: &StepContext<'_>,
        (node, info): (NodeKey, &NodeInfo<'_>),
        space: ConstraintSpace,
        prev: Option<FragmentId>,
        budget: &mut Budget,
    ) -> Option<(FragmentId, u64)> {
        let solver = info.style.display.child_solver();
        let question = QuestionKind::Layout(space);
        match self.try_answer(solver, &question, &ctx.cold_child(node), prev, budget)? {
            Ok(FrameAnswer::Layout(id)) => Some((id, self.last_serial())),
            _ => None,
        }
    }

    /// Reuses a child's earlier answer or asks for one. Returns its run, 0 when reused,
    /// and whether it came from `slot`. `prev` is the child's previous fragment when
    /// `slot` does not lead to it.
    #[inline]
    pub fn layout_child(
        &mut self,
        ctx: &StepContext<'_>,
        child: (NodeKey, &NodeInfo<'_>),
        space: ConstraintSpace,
        slot: Option<(FragmentId, usize)>,
        prev: Option<FragmentId>,
        budget: &mut Budget,
    ) -> Option<(FragmentId, u64, bool)> {
        let earlier = match self.reuse_child(ctx, slot, child, &space) {
            Ok((id, in_slot)) => return Some((id, 0, in_slot)),
            Err(earlier) => earlier,
        };
        let (id, run) = self.ask_child(ctx, child, space, prev.or(earlier), budget)?;
        Some((id, run, false))
    }
}

impl<'a> StepContext<'a> {
    /// The context of a cold question to the child `node`, whose answer is keyed by the
    /// space it was asked in.
    #[inline]
    pub fn cold_child(&self, node: NodeKey) -> StepContext<'a> {
        StepContext {
            prior: None,
            tree: self.tree,
            arena: self.arena,
            node,
            key: None,
            child: None,
            child_proof: None,
            provisional: self.provisional,
            shaping: &[],
            inline_cache: None,
        }
    }
}

/// The baseline of a leaf's box, whose content starts `top` below its border edge. A scroll
/// container's stays in its border box (CSS Align 3 §9.1).
pub fn leaf_baseline(
    tree: &dyn LayoutTree,
    node: NodeKey,
    height: LayoutUnit,
    top: LayoutUnit,
    line: LayoutUnit,
) -> LayoutUnit {
    let line = line + top;
    if line > height && tree.style(node).is_scroll_container() {
        height
    } else {
        line
    }
}
