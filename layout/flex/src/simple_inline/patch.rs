//! Reuse of earlier layouts and chunk-shared incremental patching for `simple_inline` flex.
use super::solve_simple_flex;
use super::support::{
    height_sets_width, prebuilt_info, reads_incoming_percent, ContainerMetrics, SimpleItem,
};
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

/// The item's layout in `child_space` from its container's previous layout or the cache.
/// Without one, its layout in that previous layout.
#[inline(never)]
fn earlier_layout(
    it: &mut SimpleItem,
    info: &NodeInfo<'_>,
    idx: usize,
    child_space: &ConstraintSpace,
    prev: Option<FragmentId>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
) -> Result<FragmentId, Option<FragmentId>> {
    let ch = it.node;
    if prev.is_none() && !cold.has_cache(ch) {
        return Err(None);
    }
    let slot = prev.map(|pf| (pf, idx));
    let (found, in_slot) = cold.reuse_child(ctx, slot, (ch, info), child_space)?;
    if in_slot {
        it.set_obs_reused_prev(true);
    }
    let taken = !in_slot || cold.prev_holds_taken;
    cold.answers_taken += u32::from(taken);
    it.set_holds_taken_answer(taken);
    it.set_given(child_space);
    it.obs_serial = 0;
    Ok(found)
}

/// Resolve a nested container flex item: try `prev` verbatim reuse, then `TX` cache lookup,
/// then synchronous cold-inline solve. Updates `it.obs_serial` and `it.obs_reused_prev`.
/// `again` is the item's fragment from earlier in this run.
#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_flex_child_container(
    it: &mut SimpleItem,
    idx: usize,
    child_space: &ConstraintSpace,
    prev: Option<FragmentId>,
    again: Option<FragmentId>,
    ctx: &StepContext<'_>,
    calc: &CalcTable,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<FragmentId> {
    let ch = it.node;
    let info = ctx.tree.node_info(ch);
    if child_space.fixed[1].is_none() && breaks_by_percentage(ctx.tree, &info, calc) {
        return None;
    }
    it.set_obs_reused_prev(false);
    if let Some(id) = again.filter(|_| cold.recording_obs()) {
        core::hint::cold_path();
        // Kept even when an earlier turn has the answer below: a later resize that leaves
        // this width as it is asks the item's content height again.
        cold.keep_layout(ch, it.child_display.child_solver(), id);
    }
    let mut child_prev = again;
    if prev.is_some() || cold.has_caches() {
        match earlier_layout(it, &info, idx, child_space, prev, ctx, cold) {
            Ok(id) => return Some(id),
            Err(earlier) => child_prev = again.or(earlier),
        }
    }
    // Laid out again, the item reuses what its layout earlier in the run can.
    if let Some(id) = again.filter(|_| cold.answers_generally()) {
        core::hint::cold_path();
        // Boxes above that are laid out again ask this again: without the answer, each
        // level would double the work.
        cold.keep_layout(ch, it.child_display.child_solver(), id);
    }
    let outer = (cold.prev_holds_taken, cold.prev_of_this_run);
    cold.prev_holds_taken = again.map_or(outer.0, |_| it.holds_taken_answer());
    cold.prev_of_this_run |= again.is_some();
    let taken = cold.answers_taken;
    let id = solve_child_container(
        (ch, &info),
        it.child_display,
        child_space,
        ctx,
        cold,
        child_prev,
        budget,
        depth,
        prev.is_none() && !cold.answers_generally(),
    );
    (cold.prev_holds_taken, cold.prev_of_this_run) = outer;
    let id = id?;
    it.set_holds_taken_answer(cold.answers_taken != taken);
    it.obs_serial = if cold.recording_obs() {
        it.set_given(child_space);
        cold.last_serial()
    } else {
        0
    };
    Some(id)
}

#[inline]
pub(super) fn can_bookmark_flex_column(s: &BoxStyle, m: &ContainerMetrics, inner_main: U) -> bool {
    m.a == 1
        && s.writing.mode == WritingMode::HorizontalTb
        && s.flex_direction == FlexDirection::Column
        && s.flex_wrap == FlexWrap::Nowrap
        && m.c_definite[0]
        && m.c_inner[1].is_none()
        && m.c_max[1].is_none()
        && m.c_min[1] == m.c_edges[1]
        && !s.is_scroll_container()
        && m.abs_count == 0
        && inner_main < U::MAX - m.c_edges[1]
        && matches!(
            s.justify_content,
            JustifyContent::Normal | JustifyContent::Start | JustifyContent::FlexStart
        )
}

#[inline]
pub(super) fn flex_item_bookmark_ok(
    s: &BoxStyle,
    cs: &BoxStyle,
    child_overflow: LayoutRect,
    offset: LayoutPoint,
    h: U,
    left: U,
    inner_w: U,
    child_proof: HeightProof,
) -> bool {
    crate::resume::item(cs, s)
        && child_proof != HeightProof::Unproved
        && child_overflow.y >= ZERO
        && i64::from(child_overflow.y.raw()) + i64::from(child_overflow.height.raw())
            <= i64::from(h.raw())
        && i64::from(offset.x.raw()) + i64::from(child_overflow.x.raw()) >= i64::from(left.raw())
        && i64::from(offset.x.raw())
            + i64::from(child_overflow.x.raw())
            + i64::from(child_overflow.width.raw())
            <= i64::from(left.raw()) + i64::from(inner_w.raw())
}

/// Compute automatic minimum main size when `flex-basis` is definite (`opt_base`) and
/// the item has children or a measured leaf, returning `None` when `FlexJob` is needed.
/// A container's minimum is not measured: it is zero, with an upper bound when the
/// bound exceeds the base size, which the line then checks its targets against.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn auto_min_for_opt_base(
    a: usize,
    base: U,
    it: &SimpleItem,
    cross_known: Option<U>,
    leaf_src: Option<&dyn MeasureLeaf>,
    m: &ContainerMetrics,
    env: EnvRevision,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<(U, Option<U>)> {
    if a == 1 {
        return None;
    }
    if let Some(src) = leaf_src {
        let known_b = cross_known.map(|v| (v - it.edges[1]).max(ZERO));
        let (min_w, _, _, _) = measure_leaf_cached(
            ctx.tree,
            it.node,
            src,
            env,
            [None, known_b],
            cold.leaf_memos,
        )?;
        return Some((it.content_minimum(0, min_w + it.edges[0]), None));
    }
    if height_sets_width(m, ctx, cold, it.node) {
        return None;
    }
    let min_w =
        crate::intrinsic::simple_content_width(it.node, env, false, ctx, cold, budget, depth)?;
    let bound = it.content_minimum(0, min_w);
    Some((ZERO, (bound > base).then_some(bound)))
}

/// Chunk-shared incremental patch for a column, or for a wrapping row of automatic height,
/// when a small set of children changed height without changing widths or line breaks.
/// The caller drops the observations of a patch that returns `None`.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn try_patch_prev_flex(
    node: NodeKey,
    s: &BoxStyle,
    space: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    info: &NodeInfo<'_>,
    pf: FragmentId,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<FragmentId> {
    let kids = info.children;
    let wraps = s.flex_wrap == FlexWrap::Wrap;
    let is_col = s.flex_direction == FlexDirection::Column;
    let is_row_wrap = s.flex_direction == FlexDirection::Row
        && wraps
        && matches!(
            s.align_items,
            AlignItems::Stretch | AlignItems::FlexStart | AlignItems::Normal
        );
    if (!is_col && !is_row_wrap) || s.is_scroll_container() || s.aspect_ratio.is_some() {
        return None;
    }
    let tree = ctx.tree;
    // An absolute child, which stands after the items, does not move with them.
    if !kids.last().is_some_and(|&last| in_flow(tree.style(last))) {
        return None;
    }
    let c = Container::new(s, space, tree.calc_table()).ok()?;
    let height = c.inner[1];
    if height.is_some() && !is_col
        || height.is_none()
            && (is_col && wraps
                || s.size[1] != LengthValue::Auto
                || space.fixed[1].is_some()
                || (!space.ignore_own_bounds[1]
                    && ((s.min_size[1] != LengthValue::Auto && !s.min_size[1].is_zero_px())
                        || s.max_size[1] != LengthValue::Auto)))
    {
        return None;
    }
    let BoxMetrics { padding, edges, .. } = c.metrics;
    let inner = c.inner[0]?;
    let target_w = inner + edges[0];
    let m = ContainerMetrics {
        node,
        a: usize::from(is_col),
        b: usize::from(!is_col),
        c_pad: [padding.top, padding.right, padding.bottom, padding.left],
        c_border: s.border,
        c_edges: edges,
        c_min: c.metrics.min,
        c_max: c.metrics.max,
        c_inner: [Some(inner), height],
        c_definite: [true, c.definite[1]],
        fit_offer: None,
        col_max_content: false,
        c_gap: [ZERO; 2],
        item_basis: [Some(inner), height.filter(|_| c.definite[1])],
        sole_flex: None,
        abs_count: 0,
    };
    let (stands, old_h, old_bl, laid_out) = ctx.arena.with_space(pf, |f, kept| {
        let ok = f.node == node
            && info.style_epoch <= f.key.1
            && f.children.len() == kids.len()
            && f.padding == padding
            && f.border == m.c_border
            && f.size.width == target_w
            && f.proof != HeightProof::Unproved
            && f.provisional.is_none()
            && f.out_of_flow.is_empty()
            && (height.is_some() || f.overflow == border_box(f.size))
            && kept.answers(space, &info);
        (ok, f.size.height, f.baselines, f.key.1)
    });
    if !stands {
        return None;
    }

    let mut dirty = [0usize; 4];
    let mut dirty_len = 0usize;
    for (i, &ch) in kids.iter().enumerate() {
        let (placed, _) = ctx.arena.prev_child_at(pf, i, ch)?;
        if !cold.stands(ctx, ch, placed, laid_out) {
            // Its width stays only with its style.
            if dirty_len == dirty.len()
                || (is_row_wrap && dirty_len == 1)
                || tree.style_epoch(ch) > laid_out
            {
                return None;
            }
            dirty[dirty_len] = i;
            dirty_len += 1;
        }
    }
    if dirty_len == 0 {
        return None;
    }
    if is_col && dirty[dirty_len - 1] - dirty[0] >= 8 {
        return None;
    }
    let rec_obs = cold.recording_obs();
    let prev_serial = if rec_obs {
        Some(cold.prev_serial(node)?)
    } else {
        None
    };

    let needed = if is_col { 24u32 } else { 48u32 };
    if budget.remaining < needed {
        cold.mark_transient_decline();
        return None;
    }
    let list = ctx.arena.with(pf, |f| f.children.clone());
    let patch = FlexPatch {
        ctx,
        s,
        space,
        key,
        info,
        depth,
        m,
        width: target_w,
        old_h,
        old_bl,
        serial: prev_serial,
    };
    if is_col {
        patch.column(list, &dirty[..dirty_len], cold, budget)
    } else {
        patch.wrapped_row(list, dirty[0], cold, budget)
    }
}

/// The padding and border on both sides of each axis.
fn padding_box_edges(pad: [U; 4], border: LayoutSides) -> [U; 2] {
    [
        pad[3] + pad[1] + border.left + border.right,
        pad[0] + pad[2] + border.top + border.bottom,
    ]
}

/// Whether an edited item is a container in the flow of its line that a patch lays out again.
fn patchable(cs: &BoxStyle, info: &NodeInfo<'_>) -> bool {
    cs.position == Position::Static
        && cs.order == 0
        && cs.float == FloatSide::None
        && cs.writing == Writing::default()
        && cs.block.is_none()
        && cs.aspect_ratio.is_none()
        && cs.max_size[1] == LengthValue::Auto
        && !cs.margin.contains(&LengthValue::Auto)
        && holds_boxes(cs, info)
}

fn holds_boxes(cs: &BoxStyle, info: &NodeInfo<'_>) -> bool {
    !info.children.is_empty()
        && !info.has_leaf
        && !info.has_text
        && matches!(cs.display, Display::Block | Display::Flex | Display::Grid)
}

/// An item laid out again, whose layout it holds until it is dropped.
struct Patched<'a> {
    arena: &'a FragmentArena,
    id: FragmentId,
    /// Its run, 0 when its layout was found in the cache.
    run: u64,
    size: [U; 2],
    overflow: LayoutRect,
    baselines: Baselines,
}

impl Drop for Patched<'_> {
    fn drop(&mut self) {
        self.arena.release(self.id);
    }
}

/// A patch of the layout that `cold.prev` holds of a container whose own width, `width`,
/// did not change.
struct FlexPatch<'a, 'c> {
    ctx: &'a StepContext<'c>,
    s: &'a BoxStyle,
    space: &'a ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    info: &'a NodeInfo<'c>,
    depth: u8,
    m: ContainerMetrics,
    width: U,
    old_h: U,
    old_bl: Baselines,
    /// The run that made it, when runs are recorded.
    serial: Option<u64>,
}

impl<'a> FlexPatch<'a, '_> {
    /// Lays out the item `ch`, whose layout was `old`. `None` as well when its width is not
    /// `width` or its height is not proved.
    #[allow(clippy::too_many_arguments)]
    fn lay_out(
        &self,
        (ch, info): (NodeKey, &NodeInfo<'_>),
        space: &ConstraintSpace,
        old: FragmentId,
        width: U,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<Patched<'a>> {
        let arena = self.ctx.arena;
        let cs = info.style;
        let found = cold.lookup_cached(self.ctx, (ch, info), space);
        let (id, run) = if let Some(id) = found {
            (id, 0)
        } else {
            let id = solve_child_container(
                (ch, info),
                cs.display,
                space,
                self.ctx,
                cold,
                Some(old),
                budget,
                self.depth,
                false,
            )?;
            (id, self.serial.map_or(0, |_| cold.last_serial()))
        };
        let (size, overflow, baselines, proof, settled) = prebuilt_info(arena, id, cs);
        let item = Patched {
            arena,
            id,
            run,
            size,
            overflow,
            baselines,
        };
        (settled && proof != HeightProof::Unproved && size[0] == width).then_some(item)
    }

    /// Lists an item laid out again at `offset`, and records its question.
    fn place(
        &self,
        list: &mut ChildList,
        i: usize,
        item: Patched<'_>,
        offset: LayoutPoint,
        cold: &mut ColdContext<'_>,
    ) {
        let arena = self.ctx.arena;
        if let Some(serial) = self.serial {
            let ch = self.info.children[i];
            let cs = self.ctx.tree.style(ch);
            let parent = (self.m.node, Solver::Flex, serial);
            let obs = ColdObs::layout(parent, (ch, cs.display.child_solver(), item.run), item.id);
            // A line can have given the item its width and its height.
            let ineligible = self.m.a == 0
                && (cs.flex_basis != LengthValue::Auto
                    || cs.size[0] == LengthValue::Auto
                    || arena.with_space(item.id, |_, space| space.fixed[1].is_some()));
            cold.record_obs(ColdObs { ineligible, ..obs });
        }
        let placed = PlacedChild {
            fragment: item.id,
            offset,
        };
        list.replace(arena, i, placed);
    }

    fn fits(&self, item: &Patched<'_>, offset: LayoutPoint, height: U) -> bool {
        let size = LayoutSize {
            width: self.width,
            height,
        };
        rect_fits_in_box(item.overflow, offset, size)
    }

    fn finish(
        self,
        list: ChildList,
        height: U,
        baselines: Baselines,
        overflow: Option<LayoutRect>,
        touched: u32,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<FragmentId> {
        budget.charge(touched.saturating_mul(4).saturating_add(4));
        let size = LayoutSize {
            width: self.width,
            height,
        };
        let frag = Fragment {
            node: self.m.node,
            size,
            overflow: overflow.unwrap_or(border_box(size)),
            proof: HeightProof::Measured,
            padding: physical_sides(self.m.c_pad),
            border: self.m.c_border,
            baselines,
            children: list,
            ..Default::default()
        };
        let arena = self.ctx.arena;
        let id = arena.insert_box(self.key, self.space, self.info, frag);
        if let Some(serial) = self.serial {
            cold.set_last_serial(serial);
        }
        Some(id)
    }

    /// The overflow of a column of the height `inner`, if the items of `list` have their own
    /// heights and stand on the lines those heights break into.
    fn lines_overflow(&self, list: &ChildList, inner: U) -> Option<LayoutRect> {
        let (arena, tree) = (self.ctx.arena, self.ctx.tree);
        let gap = used_gap(self.s.gap[1], self.m.item_basis[1], tree.calc_table()).ok()?;
        let wraps = self.s.flex_wrap == FlexWrap::Wrap;
        let (inner, gap) = (i64::from(inner.raw()), i64::from(gap.raw()));
        let mut bounds = ScrollContent::default();
        let (mut used, mut shrinks, mut above) = (-gap, false, None);
        for (placed, &ch) in list.iter().zip(self.info.children) {
            let cs = tree.style(ch);
            if cs.flex_grow > 0. || cs.margin.contains(&LengthValue::Auto) {
                return None;
            }
            let margin =
                resolve_lengths(cs.margin, [self.m.item_basis[0]; 4], tree.calc_table()).ok()?;
            let (size, overflow) =
                arena.with(placed.fragment, |f| (f.size, f.overflow_for_parent(cs)));
            bounds.include(overflow, placed.offset);
            let outer = [
                margin[0].unwrap_or(ZERO),
                size.height,
                margin[2].unwrap_or(ZERO),
            ];
            let outer = outer.iter().map(|v| i64::from(v.raw())).sum::<i64>();
            let fits = used + gap + outer <= inner;
            if wraps && above.is_some_and(|y| (placed.offset.y > y) != fits) {
                return None;
            }
            if wraps && !fits {
                (used, shrinks) = (-gap, false);
            }
            used += gap + outer;
            shrinks |= cs.flex_shrink > 0.;
            if shrinks && used >= inner {
                return None;
            }
            above = Some(placed.offset.y);
        }
        let size = LayoutSize {
            width: self.width,
            height: self.old_h,
        };
        Some(bounds.border_overflow(size))
    }

    fn column(
        self,
        mut list: ChildList,
        dirty: &[usize],
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<FragmentId> {
        let (ctx, m, kids) = (self.ctx, &self.m, self.info.children);
        let (old_h, height) = (self.old_h, m.c_inner[1]);
        let tree = ctx.tree;
        let calc = tree.calc_table();
        let wraps = self.s.flex_wrap == FlexWrap::Wrap;
        if let Some(inner) = height {
            if !matches!(
                self.s.justify_content,
                JustifyContent::Normal | JustifyContent::FlexStart
            ) {
                return None;
            }
            self.lines_overflow(&list, inner)?;
        }
        let last = dirty[dirty.len() - 1];
        // What the items above on the same line grew by.
        let mut cum_dy = ZERO;
        let mut baselines = self.old_bl;
        let mut above = None;
        let mut i = dirty[0];
        while i <= last || wraps && cum_dy != ZERO && i < kids.len() {
            let old = *list.get(i)?;
            if wraps && above.is_some_and(|y| old.offset.y <= y) {
                cum_dy = ZERO;
            }
            above = Some(old.offset.y);
            let mut offset = old.offset;
            offset.y = offset.y + cum_dy;
            if !dirty.contains(&i) {
                if cum_dy != ZERO {
                    list.replace(ctx.arena, i, PlacedChild { offset, ..old });
                }
                i += 1;
                continue;
            }
            let ch = kids[i];
            let cinfo = tree.node_info(ch);
            let cs = cinfo.style;
            if !patchable(cs, &cinfo)
                || cs.has_stretch_size()
                || cs.uses_intrinsic_keyword(0)
                || cs.size[0] == LengthValue::Auto
                    && (wraps
                        || !matches!(
                            cs.alignment_in(self.s),
                            AlignItems::Stretch | AlignItems::Normal
                        ))
                || cs.flex_basis != LengthValue::Auto
                || !(cs.min_size[1] == LengthValue::Auto || cs.min_size[1].is_zero_px())
            {
                return None;
            }
            let (old_space, old_size) = ctx.arena.with(old.fragment, |f| (f.key.0, f.size));
            let old_space = ctx.arena.space(old_space);
            let mut child_space = ConstraintSpace {
                writing: Writing::default(),
                env: self.space.env,
                new_formatting_context: true,
                percent_basis: m.item_basis,
                ..Default::default()
            };
            child_space.fixed[0] = old_space.fixed[0];
            child_space.available[0] = old_space.available[0];
            child_space.ignore_own_size[0] = old_space.ignore_own_size[0];
            if cs.size[1] != LengthValue::Auto {
                let pad = resolve_nonneg_edges(&cs.padding, m.item_basis[0], calc).ok()?;
                let [_, edge1] = padding_box_edges(pad, cs.border);
                let fixed_h = resolve_border_axis(cs.size[1], None, cs.box_sizing, edge1, calc)??;
                child_space.fixed[1] = Some((fixed_h, Definite(true)));
                child_space.available[1] = Available::Definite(fixed_h);
            } else if m.c_definite[1] && reads_incoming_percent(ctx, cold, ch, 1, true) {
                return None;
            }
            let item = self.lay_out(
                (ch, &cinfo),
                &child_space,
                old.fragment,
                old_size.width,
                cold,
                budget,
            )?;
            cum_dy = cum_dy + item.size[1] - old_size.height;
            let new_h = old_h + cum_dy;
            if height.is_none() && (new_h < m.c_edges[1] || !self.fits(&item, offset, new_h)) {
                return None;
            }
            if i == 0 {
                baselines.first = Some(offset.y + item.baselines.first.unwrap_or(item.size[1]));
            }
            if i + 1 == kids.len() {
                baselines.last = Some(offset.y + item.baselines.last.unwrap_or(item.size[1]));
            }
            self.place(&mut list, i, item, offset, cold);
            i += 1;
        }
        list.shift_y_from(ctx.arena, i, cum_dy);
        if last + 1 < kids.len() {
            baselines.last = baselines.last.map(|v| v + cum_dy);
        }
        let (new_h, overflow) = if let Some(inner) = height {
            (old_h, Some(self.lines_overflow(&list, inner)?))
        } else if cum_dy < ZERO && !ctx.arena.holds_overflow(tree, &list, old_h + cum_dy) {
            return None;
        } else {
            (old_h + cum_dy, None)
        };
        self.finish(
            list,
            new_h,
            baselines,
            overflow,
            dirty.len() as u32,
            cold,
            budget,
        )
    }

    fn wrapped_row(
        self,
        mut list: ChildList,
        di: usize,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<FragmentId> {
        let (ctx, m, kids) = (self.ctx, &self.m, self.info.children);
        let (s, old_h, old_bl) = (self.s, self.old_h, self.old_bl);
        let tree = ctx.tree;
        let calc = tree.calc_table();
        let ch = kids[di];
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if !patchable(cs, &cinfo)
            || cs.size[1] != LengthValue::Auto
            || cs.min_size[1] != LengthValue::Auto
            || !matches!(
                cs.align_self,
                AlignSelf::Auto | AlignSelf::Normal | AlignSelf::Stretch | AlignSelf::FlexStart
            )
        {
            return None;
        }
        let old_p = *list.get(di)?;
        let (old_space_id, old_sz) = ctx.arena.with(old_p.fragment, |f| (f.key.0, f.size));
        let old_w = old_sz.width;
        let pad = resolve_nonneg_edges(&cs.padding, m.item_basis[0], calc).ok()?;
        let [edges_x, _] = padding_box_edges(pad, cs.border);
        // Its width stays if it did not shrink and its content does not set its minimum.
        if cs.flex_basis == LengthValue::Auto && cs.size[0] != LengthValue::Auto {
            let spec_w =
                resolve_border_axis(cs.size[0], m.item_basis[0], cs.box_sizing, edges_x, calc)??;
            if old_w < spec_w {
                return None;
            }
        } else if cs.flex_basis != LengthValue::Auto {
            let fb_w =
                resolve_border_axis(cs.flex_basis, m.item_basis[0], cs.box_sizing, edges_x, calc)??;
            let least_from_content = cs.automatic_content_minimum(0);
            // Its earlier content can have made it wider than its basis.
            if old_w < fb_w || least_from_content && old_w > fb_w {
                return None;
            }
            if least_from_content {
                if height_sets_width(&self.m, ctx, cold, ch) {
                    return None;
                }
                let min_w = crate::intrinsic::simple_content_width(
                    ch,
                    self.space.env,
                    false,
                    ctx,
                    cold,
                    budget,
                    4,
                )?;
                if min_w > fb_w {
                    return None;
                }
            }
        } else {
            return None;
        }

        // The top of the line of an item, which such an alignment shows.
        let top = |j: usize| {
            let jst = tree.style(kids[j]);
            if jst.needs_general_sizing()
                || jst.position != Position::Static
                || jst.margin.contains(&LengthValue::Auto)
                || !matches!(
                    jst.align_self,
                    AlignSelf::Auto | AlignSelf::Normal | AlignSelf::Stretch | AlignSelf::FlexStart
                )
            {
                return None;
            }
            let margin = resolve_length(jst.margin[0], m.item_basis[0], calc).ok()?;
            Some(list.get(j)?.offset.y - margin.unwrap_or(ZERO))
        };
        let line_top = top(di)?;
        // Lines without a height share their top, and the next one starts further left.
        let follows = |j: usize| {
            let before = list.get(j - 1)?;
            let width = ctx.arena.with(before.fragment, |f| f.size.width);
            Some(before.offset.x + width <= list.get(j)?.offset.x)
        };
        let (mut line_start, mut line_end) = (di, di + 1);
        while line_start > 0 && top(line_start - 1)? == line_top {
            line_start -= 1;
            if di - line_start >= 32 || !follows(line_start + 1)? {
                return None;
            }
        }
        while line_end < kids.len() && top(line_end)? == line_top {
            line_end += 1;
            if line_end - line_start > 32 || !follows(line_end - 1)? {
                return None;
            }
        }

        let mut old_line_cross = ZERO;
        for j in line_start..line_end {
            let margin = tree.style(kids[j]).margin;
            let jm = resolve_lengths(margin, [m.item_basis[0]; 4], calc).ok()?;
            let height = ctx.arena.with(list.get(j)?.fragment, |f| f.size.height);
            old_line_cross =
                old_line_cross.max(jm[0].unwrap_or(ZERO) + height + jm[2].unwrap_or(ZERO));
        }

        let cm = resolve_lengths(cs.margin, [m.item_basis[0]; 4], calc).ok()?;
        let ch_mt = cm[0].unwrap_or(ZERO);
        let ch_mb = cm[2].unwrap_or(ZERO);
        let old_sp = ctx.arena.space(old_space_id);
        let mut unstretched = ConstraintSpace {
            writing: Writing::default(),
            env: self.space.env,
            new_formatting_context: true,
            percent_basis: m.item_basis,
            ..Default::default()
        };
        unstretched.fixed[0] = Some((old_w, old_sp.fixed[0].map_or(Definite(true), |(_, d)| d)));
        unstretched.available[0] = Available::Definite(old_w);

        let edited = (ch, &cinfo);
        let mut item = self.lay_out(edited, &unstretched, old_p.fragment, old_w, cold, budget)?;
        let new_outer_h = ch_mt + item.size[1] + ch_mb;
        // Measure siblings' natural heights only when the edited item shrank below `old_line_cross`
        // so we handle both grow and shrink toggles in O(line_len).
        let mut natural: [Option<Patched<'_>>; 32] = [const { None }; 32];
        let mut new_line_cross = new_outer_h;
        if new_outer_h < old_line_cross {
            for j in line_start..line_end {
                if j == di {
                    continue;
                }
                let jk = kids[j];
                let jinfo = tree.node_info(jk);
                let jst = jinfo.style;
                let jp = *list.get(j)?;
                let (jsp_id, jold_sz) = ctx.arena.with(jp.fragment, |f| (f.key.0, f.size));
                let jm = resolve_lengths(jst.margin, [m.item_basis[0]; 4], calc).ok()?;
                let jmt = jm[0].unwrap_or(ZERO);
                let jmb = jm[2].unwrap_or(ZERO);
                let jsp = ctx.arena.space(jsp_id);
                if jsp.fixed[1].is_none() {
                    new_line_cross = new_line_cross.max(jmt + jold_sz.height + jmb);
                    continue;
                }
                if !holds_boxes(jst, &jinfo) {
                    return None;
                }
                let mut j_un = jsp;
                j_un.fixed[1] = None;
                j_un.available[1] = Available::MaxContent;
                let sibling = self.lay_out(
                    (jk, &jinfo),
                    &j_un,
                    jp.fragment,
                    jold_sz.width,
                    cold,
                    budget,
                )?;
                new_line_cross = new_line_cross.max(jmt + sibling.size[1] + jmb);
                natural[j - line_start] = Some(sibling);
            }
        }
        let dy = new_line_cross - old_line_cross;
        let new_h = old_h + dy;
        let di_target_h = (new_line_cross - ch_mt - ch_mb).max(ZERO);
        let di_stretch = matches!(cs.alignment_in(s), AlignItems::Stretch | AlignItems::Normal);
        // Stretched, an item gives the percentages in it a height even where it keeps its own.
        if di_stretch && (di_target_h != item.size[1] || info_may_read_basis(&cinfo, 1)) {
            drop(item);
            let mut stretched = unstretched;
            stretched.fixed[1] = Some((di_target_h, Definite(true)));
            stretched.available[1] = Available::Definite(di_target_h);
            item = self.lay_out(edited, &stretched, old_p.fragment, old_w, cold, budget)?;
        }
        if !self.fits(&item, old_p.offset, new_h) {
            return None;
        }
        let di_last = item.baselines.last.unwrap_or(item.size[1]);
        self.place(&mut list, di, item, old_p.offset, cold);

        // Re-stretch siblings on the same line if line cross height changed.
        let mut touched = 1u32;
        if dy != ZERO {
            for j in line_start..line_end {
                if j == di {
                    continue;
                }
                let sibling = natural[j - line_start].take();
                let jk = kids[j];
                let jinfo = tree.node_info(jk);
                let jst = jinfo.style;
                let j_align = jst.alignment_in(s);
                let j_stretch = matches!(j_align, AlignItems::Stretch | AlignItems::Normal)
                    && jst.size[1] == LengthValue::Auto;
                if !j_stretch {
                    continue;
                }
                if !holds_boxes(jst, &jinfo)
                    || jst.min_size[1] != LengthValue::Auto
                    || jst.max_size[1] != LengthValue::Auto
                {
                    return None;
                }
                let jp = *list.get(j)?;
                let (jsp_id, jold_sz) = ctx.arena.with(jp.fragment, |f| (f.key.0, f.size));
                let jm = resolve_lengths(jst.margin, [m.item_basis[0]; 4], calc).ok()?;
                let j_target_h =
                    (new_line_cross - jm[0].unwrap_or(ZERO) - jm[2].unwrap_or(ZERO)).max(ZERO);
                if j_target_h == jold_sz.height {
                    continue;
                }
                let stands = |item: &Patched<'_>| {
                    item.size[1] == j_target_h && !info_may_read_basis(&jinfo, 1)
                };
                let sibling = match sibling.filter(stands) {
                    Some(item) => item,
                    None => {
                        let mut jspace = ctx.arena.space(jsp_id);
                        jspace.fixed[1] = Some((j_target_h, Definite(true)));
                        jspace.available[1] = Available::Definite(j_target_h);
                        let width = jold_sz.width;
                        self.lay_out((jk, &jinfo), &jspace, jp.fragment, width, cold, budget)?
                    }
                };
                if !self.fits(&sibling, jp.offset, new_h) {
                    return None;
                }
                self.place(&mut list, j, sibling, jp.offset, cold);
                touched += 1;
            }
            list.shift_y_from(ctx.arena, line_end, dy);
        }
        if dy < ZERO && !ctx.arena.holds_overflow(tree, &list, new_h) {
            return None;
        }

        let first_bl = if line_start == 0 {
            let p0 = list.get(0)?;
            Some(
                p0.offset.y
                    + ctx
                        .arena
                        .with(p0.fragment, |f| f.baselines.first.unwrap_or(f.size.height)),
            )
        } else {
            old_bl.first
        };
        let last_bl = if line_end == kids.len() {
            if di + 1 == line_end {
                Some(old_p.offset.y + di_last)
            } else {
                let pl = list.get(line_end - 1)?;
                Some(
                    pl.offset.y
                        + ctx
                            .arena
                            .with(pl.fragment, |f| f.baselines.last.unwrap_or(f.size.height)),
                )
            }
        } else {
            old_bl.last.map(|v| v + dy)
        };
        let baselines = Baselines {
            first: first_bl,
            last: last_bl,
        };
        self.finish(list, new_h, baselines, None, touched, cold, budget)
    }
}

/// Solves a nested container, or has the general solver answer it where the cold path
/// declines, so the boxes above it stay on the cold path (LLP 1186.007 E7). A box whose
/// width is not given yet is asked a question the general solver would not ask, so a
/// decline there goes up to the first box whose width is.
#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn solve_child_container(
    (child, info): (NodeKey, &NodeInfo<'_>),
    display: Display,
    child_space: &ConstraintSpace,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    child_prev: Option<FragmentId>,
    budget: &mut Budget,
    depth: u8,
    validated: bool,
) -> Option<FragmentId> {
    let held = cold.hold_general(child_space.fixed[0].is_none());
    let general = cold.answers_generally() && !cold.general_held;
    if depth > 0 || !general {
        let solved = 'cold: {
            if display == Display::Flex {
                if cold.is_declined(child) {
                    break 'cold None;
                }
                let saved = core::mem::replace(&mut cold.prev, child_prev);
                let obs_mark = cold.obs_mark();
                let res = solve_simple_flex(
                    (child, info),
                    child_space,
                    None,
                    ctx,
                    cold,
                    budget,
                    depth - 1,
                    validated,
                );
                cold.prev = saved;
                if res.is_none() {
                    cold.truncate_obs(obs_mark);
                }
                let transient = cold.take_transient_decline();
                if res.is_none()
                    && !transient
                    && depth > 1
                    && child_space.available[0] != Available::MinContent
                    && child_space.available[1] != Available::MinContent
                {
                    cold.mark_declined(child);
                }
                if transient {
                    cold.mark_transient_decline();
                }
                res
            } else {
                let solver = match display {
                    Display::Block => Solver::Block,
                    Display::Grid | Display::GridLanes => Solver::Grid,
                    _ => break 'cold None,
                };
                let child_ctx = ctx.cold_child(child);
                let qk = QuestionKind::Layout(*child_space);
                match cold.try_answer(solver, &qk, &child_ctx, child_prev, budget) {
                    Some(Ok(FrameAnswer::Layout(id))) => Some(id),
                    _ => None,
                }
            }
        };
        cold.general_held = held;
        if solved.is_some() || !general {
            return solved;
        }
    }
    answer_container_generally((child, info), child_space, ctx, cold, budget, depth)
}

#[inline(never)]
fn answer_container_generally(
    (child, info): (NodeKey, &NodeInfo<'_>),
    space: &ConstraintSpace,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<FragmentId> {
    let s = info.style;
    // A grid repeats rows up to a percentage limit, which counts as none in its base size.
    if space.fixed[1].is_none() && s.grid_container.auto_repeat[1].is_some() {
        let calc = ctx.tree.calc_table();
        if s.min_size[1].reads_basis(calc) || s.max_size[1].reads_basis(calc) {
            return None;
        }
    }
    let kind = QuestionKind::Layout(*space);
    match cold.answer_generally(child, s.display.child_solver(), kind, depth, budget)? {
        FrameAnswer::Layout(id) => Some(id),
        FrameAnswer::Intrinsic(_) => None,
    }
}
