//! Reuse of an item's natural height after the parent assigns its block size.
use crate::*;

/// The natural-height probe has no row basis. Stretch sizes and limits
/// depend on that basis in the same way as percentages.
pub fn row_basis_independent(deps: &SubtreeDeps) -> bool {
    deps.percentage[1] == 0 && deps.calc[1] == 0
}

fn row_track_independent(track: &GridTrackSize, calc: &CalcTable) -> bool {
    match track {
        GridTrackSize::Auto | GridTrackSize::MinContent | GridTrackSize::MaxContent => true,
        GridTrackSize::Length(v) | GridTrackSize::FitContent(v) => !v.reads_basis(calc),
        GridTrackSize::MinLength([a, b]) => !a.reads_basis(calc) && !b.reads_basis(calc),
        GridTrackSize::MinMax(pair) => {
            row_track_independent(&pair.0, calc) && row_track_independent(&pair.1, calc)
        }
        GridTrackSize::Fr(_) => false,
    }
}

fn automatic_height(s: &BoxStyle, calc: &CalcTable, allow_fixed_min: bool) -> bool {
    s.aspect_ratio.is_none()
        && s.size[1] == LengthValue::Auto
        && (min_block_is_zero_or_unresolved(s, calc)
            || (allow_fixed_min
                && matches!(resolve_minimum(s.min_size[1], None, calc), Ok(Some(v)) if v >= LayoutUnit::ZERO)))
        && s.max_size[1] == LengthValue::Auto
}

#[inline]
fn length_reads_block(l: LengthValue, calc: &CalcTable) -> bool {
    l != LengthValue::Auto && !l.is_nonneg_finite_px() && (l.reads_basis(calc) || l.is_stretch())
}

fn track_reads_block(track: &GridTrackSize, calc: &CalcTable) -> bool {
    match track {
        GridTrackSize::Length(l) | GridTrackSize::FitContent(l) => length_reads_block(*l, calc),
        GridTrackSize::MinLength([a, b]) => {
            length_reads_block(*a, calc) || length_reads_block(*b, calc)
        }
        GridTrackSize::MinMax(pair) => {
            track_reads_block(&pair.0, calc) || track_reads_block(&pair.1, calc)
        }
        _ => false,
    }
}

/// Whether a box in `node`'s subtree can resolve a percentage or calc length along `axis`.
/// The summary counts a `flex-basis` along the item's own direction and not its parent's,
/// so an item of a column can read a height that the summary counts as a width.
pub fn may_read_basis(tree: &dyn LayoutTree, node: NodeKey, axis: usize) -> bool {
    info_may_read_basis(&tree.node_info(node), axis)
}

#[inline]
pub fn info_may_read_basis(info: &NodeInfo<'_>, axis: usize) -> bool {
    info.deps.reads_basis(axis, false) || axis == 1 && may_hold_column_basis(info)
}

/// Whether a percentage that the summary counts as a width can be the `flex-basis` of a
/// column's item.
pub fn may_hold_column_basis(info: &NodeInfo<'_>) -> bool {
    info.deps.reads_basis(0, false) && info.hints.unproven_natural_height != 0
}

/// Whether an item of a column asks for the space its siblings leave, from a basis of `0%`. The
/// only growing one takes it whether that basis is its content height or zero.
pub fn fills_column(s: &BoxStyle, calc: &CalcTable) -> bool {
    s.flex_grow >= 1.
        && s.flex_basis.is_percentage()
        && resolve_length(s.flex_basis, Some(LayoutUnit::MAX), calc) == Ok(Some(LayoutUnit::ZERO))
}

/// Whether the only item of a column that is as tall as its content (`keeps_item_full`) has the
/// same height from its `height: 100%` as without it, and nothing else of it reads the column's.
pub fn is_full_height(s: &BoxStyle) -> bool {
    let given = |v: &LengthValue| *v == LengthValue::Auto || v.is_nonneg_finite_px();
    let no_edges = s.padding[0].is_zero_px()
        && s.padding[2].is_zero_px()
        && [s.border.top, s.border.bottom] == [LayoutUnit::ZERO; 2];
    s.size[1] == LengthValue::Percent(1.)
        && matches!(s.display, Display::Block | Display::Flex)
        && s.flex_wrap == FlexWrap::Nowrap
        && s.aspect_ratio.is_none()
        && [s.flex_basis, s.max_size[1]] == [LengthValue::Auto; 2]
        && [&s.min_size[1], &s.gap[1], &s.inset[0], &s.inset[2]]
            .into_iter()
            .all(given)
        && s.margin[0].is_zero_px()
        && s.margin[2].is_zero_px()
        && (s.box_sizing == BoxSizing::BorderBox || no_edges)
}

/// Whether nothing makes the column `s` taller than its content: one that grows in its own
/// column can be.
pub fn keeps_item_full(s: &BoxStyle) -> bool {
    s.flex_grow == 0. && (s.min_size[1] == LengthValue::Auto || s.min_size[1].is_zero_px())
}

/// Whether `s`'s own block-axis properties read its parent's block percentage/calc basis,
/// attributing `flex_basis` to the parent's main axis rather than `s.flex_direction`.
pub fn own_reads_block_basis(s: &BoxStyle, parent_col_flex: bool, calc: &CalcTable) -> bool {
    if s.resolved_deps.percentage[1] != 0 || s.resolved_deps.calc[1] != 0 {
        return true;
    }
    let [i0, i1] = if s.writing.mode == WritingMode::HorizontalTb {
        [s.inset[0], s.inset[2]]
    } else {
        [s.inset[1], s.inset[3]]
    };
    if length_reads_block(s.size[1], calc)
        || length_reads_block(s.min_size[1], calc)
        || length_reads_block(s.max_size[1], calc)
        || length_reads_block(s.gap[1], calc)
        || length_reads_block(i0, calc)
        || length_reads_block(i1, calc)
        || (parent_col_flex && length_reads_block(s.flex_basis, calc))
    {
        return true;
    }
    if let GridFlowTolerance::Length(l) = s.grid_container.flow_tolerance {
        let row_lanes = s.grid.columns.is_empty()
            && s.grid_container.auto_repeat[0].is_none()
            && (!s.grid.rows.is_empty() || s.grid_container.auto_repeat[1].is_some());
        if !row_lanes && length_reads_block(l, calc) {
            return true;
        }
    }
    (!s.grid.rows.is_empty()
        || !s.grid_container.auto_tracks[1].is_empty()
        || s.grid_container.auto_repeat[1].is_some())
        && s.grid
            .rows
            .iter()
            .chain(&s.grid_container.auto_tracks[1])
            .chain(
                s.grid_container.auto_repeat[1]
                    .iter()
                    .flat_map(|r| &r.tracks),
            )
            .any(|t| track_reads_block(t, calc))
}

#[derive(Clone, Copy)]
enum Parent<'a> {
    Flex(Option<(&'a FragmentArena, u64)>),
    Grid,
}

impl Parent<'_> {
    fn cached(self, node: NodeKey) -> Option<bool> {
        match self {
            Self::Flex(Some((arena, gen))) => arena.natural_flag(node, gen, 0),
            _ => None,
        }
    }

    fn record(self, node: NodeKey, value: bool) {
        if let Self::Flex(Some((arena, gen))) = self {
            arena.set_natural_flag(node, gen, 0, value);
        }
    }
}

#[inline(never)]
pub fn natural_height_item(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
    s: &BoxStyle,
) -> bool {
    let cache = tree.natural_gen().map(|gen| (arena, gen));
    reusable(tree, Parent::Flex(cache), node, s, false, false, 64)
}

/// Natural-height invariance for a column flex item. When `s` is inflexible
/// (`flex-grow: 0; flex-shrink: 0`), its own non-intrinsic `min-height`/`max-height`
/// bounds resolve identically in a single `Layout` pass with `ignore_own_bounds[1] = false`.
#[inline(never)]
pub fn natural_height_column_item(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
    s: &BoxStyle,
    wide: bool,
    walk_budget: u16,
) -> bool {
    let cache = tree.natural_gen().map(|gen| (arena, gen));
    let inflexible = wide && s.flex_grow == 0. && s.flex_shrink == 0.;
    reusable(
        tree,
        Parent::Flex(cache),
        node,
        s,
        inflexible,
        wide,
        walk_budget,
    )
}

pub fn natural_grid_item(tree: &dyn LayoutTree, node: NodeKey, s: &BoxStyle) -> bool {
    reusable(tree, Parent::Grid, node, s, false, false, 64)
}

pub(crate) fn style_natural_ok(s: &BoxStyle, calc: &CalcTable, deps: &SubtreeDeps) -> bool {
    matches!(s.display, Display::Block | Display::Flex)
        && !s.uses_intrinsic_keyword(0)
        && !s.uses_intrinsic_keyword(1)
        && (s.display != Display::Flex
            || s.flex_wrap == FlexWrap::Nowrap
            || !s.flex_direction.is_column())
        // Sticky displacement is projected from the accepted flow geometry.
        // Absolute descendants contained inside the subtree see the same containing
        // block when the measured height holds; escaping ones are refused via out_of_flow.
        && s.position != Position::Fixed
        && s.float == FloatSide::None
        && s.writing.mode == WritingMode::HorizontalTb
        && matches!(s.leaf_sizing, LeafSizing::Intrinsic | LeafSizing::BlockText)
        && s.aspect_ratio.is_none()
        && (s.size[1] == LengthValue::Auto || s.size[1].is_nonneg_finite_px())
        && (s.min_size[1] == LengthValue::Auto || s.min_size[1].is_nonneg_finite_px())
        && (s.max_size[1] == LengthValue::Auto || s.max_size[1].is_nonneg_finite_px())
        && (s.flex_basis == LengthValue::Auto || s.flex_basis.is_nonneg_finite_px())
        && s.flex_item_keywords == FlexItemKeywords::default()
        && s.gutter_extent(0) == LayoutUnit::ZERO
        && s.gutter_extent(1) == LayoutUnit::ZERO
        && s.block.is_none()
        && deps.percentage[1] == 0
        && deps.calc[1] == 0
        && !s.gap[1].reads_basis(calc)
}

fn descendant_auto_height(s: &BoxStyle) -> bool {
    s.aspect_ratio.is_none()
        && s.size[1] == LengthValue::Auto
        && (s.min_size[1] == LengthValue::Auto || s.min_size[1].is_nonneg_finite_px())
        && (s.max_size[1] == LengthValue::Auto || s.max_size[1].is_nonneg_finite_px())
}

fn reusable(
    tree: &dyn LayoutTree,
    parent: Parent<'_>,
    node: NodeKey,
    s: &BoxStyle,
    allow_own_bounds: bool,
    wide: bool,
    walk_budget: u16,
) -> bool {
    let calc = tree.calc_table();
    let allow_min = matches!(parent, Parent::Grid) && s.display != Display::Grid;
    let root_ok = if allow_own_bounds {
        s.aspect_ratio.is_none()
            && s.size[1] == LengthValue::Auto
            && !s.has_intrinsic_bounds(1)
            && tree.deps(node).nan_lengths == 0
            && !s.gap[1].reads_basis(calc)
            && (s.display == Display::Flex
                || (s.display == Display::Block && s.align_content == AlignContent::Normal))
    } else {
        automatic_height(s, calc, allow_min)
    };
    if !root_ok {
        return false;
    }
    if !allow_own_bounds
        && matches!(
            s.position,
            Position::Static | Position::Relative | Position::Sticky
        )
        && tree.hints(node).unproven_natural_height == 0
    {
        return true;
    }
    if !allow_own_bounds && !wide {
        if let Some(result) = parent.cached(node) {
            return result;
        }
    }
    let result = s.writing.mode == WritingMode::HorizontalTb
        && if tree.has_measured_leaf(node) {
            !allow_own_bounds
                && tree
                    .leaf_source(node)
                    .flatten()
                    .is_some_and(|src| src.natural_block_is_final())
        } else {
            let mut budget = walk_budget;
            natural_box(
                tree,
                parent,
                node,
                s,
                12,
                &mut budget,
                allow_min,
                wide,
                true,
                false,
            )
        };
    if !allow_own_bounds && !wide {
        parent.record(node, result);
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn natural_box(
    tree: &dyn LayoutTree,
    parent: Parent<'_>,
    node: NodeKey,
    s: &BoxStyle,
    depth: u8,
    budget: &mut u16,
    allow_min: bool,
    wide: bool,
    is_root: bool,
    parent_col_flex: bool,
) -> bool {
    let calc = tree.calc_table();
    if !matches!(s.position, Position::Static | Position::Relative)
        || s.float != FloatSide::None
        || s.writing.mode != WritingMode::HorizontalTb
        || (!is_root
            && !if wide {
                descendant_auto_height(s)
            } else {
                automatic_height(s, calc, allow_min)
            })
        || s.gutter_extent(0) != LayoutUnit::ZERO
        || s.gutter_extent(1) != LayoutUnit::ZERO
        || s.block.is_some()
        || !tree.text(node).is_empty()
        || tree.text_style(node).properties.is_some()
    {
        return false;
    }
    if s.display == Display::Grid {
        // A row gives the grid a width that depends on the height of a column that breaks.
        return !finds_wrapping_column(tree, node, &mut 64, false, |_, _| true)
            && s.grid_container.auto_repeat[1].is_none()
            && !s.gap[1].reads_basis(calc)
            && row_basis_independent(tree.deps(node))
            && s.grid
                .rows
                .iter()
                .chain(&s.grid_container.auto_tracks[1])
                .all(|track| row_track_independent(track, calc));
    }
    let is_flex = s.display == Display::Flex
        && (s.flex_wrap == FlexWrap::Nowrap || !s.flex_direction.is_column());
    if depth == 0 || (s.display != Display::Block && !is_flex) {
        return false;
    }
    // A flex item must be independent of the block basis throughout its own
    // flow; fixed-height or contained positioned subtrees isolate their own.
    // A grid row can also reuse a fixed-height subtree that isolates it.
    let grid = matches!(parent, Parent::Grid);
    let children = tree.children(node);
    if s.gap[1].reads_basis(calc) {
        return false;
    }
    if !is_root
        && if wide {
            own_reads_block_basis(s, parent_col_flex, calc)
        } else {
            !row_basis_independent(&s.dependencies(calc))
        }
    {
        return false;
    }
    if children.is_empty() && !is_root && !row_basis_independent(tree.deps(node)) {
        return false;
    }
    if children.len() > usize::from(*budget) {
        return false;
    }
    *budget -= children.len() as u16;
    let col_flex = is_flex && s.flex_direction.is_column();
    for &c in children {
        let cs = tree.style(c);
        if cs.display == Display::None {
            continue;
        }
        if cs.float != FloatSide::None || cs.writing.mode != WritingMode::HorizontalTb {
            return false;
        }
        if cs.position == Position::Absolute {
            if s.position != Position::Relative
                || (grid
                    && (!row_basis_independent(tree.deps(c))
                        || !(tree.has_measured_leaf(c)
                            || (tree.children(c).is_empty() && tree.text(c).is_empty()))))
            {
                return false;
            }
            continue;
        }
        if !matches!(cs.position, Position::Static | Position::Relative) {
            return false;
        }
        // The offset of a relative box is a percentage of this box's height.
        if cs.position == Position::Relative
            && [cs.inset[0], cs.inset[2]]
                .iter()
                .any(|v| v.reads_basis(calc))
        {
            return false;
        }
        let col_px_basis = col_flex && cs.flex_basis.is_nonneg_finite_px();
        if col_flex && cs.flex_basis != LengthValue::Auto && !col_px_basis {
            return false;
        }
        let fixed_block_isolated = cs.aspect_ratio.is_none()
            && (matches!(resolve_length(cs.size[1], None, calc), Ok(Some(v)) if v >= LayoutUnit::ZERO)
                // A wrapping column in it can still take its width from a percentage height.
                || (col_px_basis
                    && !cs.automatic_content_minimum(1)
                    && !cs.size[1].reads_basis(calc)))
            && !cs.min_size[1].reads_basis(calc)
            && !cs.max_size[1].reads_basis(calc)
            && !cs.uses_intrinsic_keyword(1)
            && !cs.uses_stretch(1)
            && cs.flex_item_keywords == FlexItemKeywords::default()
            && cs.gutter_extent(0) == LayoutUnit::ZERO
            && cs.gutter_extent(1) == LayoutUnit::ZERO
            && cs.block.is_none()
            && matches!(cs.display, Display::Block | Display::Flex | Display::Grid);
        let child_ok = if tree.has_measured_leaf(c) {
            tree.leaf_source(c).flatten().is_some_and(|src| {
                !own_reads_block_basis(cs, col_flex, calc)
                    && cs.aspect_ratio.is_none()
                    && (cs.size[1] == LengthValue::Auto
                        || matches!(resolve_length(cs.size[1], None, calc), Ok(Some(v)) if v >= LayoutUnit::ZERO))
                    && (cs.min_size[1] == LengthValue::Auto
                        || if wide {
                            cs.min_size[1].is_nonneg_finite_px()
                        } else {
                            cs.min_size[1].is_zero_px()
                        })
                    && (cs.max_size[1] == LengthValue::Auto
                        || (wide && cs.max_size[1].is_nonneg_finite_px()))
                    && src.natural_block_is_final()
            })
        } else if tree.children(c).is_empty() && tree.text(c).is_empty() {
            let cdeps = tree.deps(c);
            (row_basis_independent(cdeps) || (wide && !own_reads_block_basis(cs, col_flex, calc)))
                && (!grid || cdeps.available_block == 0)
                && cs.gutter_extent(0) == LayoutUnit::ZERO
                && cs.gutter_extent(1) == LayoutUnit::ZERO
                && cs.block.is_none()
                && matches!(cs.display, Display::Block | Display::Flex | Display::Grid)
                && (cs.aspect_ratio.is_none()
                    || (col_flex
                        && cs.size[0] != LengthValue::Auto
                        && cs.size[1] == LengthValue::Auto
                        && min_block_is_zero_or_unresolved(cs, calc)))
        } else if fixed_block_isolated {
            true
        } else if cs.size[1] == LengthValue::Auto && tree.hints(c).unproven_natural_height == 0 {
            true
        } else if !if wide {
            descendant_auto_height(cs)
        } else {
            automatic_height(cs, calc, false)
        } {
            false
        } else if tree.hints(c).unproven_natural_height == 0
            // Cached for `c` as an item, whose own bounds its parent resolves.
            || (parent.cached(c) == Some(true) && !own_reads_block_basis(cs, col_flex, calc))
        {
            true
        } else {
            let ok = natural_box(
                tree,
                parent,
                c,
                cs,
                depth - 1,
                budget,
                false,
                wide,
                false,
                col_flex,
            );
            // A failed nested walk may only have run out of its parent's budget.
            if ok && !wide {
                parent.record(c, true);
            }
            ok
        };
        if !child_ok {
            return false;
        }
    }
    true
}

/// Whether an item's margin can be negative. It can take a wrapping row's max-content sum
/// below the min-content width of its widest item, which bounds it, so the row's max-content
/// width then reads both.
pub fn has_negative_margin(tree: &dyn LayoutTree, items: &[NodeKey]) -> bool {
    items.iter().any(|&item| {
        !tree.style(item).margin.iter().all(|m| match m {
            LengthValue::Auto => true,
            LengthValue::Px(v) => *v >= 0.,
            _ => false,
        })
    })
}

pub fn in_flow(s: &BoxStyle) -> bool {
    !matches!(s.position, Position::Absolute | Position::Fixed)
}

#[inline]
pub fn wraps_as_column(s: &BoxStyle) -> bool {
    s.flex_wrap != FlexWrap::Nowrap
        && matches!(s.display, Display::Flex | Display::InlineFlex)
        && s.flex_direction.is_column()
}

/// Whether the lines of a wrapping column, measured while its percentages do not resolve,
/// can break elsewhere at the height it is given: by a percentage maximum or, as a percentage
/// minimum has it fit its content height again, at that height.
#[inline]
pub fn breaks_by_percentage(tree: &dyn LayoutTree, info: &NodeInfo<'_>, calc: &CalcTable) -> bool {
    let s = info.style;
    wraps_as_column(s)
        && (s.max_size[1].reads_basis(calc)
            || s.min_size[1].reads_basis(calc) && breaks_at_own_height(tree, info))
}

/// Whether a wrapping column can break at its own content height once that is definite. A
/// balanced column can, because a zero inner height puts each item on its own line.
fn breaks_at_own_height(tree: &dyn LayoutTree, info: &NodeInfo<'_>) -> bool {
    info.style.flex_wrap.is_balanced()
        || has_negative_margin(tree, info.children)
        || percentages_shorten_items(tree, info.children)
}

/// Whether a wrapping column that `counts`, or any if a box around it is `capped` at a maximum
/// height, is in the flow of `node`, itself included. A box with more than 64 candidates
/// counts as one that holds it.
fn finds_wrapping_column(
    tree: &dyn LayoutTree,
    node: NodeKey,
    left: &mut u8,
    mut capped: bool,
    counts: fn(&dyn LayoutTree, &NodeInfo<'_>) -> bool,
) -> bool {
    let info = tree.node_info(node);
    // The hint includes every wrapping column.
    if info.hints.intrinsic_depends_on_block == 0 || info.style.display == Display::None {
        return false;
    }
    if *left == 0 || wraps_as_column(info.style) && (capped || counts(tree, &info)) {
        return true;
    }
    *left -= 1;
    capped |= info.style.max_size[1] != LengthValue::Auto;
    let mut kids = info.children.iter();
    kids.any(|&ch| in_flow(tree.style(ch)) && finds_wrapping_column(tree, ch, left, capped, counts))
}

/// Kept for the tree under `slot` of [`FragmentArena::natural_flag`].
#[inline]
fn wrapping_column(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
    slot: u8,
    counts: fn(&dyn LayoutTree, &NodeInfo<'_>) -> bool,
) -> bool {
    let find = || finds_wrapping_column(tree, node, &mut 64, false, counts);
    tree.hints(node).intrinsic_depends_on_block != 0 && arena.known(tree, node, slot, find)
}

pub fn holds_wrapping_column(tree: &dyn LayoutTree, arena: &FragmentArena, node: NodeKey) -> bool {
    wrapping_column(tree, arena, node, 6, |_, _| true)
}

/// Whether [`breaks_at_own_height`] holds for a wrapping column in the flow of `node`.
#[inline(never)]
pub fn breaks_at_content_height(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
) -> bool {
    wrapping_column(tree, arena, node, 7, breaks_at_own_height)
}

/// Whether an item can be shorter in its layout than while its content width is found, which
/// counts percentages as nothing. A minimum of its own can widen it. As in Chromium, an item
/// whose own width is a percentage also counts where a box inside that gets less than its
/// content width, by a percentage or a flex basis, can make another taller.
pub fn percentages_shorten_items(tree: &dyn LayoutTree, items: &[NodeKey]) -> bool {
    /// `found`: a box that can get less than its content width, and one whose height follows.
    fn squeezes(tree: &dyn LayoutTree, kids: &[NodeKey], found: &mut [bool; 2]) -> bool {
        kids.iter().any(|&ch| {
            let info = tree.node_info(ch);
            let s = info.style;
            let plain = matches!(s.display, Display::Block | Display::Flex | Display::None);
            found[0] |= s.flex_basis != LengthValue::Auto || info_may_read_basis(&info, 0);
            found[1] |= info.has_leaf || info.has_text || !plain || s.flex_wrap != FlexWrap::Nowrap;
            *found == [true; 2] || squeezes(tree, info.children, found)
        })
    }
    let calc = tree.calc_table();
    items.len() > 1
        && items.iter().any(|&item| {
            let s = tree.style(item);
            s.min_size[0].reads_basis(calc)
                || s.size[0].reads_basis(calc)
                    && squeezes(tree, tree.children(item), &mut [false; 2])
        })
}
