//! Synchronous cold inline fast path for plain horizontal block containers whose
//! children are static empty blocks, `natural_block_is_final()` measured leaves,
//! nested simple blocks, or cold-inline flex/grid containers (up to bounded depth).
mod abs;
mod intrinsic;
mod patch;
use super::content_alignment;
use super::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;
use patch::try_patch_prev_block;

const MAX_BLOCK_INLINE_DEPTH: u8 = 12;

#[inline]
pub(super) fn zero_gutter_overflow(s: &BoxStyle) -> bool {
    s.gutter_extent(0) == Z && s.gutter_extent(1) == Z
}

#[inline]
fn reusable_child_style_ok(cs: &BoxStyle, info: &NodeInfo<'_>) -> bool {
    matches!(cs.position, Position::Static | Position::Relative)
        && plain_placement(cs)
        && cs.block.is_none()
        && !info.has_text
        && info.deps.nan_lengths == 0
        && matches!(
            cs.display,
            Display::Block | Display::Flex | Display::Grid | Display::GridLanes
        )
}

fn is_simple_block(tree: &dyn LayoutTree, node: NodeKey, info: &NodeInfo<'_>) -> bool {
    let s = info.style;
    (s.display == Display::Block
        || (s.display == Display::Inline
            && matches!(s.position, Position::Absolute | Position::Fixed)))
        && s.writing == Writing::default()
        && info.deps.viewport == 0
        && s.aspect_ratio.is_none()
        && s.block.is_none()
        && !s.uses_intrinsic_keyword(0)
        && zero_gutter_overflow(s)
        && plain_justify_items(s)
        && !content_alignment::Alignment::new(s).is_active()
        && !info.has_text
        && !info.has_leaf
        && tree.text_style(node).properties.is_none()
}

#[inline]
fn simple_child_ok(
    tree: &dyn LayoutTree,
    ch: NodeKey,
    info: &NodeInfo<'_>,
    depth: u8,
    cold: &mut ColdContext<'_>,
) -> bool {
    let cs = info.style;
    if !reusable_child_style_ok(cs, info) || cs.uses_intrinsic_keyword(0) {
        return false;
    }
    let supported = match cs.display {
        Display::Block => {
            if cs.aspect_ratio.is_some()
                || !zero_gutter_overflow(cs)
                || tree.text_style(ch).properties.is_some()
            {
                return false;
            }
            if !info.children.is_empty() {
                return depth < MAX_BLOCK_INLINE_DEPTH
                    && !info.has_leaf
                    && plain_justify_items(cs)
                    && !content_alignment::Alignment::new(cs).is_active();
            }
            return !info.has_leaf
                || cold.has_builtin_leaf()
                    && !cs.leaf_sizing.is_replaced()
                    && !matches!(cs.leaf_sizing, LeafSizing::Block { .. })
                    && tree
                        .leaf_source(ch)
                        .flatten()
                        .is_some_and(|src| src.natural_block_is_final());
        }
        Display::Flex => zero_gutter_overflow(cs) && cold.has_builtin(Solver::Flex),
        Display::Grid | Display::GridLanes => {
            non_scrolling_overflow(cs) && cold.has_builtin(Solver::Grid)
        }
        _ => false,
    };
    supported
        && depth < MAX_BLOCK_INLINE_DEPTH
        && !info.has_leaf
        && !info.children.is_empty()
        && cs.aspect_ratio.is_none()
}

#[inline]
pub(crate) fn try_answer_cold_block(
    kind: &QuestionKind,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<Result<FrameAnswer, LayoutRefusal>> {
    if ctx.provisional.is_some() || !cold.has_builtin(Solver::Block) {
        return None;
    }
    if let QuestionKind::Intrinsic(inp) = kind {
        if cold.recording_obs() {
            return None;
        }
        let sizes =
            intrinsic::try_answer_cold_block_intrinsic(ctx.node, inp, ctx, cold, budget, 0)?;
        return Some(Ok(FrameAnswer::Intrinsic(sizes)));
    }
    if cold.is_declined(ctx.node) {
        return None;
    }
    let (QuestionKind::Layout(sp) | QuestionKind::Measure(sp)) = kind else {
        return None;
    };
    if is_short(cold, budget, 0) {
        return None;
    }
    let node = (ctx.node, &ctx.tree.node_info(ctx.node));
    let id = try_answer_cold_block_inner(node, sp, ctx.key, ctx, cold, budget, 0)?;
    Some(Ok(FrameAnswer::Layout(id)))
}

/// Whether the budget left is too small to begin a block at `depth`.
#[inline]
fn is_short(cold: &mut ColdContext<'_>, budget: &Budget, depth: u8) -> bool {
    let short = cold.prev.is_none() && budget.remaining < (u32::from(depth) + 1) * 7;
    if short {
        cold.mark_transient_decline();
    }
    short
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn try_answer_cold_block_inner(
    (node, info): (NodeKey, &NodeInfo<'_>),
    sp: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<FragmentId> {
    if is_short(cold, budget, depth) {
        return None;
    }
    if sp.fragmentainer.is_some()
        || sp.incoming_break.is_some()
        || sp.exclusions.is_some()
        || sp.clearance_floor.is_some()
        || sp.writing != Writing::default()
    {
        return None;
    }
    let tree = ctx.tree;
    let s = info.style;
    // A parent has asked `simple_child_ok` of its child, and depends on what it depends on.
    let simple = || is_simple_block(tree, node, info);
    debug_assert!(depth == 0 || simple());
    // A patched port can resume its own rows even when the parent kept an older placement.
    if depth == 0 && !simple() || s.is_scroll_container() && cold.has_patched(node) {
        return None;
    }
    let shrink_to_fit = s.position == Position::Static
        && sp.fixed[0].is_none()
        && sp.available[0] == Available::MaxContent
        && s.size[0] == LengthValue::Auto
        && info.deps.percentage[0] == 0
        && info.deps.calc[0] == 0;
    if s.position == Position::Static
        && sp.fixed[0].is_none()
        && !matches!(sp.available[0], Available::Definite(_))
        && s.size[0] == LengthValue::Auto
        && !shrink_to_fit
    {
        return None;
    }
    let kids = info.children;
    if kids.is_empty() {
        return None;
    }
    let calc = tree.calc_table();
    if let Some(pf) = cold.prev {
        if kids.len() >= 16 {
            let obs_mark = cold.obs_mark();
            let patched = try_patch_prev_block(node, sp, key, info, pf, ctx, cold, budget, depth);
            if patched.is_some() {
                return patched;
            }
            cold.truncate_obs(obs_mark);
        }
    }
    let needed = (kids.len() as u32).saturating_mul(3).saturating_add(4);
    if budget.remaining < needed {
        cold.mark_transient_decline();
        return None;
    }
    let prev = cold.prev;
    // Both walks read the first child from here, and most blocks have no other.
    let first = tree.node_info(kids[0]);
    let mut visible_kids = 0usize;
    let mut abs_kids = 0usize;
    let mut all_simple = true;
    for (i, &ch) in kids.iter().enumerate() {
        let other;
        let cinfo = if i == 0 {
            &first
        } else {
            other = tree.node_info(ch);
            &other
        };
        let cs = cinfo.style;
        if cs.display == Display::None {
            continue;
        }
        if cs.position == Position::Absolute {
            if cs.hypothetical_inline {
                return None;
            }
            abs_kids += 1;
            continue;
        }
        if !simple_child_ok(tree, ch, cinfo, depth, cold) {
            if prev.is_none() || !reusable_child_style_ok(cs, cinfo) {
                return None;
            }
            all_simple = false;
        }
        visible_kids += 1;
    }
    if abs_kids > 0 && s.position == Position::Static {
        return None;
    }
    let total_kids = visible_kids + abs_kids;
    let mut metrics = Metrics::new(s, sp, calc).ok()?;
    let mut shrink_intrinsics = [None; 8];
    if metrics.size[0].is_none() || metrics.grows[0] {
        if !shrink_to_fit || metrics.grows[0] || prev.is_some() {
            return None;
        }
        if !cold.recording_obs() {
            let inp = IntrinsicInput {
                writing: Writing::default(),
                epoch: info.epoch,
                env: sp.env,
                percent_basis: sp.percent_basis,
                max_content_only: true,
                ..Default::default()
            };
            let sz =
                intrinsic::try_answer_cold_block_intrinsic(node, &inp, ctx, cold, budget, depth)?;
            metrics.size[0] = Some(sz.max_content);
            metrics.definite[0] = false;
        } else {
            if visible_kids > shrink_intrinsics.len() {
                return None;
            }
            let intrinsic_sp = ConstraintSpace {
                available: [Available::MaxContent; 2],
                env: sp.env,
                ..Default::default()
            };
            let mut max_content_acc = Z;
            let mut sidx = 0usize;
            for &ch in kids {
                let cinfo = tree.node_info(ch);
                let cs = cinfo.style;
                if cs.display == Display::None || cs.position == Position::Absolute {
                    continue;
                }
                if cs.display != Display::Block || !cinfo.children.is_empty() {
                    return None;
                }
                let m = block_margins(cs, None, calc).ok()?;
                let cm = Metrics::new(cs, &intrinsic_sp, calc).ok()?;
                let (lo, hi) = if let Some(w) = cm.size[0].filter(|_| !cm.grows[0]) {
                    (w, w)
                } else if cinfo.has_leaf {
                    let src = tree.leaf_source(ch).flatten()?;
                    let (lmin, lmax, _, _) = measure_leaf_cached(
                        tree,
                        ch,
                        src.as_ref(),
                        sp.env,
                        [None, None],
                        cold.leaf_memos,
                    )?;
                    (cm.used(0, lmin), cm.used(0, lmax))
                } else {
                    let w = cm.used(0, Z);
                    (w, w)
                };
                shrink_intrinsics[sidx] = Some(MinMaxSizes {
                    min_content: lo,
                    max_content: hi,
                });
                sidx += 1;
                max_content_acc = max_content_acc.max((hi + m.left + m.right).max(Z));
            }
            metrics.size[0] = Some(metrics.used(0, max_content_acc));
            metrics.definite[0] = false;
        }
    }
    let inner_w = metrics.inner(0)?;
    let inner_h = metrics.inner(1).filter(|_| metrics.definite[1]);
    let basis = [Some(inner_w), inner_h];
    let separate = tree.parent(node).is_none() || sp.new_formatting_context || super::separate(s);
    let rec_obs = cold.recording_obs();
    let (my_serial, keeps_run) = cold.start_run(ctx, (node, info), sp, total_kids);
    // A bookmark names children by their index in the box, hidden ones included.
    let mut can_bookmark = visible_kids > 1
        && visible_kids == kids.len()
        && rec_obs
        && !shrink_to_fit
        && super::resume::container(&metrics, s, sp, separate);

    let mut leading = sp.margin_strut;
    let mut resolved_leading = sum(leading);
    let mut cursor = LayoutSum::ZERO.add_unit(metrics.start.y);
    let mut adjoins = !separate && metrics.start.y == Z;
    let mut pending = if adjoins {
        leading
    } else {
        MarginStrut::default()
    };
    let mut has_content = false;
    let mut baselines = Baselines::default();
    let mut overflow = LayoutRect::default();
    let scroll_port = s.is_scroll_container().then(|| {
        s.scrollport(LayoutSize {
            width: metrics.used(0, Z),
            height: metrics.used(1, Z),
        })
    });
    let mut scroll_content = scroll_port.map(|_| ScrollContent::default());
    // Up to four children share no chunk with the previous list, so they are listed anew.
    let kept = prev
        .filter(|_| total_kids > INLINE_LIST_CAP)
        .and_then(|pf| {
            ctx.arena.with(pf, |f| {
                (f.node == node && f.children.len() == total_kids).then(|| f.children.clone())
            })
        });
    let patching_list = kept.is_some();
    let mut placed = kept.unwrap_or_else(|| ChildList::with_hint(total_kids));
    let mut vis_idx = 0usize;

    for (i, &ch) in kids.iter().enumerate() {
        let other;
        let cinfo = if i == 0 {
            &first
        } else {
            other = tree.node_info(ch);
            &other
        };
        let cs = cinfo.style;
        if cs.display == Display::None || cs.position == Position::Absolute {
            continue;
        }
        let child_idx = vis_idx;
        vis_idx += 1;
        let m = block_margins(cs, basis[0], calc).ok()?;
        let strut = margin(pending, m.top);
        let child_adjoins = adjoins;
        let base = cursor.saturate_to_unit();
        let mut child_space = in_flow_space(cs, cinfo, m, inner_w, inner_h, strut, sp.env, calc);
        child_space.percent_basis[1] = metrics.cell_basis(s, cs, inner_h, calc);
        let child_bfc = child_space.new_formatting_context;
        if !separate && cs.uses_stretch(1) {
            child_space.stretch_fit[1] = metrics.flow_block_fit(inner_h, m.top, m.bottom);
        }
        let slot = prev.map(|pf| (pf, child_idx));
        let reused = cold.reuse_child(ctx, slot, (ch, cinfo), &child_space);
        let (child_id, child_run, child) = match reused {
            Ok((id, _)) => (id, 0, ctx.arena.read_child(id, cs)?),
            Err(_) if !all_simple && !simple_child_ok(tree, ch, cinfo, depth, cold) => {
                return None;
            }
            Err(earlier) => {
                let child = (ch, cinfo);
                solve_simple_child(child, &child_space, earlier, ctx, cold, budget, depth)?
            }
        };

        let mut lead = sum(strut);
        if !child_bfc {
            lead = child.bfc_block_offset.unwrap_or(lead);
        }
        let offset_y = if child_bfc {
            if child_adjoins {
                base
            } else {
                base + sum(strut)
            }
        } else if child_adjoins {
            base
        } else {
            base + lead
        };
        let start = margin_start(cs, m, inner_w, child.size.width);
        let flow_offset = point(metrics.start.x + start, offset_y);
        let offset = if cs.position == Position::Relative && cs.inset != [LengthValue::Auto; 4] {
            let Ok(shift) = relative_offset(cs.inset, basis, Writing::default(), calc) else {
                ctx.arena.release(child_id);
                return None;
            };
            translate(flow_offset, shift)
        } else {
            flow_offset
        };
        if can_bookmark {
            can_bookmark = super::resume::child_style_ok(cs)
                && ctx.arena.with(child_id, |f| {
                    super::resume::child_placed_ok(
                        f,
                        cs,
                        m,
                        flow_offset.x,
                        inner_w,
                        metrics.start.x,
                    )
                });
        }
        if rec_obs && !(keeps_run && reused.is_ok_and(|(_, in_slot)| in_slot)) {
            cold.record_obs(ColdObs {
                intrinsic_sizes: shrink_intrinsics.get(child_idx).copied().flatten(),
                ..ColdObs::layout(
                    (node, Solver::Block, my_serial),
                    (ch, cs.display.child_solver(), child_run),
                    child_id,
                )
            });
        }
        let item = PlacedChild {
            fragment: child_id,
            offset,
        };
        place_child(ctx.arena, &mut placed, patching_list, child_idx, item);
        if let (Some(sc), Some(port)) = (&mut scroll_content, scroll_port) {
            sc.include_reachable(child.overflow, offset, port, [false, false]);
            let mut flow_m = m;
            if child.self_collapsing {
                flow_m.top = Z;
                flow_m.bottom = Z;
            } else {
                flow_m.bottom = sum(margin(child.end_margin_strut, m.bottom));
            }
            sc.include_flow(
                flow_offset,
                child.size,
                flow_m,
                metrics.padding,
                [false, false],
            );
        } else if has_scrollable_area(child.overflow) {
            extend_overflow(&mut overflow, child.overflow, offset);
        }
        if baselines.first.is_none() {
            baselines.first = child.baselines.first.map(|n| flow_offset.y + n);
        }
        if let Some(n) = super::alignment_baseline(cs.display, child.baselines) {
            baselines.last = Some(flow_offset.y + n);
        }
        if child.self_collapsing {
            pending = margin(join(strut, child.end_margin_strut), m.bottom);
            if let Some(sc) = &mut scroll_content {
                sc.include_block_flow_end(
                    cursor
                        .add_unit(sum(pending))
                        .add_unit(metrics.padding.bottom),
                );
            }
            if child_adjoins {
                leading = pending;
                resolved_leading = sum(leading);
            }
        } else {
            if child_adjoins {
                resolved_leading = lead;
            }
            has_content = true;
            adjoins = false;
            cursor = cursor.add_unit(offset_y - base).add_unit(child.size.height);
            pending = margin(child.end_margin_strut, m.bottom);
        }
    }

    let mut end_cursor = cursor;
    if (separate || metrics.measures_end_margin()) && !adjoins {
        end_cursor = end_cursor.add_unit(sum(pending));
    }
    let height = metrics.used(1, end_cursor.sub_unit(metrics.start.y).saturate_to_unit());
    let size = LayoutSize {
        width: metrics.used(0, Z),
        height,
    };
    if abs_kids > 0 {
        let abs_port = s.is_scroll_container().then(|| s.scrollport(size));
        abs::place_simple_abs_children(
            (node, sp, s),
            size,
            kids,
            visible_kids,
            (my_serial, keeps_run),
            patching_list,
            &mut placed,
            &mut overflow,
            scroll_content.as_mut().zip(abs_port),
            ctx,
            cold,
            budget,
        )?;
    }
    let collapsing = !separate && !has_content && metrics.empty();
    let end_strut = if collapsing {
        join(leading, pending)
    } else if !separate && metrics.can_collapse_end() && metrics.ends_at(height, cursor) {
        pending
    } else {
        MarginStrut::default()
    };
    let scroll = scroll_content.and_then(|sc| {
        #[cfg(debug_assertions)]
        {
            budget.layout_work.scroll_rectangles += sc.visits();
        }
        sc.finish(s, size, [false, false])
    });
    if let Some(sc) = scroll.as_deref() {
        overflow = sc.border_overflow(size);
    } else {
        extend_to_box(&mut overflow, size);
    }

    budget.charge((total_kids as u32) * 3 + 3);
    #[cfg(debug_assertions)]
    {
        budget.layout_work.child_questions += total_kids as u32;
    }

    let frag = Fragment {
        node,
        size,
        children: placed,
        padding: metrics.padding,
        border: s.border,
        baselines,
        overflow,
        scroll,
        bfc_block_offset: Some(sp.bfc_offset.map_or(resolved_leading, |p| p.y)),
        self_collapsing: collapsing,
        end_margin_strut: end_strut,
        proof: metrics.block_proof(height),
        provisional: ctx.provisional,
        ..Default::default()
    };
    let id = ctx.arena.insert_box(key, sp, info, frag);
    if rec_obs {
        cold.set_last_serial(my_serial);
        if can_bookmark {
            cold.record_bookmark(node, id, my_serial);
        }
    }
    Some(id)
}

/// The space a block container offers an in-flow child with margins `m`, whose own top
/// margin has joined `strut`.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn in_flow_space(
    cs: &BoxStyle,
    cinfo: &NodeInfo<'_>,
    m: LayoutSides,
    inner_w: U,
    inner_h: Option<U>,
    strut: MarginStrut,
    env: EnvRevision,
    calc: &CalcTable,
) -> ConstraintSpace {
    let avail_w = (inner_w - m.left - m.right).max(Z);
    let child_bfc = super::separate(cs) || cinfo.has_leaf;
    let mut space = ConstraintSpace {
        available: [
            Available::Definite(avail_w),
            inner_h.map_or(Available::MaxContent, Available::Definite),
        ],
        percent_basis: [Some(inner_w), inner_h],
        new_formatting_context: child_bfc,
        writing: Writing::default(),
        env,
        ..Default::default()
    };
    if !child_bfc {
        space.margin_strut = strut;
    }
    if cinfo.children.is_empty()
        && cinfo.has_leaf
        && cs.leaf_sizing == LeafSizing::BlockText
        && cs.aspect_ratio.is_none()
        && !cs.size[0].is_intrinsic_keyword()
        && matches!(resolve_length(cs.size[0], Some(inner_w), calc), Ok(None))
    {
        space.fixed[0] = Some((avail_w, Definite(true)));
    }
    space
}

/// Puts `item` at `slot`: over the previous list's entry when patching it, or else last.
#[inline]
fn place_child(
    arena: &FragmentArena,
    list: &mut ChildList,
    patching: bool,
    slot: usize,
    item: PlacedChild,
) {
    if !patching {
        list.push_retained(arena, item);
        return;
    }
    if list.get(slot) != Some(&item) {
        list.replace(arena, slot, item);
    }
    arena.release(item.fragment);
}

/// Lays out an in-flow child, and returns its run.
fn solve_simple_child(
    (ch, cinfo): (NodeKey, &NodeInfo<'_>),
    child_space: &ConstraintSpace,
    child_prev: Option<FragmentId>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<(FragmentId, u64, ChildSummary)> {
    let cs = cinfo.style;
    if cinfo.children.is_empty() {
        return solve_childless((ch, cinfo), child_space, ctx, cold);
    }
    let (cid, run) = match cs.display {
        Display::Block => {
            if cold.is_declined(ch) {
                return None;
            }
            let saved = core::mem::replace(&mut cold.prev, child_prev);
            let child = (ch, cinfo);
            let res =
                try_answer_cold_block_inner(child, child_space, None, ctx, cold, budget, depth + 1);
            cold.prev = saved;
            let transient = cold.take_transient_decline();
            if res.is_none()
                && !transient
                && depth + 1 < MAX_BLOCK_INLINE_DEPTH
                && child_space.available[0] != Available::MinContent
                && child_space.available[1] != Available::MinContent
            {
                cold.mark_declined(ch);
            }
            if transient {
                cold.mark_transient_decline();
            }
            (res?, cold.last_serial())
        }
        Display::Flex | Display::Grid | Display::GridLanes => {
            cold.ask_child(ctx, (ch, cinfo), child_space.clone(), child_prev, budget)?
        }
        _ => return None,
    };
    Some((cid, run, ctx.arena.read_child(cid, cs)?))
}

/// Sizes and publishes a leaf or an empty box, and returns its run.
#[inline(never)]
fn solve_childless(
    (ch, cinfo): (NodeKey, &NodeInfo<'_>),
    space: &ConstraintSpace,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
) -> Option<(FragmentId, u64, ChildSummary)> {
    let tree = ctx.tree;
    let calc = tree.calc_table();
    let cs = cinfo.style;
    let mut child = ChildSummary::default();
    let padding;
    if cinfo.has_leaf {
        padding = sides(cs.padding, space.padding_basis(), calc).ok()?;
        let inset = cs.padding_edge_inset();
        let edges = [
            padding.left + padding.right + inset.left + inset.right,
            padding.top + padding.bottom + inset.top + inset.bottom,
        ];
        let src = tree.leaf_source(ch).flatten()?;
        let ([width, height], baseline, proof) =
            measure_simple_leaf(tree, ch, src.as_ref(), space, edges, cold.leaf_memos)?;
        let baseline = baseline.map(|b| b + padding.top + inset.top);
        child.size = LayoutSize { width, height };
        child.baselines = Baselines {
            first: baseline,
            last: baseline,
        };
        child.proof = proof;
    } else {
        let metrics = Metrics::new(cs, space, calc).ok()?;
        padding = metrics.padding;
        child.size = LayoutSize {
            width: metrics.used(0, Z),
            height: metrics.used(1, Z),
        };
        child.proof = metrics.block_proof(child.size.height);
        child.bfc_block_offset = (cs.display == Display::Block)
            .then(|| space.bfc_offset.map_or(sum(space.margin_strut), |p| p.y));
        child.self_collapsing = !space.new_formatting_context && metrics.empty();
    }
    child.overflow = border_box(child.size);
    let id = if child.self_collapsing {
        child.end_margin_strut = space.margin_strut;
        let fragment = Fragment {
            node: ch,
            size: child.size,
            padding,
            border: cs.border,
            overflow: child.overflow,
            bfc_block_offset: child.bfc_block_offset,
            self_collapsing: true,
            end_margin_strut: child.end_margin_strut,
            proof: child.proof,
            ..Default::default()
        };
        ctx.arena.insert_box(None, space, cinfo, fragment)
    } else {
        ctx.arena.insert_childless(
            (ch, cinfo),
            space,
            child.size,
            padding,
            child.baselines,
            child.bfc_block_offset,
            child.proof,
        )
    };
    Some((id, cold.alloc_serial(), child))
}
