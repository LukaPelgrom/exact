//! Read-only intrinsic helpers, item sizing helpers, and frame-pool reset for
//! the simple cold grid fast path.
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::GridFrame;
use exact_layout::*;

pub(super) const MAX_MIN_PROBE_DEPTH: u8 = 5;

pub(super) enum ColPlace {
    Auto(usize),
    Definite(usize, usize),
}

#[derive(Clone, Copy, Default)]
pub(super) enum ItemNat {
    #[default]
    Unmeasured,
    Childless {
        padding: LayoutSides,
        baseline: Option<LayoutUnit>,
        fixed_x: Option<(LayoutUnit, Definite)>,
        fitted: bool,
    },
    Container {
        overflow: LayoutRect,
        baselines: Baselines,
        probe_fixed_x: Option<(LayoutUnit, Definite)>,
    },
}

#[derive(Clone, Copy, Default)]
pub(super) struct PlacedGridItem {
    pub(super) node: NodeKey,
    pub(super) row: u16,
    pub(super) col_start: u8,
    pub(super) col_end: u8,
    pub(super) align: [AlignSelf; 2],
    pub(super) safe: [bool; 2],
    pub(super) has_kids: bool,
    pub(super) is_leaf: bool,
    pub(super) obs_reused_prev: bool,
    pub(super) nat_proof: HeightProof,
    pub(super) nat_size: [LayoutUnit; 2],
    pub(super) nat: ItemNat,
    pub(super) obs_serial: u64,
}

/// Releases any speculatively built child container fragments if the fast path bails out.
pub(super) struct PrebuiltGuard<'a> {
    pub(super) arena: &'a FragmentArena,
    pub(super) ids: &'a mut [Option<FragmentId>],
}

impl<'a> PrebuiltGuard<'a> {
    #[inline]
    pub(super) fn set(&mut self, idx: usize, id: FragmentId) {
        if let Some(old) = self.ids[idx].replace(id) {
            self.arena.release(old);
        }
    }
    #[inline]
    pub(super) fn take(&mut self, idx: usize) -> Option<FragmentId> {
        self.ids[idx].take()
    }
}

impl Drop for PrebuiltGuard<'_> {
    fn drop(&mut self) {
        for slot in self.ids.iter_mut() {
            if let Some(id) = slot.take() {
                self.arena.release(id);
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct ChildFragments {
    pub(crate) arena: Option<FragmentArena>,
    pub(crate) retained: Vec<FragmentId>,
    pub(crate) root: Option<FragmentId>,
}

pub(crate) fn retire_fragments(arena: &FragmentArena, ids: Vec<FragmentId>) {
    if !ids.is_empty() {
        let held = arena.clone();
        arena.retire_values(ids.into_iter().map(move |id| held.release(id)));
    }
}

impl Drop for ChildFragments {
    fn drop(&mut self) {
        if let Some(arena) = &self.arena {
            // A frame that ends before its release phase: the arena takes its
            // references, one a step.
            retire_fragments(arena, core::mem::take(&mut self.retained));
            if let Some(id) = self.root.take() {
                arena.release(id);
            }
        }
    }
}

pub(crate) fn prepare_grid_frame_for_pool(f: &mut GridFrame) -> bool {
    if !f.refs.retained.is_empty()
        || f.refs.root.is_some()
        || f.laid_out_held_from < f.laid_out.len()
        || f.row_measured.iter().any(Option::is_some)
    {
        return false;
    }
    let keep = if f.laid_out.len() <= 16 { 16 } else { 64 };
    fn emptied<T>(v: &mut Vec<T>, keep: usize) -> Vec<T> {
        v.clear();
        v.shrink_to(keep);
        core::mem::take(v)
    }
    let mut fresh = GridFrame::with_children(&f.kind, f.children_of);
    fresh.inline_contributions = emptied(&mut f.inline_contributions, keep);
    fresh.laid_out = emptied(&mut f.laid_out, keep);
    fresh.row_measured = emptied(&mut f.row_measured, keep);
    fresh.out_of_flow = emptied(&mut f.out_of_flow, 16);
    fresh.positioned = core::mem::take(&mut f.positioned);
    fresh.positioned.clear();
    fresh.positioned.shrink_to(16);
    fresh.refs.retained = emptied(&mut f.refs.retained, keep);
    // Without its arena the old frame drops its maps here instead of retiring them.
    f.refs.arena = None;
    *f = fresh;
    true
}

#[inline]
pub(super) fn step_sparse_place(
    place: ColPlace,
    ncols: usize,
    cur_row: &mut usize,
    cur_col: &mut usize,
) -> (usize, usize, usize) {
    let (c0, c1) = match place {
        ColPlace::Auto(span) => {
            if *cur_col + span > ncols {
                *cur_row += 1;
                *cur_col = 0;
            }
            (*cur_col, *cur_col + span)
        }
        ColPlace::Definite(s0, s1) => {
            if s0 < *cur_col {
                *cur_row += 1;
            }
            (s0, s1)
        }
    };
    let r = *cur_row;
    *cur_col = c1;
    if *cur_col == ncols {
        *cur_row += 1;
        *cur_col = 0;
    }
    (r, c0, c1)
}

pub(super) fn init_simple_cols(
    columns: &[GridTrackSize],
    basis_x: Option<LayoutUnit>,
    calc: &CalcTable,
    out: &mut [crate::tracks::Track],
) -> Option<(bool, bool)> {
    use crate::tracks::{Breadth, Track};
    let ncols = columns.len();
    let allow_flex = basis_x.is_some();
    let (mut any_auto_min, mut any_auto) = (false, false);
    for (c, spec) in columns.iter().enumerate() {
        let tr = match spec {
            GridTrackSize::Auto => {
                any_auto = true;
                Track::simple(Breadth::Auto, Breadth::Auto)
            }
            GridTrackSize::MinMax(pair)
                if matches!(
                    pair.as_ref(),
                    (GridTrackSize::MinContent, GridTrackSize::Auto)
                ) =>
            {
                any_auto = true;
                Track::simple(Breadth::MinContent, Breadth::Auto)
            }
            _ => {
                let (tr, cyclic) =
                    Track::new(c as i64, (ncols, Some(spec)), &[], basis_x, calc).ok()?;
                let ok = !cyclic
                    && ((matches!(tr.min, Breadth::Fixed(_))
                        && (matches!(tr.max, Breadth::Fixed(_))
                            || (allow_flex && matches!(tr.max, Breadth::Flex(_)))
                            || (!allow_flex && tr.max == Breadth::Auto)))
                        || (tr.min == Breadth::Auto
                            && (tr.max == Breadth::Auto
                                || (allow_flex && matches!(tr.max, Breadth::Flex(_)))))
                        || (tr.min == Breadth::MinContent && tr.max == Breadth::Auto));
                if !ok {
                    return None;
                }
                any_auto_min |= tr.min == Breadth::Auto && matches!(tr.max, Breadth::Flex(_));
                any_auto |= tr.max == Breadth::Auto;
                tr
            }
        };
        out[c] = tr;
    }
    Some((any_auto_min, any_auto))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn accumulate_simple_col(
    tree: &dyn LayoutTree,
    ch: NodeKey,
    cs: &BoxStyle,
    env: EnvRevision,
    calc: &CalcTable,
    leaf_memos: &mut Pages<LeafMemo>,
    cols: &mut [crate::tracks::Track],
    col_start: usize,
    col_end: usize,
) -> Option<()> {
    use crate::tracks::Breadth;
    let touches_auto = (col_start..col_end).any(|c| cols[c].max == Breadth::Auto);
    let single_auto_min_flex = col_end - col_start == 1
        && cols[col_start].min == Breadth::Auto
        && matches!(cols[col_start].max, Breadth::Flex(_));
    if !touches_auto && !single_auto_min_flex {
        return Some(());
    }
    if col_end - col_start != 1 {
        return None;
    }
    let c = col_start;
    let m = auto_col_h_margin(cs, calc)?;
    let bounds = intrinsic_inline_bounds(cs, calc)?;
    let edges_x = bounds.0;
    let content_min = matches!(cs.overflow[0], Overflow::Visible | Overflow::Clip);
    let explicit_min = specified_minimum(cs, calc, bounds)?;
    let (min_contrib, max_contrib) = if !touches_auto {
        let min_b = if let Some(em) = explicit_min {
            em
        } else if !content_min {
            edges_x
        } else {
            exact_intrinsic_inline(tree, ch, env, leaf_memos, MAX_MIN_PROBE_DEPTH)?.0
        };
        (min_b + m, LayoutUnit::ZERO)
    } else {
        let (min_c, max_c) =
            exact_intrinsic_inline(tree, ch, env, leaf_memos, MAX_MIN_PROBE_DEPTH)?;
        let min_b = match cols[c].min {
            Breadth::Fixed(_) => LayoutUnit::ZERO,
            Breadth::MinContent => min_c,
            _ => explicit_min.unwrap_or(if content_min { min_c } else { edges_x }),
        };
        let min_contrib = if matches!(cols[c].min, Breadth::Fixed(_)) {
            LayoutUnit::ZERO
        } else {
            min_b + m
        };
        (min_contrib, max_c + m)
    };
    if min_contrib > cols[c].base {
        cols[c].base = min_contrib;
    }
    if touches_auto {
        let lim = cols[c].limit.unwrap_or(cols[c].base).max(cols[c].base);
        if max_contrib > lim {
            cols[c].limit = Some(max_contrib);
        }
    }
    Some(())
}

#[inline]
pub(super) fn signed_h_margin(cs: &BoxStyle, calc: &CalcTable) -> Option<LayoutUnit> {
    if all_zero_edges(&cs.margin) {
        Some(LayoutUnit::ZERO)
    } else {
        let mv = resolve_signed_edges(&cs.margin, None, calc).ok()?;
        Some(mv[3] + mv[1])
    }
}

#[inline]
pub(super) fn auto_col_h_margin(cs: &BoxStyle, calc: &CalcTable) -> Option<LayoutUnit> {
    if cs.aspect_ratio.is_some()
        || cs.size[0].reads_basis(calc)
        || cs.min_size[0].reads_basis(calc)
        || cs.max_size[0].reads_basis(calc)
        || cs.padding.iter().any(|p| p.reads_basis(calc))
        || cs
            .margin
            .iter()
            .any(|m| *m == LengthValue::Auto || m.reads_basis(calc))
    {
        return None;
    }
    signed_h_margin(cs, calc)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn check_auto_min_col(
    tree: &dyn LayoutTree,
    ch: NodeKey,
    c0: usize,
    c1: usize,
    cols: &[crate::tracks::Track],
    col_gap: LayoutUnit,
    env: EnvRevision,
    memos: &mut Pages<LeafMemo>,
    slack: i64,
) -> Option<()> {
    use crate::tracks::Breadth;
    let (mut k_auto, mut min_auto_w, mut non_auto_sum) = (0i64, i64::MAX, 0i64);
    for col in &cols[c0..c1] {
        let w = i64::from(col.base.raw());
        if col.min == Breadth::Auto && matches!(col.max, Breadth::Flex(_)) {
            k_auto += 1;
            min_auto_w = min_auto_w.min(w);
        } else if let Breadth::Fixed(minimum) = col.min {
            // Items size the automatic tracks before the free space grows this one.
            non_auto_sum += i64::from(minimum.raw());
        } else {
            non_auto_sum += w;
        }
    }
    if k_auto > 0 {
        let cinfo = tree.node_info(ch);
        let span_gaps = i64::from(col_gap.raw()) * (c1 - c0 - 1) as i64;
        let allowed = min_auto_w * k_auto + non_auto_sum + span_gaps - slack;
        if item_min_inline_upper(tree, ch, &cinfo, env, memos)? > allowed {
            return None;
        }
    }
    Some(())
}

#[inline]
pub(super) fn col_span_area_x(
    cols: &[crate::tracks::Track],
    start_x: LayoutUnit,
    c0: usize,
    c1: usize,
) -> (i64, LayoutUnit) {
    let cx = cols[c0].start;
    let last = &cols[c1 - 1];
    let cw = crate::tracks::unit(last.start - cx + i64::from(last.base.raw()));
    (cx + i64::from(start_x.raw()), cw)
}

/// An item's offset, and its place in the flow before relative positioning moves it.
#[inline(always)]
pub(super) fn positioned_item_offset(
    item: &ItemGeometry,
    cs: &BoxStyle,
    size: LayoutSize,
    calc: &CalcTable,
) -> Option<(LayoutPoint, [i64; 2])> {
    let ox = axis_offset(
        item.align[0],
        item.safe[0],
        item.margin[0],
        item.origin[0],
        item.size[0],
        size.width,
    );
    let oy = axis_offset(
        item.align[1],
        item.safe[1],
        item.margin[1],
        item.origin[1],
        item.size[1],
        size.height,
    );
    let mut offset = LayoutPoint {
        x: crate::tracks::unit(ox),
        y: crate::tracks::unit(oy),
    };
    if cs.position == Position::Relative && cs.inset != [LengthValue::Auto; 4] {
        let delta =
            relative_offset(cs.inset, item.size.map(Some), Writing::default(), calc).ok()?;
        offset.x = offset.x + delta.x;
        offset.y = offset.y + delta.y;
    }
    Some((offset, [ox, oy]))
}

/// `fitted`: the item's width is fitted to its content. `kept`: the run's observation from an
/// earlier turn stands if it covers this one.
#[allow(clippy::too_many_arguments)]
pub(super) fn record_grid_child_obs(
    arena: &FragmentArena,
    cold: &mut ColdContext<'_>,
    (parent, parent_run): (NodeKey, u64),
    (ch, display): (NodeKey, Display),
    cols: &[crate::tracks::Track],
    (c0, c1, row_auto): (usize, usize, bool),
    (cid, child_run): (FragmentId, u64),
    (fitted, kept): (bool, bool),
) {
    use crate::tracks::Breadth;
    let child = (ch, display.child_solver(), child_run);
    let obs = ColdObs::layout(arena, (parent, Solver::Grid, parent_run), child, cid);
    let space = arena.space(obs.space);
    let col_auto = cols[c0..c1]
        .iter()
        .any(|c| c.min == Breadth::Auto || c.max == Breadth::Auto);
    // An automatic track took its size from the item's content, which a layout that reads
    // the track's size does not show.
    let reads = |axis: usize| space.fixed[axis].is_some() || space.percent_basis[axis].is_some();
    let ineligible = fitted || (col_auto && reads(0)) || (row_auto && reads(1));
    let obs = ColdObs { ineligible, ..obs };
    if !kept || !cold.observed(&obs) {
        cold.record_obs(obs);
    }
}

pub(crate) type ChildlessSolved = (
    LayoutUnit,
    LayoutUnit,
    LayoutSides,
    Option<LayoutUnit>,
    HeightProof,
);

/// Publishes a leaf or an empty item, and returns its run.
#[inline(always)]
pub(crate) fn publish_childless(
    arena: &FragmentArena,
    cold: &mut ColdContext<'_>,
    (node, info): (NodeKey, &NodeInfo<'_>),
    space: &ConstraintSpace,
    solved: ChildlessSolved,
) -> (FragmentId, u64, ChildSummary) {
    let (child, padding) = childless_summary(info, solved);
    let id = arena.insert_childless(
        (node, info),
        space,
        child.size,
        padding,
        child.baselines,
        child.bfc_block_offset,
        child.proof,
    );
    (id, cold.alloc_serial(), child)
}

#[inline(always)]
fn childless_summary(
    info: &NodeInfo<'_>,
    (width, height, padding, baseline, proof): ChildlessSolved,
) -> (ChildSummary, LayoutSides) {
    let size = LayoutSize { width, height };
    let child = ChildSummary {
        size,
        overflow: border_box(size),
        baselines: Baselines {
            first: baseline,
            last: baseline,
        },
        bfc_block_offset: (!info.has_leaf && info.style.display == Display::Block)
            .then_some(LayoutUnit::ZERO),
        proof,
        ..Default::default()
    };
    (child, padding)
}

/// Publishes a leaf or an empty item unless `slot` of the previous grid has it. Returns
/// its run, 0 when reused, and whether it was.
#[inline(always)]
pub(super) fn insert_or_reuse_childless(
    arena: &FragmentArena,
    cold: &mut ColdContext<'_>,
    slot: Option<(FragmentId, usize)>,
    (node, info): (NodeKey, &NodeInfo<'_>),
    space: &ConstraintSpace,
    solved: ChildlessSolved,
) -> (FragmentId, u64, bool, ChildSummary) {
    if let Some(id) = cold.reuse_slot(arena, slot, (node, info), space) {
        return (id, 0, true, childless_summary(info, solved).0);
    }
    let (id, run, child) = publish_childless(arena, cold, (node, info), space, solved);
    (id, run, false, child)
}

#[inline]
pub(super) fn is_simple_space(sp: &ConstraintSpace) -> bool {
    sp.fragmentainer.is_none()
        && sp.block_measurement_target().is_none()
        && sp.exclusions.is_none()
        && sp.writing == Writing::default()
        && sp.available[0] != Available::MinContent
        && sp.available[1] != Available::MinContent
}

#[inline]
fn simple_stretch_fixed(
    cs: &BoxStyle,
    axis: usize,
    available_size: LayoutUnit,
    space: &ConstraintSpace,
    calc: &CalcTable,
) -> Option<LayoutUnit> {
    let border = if axis == 0 {
        cs.border.left + cs.border.right
    } else {
        cs.border.top + cs.border.bottom
    };
    let edges = if all_zero_edges(&cs.padding) {
        border
    } else {
        let [s0, s1] = if axis == 0 { [3, 1] } else { [0, 2] };
        let p = |s| {
            resolve_length(cs.padding[s], space.percent_basis[0], calc)
                .ok()
                .map(|v| v.unwrap_or_default().max(LayoutUnit::ZERO))
        };
        p(s0)? + p(s1)? + border
    };
    if (cs.min_size[axis] == LengthValue::Auto || cs.min_size[axis].is_zero_px())
        && cs.max_size[axis] == LengthValue::Auto
    {
        return Some(available_size.max(edges));
    }
    let [min, max] = space.border_limits(cs, axis, edges, calc).ok()?;
    Some(available_size.min(max).max(min))
}

/// Fast `ItemGeometry` constructor for horizontal, non-orthogonal cold grid items
/// whose alignment was already resolved during placement.
#[inline(always)]
pub(super) fn simple_item_geometry(
    parent: (&BoxGeometry, &BoxStyle),
    (cs, is_leaf): (&BoxStyle, bool),
    align: [AlignSelf; 2],
    safe: [bool; 2],
    area: [(i64, LayoutUnit); 2],
    measure: bool,
    measured_x: Option<Option<(LayoutUnit, Definite)>>,
    calc: &CalcTable,
) -> Option<ItemGeometry> {
    if cs.aspect_ratio.is_some() || cs.leaf_sizing.is_replaced() {
        return ItemGeometry::new(parent, (cs, is_leaf), area, measure, calc).ok();
    }
    let margin = if all_zero_edges(&cs.margin) {
        [[Some(LayoutUnit::ZERO); 2]; 2]
    } else {
        let v = resolve_lengths(cs.margin, [Some(area[0].1); 4], calc).ok()?;
        [[v[3], v[1]], [v[0], v[2]]]
    };
    let size = [area[0].1, area[1].1];
    let mut space = ConstraintSpace {
        available: [Available::MaxContent; 2],
        percent_basis: [Some(size[0]), (!measure).then_some(size[1])],
        new_formatting_context: true,
        writing: Writing::default(),
        env: parent.0.env,
        ..Default::default()
    };
    for axis in 0..if measure { 1 } else { 2 } {
        let avail = (size[axis]
            - margin[axis][0].unwrap_or_default()
            - margin[axis][1].unwrap_or_default())
        .max(LayoutUnit::ZERO);
        if let (0, Some(fixed)) = (axis, measured_x) {
            space.fixed[0] = fixed;
        } else if matches!(align[axis], AlignSelf::Stretch | AlignSelf::Normal)
            && !margin[axis].contains(&None)
            && cs.size[axis] == LengthValue::Auto
        {
            space.fixed[axis] = Some((
                simple_stretch_fixed(cs, axis, avail, &space, calc)?,
                Definite(true),
            ));
        }
        space.available[axis] = Available::Definite(avail);
    }
    let fit_inline = space.fixed[0].is_none() && cs.size[0] == LengthValue::Auto;
    Some(ItemGeometry {
        align,
        safe,
        margin,
        space,
        origin: [area[0].0, area[1].0],
        size,
        fit_inline,
    })
}

/// Whether an item laid out to measure its row, in the column it is placed in, already has
/// its final size.
#[inline]
pub(super) fn can_reuse_prebuilt(
    tree: &dyn LayoutTree,
    node: NodeKey,
    info: &NodeInfo<'_>,
    probe_fixed_x: Option<(LayoutUnit, Definite)>,
    final_sp: &ConstraintSpace,
    nat_h: LayoutUnit,
) -> bool {
    row_basis_independent(info.deps)
        && probe_fixed_x == final_sp.fixed[0]
        && (final_sp.fixed[1].is_none()
            || (final_sp.fixed[1].is_some_and(|(th, d)| d.0 && th == nat_h)
                && natural_grid_item(tree, node, info.style)))
}

pub(crate) fn try_answer_empty_grid(
    kind: &QuestionKind,
    ctx: &StepContext<'_>,
    budget: &mut Budget,
) -> Option<Result<FrameAnswer, LayoutRefusal>> {
    let (QuestionKind::Layout(sp) | QuestionKind::Measure(sp)) = kind else {
        return None;
    };
    let key = ctx.key?;
    if !is_simple_space(sp) {
        return None;
    }
    let info = ctx.tree.node_info(ctx.node);
    let s = info.style;
    if s.display != Display::Grid
        || s.writing != Writing::default()
        || s.aspect_ratio.is_some()
        || s.block.is_some()
        || s.is_scroll_container()
        || s.uses_intrinsic_keyword(0)
        || s.uses_intrinsic_keyword(1)
        || !s.grid.columns.is_empty()
        || !s.grid.rows.is_empty()
        || s.grid_container.auto_repeat != [None, None]
        || s.grid_container.projected_subgrid
        || !s.gap[0].is_zero_px()
        || !s.gap[1].is_zero_px()
        || !info.children.is_empty()
        || info.has_text
        || info.has_leaf
        || info.deps.nan_lengths != 0
        || !budget.charge(1)
    {
        return None;
    }
    let geom = BoxGeometry::new(s, kind, ctx.tree.calc_table()).ok()?;
    // With no tracks, an indefinite axis contributes only its minimum.
    let size = physical_size(
        geom.writing,
        [0, 1].map(|axis| geom.basis[axis].unwrap_or(geom.limits[axis][0]) + geom.edges[axis]),
    );
    let id = ctx.arena.insert(Fragment {
        node: ctx.node,
        key,
        size,
        padding: geom.padding,
        border: s.border,
        overflow: border_box(size),
        proof: if geom.definite_block {
            HeightProof::Definite
        } else {
            HeightProof::Measured
        },
        provisional: ctx.provisional,
        ..Default::default()
    });
    Some(Ok(FrameAnswer::Layout(id)))
}

#[inline]
pub(super) fn parse_simple_placement(
    col: [GridLine; 2],
    row: [GridLine; 2],
    ncols: usize,
) -> Option<ColPlace> {
    let row_ok = matches!(
        row,
        [GridLine::Auto, GridLine::Auto]
            | [GridLine::Auto, GridLine::Span(1)]
            | [GridLine::Span(1), GridLine::Auto]
    );
    if !row_ok {
        return None;
    }
    match col {
        [GridLine::Auto, GridLine::Auto] => Some(ColPlace::Auto(1)),
        [GridLine::Auto, GridLine::Span(k)] | [GridLine::Span(k), GridLine::Auto]
            if k >= 1 && (k as usize) <= ncols =>
        {
            Some(ColPlace::Auto(k as usize))
        }
        [GridLine::Line(a), GridLine::Auto] if a >= 1 && (a as usize) <= ncols => {
            let s = (a as usize) - 1;
            Some(ColPlace::Definite(s, s + 1))
        }
        [GridLine::Line(a), GridLine::Span(k)]
            if a >= 1 && k >= 1 && (a as usize - 1) + (k as usize) <= ncols =>
        {
            let s = (a as usize) - 1;
            Some(ColPlace::Definite(s, s + k as usize))
        }
        [GridLine::Line(a), GridLine::Line(b)] if a >= 1 && b > a && (b as usize - 1) <= ncols => {
            Some(ColPlace::Definite((a as usize) - 1, (b as usize) - 1))
        }
        _ => None,
    }
}

#[inline]
pub(super) fn intrinsic_inline_bounds(
    style: &BoxStyle,
    calc: &CalcTable,
) -> Option<(LayoutUnit, LayoutUnit, LayoutUnit)> {
    let edges = box_edges(style, None, calc).ok()?[0];
    let border = |v| style.specified_border_size(v, 0, edges);
    let min = resolve_minimum(style.min_size[0], None, calc)
        .ok()?
        .map_or(edges, border);
    let max = resolve_length(style.max_size[0], None, calc)
        .ok()?
        .map_or(LayoutUnit::MAX, border);
    Some((edges, min, max.max(min)))
}

/// The minimum contribution an item's own sizes give, within its bounds: its preferred
/// width, or else its minimum (CSS Grid 2 §6.6).
#[inline]
fn specified_minimum(
    style: &BoxStyle,
    calc: &CalcTable,
    (edges, min, max): (LayoutUnit, LayoutUnit, LayoutUnit),
) -> Option<Option<LayoutUnit>> {
    let preferred = resolve_length(style.size[0], None, calc).ok()?;
    let border = preferred.map(|v| style.specified_border_size(v, 0, edges));
    if border.is_none()
        && resolve_minimum(style.min_size[0], None, calc)
            .ok()?
            .is_none()
    {
        return Some(None);
    }
    Some(Some(border.unwrap_or(min).min(max).max(min)))
}

#[inline]
fn simple_leaf_intrinsic(
    tree: &dyn LayoutTree,
    node: NodeKey,
    style: &BoxStyle,
    env: EnvRevision,
    leaf_memos: &mut Pages<LeafMemo>,
) -> Option<(LayoutUnit, LayoutUnit)> {
    if style.leaf_sizing.is_replaced()
        || matches!(style.leaf_sizing, LeafSizing::Block { .. })
        || tree.text_style(node).properties.is_some()
    {
        return None;
    }
    let src = tree.leaf_source(node).flatten()?;
    let (min_w, max_w, _, _) =
        measure_leaf_cached(tree, node, src.as_ref(), env, [None, None], leaf_memos)?;
    Some((min_w, max_w))
}

#[inline]
fn flex_row_gap(s: &BoxStyle, active: bool, calc: &CalcTable) -> Option<LayoutUnit> {
    if active && !s.gap[0].is_zero_px() {
        Some(
            resolve_length(s.gap[0], None, calc)
                .ok()?
                .unwrap_or(LayoutUnit::ZERO)
                .max(LayoutUnit::ZERO),
        )
    } else {
        Some(LayoutUnit::ZERO)
    }
}

/// Conservative read-only upper bound on a box's `min-content` inline border size.
/// Returns `None` if any unsupported feature is encountered.
#[allow(clippy::too_many_arguments)]
pub(super) fn upper_min_content_inline(
    tree: &dyn LayoutTree,
    node: NodeKey,
    info: &NodeInfo<'_>,
    precomputed: Option<(LayoutUnit, LayoutUnit, LayoutUnit)>,
    env: EnvRevision,
    leaf_memos: &mut Pages<LeafMemo>,
    depth: u8,
) -> Option<LayoutUnit> {
    let s = info.style;
    let ratio_neutral = s.aspect_ratio.is_none()
        || (s.size[1] == LengthValue::Auto
            && s.min_size[1] == LengthValue::Auto
            && s.max_size[1] == LengthValue::Auto);
    let one_column = matches!(s.display, Display::Grid | Display::GridLanes);
    let solvable = match s.display {
        Display::Block => true,
        Display::Flex => s.flex_wrap == FlexWrap::Nowrap || !s.flex_direction.is_column(),
        // The minimum of a grid without items is its edges unless it has columns. One
        // flexible or automatic column is no wider than its widest item, as a block's
        // content is.
        Display::Grid | Display::GridLanes if info.children.is_empty() => !sized_by_tracks(s)[0],
        Display::Grid | Display::GridLanes => {
            matches!(
                &s.grid.columns[..],
                [GridTrackSize::Fr(_) | GridTrackSize::Auto]
            ) && s.grid_container.auto_repeat[0].is_none()
                && s.grid_container.auto_flow.axis == GridFlowAxis::Row
        }
        _ => false,
    };
    if !solvable
        || s.writing != Writing::default()
        || !ratio_neutral
        || s.block.is_some()
        || info.has_text
        || info.deps.nan_lengths != 0
    {
        return None;
    }
    let calc = tree.calc_table();
    let (edges, min_b, max_b) = if let Some(bounds) = precomputed {
        bounds
    } else {
        let (edges, min_b, max_b) = intrinsic_inline_bounds(s, calc)?;
        if s.size[0] != LengthValue::Auto {
            // Its smallest content width is its largest.
            if s.size[0] == LengthValue::Keyword(SizeKeyword::MaxContent) {
                return None;
            }
            if let Some(v) = resolve_length(s.size[0], None, calc).ok()? {
                return Some(s.specified_border_size(v, 0, edges).min(max_b).max(min_b));
            }
        }
        (edges, min_b, max_b)
    };
    let kids = info.children;
    if kids.is_empty() {
        if info.has_leaf {
            let (min_w, _) = simple_leaf_intrinsic(tree, node, s, env, leaf_memos)?;
            return Some((min_w + edges).min(max_b).max(min_b));
        }
        return Some(edges.min(max_b).max(min_b));
    }
    if depth == 0 {
        return None;
    }
    let is_nowrap_row = s.display == Display::Flex
        && !s.flex_direction.is_column()
        && s.flex_wrap == FlexWrap::Nowrap;
    let gap = flex_row_gap(s, is_nowrap_row, calc)?;
    let mut acc = 0i64;
    let mut count = 0usize;
    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None || cs.position == Position::Absolute {
            continue;
        }
        if one_column && cs.grid_item.placement[0] != [GridLine::Auto; 2] {
            return None;
        }
        let mut cw = upper_min_content_inline(tree, ch, &cinfo, None, env, leaf_memos, depth - 1)?;
        if is_nowrap_row && cs.flex_basis != LengthValue::Auto {
            if let Some(fb) = resolve_length(cs.flex_basis, None, calc).ok()? {
                let cedges = box_edges(cs, None, calc).ok()?[0];
                cw = cw.max(cs.specified_border_size(fb, 0, cedges));
            }
        }
        let m = if all_zero_edges(&cs.margin) {
            0i64
        } else {
            let mv = resolve_lengths(cs.margin, [None; 4], calc).ok()?;
            i64::from(mv[3].unwrap_or_default().max(LayoutUnit::ZERO).raw())
                + i64::from(mv[1].unwrap_or_default().max(LayoutUnit::ZERO).raw())
        };
        let outer = i64::from(cw.raw()) + m;
        if is_nowrap_row {
            if count > 0 {
                acc += i64::from(gap.raw());
            }
            acc += outer;
        } else {
            acc = acc.max(outer);
        }
        count += 1;
    }
    let content = LayoutSum::from_raw(acc).saturate_to_unit();
    Some((content + edges).min(max_b).max(min_b))
}

/// Exact read-only `(min_content, max_content)` inline border sizes for simple
/// boxes placed in `auto` column tracks. Returns `None` on any complex feature.
pub(super) fn exact_intrinsic_inline(
    tree: &dyn LayoutTree,
    node: NodeKey,
    env: EnvRevision,
    leaf_memos: &mut Pages<LeafMemo>,
    depth: u8,
) -> Option<(LayoutUnit, LayoutUnit)> {
    let info = tree.node_info(node);
    let s = info.style;
    let calc = tree.calc_table();
    if !matches!(s.display, Display::Block | Display::Flex)
        || s.writing != Writing::default()
        || s.aspect_ratio.is_some()
        || s.block.is_some()
        || info.has_text
        || info.deps.nan_lengths != 0
        || s.size[0].reads_basis(calc)
        || s.min_size[0].reads_basis(calc)
        || s.max_size[0].reads_basis(calc)
        || s.padding.iter().any(|p| p.reads_basis(calc))
    {
        return None;
    }
    let (edges, min_b, max_b) = intrinsic_inline_bounds(s, calc)?;
    if s.size[0] != LengthValue::Auto {
        if let Some(v) = resolve_length(s.size[0], None, calc).ok()? {
            let sz = s.specified_border_size(v, 0, edges).min(max_b).max(min_b);
            return Some((sz, sz));
        }
    }
    let kids = info.children;
    if kids.is_empty() {
        if info.has_leaf {
            let (min_w, max_w) = simple_leaf_intrinsic(tree, node, s, env, leaf_memos)?;
            let lo = (min_w + edges).min(max_b).max(min_b);
            return Some((lo, (max_w + edges).min(max_b).max(lo)));
        }
        let sz = edges.min(max_b).max(min_b);
        return Some((sz, sz));
    }
    if depth == 0 {
        return None;
    }
    let is_row = s.display == Display::Flex && s.flex_direction == FlexDirection::Row;
    let is_wrap = s.display == Display::Flex && s.flex_wrap == FlexWrap::Wrap;
    if (s.display == Display::Flex
        && (!matches!(s.flex_direction, FlexDirection::Row | FlexDirection::Column)
            || !matches!(s.flex_wrap, FlexWrap::Nowrap | FlexWrap::Wrap)))
        || s.gap[0].reads_basis(calc)
        // A height, its own or one around it, can break a column's lines and widen it.
        || is_wrap && !is_row
    {
        return None;
    }
    let gap = flex_row_gap(s, is_row, calc)?;
    let (mut min_acc, mut max_acc, mut count) = (0i64, 0i64, 0usize);
    for &ch in kids {
        let cs = tree.style(ch);
        if cs.display == Display::None || cs.position == Position::Absolute {
            continue;
        }
        if cs.uses_intrinsic_keyword(0)
            || (is_row
                && (cs.flex_basis != LengthValue::Auto
                    || cs.flex_item_keywords != FlexItemKeywords::default()
                    || cs.flex_grow != 0. && cs.flex_shrink == 0.))
            || cs
                .margin
                .iter()
                .any(|m| *m == LengthValue::Auto || m.reads_basis(calc))
        {
            return None;
        }
        let (cmin, cmax) = exact_intrinsic_inline(tree, ch, env, leaf_memos, depth - 1)?;
        let m = i64::from(signed_h_margin(cs, calc)?.raw());
        let o_min = i64::from(cmin.raw()) + m;
        let o_max = i64::from(cmax.raw()) + m;
        let g = if count > 0 { i64::from(gap.raw()) } else { 0 };
        if is_row {
            min_acc = if is_wrap {
                min_acc.max(o_min)
            } else {
                min_acc + g + o_min
            };
            max_acc += g + o_max;
        } else {
            min_acc = min_acc.max(o_min);
            max_acc = max_acc.max(o_max);
        }
        count += 1;
    }
    let lo = (LayoutSum::from_raw(min_acc.max(0)).saturate_to_unit() + edges)
        .min(max_b)
        .max(min_b);
    let hi = (LayoutSum::from_raw(max_acc.max(0)).saturate_to_unit() + edges)
        .min(max_b)
        .max(lo);
    Some((lo, hi))
}

/// Conservative upper bound on a Grid item's `Contribution::minimum` for axis 0.
pub(super) fn item_min_inline_upper(
    tree: &dyn LayoutTree,
    node: NodeKey,
    cinfo: &NodeInfo<'_>,
    env: EnvRevision,
    leaf_memos: &mut Pages<LeafMemo>,
) -> Option<i64> {
    let cs = cinfo.style;
    let calc = tree.calc_table();
    let bounds = intrinsic_inline_bounds(cs, calc)?;
    let (edges, min_bound, max_bound) = bounds;
    let margins = if all_zero_edges(&cs.margin) {
        0i64
    } else {
        let mv = resolve_lengths(cs.margin, [None; 4], calc).ok()?;
        i64::from(mv[3].unwrap_or_default().raw()) + i64::from(mv[1].unwrap_or_default().raw())
    };
    let content_minimum = matches!(cs.overflow[0], Overflow::Visible | Overflow::Clip);
    let minimum = if let Some(minimum) = specified_minimum(cs, calc, bounds)? {
        minimum
    } else if !content_minimum {
        edges
    } else {
        upper_min_content_inline(
            tree,
            node,
            cinfo,
            Some(bounds),
            env,
            leaf_memos,
            MAX_MIN_PROBE_DEPTH,
        )?
        .max(min_bound)
        .min(max_bound)
    };
    Some(i64::from(minimum.raw()) + margins)
}

#[inline]
pub(crate) fn solve_childless_item(
    tree: &dyn LayoutTree,
    node: NodeKey,
    style: &BoxStyle,
    geometry: &mut ItemGeometry,
    is_leaf: bool,
    memos: &mut Pages<LeafMemo>,
) -> Option<ChildlessSolved> {
    let calc = tree.calc_table();
    if is_leaf {
        return solve_leaf_grid_item(
            tree,
            node,
            style,
            &mut geometry.space,
            geometry.fit_inline,
            memos,
            calc,
        );
    }
    if geometry.fit_inline {
        if sized_by_tracks(style)[0] {
            return None;
        }
        // An empty item's min-content and max-content sizes both consist
        // of its padding and border. Fit them before distributing free space.
        let edges = box_edges(style, geometry.space.padding_basis(), calc).ok()?[0];
        let sizes = MinMaxSizes {
            min_content: edges,
            max_content: edges,
        };
        geometry
            .resolve_inline_fit(style, Writing::default(), Some(sizes), calc)
            .ok()?;
    }
    solve_empty_grid_item(style, &geometry.space, calc)
}

#[inline]
fn box_pad_edges(
    cs: &BoxStyle,
    basis_x: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Option<([LayoutUnit; 4], LayoutSides, [LayoutUnit; 2])> {
    let pad = if all_zero_edges(&cs.padding) {
        [LayoutUnit::ZERO; 4]
    } else {
        resolve_nonneg_edges(&cs.padding, basis_x, calc).ok()?
    };
    let border = cs.padding_edge_inset();
    let edges = [
        pad[3] + pad[1] + border.left + border.right,
        pad[0] + pad[2] + border.top + border.bottom,
    ];
    Some((pad, border, edges))
}

#[inline]
fn solve_empty_grid_item(
    cs: &BoxStyle,
    space: &ConstraintSpace,
    calc: &CalcTable,
) -> Option<ChildlessSolved> {
    let (pad, _, edges) = box_pad_edges(cs, space.percent_basis[0], calc)?;
    let mut min = edges;
    let mut max = [LayoutUnit::MAX; 2];
    let mut size = [None; 2];
    for a in 0..2 {
        if !space.ignore_own_bounds[a] {
            [min[a], max[a]] = space.border_limits(cs, a, edges[a], calc).ok()?;
        }
        size[a] = if let Some((fixed, _)) = space.fixed[a] {
            Some(fixed)
        } else if space.ignore_own_size[a] {
            None
        } else {
            space
                .border_size(cs, a, cs.size[a], edges[a], calc)
                .ok()?
                .map(|v| v.min(max[a]).max(min[a]))
        };
    }
    let mut definite = [0, 1].map(|a| size[a].is_some() && space.fixed[a].is_none_or(|p| p.1 .0));
    if let Some(r) = AspectRatio::preferred(cs.aspect_ratio).ok()? {
        let transfer = |v, to| cs.transfer_border_size(r, edges, to, v);
        if let (None, Some(h), false) = (size[0], size[1], space.ignore_own_size[0]) {
            size[0] = Some(transfer(h, 0).min(max[0]).max(min[0]));
            definite[0] = definite[1];
        }
        if size[0].is_none() && size[1].is_none() {
            if !space.ignore_own_bounds[0] && cs.min_size[1] != LengthValue::Auto {
                min[0] = min[0].max(transfer(min[1], 0).min(max[0]));
            }
            if !space.ignore_own_bounds[0] && max[1] != LayoutUnit::MAX {
                max[0] = max[0].min(transfer(max[1], 0).max(min[0]));
            }
        }
        if size[0].is_none() {
            if let Available::Definite(w) = space.available[0] {
                size[0] = Some(w.min(max[0]).max(min[0]));
                definite[0] = true;
            }
        }
        if let (Some(w), None) = (size[0], size[1]) {
            size[1] = Some(transfer(w, 1).min(max[1]).max(min[1]));
            definite[1] = definite[0];
        }
    }
    let w = size[0].unwrap_or_else(|| match space.available[0] {
        Available::Definite(v) if !space.ignore_own_size[0] => v.min(max[0]).max(min[0]),
        _ => edges[0].min(max[0]).max(min[0]),
    });
    let h = size[1].unwrap_or_else(|| edges[1].min(max[1]).max(min[1]));
    let proof = if size[1].is_some_and(|sh| sh == h) && definite[1] {
        HeightProof::Definite
    } else {
        HeightProof::Measured
    };
    Some((w, h, physical_sides(pad), None, proof))
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn solve_leaf_grid_item(
    tree: &dyn LayoutTree,
    ch: NodeKey,
    cs: &BoxStyle,
    space: &mut ConstraintSpace,
    fit_inline: bool,
    leaf_memos: &mut Pages<LeafMemo>,
    calc: &CalcTable,
) -> Option<ChildlessSolved> {
    let src = tree.leaf_source(ch).flatten()?;
    let (pad, border, edges) = box_pad_edges(cs, space.percent_basis[0], calc)?;
    if fit_inline {
        let Available::Definite(offer) = space.available[0] else {
            return None;
        };
        let (min_w, max_w, _, _) =
            measure_leaf_cached(tree, ch, src.as_ref(), space.env, [None, None], leaf_memos)?;
        let fitted = (max_w + edges[0]).min(offer).max(min_w + edges[0]);
        let [min, max] = space.border_limits(cs, 0, edges[0], calc).ok()?;
        space.fixed[0] = Some((fitted.min(max).max(min), Definite(true)));
    }
    let ([w, h], baseline, proof) =
        measure_simple_leaf(tree, ch, src.as_ref(), space, edges, leaf_memos)?;
    let bl_box = baseline.map(|b| b + pad[0] + border.top);
    Some((w, h, physical_sides(pad), bl_box, proof))
}
