//! Chunk-shared incremental patch for CSS Grids in cold-inline mode.
//!
//! When a small set of grid items changed (or their descendants changed) without
//! altering the container's geometry, item count, or column track widths:
//! - In-place patch (Sparse & Dense): re-solves only the dirty item(s) when
//!   row heights are unchanged.
//! - Single-row patch (Sparse): when a single row's height changes by `dy`,
//!   re-solves only the `<= ncols` cells on that row and shifts subsequent rows
//!   via `ChildList::shift_y_from`.
use super::patch_env::{recover_extent, ItemCell, PatchEnv, Prebuilt};
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::simple_inline::support::{
    auto_col_h_margin, check_auto_min_col, exact_intrinsic_inline, init_simple_cols,
    parse_simple_placement, signed_h_margin, step_sparse_place, MAX_MIN_PROBE_DEPTH,
};
use crate::simple_inline::{MAX_SIMPLE_COLS, MAX_SIMPLE_ITEMS};
use crate::sizing::finalize_simple_tracks;
use crate::style::ContentAlign;
use crate::tracks::{unit, Breadth, SmallBuf, Track};
use exact_layout::*;

const MAX_DIRTY: usize = 8;
const MAX_DENSE_ROWS: usize = 256;

#[inline]
fn parse_dense_span(line: [GridLine; 2], limit: usize) -> Option<usize> {
    match line {
        [GridLine::Auto, GridLine::Auto] => Some(1),
        [GridLine::Auto, GridLine::Span(k)] | [GridLine::Span(k), GridLine::Auto]
            if k >= 1 && (k as usize) <= limit =>
        {
            Some(k as usize)
        }
        _ => None,
    }
}

fn place_items_into(
    tree: &dyn LayoutTree,
    kids: &[NodeKey],
    ncols: usize,
    is_dense: bool,
    dirty: &[usize],
    cells: &mut [ItemCell],
) -> Option<(usize, [Option<usize>; MAX_SIMPLE_COLS])> {
    let mut last_dense = (0, 0, 0);
    let mut clean_col_sample = [None; MAX_SIMPLE_COLS];
    let (mut cur_row, mut cur_col, mut first_open) = (0usize, 0usize, 0usize);
    let mut occ = [0u32; MAX_DENSE_ROWS];
    let full_mask = u32::MAX >> (32 - ncols);
    for (i, &ch) in kids.iter().enumerate() {
        let cs = tree.style(ch);
        // A clean wrapper affects baseline export even when only its siblings need layout.
        if cs.display == Display::None
            || cs.order != 0
            || cs.grid_container.projected_subgrid
            || !matches!(cs.position, Position::Static | Position::Relative)
        {
            return None;
        }
        let (r0, r1, c0, c1) = if !is_dense {
            let place = parse_simple_placement(
                cs.grid_item.placement[0],
                cs.grid_item.placement[1],
                ncols,
            )?;
            let (row, c0, c1) = step_sparse_place(place, ncols, &mut cur_row, &mut cur_col);
            (row, row + 1, c0, c1)
        } else {
            let cspan = parse_dense_span(cs.grid_item.placement[0], ncols)?;
            let rspan = parse_dense_span(cs.grid_item.placement[1], 8)?;
            let mask = ((1u64 << cspan) - 1) as u32;
            while first_open < MAX_DENSE_ROWS && occ[first_open] == full_mask {
                first_open += 1;
            }
            let mut placed = None;
            if cspan == 1 && rspan == 1 {
                placed = (first_open..MAX_DENSE_ROWS).find_map(|r| {
                    let c = (!occ[r]).trailing_zeros() as usize;
                    (c < ncols).then(|| {
                        occ[r] |= 1u32 << c;
                        (r, r + 1, c, c + 1)
                    })
                });
            } else {
                'search: for r in first_open..=MAX_DENSE_ROWS.saturating_sub(rspan) {
                    if occ[r] == full_mask {
                        continue;
                    }
                    for c in 0..=(ncols - cspan) {
                        let bits = mask << c;
                        if (r..r + rspan).all(|rr| (occ[rr] & bits) == 0) {
                            for rr in r..r + rspan {
                                occ[rr] |= bits;
                            }
                            placed = Some((r, r + rspan, c, c + cspan));
                            break 'search;
                        }
                    }
                }
            }
            let (r0, r1, c0, c1) = placed?;
            last_dense = last_dense.max((r1, c0, i));
            (r0, r1, c0, c1)
        };
        if c1 - c0 == 1 && clean_col_sample[c0].is_none() && !dirty.contains(&i) {
            clean_col_sample[c0] = Some(i);
        }
        cells[i] = ItemCell {
            row_start: r0 as u16,
            row_end: r1 as u16,
            col_start: c0 as u8,
            col_end: c1 as u8,
        };
    }
    let last_item = if is_dense {
        last_dense.2
    } else {
        kids.len() - 1
    };
    Some((last_item, clean_col_sample))
}

#[allow(clippy::too_many_arguments)]
fn verify_columns(
    ctx: &StepContext<'_>,
    s: &BoxStyle,
    geom: &BoxGeometry,
    kids: &[NodeKey],
    list: &ChildList,
    cells: &[ItemCell],
    dirty: &[usize],
    cols: &mut [Track],
    clean_col_sample: &[Option<usize>; MAX_SIMPLE_COLS],
    (col_gap, old_width): (LayoutUnit, LayoutUnit),
    (any_auto_col, any_auto_min_col): (bool, bool),
    env: EnvRevision,
    memos: &mut Pages<LeafMemo>,
) -> Option<()> {
    let (tree, arena, calc) = (ctx.tree, ctx.arena, ctx.tree.calc_table());
    let recover_clean_col_w = |si: usize| -> Option<LayoutUnit> {
        let sp = arena.space(arena.with(list.get(si)?.fragment, |f| f.key.0));
        recover_extent(tree, s, calc, kids[si], &sp, 0, None)
    };

    let ncols = cols.len();
    if !any_auto_col {
        let inner_x = finalize_simple_tracks(cols, col_gap, geom, 0);
        if old_width != inner_x + geom.edges[0] {
            return None;
        }
        if any_auto_min_col {
            for c in 0..ncols {
                if let Some(si) = clean_col_sample[c] {
                    if recover_clean_col_w(si)? != cols[c].base {
                        return None;
                    }
                }
            }
            for &di in dirty {
                let cell = cells[di];
                check_auto_min_col(
                    tree,
                    kids[di],
                    usize::from(cell.col_start),
                    usize::from(cell.col_end),
                    cols,
                    col_gap,
                    env,
                    memos,
                    0,
                )?;
            }
        }
        return Some(());
    }

    let mut settled_w = [LayoutUnit::ZERO; MAX_SIMPLE_COLS];
    let mut saved_min = [Breadth::Auto; MAX_SIMPLE_COLS];
    let mut was_auto_mask = 0u32;
    let mut settled_sum = i64::from(col_gap.raw()) * ncols.saturating_sub(1) as i64;
    for c in 0..ncols {
        let si = clean_col_sample[c]?;
        let w = recover_clean_col_w(si)?;
        settled_w[c] = w;
        settled_sum += i64::from(w.raw());
        if matches!(cols[c].min, Breadth::Auto | Breadth::MinContent)
            && cols[c].max == Breadth::Auto
        {
            was_auto_mask |= 1u32 << c;
            saved_min[c] = cols[c].min;
            cols[c].min = Breadth::Fixed(w);
            cols[c].max = Breadth::Fixed(w);
            cols[c].base = w;
            cols[c].limit = Some(w);
        }
    }
    let inner_x = finalize_simple_tracks(cols, col_gap, geom, 0);
    for c in 0..ncols {
        if (was_auto_mask & (1u32 << c)) != 0 {
            cols[c].min = saved_min[c];
            cols[c].max = Breadth::Auto;
        }
    }
    if old_width != inner_x + geom.edges[0] {
        return None;
    }
    // Check whether settled widths match `finalize_simple_tracks` verbatim, or
    // within ±1/64 px when `ContentAlign::Stretch` absorbed a 1-unit `fr` remainder
    // into an `auto` column and all settled columns tile `inner_x` exactly.
    let exact_match = (0..ncols).all(|c| cols[c].base == settled_w[c]);
    if !exact_match {
        let tight_tile = settled_sum == i64::from(inner_x.raw())
            && matches!(geom.align[0], ContentAlign::Start | ContentAlign::Stretch)
            && (0..ncols).all(|c| (cols[c].base.raw() - settled_w[c].raw()).abs() <= 1);
        if !tight_tile {
            return None;
        }
        let mut off = 0i64;
        for c in 0..ncols {
            if c > 0 {
                off += i64::from(col_gap.raw());
            }
            cols[c].start = off;
            cols[c].base = settled_w[c];
            off += i64::from(settled_w[c].raw());
        }
    }
    // An automatic column short of its content's width took what the others left: what a
    // flexible column's items need, or the minimum of another automatic column's.
    let shares = was_auto_mask.count_ones() > 1
        || any_auto_min_col
            && dirty.iter().any(|&di| {
                let cell = cells[di];
                (usize::from(cell.col_start)..usize::from(cell.col_end))
                    .any(|c| matches!(cols[c].max, Breadth::Flex(_)))
            });
    if shares {
        auto_cols_hold_content(tree, kids, cells, cols, env, memos)?;
    }
    for &di in dirty {
        let cell = cells[di];
        let (c0, c1) = (usize::from(cell.col_start), usize::from(cell.col_end));
        let touches_auto = (c0..c1).any(|c| {
            matches!(cols[c].min, Breadth::Auto | Breadth::MinContent)
                && cols[c].max == Breadth::Auto
        });
        if touches_auto {
            if c1 - c0 != 1 {
                return None;
            }
            let c = c0;
            let cs = tree.style(kids[di]);
            let m = auto_col_h_margin(cs, calc)?;
            let (min_c, max_c) =
                exact_intrinsic_inline(tree, kids[di], env, memos, MAX_MIN_PROBE_DEPTH)?;
            let col_w = cols[c].base;
            if min_c + m > col_w || max_c + m > col_w {
                return None;
            }
            if max_c + m < col_w {
                let mut witnessed = false;
                for (j, cj) in cells.iter().enumerate() {
                    if j == di
                        || dirty.contains(&j)
                        || usize::from(cj.col_start) != c
                        || usize::from(cj.col_end) != c + 1
                    {
                        continue;
                    }
                    let mj = signed_h_margin(tree.style(kids[j]), calc)?;
                    if let Some((_, cmax)) =
                        exact_intrinsic_inline(tree, kids[j], env, memos, MAX_MIN_PROBE_DEPTH)
                    {
                        if cmax + mj >= col_w {
                            witnessed = true;
                            break;
                        }
                    }
                }
                if !witnessed {
                    return None;
                }
            }
        } else if any_auto_min_col {
            check_auto_min_col(
                tree,
                kids[di],
                c0,
                c1,
                cols,
                col_gap,
                env,
                memos,
                i64::from(!exact_match),
            )?;
        }
    }
    Some(())
}

/// `None` unless each automatic column is as wide as the content of its items.
fn auto_cols_hold_content(
    tree: &dyn LayoutTree,
    kids: &[NodeKey],
    cells: &[ItemCell],
    cols: &[Track],
    env: EnvRevision,
    memos: &mut Pages<LeafMemo>,
) -> Option<()> {
    for (&ch, cell) in kids.iter().zip(cells) {
        let span = &cols[usize::from(cell.col_start)..usize::from(cell.col_end)];
        let auto = |t: &Track| t.max == Breadth::Auto;
        // The content of an item that spans a flexible column only adds to that one.
        if !span.iter().any(auto) || span.iter().any(|t| matches!(t.max, Breadth::Flex(_))) {
            continue;
        }
        let [track] = span else { return None };
        let (_, max) = exact_intrinsic_inline(tree, ch, env, memos, MAX_MIN_PROBE_DEPTH)?;
        if max + auto_col_h_margin(tree.style(ch), tree.calc_table())? > track.base {
            return None;
        }
    }
    Some(())
}

/// Lays out only what changed since `cold.prev`. The caller drops the observations of a
/// patch that returns `None`.
#[inline(never)]
pub(super) fn try_patch_prev_grid(
    kind: &QuestionKind,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<FragmentId> {
    let (QuestionKind::Layout(sp) | QuestionKind::Measure(sp)) = kind else {
        return None;
    };
    let pf = cold.prev?;
    let tree = ctx.tree;
    let node = ctx.node;
    let info = tree.node_info(node);
    let s = info.style;
    let kids = info.children;
    if kids.len() < 4 || kids.len() > MAX_SIMPLE_ITEMS {
        return None;
    }
    let is_dense = s.grid_container.auto_flow.packing == GridPacking::Dense;
    let calc = tree.calc_table();
    let geom = BoxGeometry::new(s, kind, calc).ok()?;
    let basis_x = geom.basis[0]?;
    let ncols = s.grid.columns.len();

    let mut col_tracks: [Track; MAX_SIMPLE_COLS] = core::array::from_fn(|_| Track::collapsed());
    let (any_auto_min_col, any_auto_col) =
        init_simple_cols(&s.grid.columns, Some(basis_x), calc, &mut col_tracks)?;
    if is_dense && any_auto_col {
        return None;
    }
    let [col_gap, row_gap] = geom.simple_gaps(s, calc)?;

    let norm = sp.normalize_for(info.deps, info.hints);
    let (prev_ok, old_size, old_bl, old_proof) = ctx.arena.with(pf, |f| {
        let ok = f.node == node
            && info.style_epoch <= f.key.1
            && f.children.len() == kids.len()
            && f.out_of_flow.is_empty()
            && f.padding == geom.padding
            && f.border == s.border
            && f.provisional == ctx.provisional
            && f.scroll.is_none()
            && f.proof != HeightProof::Unproved
            && f.overflow == border_box(f.size);
        (ok.then_some(f.key.0), f.size, f.baselines, f.proof)
    });
    let pf_sp = ctx.arena.space(prev_ok?);
    let mut relaxed_block_fixed = false;
    let mut required_fixed_h: Option<LayoutUnit> = None;
    if pf_sp != norm {
        // A flex column parent stores its Pass-2 grid fragment with
        // `fixed[1] = Some((natural_h, Definite(true)))`, then probes Pass 1 with
        // `fixed[1] = None` (or Pass 2 with the updated natural height).
        let auto_block = s.size[1] == LengthValue::Auto
            && s.min_size[1] == LengthValue::Auto
            && s.max_size[1] == LengthValue::Auto
            && !s.gap[1].reads_basis(calc)
            && s.grid.rows.is_empty()
            && s.grid_container.auto_tracks[1].is_empty()
            && matches!(geom.align[1], ContentAlign::Start | ContentAlign::Stretch);
        if !auto_block || pf_sp.fixed[1] != Some((old_size.height, Definite(true))) {
            return None;
        }
        let mut pf_cmp = pf_sp;
        pf_cmp.fixed[1] = norm.fixed[1];
        pf_cmp.available[1] = norm.available[1];
        pf_cmp.percent_basis[1] = norm.percent_basis[1];
        if pf_cmp != norm {
            return None;
        }
        match norm.fixed[1] {
            None => {}
            Some((h, Definite(true))) => required_fixed_h = Some(h),
            _ => return None,
        }
        relaxed_block_fixed = true;
    }
    let list = ctx.arena.with(pf, |f| f.children.clone());

    let mut dirty_buf = [0usize; MAX_DIRTY];
    let mut dirty_len = 0usize;
    for (i, &ch) in kids.iter().enumerate() {
        let p = list.get(i)?;
        if !cold.stands(ctx, ch, p.fragment) {
            if dirty_len == MAX_DIRTY {
                return None;
            }
            dirty_buf[dirty_len] = i;
            dirty_len += 1;
        }
    }
    if dirty_len == 0 {
        return None;
    }
    let dirty = &dirty_buf[..dirty_len];
    let rec_obs = cold.recording_obs();
    let prev_serial = if rec_obs {
        Some(cold.prev_serial(node)?)
    } else {
        None
    };

    let min_budget = ((ncols as u32).saturating_add(dirty_len as u32))
        .saturating_mul(4)
        .saturating_add(16);
    if budget.remaining < min_budget {
        return None;
    }

    let mut cells_buf = SmallBuf::<ItemCell, 64>::from_elem(ItemCell::default(), kids.len());
    let (last_item, clean_col_sample) =
        place_items_into(tree, kids, ncols, is_dense, dirty, &mut cells_buf)?;
    let cells: &[ItemCell] = &cells_buf;
    let max_row = usize::from(cells[last_item].row_end) - 1;
    let cols = &mut col_tracks[..ncols];
    verify_columns(
        ctx,
        s,
        &geom,
        kids,
        &list,
        cells,
        dirty,
        cols,
        &clean_col_sample,
        (col_gap, old_size.width),
        (any_auto_col, any_auto_min_col),
        sp.env,
        cold.leaf_memos,
    )?;

    // A changed item can leave the baseline it shared with others in its rows.
    let near = |c: &ItemCell| {
        let meets = |&d: &usize| c.row_start < cells[d].row_end && cells[d].row_start < c.row_end;
        dirty.iter().any(meets)
    };
    let shares = |k: usize| {
        let align = item_alignment(s, tree.style(kids[k]), 1).0;
        matches!(align, AlignSelf::Baseline | AlignSelf::LastBaseline)
    };
    if (0..kids.len()).any(|k| near(&cells[k]) && !dirty.contains(&k) && shares(k)) {
        return None;
    }

    let solvers = super::ItemSolvers::new(cold, s);
    let mut dirty_flags = [(false, false); MAX_DIRTY];
    for (k, &di) in dirty.iter().enumerate() {
        let cinfo = tree.node_info(kids[di]);
        dirty_flags[k] = solvers.eligible(tree, s, calc, kids[di], &cinfo)?.0;
    }

    let env = PatchEnv {
        ctx,
        sp,
        info: &info,
        s,
        geom: &geom,
        cols,
        calc,
        pf,
        solvers,
        prev_serial,
        kids,
        cells,
        dirty,
        dirty_flags: &dirty_flags[..dirty_len],
        max_row,
        last_item,
        row_gap,
        old_size,
        old_bl,
        old_proof,
        relaxed_block_fixed,
        required_fixed_h,
    };

    if relaxed_block_fixed {
        // Prove `pf`'s fixed[1] equaled the grid's natural content height (not clamped).
        let bottom_edge = i64::from(geom.edges[1].raw()) - i64::from(geom.start[1].raw());
        let mut natural_verified = false;
        for j in (0..kids.len()).rev() {
            if dirty.contains(&j) || usize::from(cells[j].row_end) != max_row + 1 {
                continue;
            }
            let jp = *list.get(j)?;
            let Some((j_rh, Some(j_ry))) = env.recover_cell_row(jp, kids[j], cells[j]) else {
                continue;
            };
            natural_verified =
                j_ry + i64::from(j_rh.raw()) + bottom_edge == i64::from(old_size.height.raw());
            break;
        }
        if !natural_verified || !rows_fit_content(&env, &list, cold, budget)? {
            return None;
        }
    }

    for &di in dirty {
        let cell = cells[di];
        let (area_x, col_w) = env.col_area_x(cell);
        let old_p = *list.get(di)?;
        let old_sp = ctx.arena.space(ctx.arena.with(old_p.fragment, |f| f.key.0));
        if old_sp.percent_basis[0].is_some_and(|w| w != col_w) {
            return None;
        }
        if let Some(next_i) = ((di + 1)..kids.len()).find(|&j| !dirty.contains(&j)) {
            let (n_ax, n_cw) = env.col_area_x(cells[next_i]);
            let np = *list.get(next_i)?;
            let (n_sp_id, n_sz) = ctx.arena.with(np.fragment, |f| (f.key.0, f.size));
            let n_sp = ctx.arena.space(n_sp_id);
            if recover_extent(tree, s, calc, kids[next_i], &n_sp, 0, None) != Some(n_cw) {
                return None;
            }
            let n_rh = env
                .recover_row_h(kids[next_i], &n_sp, n_cw)
                .unwrap_or(n_sz.height);
            let ninfo = tree.node_info(kids[next_i]);
            let exp_off = env.expected_offset(
                ninfo.style,
                ninfo.children.is_empty() && ninfo.has_leaf,
                [(n_ax, n_cw), (0, n_rh)],
                n_sz,
            )?;
            if exp_off.x != np.offset.x {
                return None;
            }
        }
        let cs = tree.style(kids[di]);
        if cs.position == Position::Static {
            let ml =
                resolve_lengths(cs.margin, [Some(col_w); 4], calc).ok()?[3].unwrap_or_default();
            if ml >= LayoutUnit::ZERO
                && (i64::from(old_p.offset.x.raw()) < area_x
                    || i64::from(old_p.offset.x.raw()) > area_x + i64::from(col_w.raw()))
            {
                return None;
            }
        }
    }

    let row_track_for = |r| geom.simple_row(s, r, calc);

    let single_sparse_row = (!is_dense
        && cells[dirty[0]].row_end == cells[dirty[0]].row_start + 1
        && dirty
            .iter()
            .all(|&di| cells[di].row_start == cells[dirty[0]].row_start))
    .then_some(usize::from(cells[dirty[0]].row_start));

    if let Some(target_row) = single_sparse_row {
        return patch_single_sparse_row(
            &env,
            target_row,
            row_track_for(target_row)?,
            list,
            cold,
            budget,
        );
    }

    patch_in_place_multi(&env, row_track_for, list, cold, budget)
}

/// Whether a row is as tall as the content of an unchanged item. Automatic rows stretch by
/// one amount, so then none did. The last few items are tried.
fn rows_fit_content(
    env: &PatchEnv<'_, '_>,
    list: &ChildList,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<bool> {
    if env.geom.align[1] != ContentAlign::Stretch {
        return Some(true);
    }
    let single =
        |&j: &usize| !env.dirty.contains(&j) && env.cells[j].row_end == env.cells[j].row_start + 1;
    for j in (0..env.kids.len()).rev().filter(single).take(4) {
        let placed = *list.get(j)?;
        let Some((height, _)) = env.recover_cell_row(placed, env.kids[j], env.cells[j]) else {
            continue;
        };
        let info = env.ctx.tree.node_info(env.kids[j]);
        let flags = env.item_eligible(env.kids[j], &info)?;
        let (content, prebuilt) =
            env.measure_natural_height(j, &info, flags, placed.fragment, cold, budget)?;
        if let Some((id, _, _)) = prebuilt {
            env.ctx.arena.release(id);
        }
        if content == height {
            return Some(true);
        }
    }
    Some(false)
}

struct PrebuiltsGuard<'a, const N: usize> {
    arena: &'a FragmentArena,
    slots: [Option<Prebuilt>; N],
}

impl<const N: usize> Drop for PrebuiltsGuard<'_, N> {
    fn drop(&mut self) {
        for slot in &mut self.slots {
            if let Some((pid, _, _)) = slot.take() {
                self.arena.release(pid);
            }
        }
    }
}

fn patch_single_sparse_row(
    env: &PatchEnv<'_, '_>,
    target_row: usize,
    tr: Track,
    mut list: ChildList,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<FragmentId> {
    let (arena, tree, kids, cells, dirty) =
        (env.ctx.arena, env.ctx.tree, env.kids, env.cells, env.dirty);
    let row_auto = tr.min == Breadth::Auto || tr.max == Breadth::Auto;
    let mut row_lo = dirty[0];
    while row_lo > 0 && usize::from(cells[row_lo - 1].row_start) == target_row {
        row_lo -= 1;
    }
    let mut row_hi = dirty[dirty.len() - 1] + 1;
    while row_hi < kids.len() && usize::from(cells[row_hi].row_start) == target_row {
        row_hi += 1;
    }
    let row_len = row_hi - row_lo;
    if row_len == 0 || row_len > MAX_SIMPLE_COLS {
        return None;
    }
    let mut old_row_h_opt: Option<LayoutUnit> = None;
    let mut row_y_opt = None;
    for j in row_lo..row_hi {
        if dirty.contains(&j) {
            continue;
        }
        let jp = *list.get(j)?;
        let Some((j_rh, ry)) = env.recover_cell_row(jp, kids[j], cells[j]) else {
            continue;
        };
        if old_row_h_opt.is_some_and(|prev_rh| prev_rh != j_rh) {
            return None;
        }
        old_row_h_opt = Some(j_rh);
        let ry = ry?;
        if row_y_opt.is_some_and(|prev_ry| prev_ry != ry) {
            return None;
        }
        row_y_opt = Some(ry);
    }
    if row_y_opt.is_none() {
        if target_row == 0 {
            row_y_opt = Some(i64::from(env.geom.start[1].raw()));
        } else if row_lo > 0 && usize::from(cells[row_lo - 1].row_start) + 1 == target_row {
            let pi = row_lo - 1;
            let (p_rh, Some(p_ry)) = env.recover_cell_row(*list.get(pi)?, kids[pi], cells[pi])?
            else {
                return None;
            };
            row_y_opt = Some(p_ry + i64::from(p_rh.raw()) + i64::from(env.row_gap.raw()));
        }
    }
    let row_y = row_y_opt?;
    if old_row_h_opt.is_none() {
        if row_hi < kids.len() && usize::from(cells[row_hi].row_start) == target_row + 1 {
            let ni = row_hi;
            let np = *list.get(ni)?;
            if let Some((_, Some(n_ry))) = env.recover_cell_row(np, kids[ni], cells[ni]) {
                let h = n_ry - row_y - i64::from(env.row_gap.raw());
                if h >= 0 {
                    old_row_h_opt = Some(unit(h));
                }
            }
        } else if target_row == env.max_row
            && target_row + 1 >= env.s.grid.rows.len()
            && (env.relaxed_block_fixed
                || (env.geom.basis[1].is_none()
                    && env.geom.limits[1][0] == LayoutUnit::ZERO
                    && env.geom.limits[1][1] == LayoutUnit::MAX))
        {
            let bottom_edge =
                i64::from(env.geom.edges[1].raw()) - i64::from(env.geom.start[1].raw());
            let h = i64::from(env.old_size.height.raw()) - bottom_edge - row_y;
            if h >= 0 {
                old_row_h_opt = Some(unit(h));
            }
        }
    }
    let old_row_h = old_row_h_opt?;

    let mut prebuilts = PrebuiltsGuard {
        arena,
        slots: [None; MAX_SIMPLE_COLS],
    };

    let mut max_dirty_contrib = LayoutUnit::ZERO;
    for (k, &di) in dirty.iter().enumerate() {
        if row_auto {
            let cinfo = tree.node_info(kids[di]);
            let (contrib_h, pb) = env.measure_natural_height(
                di,
                &cinfo,
                env.dirty_flags[k],
                list.get(di)?.fragment,
                cold,
                budget,
            )?;
            prebuilts.slots[di - row_lo] = pb;
            max_dirty_contrib = max_dirty_contrib.max(contrib_h);
        }
    }

    let new_row_h = if !row_auto {
        old_row_h
    } else if max_dirty_contrib >= old_row_h {
        tr.base.max(max_dirty_contrib)
    } else {
        let mut row_max = tr.base.max(max_dirty_contrib);
        for j in row_lo..row_hi {
            if dirty.contains(&j) {
                continue;
            }
            let cinfo = tree.node_info(kids[j]);
            let flags = env.item_eligible(kids[j], &cinfo)?;
            let (contrib_h, pb) =
                env.measure_natural_height(j, &cinfo, flags, list.get(j)?.fragment, cold, budget)?;
            prebuilts.slots[j - row_lo] = pb;
            row_max = row_max.max(contrib_h);
        }
        row_max
    };

    let dy_raw = i64::from(new_row_h.raw()) - i64::from(old_row_h.raw());
    let dy = LayoutUnit::from_raw(dy_raw as i32);
    if dy != LayoutUnit::ZERO
        && !env.relaxed_block_fixed
        && (env.geom.basis[1].is_some()
            || env.geom.limits[1][0] != LayoutUnit::ZERO
            || env.geom.limits[1][1] != LayoutUnit::MAX
            || !matches!(
                env.geom.align[1],
                ContentAlign::Start | ContentAlign::Stretch
            ))
    {
        return None;
    }
    let new_h_raw = i64::from(env.old_size.height.raw()) + dy_raw;
    if new_h_raw < 0 || new_h_raw >= i64::from(LayoutUnit::MAX.raw()) {
        return None;
    }
    let new_size = LayoutSize {
        width: env.old_size.width,
        height: LayoutUnit::from_raw(new_h_raw as i32),
    };
    if env
        .required_fixed_h
        .is_some_and(|req| req != new_size.height)
    {
        return None;
    }
    if dy < LayoutUnit::ZERO {
        for j in row_hi..kids.len() {
            let p = list.get(j)?;
            let ov_y = arena.with(p.fragment, |f| f.overflow.y);
            if i64::from(p.offset.y.raw()) + i64::from(ov_y.raw()) + dy_raw < 0 {
                return None;
            }
        }
    }

    let mut touched = 0u32;
    let mut baselines = env.old_bl;
    let count = if dy == LayoutUnit::ZERO {
        dirty.len()
    } else {
        row_len
    };
    for step in 0..count {
        let j = if dy == LayoutUnit::ZERO {
            dirty[step]
        } else {
            row_lo + step
        };
        let cinfo = tree.node_info(kids[j]);
        let flags = env.item_eligible(kids[j], &cinfo)?;
        let old_p = *list.get(j)?;
        let item = env.finalize_item(
            j,
            &cinfo,
            flags,
            (row_y, new_row_h),
            old_p.fragment,
            &mut prebuilts.slots[j - row_lo],
            &mut baselines,
            cold,
            budget,
        )?;
        if !rect_fits_in_box(item.child.overflow, item.offset, new_size) {
            arena.release(item.id);
            return None;
        }
        env.commit_child(&mut list, j, row_auto, item, cold);
        touched += 1;
    }
    drop(prebuilts);

    if dy < LayoutUnit::ZERO && !arena.holds_overflow(tree, &list, row_lo, new_size.height) {
        return None;
    }
    if dy != LayoutUnit::ZERO {
        list.shift_y_from(arena, row_hi, dy);
        if target_row < env.max_row {
            baselines.last = baselines.last.map(|v| v + dy);
        }
    }
    Some(env.finish_fragment(
        new_size,
        list,
        baselines,
        dy != LayoutUnit::ZERO,
        touched,
        cold,
        budget,
    ))
}

fn patch_in_place_multi<F: Fn(usize) -> Option<Track>>(
    env: &PatchEnv<'_, '_>,
    row_track_for: F,
    mut list: ChildList,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<FragmentId> {
    if env
        .required_fixed_h
        .is_some_and(|req| req != env.old_size.height)
    {
        return None;
    }
    let (arena, tree, kids, cells, dirty) =
        (env.ctx.arena, env.ctx.tree, env.kids, env.cells, env.dirty);
    let mut touched = 0u32;
    let mut baselines = env.old_bl;
    for (k, &di) in dirty.iter().enumerate() {
        let cell = cells[di];
        let ch = kids[di];
        let cinfo = tree.node_info(ch);
        let (_, cw) = env.col_area_x(cell);
        let old_p = *list.get(di)?;
        let (old_key, old_sz, old_bl_c) =
            arena.with(old_p.fragment, |f| (f.key, f.size, f.baselines));
        let old_sp = arena.space(old_key.0);
        // The old space gives the row's height less the margins, which an edit may have changed.
        let same_style = cinfo.style_epoch <= old_key.1;
        let from_style = || env.recover_row_h(ch, &old_sp, cw).filter(|_| same_style);
        let mut old_row_h_opt = old_sp.percent_basis[1].or_else(from_style);
        let mut area_y_opt = None;
        for (j, cj) in cells.iter().enumerate() {
            if j == di || dirty.contains(&j) || cj.row_start != cell.row_start {
                continue;
            }
            let jp = *list.get(j)?;
            let Some((j_rh, j_ry)) = env.recover_cell_row(jp, kids[j], *cj) else {
                continue;
            };
            if old_row_h_opt.is_none() && cj.row_end == cell.row_end {
                old_row_h_opt = Some(j_rh);
            }
            area_y_opt = area_y_opt.or(j_ry);
            if area_y_opt.is_some() && old_row_h_opt.is_some() {
                break;
            }
        }
        if area_y_opt.is_none() && cell.row_start == 0 {
            area_y_opt = Some(i64::from(env.geom.start[1].raw()));
        }
        let old_row_h = old_row_h_opt?;
        let area_y = area_y_opt?;

        let mut any_row_auto = false;
        let (r0, r1) = (usize::from(cell.row_start), usize::from(cell.row_end));
        for r in r0..r1 {
            let tr = row_track_for(r)?;
            any_row_auto |= tr.min == Breadth::Auto || tr.max == Breadth::Auto;
        }
        let mut pb = PrebuiltsGuard {
            arena,
            slots: [None; 1],
        };
        if any_row_auto {
            let (contrib_h, measured_pb) = env.measure_natural_height(
                di,
                &cinfo,
                env.dirty_flags[k],
                old_p.fragment,
                cold,
                budget,
            )?;
            pb.slots[0] = measured_pb;
            if contrib_h > old_row_h {
                return None;
            }
            if contrib_h < old_row_h {
                for r in r0..r1 {
                    let tr = row_track_for(r)?;
                    if tr.min != Breadth::Auto && tr.max != Breadth::Auto {
                        continue;
                    }
                    let mut r_witnessed = false;
                    for (j, cj) in cells.iter().enumerate() {
                        if j == di
                            || dirty.contains(&j)
                            || usize::from(cj.row_start) != r
                            || usize::from(cj.row_end) != r + 1
                        {
                            continue;
                        }
                        let jp = *list.get(j)?;
                        let j_sp = arena.space(arena.with(jp.fragment, |f| f.key.0));
                        let (_, j_cw) = env.col_area_x(*cj);
                        let Some(j_rh) = env.recover_row_h(kids[j], &j_sp, j_cw) else {
                            continue;
                        };
                        let jinfo = tree.node_info(kids[j]);
                        let Some(jflags) = env.item_eligible(kids[j], &jinfo) else {
                            continue;
                        };
                        if let Some((j_contrib, j_pb)) =
                            env.measure_natural_height(j, &jinfo, jflags, jp.fragment, cold, budget)
                        {
                            if let Some((jpid, _, _)) = j_pb {
                                arena.release(jpid);
                            }
                            if j_contrib >= j_rh {
                                r_witnessed = true;
                                break;
                            }
                        }
                    }
                    if !r_witnessed {
                        return None;
                    }
                }
            }
        }

        let item = env.finalize_item(
            di,
            &cinfo,
            env.dirty_flags[k],
            (area_y, old_row_h),
            old_p.fragment,
            &mut pb.slots[0],
            &mut baselines,
            cold,
            budget,
        )?;
        let child = &item.child;
        if !rect_fits_in_box(child.overflow, item.offset, env.old_size)
            || ((r0 == 0 || r1 > env.max_row)
                && (child.size.height != old_sz.height
                    || child.baselines != old_bl_c
                    || item.offset.y != old_p.offset.y))
        {
            arena.release(item.id);
            return None;
        }
        env.commit_child(&mut list, di, any_row_auto, item, cold);
        touched += 1;
    }

    Some(env.finish_fragment(env.old_size, list, baselines, false, touched, cold, budget))
}
