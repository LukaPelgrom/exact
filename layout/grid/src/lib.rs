//! Resumable grid placement, sizing and alignment (LLP 1186 E3, E4).
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use exact_layout::no_std_prelude::{self, *};
mod contribution;
mod geometry;
mod lanes;
mod named_lines;
mod oof;
mod placement;
mod position;
mod repeat;
mod simple_inline;
mod sizing;
mod style;
mod table;
mod table_columns;
mod table_rows;
mod tracks;

use alloc::collections::{BTreeMap, VecDeque};
use exact_layout::*;
use geometry::*;
pub use named_lines::{valid_name as is_grid_line_name, GridLineNames};
use placement::Item;
pub use placement::{project_subgrid_axis, GridPlacement, MAX_GRID_TRACKS};
use position::Positioned;
pub use repeat::auto_repeat_count;
use repeat::RepeatPlan;
use simple_inline::support::{retire_fragments, ChildFragments};
use sizing::{AxisSizing, Progress};
use style::{as_self, resolve_alignment, ContentAlign};
use table::TableTracks;
pub use table::{set_part_sizes, set_table_tracks, TableArea, TableGroup, MAX_TABLE_COLUMNS};
use tracks::{unit, Contribution};

pub fn register_grid(registry: &mut SolverRegistry) {
    registry.grid = |_, kind| Ok(Box::new(GridFrame::new(kind)));
}

pub fn register_measured_grid(registry: &mut SolverRegistry) {
    registry.grid = |_, kind| {
        Ok(Box::new(GridFrame::with_children(
            kind,
            BoxChildren::measured,
        )))
    };
}

enum Phase {
    Initialize,
    PrepareRepeat(usize),
    Place,
    Size(usize),
    PrepareRows(usize),
    RecordIntrinsicRows(usize),
    ReviewInline,
    Layout,
    Position,
    Forward(usize, bool),
    OutOfFlow,
    Publish,
    Release,
}

struct RowMeasureSpec {
    space: ConstraintSpace,
    exact_only: bool,
    fitted_inline: bool,
}

struct RowMeasured {
    id: FragmentId,
    spec: RowMeasureSpec,
}

impl RowMeasured {
    fn retire(rows: &mut Vec<Option<Self>>, arena: &FragmentArena) {
        if !rows.is_empty() {
            retire_fragments(
                arena,
                core::mem::take(rows)
                    .into_iter()
                    .flatten()
                    .map(|r| r.id)
                    .collect(),
            );
        }
    }
}

enum ContributionProbe {
    Column,
    RatioColumn(AspectRatio, ConstraintSpace),
    Row(Option<RowMeasureSpec>),
}

enum Pending {
    ContainerInline,
    Contribution(usize, ContributionProbe),
    FitInline(usize, ItemGeometry, bool),
    Layout(usize, ItemGeometry),
    Stretch(usize),
    Positioned(Positioned),
}

#[derive(Default)]
struct GridBaselines {
    first: Option<((usize, usize), LayoutUnit)>,
    last: Option<((usize, usize), LayoutUnit)>,
    /// Distance from a grid line, by axis and alignment edge.
    shared: [[BTreeMap<usize, i64>; 2]; 2],
}

fn sharing_edge(span: core::ops::Range<usize>, end: bool) -> (usize, usize) {
    if end {
        (1, span.end)
    } else {
        (0, span.start)
    }
}

struct LaidOutItem {
    id: FragmentId,
    geometry: ItemGeometry,
}

#[derive(Clone, Copy)]
enum ColumnInput {
    Content(MinMaxSizes),
    Remeasure,
    /// Inline size with a zero column basis for edges, and the row extent
    /// recorded while fitting an intrinsic column or row.
    Orthogonal(LayoutUnit, Option<LayoutUnit>),
    /// Row extent and fitted inline size from column review.
    RowFit {
        row: LayoutUnit,
        inline: LayoutUnit,
    },
}

#[derive(Clone, Copy)]
struct InlineContribution {
    input: ColumnInput,
    // The row can raise the automatic minimum above the initial column cap.
    initial: Contribution,
    revised: Option<(bool, Contribution)>,
}

pub struct GridFrame {
    children_of: fn(NodeKey) -> BoxChildren,
    kind: QuestionKind,
    phase: Phase,
    pending: Option<Pending>,
    geometry: Option<BoxGeometry>,
    placement: Option<GridPlacement>,
    repeats: [RepeatPlan; 2],
    axes: [Option<AxisSizing>; 2],
    intrinsic_min: Option<LayoutUnit>,
    inline_contributions: Vec<(usize, InlineContribution)>,
    inline_cursor: usize,
    column_review: Option<ColumnReview>,
    reviewed_columns: bool,
    repeat_columns: bool,
    repeated_for_intrinsic: bool,
    index: usize,
    refs: ChildFragments,
    laid_out: Vec<LaidOutItem>,
    laid_out_held_from: usize,
    row_measured: Vec<Option<RowMeasured>>,
    children: ChildList,
    out_of_flow: Vec<OutOfFlow>,
    positioned: VecDeque<OutOfFlow>,
    baselines: GridBaselines,
    overflow: LayoutRect,
    scroll_content: Option<ScrollContent>,
    measured_block: bool,
    lanes: Option<Box<lanes::Lanes>>,
}

/// The maps a frame keeps an entry of for each item or occupied cell go to the arena
/// when the frame ends, an entry a step.
impl Drop for GridFrame {
    fn drop(&mut self) {
        let Some(arena) = &self.refs.arena else {
            return;
        };
        if self.laid_out_held_from < self.laid_out.len() {
            retire_fragments(
                arena,
                self.laid_out
                    .drain(self.laid_out_held_from..)
                    .map(|item| item.id)
                    .collect(),
            );
        }
        RowMeasured::retire(&mut self.row_measured, arena);
        if let Some(placement) = &mut self.placement {
            placement.retire(arena);
        }
    }
}

impl GridFrame {
    pub fn new(kind: &QuestionKind) -> Self {
        Self::with_children(kind, BoxChildren::new)
    }

    fn with_children(kind: &QuestionKind, children_of: fn(NodeKey) -> BoxChildren) -> Self {
        Self {
            children_of,
            kind: kind.clone(),
            phase: Phase::Initialize,
            pending: None,
            geometry: None,
            placement: None,
            repeats: Default::default(),
            axes: [None, None],
            intrinsic_min: None,
            inline_contributions: Vec::new(),
            inline_cursor: 0,
            column_review: None,
            reviewed_columns: false,
            repeat_columns: false,
            repeated_for_intrinsic: false,
            index: 0,
            refs: ChildFragments::default(),
            laid_out: Vec::new(),
            laid_out_held_from: 0,
            row_measured: Vec::new(),
            children: ChildList::default(),
            out_of_flow: Vec::new(),
            positioned: VecDeque::new(),
            baselines: GridBaselines::default(),
            overflow: LayoutRect::default(),
            scroll_content: None,
            measured_block: true,
            lanes: None,
        }
    }

    fn start_layout(&mut self) {
        if let Some(p) = &self.placement {
            self.children = ChildList::with_hint(p.items.len() + p.out_of_flow.len());
        }
        self.inline_cursor = 0;
        self.phase = Phase::Layout;
    }

    fn minimum_pass(&self, axis: usize) -> bool {
        if matches!(self.kind, QuestionKind::Intrinsic(_)) {
            axis == 0 && self.intrinsic_min.is_none()
        } else {
            self.geometry.as_ref().unwrap().available[axis] == Available::MinContent
        }
    }

    #[inline(never)]
    fn initialize(&mut self, ctx: &StepContext<'_>) -> Result<(), LayoutRefusal> {
        let style = ctx.tree.style(ctx.node);
        self.scroll_content = style.is_scroll_container().then(ScrollContent::default);
        self.geometry = Some(
            BoxGeometry::new(style, &self.kind, ctx.tree.calc_table())
                .map_err(LayoutRefusal::InvalidLength)?,
        );
        if style.display.is_grid_lanes() {
            let axis = lanes::grid_axis_for(style);
            self.lanes = Some(Box::new(lanes::Lanes::new(axis)));
        }
        if style.grid_container.auto_repeat.iter().any(Option::is_some) {
            self.phase = Phase::PrepareRepeat(0);
            Ok(())
        } else {
            self.start_placement(ctx)
        }
    }

    #[cold]
    #[inline(never)]
    fn prepare_repeat(&mut self, ctx: &StepContext<'_>, axis: usize) -> Result<(), LayoutRefusal> {
        let style = ctx.tree.style(ctx.node);
        let geometry = self.geometry.as_ref().unwrap();
        if !self.repeats[axis].step(style, axis, geometry, ctx.tree.calc_table())? {
            return Ok(());
        }
        if axis == 0 {
            self.phase = Phase::PrepareRepeat(1);
            Ok(())
        } else {
            self.start_placement(ctx)
        }
    }

    fn start_placement(&mut self, ctx: &StepContext<'_>) -> Result<(), LayoutRefusal> {
        let style = ctx.tree.style(ctx.node);
        let explicit = [style.grid.columns.len(), style.grid.rows.len()];
        let mut placement = GridPlacement::new(
            ctx.tree,
            ctx.node,
            core::array::from_fn(|axis| self.repeats[axis].count(explicit[axis])),
            self.children_of,
        )?;
        if let Some(stack) = self.stack_axis() {
            placement = placement.for_lanes(1 - stack);
        }
        // Reconstruct the rows used to fit the grid only when an orthogonal
        // item can resolve its sizing edges differently in the final column.
        if let QuestionKind::Layout(space) | QuestionKind::Measure(space) = &self.kind {
            let fitted = style.size[0] == LengthValue::Auto
                && (space.auto_inline == AutoInline::FitContent
                    || style.display == Display::InlineGrid);
            if self.lanes.is_none() && (fitted || style.uses_intrinsic_keyword(0)) {
                placement.intrinsic_grid_mode = Some(style.writing.mode);
            }
        }
        placement.coverage = core::array::from_fn(|axis| {
            style.grid_container.auto_repeat[axis]
                .as_ref()
                .filter(|r| r.fit && self.stack_axis() != Some(axis))
                .map(|_| BTreeMap::new())
        });
        self.placement = Some(placement);
        self.phase = Phase::Place;
        Ok(())
    }

    #[inline(never)]
    fn start_axis(
        &mut self,
        ctx: &StepContext<'_>,
        axis: usize,
        retry: Option<LayoutUnit>,
    ) -> Result<(), UnitDiagnostic> {
        if self.stack_axis() == Some(axis) {
            return self.start_stack(ctx);
        }
        let placement = self.placement.as_ref().unwrap();
        let geometry = self.geometry.as_ref().unwrap();
        let intrinsic_columns = placement.measure_intrinsic_rows && axis == 0;
        let (basis, limits) = if intrinsic_columns {
            (None, [LayoutUnit::ZERO, LayoutUnit::MAX])
        } else if let Some(resolved) = retry {
            (retry, [resolved; 2])
        } else {
            (geometry.basis[axis], geometry.limits[axis])
        };
        let style = ctx.tree.style(ctx.node);
        let calc = ctx.tree.calc_table();
        let gap = used_gap(style.gap[axis], basis, calc)?;
        let mut sizing = AxisSizing::new(
            placement.first[axis]..placement.end[axis],
            gap,
            basis,
            limits,
            !intrinsic_columns && basis.is_none() && self.minimum_pass(axis),
            geometry.align[axis],
        );
        sizing.fit.ratio_minimum = geometry.ratio_minimum[axis];
        // Cyclic percentages resolve against the size from the first
        // pass. The resolved tracks cannot change that size a second time.
        if axis == 1 && retry.is_none() {
            sizing.fit.intrinsic_bounds = intrinsic_row_bounds(style, &self.kind);
        }
        // GRIDMIN and the row minimums take precedence over the table's
        // preferred size and maximum (CSS Tables 3 §3.9–10).
        if style.display == Display::Table {
            sizing.fit.intrinsic_bounds[0] |= axis == 1 || basis.is_some();
            sizing.table = Some(TableTracks::new(axis, sizing.count(), style, &self.kind));
        }
        sizing.fit_range =
            self.repeats[axis].fit_range(style.grid_container.auto_repeat[axis].as_ref());
        sizing.cyclic_percentages = basis.is_none() && style.gap[axis].reads_basis(calc);
        self.axes[axis] = Some(sizing);
        if axis == 0 {
            self.inline_cursor = 0;
        } else if retry.is_none() {
            RowMeasured::retire(&mut self.row_measured, ctx.arena);
        }
        self.phase = Phase::Size(axis);
        Ok(())
    }

    fn item(&self, index: usize) -> Item {
        self.placement.as_ref().unwrap().items[index]
    }

    fn range(&self, item: Item, axis: usize) -> core::ops::Range<usize> {
        item.range(axis, self.placement.as_ref().unwrap().first[axis])
    }

    fn allows_baseline_sharing(&self, axis: usize, display: Display) -> bool {
        axis == 0
            || display == Display::TableCell
            || !self.placement.as_ref().unwrap().has_table_cells
    }

    pub(crate) fn child_question(
        ctx: &StepContext<'_>,
        node: NodeKey,
        kind: QuestionKind,
    ) -> FrameStep {
        let solver = ctx.tree.style(node).display.child_solver();
        FrameStep::Ask(Question { solver, node, kind })
    }

    #[inline(never)]
    fn ask_in_flow(
        &mut self,
        ctx: &StepContext<'_>,
        index: usize,
        mut geometry: ItemGeometry,
        measure: bool,
        fitted_inline: bool,
    ) -> Result<FrameStep, UnitDiagnostic> {
        let node = self.item(index).node;
        let style = ctx.tree.style(node);
        if geometry.fit_inline && !measure && style.aspect_ratio.is_some() {
            let parent = self.geometry.as_ref().unwrap().writing;
            geometry.resolve_inline_fit(style, parent, None, ctx.tree.calc_table())?;
        }
        if geometry.fit_inline {
            let mut input = fit_content_input(&geometry.space, style, ctx.tree.epoch(node));
            input.fits_nested_table = style.part == Some(BoxPart::NestedTable);
            let kind = QuestionKind::Intrinsic(input);
            self.pending = Some(Pending::FitInline(index, geometry, measure));
            return Ok(Self::child_question(ctx, node, kind));
        }
        geometry.fit_block(style, ctx.tree.calc_table())?;
        let kind = if measure {
            let can_save = !matches!(self.kind, QuestionKind::Intrinsic(_))
                && (self.column_review.is_none() || self.reviewed_columns);
            let spec = if can_save {
                let deps = ctx.tree.deps(node);
                let block_independent = row_basis_independent(deps)
                    && style.aspect_ratio.is_none()
                    && !style.has_intrinsic_bounds(1)
                    && !style.establishes_columns()
                    && !style.is_scroll_container()
                    && style.writing.mode == WritingMode::HorizontalTb;
                if block_independent {
                    let natural_ok = natural_grid_item(ctx.tree, node, style);
                    let fixed_or_non_stretch = deps.available_block == 0
                        && (style.size[1] != LengthValue::Auto
                            || !matches!(
                                geometry.align[1],
                                AlignSelf::Normal | AlignSelf::Stretch
                            )
                            || style.leaf_sizing.is_replaced()
                            || !geometry.margin[1].iter().all(Option::is_some));
                    (natural_ok || fixed_or_non_stretch).then_some(RowMeasureSpec {
                        space: geometry.space,
                        exact_only: !natural_ok,
                        fitted_inline,
                    })
                } else {
                    None
                }
            } else {
                None
            };
            let ask_layout = spec.is_some() && matches!(self.kind, QuestionKind::Layout(_));
            self.pending = Some(Pending::Contribution(index, ContributionProbe::Row(spec)));
            if ask_layout {
                QuestionKind::Layout(geometry.space)
            } else {
                QuestionKind::Measure(geometry.space)
            }
        } else {
            let kind = QuestionKind::Layout(geometry.space);
            self.pending = Some(Pending::Layout(index, geometry));
            kind
        };
        Ok(Self::child_question(ctx, node, kind))
    }

    #[inline(never)]
    fn intrinsic_answer(
        &mut self,
        ctx: &StepContext<'_>,
    ) -> Result<Option<FrameAnswer>, UnitDiagnostic> {
        let size =
            self.axes[0].as_ref().unwrap().fit.inner + self.geometry.as_ref().unwrap().edges[0];
        if let (Some(min_content), QuestionKind::Intrinsic(input)) =
            (self.intrinsic_min, &self.kind)
        {
            let raw = MinMaxSizes {
                min_content,
                max_content: size.max(min_content),
            };
            let geom = self.geometry.as_ref().unwrap();
            let style = ctx.tree.style(ctx.node);
            let out = geom.intrinsic_widths(style, input, raw, ctx.tree.calc_table())?;
            return Ok(Some(FrameAnswer::Intrinsic(out)));
        }
        self.intrinsic_min = Some(size);
        self.reviewed_columns = false;
        self.repeat_columns = false;
        self.start_axis(ctx, 0, None)?;
        Ok(None)
    }

    #[inline(never)]
    fn finish_axis(
        &mut self,
        ctx: &StepContext<'_>,
        axis: usize,
    ) -> Result<Option<FrameAnswer>, UnitDiagnostic> {
        let intrinsic = matches!(self.kind, QuestionKind::Intrinsic(_));
        let style = ctx.tree.style(ctx.node);
        if self.placement.as_ref().unwrap().measure_intrinsic_rows {
            // The first orthogonal measurement prepared the row tracks.
            self.phase = if axis == 0 && self.axes[1].is_some() {
                Phase::Size(1)
            } else {
                Phase::RecordIntrinsicRows(0)
            };
            return Ok(None);
        }
        if self.stack_axis() == Some(axis) {
            self.fit_stack();
        }
        // Lanes have no row that an item's column could depend on.
        let review = self.column_review.is_some() && !self.reviewed_columns && self.lanes.is_none();
        let sizing = self.axes[axis].as_ref().unwrap();
        let (fit, geometry) = (&sizing.fit, self.geometry.as_ref().unwrap());
        let shrunk =
            axis == 1 && fit.basis.is_none() && geometry.shrinks_rows(fit.inner, fit.total());
        // Review columns against the intrinsic rows before resolving
        // percentages that depend on the grid's own block size.
        if axis == 1 && review {
            self.index = 0;
            self.phase = Phase::ReviewInline;
        } else if !(intrinsic && axis == 0) && (shrunk || sizing.needs_definite_pass()) {
            self.start_axis(ctx, axis, Some(sizing.fit.inner))?;
        } else if axis == 0 {
            if intrinsic && !review {
                return self.intrinsic_answer(ctx);
            }
            let stack = self.stack_axis();
            let geometry = self.geometry.as_mut().unwrap();
            if let QuestionKind::Measure(space) | QuestionKind::Layout(space) = &self.kind {
                let repeats = &style.grid_container.auto_repeat;
                let columns = repeats[0].is_some() && geometry.basis[0].is_none();
                let block = geometry.basis[1];
                geometry.fit_ratio_block(style, space, sizing.fit.inner, false);
                let rows = repeats[1].is_some() && geometry.basis[1] != block;
                if !self.repeated_for_intrinsic && (columns || rows) {
                    // Freeze the used width so the new placement cannot
                    // feed a different column contribution back into the count.
                    self.repeated_for_intrinsic = true;
                    geometry.basis[0] = Some(sizing.fit.inner);
                    self.repeats = Default::default();
                    self.inline_contributions.clear();
                    self.column_review = None;
                    self.reviewed_columns = false;
                    self.repeat_columns = false;
                    self.axes = [None, None];
                    self.placement.take().unwrap().retire(ctx.arena);
                    self.phase = Phase::PrepareRepeat(0);
                    return Ok(None);
                }
            }
            if stack == Some(0) {
                // The lanes' width is known, and with it what the items fit into.
                geometry.basis[0] = Some(sizing.fit.inner);
                self.start_axis(ctx, 0, None)?;
                return Ok(None);
            }
            let resolved = self.axes[1]
                .as_ref()
                .filter(|_| self.reviewed_columns)
                .and_then(AxisSizing::reviewed_basis);
            if self.axes[1]
                .as_ref()
                .is_some_and(|rows| rows.prepared_for(geometry.basis[1]))
            {
                self.phase = Phase::Size(1);
            } else {
                self.start_axis(ctx, 1, resolved)?;
            }
        } else {
            // Chromium gives the rows of grid lanes without items no height, after sizing
            // them for the absolute boxes.
            let geometry = self.geometry.as_ref().unwrap();
            if self.lanes.is_some() && self.placement.as_ref().unwrap().items.is_empty() {
                let fit = &mut self.axes[1].as_mut().unwrap().fit;
                let own = geometry.basis[1].filter(|_| !fit.intrinsic_bounds[1]);
                fit.inner = own.unwrap_or(geometry.limits[1][0]);
            }
            if self.stack_axis() == Some(0) && geometry.basis[0].is_none() {
                self.start_axis(ctx, 0, None)?;
            } else {
                self.start_layout();
            }
        }
        Ok(None)
    }

    #[inline(never)]
    fn record_layout(
        &mut self,
        ctx: &StepContext<'_>,
        index: usize,
        mut geometry: ItemGeometry,
        id: FragmentId,
        already_retained: bool,
    ) {
        if self.lanes.is_some() {
            self.stack_item(ctx, index, &mut geometry, id);
        }
        let parent = self.geometry.as_ref().unwrap();
        let item = self.item(index);
        let (size, lines) = ctx
            .arena
            .with(id, |f| (logical_size(parent.writing, f.size), f.baselines));
        for (axis, sz) in size.into_iter().enumerate() {
            let Some((b, use_end)) = geometry.baseline(parent, axis, sz, lines) else {
                continue;
            };
            let track = self.range(item, axis);
            let style = ctx.tree.style(item.node);
            let excluded = self.excludes_baseline(
                style,
                [axis, axis ^ usize::from(geometry.space.orthogonal_flow)],
                &track,
                lines,
                geometry.align[axis] == AlignSelf::LastBaseline,
                ctx.tree.calc_table(),
            );
            if excluded || !self.allows_baseline_sharing(axis, style.display) {
                geometry.align[axis] = if use_end {
                    AlignSelf::End
                } else {
                    AlignSelf::Start
                };
                geometry.safe[axis] = true;
                continue;
            }
            let (side, line) = sharing_edge(track, use_end);
            let distance = if use_end { sz - b } else { b };
            let margin = geometry.margin[axis][side].unwrap_or_default();
            let extent = i64::from(distance.raw()) + i64::from(margin.raw());
            self.baselines.shared[axis][side]
                .entry(line)
                .and_modify(|cur| *cur = (*cur).max(extent))
                .or_insert(extent);
        }
        if !already_retained {
            ctx.arena.retain(id);
        }
        // The list takes its room once: one that doubled would move half the items in a
        // step.
        if self.laid_out.capacity() == 0 {
            self.laid_out = Vec::with_capacity(self.placement.as_ref().unwrap().items.len());
        }
        self.laid_out.push(LaidOutItem { id, geometry });
    }

    fn try_reuse_row_measured(
        &self,
        ctx: &StepContext<'_>,
        saved: &RowMeasured,
        layout_geo: &ItemGeometry,
    ) -> bool {
        let spec = &saved.spec;
        let space = &layout_geo.space;
        if spec.space.writing != space.writing
            || spec.space.percent_basis[0] != space.percent_basis[0]
            || spec.space.available[0] != space.available[0]
            || spec.fitted_inline != layout_geo.fit_inline
            || (!spec.fitted_inline && spec.space.fixed[0] != space.fixed[0])
        {
            return false;
        }
        if space.fixed[1] == spec.space.fixed[1] {
            return true;
        }
        let Some((target_h, _)) = space.fixed[1].filter(|_| !spec.exact_only) else {
            return false;
        };
        let writing = self.geometry.as_ref().unwrap().writing;
        ctx.arena.with(saved.id, |f| {
            logical_size(writing, f.size)[1] == target_h && f.out_of_flow.is_empty()
        })
    }

    fn logical_size(&self) -> [LayoutUnit; 2] {
        let edges = self.geometry.as_ref().unwrap().edges;
        core::array::from_fn(|axis| self.axes[axis].as_ref().unwrap().fit.inner + edges[axis])
    }

    fn advance(
        &mut self,
        ctx: &mut StepContext<'_>,
        budget: &mut Budget,
    ) -> Result<FrameStep, LayoutRefusal> {
        while budget.charge(1) {
            if let Some(pending) = self.pending.take() {
                let answer = ctx.child.expect("grid child answer expected")?;
                match pending {
                    Pending::ContainerInline => {
                        let FrameAnswer::Intrinsic(sizes) = answer else {
                            unreachable!("container fit returns intrinsic inline sizes")
                        };
                        self.fit_container(ctx, sizes)?;
                    }
                    Pending::Contribution(index, probe) => {
                        if let Some(step) = self.advance_contribution(ctx, index, probe, answer)? {
                            return Ok(step);
                        }
                    }
                    Pending::FitInline(index, mut geometry, measure) => {
                        let FrameAnswer::Intrinsic(sizes) = answer else {
                            unreachable!("fit-content question returns inline sizes")
                        };
                        let style = ctx.tree.style(self.item(index).node);
                        let parent = self.geometry.as_ref().unwrap().writing;
                        geometry.resolve_inline_fit(
                            style,
                            parent,
                            Some(sizes),
                            ctx.tree.calc_table(),
                        )?;
                        return Ok(self.ask_in_flow(ctx, index, geometry, measure, true)?);
                    }
                    Pending::Layout(index, geometry) => {
                        let FrameAnswer::Layout(id) = answer else {
                            panic!("grid child layout returned intrinsic sizes")
                        };
                        self.record_layout(ctx, index, geometry, id, false);
                    }
                    Pending::Stretch(index) => {
                        let FrameAnswer::Layout(id) = answer else {
                            unreachable!("a layout question returns a layout")
                        };
                        ctx.arena.retain(id);
                        let before = core::mem::replace(&mut self.laid_out[index].id, id);
                        ctx.arena.release(before);
                    }
                    Pending::Positioned(mut position) => {
                        let style = ctx.tree.style(position.node);
                        let Some(id) = position.fit.accept(answer, style) else {
                            return Ok(self.ask_positioned(ctx, position));
                        };
                        let (size, overflow, has_oof) = ctx.arena.with(id, |f| {
                            (
                                f.size,
                                f.overflow_for_parent(ctx.tree.style(f.node)),
                                !f.out_of_flow.is_empty(),
                            )
                        });
                        let placed = PlacedChild {
                            offset: position.offset(size),
                            fragment: id,
                        };
                        self.place_fragment(ctx, placed, overflow, has_oof, false);
                    }
                }
                continue;
            }

            match self.phase {
                Phase::Initialize => {
                    self.refs.arena = Some(ctx.arena.clone());
                    self.initialize(ctx)?;
                    if let Some(input) = self.container_probe(ctx) {
                        self.pending = Some(Pending::ContainerInline);
                        let kind = QuestionKind::Intrinsic(input);
                        return Ok(Self::child_question(ctx, ctx.node, kind));
                    }
                }
                Phase::PrepareRepeat(axis) => self.prepare_repeat(ctx, axis)?,
                Phase::Place => {
                    if self.placement.as_mut().unwrap().step(ctx.tree)? {
                        self.start_axis(ctx, 0, None)?;
                    }
                }
                Phase::Size(_) | Phase::PrepareRows(_) => {
                    let axis = if let Phase::Size(axis) = self.phase {
                        axis
                    } else {
                        1
                    };
                    let count = self.placement.as_ref().unwrap().items.len();
                    let sizing = self.axes[axis].as_mut().unwrap();
                    let coverage = self.placement.as_ref().unwrap().coverage[axis].as_ref();
                    match sizing.step(
                        ctx,
                        axis,
                        count,
                        &self.repeats[axis],
                        coverage,
                        #[cfg(debug_assertions)]
                        budget,
                    ) {
                        Progress::Continue => {}
                        Progress::Initialized => {
                            if let Phase::PrepareRows(index) = self.phase {
                                self.phase = Phase::Size(0);
                                return Ok(self.measure_column(ctx, index)?);
                            }
                        }
                        Progress::Refused(error) => return Err(error),
                        Progress::Collect(index) => {
                            if let Some(question) = self.collect(ctx, axis, index)? {
                                return Ok(question);
                            }
                        }
                        Progress::Done => {
                            if let Some(answer) = self.finish_axis(ctx, axis)? {
                                return Ok(FrameStep::Finish(answer));
                            }
                        }
                    }
                }
                Phase::RecordIntrinsicRows(slot) => {
                    if let Some((index, c)) = self.inline_contributions.get(slot) {
                        if let ColumnInput::Orthogonal(initial, _) = c.input {
                            let item = self.item(*index);
                            let span = self.range(item, 1);
                            let rows = self.axes[1].as_ref().unwrap();
                            let columns = self.axes[0].as_ref().unwrap();
                            let row = rows.area(span.clone()).1;
                            // Two fixed maxima need no intrinsic fit. A percentage
                            // column can become fixed once its grid has a width.
                            if rows.fixed_maximum(&span) != Some(row)
                                || columns.fixed_maximum(&self.range(item, 0)).is_none()
                            {
                                self.inline_contributions[slot].1.input =
                                    ColumnInput::Orthogonal(initial, Some(row));
                            }
                        }
                        self.phase = Phase::RecordIntrinsicRows(slot + 1);
                    } else {
                        self.placement.as_mut().unwrap().measure_intrinsic_rows = false;
                        self.start_axis(ctx, 0, None)?;
                    }
                }
                Phase::ReviewInline => {
                    // CSS Grid §12.1 allows one column repeat per size question.
                    if self.index < self.inline_contributions.len() {
                        #[cfg(debug_assertions)]
                        {
                            budget.layout_work.grid_ratio_items += 1;
                        }
                        let (index, part) = &self.inline_contributions[self.index];
                        let ColumnInput::Content(content) = part.input else {
                            return Ok(self.measure_column(ctx, *index)?);
                        };
                        self.review_ratio_column(ctx, self.item(*index), content)?;
                        self.index += 1;
                    } else {
                        self.index = 0;
                        self.reviewed_columns = true;
                        let result = if self.repeat_columns {
                            self.start_axis(ctx, 0, None).map(|_| None)
                        } else if matches!(self.kind, QuestionKind::Intrinsic(_)) {
                            self.intrinsic_answer(ctx)
                        } else {
                            self.finish_axis(ctx, 1)
                        };
                        if let Some(answer) = result? {
                            return Ok(FrameStep::Finish(answer));
                        }
                    }
                }
                Phase::Layout => {
                    if let Some(&item) = self.placement.as_ref().unwrap().items.get(self.index) {
                        let index = self.index;
                        let geometry = if self.lanes.is_some() {
                            self.lanes_geometry(ctx, index)?
                        } else {
                            self.layout_geometry(ctx, item, index)?
                        };
                        self.index += 1;
                        if let Some(saved) = self.row_measured.get_mut(index).and_then(Option::take)
                        {
                            if self.try_reuse_row_measured(ctx, &saved, &geometry) {
                                self.record_layout(ctx, index, geometry, saved.id, true);
                                continue;
                            }
                            ctx.arena.release(saved.id);
                        }
                        return Ok(self.ask_in_flow(ctx, index, geometry, false, false)?);
                    }
                    if self.lanes.is_some() {
                        if let Some(question) = self.align_stack(ctx)? {
                            return Ok(question);
                        }
                    }
                    let writing = self.geometry.as_ref().unwrap().writing;
                    self.overflow = border_box(physical_size(writing, self.logical_size()));
                    self.index = 0;
                    self.phase = Phase::Position;
                }
                Phase::Position => {
                    if self.index < self.laid_out.len() {
                        self.place_child(ctx, self.index)?;
                        self.index += 1;
                    } else {
                        self.index = 0;
                        let has_oof = !self.placement.as_ref().unwrap().out_of_flow.is_empty()
                            || !self.positioned.is_empty();
                        self.phase = if has_oof {
                            Phase::OutOfFlow
                        } else {
                            Phase::Publish
                        };
                    }
                }
                Phase::Forward(index, in_flow) => {
                    let child = self.children.get(self.children.len() - 1).unwrap();
                    let (entry, oof_len) = ctx.arena.with(child.fragment, |fragment| {
                        (
                            fragment.out_of_flow[index].forwarded(child.offset, fragment, ctx.tree),
                            fragment.out_of_flow.len(),
                        )
                    });
                    self.positioned.push_back(entry);
                    self.phase = if index + 1 < oof_len {
                        Phase::Forward(index + 1, in_flow)
                    } else if in_flow {
                        Phase::Position
                    } else {
                        Phase::OutOfFlow
                    };
                }
                Phase::OutOfFlow => {
                    if let Some(step) = self.position_next(ctx)? {
                        return Ok(step);
                    }
                }
                Phase::Publish => {
                    self.publish(ctx);
                    if self.refs.retained.is_empty() {
                        return Ok(self.finish_layout());
                    }
                }
                Phase::Release => {
                    let Some(id) = self.refs.retained.pop() else {
                        return Ok(self.finish_layout());
                    };
                    ctx.arena.release(id);
                }
            }
        }
        Ok(FrameStep::Continue)
    }
}

impl SolverFrame for GridFrame {
    fn prepare_for_pool(&mut self) -> bool {
        simple_inline::support::prepare_grid_frame_for_pool(self)
    }

    fn recycle(&mut self, _node: NodeKey, kind: &QuestionKind) -> bool {
        self.kind = kind.clone();
        true
    }

    fn allows_cold_inline_dispatch(&self) -> bool {
        true
    }

    fn try_answer_inline(
        &self,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        simple_inline::support::try_answer_empty_grid(kind, ctx, budget)
    }

    fn try_answer_cold_inline(
        &self,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        simple_inline::try_answer_cold_grid(kind, ctx, cold, budget)
    }

    fn finished_children(&self, kept: CompletedChildren<'_>) {
        if self.lanes.as_ref().is_some_and(|lanes| lanes.recorded) {
            kept.keep();
        }
    }

    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        #[cfg(debug_assertions)]
        let before = self.scroll_content.map_or(0, ScrollContent::visits);
        let step = self.advance(ctx, budget).unwrap_or_else(FrameStep::Refuse);
        #[cfg(debug_assertions)]
        {
            budget.layout_work.scroll_rectangles +=
                self.scroll_content.map_or(0, ScrollContent::visits) - before;
        }
        step
    }
}
