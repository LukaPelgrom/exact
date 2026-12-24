//! Synchronous stack-local fast-path for simple flex containers whose subtrees are
//! empty boxes, `natural_block_is_final()` measured leaves, or nested simple containers.
//!
//! `cold_path()` marks a branch few items take, so its code is placed after the common
//! path's and a first layout reads less code.
mod abs;
mod entry;
mod grower;
mod leaf_cross;
mod patch;
mod record;
mod support;
use crate::alignment::{cross_offset, share_prefix, Packing};
use crate::distribution::{factor, PhaseShares};
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::hint::cold_path;

use abs::{place_simple_abs_children, solve_abs_only_flex};
use entry::solve_simple_flex;
pub(crate) use entry::try_answer_simple_flex;
use exact_layout::*;
use grower::{lay_out_grower, lays_out_once};
use leaf_cross::measure_leaf_cross;
use patch::{resolve_flex_child_container, try_patch_prev_flex};
use record::record_flex_child_obs;
use support::{
    block_has_only_abs_children, child_layout_space, cold_child_intrinsic, content_minimum,
    fill_deferred_minimums, fill_minimum, held_max_content_width, item_max_content_width,
    leaf_widths, ratio_minimum, ratio_transfer, reads_incoming_percent, reads_main,
    resolve_border_axis, resolve_line_flex, root_container_is_simple, sides_along,
    stands_at_its_size, validate_flex_children, ContainerMetrics, OptU, PrebuiltGuard, SimpleItem,
    SimpleLine, SmallLines, ALLOW_BLOCK, ALLOW_GRID, ALLOW_LEAF, MAX_INLINE_ITEMS,
    MAX_VEC_INLINE_ITEMS,
};

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn solve_simple_flex_items(
    node: NodeKey,
    info: &NodeInfo<'_>,
    space: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
    m: &ContainerMetrics,
    items: &mut [SimpleItem],
    guard: &mut PrebuiltGuard<'_>,
) -> Option<FragmentId> {
    let tree = ctx.tree;
    let s = info.style;
    let kids = info.children;
    let calc = tree.calc_table();
    let (a, b) = (m.a, m.b);
    let (c_pad, c_border, c_edges) = (m.c_pad, m.c_border, m.c_edges);
    let (c_max, c_inner, c_definite) = (m.c_max, m.c_inner, m.c_definite);
    let (fit_offer, col_max_content, c_gap) = (m.fit_offer, m.col_max_content, m.c_gap);
    let (item_basis, sole_flex) = (m.item_basis, m.sole_flex);
    let single_line = s.flex_wrap == FlexWrap::Nowrap;
    let wrap_limit = c_inner[a];
    let prev = cold.prev;

    let mut lines = SmallLines::new_one();
    // How far unmeasured automatic minimums could raise the hypothetical sizes.
    let mut bound_excess = 0i64;
    let mut n = 0usize;
    // An item to lay out once its siblings are measured.
    let mut grower = None;
    // Whether a definite height would leave every item as it is laid out here.
    let mut proved = true;
    let mut stretches_container = false;

    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None || cs.position == Position::Absolute {
            continue;
        }
        if cs.flex_outset.is_some() {
            return None;
        }
        let item_align = cs.alignment_in(s);
        let cdeps = cinfo.deps;
        let has_kids = !cinfo.children.is_empty();
        let leaf_src = if !has_kids && cinfo.has_leaf {
            tree.leaf_source(ch).flatten()
        } else {
            None
        };
        let (pad, edges) = pad_and_edges(&cs.padding, cs.border, item_basis[0], calc).ok()?;
        let (margin, auto_margin) = if all_zero_edges(&cs.margin) {
            ([ZERO; 4], 0u8)
        } else {
            let mv = resolve_lengths(cs.margin, [item_basis[0]; 4], calc).ok()?;
            let mut am = 0u8;
            let mut m = [ZERO; 4];
            for side in 0..4 {
                if cs.margin[side] == LengthValue::Auto {
                    am |= 1 << side;
                } else {
                    m[side] = mv[side].unwrap_or(ZERO);
                }
            }
            (m, am)
        };
        let mut min = edges;
        let mut max = [None; 2];
        let mut size = [None; 2];
        for axis in 0..2 {
            if cs.min_size[axis] != LengthValue::Auto && !cs.min_size[axis].is_zero_px() {
                min[axis] = resolve_border_axis(
                    cs.min_size[axis],
                    item_basis[axis].or(Some(ZERO)),
                    cs.box_sizing,
                    edges[axis],
                    calc,
                )?
                .unwrap_or(edges[axis]);
            }
            if cs.size[axis] != LengthValue::Auto {
                size[axis] = resolve_border_axis(
                    cs.size[axis],
                    item_basis[axis],
                    cs.box_sizing,
                    edges[axis],
                    calc,
                )?;
            }
            if cs.max_size[axis] != LengthValue::Auto {
                cold_path();
                max[axis] = resolve_border_axis(
                    cs.max_size[axis],
                    item_basis[axis],
                    cs.box_sizing,
                    edges[axis],
                    calc,
                )?;
            }
        }
        let cross_auto = if b == 0 {
            (auto_margin & ((1 << 3) | (1 << 1))) != 0
        } else {
            (auto_margin & ((1 << 0) | (1 << 2))) != 0
        };
        let stretch = matches!(item_align, AlignItems::Stretch | AlignItems::Normal)
            && cs.size[b] == LengthValue::Auto
            && !cross_auto;
        let pref_ratio = if !has_kids && leaf_src.is_none() && cs.aspect_ratio.is_some() {
            AspectRatio::preferred(cs.aspect_ratio).ok()?
        } else {
            None
        };
        if pref_ratio.is_some() && a == 1 && !c_definite[0] && size[0].is_none() {
            return None;
        }
        let it = &mut items[n];
        it.node = ch;
        it.padding = physical_sides(pad);
        it.border = cs.border;
        it.edges = edges;
        it.margin = margin;
        it.min = min;
        it.max = [OptU::from_opt(max[0]), OptU::from_opt(max[1])];
        it.size = [OptU::from_opt(size[0]), OptU::from_opt(size[1])];
        it.align = item_align;
        it.child_display = if cs.display == Display::Inline {
            Display::Block
        } else {
            cs.display
        };
        it.flags = 0;
        it.obs_flags = 0;
        it.obs_serial = 0;
        it.sides = auto_margin;
        it.set_stretch(stretch);
        stretches_container |= stretch && has_kids;
        it.set_is_leaf(leaf_src.is_some());
        it.set_is_container(has_kids);
        it.set_has_ratio(pref_ratio.is_some());
        it.set_has_rel_inset(
            cs.position == Position::Relative && cs.inset != [LengthValue::Auto; 4],
        );
        it.grow = cs.flex_grow;
        it.shrink = cs.flex_shrink;

        let explicit = if cs.flex_basis == LengthValue::Auto {
            None
        } else {
            resolve_length(cs.flex_basis, item_basis[a], calc)
                .ok()?
                .map(|v| match cs.box_sizing {
                    BoxSizing::ContentBox => v.max(ZERO),
                    BoxSizing::BorderBox => (v.max(ZERO) - edges[a]).max(ZERO),
                })
        };
        let specified = size[a].map(|v| v - edges[a]);
        let offer = c_inner[b].map(|v| unit(i64::from(v.raw()) - it.margin_sum(b)));
        let cross_known = size[b]
            .or_else(|| offer.filter(|_| stretch && single_line && c_definite[b]))
            .map(|v| it.clamp(b, v));
        // A column item that is not stretched, or whose line is not yet sized, fits its
        // content (CSS Sizing 3 §5.2.1): its intrinsic widths, read without a layout.
        let cross_known = match (cross_known, offer) {
            (None, Some(offer)) if b == 0 && has_kids && !(stretch && single_line) => {
                cold_path();
                let max_w = held_max_content_width(it, m, space.env, ctx, cold, budget, depth);
                match max_w {
                    Some(w) if w > offer => crate::intrinsic::simple_content_width(
                        ch, space.env, false, ctx, cold, budget, depth,
                    )
                    .map(|min_w| it.clamp(0, min_w.max(offer))),
                    w => w,
                }
            }
            (known, _) => known,
        };
        // A wrapped column fits an auto-width item before stretching the line.
        if a == 1 && !single_line && cross_known.is_none() && (has_kids || pref_ratio.is_some()) {
            return None;
        }
        it.cross_known = OptU::from_opt(cross_known);
        // A percentage basis that does not resolve is `content`, which leaves the item's own
        // size out (CSS Flexbox 1 §7.2.3).
        if explicit.is_none() && cs.flex_basis != LengthValue::Auto && size[a].is_some() {
            cold_path();
            return None;
        }
        let mut opt_base = explicit.or_else(|| {
            (cs.flex_basis == LengthValue::Auto)
                .then_some(specified)
                .flatten()
        });
        if opt_base.is_none() {
            if let (Some(r), Some(tc)) = (pref_ratio, cross_known) {
                cold_path();
                opt_base = Some((ratio_transfer(r, cs, edges, a, tc) - edges[a]).max(ZERO));
            }
        }
        it.set_basis_definite(opt_base.is_some());
        let automatic_min = cs.automatic_content_minimum(a);
        let mut bound = None;
        let mut min_content_main = if automatic_min {
            ZERO
        } else {
            min[a] - edges[a]
        };
        if let Some(r) = pref_ratio {
            cold_path();
            if opt_base.is_none()
                && cross_known.is_none()
                && (min[b] > edges[b] || max[b].is_some())
            {
                return None;
            }
            if automatic_min {
                min_content_main =
                    ratio_minimum(r, cs, edges, a, cross_known, min[b], max, size[a]);
            }
            // A height given to the row later gives the box its width, or its least width.
            proved &= a != 0 || !stretch || opt_base.is_some() && !automatic_min;
        }
        it.set_needs_auto_min(
            automatic_min && (has_kids || (leaf_src.is_some() && opt_base.is_some())),
        );

        // Sole flexible item skips intrinsic/base measurement altogether.
        let is_sole_flex = sole_flex == Some(ch)
            && opt_base.is_none()
            && !automatic_min
            && pref_ratio.is_none()
            && cs.flex_grow >= 1.
            && cs.flex_shrink >= 1.;

        let base = if let Some(base) = opt_base {
            if automatic_min
                && (has_kids || leaf_src.is_some())
                && !size[a].is_some_and(|sz| base >= (sz - edges[a]).max(ZERO))
            {
                cold_path();
                (min_content_main, bound) = patch::auto_min_for_opt_base(
                    a,
                    base,
                    it,
                    cross_known,
                    leaf_src.as_deref().map(|v| &**v),
                    m,
                    space.env,
                    ctx,
                    cold,
                    budget,
                    depth,
                )?;
            }
            base
        } else if is_sole_flex {
            min_content_main
        } else if a == 1
            && has_kids
            && cs.flex_grow > 0.
            && single_line
            && c_definite[1]
            && cross_known.is_some()
            && lays_out_once(tree, kids, ch)
        {
            cold_path();
            it.set_obs_content_main(true);
            grower = Some(n);
            min_content_main
        } else if has_kids {
            it.set_obs_content_main(true);
            if a == 0
                && cs.display == Display::Block
                && block_has_only_abs_children(tree, cinfo.children)
            {
                // An abs-only Block child has zero in-flow content width.
                it.set_needs_auto_min(false);
                ZERO
            } else if a == 0 && cs.flex_grow > 0. && !automatic_min {
                let max_w = if cs.display == Display::Flex {
                    item_max_content_width(ch, m, space.env, ctx, cold, budget, depth)?
                } else if cs.display == Display::Grid {
                    cold_path();
                    let input = IntrinsicInput {
                        writing: Writing::default(),
                        epoch: cinfo.epoch,
                        env: space.env,
                        percent_basis: item_basis,
                        ignore_inline_bounds: cs.min_size[0] != LengthValue::Auto
                            || cs.max_size[0] != LengthValue::Auto,
                        max_content_only: true,
                        ..Default::default()
                    };
                    cold_child_intrinsic(ctx, ch, Display::Grid, input, cold, budget)?.max_content
                } else {
                    return None;
                };
                it.set_base_clamped(max[0].is_some_and(|m| max_w >= m));
                (max_w - edges[0]).max(ZERO)
            } else if let Some(max_w) = (a == 0
                && !automatic_min
                && cs.flex_shrink > 0.
                && cs.display == Display::Flex
                && c_inner[0].is_some())
            .then(|| item_max_content_width(ch, m, space.env, ctx, cold, budget, depth))
            .flatten()
            .filter(|w| {
                i64::from(w.raw()) + it.margin_sum(0) > i64::from(c_inner[0].unwrap().raw())
            }) {
                it.set_base_clamped(max[0].is_some_and(|m| max_w >= m));
                (max_w - edges[0]).max(ZERO)
            } else {
                // A column item's content height is its flex base size; growing, or held at
                // a minimum, it is laid out again at its target in pass 3.
                let px_min = matches!(cs.min_size[a], LengthValue::Px(_));
                // In a column, a percentage size that did not resolve is automatic.
                if a == 0
                    && (cs.flex_grow > 0.
                        || cs.size[0] != LengthValue::Auto
                        || !(px_min || cs.min_size[0] == LengthValue::Auto))
                {
                    return None;
                }
                // A row item with bounds, or whose subtree reads percentages of its width,
                // is laid out once at its hypothetical width: its max-content width, read
                // without a layout, held to its bounds.
                let measured = if a == 0
                    && (max[0].is_some() || px_min || cdeps.percentage[0] != 0)
                    && cdeps.calc[0] == 0
                {
                    Some(if cs.display == Display::Grid {
                        cold_path();
                        let input = IntrinsicInput {
                            writing: Writing::default(),
                            epoch: cinfo.epoch,
                            env: space.env,
                            percent_basis: item_basis,
                            max_content_only: true,
                            ..Default::default()
                        };
                        cold_child_intrinsic(ctx, ch, Display::Grid, input, cold, budget)?
                            .max_content
                    } else {
                        item_max_content_width(ch, m, space.env, ctx, cold, budget, depth)?
                    })
                } else {
                    None
                };
                if c_definite[a] && measured.is_none() && info_may_read_basis(&cinfo, a) {
                    it.set_reads_definite_main(true);
                }
                if stretch
                    && a == 0
                    && !(single_line && c_definite[1])
                    && cs.display == Display::Block
                    && !natural_height_item(tree, ctx.arena, ch, cs)
                {
                    return None;
                }
                let mut probe_space = ConstraintSpace {
                    writing: Writing::default(),
                    env: space.env,
                    new_formatting_context: true,
                    percent_basis: item_basis,
                    ..Default::default()
                };
                if let Some(cb) = cross_known {
                    probe_space.fixed[b] = Some((cb, Definite(true)));
                    probe_space.available[b] = Available::Definite(cb);
                } else if let Some(v) = offer {
                    // A non-stretched column item needs its fitted width before layout.
                    if b == 0 && !stretch {
                        return None;
                    }
                    probe_space.ignore_own_size[b] = b == 0;
                    probe_space.available[b] = Available::Definite(v);
                }
                if let Some(content) = measured {
                    // The measure holds pixel bounds already: reaching the maximum counts as
                    // held. An item held at its minimum needs no flex base size: a shrinking
                    // line freezes it there (CSS Flexbox 1 §9.7 steps 2 and 4).
                    let width = max[0].map_or(content, |m| content.min(m));
                    it.set_base_clamped(max[0].is_some_and(|m| content >= m));
                    probe_space.fixed[0] = Some((width, Definite(true)));
                    probe_space.available[0] = Available::Definite(width);
                }
                let child_id = resolve_flex_child_container(
                    it,
                    n,
                    &probe_space,
                    prev,
                    None,
                    ctx,
                    cold,
                    budget,
                    depth,
                )?;
                let settled = it.read_layout(ctx.arena, child_id, cs);
                if !settled || (a == 1 && it.prebuilt_proof == HeightProof::Unproved) {
                    ctx.arena.release(child_id);
                    return None;
                }
                // The probe holds the item to its maximum, so its flex base size is unknown.
                let sz = it.prebuilt_size;
                if a == 1 && max[1].is_some_and(|m| sz[1] >= m) {
                    it.set_base_clamped(true);
                }
                guard.set(n, child_id);
                if a == 1 && automatic_min && pref_ratio.is_none() {
                    min_content_main = content_minimum(sz[1], size[1], max[1], edges[1]);
                    it.set_needs_auto_min(false);
                }
                (sz[a] - edges[a]).max(ZERO)
            }
        } else if let Some(src) = leaf_src {
            it.set_obs_content_main(true);
            if a == 0 {
                let known_b = cross_known.map(|v| (v - edges[1]).max(ZERO));
                // A line that does not shrink reads no minimum; a shrinking one fills
                // it before resolving (`fill_deferred_minimums`).
                let defer = pref_ratio.is_none() && !cs.leaf_sizing.is_replaced();
                let (min_w, max_w, nat_h, bl) = leaf_widths(
                    it,
                    tree,
                    src.as_ref(),
                    space.env,
                    known_b,
                    defer,
                    cold.leaf_memos,
                )?;
                it.set_measured_unconstrained(true);
                it.nat_min_w = min_w;
                it.nat_w = max_w;
                it.nat_h = nat_h;
                it.baselines.first = bl;
                it.nat_block_cap = OptU::from_opt(known_b);
                if automatic_min {
                    min_content_main = content_minimum(min_w + edges[0], size[0], max[0], edges[0]);
                }
                it.nat_w
            } else if let Some(known_w_border) = cross_known {
                let known_w = (known_w_border - edges[0]).max(ZERO);
                let (_, _, nat_h, bl) = measure_leaf_cached(
                    tree,
                    ch,
                    src.as_ref(),
                    space.env,
                    [Some(known_w), None],
                    cold.leaf_memos,
                )?;
                it.set_measured_constrained(true);
                it.nat_w = known_w;
                it.nat_h = nat_h;
                it.baselines.first = bl;
                it.nat_block_cap = OptU::NONE;
                if automatic_min {
                    min_content_main =
                        content_minimum(it.nat_h + edges[1], size[1], max[1], edges[1]);
                }
                it.nat_h
            } else if col_max_content || c_inner[0].is_some() {
                let defer = pref_ratio.is_none() && !cs.leaf_sizing.is_replaced();
                let (mut min_w, max_w, nat_h, bl) = leaf_widths(
                    it,
                    tree,
                    src.as_ref(),
                    space.env,
                    None,
                    defer,
                    cold.leaf_memos,
                )?;
                if let Some(col_inner_w) = c_inner[0] {
                    cold_path();
                    let offer_border = unit(i64::from(col_inner_w.raw()) - it.margin_sum(0));
                    // The fit-content width reads min-content only when max-content overflows.
                    if it.min_deferred() && offer_border < max_w + edges[0] {
                        min_w = fill_minimum(it, tree, space.env, cold.leaf_memos)?;
                    }
                    let fit_border =
                        it.clamp(0, offer_border.min(max_w + edges[0]).max(min_w + edges[0]));
                    let fit_w = (fit_border - edges[0]).max(ZERO);
                    it.cross_known = OptU::some(fit_border);
                    it.set_measured_unconstrained(true);
                    it.nat_min_w = min_w;
                    it.nat_w = max_w;
                    let (height, baseline) = if fit_w >= max_w {
                        (nat_h, bl)
                    } else {
                        let (_, _, height, baseline) = measure_leaf_cached(
                            tree,
                            ch,
                            src.as_ref(),
                            space.env,
                            [Some(fit_w), None],
                            cold.leaf_memos,
                        )?;
                        (height, baseline)
                    };
                    it.set_measured_constrained(true);
                    it.nat_h = height;
                    it.baselines.first = baseline;
                    it.nat_block_cap = OptU::NONE;
                } else {
                    it.set_measured_unconstrained(true);
                    it.nat_w = max_w;
                    it.nat_h = nat_h;
                    it.baselines.first = bl;
                    it.nat_block_cap = OptU::NONE;
                    // A maximum narrower than the text wraps it.
                    if max[0].is_some_and(|m| m < max_w + edges[0]) {
                        return None;
                    }
                }
                if automatic_min {
                    min_content_main =
                        content_minimum(it.nat_h + edges[1], size[1], max[1], edges[1]);
                }
                it.nat_h
            } else {
                return None;
            }
        } else {
            ZERO
        };

        let max_content_main = max[a].unwrap_or(U::MAX) - edges[a];
        let hyp = base.min(max_content_main).max(min_content_main);
        if let Some(bound) = bound {
            // An unmeasured minimum is settled only by a single line that grows the item
            // past its bound.
            cold_path();
            if !single_line || factor(cs.flex_grow) == 0. {
                return None;
            }
            bound_excess += i64::from((bound - hyp).raw());
        }
        it.min_bound = OptU::from_opt(bound);
        it.base = base;
        it.min_content_main = min_content_main;
        it.hypothetical = hyp;
        it.target = hyp;

        let item_extras = it.margin_sum(a) + i64::from(edges[a].raw());
        let item_outer = item_extras + i64::from(hyp.raw());
        if !single_line {
            // The line can break at its own content size: its first items take more.
            if item_outer < 0 && wrap_limit.is_none() {
                return None;
            }
            let cur = lines.last_mut();
            if cur.end > cur.start
                && wrap_limit.is_some_and(|lim| {
                    cur.hyp_sum + i64::from(c_gap[a].raw()) + item_outer > i64::from(lim.raw())
                })
            {
                lines.push(SimpleLine {
                    start: n,
                    end: n,
                    ..Default::default()
                });
            }
        }
        let cur = lines.last_mut();
        let gap = if cur.start == cur.end {
            0
        } else {
            i64::from(c_gap[a].raw())
        };
        cur.end += 1;
        cur.extras += item_extras + gap;
        cur.hyp_sum += gap + item_outer;
        let g = factor(cs.flex_grow);
        if g > 0. {
            if max[a].is_some() || hyp != base {
                cur.grow_clamped = true;
            }
            cur.grow_total += g;
        }
        it.through = cur.grow_total;
        if cs.flex_shrink > 0. {
            cur.any_shrink = true;
        }
        let [m_before, m_after] = sides_along(a);
        cur.auto_main_margins +=
            usize::from(it.auto_side(m_before)) + usize::from(it.auto_side(m_after));
        n += 1;
    }

    let mut settled = None;
    if let Some(idx) = grower {
        cold_path();
        let line = lines.last_mut();
        let it = &mut items[idx];
        let env = space.env;
        lay_out_grower(idx, it, line, guard, m, env, ctx, cold, budget, depth)?
            .then(|| settled = Some(idx));
    }

    let first_hyp = lines.as_slice()[0].hyp_sum;
    if a == 0 && (fit_offer.is_some() || (!single_line && c_inner[0].is_none())) {
        let nat_border_w = LayoutSum::from_raw(first_hyp).saturate_to_unit() + c_edges[0];
        if fit_offer.is_some_and(|offer| nat_border_w > offer)
            || c_max[0].is_some_and(|mx| nat_border_w > mx)
        {
            return None;
        }
    }
    let used_main = c_inner[a].unwrap_or_else(|| {
        m.clamp(
            a,
            LayoutSum::from_raw(first_hyp).saturate_to_unit() + c_edges[a],
        ) - c_edges[a]
    });

    // Pass 2: Resolve flexible lengths per line.
    for line in lines.as_mut_slice().iter_mut() {
        let capacity = i64::from(used_main.raw()) - line.extras;
        let base_sum = line.hyp_sum - line.extras;
        let free = capacity - base_sum;
        // The line grows (CSS Flexbox 1 §9.7 step 1) whatever the unmeasured minimums are.
        if bound_excess > 0 && (c_inner[a].is_none() || free - bound_excess <= 0) {
            return None;
        }
        if free < 0 && line.any_shrink {
            let items = &mut items[line.start..line.end];
            cold_path();
            if items.iter().any(|it| it.base_clamped() && it.shrink > 0.) {
                return None;
            }
            if a == 0 {
                fill_deferred_minimums(items, tree, space.env, cold.leaf_memos)?;
                support::fill_container_minimums(items, m, space.env, ctx, cold, budget, depth)?;
                for it in items.iter_mut().filter(|_| cold.recording_obs()) {
                    it.set_shrinks(it.shrink > 0.);
                }
            }
        }
        if free > 0 && line.grow_total > 0. {
            // The sole growing item takes all the room whatever its flex base size is.
            let shares = |it: &SimpleItem| {
                let g = factor(it.grow);
                g > 0. && (g < 1. || g < line.grow_total)
            };
            if items[line.start..line.end]
                .iter()
                .any(|it| it.base_held_at_minimum(a) && shares(it))
            {
                return None;
            }
            if !line.grow_clamped && line.grow_total >= 1. {
                let mut shares = PhaseShares::new(free);
                for it in items[line.start..line.end].iter_mut().rev() {
                    let share = shares.next(factor(it.grow), it.through);
                    let raw = i64::from(it.hypothetical.raw()) + share;
                    it.target = U::from_raw(raw.clamp(0, i32::MAX.into()) as i32);
                    if it.min_bound.get().is_some_and(|bound| it.target < bound) {
                        return None;
                    }
                }
            } else {
                cold_path();
                resolve_line_flex(&mut items[line.start..line.end], capacity, true, a)?;
            }
        } else if free < 0 && line.any_shrink {
            cold_path();
            resolve_line_flex(&mut items[line.start..line.end], capacity, false, a)?;
        }
    }

    // Pass 3: Measure cross sizes per line (and build nested containers that weren't prebuilt).
    let mut cross_sum = 0i64;
    for (li, line) in lines.as_mut_slice().iter_mut().enumerate() {
        let mut line_cross = ZERO;
        let mut main_used = 0i64;
        for idx in line.start..line.end {
            let it = &mut items[idx];
            main_used += i64::from(it.target.raw());
            let main_border = it.target + it.edges[a];
            if it.is_container() {
                let reuse = guard.ids[idx].is_some()
                    && it.prebuilt_size[a] == main_border
                    && stands_at_its_size(it, a, m, ctx, cold)
                    && !reads_main(it, a, ctx, cold)
                    || settled == Some(idx);
                if reuse {
                    it.cross_used = it.prebuilt_size[b];
                } else {
                    // In a column sized at max-content, an item takes its max-content
                    // width; a stretched one is laid out again at the line's (pass 3b).
                    let interim = if b == 0 && !it.cross_known.is_some() {
                        if !col_max_content {
                            return None;
                        }
                        cold_path();
                        Some(if guard.ids[idx].is_some() {
                            it.prebuilt_size[0]
                        } else {
                            held_max_content_width(it, m, space.env, ctx, cold, budget, depth)?
                        })
                    } else {
                        None
                    };
                    let child_space = child_layout_space(space.env, m, it, true, interim);
                    let held = cold.hold_general(interim.is_some());
                    let child_id = resolve_flex_child_container(
                        it,
                        idx,
                        &child_space,
                        prev,
                        guard.ids[idx],
                        ctx,
                        cold,
                        budget,
                        depth,
                    );
                    cold.general_held = held;
                    let child_id = child_id?;
                    if !it.read_layout(ctx.arena, child_id, tree.style(it.node)) {
                        ctx.arena.release(child_id);
                        return None;
                    }
                    guard.set(idx, child_id);
                    it.cross_used = it.prebuilt_size[b];
                }
            } else if !it.is_leaf() {
                let cross = if let Some(ck) = it.cross_known.get() {
                    ck
                } else if it.has_ratio() {
                    cold_path();
                    if a == 1 {
                        return None;
                    }
                    let cs = tree.style(it.node);
                    let r = AspectRatio::preferred(cs.aspect_ratio).ok()??;
                    it.clamp(1, ratio_transfer(r, cs, it.edges, 1, main_border))
                } else {
                    it.clamp(b, it.edges[b])
                };
                it.cross_used = cross;
            } else {
                measure_leaf_cross(a, col_max_content, it, tree, space.env, cold.leaf_memos)?;
            }
            let outer_cross = unit(i64::from(it.cross_used.raw()) + it.margin_sum(b));
            line_cross = line_cross.max(outer_cross);
        }
        line.cross = line_cross;
        line.main_used = main_used;
        cross_sum += i64::from(line_cross.raw());
        if li > 0 {
            cross_sum += i64::from(c_gap[b].raw());
        }
    }

    let natural_cross = LayoutSum::from_raw(cross_sum).saturate_to_unit();
    if col_max_content {
        // Items are at their max-content widths, which a narrower column would refit.
        let limit = fit_offer.into_iter().chain(c_max[0]).min();
        if limit.is_some_and(|limit| natural_cross + c_edges[0] > limit) {
            return None;
        }
    }

    let used_cross =
        c_inner[b].unwrap_or_else(|| m.clamp(b, natural_cross + c_edges[b]) - c_edges[b]);
    let inner = if a == 0 {
        [used_main, used_cross]
    } else {
        [used_cross, used_main]
    };

    // Pack lines along the cross axis (matching `Flex::Layout::pack`).
    let num_lines = lines.as_slice().len();
    if single_line {
        lines.last_mut().cross = used_cross;
    } else {
        cold_path();
        let free_lines = i64::from(used_cross.raw()) - cross_sum;
        let stretch_lines = matches!(
            s.align_content,
            AlignContent::Stretch | AlignContent::Normal
        ) && free_lines > 0;
        let line_packing = Packing::lines(s.align_content, false);
        let mut cross_cursor = 0i64;
        for (li, line) in lines.as_mut_slice().iter_mut().enumerate() {
            line.offset = cross_cursor;
            if stretch_lines {
                let share = |i| share_prefix(free_lines, i, num_lines, false);
                line.cross = line.cross + unit(share(li + 1) - share(li));
            } else {
                line.offset += line_packing.before(li, num_lines, free_lines);
            }
            cross_cursor += i64::from(line.cross.raw()) + i64::from(c_gap[b].raw());
        }
    }

    // Re-layout any stretched container whose cross size changed.
    let refitted = lines.as_slice().iter().filter(|_| stretches_container);
    for line in refitted {
        let final_line_cross = line.cross;
        for idx in line.start..line.end {
            let it = &mut items[idx];
            if !it.is_container() || !it.stretch() {
                continue;
            }
            let final_cross = it.clamp(
                b,
                unit(i64::from(final_line_cross.raw()) - it.margin_sum(b)),
            );
            let became_definite = |it: &SimpleItem| {
                !it.cross_known.is_some()
                    && reads_incoming_percent(ctx, cold, it.node, b, b == 1 && !it.max[1].is_some())
            };
            if final_cross == it.prebuilt_size[b]
                && (it.cross_known.is_some() || stands_at_its_size(it, b, m, ctx, cold))
                && !became_definite(it)
            {
                continue;
            }
            cold_path();
            // A column item's height was measured at its own max-content width. At the line's
            // width its content can be shorter, which changes the line: `None` leaves it.
            // The sole growing item was never measured: its height is the column's.
            let content_height = b == 0
                && it.obs_content_main()
                && !it.basis_definite()
                && it.prebuilt_size[1] == it.target + it.edges[1];
            let reads_height = content_height
                && (reads_main(it, a, ctx, cold)
                    || c_definite[1] && !stands_at_its_size(it, 1, m, ctx, cold));
            // A wrapping column in it can break its lines again at its new width.
            let relines = b == 0
                && !single_line
                && (it.holds_taken_answer() && cold.answers_generally()
                    || breaks_at_content_height(tree, ctx.arena, it.node));
            if reads_height || relines {
                return None;
            }
            let child_space =
                child_layout_space(space.env, m, it, !content_height, Some(final_cross));
            let child_id = resolve_flex_child_container(
                it,
                idx,
                &child_space,
                prev,
                guard.ids[idx],
                ctx,
                cold,
                budget,
                depth,
            )?;
            let content = it.prebuilt_size[1];
            let settled = it.read_layout(ctx.arena, child_id, tree.style(it.node));
            if !settled || (content_height && it.prebuilt_size[1] != content) {
                ctx.arena.release(child_id);
                return None;
            }
            guard.set(idx, child_id);
        }
    }

    // Pass 4: Place children per line and assemble parent fragment.
    let reversed = s.flex_direction.is_reverse();
    let scroll_axes = support::scroll_axes(s);
    let packing = Packing::justify(s.justify_content, reversed);
    let origin = [c_pad[3] + c_border.left, c_pad[0] + c_border.top];
    let size = LayoutSize {
        width: inner[0] + c_edges[0],
        height: inner[1] + c_edges[1],
    };
    let scrolling = s.is_scroll_container();
    let scroll_port = scrolling.then(|| {
        cold_path();
        s.scrollport(size)
    });
    let (my_serial, keeps_run) = cold.start_run(ctx, (node, &info), space, n + m.abs_count);
    let mut placed = PlacedChildren::with_hint(ctx.arena, n + m.abs_count);
    let mut bounds = ScrollContent::default();
    let mut baselines = Baselines::default();
    // One item is laid out again whatever changed in it, so there is no place to resume at.
    let mut can_bookmark =
        n > 1 && cold.recording_obs() && patch::can_bookmark_flex_column(s, m, inner[1]);
    let [mut m_before, mut m_after] = sides_along(a);
    if reversed {
        core::mem::swap(&mut m_before, &mut m_after);
    }
    let [c_before, c_after] = sides_along(b);

    for (li, line) in lines.as_slice().iter().enumerate() {
        let final_line_cross = line.cross;
        let line_len = line.end - line.start;
        let edge = |last: bool| if last { line.end - 1 } else { line.start };
        let free_main = i64::from(used_main.raw()) - line.extras - line.main_used;
        let distribute_auto = line.auto_main_margins > 0 && free_main > 0;
        let mut main_cursor = 0i64;
        let mut auto_idx = 0usize;
        for idx in line.start..line.end {
            let it = &mut items[idx];
            let final_cross = if it.stretch() {
                it.clamp(
                    b,
                    unit(i64::from(final_line_cross.raw()) - it.margin_sum(b)),
                )
            } else {
                it.cross_used
            };
            let main_border = it.target + it.edges[a];
            let [w, h] = if a == 0 {
                [main_border, final_cross]
            } else {
                [final_cross, main_border]
            };

            main_cursor += i64::from(it.margin[m_before].raw());
            auto_idx += usize::from(it.auto_side(m_before));
            let main_off = if distribute_auto {
                cold_path();
                share_prefix(free_main, auto_idx, line.auto_main_margins, reversed)
            } else {
                packing.before(idx - line.start, line_len, free_main)
            };
            let mut main_pos = main_cursor + main_off;
            if reversed {
                cold_path();
                main_pos = i64::from((inner[a] - main_border).raw()) - main_pos;
            }
            auto_idx += usize::from(it.auto_side(m_after));
            main_cursor += i64::from(main_border.raw())
                + i64::from(it.margin[m_after].raw())
                + i64::from(c_gap[a].raw());

            let free_cross =
                i64::from(final_line_cross.raw()) - i64::from(final_cross.raw()) - it.margin_sum(b);
            let auto_cb = it.auto_side(c_before);
            let auto_ca = it.auto_side(c_after);
            let delta_cross = if auto_cb || auto_ca {
                cold_path();
                if auto_cb {
                    free_cross.max(0) / (1 + i64::from(auto_ca))
                } else {
                    0
                }
            } else {
                cross_offset(it.align, false, free_cross)
            };
            let cross_pos = line.offset + i64::from(it.margin[c_before].raw()) + delta_cross;
            let [px, py] = if a == 0 {
                [main_pos, cross_pos]
            } else {
                [cross_pos, main_pos]
            };
            let flow_offset = LayoutPoint {
                x: origin[0] + unit(px),
                y: origin[1] + unit(py),
            };
            let offset = if it.has_rel_inset() {
                cold_path();
                let cs_rel = tree.style(it.node);
                let shift = relative_offset(
                    cs_rel.inset,
                    [Some(inner[0]), c_definite[1].then_some(inner[1])],
                    Writing::default(),
                    calc,
                )
                .ok()?;
                LayoutPoint {
                    x: flow_offset.x + shift.x,
                    y: flow_offset.y + shift.y,
                }
            } else {
                flow_offset
            };

            let (child_id, child_overflow, child_bl, child_proof) = if it.is_container() {
                let cid = guard.take(idx).unwrap();
                (cid, it.prebuilt_overflow, it.baselines, it.prebuilt_proof)
            } else {
                let mut child_baseline = it.baselines.first;
                let content_h = (h - it.edges[1]).max(ZERO);
                if it.is_leaf() && content_h < it.nat_h {
                    cold_path();
                    let src = tree.leaf_source(it.node).flatten()?;
                    // Only the general solver reports the lines that show below a box.
                    if shows_overflow(src.as_ref(), tree, it.node) {
                        return None;
                    }
                    if src.baseline_stays_in_box() {
                        let bottom = content_h + it.padding.top + it.border.top;
                        child_baseline = child_baseline.min(Some(bottom));
                    }
                }
                let cinfo = tree.node_info(it.node);
                let child_space = support::leaf_layout_space(
                    ctx,
                    space,
                    m,
                    single_line,
                    it,
                    cinfo.style,
                    final_cross,
                );
                let ratio_definite_h = a == 0
                    && it.has_ratio()
                    && !it.is_leaf()
                    && (c_definite[0] || it.basis_definite());
                let cproof = if child_space.fixed[1].is_some_and(|(_, d)| d.0)
                    || it.size[1].is_some()
                    || ratio_definite_h
                {
                    HeightProof::Definite
                } else {
                    HeightProof::Measured
                };
                let cov = LayoutRect {
                    width: w,
                    height: h,
                    ..Default::default()
                };
                let bls = Baselines {
                    first: child_baseline,
                    last: child_baseline,
                };
                let slot = prev.map(|pf| (pf, idx));
                let reused = cold.reuse_slot(ctx.arena, slot, (it.node, &cinfo), &child_space);
                let cid = if let Some(id) = reused {
                    cold_path();
                    it.set_obs_reused_prev(true);
                    it.set_given(&child_space);
                    it.obs_serial = 0;
                    id
                } else {
                    it.set_obs_reused_prev(false);
                    it.obs_serial = if cold.recording_obs() {
                        it.set_given(&child_space);
                        cold.alloc_serial()
                    } else {
                        0
                    };
                    let size = LayoutSize {
                        width: w,
                        height: h,
                    };
                    let bfc_block_offset =
                        (!it.is_leaf() && it.child_display == Display::Block).then_some(ZERO);
                    ctx.arena.insert_childless(
                        (it.node, &cinfo),
                        &child_space,
                        size,
                        it.padding,
                        bls,
                        bfc_block_offset,
                        cproof,
                    )
                };
                (cid, cov, bls, cproof)
            };
            if cold.recording_obs() {
                cold_path();
                record_flex_child_obs(
                    node,
                    my_serial,
                    keeps_run,
                    a,
                    b,
                    single_line,
                    c_inner,
                    c_definite,
                    it,
                    child_id,
                    ctx,
                    cold,
                );
            }
            proved &= child_proof != HeightProof::Unproved;
            if can_bookmark {
                cold_path();
                can_bookmark = patch::flex_item_bookmark_ok(
                    s,
                    tree.style(it.node),
                    child_overflow,
                    offset,
                    h,
                    c_pad[3] + c_border.left,
                    inner[0],
                    child_proof,
                );
            }
            placed.push_retained(PlacedChild {
                offset,
                fragment: child_id,
            });
            if let Some(port) = scroll_port {
                bounds.include_reachable(child_overflow, offset, port, scroll_axes);
                bounds.include_flow(
                    flow_offset,
                    LayoutSize {
                        width: w,
                        height: h,
                    },
                    physical_sides(it.margin),
                    physical_sides(c_pad),
                    scroll_axes,
                );
            } else {
                bounds.include(child_overflow, offset);
            }
            if li == 0 && idx == edge(reversed) {
                baselines.first = Some(flow_offset.y + child_bl.first.unwrap_or(h));
            }
            if li == num_lines - 1 && idx == edge(!reversed) {
                baselines.last = Some(flow_offset.y + child_bl.last.unwrap_or(h));
            }
        }
    }

    if m.abs_count > 0 {
        cold_path();
        place_simple_abs_children(
            node,
            my_serial,
            s,
            space.env,
            size,
            [physical_sides(c_pad), c_border],
            kids,
            ctx,
            cold,
            budget,
            depth,
            &mut placed,
            &mut bounds,
        )?;
    }
    let total_children = n + m.abs_count;
    budget.charge((total_children as u32).saturating_mul(3).saturating_add(3));
    #[cfg(debug_assertions)]
    {
        budget.layout_work.flex_items += n as u32;
        budget.layout_work.child_questions += total_children as u32;
    }

    let scroll = bounds.finish(s, size, scroll_axes);
    let overflow = scroll.as_deref().map_or_else(
        || bounds.border_overflow(size),
        |sc| sc.border_overflow(size),
    );
    let proof = if c_definite[1] && c_inner[1] == Some(inner[1]) {
        HeightProof::Definite
    } else if proved {
        HeightProof::Measured
    } else {
        HeightProof::Unproved
    };
    let frag = Fragment {
        node,
        key: key.unwrap_or_default(),
        size,
        overflow,
        scroll,
        proof,
        padding: physical_sides(c_pad),
        border: c_border,
        baselines,
        children: placed.finish(),
        ..Default::default()
    };
    let id = if key.is_some() {
        ctx.arena.insert(frag)
    } else {
        ctx.arena
            .insert_in_space(space, info.deps, info.hints, info.epoch, frag)
    };
    if cold.recording_obs() {
        cold_path();
        cold.set_last_serial(my_serial);
        if can_bookmark && proved && total_children == kids.len() {
            cold.record_bookmark(node, id, my_serial);
        }
    }
    Some(id)
}
