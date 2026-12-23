//! Grid lanes (`display: grid-lanes`, CSS Grid 3): tracks in one axis, sized as a grid's,
//! and items stacked in the other. `GridFrame` runs both; this is what lanes change.
pub(crate) mod incremental;

#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::placement::placement;
use crate::tracks::{Breadth, SmallBuf, Track};
use crate::*;
use alloc::rc::Rc;

const ZERO: LayoutUnit = LayoutUnit::ZERO;
/// The end of a collapsed lane, which holds nothing.
const NO_ROOM: i64 = i64::MAX / 4;

/// The axis with the tracks: rows if only `grid-template-rows` gives any, and columns
/// otherwise.
#[inline]
pub(crate) fn grid_axis_for(s: &BoxStyle) -> usize {
    let row_lanes = s.grid.columns.is_empty()
        && s.grid_container.auto_repeat[0].is_none()
        && (!s.grid.rows.is_empty() || s.grid_container.auto_repeat[1].is_some());
    usize::from(row_lanes)
}

/// The gap between stacked items and the distance by which a lane may be further along
/// than the shortest and still take the next item (`flow-tolerance`).
fn stacking(
    s: &BoxStyle,
    text: &TextStyle,
    stack: usize,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<(LayoutUnit, i64), UnitDiagnostic> {
    let tolerance = match s.grid_container.flow_tolerance {
        GridFlowTolerance::Infinite => i64::MAX,
        GridFlowTolerance::Normal => i64::from(text.font_size_unit()?.raw()),
        GridFlowTolerance::Length(value) => i64::from(used_gap(value, basis, calc)?.raw()),
    };
    Ok((used_gap(s.gap[stack], basis, calc)?, tolerance))
}

fn lanes_shape(
    geometry: &BoxGeometry,
    style: &BoxStyle,
    grid_axis: usize,
    [grid_gap, stack_gap]: [LayoutUnit; 2],
    tolerance: i64,
) -> LanesShape {
    LanesShape {
        grid_gap,
        stack_gap,
        stack_basis: geometry.definite(1 - grid_axis),
        tolerance,
        content_start: LayoutPoint {
            x: geometry.start[0],
            y: geometry.start[1],
        },
        padding: geometry.padding,
        border: style.border,
        justify_items: style.grid_container.justify_items,
        align_items: style.align_items,
    }
}

fn track_areas(tracks: &[Track]) -> impl Iterator<Item = (i64, LayoutUnit)> + '_ {
    tracks.iter().map(|track| (track.start, track.base))
}

/// How far each lane is filled, and where the search for the next one starts.
pub(crate) struct LaneState {
    /// Each lane's end past the gap that follows its last item.
    ends: SmallBuf<i64, 8>,
    cursor: usize,
    /// The first and last lines of the items in column lanes, from the container's top.
    baselines: Baselines,
}

/// The lanes an item takes and its start in the stacking axis.
#[derive(Clone, Copy)]
pub(crate) struct LanePlace {
    lane: usize,
    span: usize,
    explicit: bool,
    stack_pos: i64,
}

impl LanePlace {
    #[inline]
    fn record(&self, outer_stack: i64) -> LaneItemRecord {
        let clamp = |v: i64| v.clamp(i32::MIN.into(), i32::MAX.into()) as i32;
        LaneItemRecord {
            start_lane: self.lane as u16,
            span: self.span as u16,
            stack_start: clamp(self.stack_pos),
            outer_stack: clamp(outer_stack),
        }
    }
}

impl LaneState {
    fn empty(lanes: usize) -> Self {
        Self {
            ends: SmallBuf::from_elem(0, lanes),
            cursor: 0,
            baselines: Baselines::default(),
        }
    }

    /// The first lane from the cursor on that is within the tolerance of the shortest
    /// (CSS Grid 3 §4.1).
    #[inline]
    fn pick(&self, explicit: Option<usize>, span: usize, tolerance: i64) -> LanePlace {
        let start = |lane: usize| {
            let ends = &self.ends[lane..lane + span];
            ends.iter().fold(0, |start, &end| start.max(end))
        };
        let (lane, stack_pos) = if let Some(lane) = explicit {
            (lane, start(lane))
        } else {
            let last = self.ends.len() - span;
            let shortest = (0..=last).map(start).min().unwrap_or(0);
            let limit = shortest.saturating_add(tolerance).min(NO_ROOM - 1);
            let from = if self.cursor <= last { self.cursor } else { 0 };
            (from..=last)
                .chain(0..from)
                .map(|lane| (lane, start(lane)))
                .find(|&(_, start)| start <= limit)
                .unwrap_or((0, shortest))
        };
        LanePlace {
            lane,
            span,
            explicit: explicit.is_some(),
            stack_pos,
        }
    }

    /// Negative margins can take the gap after the item, but not move its lanes back.
    #[inline]
    fn place(&mut self, at: &LanePlace, outer_stack: i64, gap: LayoutUnit) {
        let past = at.lane + at.span;
        let taken = outer_stack.saturating_add(gap.raw().into()).max(0);
        self.ends[at.lane..past].fill(at.stack_pos + taken);
        if !at.explicit {
            self.cursor = if past >= self.ends.len() { 0 } else { past };
        }
    }

    #[inline]
    fn include_lines(&mut self, lines: Baselines, top: i64) {
        include_lines(&mut self.baselines, lines, top);
    }

    /// The end of the longest lane, past the gap after its last item.
    fn end(&self) -> i64 {
        let ends = self.ends.iter().copied().filter(|&end| end != NO_ROOM);
        ends.max().unwrap_or(0)
    }

    /// The automatic extent of the stacked items, which is negative when the last one's
    /// margins take more than the gap after it.
    fn content(&self, gap: LayoutUnit) -> LayoutUnit {
        match self.end() {
            0 => ZERO,
            end => unit(end - i64::from(gap.raw())),
        }
    }

    fn checkpoint(&self, item_idx: usize) -> Rc<LaneCheckpoint> {
        Rc::new(LaneCheckpoint {
            item_idx,
            cursor: self.cursor as u32,
            ends: self.ends.to_vec(),
            baselines: self.baselines,
        })
    }

    fn resume(checkpoint: &LaneCheckpoint) -> Self {
        let mut ends = SmallBuf::from_elem(0, checkpoint.ends.len());
        ends.copy_from_slice(&checkpoint.ends);
        Self {
            ends,
            cursor: checkpoint.cursor as usize,
            baselines: checkpoint.baselines,
        }
    }

    fn is_at(&self, checkpoint: &LaneCheckpoint) -> bool {
        checkpoint.cursor as usize == self.cursor
            && checkpoint.baselines == self.baselines
            && checkpoint.ends.as_slice() == &*self.ends
    }
}

/// Column lanes align by their highest first line and lowest last one, in any lane. An
/// item without a line adds none.
#[inline]
fn include_lines(own: &mut Baselines, lines: Baselines, top: i64) {
    let Some(first) = lines.first else {
        return;
    };
    let first = unit(top) + first;
    let last = lines.last.map_or(first, |line| unit(top) + line);
    own.first = Some(own.first.map_or(first, |line| line.min(first)));
    own.last = Some(own.last.map_or(last, |line| line.max(last)));
}

/// The geometry of an item at `stack_pos` in lanes with this start and size. Percentages
/// in the stacking axis resolve against the container (CSS Grid 3 §4.4).
#[inline]
fn lanes_item_geometry(
    (parent, parent_style): (&BoxGeometry, &BoxStyle),
    item: (&BoxStyle, bool),
    grid_axis: usize,
    (start, size): (i64, LayoutUnit),
    stack_pos: i64,
    calc: &CalcTable,
) -> Result<ItemGeometry, UnitDiagnostic> {
    let stack = 1 - grid_axis;
    let basis = parent.definite(stack);
    let mut areas = [(stack_pos, basis.unwrap_or(ZERO)); 2];
    areas[grid_axis] = (start, size);
    for (area, edge) in areas.iter_mut().zip(parent.start) {
        area.0 += i64::from(edge.raw());
    }
    let block = if stack == 1 { basis } else { Some(size) };
    let parent = (parent, parent_style);
    ItemGeometry::with_block_basis(parent, item, areas, stack == 1, block, calc)
}

/// Whether an item adds nothing to the overflow of column lanes this wide, wherever in
/// them its lane puts it.
#[inline]
fn stays_inside(
    size: LayoutSize,
    overflow: LayoutRect,
    offset: LayoutPoint,
    relative: LayoutPoint,
    margin: [Option<LayoutUnit>; 2],
    width: LayoutUnit,
) -> bool {
    relative == LayoutPoint::default()
        && margin.iter().flatten().all(|&m| m >= ZERO)
        && overflow.x >= ZERO
        && overflow.y >= ZERO
        && overflow.x + overflow.width <= size.width
        && overflow.y + overflow.height <= size.height
        && offset.x >= ZERO
        && offset.y >= ZERO
        && offset.x + size.width <= width
}

/// The state of a `GridFrame` whose container is grid lanes.
pub(crate) struct Lanes {
    pub grid_axis: usize,
    state: LaneState,
    gap: LayoutUnit,
    tolerance: i64,
    items: LaneItemList,
    checkpoints: Vec<Rc<LaneCheckpoint>>,
    contained: bool,
    /// Whether an item's alignment is neither `normal` nor `stretch`. Chromium ignores
    /// automatic margins in the stacking axis otherwise.
    aligned: bool,
    /// Whether an item's alignment or margins can move or stretch it past its place in the
    /// stack.
    movable: bool,
    /// The items to lay out again, larger.
    stretched: Option<Vec<usize>>,
    /// The first and last lines of the items where they end up.
    baselines: Baselines,
    /// The arena holds a record of this layout for the next to start from.
    pub recorded: bool,
}

impl Lanes {
    pub fn new(grid_axis: usize) -> Self {
        Self {
            grid_axis,
            state: LaneState::empty(0),
            gap: ZERO,
            tolerance: 0,
            items: LaneItemList::default(),
            checkpoints: Vec::new(),
            contained: true,
            aligned: false,
            movable: false,
            stretched: None,
            baselines: Baselines::default(),
            recorded: false,
        }
    }

    /// The first and last lines of column lanes. Row lanes align by their items' rows.
    pub fn baselines(&self) -> Option<Baselines> {
        (self.grid_axis == 0).then_some(self.baselines)
    }
}

impl GridFrame {
    /// The axis grid lanes stack in.
    #[inline]
    pub(crate) fn stack_axis(&self) -> Option<usize> {
        self.lanes.as_ref().map(|lanes| 1 - lanes.grid_axis)
    }

    /// Empties the lanes to stack the items. Row lanes without a width size their rows, stack
    /// the widths that the items have in them, and then size the rows again for the sum.
    pub(crate) fn start_stack(&mut self, ctx: &StepContext<'_>) -> Result<(), UnitDiagnostic> {
        let lanes = self.lanes.as_mut().unwrap();
        let (grid_axis, stack) = (lanes.grid_axis, 1 - lanes.grid_axis);
        let geometry = self.geometry.as_ref().unwrap();
        let style = ctx.tree.style(ctx.node);
        let basis = geometry.basis[stack];
        let mut sizing = AxisSizing::stack(basis, geometry.limits[stack], geometry.align[stack]);
        sizing.fit.ratio_minimum = geometry.ratio_minimum[stack];
        if stack == 1 {
            sizing.fit.intrinsic_bounds = intrinsic_row_bounds(style, &self.kind);
        }
        self.axes[stack] = Some(sizing);

        let text = ctx.tree.text_style(ctx.node);
        (lanes.gap, lanes.tolerance) = stacking(style, text, stack, basis, ctx.tree.calc_table())?;
        let placement = self.placement.as_ref().unwrap();
        let tracks = placement.first[grid_axis]..placement.end[grid_axis];
        lanes.state = LaneState::empty(tracks.clone().count());
        if let Some(coverage) = &placement.coverage[grid_axis] {
            let repeat = style.grid_container.auto_repeat[grid_axis].as_ref();
            let fit = self.repeats[grid_axis].fit_range(repeat);
            let mut covered = 0;
            for (index, end) in tracks.zip(lanes.state.ends.iter_mut()) {
                covered += coverage.get(&index).copied().unwrap_or_default();
                if covered == 0 && fit.as_ref().is_some_and(|fit| fit.contains(&index)) {
                    *end = NO_ROOM;
                }
            }
        }
        if stack == 1 {
            self.start_layout();
            Ok(())
        } else if basis.is_some() || self.axes[1].is_none() {
            self.start_axis(ctx, 1, None)
        } else {
            self.inline_cursor = 0;
            self.phase = Phase::Size(0);
            Ok(())
        }
    }

    /// The tracks that size with the item: its own, or all of them if the lanes choose.
    pub(crate) fn sizing_range(&self, item: Item, axis: usize) -> core::ops::Range<usize> {
        match &self.lanes {
            Some(lanes) if lanes.grid_axis == axis && item.floats(axis) => {
                0..self.axes[axis].as_ref().unwrap().tracks.len()
            }
            _ => self.range(item, axis),
        }
    }

    /// An item contributes to the tracks everywhere the lanes could put it (CSS Grid 3
    /// §3.4). Along the stacking axis it takes its place among the others' max-content
    /// sizes.
    pub(crate) fn contribute(
        &mut self,
        axis: usize,
        item: Item,
        span: core::ops::Range<usize>,
        contribution: Contribution,
    ) {
        let sizing = self.axes[axis].as_mut().unwrap();
        let Some(lanes) = &mut self.lanes else {
            sizing.contribution(span, contribution);
            return;
        };
        if lanes.grid_axis != axis {
            let first = self.placement.as_ref().unwrap().first[lanes.grid_axis];
            let lane = item.range(lanes.grid_axis, first);
            let explicit = (!item.floats(lanes.grid_axis)).then_some(lane.start);
            let at = lanes.state.pick(explicit, lane.len(), lanes.tolerance);
            let extent = i64::from(contribution.max_content.raw());
            lanes.state.place(&at, extent, lanes.gap);
        } else if item.floats(axis) {
            for start in 0..=sizing.tracks.len() - span.len() {
                let tracks = start..start + span.len();
                if !sizing.tracks[tracks.clone()].iter().any(|t| t.collapsed) {
                    sizing.contribution(tracks, contribution);
                }
            }
        } else {
            sizing.contribution(span, contribution);
        }
    }

    /// Fits the stacking axis to what the lanes hold.
    pub(crate) fn fit_stack(&mut self) {
        let lanes = self.lanes.as_ref().unwrap();
        let stack = 1 - lanes.grid_axis;
        // Alignment in a definite size reads the end past the gap even if that is zero.
        let content = match self.geometry.as_ref().unwrap().basis[stack] {
            Some(_) => unit(lanes.state.end() - i64::from(lanes.gap.raw())),
            None => lanes.state.content(lanes.gap),
        };
        let sizing = self.axes[stack].as_mut().unwrap();
        sizing.fit_stack(content);
    }

    /// Once the items are all in their lanes, fits the container to them and gives each the
    /// space before the next in its lanes to align in. Asks for the items that stretch in
    /// theirs, and returns `None` when none is left.
    pub(crate) fn align_stack(
        &mut self,
        ctx: &StepContext<'_>,
    ) -> Result<Option<FrameStep>, UnitDiagnostic> {
        if self.lanes.as_ref().unwrap().stretched.is_none() {
            self.fit_stack();
            self.space_items(ctx.tree);
        }
        let lanes = self.lanes.as_mut().unwrap();
        let stack = 1 - lanes.grid_axis;
        let Some(index) = lanes.stretched.as_mut().and_then(Vec::pop) else {
            return Ok(None);
        };
        let node = self.item(index).node;
        let geometry = &self.laid_out[index].geometry;
        let mut space = geometry.space;
        let margins = geometry.margin[stack].map(Option::unwrap_or_default);
        let size = geometry.size[stack] - margins[0] - margins[1];
        let own_axis = stack ^ usize::from(space.orthogonal_flow);
        // The other size stays as the tracks were sized for it, even if content at the new
        // size would take less.
        let measured = ctx.arena.with(self.laid_out[index].id, |f| {
            logical_size(space.writing, f.size)
        });
        for (axis, used) in [(own_axis, size), (1 - own_axis, measured[1 - own_axis])] {
            space.fixed[axis] = Some((used, Definite(true)));
            space.ignore_own_bounds[axis] = true;
        }
        self.pending = Some(Pending::Stretch(index));
        let kind = QuestionKind::Layout(space);
        Ok(Some(Self::child_question(ctx, node, kind)))
    }

    /// Extends the area of each item to the next in its lanes, or to the end of the
    /// container's own size or else of its content. A stretched item takes it whatever its
    /// maximum size, as in Chromium.
    fn space_items(&mut self, tree: &dyn LayoutTree) {
        let lanes = self.lanes.as_mut().unwrap();
        let mut stretched = Vec::new();
        if lanes.movable {
            let (axis, stack) = (lanes.grid_axis, 1 - lanes.grid_axis);
            let geometry = self.geometry.as_ref().unwrap();
            let placement = self.placement.as_ref().unwrap();
            let start = i64::from(geometry.start[stack].raw());
            let gap = i64::from(lanes.gap.raw());
            let own_end = geometry.basis[stack].map(|size| i64::from(size.raw()) + gap);
            let end = own_end.unwrap_or_else(|| lanes.state.end());
            let mut next = vec![start + end; lanes.state.ends.len()];
            for (index, laid_out) in self.laid_out.iter_mut().enumerate().rev() {
                let own = placement.items[index].range(axis, placement.first[axis]);
                let geometry = &mut laid_out.geometry;
                let (at, size) = (geometry.origin[stack], geometry.size[stack]);
                let end = next[own.clone()].iter().copied().min().unwrap_or(at);
                let free = end - at - (i64::from(size.raw()) + gap).max(0);
                let style = tree.style(placement.items[index].node);
                let own_axis = stack ^ usize::from(geometry.space.orthogonal_flow);
                let stretches = geometry.align[stack] == AlignSelf::Stretch;
                let grows = style.size[own_axis] == LengthValue::Auto;
                if free > 0 && lanes.aligned && (grows || !stretches) {
                    geometry.size[stack] = unit(i64::from(size.raw()) + free);
                    if stretches {
                        stretched.push(index);
                    }
                }
                next[own].fill(at);
            }
        }
        lanes.stretched = Some(stretched);
    }

    /// Moves the next item to the lanes that take it.
    pub(crate) fn choose_lanes(&mut self, index: usize) -> LanePlace {
        let lanes = self.lanes.as_ref().unwrap();
        let axis = lanes.grid_axis;
        let placement = self.placement.as_mut().unwrap();
        let first = placement.first[axis];
        let item = &mut placement.items[index];
        let own = item.range(axis, first);
        let explicit = (!item.floats(axis)).then_some(own.start);
        let at = lanes.state.pick(explicit, own.len(), lanes.tolerance);
        item.place(axis, at.lane, first);
        at
    }

    /// The geometry of the next item in its lanes.
    pub(crate) fn lanes_geometry(
        &mut self,
        ctx: &StepContext<'_>,
        index: usize,
    ) -> Result<ItemGeometry, UnitDiagnostic> {
        let lanes = self.lanes.as_mut().unwrap();
        let axis = lanes.grid_axis;
        if index.is_multiple_of(LANE_CHECKPOINT_STRIDE) {
            lanes.checkpoints.push(lanes.state.checkpoint(index));
        }
        let at = self.choose_lanes(index);
        let node = self.item(index).node;
        let sizing = self.axes[axis].as_ref().unwrap();
        lanes_item_geometry(
            (self.geometry.as_ref().unwrap(), ctx.tree.style(ctx.node)),
            (ctx.tree.style(node), ctx.tree.has_measured_leaf(node)),
            axis,
            sizing.area(at.lane..at.lane + at.span),
            at.stack_pos,
            ctx.tree.calc_table(),
        )
    }

    /// Fills the item's lanes up to its end, and makes its margin box its area in the
    /// stacking axis.
    pub(crate) fn stack_item(
        &mut self,
        ctx: &StepContext<'_>,
        index: usize,
        geometry: &mut ItemGeometry,
        id: FragmentId,
    ) {
        let item = self.item(index);
        let lanes = self.lanes.as_mut().unwrap();
        let (axis, stack) = (lanes.grid_axis, 1 - lanes.grid_axis);
        let parent = self.geometry.as_ref().unwrap();
        let (size, lines, proof) = ctx.arena.with(id, |f| (f.size, f.baselines, f.proof));
        let [before, after] = geometry.margin[stack].map(Option::unwrap_or_default);
        let outer = i64::from(before.raw())
            + i64::from(logical_size(parent.writing, size)[stack].raw())
            + i64::from(after.raw());
        let own = item.range(axis, self.placement.as_ref().unwrap().first[axis]);
        let at = LanePlace {
            lane: own.start,
            span: own.len(),
            explicit: !item.floats(axis),
            stack_pos: geometry.origin[stack] - i64::from(parent.start[stack].raw()),
        };
        lanes.state.place(&at, outer, lanes.gap);
        lanes.items.push(at.record(outer));
        geometry.size[stack] = unit(outer);
        let style = ctx.tree.style(item.node);
        let align = item_alignment(ctx.tree.style(ctx.node), style, stack).0;
        geometry.align[stack] = match align {
            AlignSelf::End | AlignSelf::FlexEnd | AlignSelf::Center | AlignSelf::Stretch => align,
            _ => AlignSelf::Start,
        };
        lanes.aligned |= align != AlignSelf::Normal;
        lanes.movable |=
            geometry.align[stack] != AlignSelf::Start || geometry.margin[stack].contains(&None);
        if axis == 0 {
            self.measured_block &= proof != HeightProof::Unproved;
            if style.writing.mode == parent.writing.mode {
                let top = geometry.origin[1] + i64::from(before.raw());
                lanes.state.include_lines(lines, top);
            }
        }
    }

    pub(crate) fn note_placed(
        &mut self,
        index: usize,
        size: LayoutSize,
        overflow: LayoutRect,
        offset: LayoutPoint,
        relative: LayoutPoint,
    ) {
        let width = self.logical_size()[0];
        let lanes = self.lanes.as_mut().unwrap();
        let margin = self.laid_out[index].geometry.margin[1];
        lanes.contained &= stays_inside(size, overflow, offset, relative, margin, width);
    }

    /// Counts the lines of an item where the lanes placed it, before it aligns in the space
    /// it has there.
    pub(crate) fn note_lines(&mut self, ctx: &StepContext<'_>, index: usize, lines: Baselines) {
        let mode = ctx.tree.style(self.item(index).node).writing.mode;
        if mode == self.geometry.as_ref().unwrap().writing.mode {
            let geometry = &self.laid_out[index].geometry;
            let before = i64::from(geometry.margin[1][0].unwrap_or_default().raw());
            let start = self.axes[1].as_ref().unwrap().tracks[0].start;
            let top = geometry.origin[1] + start + before;
            include_lines(&mut self.lanes.as_mut().unwrap().baselines, lines, top);
        }
    }

    /// Keeps what an edit needs to start from this layout (LLP 1186).
    pub(crate) fn record_lanes(&mut self, ctx: &StepContext<'_>, fragment: FragmentId) {
        let placement = self.placement.as_ref().unwrap();
        let geometry = self.geometry.as_ref().unwrap();
        let columns = self.axes[0].as_ref().unwrap();
        let style = ctx.tree.style(ctx.node);
        let lanes = self.lanes.as_mut().unwrap();
        if ctx.provisional.is_some()
            || lanes.grid_axis != 0
            || lanes.movable
            || columns.tracks.len() > incremental::MAX_FAST_LANES
            || columns.tracks.iter().any(|track| track.collapsed)
            || geometry.writing != Writing::default()
            || geometry.basis[0].is_none()
            || style.is_scroll_container()
            || style.aspect_ratio.is_some()
            // A record numbers its items as the container's children.
            || !placement.out_of_flow.is_empty()
            || !ctx.arena.with(fragment, |f| f.out_of_flow.is_empty())
            || placement.items.len() != ctx.tree.node_info(ctx.node).children.len()
            || placement.reordered
        {
            return;
        }
        let record = LanesRecord {
            fragment,
            space: ctx.key.unwrap_or_default().0,
            shape: lanes_shape(
                geometry,
                style,
                0,
                [columns.gap(), lanes.gap],
                lanes.tolerance,
            ),
            tracks: track_areas(&columns.tracks).collect(),
            checkpoints: core::mem::take(&mut lanes.checkpoints),
            overflow_contained: lanes.contained && geometry.block_holds_content(),
            tail: lanes.state.checkpoint(placement.items.len()),
            items: core::mem::take(&mut lanes.items),
        };
        ctx.arena.set_lanes_record(ctx.node, Some(Rc::new(record)));
        lanes.recorded = true;
    }
}
