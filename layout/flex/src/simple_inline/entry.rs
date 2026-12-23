//! The cold flex path's entry: which questions it takes, and the container's own sizes.
use super::*;

#[inline(never)]
pub(crate) fn try_answer_simple_flex(
    kind: &QuestionKind,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<Result<FrameAnswer, LayoutRefusal>> {
    #[cfg(debug_assertions)]
    if budget.flex_paths.is_some() {
        return None;
    }
    if ctx.provisional.is_some() || !cold.has_builtin(Solver::Flex) {
        return None;
    }
    if let QuestionKind::Intrinsic(input) = kind {
        if cold.recording_obs() {
            return None;
        }
        return crate::intrinsic::try_answer_simple_intrinsic(ctx.node, input, ctx, cold, budget)
            .map(|sizes| Ok(FrameAnswer::Intrinsic(sizes)));
    }
    if cold.is_declined(ctx.node) {
        return None;
    }
    let (QuestionKind::Layout(space) | QuestionKind::Measure(space)) = kind else {
        return None;
    };
    if cold.depth() == 0 {
        return None;
    }
    let id = solve_simple_flex(
        (ctx.node, &ctx.tree.node_info(ctx.node)),
        space,
        ctx.key,
        ctx,
        cold,
        budget,
        cold.depth(),
        false,
    )?;
    Some(Ok(FrameAnswer::Layout(id)))
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn solve_simple_flex(
    (node, info): (NodeKey, &NodeInfo<'_>),
    space: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
    validated: bool,
) -> Option<FragmentId> {
    let tree = ctx.tree;
    let s = info.style;
    if !root_container_is_simple(info)
        || space.block_measurement_target().is_some()
        || space.fragmentainer.is_some()
        || space.exclusions.is_some()
    {
        return None;
    }
    let kids = info.children;
    if kids.len() > MAX_VEC_INLINE_ITEMS {
        return None;
    }
    if let Some(pf) = cold.prev {
        if kids.len() >= 16 && s.aspect_ratio.is_none() {
            let mark = cold.obs_mark();
            let patched =
                try_patch_prev_flex(node, s, space, key, info, pf, ctx, cold, budget, depth);
            if patched.is_some() {
                return patched;
            }
            cold.truncate_obs(mark);
        }
    }
    let needed = (kids.len() as u32).saturating_mul(3).saturating_add(4);
    if budget.remaining < needed {
        cold.mark_transient_decline();
        return None;
    }
    let a = usize::from(s.flex_direction.is_column());
    let b = 1 - a;

    let allowed = if validated {
        0
    } else {
        (u8::from(cold.has_builtin(Solver::Block)) * ALLOW_BLOCK)
            | (u8::from(cold.has_builtin(Solver::Grid)) * ALLOW_GRID)
            | (u8::from(cold.has_builtin_leaf()) * ALLOW_LEAF)
    };
    let (mut sole_flex, visible_kids, abs_count, has_container, any_explicit_flex_basis) =
        validate_flex_children(
            tree,
            ctx.arena,
            node,
            s,
            a,
            kids,
            cold.prev,
            depth,
            allowed,
            validated,
            cold.answers_generally(),
        )?;
    // A container with no in-flow item is sized by its own style alone. Validation has
    // refused an absolute child whose containing block is not this box.
    if visible_kids == 0 {
        let obs_mark = cold.obs_mark();
        let res = solve_abs_only_flex(
            (node, info),
            space,
            key,
            abs_count,
            ctx,
            cold,
            budget,
            depth,
        );
        if res.is_none() {
            cold.truncate_obs(obs_mark);
        }
        return res;
    }
    if s.aspect_ratio.is_some() {
        return None;
    }

    let calc = tree.calc_table();
    let c_pad = if all_zero_edges(&s.padding) {
        [ZERO; 4]
    } else {
        resolve_nonneg_edges(&s.padding, space.padding_basis(), calc).ok()?
    };
    let c_border = s.border;
    let c_edges = [
        c_pad[3] + c_pad[1] + c_border.left + c_border.right,
        c_pad[0] + c_pad[2] + c_border.top + c_border.bottom,
    ];
    let mut c_min = c_edges;
    let mut c_max = [None; 2];
    let mut c_size = [None; 2];
    for axis in 0..2 {
        if !space.ignore_own_bounds[axis] {
            if s.min_size[axis] != LengthValue::Auto && !s.min_size[axis].is_zero_px() {
                c_min[axis] = resolve_border_axis(
                    s.min_size[axis],
                    space.percent_basis[axis].or(Some(ZERO)),
                    s.box_sizing,
                    c_edges[axis],
                    calc,
                )?
                .unwrap_or(c_edges[axis]);
            }
            if s.max_size[axis] != LengthValue::Auto {
                cold_path();
                c_max[axis] = resolve_border_axis(
                    s.max_size[axis],
                    space.percent_basis[axis],
                    s.box_sizing,
                    c_edges[axis],
                    calc,
                )?;
            }
        }
        if s.size[axis] != LengthValue::Auto {
            c_size[axis] = resolve_border_axis(
                s.size[axis],
                space.percent_basis[axis],
                s.box_sizing,
                c_edges[axis],
                calc,
            )?;
        }
    }
    let c_clamp = |axis: usize, v: U| v.min(c_max[axis].unwrap_or(U::MAX)).max(c_min[axis]);
    let mut c_definite = [false; 2];
    let mut c_inner = [0, 1].map(|axis| {
        let specified = c_size[axis].filter(|_| !space.ignore_own_size[axis]);
        let used = space.fixed[axis]
            .map(|p| p.0)
            .or_else(|| specified.map(|n| c_clamp(axis, n)))?;
        c_definite[axis] = space.fixed[axis].is_none_or(|p| p.1 .0);
        Some((used - c_edges[axis]).max(ZERO))
    });
    let mut fit_offer = None;
    if c_inner[0].is_none() {
        if let Available::Definite(offer) = space.available[0] {
            if space.ignore_own_size[0] {
                fit_offer = Some(offer);
            } else {
                c_inner[0] = Some(c_clamp(0, offer) - c_edges[0]);
                c_definite[0] = true;
            }
        }
    }
    let height = c_inner[1].map(|_| Definite(c_definite[1]));
    if s.flex_wrap == FlexWrap::Wrap
        && a == 1
        && !(c_definite[0] && height_sets_lines(tree, info, c_size[1], height))
    {
        return None;
    }
    let col_max_content = a == 1
        && c_inner[0].is_none()
        && (space.available[0] == Available::MaxContent || fit_offer.is_some());
    if a == 0 && c_inner[0].is_none() {
        let deps = info.deps;
        if (space.available[0] != Available::MaxContent && fit_offer.is_none())
            || deps.percentage[0] != 0
            || deps.calc[0] != 0
            || s.gap[0].reads_basis(calc)
            || any_explicit_flex_basis
        {
            return None;
        }
    }
    if a == 1 && !c_definite[0] {
        if !col_max_content {
            return None;
        }
        let deps = info.deps;
        if deps.percentage[0] != 0 || deps.calc[0] != 0 || s.gap[0].reads_basis(calc) {
            return None;
        }
    }
    let c_gap = if s.gap[0].is_zero_px() && s.gap[1].is_zero_px() {
        [ZERO; 2]
    } else {
        let gap = |i: usize| used_gap(s.gap[i], c_inner[i].filter(|_| c_definite[i]), calc).ok();
        [gap(0)?, gap(1)?]
    };
    let item_basis = [c_inner[0], c_inner[1].filter(|_| c_definite[1])];
    if !(c_inner[a].is_some() && c_definite[a] && s.flex_wrap == FlexWrap::Nowrap) {
        sole_flex = None;
    }

    let metrics = ContainerMetrics {
        node,
        a,
        b,
        c_pad,
        c_border,
        c_edges,
        c_min,
        c_max,
        c_inner,
        c_definite,
        fit_offer,
        col_max_content,
        c_gap,
        item_basis,
        sole_flex,
        abs_count,
    };
    let obs_mark = cold.obs_mark();
    macro_rules! run_buf {
        ($item:expr, $id:expr) => {
            solve_simple_flex_buf(
                || $item,
                || $id,
                node,
                info,
                space,
                key,
                ctx,
                cold,
                budget,
                depth,
                &metrics,
            )
        };
    }
    let res = match visible_kids {
        1..=2 => run_buf!([SimpleItem::EMPTY; 2], [None; 2]),
        3..=4 => run_buf!([SimpleItem::EMPTY; 4], [None; 4]),
        5..=8 => run_buf!([SimpleItem::EMPTY; 8], [None; 8]),
        9..=MAX_INLINE_ITEMS if depth >= 16 => run_buf!(
            [SimpleItem::EMPTY; MAX_INLINE_ITEMS],
            [None; MAX_INLINE_ITEMS]
        ),
        17..=32 if depth >= 40 => run_buf!([SimpleItem::EMPTY; 32], [None; 32]),
        _ => {
            cold_path();
            let ids = if has_container { visible_kids } else { 0 };
            run_buf!(vec![SimpleItem::EMPTY; visible_kids], vec![None; ids])
        }
    };
    if res.is_none() {
        cold_path();
        cold.truncate_obs(obs_mark);
    }
    res
}

/// Solves a container with the buffers for its items in a frame of their own.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn solve_simple_flex_buf<I: AsMut<[SimpleItem]>, F: AsMut<[Option<FragmentId>]>>(
    items: impl FnOnce() -> I,
    ids: impl FnOnce() -> F,
    node: NodeKey,
    info: &NodeInfo<'_>,
    space: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
    m: &ContainerMetrics,
) -> Option<FragmentId> {
    // Built apart, each is written in place. A pair of them would be copied.
    let mut items = items();
    let mut ids = ids();
    let mut guard = PrebuiltGuard::new(ctx.arena, ids.as_mut());
    let id = solve_simple_flex_items(
        node,
        info,
        space,
        key,
        ctx,
        cold,
        budget,
        depth,
        m,
        items.as_mut(),
        &mut guard,
    );
    if id.is_none() {
        guard.keep(ctx.tree, cold);
    }
    id
}

/// Whether the lines of a wrapping column follow from the height it is given, if any, and
/// from the one it asks for, `own`.
fn height_sets_lines(
    tree: &dyn LayoutTree,
    info: &NodeInfo<'_>,
    own: Option<U>,
    given: Option<Definite>,
) -> bool {
    match given {
        Some(Definite(true)) => true,
        // At its content's height it keeps the lines it had, though a negative margin can
        // make them overflow it on the way.
        Some(_) => !has_negative_margin(tree, info.children),
        // Without a maximum there is a single line, but the height it finds can break it.
        None => {
            own.is_none()
                && info.style.max_size[1] == LengthValue::Auto
                && !has_percentage_minimum(tree, info.children)
        }
    }
}
