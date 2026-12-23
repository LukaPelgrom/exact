//! Simple `position: absolute` child placement for the cold block fast path.
use super::super::geometry::*;
use super::{place_child, zero_gutter_overflow};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

/// Places the absolute children of `node`, whose border box is `size`, in the slots of
/// `placed` from `abs_start`. `run` is the block's serial and whether it keeps the
/// observations of its previous run.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn place_simple_abs_children(
    (node, sp, s): (NodeKey, &ConstraintSpace, &BoxStyle),
    size: LayoutSize,
    kids: &[NodeKey],
    abs_start: usize,
    run: (u64, bool),
    patching_list: bool,
    placed: &mut ChildList,
    overflow: &mut LayoutRect,
    mut scroll: Option<(&mut ScrollContent, LayoutRect)>,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<()> {
    let tree = ctx.tree;
    let containing = AbsoluteParent::new((node, s), (Solver::Block, run), sp.env, size);
    let prev = cold.prev;
    let allow_leaf = cold.has_builtin_leaf();
    let mut abs_idx = 0usize;

    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None || cs.position != Position::Absolute {
            continue;
        }
        if !cs.has_simple_absolute_sizing()
            || cs.hypothetical_inline
            || cinfo.has_text
            || cinfo.deps.nan_lengths != 0
            || !zero_gutter_overflow(cs)
            || (cinfo.children.is_empty() && childless_needs_tracks(cs))
            || !matches!(
                cs.display,
                Display::Block
                    | Display::Flex
                    | Display::Grid
                    | Display::GridLanes
                    | Display::Inline
            )
        {
            return None;
        }
        let mut abs = containing.resolve(cs, None, tree.calc_table())?;
        let slot = abs_start + abs_idx;
        abs_idx += 1;
        let (cid, child_run, in_slot, child) = if !cinfo.children.is_empty() {
            let is_grid = matches!(cs.display, Display::Grid | Display::GridLanes);
            // An automatic width with an automatic inset shrinks to fit the content.
            if abs.shrinks || cinfo.has_leaf || (is_grid && !non_scrolling_overflow(cs)) {
                return None;
            }
            let prev_slot = prev.map(|pf| (pf, slot));
            let (cid, child_run, in_slot) =
                cold.layout_child(ctx, (ch, &cinfo), abs.space, prev_slot, None, budget)?;
            (cid, child_run, in_slot, ctx.arena.read_child(cid, cs)?)
        } else {
            if abs.shrinks && sized_by_tracks(cs)[0]
                || tree.text_style(ch).properties.is_some()
                || cinfo.has_leaf
                    && (!allow_leaf
                        || cs.leaf_sizing.is_replaced()
                        || matches!(cs.leaf_sizing, LeafSizing::Block { .. }))
            {
                return None;
            }
            let (cid, child_run, child) =
                cold.solve_childless_absolute(ctx, (ch, &cinfo), &mut abs)?;
            (cid, child_run, false, child)
        };

        let solver = cs.display.child_solver();
        let answer = (cid, child_run, in_slot);
        let item = cold.place_absolute(ctx, &containing, (ch, solver), &abs, answer, child.size);
        if let Some((content, port)) = &mut scroll {
            content.include_reachable(child.overflow, item.offset, *port, [false; 2]);
        } else if has_scrollable_area(child.overflow) {
            extend_overflow(overflow, child.overflow, item.offset);
        }
        place_child(ctx.arena, placed, patching_list, slot, item);
    }
    Some(())
}
