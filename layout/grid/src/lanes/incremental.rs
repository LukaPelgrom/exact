//! Synchronous cold-inline, O(1) tail-append, and checkpointed smooth-resize fast paths
//! for CSS Grid Level 3 Grid Lanes (`display: grid-lanes` / `inline-grid-lanes`).
use super::*;
use crate::repeat::RepeatPlan;
use crate::simple_inline::support::{check_auto_min_col, publish_childless, solve_childless_item};
use crate::simple_inline::{plain_item, ItemSolvers};
use crate::sizing::finalize_simple_tracks;
use core::cmp::Ordering;

pub(super) const MAX_FAST_LANES: usize = 64;
const MAX_FAST_ITEMS: usize = 16_384;
const MAX_APPEND_BATCH: usize = 32;

struct LanesParams<'a> {
    node: NodeKey,
    info: &'a NodeInfo<'a>,
    space: &'a ConstraintSpace,
    geom: BoxGeometry,
    grid_axis: usize,
    /// How many tracks the container's own style lists.
    explicit: usize,
    tracks: SmallBuf<Track, 8>,
    equal_tracks: bool,
    /// Whether an item too wide for its lanes would widen them.
    automatic_minimum: bool,
    /// Whether an `auto-fit` track without an item would collapse.
    fit: bool,
    grid_inner: LayoutUnit,
    shape: LanesShape,
    solvers: ItemSolvers,
}

impl LanesParams<'_> {
    /// The lane an item names, if any, and how many it spans. `None` if it reaches past
    /// the tracks, which adds some.
    #[inline]
    fn lanes(&self, cs: &BoxStyle) -> Option<(Option<usize>, usize)> {
        let (start, span) = placement(cs.grid_item.placement[self.grid_axis], self.explicit as i64);
        let lanes = self.tracks.len() as i64;
        let inside = start.unwrap_or(0) >= 0 && span <= lanes - start.unwrap_or(0);
        (inside && !(self.fit && start.is_some()))
            .then_some((start.map(|lane| lane as usize), span as usize))
    }

    #[inline]
    fn area(&self, lane: usize, span: usize) -> (i64, LayoutUnit) {
        let last = &self.tracks[lane + span - 1];
        let start = self.tracks[lane].start;
        (start, unit(last.start - start + i64::from(last.base.raw())))
    }

    /// Whether the item leaves the tracks as they are, wherever the lanes could put it.
    fn fits(
        &self,
        node: NodeKey,
        at: &LanePlace,
        tree: &dyn LayoutTree,
        cold: &mut ColdContext<'_>,
    ) -> bool {
        if !self.automatic_minimum {
            return true;
        }
        let starts = if at.explicit || self.equal_tracks {
            at.lane..at.lane + 1
        } else {
            0..self.tracks.len() - at.span + 1
        };
        let (gap, env) = (self.shape.grid_gap, self.space.env);
        starts.into_iter().all(|lane| {
            let end = lane + at.span;
            check_auto_min_col(
                tree,
                node,
                lane,
                end,
                &self.tracks,
                gap,
                env,
                cold.leaf_memos,
                0,
            )
            .is_some()
        })
    }

    fn pick(&self, lanes: &LaneState, cs: &BoxStyle) -> Option<LanePlace> {
        let (explicit, span) = self.lanes(cs)?;
        Some(lanes.pick(explicit, span, self.shape.tolerance))
    }
}

/// The tracks of `grid_axis` where the container's size alone gives them theirs, unless an
/// item's automatic minimum is larger.
fn definite_tracks(
    s: &BoxStyle,
    geom: &BoxGeometry,
    grid_axis: usize,
    repeat: &RepeatPlan,
    calc: &CalcTable,
) -> Option<(SmallBuf<Track, 8>, LayoutUnit, LayoutUnit)> {
    let basis = geom.basis[grid_axis]?;
    let fixed = [&s.grid.columns, &s.grid.rows][grid_axis];
    let auto_repeat = s.grid_container.auto_repeat[grid_axis].as_ref();
    let explicit = repeat.count(fixed.len());
    let count = explicit.max(1);
    if count > MAX_FAST_LANES {
        return None;
    }
    let gap = resolve_length(s.gap[grid_axis], Some(basis), calc)
        .ok()?
        .unwrap_or(ZERO)
        .max(ZERO);
    let mut tracks = SmallBuf::<Track, 8>::from_elem(Track::collapsed(), count);
    for (idx, slot) in tracks.iter_mut().enumerate() {
        let spec = repeat.track(idx as i64, fixed, auto_repeat);
        let implicit = &s.grid_container.auto_tracks[grid_axis];
        let (track, _) =
            Track::new(idx as i64, (explicit, spec), implicit, Some(basis), calc).ok()?;
        match (track.min, track.max) {
            (Breadth::Fixed(_), Breadth::Fixed(_) | Breadth::Flex(_)) => {}
            (Breadth::Auto, Breadth::Flex(_)) if grid_axis == 0 => {}
            _ => return None,
        }
        *slot = track;
    }
    let inner = finalize_simple_tracks(&mut tracks, gap, geom, grid_axis);
    Some((tracks, gap, inner))
}

#[inline]
fn record_matches(
    rec: &LanesRecord,
    pf: FragmentId,
    p: &LanesParams<'_>,
    arena: &FragmentArena,
) -> bool {
    if rec.fragment != pf
        || rec.shape != p.shape
        || !rec.tracks.iter().copied().eq(track_areas(&p.tracks))
        // The record says that the items stay inside the box, which has to be as wide.
        || arena.with(pf, |f| f.size.width) > p.grid_inner + p.geom.edges[0]
    {
        return false;
    }
    let norm = p.space.normalize_for(p.info.deps, p.info.hints);
    arena.space(rec.space) == norm
}

struct SolvedChild {
    id: FragmentId,
    child: ChildSummary,
    outer_stack: i64,
    offset: LayoutPoint,
    /// The item's block start, before a relative offset.
    top: i64,
    child_run: u64,
    /// Its width is fitted to its content, which its layout does not show.
    fitted: bool,
    contained: bool,
}

#[allow(clippy::too_many_arguments)]
fn solve_lanes_child(
    p: &LanesParams<'_>,
    ch: NodeKey,
    at: &LanePlace,
    child_prev: Option<FragmentId>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<SolvedChild> {
    let tree = ctx.tree;
    let calc = tree.calc_table();
    let s = p.info.style;
    let cinfo = tree.node_info(ch);
    let cs = cinfo.style;
    if !plain_item(&cinfo) || cs.uses_intrinsic_keyword(0) || cs.has_intrinsic_bounds(1) {
        return None;
    }
    let (has_kids, is_leaf) = p.solvers.supports(tree, ch, &cinfo)?;
    if !p.fits(ch, at, tree, cold) {
        return None;
    }
    let mut item_geom = lanes_item_geometry(
        (&p.geom, s),
        (cs, cinfo.has_leaf),
        p.grid_axis,
        p.area(at.lane, at.span),
        at.stack_pos,
        calc,
    )
    .ok()?;
    // The next item bounds the space an item can align in or stretch to, and a row's
    // items share its baseline.
    let stack = 1 - p.grid_axis;
    if matches!(
        item_geom.align[p.grid_axis],
        AlignSelf::Baseline | AlignSelf::LastBaseline
    ) || matches!(
        item_alignment(s, cs, stack).0,
        AlignSelf::End | AlignSelf::FlexEnd | AlignSelf::Center | AlignSelf::Stretch
    ) || item_geom.margin[stack].contains(&None)
    {
        return None;
    }
    let fitted = item_geom.fit_inline;
    let (cid, child_run, child) = if has_kids {
        if fitted {
            return None;
        }
        let (cid, run, _) =
            cold.layout_child(ctx, (ch, &cinfo), item_geom.space, None, child_prev, budget)?;
        (cid, run, ctx.arena.read_child(cid, cs)?)
    } else {
        let solved = solve_childless_item(tree, ch, cs, &mut item_geom, is_leaf, cold.leaf_memos)?;
        publish_childless(ctx.arena, cold, (ch, &cinfo), &item_geom.space, solved)
    };
    let axis = p.grid_axis;
    let extent = [child.size.width, child.size.height];
    let [before, after] = item_geom.margin[stack].map(|m| i64::from(m.unwrap_or_default().raw()));
    let mut flow = item_geom.origin;
    flow[axis] = item_geom.offset(axis, extent[axis]);
    flow[stack] += before;
    let mut relative = LayoutPoint::default();
    if cs.position == Position::Relative {
        let mut area = item_geom.size.map(Some);
        area[stack] = p.geom.definite(stack);
        let Ok(moved) = relative_offset(cs.inset, area, Writing::default(), calc) else {
            ctx.arena.release(cid);
            return None;
        };
        relative = moved;
    }
    let offset = LayoutPoint {
        x: unit(flow[0]) + relative.x,
        y: unit(flow[1]) + relative.y,
    };
    let width = p.grid_inner + p.geom.edges[0];
    let margin = item_geom.margin[1];
    let contained = axis == 0
        && p.geom.block_holds_content()
        && stays_inside(child.size, child.overflow, offset, relative, margin, width);
    Some(SolvedChild {
        id: cid,
        child,
        outer_stack: before + i64::from(extent[stack].raw()) + after,
        offset,
        top: flow[1],
        child_run,
        fitted,
        contained,
    })
}

#[inline]
fn record_child_obs(
    p: &LanesParams<'_>,
    my_serial: u64,
    ch: NodeKey,
    solved: &SolvedChild,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
) {
    if cold.recording_obs() {
        let solver = ctx.tree.style(ch).display.child_solver();
        let obs = ColdObs::layout(
            ctx.arena,
            (p.node, Solver::Grid, my_serial),
            (ch, solver, solved.child_run),
            solved.id,
        );
        // An edit inside the item can change the width fitted to it, or make its minimum too
        // wide for its lanes, at the size it had.
        let ineligible = p.automatic_minimum || solved.fitted;
        cold.record_obs(ColdObs { ineligible, ..obs });
    }
}

/// The items laid out so far, in a layout that starts empty or from a record.
struct LanesRun {
    list: ChildList,
    state: LaneState,
    items: LaneItemList,
    checkpoints: Vec<Rc<LaneCheckpoint>>,
    contained: bool,
    overflow: LayoutRect,
    proved: bool,
    serial: u64,
}

impl LanesRun {
    /// The items of the previous fragment `pf`, with the lanes as they end.
    fn resume(
        p: &LanesParams<'_>,
        pf: FragmentId,
        rec: &LanesRecord,
        ctx: &StepContext<'_>,
        cold: &ColdContext<'_>,
    ) -> Option<Self> {
        let serial = if cold.recording_obs() {
            cold.prev_serial(p.node)?
        } else {
            0
        };
        let (list, overflow, proof) = ctx
            .arena
            .with(pf, |f| (f.children.clone(), f.overflow, f.proof));
        (list.len() == rec.items.len()).then(|| Self {
            list,
            state: LaneState::resume(&rec.tail),
            items: rec.items.clone(),
            checkpoints: rec.checkpoints.clone(),
            contained: rec.overflow_contained && p.geom.block_holds_content(),
            overflow,
            proved: proof != HeightProof::Unproved,
            serial,
        })
    }

    /// Counts an item just laid out, whose fragment the caller lists.
    fn include(
        &mut self,
        p: &LanesParams<'_>,
        (ch, at): (NodeKey, &LanePlace),
        solved: &SolvedChild,
        ctx: &StepContext<'_>,
        cold: &mut ColdContext<'_>,
    ) -> PlacedChild {
        self.state.place(at, solved.outer_stack, p.shape.stack_gap);
        self.proved &= solved.child.proof != HeightProof::Unproved;
        record_child_obs(p, self.serial, ch, solved, ctx, cold);
        PlacedChild {
            offset: solved.offset,
            fragment: solved.id,
        }
    }

    /// Lays out the items from `first` on after those it has.
    fn extend(
        &mut self,
        p: &LanesParams<'_>,
        first: usize,
        ctx: &StepContext<'_>,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<()> {
        let kids = &p.info.children[first..];
        let needed = (kids.len() as u32).saturating_mul(3).saturating_add(4);
        if budget.remaining < needed {
            cold.mark_transient_decline();
            return None;
        }
        let mut rows = [usize::MAX, 0];
        for (i, &ch) in (first..).zip(kids) {
            if p.grid_axis == 0 && i % LANE_CHECKPOINT_STRIDE == 0 {
                self.checkpoints.push(self.state.checkpoint(i));
            }
            let at = p.pick(&self.state, ctx.tree.style(ch))?;
            let prev = cold
                .prev
                .and_then(|pf| ctx.arena.prev_child_at(pf, i, ch))
                .map(|(id, _)| id);
            let solved = solve_lanes_child(p, ch, &at, prev, ctx, cold, budget)?;
            let placed = self.include(p, (ch, &at), &solved, ctx, cold);
            if p.grid_axis == 0 {
                self.state.include_lines(solved.child.baselines, solved.top);
                self.items.push(at.record(solved.outer_stack));
            } else {
                // Row lanes export the first item of their first row and of their last.
                let line = |last| {
                    let own = solved.child.baselines.for_alignment(last);
                    Some(unit(solved.top) + own.unwrap_or(solved.child.size.height))
                };
                if at.lane < rows[0] {
                    rows[0] = at.lane;
                    self.state.baselines.first = line(false);
                }
                if at.lane + at.span > rows[1] {
                    rows[1] = at.lane + at.span;
                    self.state.baselines.last = line(true);
                }
            }
            self.contained &= solved.contained;
            self.overflow = union(self.overflow, solved.child.overflow, solved.offset);
            self.list.push_retained(ctx.arena, placed);
        }
        budget.charge(needed);
        #[cfg(debug_assertions)]
        {
            budget.layout_work.child_questions += kids.len() as u32;
        }
        Some(())
    }

    fn finish(
        self,
        p: &LanesParams<'_>,
        ctx: &StepContext<'_>,
        cold: &mut ColdContext<'_>,
    ) -> FragmentId {
        let stack_axis = 1 - p.grid_axis;
        let [smin, smax] = p.geom.limits[stack_axis];
        let mut inner = [p.grid_inner; 2];
        inner[stack_axis] = p.geom.basis[stack_axis].unwrap_or_else(|| {
            let content = self.state.content(p.shape.stack_gap);
            content.max(smin).min(smax)
        });
        let size = LayoutSize {
            width: inner[0] + p.geom.edges[0],
            height: inner[1] + p.geom.edges[1],
        };
        let overflow = if self.contained {
            border_box(size)
        } else {
            union(border_box(size), self.overflow, LayoutPoint::default())
        };
        let proof = p.geom.height_proof(inner[1], self.proved, true);
        let frag = Fragment {
            node: p.node,
            size,
            children: self.list,
            baselines: self.state.baselines,
            padding: p.geom.padding,
            border: p.info.style.border,
            overflow,
            proof,
            provisional: ctx.provisional,
            ..Default::default()
        };
        let id = ctx.arena.insert_box(ctx.key, p.space, p.info, frag);
        if p.grid_axis == 0 {
            let rec = LanesRecord {
                fragment: id,
                space: ctx.arena.with(id, |f| f.key.0),
                shape: p.shape.clone(),
                tracks: track_areas(&p.tracks).collect(),
                checkpoints: self.checkpoints,
                overflow_contained: self.contained,
                tail: self.state.checkpoint(self.items.len()),
                items: self.items,
            };
            ctx.arena.set_lanes_record(p.node, Some(Rc::new(rec)));
        }
        if cold.recording_obs() {
            cold.set_last_serial(self.serial);
            if p.grid_axis == 0 {
                cold.record_bookmark(p.node, id, self.serial);
            }
        }
        id
    }
}

/// The range that holds each changed child of `list`, empty and past its end if none did,
/// and whether every child in the range counts as changed.
fn changed_range(
    p: &LanesParams<'_>,
    pf: FragmentId,
    list: &ChildList,
    ctx: &StepContext<'_>,
    cold: &ColdContext<'_>,
) -> (usize, usize, bool) {
    if let Some((first, end)) = cold.bookmark_dirty(p.node, pf) {
        return (first, end, true);
    }
    let mut range = (usize::MAX, 0, false);
    for (i, (&ch, placed)) in p.info.children.iter().zip(list.iter()).enumerate() {
        if !cold.stands(ctx, ch, placed.fragment) {
            range = (range.0.min(i), i + 1, false);
        }
    }
    range
}

/// Splice any short-circuited overlay fragments in `0..limit` whose indices are outside
/// `skip_lo..skip_hi`. Returns `false` if any overlay does not match expected geometry.
fn splice_overlays(
    node: NodeKey,
    pf: FragmentId,
    kids: &[NodeKey],
    limit: usize,
    skip_lo: usize,
    skip_hi: usize,
    list: &mut ChildList,
    ctx: &StepContext<'_>,
    cold: &ColdContext<'_>,
) -> bool {
    let Some(overlays) = cold.bookmark_overlays(node, pf) else {
        return true;
    };
    for &idx in overlays {
        if idx >= limit || (idx >= skip_lo && idx < skip_hi) {
            continue;
        }
        let Some(&old_placed) = list.get(idx) else {
            return false;
        };
        let ch = kids[idx];
        let Some(new_fid) = cold.patched_fragment(ch) else {
            return false;
        };
        if new_fid != old_placed.fragment {
            let (old_sz, new_sz) = (
                ctx.arena.with(old_placed.fragment, |f| f.size),
                ctx.arena.with(new_fid, |f| f.size),
            );
            if old_sz != new_sz {
                return false;
            }
            list.replace(
                ctx.arena,
                idx,
                PlacedChild {
                    fragment: new_fid,
                    ..old_placed
                },
            );
        }
    }
    true
}

/// Fast Path A: O(1) tail append (`N -> N + delta`, `delta <= 32`) using the persistent
/// chunk-shared lists of the previous fragment and its record.
fn try_append_grid_lanes(
    p: &LanesParams<'_>,
    pf: FragmentId,
    rec: &LanesRecord,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<FragmentId> {
    let kids = p.info.children;
    let prev_len = rec.items.len();
    if prev_len == 0 || kids.len() - prev_len > MAX_APPEND_BATCH {
        return None;
    }
    let mut run = LanesRun::resume(p, pf, rec, ctx, cold)?;
    if changed_range(p, pf, &run.list, ctx, cold).0 < prev_len {
        return None;
    }
    run.list = run.list.prefix(ctx.arena, prev_len);
    if !splice_overlays(
        p.node,
        pf,
        kids,
        prev_len,
        prev_len,
        prev_len,
        &mut run.list,
        ctx,
        cold,
    ) {
        return None;
    }
    run.extend(p, prev_len, ctx, cold, budget)?;
    Some(run.finish(p, ctx, cold))
}

/// Counts the lines of an item that keeps the layout it had.
fn include_placed(lanes: &mut LaneState, placed: &PlacedChild, arena: &FragmentArena) {
    let lines = arena.with(placed.fragment, |f| f.baselines);
    lanes.include_lines(lines, i64::from(placed.offset.y.raw()));
}

/// Fast Path B: Checkpointed smooth box resize (`N == prev_len`).
/// Jumps in O(1) to checkpoint `first_dirty / 32`, re-lays out ONLY dirty items (and any
/// item whose track span width changed on unequal tracks), re-packs clean items in pure
/// integer arithmetic with zero child relayout, and early-stops on exact lane convergence.
fn try_patch_grid_lanes(
    p: &LanesParams<'_>,
    pf: FragmentId,
    rec: &LanesRecord,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<FragmentId> {
    let kids = p.info.children;
    let n = kids.len();
    if n == 0 || rec.checkpoints.is_empty() {
        return None;
    }
    let mut run = LanesRun::resume(p, pf, rec, ctx, cold).filter(|run| run.contained)?;
    let (first_dirty, end_dirty, all_dirty) = changed_range(p, pf, &run.list, ctx, cold);
    // Pure overlay-only turn (no item changed outer geometry): splice overlays in O(|overlays|).
    if first_dirty >= n {
        if !splice_overlays(p.node, pf, kids, n, n, n, &mut run.list, ctx, cold) {
            return None;
        }
        budget.charge(2);
        return Some(run.finish(p, ctx, cold));
    }

    let first_dirty = first_dirty.min(n);
    let end_dirty = end_dirty.min(n);
    let dirty_count = end_dirty.saturating_sub(first_dirty);
    let min_budget = (dirty_count as u32).saturating_mul(3).saturating_add(4);
    if budget.remaining < min_budget {
        cold.mark_transient_decline();
        return None;
    }

    if !splice_overlays(
        p.node,
        pf,
        kids,
        n,
        first_dirty,
        end_dirty,
        &mut run.list,
        ctx,
        cold,
    ) {
        return None;
    }

    // O(1) jump to the checkpoint immediately preceding `first_dirty`.
    let cp_idx = (first_dirty / LANE_CHECKPOINT_STRIDE).min(rec.checkpoints.len() - 1);
    let cp = &rec.checkpoints[cp_idx];
    run.state = LaneState::resume(cp);
    for j in cp.item_idx..first_dirty {
        let old = rec.items.get(j)?;
        let (explicit, span) = p.lanes(ctx.tree.style(kids[j]))?;
        let at = LanePlace {
            lane: old.start_lane as usize,
            span,
            explicit: explicit.is_some(),
            stack_pos: i64::from(old.stack_start),
        };
        let outer_stack = i64::from(old.outer_stack);
        run.state.place(&at, outer_stack, p.shape.stack_gap);
        include_placed(&mut run.state, run.list.get(j)?, ctx.arena);
    }

    let mut resolved_count = 0u32;
    let width = p.grid_inner + p.geom.edges[0];

    for i in first_dirty..n {
        if i % LANE_CHECKPOINT_STRIDE == 0 {
            let slot = i / LANE_CHECKPOINT_STRIDE;
            if i >= end_dirty && run.state.is_at(&rec.checkpoints[slot]) {
                run.state = LaneState::resume(&rec.tail);
                break;
            }
            run.checkpoints[slot] = run.state.checkpoint(i);
        }

        let ch = kids[i];
        let cs = ctx.tree.style(ch);
        let at = p.pick(&run.state, cs)?;
        let old_rec = rec.items.get(i)?;
        let old_placed = *run.list.get(i)?;
        let in_dirty = i < end_dirty && (all_dirty || !cold.stands(ctx, ch, old_placed.fragment));
        let old_lane = old_rec.start_lane as usize;
        let old_span = old_rec.span as usize;
        let same_width = at.span == old_span
            && (p.equal_tracks || p.area(at.lane, at.span).1 == p.area(old_lane, old_span).1);

        if !in_dirty && same_width {
            // Pure integer waterfall re-pack — zero child relayout even across lane flips!
            let dx = p.tracks[at.lane].start - p.tracks[old_lane].start;
            let dy = at.stack_pos - i64::from(old_rec.stack_start);
            if dx != 0 || dy != 0 {
                let new_off = LayoutPoint {
                    x: unit(i64::from(old_placed.offset.x.raw()) + dx),
                    y: unit(i64::from(old_placed.offset.y.raw()) + dy),
                };
                // An item wider than its lane can stay inside the box in one lane only.
                let end = new_off.x + ctx.arena.with(old_placed.fragment, |f| f.size.width);
                if new_off.x < ZERO || end > width {
                    return None;
                }
                run.list.replace(
                    ctx.arena,
                    i,
                    PlacedChild {
                        offset: new_off,
                        fragment: old_placed.fragment,
                    },
                );
            }
            let outer_stack = i64::from(old_rec.outer_stack);
            run.state.place(&at, outer_stack, p.shape.stack_gap);
            include_placed(&mut run.state, run.list.get(i)?, ctx.arena);
            run.items.set(i, at.record(outer_stack));
        } else {
            if budget.remaining < 4 {
                cold.mark_transient_decline();
                return None;
            }
            let solved =
                solve_lanes_child(p, ch, &at, Some(old_placed.fragment), ctx, cold, budget)?;
            if !solved.contained {
                ctx.arena.release(solved.id);
                return None;
            }
            let placed = run.include(p, (ch, &at), &solved, ctx, cold);
            run.state.include_lines(solved.child.baselines, solved.top);
            run.list.replace(ctx.arena, i, placed);
            ctx.arena.release(solved.id);
            run.items.set(i, at.record(solved.outer_stack));
            resolved_count = resolved_count.saturating_add(1);
        }
    }

    let charge = resolved_count.saturating_mul(3).saturating_add(2);
    budget.charge(charge);
    #[cfg(debug_assertions)]
    {
        budget.layout_work.child_questions += resolved_count;
    }
    Some(run.finish(p, ctx, cold))
}

/// Fast Path C: Synchronous cold inline Grid Lanes pass (column or row lanes with definite
/// tracks), populating `LanesRecord` + sparse checkpoints + `Bookmark` for future O(1) turns.
fn solve_cold_grid_lanes(
    p: &LanesParams<'_>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<FragmentId> {
    // Only column lanes keep a record.
    let recorded = if p.grid_axis == 0 {
        p.info.children.len()
    } else {
        0
    };
    let mut run = LanesRun {
        list: ChildList::with_hint(p.info.children.len()),
        state: LaneState::empty(p.tracks.len()),
        items: LaneItemList::with_capacity(recorded),
        checkpoints: Vec::with_capacity(recorded.div_ceil(LANE_CHECKPOINT_STRIDE)),
        contained: p.grid_axis == 0 && p.geom.block_holds_content(),
        overflow: LayoutRect::default(),
        proved: true,
        serial: cold.alloc_serial(),
    };
    run.extend(p, 0, ctx, cold, budget)?;
    Some(run.finish(p, ctx, cold))
}

/// The cold path of a grid-lanes container. The caller has admitted its question.
#[inline(never)]
pub(crate) fn try_answer_cold_grid_lanes(
    kind: &QuestionKind,
    sp: &ConstraintSpace,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<Result<FrameAnswer, LayoutRefusal>> {
    let tree = ctx.tree;
    let node = ctx.node;
    let info = tree.node_info(node);
    let s = info.style;
    if !s.display.is_grid_lanes()
        || s.writing != Writing::default()
        || s.aspect_ratio.is_some()
        || s.is_scroll_container()
        || s.block.is_some()
        || s.uses_intrinsic_keyword(0)
        || intrinsic_row_bounds(s, kind) != [false; 2]
        || info.has_text
        || info.has_leaf
        || tree.text_style(node).properties.is_some()
        || info.children.len() > MAX_FAST_ITEMS
    {
        return None;
    }
    let calc = tree.calc_table();
    let geom = BoxGeometry::new(s, kind, calc).ok()?;
    let grid_axis = grid_axis_for(s);
    let stack_axis = 1 - grid_axis;
    let mut repeat = RepeatPlan::default();
    if s.grid_container.auto_repeat[grid_axis].is_some() {
        let mut done = false;
        for _ in 0..8 {
            if repeat.step(s, grid_axis, &geom, calc).ok()? {
                done = true;
                break;
            }
        }
        if !done {
            return None;
        }
    }
    let (tracks, grid_gap, grid_inner) = definite_tracks(s, &geom, grid_axis, &repeat, calc)?;
    let fit = s.grid_container.auto_repeat[grid_axis]
        .as_ref()
        .is_some_and(|repeat| repeat.fit);
    let aligned = geom.basis[stack_axis].is_some()
        && !matches!(
            geom.align[stack_axis],
            ContentAlign::Start | ContentAlign::Stretch | ContentAlign::Between
        );
    if aligned || fit && info.children.len() < tracks.len() {
        return None;
    }
    let basis = geom.basis[stack_axis];
    let (stack_gap, tolerance) =
        stacking(s, tree.text_style(node), stack_axis, basis, calc).ok()?;
    let params = LanesParams {
        node,
        info: &info,
        space: sp,
        grid_axis,
        explicit: repeat.count([&s.grid.columns, &s.grid.rows][grid_axis].len()),
        equal_tracks: tracks
            .iter()
            .all(|t| t.base == tracks[0].base && t.min == tracks[0].min),
        automatic_minimum: tracks.iter().any(|t| t.min == Breadth::Auto),
        fit,
        shape: lanes_shape(&geom, s, grid_axis, [grid_gap, stack_gap], tolerance),
        tracks,
        geom,
        grid_inner,
        solvers: ItemSolvers::new(cold, s),
    };

    if let Some(pf) = cold.prev.filter(|_| grid_axis == 0) {
        let rec = ctx.arena.lanes_record(node);
        if let Some(rec) = rec.filter(|rec| record_matches(rec, pf, &params, ctx.arena)) {
            let mark = cold.obs_mark();
            let edited = match info.children.len().cmp(&rec.items.len()) {
                Ordering::Greater => try_append_grid_lanes(&params, pf, &rec, ctx, cold, budget),
                Ordering::Equal => try_patch_grid_lanes(&params, pf, &rec, ctx, cold, budget),
                Ordering::Less => None,
            };
            if let Some(id) = edited {
                return Some(Ok(FrameAnswer::Layout(id)));
            }
            cold.truncate_obs(mark);
        }
    }

    let id = solve_cold_grid_lanes(&params, ctx, cold, budget)?;
    Some(Ok(FrameAnswer::Layout(id)))
}
