//! Intrinsic inline contributions are separate resumable questions (§9.9).
use crate::fast_path::in_flow;
use crate::geometry::*;
use crate::item::{child_answer, intrinsic_input, Item};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

pub(crate) struct Intrinsic {
    input: IntrinsicInput,
    c: Container,
    children: BoxChildren,
    pending: Option<Item>,
    sums: [LayoutSum; 2],
    count: usize,
    measuring_columns: bool,
    has_baseline_item: bool,
    has_column_child: bool,
}

/// Whether an item's margin can be negative. It can take a wrapping row's max-content sum
/// below the min-content width of its widest item, which bounds it, so the row's max-content
/// width then reads both.
pub(crate) fn has_negative_margin(tree: &dyn LayoutTree, items: &[NodeKey]) -> bool {
    items.iter().any(|&item| {
        !tree.style(item).margin.iter().all(|m| match m {
            LengthValue::Auto => true,
            LengthValue::Px(v) => *v >= 0.,
            _ => false,
        })
    })
}

impl Intrinsic {
    pub fn new(
        node: NodeKey,
        mut input: IntrinsicInput,
        ctx: &StepContext<'_>,
        children: BoxChildren,
    ) -> Result<Self, UnitDiagnostic> {
        let space = input.content_space();
        let style = ctx.tree.style(node);
        let c = Container::new(style, &space, ctx.tree.calc_table())?;
        input.max_content_only &= c.main == 1
            || style.flex_wrap == FlexWrap::Nowrap
            || !has_negative_margin(ctx.tree, ctx.tree.children(node));
        Ok(Self {
            input,
            c,
            children,
            pending: None,
            sums: [LayoutSum::ZERO; 2],
            count: 0,
            measuring_columns: false,
            has_baseline_item: false,
            has_column_child: false,
        })
    }
    fn accumulate(&mut self, ctx: &StepContext<'_>, mut item: Item, sizes: MinMaxSizes) {
        let c = &self.c;
        let [parent, s] = [ctx.node, item.node].map(|node| ctx.tree.style(node));
        let replaced = s.leaf_sizing.is_replaced();
        let orthogonal = item.axis != c.main;
        let child_inline_axis = usize::from(orthogonal);
        // A ratio transfer supplies a content basis for distribution. Only a resolved basis
        // length, or the width that an automatic basis takes, can clamp the preferred
        // contribution (§9.9.3).
        let sized = s.flex_basis == LengthValue::Auto && item.metrics.size[item.axis].is_some();
        let basis = item
            .base
            .filter(|_| c.main == 0 && (item.basis_from_length || sized))
            .filter(|_| !replaced || !s.has_intrinsic_bounds(1 - child_inline_axis))
            .map(|v| v + item.metrics.edges[item.axis]);
        let reads_offer =
            [s.min_size[0], s.max_size[0]].contains(&LengthValue::Keyword(SizeKeyword::FitContent));
        let mut contribution = sizes;
        if c.main == 0 && !orthogonal {
            let fitted = item.resolve_inline_keywords(s, sizes.max_content, sizes);
            if s.min_size[0] == LengthValue::Keyword(SizeKeyword::FitContent) {
                // As in Chromium, only the narrowest fit holds the flex base size.
                let edges = item.metrics.edges[0];
                item.metrics.min[0] = fitted.min_content.max(edges);
                item.minimum = Some(item.metrics.min[0] - edges);
            }
            contribution = if s.ratio_can_grow_to_content(0) {
                item.ratio_sizes(s, sizes)
            } else {
                fitted
            };
        }
        if c.main == 0 {
            item.supply_content(s, sizes.min_content, sizes.max_content);
        }
        let sizes = item.column_sizes(s, c, contribution);
        let pref_kw = item.keywords.preferred(child_inline_axis);
        let gap = if self.count == 0 { ZERO } else { c.gap[0] };
        let floor = item.minimum.unwrap_or(ZERO) + item.metrics.edges[item.axis];
        let basis = basis.map(|v| (v, item.metrics.clamp(child_inline_axis, v).max(floor)));
        let fits_limits = !orthogonal && (c.main == 1 || reads_offer);
        // A percentage lets a replaced item shrink to its minimum (CSS Sizing 3 §5.2.2).
        let calc = ctx.tree.calc_table();
        let shrinks = replaced
            && !orthogonal
            && (s.size[0].reads_basis(calc) || s.max_size[0].reads_basis(calc));
        for (i, contribution) in [sizes.min_content, sizes.max_content]
            .into_iter()
            .enumerate()
        {
            let value = match pref_kw {
                Some(IntrinsicSizeKeyword::MinContent) => sizes.min_content,
                Some(IntrinsicSizeKeyword::MaxContent) => sizes.max_content,
                Some(IntrinsicSizeKeyword::FitContent) => contribution,
                None => item.metrics.size[child_inline_axis].unwrap_or(contribution),
            };
            let sum = c.main == 0 && (i == 1 || parent.flex_wrap == FlexWrap::Nowrap);
            if fits_limits {
                item.fit_width_limits(s, contribution, sizes);
            }
            let mut border = item.metrics.clamp(child_inline_axis, value);
            if shrinks && i == 0 {
                border = item.metrics.min[0].max(item.metrics.edges[0]);
            } else if c.main == 0 {
                border = border.max(floor);
            }
            if c.main == 0 {
                if let Some((base, hypothetical)) = basis.filter(|_| sum) {
                    let stays = (border > base && s.flex_grow == 0.)
                        || (border < base && s.flex_shrink == 0.);
                    if stays {
                        border = hypothetical;
                    }
                }
            } else if s.display == Display::Table {
                border = border.max(sizes.min_content);
            }
            let outer = i64::from(border.raw()) + item.margin_sum(c, 0);
            self.sums[i] = LayoutSum::from_raw(if sum {
                self.sums[i].raw() + outer + i64::from(gap.raw())
            } else {
                self.sums[i].raw().max(outer)
            });
        }
        self.has_baseline_item |=
            matches!(item.align, AlignItems::Baseline | AlignItems::LastBaseline);
        self.has_column_child |= s.establishes_columns();
        self.count += 1;
    }
    pub fn step(
        &mut self,
        ctx: &StepContext<'_>,
        #[cfg(debug_assertions)] budget: &mut Budget,
    ) -> FrameStep {
        let parent = ctx.tree.style(ctx.node);
        if let Some(mut item) = self.pending.take() {
            let s = ctx.tree.style(item.node);
            let sizes = match child_answer(ctx) {
                // A row needs the orthogonal item's fitted inline size to
                // know how many lines contribute to its block size.
                FrameAnswer::Intrinsic(sizes) if item.axis != self.c.main => {
                    let offer = item.cross_offer(&self.c).unwrap_or(U::MAX);
                    let preferred = item.cross_preference(s, offer, sizes);
                    item.cross = Some(item.metrics.clamp(0, preferred));
                    let space = item.base_space(s, &self.c, self.input.env);
                    let question = item.question(s, QuestionKind::Measure(space));
                    self.pending = Some(item);
                    return FrameStep::Ask(question);
                }
                FrameAnswer::Intrinsic(sizes) => sizes,
                FrameAnswer::Layout(id) => {
                    let inline_sz = logical_size(self.c.writing, ctx.arena.with(id, |f| f.size))[0];
                    MinMaxSizes::fixed(inline_sz)
                }
            };
            self.accumulate(ctx, item, sizes);
            return FrameStep::Continue;
        }
        if let Some(key) = self.children.step(ctx.tree) {
            if let Some(node) = key {
                #[cfg(debug_assertions)]
                {
                    budget.layout_work.flex_items += 1;
                }
                let s = ctx.tree.style(node);
                if in_flow(s) {
                    let item =
                        match Item::new(node, parent, s, &self.c, ctx.tree.calc_table(), false) {
                            Ok(item) => item,
                            Err(error) => return error.into(),
                        };
                    let orthogonal = item.axis != self.c.main;
                    let can_skip = item.metrics.size[0].is_some()
                        && s.display != Display::Table
                        && !orthogonal
                        && !item.has_keywords(s, 0)
                        && s.aspect_ratio.is_none()
                        && s.leaf_sizing == LeafSizing::Intrinsic
                        && !ctx.tree.has_measured_leaf(node)
                        && ctx.tree.hints(node).intrinsic_depends_on_block == 0
                        && (self.c.main == 1 || (item.base.is_some() && item.minimum.is_some()));
                    if can_skip {
                        self.accumulate(ctx, item, MinMaxSizes::default());
                        return FrameStep::Continue;
                    }
                    // A keyword refers to the content, not to the item's own width.
                    let reads_content = item.minimum.is_none() || item.has_keywords(s, 0);
                    let mut question = if !orthogonal && self.c.main == 0 && reads_content {
                        item.content_question(s, &self.c, ctx, self.input.env, None)
                    } else {
                        let mut space = item.base_space(s, &self.c, self.input.env);
                        let kind = if orthogonal && !item.fits_inline_bounds() {
                            QuestionKind::Measure(space)
                        } else {
                            item.use_preferred_height(s, &mut space);
                            QuestionKind::Intrinsic(intrinsic_input(ctx.tree, node, &space))
                        };
                        item.question(s, kind)
                    };
                    // A lower bound for each minimum keeps the minimum sums lower bounds
                    // and leaves the maximum sums exact. Only keywords read the minimum.
                    if let QuestionKind::Intrinsic(input) = &mut question.kind {
                        input.max_content_only = self.input.max_content_only
                            && !parent.uses_intrinsic_keyword(0)
                            && item.max_content_suffices(s, &self.c);
                    }
                    self.pending = Some(item);
                    return FrameStep::Ask(question);
                }
            }
            return FrameStep::Continue;
        }
        let edges = self.c.metrics.edges[0];
        // Measure content before the parent transfers an orthogonal item's
        // main limits or uses this width to resolve intrinsic height limits.
        let intrinsic_bound = !self.input.ignore_inline_bounds && parent.has_intrinsic_bounds(0);
        let content_only = self.input.ignore_preferred_inline_size
            && (self.input.definite_block.is_none()
                || !in_flow(parent)
                || intrinsic_bound
                || parent.size[1].is_intrinsic_keyword()
                || parent.has_intrinsic_bounds(1) && !parent.has_intrinsic_bounds(0)
                || parent.flex_item_keywords.preferred(1).is_some());
        let transferred = self.c.inner[1]
            .filter(|_| !content_only)
            .and_then(|v| self.c.metrics.ratio(parent, 0, v + self.c.metrics.edges[1]));
        let min =
            (self.sums[0].saturate_to_unit().max(ZERO) + edges).max(transferred.unwrap_or(edges));
        let mut max = self.sums[1].saturate_to_unit().max(ZERO) + edges;
        if self.c.main == 1
            && self.count > 1
            && parent.flex_wrap != FlexWrap::Nowrap
            && (self.c.inner[1].is_some()
                || self.c.break_height.is_some()
                || (self.has_baseline_item && !self.has_column_child))
        {
            if !self.measuring_columns {
                let space = self.input.content_space();
                self.measuring_columns = true;
                return FrameStep::Ask(Question {
                    node: ctx.node,
                    solver: Solver::Flex,
                    kind: QuestionKind::Measure(space),
                });
            }
            let FrameAnswer::Layout(id) = child_answer(ctx) else {
                panic!("expected column measurement")
            };
            max = logical_size(self.c.writing, ctx.arena.with(id, |f| f.size))[0];
        }
        let metrics = self.c.metrics;
        let limits = [metrics.min[0], metrics.max[0].unwrap_or(U::MAX)];
        let mut raw = MinMaxSizes {
            min_content: min,
            max_content: max.max(min),
        };
        if !parent.uses_intrinsic_keyword(0) {
            if !self.input.ignore_preferred_inline_size {
                if let Some(fit) = self.c.inline_transfer(parent) {
                    raw = fit.apply(raw);
                }
            }
            let sizes = raw.constrained(limits, None, None);
            return FrameStep::Finish(FrameAnswer::Intrinsic(sizes));
        }
        // A parent-assigned height sets a floor on the content range.
        // With a definite inline preference it supplies both intrinsic limits.
        let limit = transferred.filter(|_| {
            self.input.ignore_preferred_inline_size
                && parent.has_intrinsic_bounds(0)
                && self.c.metrics.size[0].is_some()
        });
        // With automatic height the block limits still constrain the range
        // used to resolve an intrinsic inline bound (CSS Sizing 4 §4.4).
        // Only the layout pass knows which margins reduce a stretch limit.
        if let Some(size) = limit {
            raw = MinMaxSizes::fixed(size);
        } else if !self.input.ignore_preferred_inline_size
            && self.input.definite_block.is_none()
            && !self.input.ignore_inline_bounds
        {
            if let Some(fit) = self.c.inline_transfer(parent) {
                raw = fit.apply(raw);
            }
        } else if transferred.is_none()
            && !content_only
            && self.input.ignore_inline_bounds
            && parent.has_intrinsic_bounds(0)
            && !parent.uses_stretch(1)
        {
            raw = raw.constrained(metrics.ratio_inline_limits(parent), None, None);
        }
        let out = self
            .input
            .inline_contribution(parent, raw, limits, metrics.size[0]);
        FrameStep::Finish(FrameAnswer::Intrinsic(out))
    }
}

#[inline]
fn all_zero(edges: &[LengthValue; 4]) -> bool {
    edges[0].is_zero_px() && edges[1].is_zero_px() && edges[2].is_zero_px() && edges[3].is_zero_px()
}

#[inline]
fn resolve_x(
    v: LengthValue,
    basis: Option<U>,
    box_sizing: BoxSizing,
    edges: U,
    calc: &CalcTable,
) -> Option<Option<U>> {
    if v == LengthValue::Auto {
        return Some(None);
    }
    if matches!(v, LengthValue::Keyword(_)) {
        return None;
    }
    let resolved = resolve_length(v, basis, calc).ok()?;
    Some(resolved.map(|n| box_sizing.border_size(n.max(ZERO), edges).max(edges)))
}

#[inline]
fn empty_grid_ok(s: &BoxStyle) -> bool {
    s.grid.columns.is_empty()
        && s.grid_container.auto_repeat[0].is_none()
        && !s.grid_container.projected_subgrid
        && s.gap[0].is_zero_px()
}

/// The intrinsic widths of a child in a cold run. Nothing is recorded: the container that
/// sizes an item by them records that it reads more of the item than its layout.
pub(crate) fn cold_child_intrinsic(
    ctx: &StepContext<'_>,
    node: NodeKey,
    display: Display,
    input: IntrinsicInput,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<MinMaxSizes> {
    let solver = display.child_solver();
    if !cold.has_builtin(solver) {
        return None;
    }
    let q = QuestionKind::Intrinsic(input);
    let child = ctx.cold_child(node);
    let answer = cold.unrecorded(|cold| cold.try_answer(solver, &q, &child, None, budget))?;
    let Ok(FrameAnswer::Intrinsic(sz)) = answer else {
        return None;
    };
    Some(sz)
}

/// Synchronous stack-local fast path for `QuestionKind::Intrinsic` on unrecorded flex
/// subtrees, avoiding `FlexFrame` + `Box<Intrinsic>` heap allocations and `ask` round-trips.
#[inline(never)]
pub(crate) fn try_answer_simple_intrinsic(
    node: NodeKey,
    input: &IntrinsicInput,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
) -> Option<MinMaxSizes> {
    if input.writing != Writing::default()
        || input.orthogonal_flow
        || input.stretch_fit != [None; 2]
        || (input.definite_block.is_some() && ctx.tree.hints(node).intrinsic_depends_on_block != 0)
    {
        return None;
    }
    let mut cost = 0u32;
    let sizes = simple_flex_intrinsic(
        node,
        input.env,
        input.percent_basis[0],
        input.ignore_inline_bounds,
        input.max_content_only,
        ctx,
        cold,
        budget,
        Some(&mut cost),
        48,
    )?;
    budget.charge(cost);
    Some(sizes)
}

/// Whether a side's padding depends on the containing block's width, which the width probes
/// below do not have.
fn padding_reads_width(s: &BoxStyle) -> bool {
    [s.padding[1], s.padding[3]]
        .iter()
        .any(|p| !matches!(p, LengthValue::Px(_)))
}

/// Pure read-only `min-content` border-box width probe for a simple flex/grid/block/leaf
/// subtree (zero fragment allocations, zero arena writes). A box with children answers
/// for its content, whatever its own width (CSS Flexbox 1 §4.5).
pub(crate) fn simple_min_content_width(
    node: NodeKey,
    env: EnvRevision,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<U> {
    if padding_reads_width(ctx.tree.style(node)) {
        return None;
    }
    let tree = ctx.tree;
    let info = tree.node_info(node);
    let s = info.style;
    if s.writing != Writing::default()
        || s.aspect_ratio.is_some()
        || s.block.is_some()
        || s.uses_intrinsic_keyword(0)
        || s.has_intrinsic_bounds(0)
        || s.leaf_sizing.is_replaced()
    {
        return None;
    }
    if info.children.is_empty() {
        if s.display == Display::Grid && (info.has_leaf || !empty_grid_ok(s)) {
            return None;
        }
        let calc = tree.calc_table();
        let pad = if all_zero(&s.padding) {
            [ZERO; 4]
        } else {
            resolve_nonneg_edges(&s.padding, None, calc).ok()?
        };
        let edges = pad[3] + pad[1] + s.border.left + s.border.right;
        let min_x =
            resolve_x(s.min_size[0], Some(ZERO), s.box_sizing, edges, calc)?.unwrap_or(edges);
        let max_x = resolve_x(s.max_size[0], None, s.box_sizing, edges, calc)?;
        let clamp = |v: U| v.min(max_x.unwrap_or(U::MAX)).max(min_x);
        if let Some(fixed) = resolve_x(s.size[0], None, s.box_sizing, edges, calc)? {
            return Some(clamp(fixed));
        }
        if info.has_leaf {
            let src = tree.leaf_source(node).flatten()?;
            let (min_w, _, _, _) =
                measure_leaf_cached(tree, node, src.as_ref(), env, [None, None], cold.leaf_memos)?;
            return Some(clamp(min_w + edges));
        }
        return Some(clamp(edges));
    }
    if depth == 0 {
        return None;
    }
    match s.display {
        Display::Flex => Some(
            simple_flex_intrinsic(
                node, env, None, false, false, ctx, cold, budget, None, depth,
            )?
            .min_content,
        ),
        Display::Grid | Display::Block if !info.has_leaf => {
            let input = IntrinsicInput {
                writing: Writing::default(),
                epoch: info.epoch,
                env,
                ignore_preferred_inline_size: true,
                ..Default::default()
            };
            Some(cold_child_intrinsic(ctx, node, s.display, input, cold, budget)?.min_content)
        }
        _ => None,
    }
}

/// Pure read-only `max-content` border-box width probe for a simple flex/grid/block/leaf
/// subtree (zero fragment allocations, zero arena writes).
pub(crate) fn simple_max_content_width(
    node: NodeKey,
    env: EnvRevision,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<U> {
    if padding_reads_width(ctx.tree.style(node)) {
        return None;
    }
    if let Some(&(_, cached)) = cold.intrinsic_memos.get(&node) {
        return Some(cached.max_content);
    }
    let tree = ctx.tree;
    let info = tree.node_info(node);
    let s = info.style;
    let calc = tree.calc_table();
    let pad = if all_zero(&s.padding) {
        [ZERO; 4]
    } else {
        resolve_nonneg_edges(&s.padding, None, calc).ok()?
    };
    let edges = pad[3] + pad[1] + s.border.left + s.border.right;
    let min_x = resolve_x(s.min_size[0], Some(ZERO), s.box_sizing, edges, calc)?.unwrap_or(edges);
    let max_x = resolve_x(s.max_size[0], None, s.box_sizing, edges, calc)?;
    let clamp = |v: U| v.min(max_x.unwrap_or(U::MAX)).max(min_x);
    if let Some(fixed) = resolve_x(s.size[0], None, s.box_sizing, edges, calc)? {
        return Some(clamp(fixed));
    }
    if info.children.is_empty() {
        if s.display == Display::Grid && (info.has_leaf || !empty_grid_ok(s)) {
            return None;
        }
        if info.has_leaf {
            let src = tree.leaf_source(node).flatten()?;
            let (_, max_w, _, _) =
                measure_leaf_natural(tree, node, src.as_ref(), env, cold.leaf_memos)
                    .ok()
                    .flatten()?;
            return Some(clamp(max_w + edges));
        }
        return Some(clamp(edges));
    }
    if depth == 0 {
        return None;
    }
    match s.display {
        Display::Flex => Some(
            simple_flex_intrinsic(node, env, None, false, true, ctx, cold, budget, None, depth)?
                .max_content,
        ),
        Display::Grid | Display::Block if !info.has_leaf => {
            let input = IntrinsicInput {
                writing: Writing::default(),
                epoch: info.epoch,
                env,
                max_content_only: true,
                ..Default::default()
            };
            Some(cold_child_intrinsic(ctx, node, s.display, input, cold, budget)?.max_content)
        }
        _ => None,
    }
}

#[inline]
pub(crate) fn wraps_as_column(s: &BoxStyle) -> bool {
    s.flex_wrap != FlexWrap::Nowrap && s.flex_direction.is_column()
}

/// Whether a wrapping column that `counts` is in the flow of `node`, itself included. A box
/// with more than 64 candidates counts as one that holds it.
fn finds_wrapping_column(
    tree: &dyn LayoutTree,
    node: NodeKey,
    left: &mut u8,
    counts: fn(&dyn LayoutTree, &[NodeKey]) -> bool,
) -> bool {
    let info = tree.node_info(node);
    // The hint includes every wrapping column.
    if info.hints.intrinsic_depends_on_block == 0 || info.style.display == Display::None {
        return false;
    }
    if *left == 0 || wraps_as_column(info.style) && counts(tree, info.children) {
        return true;
    }
    *left -= 1;
    let mut kids = info.children.iter();
    kids.any(|&ch| in_flow(tree.style(ch)) && finds_wrapping_column(tree, ch, left, counts))
}

/// Kept for the tree under `slot` of [`FragmentArena::natural_flag`].
#[inline]
fn wrapping_column(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
    slot: u8,
    counts: fn(&dyn LayoutTree, &[NodeKey]) -> bool,
) -> bool {
    let find = || finds_wrapping_column(tree, node, &mut 64, counts);
    tree.hints(node).intrinsic_depends_on_block != 0 && arena.known(tree, node, slot, find)
}

pub(crate) fn holds_wrapping_column(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
) -> bool {
    wrapping_column(tree, arena, node, 6, |_, _| true)
}

/// Whether a wrapping column in the flow of `node` can break at its own content height once
/// that is definite.
#[inline(never)]
pub(crate) fn breaks_at_content_height(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
) -> bool {
    wrapping_column(tree, arena, node, 7, |tree, items| {
        has_negative_margin(tree, items) || has_percentage_minimum(tree, items)
    })
}

/// Whether an item can be taller while its content width is found, which counts a percentage
/// as nothing, than in its layout, where a percentage minimum widens it or a box inside. A
/// minimum inside counts only under an item whose own width is a percentage, as in Chromium.
pub(crate) fn has_percentage_minimum(tree: &dyn LayoutTree, items: &[NodeKey]) -> bool {
    fn inside(tree: &dyn LayoutTree, node: NodeKey) -> bool {
        may_read_basis(tree, node, 0)
            && tree.children(node).iter().any(|&ch| {
                tree.style(ch).min_size[0].reads_basis(tree.calc_table()) || inside(tree, ch)
            })
    }
    let calc = tree.calc_table();
    items.iter().any(|&item| {
        let s = tree.style(item);
        s.min_size[0].reads_basis(calc) || s.size[0].reads_basis(calc) && inside(tree, item)
    })
}

/// Whether a box in the flow of `node` can be taller once `node` has a definite height: one
/// that takes a height, a minimum or a row gap from a percentage. A maximum only lowers
/// it, and a box of fixed height keeps it whatever is inside.
pub(crate) fn grows_by_percentage(tree: &dyn LayoutTree, node: NodeKey) -> bool {
    fn walk(tree: &dyn LayoutTree, node: NodeKey, left: &mut u8) -> bool {
        if !may_read_basis(tree, node, 1) {
            return false;
        }
        let s = tree.style(node);
        if *left == 0 || s.gap[1].reads_basis(tree.calc_table()) || s.display == Display::Grid {
            return true;
        }
        *left -= 1;
        tree.children(node).iter().any(|&ch| {
            let cs = tree.style(ch);
            if cs.display == Display::None || !in_flow(cs) {
                return false;
            }
            let calc = tree.calc_table();
            let own = [cs.size[1], cs.min_size[1], cs.flex_basis];
            let fixed = cs.size[1].is_nonneg_finite_px()
                && (cs.flex_basis == LengthValue::Auto || !cs.automatic_content_minimum(1));
            own.iter().any(|v| v.reads_basis(calc) || v.is_stretch())
                || !fixed && walk(tree, ch, left)
        })
    }
    walk(tree, node, &mut 128)
}

/// Whether a wrapping column holds a single line: its height is automatic and unbounded.
/// A flex basis is its height in a column.
fn wraps_to_one_column(s: &BoxStyle) -> bool {
    s.flex_direction.is_column()
        && s.size[1] == LengthValue::Auto
        && s.max_size[1] == LengthValue::Auto
        && s.flex_basis == LengthValue::Auto
}

#[allow(clippy::too_many_arguments)]
fn simple_flex_intrinsic(
    node: NodeKey,
    env: EnvRevision,
    percent_basis_x: Option<U>,
    ignore_inline_bounds: bool,
    max_content_only: bool,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    mut cost: Option<&mut u32>,
    depth: u8,
) -> Option<MinMaxSizes> {
    let memoizable = percent_basis_x.is_none() && !ignore_inline_bounds;
    if memoizable {
        if let Some(&(cached_max_only, sizes)) = cold.intrinsic_memos.get(&node) {
            if !cached_max_only || max_content_only {
                if let Some(c) = cost.as_deref_mut() {
                    if budget.remaining.saturating_sub(*c) < 2 {
                        cold.mark_transient_decline();
                        return None;
                    }
                    *c = c.saturating_add(1);
                }
                return Some(sizes);
            }
        }
    }
    let tree = ctx.tree;
    let info = tree.node_info(node);
    let s = info.style;
    let is_row = !s.flex_direction.is_column();
    if s.display != Display::Flex
        || s.writing != Writing::default()
        || (s.flex_wrap != FlexWrap::Nowrap && !is_row && !wraps_to_one_column(s))
        || s.aspect_ratio.is_some()
        || s.block.is_some()
        || s.uses_intrinsic_keyword(0)
        || s.has_intrinsic_bounds(0)
        || s.flex_item_keywords != FlexItemKeywords::default()
        || s.gutter_extent(0) != ZERO
        || info.has_text
        || info.has_leaf
        || info.deps.nan_lengths != 0
    {
        return None;
    }
    let kids = info.children;
    let probe_only = cost.is_none();
    if let Some(c) = cost.as_deref() {
        let needed = (kids.len() as u32).saturating_mul(3).saturating_add(4);
        if budget.remaining.saturating_sub(*c) < needed {
            cold.mark_transient_decline();
            return None;
        }
    }
    let allow_leaf = probe_only || cold.has_builtin_leaf();
    let calc = tree.calc_table();
    let pad = if all_zero(&s.padding) {
        [ZERO; 4]
    } else {
        resolve_nonneg_edges(&s.padding, percent_basis_x, calc).ok()?
    };
    let edges = pad[3] + pad[1] + s.border.left + s.border.right;
    let min_x = if ignore_inline_bounds || s.min_size[0].is_zero_px() {
        edges
    } else {
        resolve_x(
            s.min_size[0],
            percent_basis_x.or(Some(ZERO)),
            s.box_sizing,
            edges,
            calc,
        )?
        .unwrap_or(edges)
    };
    let max_x = if ignore_inline_bounds {
        None
    } else {
        resolve_x(s.max_size[0], percent_basis_x, s.box_sizing, edges, calc)?
    };
    let gap = if is_row && !s.gap[0].is_zero_px() {
        used_gap(s.gap[0], None, calc).ok()?
    } else {
        ZERO
    };
    let sum_min = is_row && s.flex_wrap == FlexWrap::Nowrap;
    let max_content_only =
        max_content_only && (!is_row || sum_min || !has_negative_margin(tree, kids));
    // Such a height can break a wrapping column's lines and so set that column's width. The
    // caller answers for a height that the boxes around this one give it.
    let bounds_height = s.size[1] != LengthValue::Auto
        || s.max_size[1] != LengthValue::Auto
        || s.flex_basis != LengthValue::Auto;
    let mut sums = [0i64; 2];
    let mut count = 0usize;

    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None || !in_flow(cs) {
            continue;
        }
        if !matches!(
            cs.display,
            Display::Flex | Display::Block | Display::Inline | Display::Grid
        ) || cs.writing != Writing::default()
            || cs.aspect_ratio.is_some()
            || cs.block.is_some()
            || cs.uses_intrinsic_keyword(0)
            || cs.has_intrinsic_bounds(0)
            || cs.flex_item_keywords != FlexItemKeywords::default()
            || cs.leaf_sizing.is_replaced()
            || cs.gutter_extent(0) != ZERO
            || cinfo.has_text
            || cinfo.deps.nan_lengths != 0
            || (bounds_height && holds_wrapping_column(tree, ctx.arena, ch))
            || (!is_row
                && s.flex_wrap != FlexWrap::Nowrap
                && matches!(
                    cs.alignment_in(s),
                    AlignItems::Baseline | AlignItems::LastBaseline
                ))
        {
            return None;
        }
        let cpad = if all_zero(&cs.padding) {
            [ZERO; 4]
        } else {
            resolve_nonneg_edges(&cs.padding, None, calc).ok()?
        };
        let cedges = cpad[3] + cpad[1] + cs.border.left + cs.border.right;
        let cm_x = if all_zero(&cs.margin) {
            0
        } else {
            let cm = resolve_lengths(cs.margin, [Some(ZERO); 4], calc).ok()?;
            i64::from(cm[3].unwrap_or(ZERO).raw()) + i64::from(cm[1].unwrap_or(ZERO).raw())
        };
        let cmin = if cs.min_size[0].is_zero_px() {
            cedges
        } else {
            resolve_x(cs.min_size[0], Some(ZERO), cs.box_sizing, cedges, calc)?.unwrap_or(cedges)
        };
        let cmax = resolve_x(cs.max_size[0], None, cs.box_sizing, cedges, calc)?;
        let csize = resolve_x(cs.size[0], None, cs.box_sizing, cedges, calc)?;
        let cbasis = if is_row {
            resolve_x(cs.flex_basis, None, cs.box_sizing, cedges, calc)?
        } else {
            None
        };
        let auto_min = is_row && cs.automatic_content_minimum(0);
        let can_skip = csize.is_some()
            && !cinfo.has_leaf
            && cinfo.hints.intrinsic_depends_on_block == 0
            && (!is_row || !auto_min);
        let clamp_c = |v: U| v.min(cmax.unwrap_or(U::MAX)).max(cmin);

        let child_sizes = if can_skip {
            MinMaxSizes::default()
        } else if cinfo.children.is_empty() {
            if cinfo.has_leaf {
                if cs.display == Display::Grid
                    || !allow_leaf
                    || tree.text_style(ch).properties.is_some()
                    || !crate::item::reusable_leaf(tree, ch, cs)
                {
                    return None;
                }
                let src = tree.leaf_source(ch).flatten()?;
                let known_x = csize.filter(|_| !(is_row && auto_min)).map(clamp_c);
                if let Some(kw) = known_x {
                    MinMaxSizes::fixed(kw)
                } else if max_content_only && (!is_row || cbasis.is_none()) {
                    let (_, mw, _, _) =
                        measure_leaf_natural(tree, ch, src.as_ref(), env, cold.leaf_memos)
                            .ok()??;
                    MinMaxSizes {
                        min_content: cmin,
                        max_content: clamp_c(mw + cedges),
                    }
                } else {
                    let (mn, mw, _, _) = measure_leaf_cached(
                        tree,
                        ch,
                        src.as_ref(),
                        env,
                        [None, None],
                        cold.leaf_memos,
                    )?;
                    MinMaxSizes {
                        min_content: clamp_c(mn + cedges),
                        max_content: clamp_c(mw + cedges),
                    }
                }
            } else {
                if cs.display == Display::Grid && !empty_grid_ok(cs) {
                    return None;
                }
                MinMaxSizes::fixed(clamp_c(cedges))
            }
        } else if cs.display == Display::Flex && depth > 0 {
            let child_max_only = max_content_only && (!is_row || cbasis.is_none());
            simple_flex_intrinsic(
                ch,
                env,
                None,
                false,
                child_max_only,
                ctx,
                cold,
                budget,
                cost.as_deref_mut(),
                depth - 1,
            )?
        } else if matches!(cs.display, Display::Grid | Display::Block)
            && !cinfo.has_leaf
            && depth > 0
        {
            let child_max_only = max_content_only && (!is_row || cbasis.is_none());
            let input = IntrinsicInput {
                writing: Writing::default(),
                epoch: cinfo.epoch,
                env,
                ignore_preferred_inline_size: auto_min && csize.is_some(),
                ignore_inline_bounds: auto_min
                    && cbasis.is_none()
                    && (cs.min_size[0] != LengthValue::Auto || cs.max_size[0] != LengthValue::Auto),
                max_content_only: child_max_only,
                ..Default::default()
            };
            cold_child_intrinsic(ctx, ch, cs.display, input, cold, budget)?
        } else {
            return None;
        };

        let auto_floor = if auto_min {
            child_sizes
                .min_content
                .min(csize.unwrap_or(U::MAX))
                .min(cmax.unwrap_or(U::MAX))
                .max(cedges)
        } else {
            cmin
        };
        let item_gap = if count == 0 { 0 } else { i64::from(gap.raw()) };
        for (i, contrib) in [child_sizes.min_content, child_sizes.max_content]
            .into_iter()
            .enumerate()
        {
            let mut value = csize.unwrap_or(contrib);
            let sum = is_row && (i == 1 || sum_min);
            if let Some(base) = cbasis.filter(|_| sum) {
                if cs.flex_grow == 0. {
                    value = value.min(base);
                }
                if cs.flex_shrink == 0. {
                    value = value.max(base);
                }
            }
            let mut border = clamp_c(value);
            if is_row {
                border = border.max(auto_floor);
            }
            let outer = i64::from(border.raw()) + cm_x;
            sums[i] = if sum {
                sums[i] + outer + item_gap
            } else {
                sums[i].max(outer)
            };
        }
        count += 1;
    }

    #[cfg(debug_assertions)]
    {
        budget.layout_work.content_width_items += count as u32;
    }
    if let Some(c) = cost {
        *c = c.saturating_add((count as u32).saturating_mul(2).saturating_add(2));
    }
    let min = LayoutSum::from_raw(sums[0]).saturate_to_unit().max(ZERO) + edges;
    let max = (LayoutSum::from_raw(sums[1]).saturate_to_unit().max(ZERO) + edges).max(min);
    let clamp = |v: U| v.min(max_x.unwrap_or(U::MAX)).max(min_x);
    let out = MinMaxSizes {
        min_content: clamp(min),
        max_content: clamp(max),
    };
    if memoizable {
        cold.intrinsic_memos.insert(node, (max_content_only, out));
    }
    Some(out)
}
