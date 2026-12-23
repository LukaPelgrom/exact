//! Fragmentation contexts whose inner offers cannot be recovered from one unbroken layout.
use exact_layout::*;

pub(super) fn column_item(tree: &dyn LayoutTree, node: NodeKey) -> Result<(), LayoutRefusal> {
    let s = tree.style(node);
    if s.leaf_sizing == LeafSizing::Button {
        exact_layout_block::check_button_contents(tree, node)?;
    }
    if s.size[1] == LengthValue::Auto
        && tree.parent(node).is_some_and(|p| {
            let outer = tree.style(p);
            outer.leaf_sizing == LeafSizing::Button
                && outer.display == Display::Flex
                && outer.size[1] == LengthValue::Auto
        })
        && tree.children(node).iter().any(|&child| {
            let style = tree.style(child);
            style.leaf_sizing == LeafSizing::Button
                && style.display != Display::None
                && !exact_layout_block::positioned(style)
                && style.size[1].is_percentage_in(tree.calc_table())
                && tree.children(child).iter().any(|&n| {
                    tree.style(n).display != Display::None
                        && !exact_layout_block::positioned(tree.style(n))
                })
        })
    {
        return Err(LayoutRefusal::UnsupportedFragmentation(
            "percentage-height control sizing its own column flex item",
        ));
    }
    if s.is_scroll_container()
        && s.size[1] == LengthValue::Auto
        && s.column_style().fill == ColumnFill::Auto
        && tree.parent(node).is_some_and(|p| {
            let s = tree.style(p);
            s.display == Display::Flex && s.flex_direction.is_column()
        })
    {
        let children = tree.children(node);
        if children
            .iter()
            .any(|&n| tree.style(n).size[1].is_percentage())
            && children.iter().any(|&n| {
                let s = tree.style(n);
                s.size[0].is_percentage()
                    && matches!(s.size[1], LengthValue::Px(_))
                    && (tree.paragraph_limit(n).is_some()
                        || tree
                            .children(n)
                            .iter()
                            .any(|&c| tree.paragraph_limit(c).is_some()))
            })
        {
            return Err(LayoutRefusal::UnsupportedFragmentation(
                "intrinsic column flex item with percentage and clamped contents",
            ));
        }
    }
    Ok(())
}

pub(super) fn fragment_child(
    tree: &dyn LayoutTree,
    column: NodeKey,
    node: NodeKey,
    parent: NodeKey,
) -> Result<(), LayoutRefusal> {
    let s = tree.style(node);
    let outer = tree.style(column);
    if parent == column
        && s.size[1].is_percentage()
        && s.column_style().breaks[0] == ColumnBreak::Force
        && !tree.text(node).is_empty()
        && outer.size[1] == LengthValue::Auto
        && outer.column_style().fill == ColumnFill::Auto
        && tree
            .parent(column)
            .is_some_and(|p| tree.style(p).display == Display::Flex)
    {
        return Err(LayoutRefusal::UnsupportedFragmentation(
            "forced percentage paragraph in an automatic column flex item",
        ));
    }
    if s.leaf_sizing == LeafSizing::Button
        && s.column_style().breaks.contains(&ColumnBreak::Force)
        && parent != column
        && !matches!(tree.style(parent).padding[0], LengthValue::Px(0.))
        && matches!((s.size[1], tree.style(column).size[1]), (LengthValue::Px(h), LengthValue::Px(cap)) if h > cap)
    {
        return Err(LayoutRefusal::UnsupportedFragmentation(
            "forced oversized control inside a decorated column fragment",
        ));
    }
    if s.leaf_sizing == LeafSizing::Button
        && s.size[1].is_percentage()
        && matches!(s.display, Display::Flex | Display::Grid)
    {
        let mut pending = tree.children(node).to_vec();
        while let Some(child) = pending.pop() {
            let inner = tree.style(child);
            if inner.display == Display::None {
                continue;
            }
            if inner.leaf_sizing == LeafSizing::Button && inner.size[1].is_percentage() {
                return Err(LayoutRefusal::UnsupportedFragmentation(
                    "percentage-sized nested button in fragmented flow",
                ));
            }
            if inner.leaf_sizing != LeafSizing::Button {
                pending.extend(tree.children(child));
            }
        }
    }
    Ok(())
}

/// A nested automatic track can take its height from the far edge of an
/// absolute box whose inline position comes from that same track.
pub(super) fn nested_positioned_height(tree: &dyn LayoutTree, node: NodeKey) -> bool {
    tree.children(node).iter().copied().any(|inner| {
        let s = tree.style(inner);
        s.establishes_columns()
            && s.position == Position::Relative
            && s.size[1] == LengthValue::Auto
            && tree.children(inner).iter().copied().any(|child| {
                let s = tree.style(child);
                s.display != Display::None
                    && s.position == Position::Absolute
                    && s.inset[1] == LengthValue::Auto
                    && s.inset[3] == LengthValue::Auto
                    && matches!(s.inset[0], LengthValue::Px(_))
                    && matches!(s.size[1], LengthValue::Px(_))
            })
    })
}

/// The baseline of a scrolling flex item may come from a later track. A
/// padded paragraph divided there needs the baseline of its first line.
pub(super) fn column_baseline(
    ctx: &StepContext<'_>,
    columns: &[RecordedColumn],
) -> Result<(), LayoutRefusal> {
    let style = ctx.tree.style(ctx.node);
    if columns.len() < 3 || !style.is_scroll_container() {
        return Ok(());
    }
    let Some(parent) = ctx.tree.parent(ctx.node) else {
        return Ok(());
    };
    let row = ctx.tree.style(parent);
    if row.display != Display::Flex
        || row.flex_direction.is_column()
        || !(style.align_self == AlignSelf::Baseline
            || style.align_self == AlignSelf::Auto && row.align_items == AlignItems::Baseline)
    {
        return Ok(());
    }
    for (track, column) in columns.iter().enumerate() {
        for p in &column.pieces {
            let first = ctx.arena.get(p.fragment);
            let s = ctx.tree.style(first.node);
            if exact_layout_block::positioned(s)
                || s.float != FloatSide::None
                || first.baselines.first.is_none()
            {
                continue;
            }
            if track > 0
                && first.index == 0
                && first.lines.is_some()
                && first.padding.top > LayoutUnit::ZERO
                && columns.get(track + 1).is_some_and(|next| {
                    next.pieces.iter().any(|q| {
                        let continuation = ctx.arena.get(q.fragment);
                        continuation.node == first.node && continuation.index > 0
                    })
                })
            {
                return Err(LayoutRefusal::UnsupportedFragmentation(
                    "baseline of a padded paragraph starting in a later scrolling column",
                ));
            }
            return Ok(());
        }
    }
    Ok(())
}
