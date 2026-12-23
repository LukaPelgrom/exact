use crate::alignment::*;
use crate::distribution::{Resolution, Target};
use crate::fast_path::{Admission, Bases, Stack};
use crate::geometry::*;
use crate::item::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::FlexMode;
use alloc::collections::{BTreeMap, VecDeque};
use exact_layout::*;
use exact_layout_block::positioned::{PositionedBox, PositionedStep};

mod cold;
mod lines;

#[derive(Default)]
struct Line {
    start: usize,
    end: usize,
    hypothetical: LayoutSum,
    extras: i64,
    bases: Bases,
    cross: U,
    groups: BaselineGroups,
    main_used: i64,
    auto_margins: usize,
    has_baseline: bool,
}

impl Line {
    fn baseline(&self, end: bool) -> Option<U> {
        self.groups.baseline(end, self.cross)
    }
}

#[derive(Default)]
struct SmallLines {
    first: Option<Line>,
    rest: Vec<Line>,
}

impl SmallLines {
    fn clear(&mut self) {
        self.first = None;
        self.rest.clear();
    }
    #[inline]
    fn len(&self) -> usize {
        usize::from(self.first.is_some()) + self.rest.len()
    }
    #[inline]
    fn is_empty(&self) -> bool {
        self.first.is_none()
    }
    #[inline]
    fn push(&mut self, line: Line) {
        if self.first.is_none() {
            self.first = Some(line);
        } else {
            self.rest.push(line);
        }
    }
    #[inline]
    fn last(&self) -> Option<&Line> {
        self.rest.last().or(self.first.as_ref())
    }
    #[inline]
    fn last_mut(&mut self) -> Option<&mut Line> {
        if !self.rest.is_empty() {
            self.rest.last_mut()
        } else {
            self.first.as_mut()
        }
    }
}

impl core::ops::Index<usize> for SmallLines {
    type Output = Line;
    #[inline]
    fn index(&self, idx: usize) -> &Line {
        if idx == 0 {
            self.first.as_ref().expect("line 0")
        } else {
            &self.rest[idx - 1]
        }
    }
}

impl core::ops::IndexMut<usize> for SmallLines {
    #[inline]
    fn index_mut(&mut self, idx: usize) -> &mut Line {
        if idx == 0 {
            self.first.as_mut().expect("line 0")
        } else {
            &mut self.rest[idx - 1]
        }
    }
}

pub(crate) use crate::geometry::SourceOrder;

enum Phase {
    CheckText {
        inline_size: bool,
    },
    ResumeCheck,
    InlineSize,
    InlineSizeAnswer,
    Collect,
    Base,
    /// The offer, whether the fit sizes only the minimum, and whether the question
    /// asked for max-content alone.
    BaseFitAnswer(U, bool, bool),
    BaseAnswer(bool),
    /// Collecting the lines again, at the height the column was given.
    Rebreak,
    Line,
    Minimum,
    MinimumFitAnswer(U),
    MinimumAnswer,
    Resolve,
    Cross,
    CrossFitAnswer(Available),
    CrossAnswer(bool),
    Pack,
    Place,
    PlaceAnswer,
    Descendants,
    Positioned,
    ResolvePositioned,
    PositionedDescendants,
    Finish,
}

enum Lengths {
    Stack(Stack),
    General(Resolution),
}

#[derive(Default)]
struct FlexExtras {
    column_baselines: Option<BaselineGroups>,
    column_adjustment: i64,
    ordered: BTreeMap<(i32, usize), NodeKey>,
    positioned: Vec<NodeKey>,
    pending_oof: VecDeque<OutOfFlow>,
    oof: Vec<OutOfFlow>,
    position: Option<Box<PositionedBox>>,
}

pub(crate) struct Layout {
    c: Container,
    space: ConstraintSpace,
    phase: Phase,
    children: BoxChildren,
    in_source_order: SourceOrder,
    admission: Admission,
    fast: bool,
    mode: FlexMode,
    items: Vec<Item>,
    targets: Vec<Target>,
    lines: SmallLines,
    line: usize,
    i: usize,
    natural_main: U,
    main: U,
    cross: U,
    ratio_block_floor: bool,
    cross_sum: i64,
    resolution: Option<Lengths>,
    main_cursor: i64,
    cross_cursor: i64,
    line_offset: i64,
    auto_index: usize,
    descendants: usize,
    placed: ChildList,
    extras: Option<Box<FlexExtras>>,
    held_count: usize,
    arena: FragmentArena,
    bounds: ScrollContent,
    baselines: Baselines,
    proved: bool,
    pub independent: bool,
    sole_flex: Option<NodeKey>,
    flex_count: u8,
    resume: Option<Box<dyn crate::resume::Resuming>>,
}

const MAX_SCRATCH_CAP: usize = 64;

#[derive(Default)]
pub(crate) struct FlexScratch {
    pub items: Vec<Item>,
    pub targets: Vec<Target>,
    pub source_order: Vec<NodeKey>,
    lines_rest: Vec<Line>,
}

/// A frame holds a fragment for each unplaced item it laid out: if the frame is
/// abandoned before placement, the arena takes those references one a step.
impl Drop for Layout {
    fn drop(&mut self) {
        if self.held_count != 0 {
            let arena = self.arena.clone();
            let items = core::mem::take(&mut self.items);
            self.arena.retire_values(
                items
                    .into_iter()
                    .filter_map(|item| item.final_id)
                    .map(move |id| arena.release(id)),
            );
        }
    }
}
impl Layout {
    #[cfg(debug_assertions)]
    pub fn scroll_visits(&self) -> u32 {
        self.bounds.visits()
    }

    pub(crate) fn take_scratch(&mut self) -> FlexScratch {
        if self.held_count != 0 {
            return FlexScratch::default();
        }
        let mut items = core::mem::take(&mut self.items);
        let mut targets = core::mem::take(&mut self.targets);
        let mut lines_rest = core::mem::take(&mut self.lines.rest);
        items.clear();
        targets.clear();
        lines_rest.clear();
        if items.capacity() > MAX_SCRATCH_CAP {
            items = Vec::new();
        }
        if targets.capacity() > MAX_SCRATCH_CAP {
            targets = Vec::new();
        }
        if lines_rest.capacity() > 16 {
            lines_rest = Vec::new();
        }
        let source_order = self.in_source_order.take_scratch(MAX_SCRATCH_CAP);
        FlexScratch {
            items,
            targets,
            source_order,
            lines_rest,
        }
    }

    #[inline(never)]
    fn can_skip_row_inline(node: NodeKey, ctx: &StepContext<'_>) -> bool {
        let deps = ctx.tree.deps(node);
        deps.percentage[0] == 0
            && deps.calc[0] == 0
            && ctx.tree.text(node).is_empty()
            && ctx.tree.children(node).iter().all(|&ch| {
                let cs = ctx.tree.style(ch);
                cs.display == Display::None
                    || (cs.display != Display::Contents
                        && in_flow(cs)
                        && cs.writing.mode == WritingMode::HorizontalTb
                        && cs.flex_basis == LengthValue::Auto
                        && !cs.has_item_keywords()
                        && cs.aspect_ratio.is_none())
            })
    }

    #[inline(never)]
    pub fn new_with_scratch(
        node: NodeKey,
        s: &BoxStyle,
        space: ConstraintSpace,
        ctx: &StepContext<'_>,
        mode: FlexMode,
        resume: Option<Box<dyn crate::resume::Resuming>>,
        children: BoxChildren,
        scratch: FlexScratch,
    ) -> Result<Self, UnitDiagnostic> {
        let c = Container::new(s, &space, ctx.tree.calc_table())?;
        let admission = Admission::new(node, s, &c, &space, ctx.tree.calc_table());
        let intrinsic_ratio = s.aspect_ratio.is_some()
            && c.inner[1].is_none()
            && !space.ignore_own_size[0]
            && !space.ignore_own_size[1];
        let ratio_inline_floor = c.ratio_axis == Some(0)
            && s.automatic_content_minimum(0)
            && !s.leaf_sizing.is_replaced();
        let children_len = ctx.tree.children(node).len();
        let empty = children_len == 0;
        let intrinsic_inline = space.needs_intrinsic_inline(s);
        // An orthogonal parent leaves the inline fit to the child. The
        // intrinsic pass itself measures the lines without that fit.
        let orthogonal_fit = space.orthogonal_flow && !space.ignore_own_size[0];
        let skip_row_inline = !empty
            && c.main == 0
            && c.inner[0].is_none()
            && !intrinsic_inline
            && !ratio_inline_floor
            && !intrinsic_ratio
            && s.flex_wrap == FlexWrap::Nowrap
            && space.available[0] == Available::MaxContent
            && s.aspect_ratio.is_none()
            && !s.gap[0].reads_basis(ctx.tree.calc_table())
            && Self::can_skip_row_inline(node, ctx);
        let independent =
            mode == FlexMode::Fast && ctx.prior.is_some() && crate::resume::column(&c, s);
        let check_text =
            (empty || independent || resume.is_some()) && children.has_raw_text(ctx.tree, node);
        let inline_size = intrinsic_inline
            || (!skip_row_inline
                && (!empty || check_text)
                && (ratio_inline_floor
                    || (c.inner[0].is_none()
                        && (c.main == 0
                            || intrinsic_ratio
                            || orthogonal_fit
                            || c.fits_widest_item(s, &space)))));
        let phase = if check_text {
            Phase::CheckText { inline_size }
        } else {
            Self::first_phase(inline_size, empty, resume.is_some())
        };
        Ok(Self {
            c,
            space,
            phase,
            children,
            in_source_order: SourceOrder::from_scratch(scratch.source_order),
            admission,
            fast: mode == FlexMode::Fast,
            mode,
            items: scratch.items,
            targets: scratch.targets,
            lines: SmallLines {
                first: None,
                rest: scratch.lines_rest,
            },
            line: 0,
            i: 0,
            natural_main: ZERO,
            main: c.used_inner(c.main, ZERO),
            cross: c.used_inner(1 - c.main, ZERO),
            ratio_block_floor: s.aspect_ratio.is_some()
                && s.ratio_can_grow_to_content(1)
                && space.ratio_block_grows_to_content(s)
                && !s.leaf_sizing.is_replaced(),
            cross_sum: 0,
            resolution: None,
            main_cursor: 0,
            cross_cursor: 0,
            line_offset: 0,
            auto_index: 0,
            descendants: 0,
            placed: ChildList::with_hint(children_len),
            extras: None,
            held_count: 0,
            arena: ctx.arena.clone(),
            bounds: ScrollContent::default(),
            baselines: Baselines::default(),
            proved: true,
            independent,
            sole_flex: None,
            flex_count: 0,
            resume,
        })
    }
    #[inline]
    fn extras(&mut self) -> &mut FlexExtras {
        self.extras.get_or_insert_with(Box::default)
    }
    #[inline]
    fn hold_final(&mut self, arena: &FragmentArena, idx: usize, id: FragmentId) {
        if let Some(old) = self.items[idx].final_id.replace(id) {
            arena.release(old);
        } else {
            self.held_count += 1;
        }
        arena.retain(id);
    }
    #[inline]
    fn take_final(&mut self, idx: usize) -> Option<FragmentId> {
        let id = self.items[idx].final_id.take()?;
        self.held_count -= 1;
        Some(id)
    }
    /// Whether a row's items are laid out at the height of its line from the start.
    fn knows_row_height(&self, parent: &BoxStyle) -> bool {
        parent.flex_wrap == FlexWrap::Nowrap && self.c.definite[1] && !self.c.content_limits.any()
    }
    fn first_phase(inline_size: bool, empty: bool, resume: bool) -> Phase {
        if resume {
            Phase::ResumeCheck
        } else if inline_size {
            Phase::InlineSize
        } else if empty {
            Phase::Finish
        } else {
            Phase::Collect
        }
    }
    #[inline(never)]
    fn measure_base(
        &mut self,
        ctx: &StepContext<'_>,
        parent: &BoxStyle,
        style: &BoxStyle,
        fitted_inline: Option<U>,
        walk_budget: u16,
    ) -> Option<Question> {
        let item = self.items.last().unwrap();
        if item.needs_base_measurement(style) {
            let fitted_cross = item.cross.is_some() && !item.stretch;
            let cross_final = (self.c.definite[0] && item.stretch)
                || fitted_cross
                || (!self.c.definite[0] && parent.flex_wrap == FlexWrap::Nowrap);
            let single_pass_column = self.c.main == 1
                && (self.c.definite[0]
                    || fitted_cross
                    || (self.c.inner[0].is_none()
                        && self.space.available[0] == Available::MaxContent))
                && (parent.flex_wrap == FlexWrap::Nowrap || fitted_cross)
                && self.space.fragmentainer.is_none();
            let natural_col = single_pass_column
                && item.axis == 1
                && !item.stretch_bound
                && cross_final
                && (fitted_cross || item.cross.is_none())
                && !item.basis_definite
                && fitted_inline.is_none()
                && (style.flex_grow == 0. || self.c.inner[1].is_none())
                && (self.c.definite[0]
                    || !item.stretch
                    || natural_width_item(ctx.tree, ctx.arena, item.node, style))
                && !(fitted_cross && item.refits_to_percentages(&self.c, ctx.tree))
                && natural_height_column_item(
                    ctx.tree,
                    ctx.arena,
                    item.node,
                    style,
                    !fitted_cross && ctx.prior.is_none(),
                    walk_budget,
                );
            // A percentage minimum can hold here, and the base of an item that flexes is its
            // height without it.
            let raised = (style.flex_grow > 0. || style.flex_shrink > 0.)
                && item.metrics.min[1] > item.metrics.edges[1];
            let single_pass_row = self.c.main == 0
                && matches!(parent.flex_wrap, FlexWrap::Nowrap | FlexWrap::Wrap)
                && self.space.fragmentainer.is_none()
                && self.space.available[0] != Available::MinContent;
            let natural_row = single_pass_row
                && !item.stretch_bound
                && item.axis == 0
                && !item.basis_definite
                && fitted_inline.is_none()
                && (style.flex_grow == 0. || self.c.inner[0].is_none())
                && !item.has_keywords(style, 0)
                && style.aspect_ratio.is_none()
                && (style.min_size[0] == LengthValue::Auto || style.min_size[0].is_zero_px())
                && style.max_size[0] == LengthValue::Auto
                && (!item.stretch
                    || self.knows_row_height(parent)
                    || natural_height_item(ctx.tree, ctx.arena, item.node, style))
                && !ctx
                    .tree
                    .leaf_source(item.node)
                    .flatten()
                    .is_some_and(|s| !s.natural_block_is_final())
                && natural_width_item(ctx.tree, ctx.arena, item.node, style);
            let q = if natural_row {
                let space = item.base_space(style, &self.c, self.space.env);
                item.question(style, QuestionKind::Layout(space))
            } else {
                let mut q =
                    item.content_question(style, &self.c, ctx, self.space.env, fitted_inline);
                let max_content_only = self.c.main == 0
                    && item.minimum.is_none()
                    && fitted_inline.is_none()
                    && self.space.available[0] != Available::MinContent
                    && item.max_content_suffices(style, &self.c);
                if let QuestionKind::Intrinsic(input) = &mut q.kind {
                    if max_content_only {
                        input.max_content_only = true;
                        self.items.last_mut().unwrap().max_content_only = true;
                    }
                }
                if natural_col {
                    let QuestionKind::Measure(mut space) = q.kind else {
                        unreachable!("a block-axis flex basis needs a block measurement")
                    };
                    space.ignore_own_size[1] = false;
                    space.ignore_own_bounds[1] &= fitted_cross || raised;
                    q.kind = QuestionKind::Layout(space);
                }
                q
            };
            self.phase = Phase::BaseAnswer(natural_col || natural_row);
            return Some(q);
        }
        self.add_to_line(parent, style);
        self.phase = Phase::Base;
        None
    }
    fn begin_cross(&mut self) {
        let l = &self.lines[self.line];
        self.i = l.start;
        self.phase = Phase::Cross;
    }
    fn inner(&self) -> [U; 2] {
        if self.c.main == 0 {
            [self.main, self.cross]
        } else {
            [self.cross, self.main]
        }
    }
    /// Whether the content of a row can still change the height the row was given.
    fn cross_grows(&self) -> bool {
        self.c.main == 0
            && (self.c.content_limits.any()
                || self.c.ratio_axis == Some(1) && self.ratio_block_floor)
    }
    fn used_inner(&self, axis: usize, content: U) -> U {
        let used = self.c.used_inner(axis, content);
        if axis == 1 && self.c.ratio_axis == Some(1) && self.ratio_block_floor {
            let m = self.c.metrics;
            used.max(m.clamp(axis, content + m.edges[axis]) - m.edges[axis])
        } else {
            used
        }
    }
    #[inline(never)]
    fn collect_cross(
        &mut self,
        ctx: &StepContext<'_>,
        id: FragmentId,
        keep_new: bool,
        #[cfg(debug_assertions)] budget: &mut Budget,
    ) {
        let (f_proof, f_size, f_baselines) = ctx.arena.with(id, |f| (f.proof, f.size, f.baselines));
        let c = &self.c;
        let b = 1 - c.main;
        let item = &mut self.items[self.i];
        let l = &mut self.lines[self.line];
        self.proved &= b != 1 || f_proof != HeightProof::Unproved;
        item.natural = logical_size(c.writing, f_size)[b];
        let [before, after] = c.sides(b);
        let outer = item.natural + item.margin[before] + item.margin[after];
        l.cross = l.cross.max(outer);
        if item.shares_baseline(c) {
            #[cfg(debug_assertions)]
            {
                budget.layout_work.flex_baseline_items += 1;
            }
            l.groups.include(c, item, f_baselines);
            if b == 0
                && c.inner[0].is_none()
                && ctx.tree.style(ctx.node).flex_wrap != FlexWrap::Nowrap
            {
                // Intrinsic column sizing synthesizes from the border box.
                // Placement still needs the actual lines of text.
                let extras = self.extras.get_or_insert_with(Box::default);
                extras.column_baselines.get_or_insert_default().include(
                    c,
                    item,
                    Baselines::default(),
                );
            }
        }
        l.main_used += i64::from(self.targets[self.i].size.raw());
        if keep_new {
            self.hold_final(ctx.arena, self.i, id);
        }
        self.i += 1;
        self.phase = Phase::Cross;
    }
    fn pack(&mut self, s: &BoxStyle) {
        let c = &self.c;
        let b = 1 - c.main;
        let free = i64::from(self.cross.raw()) - self.cross_sum;
        let n = self.lines.len();
        let l = &mut self.lines[self.line];
        let stretch = matches!(
            s.align_content,
            AlignContent::Stretch | AlignContent::Normal
        ) && free > 0;
        self.line_offset = self.cross_cursor;
        if s.flex_wrap == FlexWrap::Nowrap {
            l.cross = self.cross;
        } else if stretch {
            let share = |i| share_prefix(free, i, n, c.flex_reverse[b]);
            l.cross = l.cross + unit(share(self.line + 1) - share(self.line));
        } else {
            self.line_offset +=
                Packing::lines(s.align_content, c.flex_reverse[b]).before(self.line, n, free);
        }
        self.cross_cursor += i64::from(l.cross.raw()) + i64::from(c.gap[b].raw());
        self.main_cursor = 0;
        self.auto_index = 0;
        self.i = l.start;
        self.phase = Phase::Place;
    }
    #[cold]
    #[inline(never)]
    fn include_scrolling_bounds(
        &mut self,
        parent: &BoxStyle,
        f_overflow: LayoutRect,
        offset: LayoutPoint,
        flow_offset: LayoutPoint,
        f_size: LayoutSize,
        margin: [U; 4],
    ) {
        let port = parent.scrollport(self.border_size());
        let axes = self.scroll_axes();
        self.bounds
            .include_reachable(f_overflow, offset, port, axes);
        self.bounds.include_flow(
            flow_offset,
            f_size,
            physical_sides(margin),
            self.c.metrics.padding,
            self.c.physical_reverse(),
        );
    }

    #[inline(never)]
    fn place(
        &mut self,
        ctx: &StepContext<'_>,
        parent: &BoxStyle,
        id: FragmentId,
        owned: bool,
    ) -> Result<(), UnitDiagnostic> {
        let c = &self.c;
        let a = c.main;
        let b = 1 - a;
        let l = &self.lines[self.line];
        let item = &self.items[self.i];
        let style = (item.clips_overflow || item.relative).then(|| ctx.tree.style(item.node));
        let (f_size, f_baselines, f_proof, f_overflow, f_oof_empty, f_provisional_none) =
            ctx.arena.with(id, |f| {
                (
                    f.size,
                    f.baselines,
                    f.proof,
                    match style {
                        Some(s) if item.clips_overflow => f.overflow_for_parent(s),
                        _ => f.overflow,
                    },
                    f.out_of_flow.is_empty(),
                    f.provisional.is_none(),
                )
            });
        let size = logical_size(c.writing, f_size);
        let free = i64::from(self.main.raw()) - l.extras - l.main_used;
        let [before, after] = c.sides(a);
        self.main_cursor += i64::from(item.margin[before].raw());
        self.auto_index += usize::from(item.auto[before]);
        let distribute_auto = l.auto_margins > 0 && free > 0;
        let offset = if distribute_auto {
            share_prefix(free, self.auto_index, l.auto_margins, c.flex_reverse[a])
        } else {
            Packing::justify(parent.justify_content, c.flex_reverse[a]).before(
                self.i - l.start,
                l.end - l.start,
                free,
            )
        };
        let mut pos = [0; 2];
        pos[a] = self.main_cursor + offset;
        self.auto_index += usize::from(item.auto[after]);
        self.main_cursor += i64::from(size[a].raw())
            + i64::from(item.margin[after].raw())
            + i64::from(c.gap[a].raw());
        let [before, after] = c.sides(b);
        let free_cross =
            i64::from(l.cross.raw()) - i64::from(size[b].raw()) - item.margin_sum(c, b);
        let shares = item.shares_baseline(c);
        let delta = if shares {
            let (baseline, end) = item.cross_baseline(c, f_baselines, size[b]);
            let shared = l
                .baseline(end)
                .expect("baseline collected before placement");
            i64::from((shared - baseline - item.margin[before]).raw())
        } else if item.auto[before] || item.auto[after] {
            if item.auto[before] {
                free_cross.max(0) / (1 + i64::from(item.auto[after]))
            } else {
                0
            }
        } else {
            cross_offset(item.align, c.flex_reverse[b], free_cross)
        };
        pos[b] = self.line_offset + i64::from(item.margin[before].raw()) + delta;
        let flow_offset = c.point(pos, size, self.inner());
        let mut offset = flow_offset;
        if item.relative {
            let style = style.unwrap();
            let shift = match relative_offset(
                style.inset,
                [
                    Some(self.inner()[0]),
                    // Before a content-based limit changes the height.
                    c.inner[1]
                        .or(Some(self.inner()[1]))
                        .filter(|_| c.definite[1]),
                ],
                c.writing,
                ctx.tree.calc_table(),
            ) {
                Ok(shift) => shift,
                Err(error) => {
                    if owned {
                        ctx.arena.release(id);
                    }
                    return Err(error);
                }
            };
            offset.x = offset.x + shift.x;
            offset.y = offset.y + shift.y;
        }
        if self.independent {
            let left = c.metrics.padding.left + c.metrics.border.left;
            self.independent = f_oof_empty
                && f_provisional_none
                && f_proof != HeightProof::Unproved
                && f_overflow.y >= ZERO
                && i64::from(f_overflow.y.raw()) + i64::from(f_overflow.height.raw())
                    <= i64::from(f_size.height.raw())
                && i64::from(offset.x.raw()) + i64::from(f_overflow.x.raw())
                    >= i64::from(left.raw())
                && i64::from(offset.x.raw())
                    + i64::from(f_overflow.x.raw())
                    + i64::from(f_overflow.width.raw())
                    <= i64::from(left.raw()) + i64::from(c.inner[0].unwrap().raw());
        }
        let placed = PlacedChild {
            offset,
            fragment: id,
        };
        if owned {
            self.placed.push_retained(ctx.arena, placed);
        } else {
            self.placed.push(ctx.arena, placed);
        }
        let from_start = |point: LayoutPoint, width: U| match c.writing.mode {
            WritingMode::HorizontalTb => point.y,
            WritingMode::VerticalLr | WritingMode::SidewaysLr => point.x,
            WritingMode::VerticalRl | WritingMode::SidewaysRl => {
                self.border_size().width - point.x - width
            }
        };
        let reverse_lines = c.flex_reverse[b];
        let last = self.lines.len() - 1;
        let (first_line, last_line) = if reverse_lines { (last, 0) } else { (0, last) };
        if a == 0 && l.has_baseline {
            // The opposite group supplies the baseline if the edge's own group is absent.
            let export = |end: bool| {
                let line = l.baseline(end).or(l.baseline(!end))?;
                let cross = self.line_offset + i64::from(line.raw());
                let point = c.point([0, cross], [ZERO; 2], self.inner());
                Some(from_start(point, ZERO))
            };
            let mut baselines = self.baselines;
            if self.i == l.start && self.line == first_line {
                baselines.first = export(reverse_lines);
            }
            if self.i == l.start && self.line == last_line {
                baselines.last = export(!reverse_lines);
            }
            self.baselines = baselines;
        } else {
            // A column's sharing groups align across its inline axis. Its
            // block baselines come from the items at the two logical edges.
            let (first_item, last_item) = if c.flex_reverse[a] {
                (l.end - 1, l.start)
            } else {
                (l.start, l.end - 1)
            };
            let block_start = from_start(flow_offset, f_size.width);
            let [first, last] =
                f_baselines.for_export(c.writing.mode, c.text_orientation, item.mode, size[1]);
            if self.line == first_line && self.i == first_item {
                self.baselines.first = Some(block_start + first);
            }
            if self.line == last_line && self.i == last_item {
                self.baselines.last = Some(block_start + last);
            }
        }
        self.proved &= f_proof != HeightProof::Unproved;
        if parent.is_scroll_container() {
            let margin = item.margin;
            self.include_scrolling_bounds(parent, f_overflow, offset, flow_offset, f_size, margin);
        } else {
            self.bounds.include(f_overflow, offset);
        }
        if f_oof_empty {
            self.i += 1;
            self.phase = Phase::Place;
        } else {
            self.descendants = 0;
            self.phase = Phase::Descendants;
        }
        Ok(())
    }
    fn border_size(&self) -> LayoutSize {
        let c = &self.c;
        let inner = self.inner();
        let axes = [0, 1].map(|a| {
            // If an explicit fixed border size was handed in by the parent (e.g. a
            // flex item whose CSS height is smaller than its reserved scrollbar
            // gutter), keep the fixed border size rather than expanding to `edges`.
            if let Some((fixed, _)) = self.space.fixed[a] {
                if c.inner[a] == Some(inner[a]) && fixed < c.metrics.edges[a] {
                    return fixed;
                }
            }
            inner[a] + c.metrics.edges[a]
        });
        physical_size(c.writing, axes)
    }
    /// A flex scroll container's reversed physical axes.
    fn scroll_axes(&self) -> [bool; 2] {
        self.c.physical_reverse()
    }
    #[inline(never)]
    fn finish_fragment(&mut self, ctx: &StepContext<'_>, parent: &BoxStyle) -> FrameStep {
        let inner = self.inner();
        let size = self.border_size();
        let scroll = self.bounds.finish(parent, size, self.scroll_axes());
        let overflow = scroll.as_deref().map_or_else(
            || self.bounds.border_overflow(size),
            |scroll| scroll.border_overflow(size),
        );
        let definite = self.c.definite[1] && (self.c.ratio_axis != Some(1) || self.c.definite[0]);
        let proof = if definite && self.c.inner[1] == Some(inner[1]) {
            HeightProof::Definite
        } else if self.proved {
            HeightProof::Measured
        } else {
            HeightProof::Unproved
        };
        let oof = self
            .extras
            .as_deref_mut()
            .map_or_else(Vec::new, |e| core::mem::take(&mut e.oof));
        let id = ctx.arena.insert(Fragment {
            node: ctx.node,
            key: ctx.key.unwrap(),
            size,
            overflow,
            scroll,
            proof,
            padding: self.c.metrics.padding,
            border: parent.border,
            baselines: self.baselines,
            children: core::mem::take(&mut self.placed),
            out_of_flow: oof.into(),
            provisional: ctx.provisional,
            ..Default::default()
        });
        FrameStep::Finish(FrameAnswer::Layout(id))
    }
    pub fn step(
        &mut self,
        ctx: &mut StepContext<'_>,
        parent: &BoxStyle,
        budget: &mut Budget,
        limit: u32,
    ) -> FrameStep {
        let mut steps = 0u32;
        let a = self.c.main;
        let b = 1 - a;
        #[cfg(debug_assertions)]
        let mut before_scroll = self.scroll_visits();

        macro_rules! finish_return {
            ($step:expr) => {{
                #[cfg(debug_assertions)]
                {
                    budget.layout_work.scroll_rectangles +=
                        self.scroll_visits().saturating_sub(before_scroll);
                }
                return $step;
            }};
        }
        macro_rules! charge {
            () => {
                if steps >= limit || !budget.charge(1) {
                    finish_return!(FrameStep::Continue);
                }
                steps += 1;
            };
        }
        macro_rules! step_cold {
            () => {
                if let Some(step) = self.step_cold_loop(
                    ctx,
                    parent,
                    budget,
                    &mut steps,
                    limit,
                    #[cfg(debug_assertions)]
                    &mut before_scroll,
                ) {
                    finish_return!(step);
                }
            };
        }

        // Handle resuming from a child answer or a cold phase without a full jump table.
        match self.phase {
            Phase::BaseAnswer(natural) => {
                charge!();
                let last = self.items.len() - 1;
                let style = ctx.tree.style(self.items[last].node);
                if natural {
                    let FrameAnswer::Layout(id) = child_answer(ctx) else {
                        unreachable!()
                    };
                    self.hold_final(ctx.arena, last, id);
                    let stretches = self.items[last].stretch && !self.knows_row_height(parent);
                    let item = &mut self.items[last];
                    if a == 0 {
                        let size =
                            logical_size(style.writing, ctx.arena.with(id, |f| f.size))[item.axis];
                        item.base = Some((size - item.metrics.edges[item.axis]).max(ZERO));
                        item.deferred |= item.minimum.is_none();
                        item.natural_cross = stretches;
                    } else {
                        item.natural_cross = item.stretch && !self.c.definite[0];
                    }
                }
                if !natural || a == 1 {
                    self.proved &= a != 1 || ctx.child_proof != Some(HeightProof::Unproved);
                    self.items[last].read_content(ctx, self.space.available[a], &self.c);
                }
                self.add_to_line(parent, style);
                self.phase = Phase::Base;
            }
            Phase::CrossAnswer(measure) => {
                charge!();
                let FrameAnswer::Layout(id) = child_answer(ctx) else {
                    unreachable!()
                };
                self.collect_cross(
                    ctx,
                    id,
                    !measure,
                    #[cfg(debug_assertions)]
                    budget,
                );
            }
            Phase::PlaceAnswer => {
                charge!();
                let FrameAnswer::Layout(id) = child_answer(ctx) else {
                    panic!("expected stretched fragment")
                };
                if let Err(error) = self.place(ctx, parent, id, false) {
                    finish_return!(error.into());
                }
                if !matches!(self.phase, Phase::Place) {
                    step_cold!();
                }
            }
            Phase::Collect
            | Phase::Base
            | Phase::Line
            | Phase::Resolve
            | Phase::Cross
            | Phase::Pack
            | Phase::Place
            | Phase::Finish => {}
            _ => {
                step_cold!();
            }
        }

        // 1. Collect items -> falls straight into Base.
        if matches!(self.phase, Phase::Collect) {
            loop {
                charge!();
                match self.children.step(ctx.tree) {
                    Some(Some(node)) => {
                        #[cfg(debug_assertions)]
                        {
                            budget.layout_work.flex_items += 1;
                        }
                        let s = ctx.tree.style(node);
                        self.independent = self.independent
                            && ctx.tree.parent(node) == Some(ctx.node)
                            && crate::resume::item(s, parent);
                        if in_flow(s) {
                            if s.flex_grow > 0. || s.flex_shrink > 0. {
                                self.flex_count = self.flex_count.saturating_add(1);
                                if self.flex_count == 1 {
                                    self.sole_flex = Some(node);
                                } else {
                                    self.sole_flex = None;
                                }
                            }
                            if self.fast && self.admission.exit.is_none() {
                                if let Err(error) = self.admission.item(
                                    node,
                                    parent,
                                    s,
                                    &self.c,
                                    ctx.tree.calc_table(),
                                ) {
                                    finish_return!(error.into());
                                }
                            }
                            if s.order == 0 {
                                self.in_source_order
                                    .push_back(node, ctx.tree.children(ctx.node).len());
                            } else {
                                let ord = &mut self.extras().ordered;
                                let len = ord.len();
                                ord.insert((s.order, len), node);
                            }
                        } else {
                            self.extras().positioned.push(node);
                        }
                    }
                    Some(None) => {}
                    None => {
                        self.fast &= self.admission.finish(ctx.node).is_none();
                        self.phase = Phase::Base;
                        break;
                    }
                }
            }
        }

        // 2. Base -> falls straight into Line.
        if matches!(self.phase, Phase::Base) {
            loop {
                charge!();
                // The lists of items take their room once: a list that doubled would
                // move half the items in one step.
                if self.items.is_empty() {
                    let ordered_len = self.extras.as_deref().map_or(0, |e| e.ordered.len());
                    let items = self.in_source_order.len() + ordered_len;
                    if self.items.capacity() < items {
                        self.items.reserve(items);
                    }
                    if self.targets.capacity() < items {
                        self.targets.reserve(items);
                    }
                }
                let next = if self.extras.is_none() {
                    self.in_source_order.pop_front()
                } else {
                    self.pop_next_ordered_item()
                };
                if let Some(node) = next {
                    let s = ctx.tree.style(node);
                    let empty_box = ctx.tree.children(node).is_empty()
                        && ctx.tree.text(node).is_empty()
                        && !ctx.tree.has_measured_leaf(node)
                        && s.block.is_none()
                        && matches!(s.display, Display::Block | Display::Flex);
                    let mut item =
                        match Item::new(node, parent, s, &self.c, ctx.tree.calc_table(), empty_box)
                        {
                            Ok(item) => item,
                            Err(error) => finish_return!(error.into()),
                        };
                    // Sole flexible item theorem (CSS Flexbox §9.7): on a single-line
                    // container with definite main size, if one item is the sole item
                    // with grow > 0 or shrink > 0, has grow >= 1 and shrink >= 1, and
                    // has a known minimum (not auto), its final main size is
                    // clamp(remaining, min, max) independent of its intrinsic base size.
                    if self.flex_count == 1
                        && self.sole_flex == Some(node)
                        && item.base.is_none()
                        && item.minimum.is_some()
                        && self.c.inner[a].is_some()
                        && self.c.definite[a]
                        && self.c.ratio_axis != Some(a)
                        && !(a == 1 && self.c.content_limits.any())
                        && parent.flex_wrap == FlexWrap::Nowrap
                        && self.space.fragmentainer.is_none()
                        && s.flex_grow >= 1.
                        && s.flex_shrink >= 1.
                        && !item.has_keywords(s, a)
                        && s.aspect_ratio.is_none()
                        && !s.leaf_sizing.is_replaced()
                        && item.axis == a
                    {
                        item.base = item.minimum;
                    }
                    let fit = item.fit_inline_question(s, &self.c, ctx, self.space.env, false);
                    let max_first = item.fit_reads_max_content_first(s);
                    self.items.push(item);
                    if let Some((offer, mut question, fitted_minimum)) = fit {
                        let max_first = max_first && !fitted_minimum;
                        if let (true, QuestionKind::Intrinsic(input)) =
                            (max_first, &mut question.kind)
                        {
                            input.max_content_only = true;
                        }
                        self.phase = Phase::BaseFitAnswer(offer, fitted_minimum, max_first);
                        finish_return!(FrameStep::Ask(question));
                    } else if let Some(q) = self.measure_base(
                        ctx,
                        parent,
                        s,
                        None,
                        if ctx.prior.is_none() && budget.remaining >= 4096 {
                            4096
                        } else {
                            64
                        },
                    ) {
                        finish_return!(FrameStep::Ask(q));
                    }
                } else {
                    if let Some(l) = self.lines.last() {
                        self.natural_main =
                            self.natural_main.max(l.hypothetical.saturate_to_unit());
                    }
                    if self.breaks_again(parent) {
                        self.phase = Phase::Rebreak;
                        break;
                    }
                    let mut content = self.natural_main;
                    if let (0, Available::Definite(v)) = (a, self.space.available[a]) {
                        content = content.min((v - self.c.metrics.edges[a]).max(ZERO));
                    }
                    self.main = self.used_inner(a, content);
                    self.phase = Phase::Line;
                    break;
                }
            }
        }

        // 3. Line -> Resolve -> Cross.
        while matches!(self.phase, Phase::Line | Phase::Resolve | Phase::Cross) {
            if matches!(self.phase, Phase::Line) {
                charge!();
                if self.line == self.lines.len() {
                    let adjustment = self.extras.as_deref().map_or(0, |e| e.column_adjustment);
                    self.cross = self.used_inner(b, unit(self.cross_sum + adjustment));
                    if b == 1
                        && parent.flex_wrap == FlexWrap::Nowrap
                        && !self.lines.is_empty()
                        && !self.c.metrics.has_ratio()
                        && !parent.has_intrinsic_bounds(1)
                    {
                        if let Some(height) = self.space.block_measurement_target() {
                            self.cross = (height - self.c.metrics.edges[1]).max(ZERO);
                        }
                    }
                    self.line = 0;
                    self.i = 0;
                    self.phase = if self.lines.is_empty() {
                        self.after_lines()
                    } else {
                        Phase::Pack
                    };
                    break;
                }
                let l = &self.lines[self.line];
                let capacity = i64::from(self.main.raw()) - l.extras;
                self.fast &= l
                    .bases
                    .exit(capacity, l.hypothetical.raw() - l.extras)
                    .is_none();
                self.i = l.start;
                let growing = l.hypothetical.raw() < i64::from(self.main.raw());
                let resolution = if self.fast {
                    Lengths::Stack(Stack::new(
                        capacity,
                        &l.bases,
                        &self.targets[l.start..l.end],
                    ))
                } else {
                    Lengths::General(Resolution::new(capacity, growing))
                };
                #[cfg(debug_assertions)]
                if let Some(counts) = budget.flex_paths.as_mut().filter(|c| c.node == ctx.node) {
                    match resolution {
                        Lengths::Stack(_) => counts.stack += 1,
                        Lengths::General(_) => counts.general += 1,
                    }
                }
                self.resolution = Some(resolution);
                if !growing
                    && l.bases.shrink.is_some()
                    && l.hypothetical.raw() > i64::from(self.main.raw())
                {
                    self.phase = Phase::Minimum;
                    step_cold!();
                    continue;
                }
                self.phase = Phase::Resolve;
            }

            if matches!(self.phase, Phase::Resolve) {
                let l = &self.lines[self.line];
                let targets = &mut self.targets[l.start..l.end];
                match self.resolution.as_mut().unwrap() {
                    Lengths::Stack(path) => loop {
                        charge!();
                        if path.step(targets) {
                            break;
                        }
                    },
                    Lengths::General(rounds) => loop {
                        charge!();
                        if rounds.step(targets) {
                            break;
                        }
                    },
                }
                self.begin_cross();
            }

            if matches!(self.phase, Phase::Cross) {
                let grows = self.cross_grows();
                let skip_cross = parent.flex_wrap == FlexWrap::Nowrap
                    && self.c.inner[b].is_some()
                    && !grows
                    && !self.lines[self.line].has_baseline;
                loop {
                    charge!();
                    let l = &mut self.lines[self.line];
                    if self.i == l.end {
                        // A single column takes its intrinsic inline size
                        // from the largest outer contribution (Flexbox §9.9.2).
                        if a == 0 || parent.flex_wrap != FlexWrap::Nowrap {
                            let outer = l.cross;
                            l.cross = l.groups.extent(outer);
                            if let Some(extras) = &mut self.extras {
                                if let Some(groups) = extras.column_baselines.take() {
                                    extras.column_adjustment +=
                                        i64::from(groups.extent(outer).raw())
                                            - i64::from(l.cross.raw());
                                }
                            }
                        }
                        self.cross_sum += i64::from(l.cross.raw());
                        if self.line > 0 {
                            self.cross_sum += i64::from(self.c.gap[b].raw());
                        }
                        self.line += 1;
                        self.phase = Phase::Line;
                        break;
                    }
                    let skip_cross =
                        skip_cross && !self.items[self.i].refits_inline_size(&self.c, ctx.tree);
                    if skip_cross {
                        l.main_used += i64::from(self.targets[self.i].size.raw());
                    }
                    if let Some(natural) = self.items[self.i].final_id {
                        let item = &self.items[self.i];
                        let target = self.targets[self.i].size + item.metrics.edges[item.axis];
                        let style = ctx.tree.style(item.node);
                        if !natural_fragment_matches(ctx.arena, natural, a, target, style) {
                            let old = self.take_final(self.i).unwrap();
                            ctx.arena.release(old);
                            self.items[self.i].natural_cross = false;
                        }
                    }
                    if skip_cross {
                        self.i += 1;
                    } else if let Some(natural) = self.items[self.i].final_id {
                        // Placement compares its height with the line's again.
                        self.items[self.i].natural_cross |= grows && self.items[self.i].stretch;
                        self.collect_cross(
                            ctx,
                            natural,
                            false,
                            #[cfg(debug_assertions)]
                            budget,
                        );
                    } else {
                        finish_return!(self.ask_cross(ctx, parent));
                    }
                }
            }
        }

        // 4. Pack -> Place.
        while matches!(self.phase, Phase::Pack | Phase::Place) {
            if matches!(self.phase, Phase::Pack) {
                charge!();
                self.pack(parent);
            }
            if matches!(self.phase, Phase::Place) {
                loop {
                    charge!();
                    let (end, line_cross) = {
                        let l = &self.lines[self.line];
                        (l.end, l.cross)
                    };
                    if self.i == end {
                        self.line += 1;
                        if self.line == self.lines.len() {
                            self.phase = self.after_lines();
                            if matches!(self.phase, Phase::Positioned) {
                                self.i = 0;
                            }
                        } else {
                            self.phase = Phase::Pack;
                        }
                        break;
                    }
                    if self.items[self.i].natural_cross {
                        let keep = self.items[self.i].final_id.is_some_and(|id| {
                            let target = self.items[self.i].stretched(&self.c, line_cross);
                            let style = ctx.tree.style(self.items[self.i].node);
                            natural_fragment_matches(ctx.arena, id, b, target, style)
                        });
                        if !keep {
                            if let Some(old) = self.take_final(self.i) {
                                ctx.arena.release(old);
                            }
                        }
                    }
                    if let Some(id) = self.take_final(self.i) {
                        if let Err(error) = self.place(ctx, parent, id, true) {
                            finish_return!(error.into());
                        }
                        if !matches!(self.phase, Phase::Place) {
                            step_cold!();
                        }
                    } else {
                        finish_return!(self.ask_place(ctx, parent, line_cross));
                    }
                }
            }
        }

        // 5. Trailing positioned / out-of-flow phases before Finish.
        if matches!(
            self.phase,
            Phase::Positioned | Phase::ResolvePositioned | Phase::PositionedDescendants
        ) {
            step_cold!();
        }

        // 6. Finish.
        if matches!(self.phase, Phase::Finish) {
            if self.resume.is_some() {
                if let Some(step) = self.finish_resume(
                    ctx,
                    parent,
                    budget,
                    &mut steps,
                    limit,
                    #[cfg(debug_assertions)]
                    &mut before_scroll,
                ) {
                    finish_return!(step);
                }
                #[cfg(debug_assertions)]
                {
                    budget.layout_work.scroll_rectangles +=
                        self.scroll_visits().saturating_sub(before_scroll);
                }
                return self.step(ctx, parent, budget, limit - steps);
            }
            if steps >= limit || !budget.charge(1) {
                finish_return!(FrameStep::Continue);
            }
            self.independent &= self.placed.len() == ctx.tree.children(ctx.node).len()
                && self.main < U::MAX - self.c.metrics.edges[1]
                && self.proved;
            finish_return!(self.finish_fragment(ctx, parent));
        }

        finish_return!(FrameStep::Continue);
    }

    /// The phase once every line is placed.
    fn after_lines(&self) -> Phase {
        match self.extras.as_deref() {
            Some(e) if !e.positioned.is_empty() => Phase::Positioned,
            Some(e) if !e.pending_oof.is_empty() => Phase::ResolvePositioned,
            _ => Phase::Finish,
        }
    }

    #[inline(never)]
    fn ask_cross(&mut self, ctx: &StepContext<'_>, parent: &BoxStyle) -> FrameStep {
        let growing_cross = self.cross_grows();
        let c = &self.c;
        let b = 1 - c.main;
        let item = &mut self.items[self.i];
        let style = ctx.tree.style(item.node);
        let known = if parent.flex_wrap == FlexWrap::Nowrap {
            c.inner[b]
        } else {
            None
        };
        let definite = c.stretches_definitely(b);
        let stretch = known.filter(|_| item.stretch).map(|v| (v, definite));
        item.quirks_bound = self.mode == FlexMode::Quirks
            && b == 1
            && item.axis == 0
            && c.writing.mode == WritingMode::HorizontalTb
            && (parent.flex_wrap != FlexWrap::Nowrap || c.item_basis()[1].is_none())
            && style.leaf_sizing.is_replaced()
            && (style.min_size[1].is_percentage() || style.max_size[1].is_percentage());
        let mut measure = item.quirks_bound
            || (item.stretch && (growing_cross || (stretch.is_none() && !self.fast)))
            || (item.stretch_bound && (growing_cross || known.is_none() || !c.definite[b]));
        let natural_cross = measure
            && !item.quirks_bound
            && !item.stretch_bound
            && b == 1
            && item.axis == 0
            && !growing_cross
            && stretch.is_none()
            && self.space.fragmentainer.is_none()
            && item.cross.is_none()
            && natural_height_item(ctx.tree, ctx.arena, item.node, style);
        if natural_cross {
            measure = false;
            item.natural_cross = true;
        }
        self.phase = Phase::CrossAnswer(measure);
        let mut question = item.layout_question(
            style,
            c,
            self.space.env,
            self.targets[self.i].size,
            stretch,
            measure,
            item.uses_ratio_content_floor(style) && !style.leaf_sizing.is_replaced(),
        );
        if let Some(offer) = item.cross_fit(style, c, ctx.tree, &self.space, &mut question.kind) {
            self.phase = Phase::CrossFitAnswer(offer);
        }
        FrameStep::Ask(question)
    }
}
