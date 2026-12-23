//! Synchronous cold inline fast path for horizontal sparse-row CSS Grids with
//! definite inline size and fixed/flexible explicit columns (no auto-repeat, no
//! `fr` rows, no baselines, no out-of-flow children).
mod patch;
mod patch_env;
pub(crate) mod support;
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::sizing::finalize_simple_tracks;
use crate::tracks::{unit, Breadth, SmallBuf, Track};
use exact_layout::*;
use support::{
    accumulate_simple_col, can_reuse_prebuilt, check_auto_min_col, col_span_area_x,
    init_simple_cols, insert_or_reuse_childless, is_simple_space, parse_simple_placement,
    positioned_item_offset, record_grid_child_obs, simple_item_geometry, solve_childless_item,
    step_sparse_place, ItemNat, PlacedGridItem, PrebuiltGuard,
};

const MAX_SIMPLE_COLS: usize = 32;
const MAX_SIMPLE_ITEMS: usize = 4096;

// Sparse placement advances in row order. Dense placement starts at the
// origin but can backfill earlier holes after placing the last baseline item.
fn record_baselines(
    lines: &mut Baselines,
    index: usize,
    last: usize,
    origin: i64,
    height: LayoutUnit,
    child: Baselines,
) {
    let line = |end| unit(origin + i64::from(child.for_alignment(end).unwrap_or(height).raw()));
    if index == 0 {
        lines.first = Some(line(false));
    }
    if index == last {
        lines.last = Some(line(true));
    }
}

impl BoxGeometry {
    fn simple_gaps(&self, style: &BoxStyle, calc: &CalcTable) -> Option<[LayoutUnit; 2]> {
        if self.basis[1].is_none() && style.gap[1].reads_basis(calc) {
            return None;
        }
        Some(
            resolve_lengths(style.gap, self.basis, calc)
                .ok()?
                .map(|gap| gap.unwrap_or_default().max(LayoutUnit::ZERO)),
        )
    }

    fn simple_row(&self, style: &BoxStyle, row: usize, calc: &CalcTable) -> Option<Track> {
        use Breadth::{Auto, Fixed};
        let (track, cyclic) = Track::new(
            row as i64,
            (style.grid.rows.len(), style.grid.rows.get(row)),
            &style.grid_container.auto_tracks[1],
            self.basis[1],
            calc,
        )
        .ok()?;
        // A fixed maximum can cap a content-based automatic minimum.
        match (track.min, track.max) {
            (Auto, Auto) | (Fixed(_), Fixed(_) | Auto) if !cyclic => Some(track),
            _ => None,
        }
    }

    fn natural_height_suffices(&self, item: &BoxStyle, calc: &CalcTable) -> bool {
        // A row in a definite grid can shrink below the natural height when
        // the item's preferred height depends on the row.
        self.basis[1].is_none()
            || item.automatic_content_minimum(1)
            || matches!(resolve_length(item.size[1], None, calc), Ok(Some(_)))
    }
}

/// Whether an item in flow has none of the features that need the general solver.
#[inline]
pub(crate) fn plain_item(info: &NodeInfo<'_>) -> bool {
    let style = info.style;
    matches!(style.position, Position::Static | Position::Relative)
        && style.order == 0
        && style.writing == Writing::default()
        && style.block.is_none()
        && !info.has_text
        && info.deps.nan_lengths == 0
}

/// The initial layout and a patch must agree on which items can be
/// solved without measuring intrinsic keywords or reviewing columns.
pub(crate) struct ItemSolvers {
    block: bool,
    flex: bool,
    leaf: bool,
    default_align: [(AlignSelf, bool); 2],
}

impl ItemSolvers {
    pub(crate) fn new(cold: &mut ColdContext<'_>, parent: &BoxStyle) -> Self {
        Self {
            block: cold.has_builtin(Solver::Block),
            flex: cold.has_builtin(Solver::Flex),
            leaf: cold.has_builtin_leaf(),
            default_align: default_item_alignment(parent),
        }
    }

    /// Whether the item has a cold solver: `(has_kids, is_leaf)` when it does.
    #[inline]
    pub(crate) fn supports(
        &self,
        tree: &dyn LayoutTree,
        node: NodeKey,
        info: &NodeInfo<'_>,
    ) -> Option<(bool, bool)> {
        let style = info.style;
        let has_kids = !info.children.is_empty();
        let is_leaf = !has_kids && info.has_leaf;
        let solver = match style.display {
            Display::Block => self.block,
            Display::Flex => self.flex,
            Display::Grid | Display::GridLanes => true,
            _ => return None,
        };
        let supported = if has_kids {
            solver && !info.has_leaf
        } else if is_leaf {
            self.leaf
                && style.aspect_ratio.is_none()
                && !style.leaf_sizing.is_replaced()
                && !matches!(style.leaf_sizing, LeafSizing::Block { .. })
                && tree.text_style(node).properties.is_none()
                && tree
                    .leaf_source(node)
                    .flatten()
                    .is_some_and(|src| src.natural_block_is_final())
        } else {
            solver
                && (style.aspect_ratio.is_none() || style.display == Display::Block)
                && !childless_needs_tracks(style)
        };
        (supported && non_scrolling_overflow(style)).then_some((has_kids, is_leaf))
    }

    fn eligible(
        &self,
        tree: &dyn LayoutTree,
        parent: &BoxStyle,
        calc: &CalcTable,
        node: NodeKey,
        info: &NodeInfo<'_>,
    ) -> Option<(bool, bool)> {
        let (has_kids, is_leaf, _, _) = self.eligible_aligned(tree, parent, calc, node, info)?;
        Some((has_kids, is_leaf))
    }

    fn eligible_aligned(
        &self,
        tree: &dyn LayoutTree,
        parent: &BoxStyle,
        calc: &CalcTable,
        node: NodeKey,
        info: &NodeInfo<'_>,
    ) -> Option<(bool, bool, [AlignSelf; 2], [bool; 2])> {
        let style = info.style;
        if !plain_item(info)
            || style.grid_container.projected_subgrid
            || style.uses_intrinsic_keyword(0)
            || style.has_intrinsic_bounds(1)
            || row_dependent_ratio(style, calc).ok()?.is_some()
        {
            return None;
        }
        let (has_kids, is_leaf) = self.supports(tree, node, info)?;
        let auto = GridAlignment::default();
        let alignments = if style.grid_item.justify_self == auto
            && style.grid_item.align_self == auto
            && style.align_self == AlignSelf::Auto
        {
            self.default_align
        } else {
            [
                item_alignment(parent, style, 0),
                item_alignment(parent, style, 1),
            ]
        };
        for (align, _) in alignments {
            if matches!(align, AlignSelf::Baseline | AlignSelf::LastBaseline) {
                return None;
            }
        }
        Some((
            has_kids,
            is_leaf,
            [alignments[0].0, alignments[1].0],
            [alignments[0].1, alignments[1].1],
        ))
    }
}

#[inline(never)]
fn try_answer_cold_grid_intrinsic(
    input: &IntrinsicInput,
    tree: &dyn LayoutTree,
    s: &BoxStyle,
    kids: &[NodeKey],
    geom: &BoxGeometry,
    calc: &CalcTable,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<Result<FrameAnswer, LayoutRefusal>> {
    if cold.recording_obs()
        || input.writing != Writing::default()
        || input.orthogonal_flow
        || geom.basis[0].is_some()
        || s.gap[0].reads_basis(calc)
    {
        return None;
    }
    let col_gap = resolve_length(s.gap[0], None, calc)
        .ok()?
        .unwrap_or_default()
        .max(LayoutUnit::ZERO);
    let ncols = s.grid.columns.len();
    let mut col_tracks = SmallBuf::<Track, 4>::from_elem(Track::collapsed(), ncols);
    let cols: &mut [Track] = &mut col_tracks;
    let (_, any_auto_col) = init_simple_cols(&s.grid.columns, None, calc, cols)?;
    let (mut cur_row, mut cur_col, mut item_len) = (0usize, 0usize, 0usize);
    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None {
            continue;
        }
        if !plain_item(&cinfo)
            || cs.grid_container.projected_subgrid
            || cs.uses_intrinsic_keyword(0)
            || cs.leaf_sizing.is_replaced()
            || row_dependent_ratio(cs, calc).ok()?.is_some()
            || matches!(
                item_alignment(s, cs, 0).0,
                AlignSelf::Baseline | AlignSelf::LastBaseline
            )
        {
            return None;
        }
        let place =
            parse_simple_placement(cs.grid_item.placement[0], cs.grid_item.placement[1], ncols)?;
        let (_, col_start, col_end) = step_sparse_place(place, ncols, &mut cur_row, &mut cur_col);
        if any_auto_col {
            accumulate_simple_col(
                tree,
                ch,
                cs,
                input.env,
                calc,
                cold.leaf_memos,
                cols,
                col_start,
                col_end,
            )?;
        }
        item_len += 1;
    }
    if item_len == 0 {
        return None;
    }
    let gaps = i64::from(col_gap.raw()) * ncols.saturating_sub(1) as i64;
    let (mut min_sum, mut max_sum) = (LayoutSum::ZERO, LayoutSum::ZERO);
    for t in cols.iter() {
        min_sum = min_sum.add_unit(t.base);
        max_sum = max_sum.add_unit(t.limit());
    }
    let [lo, hi] = geom.limits[0];
    let min_content = unit(min_sum.raw() + gaps).min(hi).max(lo) + geom.edges[0];
    let max_content = (unit(max_sum.raw() + gaps).min(hi).max(lo) + geom.edges[0]).max(min_content);
    let raw = MinMaxSizes {
        min_content,
        max_content,
    };
    let out = geom.intrinsic_widths(s, input, raw, calc).ok()?;
    budget.charge((item_len as u32).saturating_mul(3).saturating_add(3));
    Some(Ok(FrameAnswer::Intrinsic(out)))
}

#[inline(never)]
pub(crate) fn try_answer_cold_grid(
    kind: &QuestionKind,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<Result<FrameAnswer, LayoutRefusal>> {
    if ctx.provisional.is_some() || !cold.has_builtin(Solver::Grid) || cold.is_declined(ctx.node) {
        return None;
    }
    let sp = match kind {
        QuestionKind::Layout(sp) | QuestionKind::Measure(sp) => {
            if !is_simple_space(sp) {
                return None;
            }
            Some(sp)
        }
        QuestionKind::Intrinsic(_) => None,
    };
    let tree = ctx.tree;
    let node = ctx.node;
    let info = tree.node_info(node);
    let s = info.style;
    if let Some(sp) = sp.filter(|_| s.display.is_grid_lanes()) {
        return crate::lanes::incremental::try_answer_cold_grid_lanes(kind, sp, ctx, cold, budget);
    }
    if s.display != Display::Grid
        || s.writing != Writing::default()
        || s.aspect_ratio.is_some()
        || !non_scrolling_overflow(s)
        || s.block.is_some()
        || s.uses_intrinsic_keyword(0)
        || intrinsic_row_bounds(s, kind) != [false; 2]
        || info.has_text
        || info.has_leaf
        || tree.text_style(node).properties.is_some()
        || s.grid_container.projected_subgrid
        || s.grid_container.auto_repeat[0].is_some()
        || s.grid_container.auto_repeat[1].is_some()
        || s.grid_container.auto_flow.axis != GridFlowAxis::Row
        || s.grid.columns.is_empty()
        || s.grid.columns.len() > MAX_SIMPLE_COLS
    {
        return None;
    }
    let kids = info.children;
    if kids.is_empty() || kids.len() > MAX_SIMPLE_ITEMS {
        return None;
    }
    if sp.is_some() && cold.prev.is_some() && kids.len() >= 4 {
        let obs_mark = cold.obs_mark();
        if let Some(id) = patch::try_patch_prev_grid(kind, ctx, cold, budget) {
            return Some(Ok(FrameAnswer::Layout(id)));
        }
        cold.truncate_obs(obs_mark);
    }
    if s.grid_container.auto_flow.packing != GridPacking::Sparse {
        return None;
    }
    let needed = (kids.len() as u32).saturating_mul(3).saturating_add(4);
    if budget.remaining < needed {
        cold.mark_transient_decline();
        return None;
    }

    let calc = tree.calc_table();
    let geom = BoxGeometry::new(s, kind, calc).ok()?;
    let Some(sp) = sp else {
        let QuestionKind::Intrinsic(input) = kind else {
            unreachable!()
        };
        return try_answer_cold_grid_intrinsic(input, tree, s, kids, &geom, calc, cold, budget);
    };
    let basis_x = geom.basis[0]?;
    let ncols = s.grid.columns.len();

    // 1. Initialize and verify explicit column tracks.
    let mut col_tracks = SmallBuf::<Track, 8>::from_elem(Track::collapsed(), ncols);
    let cols: &mut [Track] = &mut col_tracks;
    let (any_auto_min_col, any_auto_col) =
        init_simple_cols(&s.grid.columns, Some(basis_x), calc, cols)?;
    let [col_gap, row_gap] = geom.simple_gaps(s, calc)?;
    let solvers = ItemSolvers::new(cold, s);

    // 2. Scan and place items in sparse row order (validating eligibility in one pass).
    let mut items_buf = SmallBuf::<PlacedGridItem, 4>::with_capacity(kids.len());
    let mut has_containers = false;
    let (mut cur_row, mut cur_col, mut max_row) = (0usize, 0usize, 0usize);
    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None {
            continue;
        }
        let (has_kids, is_leaf, align, safe) =
            solvers.eligible_aligned(tree, s, calc, ch, &cinfo)?;
        let place =
            parse_simple_placement(cs.grid_item.placement[0], cs.grid_item.placement[1], ncols)?;
        let (row, col_start, col_end) = step_sparse_place(place, ncols, &mut cur_row, &mut cur_col);
        max_row = max_row.max(row);
        if any_auto_col {
            accumulate_simple_col(
                tree,
                ch,
                cs,
                sp.env,
                calc,
                cold.leaf_memos,
                cols,
                col_start,
                col_end,
            )?;
        }
        has_containers |= has_kids;
        items_buf.push(PlacedGridItem {
            node: ch,
            row: row as u16,
            col_start: col_start as u8,
            col_end: col_end as u8,
            align,
            safe,
            has_kids,
            is_leaf,
            ..PlacedGridItem::default()
        });
    }
    let item_len = items_buf.len();
    if item_len == 0 {
        return None;
    }
    let items: &mut [PlacedGridItem] = &mut items_buf;

    let inner_x = finalize_simple_tracks(cols, col_gap, &geom, 0);

    if any_auto_min_col {
        for it in items.iter() {
            let (c0, c1) = (usize::from(it.col_start), usize::from(it.col_end));
            if !(any_auto_col && c1 - c0 == 1) {
                check_auto_min_col(
                    tree,
                    it.node,
                    c0,
                    c1,
                    cols,
                    col_gap,
                    sp.env,
                    cold.leaf_memos,
                    0,
                )?;
            }
        }
    }

    // 3. Initialize and verify row tracks.
    let nrows = s.grid.rows.len().max(max_row + 1);
    let mut rows_buf = SmallBuf::<Track, 12>::from_elem(Track::collapsed(), nrows);
    let rows: &mut [Track] = &mut rows_buf;
    if s.grid.rows.is_empty() && s.grid_container.auto_tracks[1].is_empty() {
        rows.fill(Track::simple(Breadth::Auto, Breadth::Auto));
    } else if s.grid.rows.is_empty() && s.grid_container.auto_tracks[1].len() == 1 {
        rows.fill(geom.simple_row(s, 0, calc)?);
    } else {
        for (r, slot) in rows.iter_mut().enumerate() {
            *slot = geom.simple_row(s, r, calc)?;
        }
    }

    // 4. Measure natural heights only where they can affect the row.
    let prev = cold.prev;
    let mut ids_buf = SmallBuf::<Option<FragmentId>, 4>::from_elem(
        None,
        if has_containers { items.len() } else { 0 },
    );
    let mut guard = PrebuiltGuard {
        arena: ctx.arena,
        ids: &mut ids_buf,
    };
    for (idx, it) in items.iter_mut().enumerate() {
        let row_track = &mut rows[usize::from(it.row)];
        if row_track.min != Breadth::Auto && row_track.max != Breadth::Auto {
            continue;
        }
        let cinfo = tree.node_info(it.node);
        let cs = cinfo.style;
        let nat_suffices = row_track.min != Breadth::Auto || geom.natural_height_suffices(cs, calc);
        if !nat_suffices && cs.size[1] != LengthValue::Auto {
            return None;
        }
        let (c0, c1) = (usize::from(it.col_start), usize::from(it.col_end));
        let (area_x, col_w) = col_span_area_x(cols, geom.start[0], c0, c1);
        let mut mgeo = simple_item_geometry(
            (&geom, s),
            (cs, it.is_leaf),
            it.align,
            it.safe,
            [(area_x, col_w), (0, LayoutUnit::ZERO)],
            true,
            None,
            calc,
        )?;
        if it.has_kids {
            if mgeo.fit_inline {
                return None;
            }
            let probe_fixed_x = mgeo.space.fixed[0];
            let (cid, serial, reused) = cold.layout_child(
                ctx,
                (it.node, &cinfo),
                mgeo.space,
                prev.map(|id| (id, idx)),
                None,
                budget,
            )?;
            it.obs_serial = serial;
            it.obs_reused_prev = reused;
            let child = ctx.arena.read_child(cid, cs)?;
            guard.set(idx, cid);
            it.nat_size = [child.size.width, child.size.height];
            it.nat_proof = child.proof;
            it.nat = ItemNat::Container {
                overflow: child.overflow,
                baselines: child.baselines,
                probe_fixed_x,
            };
        } else {
            let fitted = mgeo.fit_inline;
            let (w, h, pad, bl, pr) =
                solve_childless_item(tree, it.node, cs, &mut mgeo, it.is_leaf, cold.leaf_memos)?;
            it.nat_size = [w, h];
            it.nat_proof = pr;
            it.nat = ItemNat::Childless {
                padding: pad,
                baseline: bl,
                fixed_x: mgeo.space.fixed[0],
                fitted,
            };
        }
        let mb = mgeo.margin[1][0].unwrap_or_default() + mgeo.margin[1][1].unwrap_or_default();
        let contrib_h = it.nat_size[1] + mb;
        if row_track.min == Breadth::Auto {
            let min_h = if nat_suffices {
                contrib_h
            } else {
                let edges_y = box_edges(cs, Some(col_w), calc).ok()?[1];
                let min_b = resolve_minimum(cs.min_size[1], None, calc)
                    .ok()?
                    .map_or(edges_y, |v| cs.specified_border_size(v, 1, edges_y));
                min_b + mb
            };
            row_track.base = row_track.base.max(min_h);
        }
        if row_track.max == Breadth::Auto && contrib_h > row_track.limit.unwrap_or(row_track.base) {
            row_track.limit = Some(contrib_h);
        }
    }

    // 5. Finalize row heights and positions (matching `AxisSizing`).
    let inner_y = finalize_simple_tracks(rows, row_gap, &geom, 1);
    let total_size = LayoutSize {
        width: inner_x + geom.edges[0],
        height: inner_y + geom.edges[1],
    };

    // 6. Pass 4: Finalize (re-layout only stretched/dependent containers) and place children.
    let rec_obs = cold.recording_obs();
    let (my_serial, keeps_run) = cold.start_run(ctx, (node, &info), sp, item_len);
    let mut placed = ChildList::with_hint(items.len());
    let mut overflow = border_box(total_size);
    let mut scroll_content = s.is_scroll_container().then(ScrollContent::default);
    let mut baselines = Baselines::default();
    let mut proved = true;

    for (idx, it) in items.iter_mut().enumerate() {
        let cinfo = tree.node_info(it.node);
        let cs = cinfo.style;
        let (c0, c1, row_i) = (
            usize::from(it.col_start),
            usize::from(it.col_end),
            usize::from(it.row),
        );
        let (area_x, col_w) = col_span_area_x(cols, geom.start[0], c0, c1);
        let row_y = rows[row_i].start + i64::from(geom.start[1].raw());
        let row_h = rows[row_i].base;

        let area = [(area_x, col_w), (row_y, row_h)];
        let measured_x = match it.nat {
            ItemNat::Container { probe_fixed_x, .. } => Some(probe_fixed_x),
            ItemNat::Childless { fixed_x, .. } => Some(fixed_x),
            _ => None,
        };
        let mut fgeo = simple_item_geometry(
            (&geom, s),
            (cs, it.is_leaf),
            it.align,
            it.safe,
            area,
            false,
            measured_x,
            calc,
        )?;
        let slot = prev.map(|pf| (pf, idx));
        // A width the measuring pass fitted is fixed here.
        let fitted = fgeo.fit_inline || matches!(it.nat, ItemNat::Childless { fitted: true, .. });
        let (cid, child_run, in_slot, child) = if it.has_kids {
            if fgeo.fit_inline {
                return None;
            }
            match it.nat {
                ItemNat::Container {
                    overflow,
                    baselines,
                    probe_fixed_x,
                } if can_reuse_prebuilt(
                    tree,
                    it.node,
                    &cinfo,
                    probe_fixed_x,
                    &fgeo.space,
                    it.nat_size[1],
                ) =>
                {
                    let child = ChildSummary {
                        size: LayoutSize {
                            width: it.nat_size[0],
                            height: it.nat_size[1],
                        },
                        overflow,
                        baselines,
                        proof: it.nat_proof,
                        ..Default::default()
                    };
                    let id = guard.take(idx).unwrap();
                    (id, it.obs_serial, it.obs_reused_prev, child)
                }
                _ => {
                    let (id, run, in_slot) =
                        cold.layout_child(ctx, (it.node, &cinfo), fgeo.space, slot, None, budget)?;
                    (id, run, in_slot, ctx.arena.read_child(id, cs)?)
                }
            }
        } else {
            let solved = match it.nat {
                ItemNat::Childless {
                    padding,
                    baseline,
                    fixed_x,
                    ..
                } if fgeo.space.fixed[1].is_none()
                    && cs.size[1] == LengthValue::Auto
                    && cs.aspect_ratio.is_none()
                    && row_basis_independent(cinfo.deps) =>
                {
                    fgeo.space.fixed[0] = fixed_x;
                    (
                        it.nat_size[0],
                        it.nat_size[1],
                        padding,
                        baseline,
                        it.nat_proof,
                    )
                }
                _ => {
                    solve_childless_item(tree, it.node, cs, &mut fgeo, it.is_leaf, cold.leaf_memos)?
                }
            };
            let node = (it.node, &cinfo);
            insert_or_reuse_childless(ctx.arena, cold, slot, node, &fgeo.space, solved)
        };

        let Some((offset, flow)) = positioned_item_offset(&fgeo, cs, child.size, calc) else {
            ctx.arena.release(cid);
            return None;
        };
        record_baselines(
            &mut baselines,
            idx,
            item_len - 1,
            flow[1],
            child.size.height,
            child.baselines,
        );
        proved &= child.proof != HeightProof::Unproved;

        if let Some(scroll) = &mut scroll_content {
            scroll.include_reachable(
                child.overflow,
                offset,
                s.scrollport(total_size),
                [false, false],
            );
        } else {
            overflow = union(overflow, child.overflow, offset);
        }
        if rec_obs {
            let row_auto = rows[row_i].min == Breadth::Auto || rows[row_i].max == Breadth::Auto;
            record_grid_child_obs(
                ctx.arena,
                cold,
                (node, my_serial),
                (it.node, cs.display),
                cols,
                (c0, c1, row_auto),
                (cid, child_run),
                (fitted, keeps_run && in_slot),
            );
        }
        placed.push_retained(
            ctx.arena,
            PlacedChild {
                offset,
                fragment: cid,
            },
        );
    }

    if let Some(scroll) = &mut scroll_content {
        let first_c = cols[0].start;
        let last_c = &cols[ncols - 1];
        let c_span = [first_c, last_c.start + i64::from(last_c.base.raw())];
        let first_r = rows[0].start;
        let last_r = &rows[nrows - 1];
        let r_span = [first_r, last_r.start + i64::from(last_r.base.raw())];
        let logical = [unit(c_span[1] - c_span[0]), unit(r_span[1] - r_span[0])];
        scroll.include_flow(
            LayoutPoint {
                x: unit(i64::from(geom.start[0].raw()) + c_span[0]),
                y: unit(i64::from(geom.start[1].raw()) + r_span[0]),
            },
            LayoutSize {
                width: logical[0],
                height: logical[1],
            },
            LayoutSides::default(),
            geom.padding,
            [false, false],
        );
    }

    budget.charge((items.len() as u32).saturating_mul(3).saturating_add(3));
    #[cfg(debug_assertions)]
    {
        budget.layout_work.child_questions += items.len() as u32;
    }

    let scroll = scroll_content.and_then(|c| c.finish(s, total_size, [false, false]));
    let final_overflow = scroll
        .as_deref()
        .map_or(overflow, |sc| sc.border_overflow(total_size));
    let proof = geom.height_proof(inner_y, proved, false);
    let frag = Fragment {
        node,
        size: total_size,
        children: placed,
        baselines,
        padding: geom.padding,
        border: s.border,
        overflow: final_overflow,
        scroll,
        proof,
        provisional: ctx.provisional,
        ..Default::default()
    };
    let id = ctx.arena.insert_box(ctx.key, sp, &info, frag);
    if rec_obs {
        cold.set_last_serial(my_serial);
    }
    Some(Ok(FrameAnswer::Layout(id)))
}
