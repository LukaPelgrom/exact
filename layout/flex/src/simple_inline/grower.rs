//! The only growing item of a column of definite height. Its flex base size is the height of
//! its content, but where the content fits it grows to the height its siblings leave whatever
//! that size is (CSS Flexbox 1 §9.7). So it is laid out at that height first, and its content
//! height is then added up from the layouts of its items.
use super::support::grows;
use super::*;

/// How deep growing items inside each other are followed.
const LEVELS: u8 = 16;

/// Whether `node`, an item of a column, is laid out at the height left to it first.
pub(super) fn lays_out_once(tree: &dyn LayoutTree, kids: &[NodeKey], node: NodeKey) -> bool {
    let s = tree.style(node);
    s.flex_grow >= 1.
        && kids.iter().filter(|&&ch| grows(tree, ch)).count() == 1
        && adds_up(tree, node, LEVELS)
}

/// Whether `node` is a column whose content height [`content_height`] can add up: no item
/// reads the height the column is given.
fn adds_up(tree: &dyn LayoutTree, node: NodeKey, levels: u8) -> bool {
    let s = tree.style(node);
    let px = |v| matches!(v, LengthValue::Px(_));
    let px_or_auto = |v| px(v) || v == LengthValue::Auto;
    s.display == Display::Flex
        && s.flex_direction.is_column()
        && s.flex_wrap == FlexWrap::Nowrap
        && s.writing.mode == WritingMode::HorizontalTb
        && s.aspect_ratio.is_none()
        && [s.flex_basis, s.size[1], s.max_size[1]] == [LengthValue::Auto; 3]
        && px_or_auto(s.min_size[1])
        && px(s.gap[1])
        && s.gutter_extent(1) == ZERO
        && tree.children(node).iter().all(|&ch| {
            let info = tree.node_info(ch);
            let cs = info.style;
            if cs.display == Display::None || !in_flow(cs) {
                return true;
            }
            if ![cs.flex_basis, cs.size[1], cs.min_size[1], cs.max_size[1]]
                .into_iter()
                .all(px_or_auto)
            {
                return false;
            }
            let automatic = [cs.flex_basis, cs.size[1]] == [LengthValue::Auto; 2];
            if cs.flex_grow == 0. {
                !automatic || !info_may_read_basis(&info, 1)
            } else if automatic {
                levels > 0 && adds_up(tree, ch, levels - 1)
            } else {
                cs.aspect_ratio.is_none()
                    && !cs.automatic_content_minimum(1)
                    && cs.gutter_extent(1) == ZERO
            }
        })
}

/// The border-box height that the content of a column gives it, from its layout `id` at a
/// given height. `None` where items may have shrunk. The column [`adds_up`].
fn content_height(tree: &dyn LayoutTree, arena: &FragmentArena, id: FragmentId) -> Option<U> {
    let calc = tree.calc_table();
    arena.with(id, |f| {
        let s = tree.style(f.node);
        let edges = |f: &Fragment, i: fn(LayoutSides) -> U| i(f.padding) + i(f.border);
        let vertical = |f: &Fragment| edges(f, |e| e.top) + edges(f, |e| e.bottom);
        let width = f.size.width - edges(f, |e| e.left) - edges(f, |e| e.right);
        let mut sum = i64::from(vertical(f).raw());
        let (mut items, mut shrinks) = (0, false);
        for child in f.children.iter() {
            arena.with(child.fragment, |c| {
                let cs = tree.style(c.node);
                if cs.display == Display::None || !in_flow(cs) {
                    return Some(());
                }
                items += 1;
                shrinks |= cs.flex_shrink > 0.;
                for margin in [cs.margin[0], cs.margin[2]] {
                    let margin = resolve_length(margin, Some(width), calc).ok()?;
                    sum += margin.map_or(0, |v| i64::from(v.raw()));
                }
                let height = if cs.flex_grow == 0. {
                    c.size.height
                } else {
                    let px = |v| resolve_border_axis(v, None, cs.box_sizing, vertical(c), calc);
                    let base = match px(cs.flex_basis)?.or(px(cs.size[1])?) {
                        Some(base) => base,
                        None => content_height(tree, arena, child.fragment)?,
                    };
                    let base = px(cs.max_size[1])?.map_or(base, |max| base.min(max));
                    px(cs.min_size[1])?.map_or(base, |min| base.max(min))
                };
                sum += i64::from(height.raw());
                Some(())
            })?;
        }
        let gap = resolve_length(s.gap[1], None, calc).ok()??;
        sum += i64::from(gap.raw()) * (items - 1).max(0);
        // Items that shrank fill the column.
        if shrinks && sum >= i64::from(f.size.height.raw()) {
            return None;
        }
        let height = LayoutSum::from_raw(sum).saturate_to_unit();
        let min = resolve_border_axis(s.min_size[1], None, s.box_sizing, vertical(f), calc)?;
        Some(min.map_or(height, |min| height.max(min)))
    })
}

/// Lays out the item, for which [`lays_out_once`] holds, and sets its flex base size. Returns
/// whether it is laid out at its final height.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn lay_out_grower(
    idx: usize,
    it: &mut SimpleItem,
    line: &mut SimpleLine,
    guard: &mut PrebuiltGuard<'_>,
    m: &ContainerMetrics,
    env: EnvRevision,
    ctx: &StepContext<'_>,
    calc: &CalcTable,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<bool> {
    let (tree, arena, prev) = (ctx.tree, ctx.arena, cold.prev);
    let cs = tree.style(it.node);
    let siblings = line.hyp_sum - i64::from(it.hypothetical.raw());
    let left = i64::from(m.c_inner[1]?.raw()) - siblings;
    // Content that was taller than that the last time most likely still is.
    let outgrew = prev
        .and_then(|prev| arena.prev_child_at(prev, idx, it.node))
        .is_some_and(|(id, _)| {
            let height = arena.with(id, |f| f.size.height);
            i64::from(height.raw()) > left + i64::from(it.edges[1].raw())
        });
    let mut content = None;
    if left >= i64::from(it.hypothetical.raw()) && !outgrew {
        it.target = unit(left);
        let space = child_layout_space(env, m, it, true, None);
        let id = resolve_flex_child_container(
            it, idx, &space, prev, None, ctx, calc, cold, budget, depth,
        )?;
        let settled = it.read_layout(arena, id, cs);
        guard.set(idx, id);
        if !settled {
            return None;
        }
        content = content_height(tree, arena, id);
    }
    let settled = content.is_some_and(|height| height <= it.target + it.edges[1]);
    if content.is_none() {
        cold_path();
        it.set_reads_definite_main(info_may_read_basis(&tree.node_info(it.node), 1));
        let mut space = child_layout_space(env, m, it, false, Some(it.cross_known.get()?));
        space.percent_basis = m.item_basis;
        let again = guard.ids[idx];
        let id = resolve_flex_child_container(
            it, idx, &space, prev, again, ctx, calc, cold, budget, depth,
        )?;
        let laid_out = it.read_layout(arena, id, cs);
        guard.set(idx, id);
        if !laid_out || it.prebuilt_proof == HeightProof::Unproved {
            return None;
        }
        content = Some(it.prebuilt_size[1]);
    }
    it.base = if settled {
        it.target
    } else {
        (content? - it.edges[1]).max(ZERO)
    };
    if cs.automatic_content_minimum(1) {
        it.set_needs_auto_min(false);
        it.min_content_main = if settled { ZERO } else { it.base };
    }
    let hyp = it.base.max(it.min_content_main);
    line.hyp_sum = siblings + i64::from(hyp.raw());
    line.grow_clamped |= hyp != it.base;
    it.hypothetical = hyp;
    it.target = hyp;
    Some(settled)
}
