//! Simple `position: absolute` child placement and abs-only flex container fast path.
use super::patch::solve_child_container;
use super::support::{
    scroll_axes, simple_childless_box, simple_max_content_width, zero_gutter_overflow,
    SubtreeCheck, ALLOW_BLOCK, ALLOW_GRID,
};
use crate::alignment::{cross_packing, Packing};
use crate::geometry::*;
use crate::intrinsic::simple_min_content_width;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

#[inline]
pub(super) fn abs_child_is_simple(
    tree: &dyn LayoutTree,
    ch: NodeKey,
    cinfo: &NodeInfo<'_>,
    depth: u8,
    allowed: u8,
) -> SubtreeCheck {
    let cs = cinfo.style;
    let has_kids = !cinfo.children.is_empty();
    let is_grid = cs.display == Display::Grid;
    if (!matches!(cs.display, Display::Block | Display::Flex) && !(is_grid && has_kids))
        || !(cs.has_simple_absolute_sizing() || aligned_without_stretch(cs))
        || cinfo.has_text
        || cinfo.deps.nan_lengths != 0
    {
        return SubtreeCheck::No;
    }
    if has_kids {
        let solver_ok = match cs.display {
            Display::Block => (allowed & ALLOW_BLOCK) != 0,
            Display::Grid => (allowed & ALLOW_GRID) != 0,
            _ => true,
        };
        if !solver_ok
            || cinfo.has_leaf
            || !zero_gutter_overflow(cs)
            || is_grid && !non_scrolling_overflow(cs)
            || (cs.size[0] == LengthValue::Auto
                && (cs.inset[3] == LengthValue::Auto || cs.inset[1] == LengthValue::Auto)
                && !shrinks_to_max_content(cs))
        {
            return SubtreeCheck::No;
        }
        if depth == 0 {
            SubtreeCheck::TooDeep
        } else {
            SubtreeCheck::Yes(1)
        }
    } else {
        simple_childless_box(tree, ch, cinfo, allowed)
    }
}

/// Lays out and places the absolute children `abs_child_is_simple` admitted.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn place_simple_abs_children(
    parent_node: NodeKey,
    parent_run: u64,
    parent: &BoxStyle,
    env: EnvRevision,
    parent_size: LayoutSize,
    [parent_padding, _]: [LayoutSides; 2],
    kids: &[NodeKey],
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
    placed: &mut PlacedChildren<'_>,
    bounds: &mut ScrollContent,
) -> Option<()> {
    let tree = ctx.tree;
    let port = parent
        .is_scroll_container()
        .then(|| parent.scrollport(parent_size));
    let run = (Solver::Flex, (parent_run, false));
    let containing = AbsoluteParent::new((parent_node, parent), run, env, parent_size);
    let cb = containing.containing_block;
    let content = LayoutRect {
        x: cb.x + parent_padding.left,
        y: cb.y + parent_padding.top,
        width: cb.width - parent_padding.left - parent_padding.right,
        height: cb.height - parent_padding.top - parent_padding.bottom,
    };
    let prev = cold.prev;

    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None || cs.position != Position::Absolute {
            continue;
        }
        let automatic = |side: usize| cs.inset[side] == LengthValue::Auto;
        let entry = (automatic(3) && automatic(1) || automatic(0) && automatic(2))
            .then(|| static_entry(parent, ch, cs, content));
        let mut abs = containing.resolve(cs, entry, tree.calc_table())?;
        let solver = cs.display.child_solver();
        let (id, child_run, child) = if cinfo.children.is_empty() {
            cold.solve_childless_absolute(ctx, (ch, &cinfo), &mut abs)?
        } else {
            if abs.shrinks {
                // The shrink-to-fit width is the max-content width when that fits
                // (CSS Positioned Layout 3 §5.1); otherwise it reads min-content too.
                if !shrinks_to_max_content(cs)
                    || crate::intrinsic::holds_wrapping_column(tree, ctx.arena, ch)
                {
                    return None;
                }
                let mut w = simple_max_content_width(ch, env, ctx, cold, budget, depth)?;
                if w > abs.room[0] {
                    w = simple_min_content_width(ch, env, ctx, cold, budget, depth)?
                        .max(abs.room[0]);
                }
                abs.space.available[0] = Available::Definite(w);
            }
            let slot = prev.map(|pf| (pf, placed.len()));
            let reused = cold.reuse_child(ctx, slot, (ch, &cinfo), &abs.space);
            let (id, child_run) = if let Some((id, _)) = reused {
                (id, 0)
            } else {
                let child_prev = slot.and_then(|(pf, i)| ctx.arena.prev_child_at(pf, i, ch));
                let id = solve_child_container(
                    ch,
                    cs.display,
                    &abs.space,
                    ctx,
                    cold,
                    child_prev.map(|(id, _)| id),
                    budget,
                    depth,
                    false,
                )?;
                (id, cold.last_serial())
            };
            (id, child_run, ctx.arena.read_child(id, cs)?)
        };
        let answer = (id, child_run, false);
        let item = cold.place_absolute(ctx, &containing, (ch, solver), &abs, answer, child.size);
        placed.push_retained(item);
        if let Some(port) = port {
            bounds.include_reachable(child.overflow, item.offset, port, scroll_axes(parent));
        } else {
            bounds.include(child.overflow, item.offset);
        }
    }
    Some(())
}

/// Fast path for a simple `position != static` flex container with zero in-flow items
/// and only simple `position: absolute` empty/leaf/container children.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn solve_abs_only_flex(
    node: NodeKey,
    s: &BoxStyle,
    space: &ConstraintSpace,
    key: Option<(SpaceId, Epoch)>,
    kids: &[NodeKey],
    abs_count: usize,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<FragmentId> {
    let tree = ctx.tree;
    let c = Container::new(s, space, tree.calc_table()).ok()?;
    let w_inner = c.used_inner(0, ZERO);
    let h_inner = c.used_inner(1, ZERO);
    let size = LayoutSize {
        width: w_inner + c.metrics.edges[0],
        height: h_inner + c.metrics.edges[1],
    };
    let rec_obs = cold.recording_obs();
    let my_serial = if rec_obs { cold.alloc_serial() } else { 0 };
    let mut placed = PlacedChildren::with_hint(ctx.arena, abs_count);
    let mut bounds = ScrollContent::default();
    place_simple_abs_children(
        node,
        my_serial,
        s,
        space.env,
        size,
        [c.metrics.padding, c.metrics.border],
        kids,
        ctx,
        cold,
        budget,
        depth,
        &mut placed,
        &mut bounds,
    )?;
    budget.charge((abs_count as u32) * 3 + 3);
    #[cfg(debug_assertions)]
    {
        budget.layout_work.child_questions += abs_count as u32;
    }
    let scroll = bounds.finish(s, size, scroll_axes(s));
    let overflow = scroll.as_deref().map_or_else(
        || bounds.border_overflow(size),
        |sc| sc.border_overflow(size),
    );
    let definite = c.definite[1] && (c.ratio_axis != Some(1) || c.definite[0]);
    let proof = if definite && c.inner[1] == Some(h_inner) {
        HeightProof::Definite
    } else {
        HeightProof::Measured
    };
    let frag = Fragment {
        node,
        size,
        overflow,
        scroll,
        proof,
        padding: c.metrics.padding,
        border: s.border,
        children: placed.finish(),
        ..Default::default()
    };
    let id = ctx
        .arena
        .insert_box(key, space, &tree.node_info(node), frag);
    if rec_obs {
        cold.set_last_serial(my_serial);
    }
    Some(id)
}

/// Whether a positioned box's automatic width is its max-content width whenever that
/// fits: a block or flex container with no maximum width, a zero or automatic minimum (a bound
/// changes the fit), no stretch keyword and no aspect ratio.
fn shrinks_to_max_content(cs: &BoxStyle) -> bool {
    matches!(cs.display, Display::Block | Display::Flex)
        && (cs.min_size[0] == LengthValue::Auto || cs.min_size[0].is_zero_px())
        && cs.max_size[0] == LengthValue::Auto
        && !cs.uses_stretch(0)
        && cs.aspect_ratio.is_none()
}

/// Whether only its self-alignment keeps a box from simple absolute sizing, and nothing
/// reads that alignment's size: it changes one only between opposing insets.
fn aligned_without_stretch(cs: &BoxStyle) -> bool {
    (cs.inset[0] == LengthValue::Auto || cs.inset[2] == LengthValue::Auto)
        && cs.position == Position::Absolute
        && cs.writing == Writing::default()
        && cs.aspect_ratio.is_none()
        && cs.block.is_none()
        && !cs.margin.contains(&LengthValue::Auto)
        && cs.grid_item == GridItemStyle::default()
        && (0..2).all(|axis| !cs.uses_stretch(axis) && !cs.uses_intrinsic_keyword(axis))
}

/// The static position of a box with both insets of an axis automatic: the sole item of
/// its flex container, aligned in the content box (CSS Flexbox 1 §4.1).
fn static_entry(parent: &BoxStyle, node: NodeKey, cs: &BoxStyle, content: LayoutRect) -> OutOfFlow {
    let a = usize::from(parent.flex_direction.is_column());
    let reversed = parent.flex_direction.is_reverse();
    let mut align = [StaticAlignment::Near; 2];
    align[a] =
        Packing::justify(parent.justify_content, reversed).static_alignment(reversed, reversed);
    let cross = match cs.alignment_in(parent) {
        AlignItems::Baseline => AlignItems::Start,
        AlignItems::LastBaseline => AlignItems::End,
        other => other,
    };
    align[1 - a] = cross_packing(cross, false).static_alignment(false, false);
    OutOfFlow {
        node,
        static_position: LayoutPoint {
            x: content.x,
            y: content.y,
        },
        static_writing: Writing::default(),
        static_rect: Some(StaticPositionRect {
            size: LayoutSize {
                width: content.width,
                height: content.height,
            },
            align,
        }),
        containing_block: None,
    }
}
