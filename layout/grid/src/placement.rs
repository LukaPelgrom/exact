#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;
use alloc::collections::BTreeMap;

const CELLS_PER_CHARGE: usize = 64;
pub const MAX_GRID_TRACKS: usize = 4096;

pub(crate) fn track_limit_for(max: usize) -> LayoutRefusal {
    LayoutRefusal::GridTrackLimit { maximum: max }
}

pub(crate) fn track_limit() -> LayoutRefusal {
    track_limit_for(MAX_GRID_TRACKS)
}

fn extent_after(
    first: i64,
    end: i64,
    start: i64,
    span: i64,
    max: usize,
) -> Result<i64, LayoutRefusal> {
    let err = || track_limit_for(max);
    let end = start.checked_add(span).ok_or_else(err)?.max(end);
    let size = end.checked_sub(first.min(start)).ok_or_else(err)?;
    if size > max as i64 {
        return Err(err());
    }
    Ok(end)
}

fn line_index(line: i32, explicit: i64) -> i64 {
    let line = i64::from(line);
    if line < 0 {
        explicit + 1 + line
    } else {
        line - 1
    }
}

/// Map local lines to a parent span (CSS Grid 2 §9). Return the lines
/// and extra margins in parent order. Supply the subgrid gap minus the
/// parent gap. Refuse clamped spans and inexact half gutters.
pub fn project_subgrid_axis(
    parent: [i64; 2],
    [start, end]: [i64; 2],
    reversed: bool,
    edges: [LayoutUnit; 2],
    gap_difference: LayoutUnit,
) -> Option<([i64; 2], [LayoutUnit; 2])> {
    let [first, last] = parent;
    if start < 0 || end <= start || end > last.checked_sub(first)? {
        return None;
    }
    let lines = if reversed {
        [last - end, last - start]
    } else {
        [first + start, first + end]
    };
    let mut margins = edges;
    for i in 0..2 {
        if lines[i] != parent[i] {
            if gap_difference.raw() % 2 != 0 {
                return None;
            }
            margins[i] = LayoutUnit::from_raw(gap_difference.raw() / 2);
        }
    }
    Some((lines, margins))
}

pub(crate) fn placement([start, end]: [GridLine; 2], explicit: i64) -> (Option<i64>, i64) {
    use GridLine::*;
    let line = |line| line_index(line, explicit);
    let span = |span: u32| i64::from(span.max(1));
    match (start, end) {
        (Line(a), Line(b)) => {
            let [a, b] = [line(a), line(b)];
            (Some(a.min(b)), (a - b).abs().max(1))
        }
        (Line(a), Span(n)) => (Some(line(a)), span(n)),
        (Span(n), Line(b)) => (Some(line(b) - span(n)), span(n)),
        (Line(a), Auto) => (Some(line(a)), 1),
        (Auto, Line(b)) => (Some(line(b) - 1), 1),
        (Span(n), _) | (_, Span(n)) => (None, span(n)),
        (Auto, Auto) => (None, 1),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Item {
    pub node: NodeKey,
    definite: [Option<i64>; 2],
    start: [i64; 2],
    span: [i64; 2],
}

impl Item {
    pub fn range(self, axis: usize, first: i64) -> core::ops::Range<usize> {
        let start = (self.start[axis] - first) as usize;
        start..start + self.span[axis] as usize
    }

    /// Whether grid lanes choose the item's tracks as they stack it.
    pub fn floats(self, axis: usize) -> bool {
        self.definite[axis].is_none()
    }

    /// Puts an item grid lanes have placed at `start`.
    pub fn place(&mut self, axis: usize, start: usize, first: i64) {
        self.start[axis] = first + start as i64;
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    start: [i64; 2],
    cell: [i64; 2],
}

impl Candidate {
    fn new(start: [i64; 2]) -> Self {
        Self { start, cell: start }
    }

    fn advance(&mut self, span: [i64; 2]) -> bool {
        self.cell[0] += 1;
        if self.cell[0] == self.start[0] + span[0] {
            self.cell[0] = self.start[0];
            self.cell[1] += 1;
        }
        self.cell[1] == self.start[1] + span[1]
    }
}

enum Phase {
    Gather(usize),
    Sort,
    Start,
    Probe(Candidate),
    Mark(Candidate),
    Placed,
    LockRows(i64),
    ClearOccupancy,
    Done,
}

#[derive(Default)]
struct Occupancy {
    origin: [i64; 2],
    /// Bitset for columns `0..64` relative to `origin[0]`, indexed by `row - origin[1]`.
    narrow: tracks::SmallBuf<u64, 8>,
    /// Overflow for columns `>= 64` relative to `origin[0]`.
    wide: BTreeMap<[usize; 2], u64>,
}

impl Occupancy {
    #[inline]
    fn is_set(&self, [column, row]: [i64; 2]) -> bool {
        let c = (column - self.origin[0]) as usize;
        let r = (row - self.origin[1]) as usize;
        if c < 64 {
            self.narrow
                .get(r)
                .is_some_and(|&bits| bits & (1u64 << c) != 0)
        } else {
            self.wide
                .get(&[r, c >> 6])
                .is_some_and(|&bits| bits & (1u64 << (c & 63)) != 0)
        }
    }

    #[inline]
    fn set(&mut self, [column, row]: [i64; 2]) {
        let c = (column - self.origin[0]) as usize;
        let r = (row - self.origin[1]) as usize;
        if c < 64 {
            while self.narrow.len() <= r {
                self.narrow.push(0);
            }
            self.narrow[r] |= 1u64 << c;
        } else {
            *self.wide.entry([r, c >> 6]).or_default() |= 1u64 << (c & 63);
        }
    }

    fn clear_step(&mut self) -> bool {
        self.narrow.clear();
        self.wide.pop_first().is_none()
    }
}

// A late change of group must not copy earlier indices in one placement step.
// Keep each group's first contiguous run as a range into the ordered items.
#[derive(Default)]
struct PlacementGroup {
    first: core::ops::Range<usize>,
    rest: Vec<usize>,
}

impl PlacementGroup {
    fn push(&mut self, index: usize) {
        if self.first.is_empty() {
            self.first = index..index + 1;
        } else if index == self.first.end {
            self.first.end += 1;
        } else {
            self.rest.push(index);
        }
    }

    fn get(&self, at: usize) -> Option<usize> {
        if at < self.first.len() {
            Some(self.first.start + at)
        } else {
            self.rest.get(at - self.first.len()).copied()
        }
    }
}

/// CSS Grid placement before track sizing. Keep the tree unchanged until the last step.
pub struct GridPlacement {
    pub(crate) items: Vec<Item>,
    pub(crate) has_table_cells: bool,
    table: bool,
    /// Whether a child is a cell or another part of a table, as in every table of a document.
    pub(crate) has_table_parts: bool,
    pub(crate) measure_intrinsic_rows: bool,
    pub(crate) intrinsic_grid_mode: Option<WritingMode>,
    pub(crate) out_of_flow: Vec<NodeKey>,
    explicit: [i64; 2],
    /// The last line an item reaches in each axis.
    last: [Option<i64>; 2],
    max_tracks: usize,
    pub(crate) first: [i64; 2],
    pub(crate) end: [i64; 2],
    pub(crate) coverage: [Option<BTreeMap<i64, i64>>; 2],
    children: BoxChildren,
    phase: Phase,
    ordered: BTreeMap<(i32, usize), Item>,
    order_zero: Vec<Item>,
    order_zero_cursor: usize,
    queue: [PlacementGroup; 3],
    group: usize,
    index: usize,
    occupied: Occupancy,
    locked_cursor: BTreeMap<i64, i64>,
    dense_cursor: BTreeMap<(Option<i64>, [i64; 2]), [i64; 2]>,
    max_auto_span: i64,
    minor: usize,
    dense: bool,
    cursor: [i64; 2],
    lanes: bool,
    /// Whether an item's `order` can move it from its place among the children.
    pub(crate) reordered: bool,
}

fn retire_map<K: 'static, V: 'static>(arena: &FragmentArena, map: &mut BTreeMap<K, V>) {
    if !map.is_empty() {
        arena.retire_values(core::mem::take(map));
    }
}

impl GridPlacement {
    pub(crate) fn retire(&mut self, arena: &FragmentArena) {
        retire_map(arena, &mut self.ordered);
        self.occupied.narrow.clear();
        retire_map(arena, &mut self.occupied.wide);
        retire_map(arena, &mut self.locked_cursor);
        retire_map(arena, &mut self.dense_cursor);
        for mut coverage in self.coverage.iter_mut().filter_map(Option::take) {
            retire_map(arena, &mut coverage);
        }
    }

    /// Supply the explicit column and row counts after resolving repeats or inherited tracks.
    pub fn new(
        tree: &dyn LayoutTree,
        grid: NodeKey,
        explicit: [usize; 2],
        children_of: fn(NodeKey) -> BoxChildren,
    ) -> Result<Self, LayoutRefusal> {
        let style = tree.style(grid);
        let container = &style.grid_container;
        let max_tracks = container
            .track_limit
            .map_or(MAX_GRID_TRACKS, |n| n as usize);
        if explicit.into_iter().any(|count| count > max_tracks) {
            return Err(track_limit_for(max_tracks));
        }
        Ok(Self {
            items: Vec::with_capacity(tree.children(grid).len()),
            has_table_cells: false,
            table: style.display == Display::Table,
            has_table_parts: false,
            measure_intrinsic_rows: false,
            intrinsic_grid_mode: None,
            out_of_flow: Vec::new(),
            explicit: explicit.map(|n| n as i64),
            last: [None; 2],
            max_tracks,
            first: [0; 2],
            end: explicit.map(|n| n as i64),
            coverage: Default::default(),
            children: children_of(grid),
            phase: Phase::Gather(0),
            ordered: BTreeMap::new(),
            order_zero: Vec::new(),
            order_zero_cursor: 0,
            queue: Default::default(),
            group: 0,
            index: 0,
            occupied: Occupancy::default(),
            locked_cursor: BTreeMap::new(),
            dense_cursor: BTreeMap::new(),
            max_auto_span: 0,
            minor: usize::from(container.auto_flow.axis == GridFlowAxis::Column),
            dense: container.auto_flow.packing == GridPacking::Dense,
            cursor: [0; 2],
            lanes: false,
            reordered: false,
        })
    }

    /// Places items in the tracks of one axis only, for grid lanes.
    pub(crate) fn for_lanes(mut self, grid_axis: usize) -> Self {
        let stack = 1 - grid_axis;
        self.lanes = true;
        self.minor = grid_axis;
        self.explicit[stack] = 0;
        self.end[stack] = 1;
        self
    }

    /// The tracks reach every line an item names and fit the widest item, as in a grid.
    /// Layout gives the other items their tracks (CSS Grid 3 §4).
    fn finish_lanes(&mut self) -> Result<(), LayoutRefusal> {
        let axis = self.minor;
        let first = self.first[axis];
        self.end[axis] = extent_after(
            first,
            self.end[axis],
            first,
            self.max_auto_span,
            self.max_tracks,
        )?;
        let mut floating = 0;
        for item in &mut self.items {
            let start = item.definite[axis];
            item.start[axis] = start.unwrap_or(first);
            let Some(start) = start else {
                floating += item.span[axis];
                continue;
            };
            let end = start + item.span[axis];
            self.last[axis] = self.last[axis].max(Some(end));
            if let Some(coverage) = &mut self.coverage[axis] {
                *coverage.entry(start).or_default() += 1;
                *coverage.entry(end).or_default() -= 1;
            }
        }
        if floating == 0 {
            self.end_at_last_item();
        }
        // An empty track collapses only past the ones the other items could fill.
        if let Some(coverage) = &mut self.coverage[axis] {
            *coverage.entry(first).or_default() += 1;
            *coverage.entry(first + floating).or_default() -= 1;
        }
        self.phase = Phase::Done;
        Ok(())
    }

    /// An axis without explicit tracks ends at its last item, even before the first
    /// explicit line.
    fn end_at_last_item(&mut self) {
        for axis in 0..2 {
            if let (0, Some(last)) = (self.explicit[axis], self.last[axis]) {
                self.end[axis] = last;
            }
        }
    }

    #[inline]
    fn enqueue_item(&mut self, item: Item, major: usize, minor: usize) {
        let definite = item.definite.map(|p| p.is_some());
        let group = match (definite[major], definite[minor]) {
            (true, true) => 0,
            (true, false) => 1,
            (false, _) => 2,
        };
        self.queue[group].push(self.items.len());
        self.items.push(item);
    }

    /// Absolute placement uses existing grid lines and the padding edges.
    pub(crate) fn positioned_lines(
        &self,
        axis: usize,
        [start, end]: [GridLine; 2],
    ) -> [Option<i64>; 2] {
        use GridLine::*;
        let explicit = self.explicit[axis];
        let lines = match (start, end) {
            (Line(a), Auto) => [Some(line_index(a, explicit)), None],
            (Auto, Line(b)) => [None, Some(line_index(b, explicit))],
            _ => {
                // Coincident lines span one track. Only an edge outside
                // the finished grid falls back to its padding edge.
                let (start, span) = placement([start, end], explicit);
                [start, start.map(|n| n + span)]
            }
        };
        lines.map(|line| line.filter(|v| (self.first[axis]..=self.end[axis]).contains(v)))
    }

    /// Column and row line pairs for in-flow items in order-modified document order.
    /// The first explicit line is zero. Earlier implicit lines have negative indices.
    pub fn areas(&self) -> Option<impl Iterator<Item = (NodeKey, [[i64; 2]; 2])> + '_> {
        matches!(self.phase, Phase::Done).then(|| {
            self.items
                .iter()
                .map(|i| (i.node, [0, 1].map(|a| [i.start[a], i.start[a] + i.span[a]])))
        })
    }

    /// Advance one bounded step. Areas are available once this returns true.
    pub fn step(&mut self, tree: &dyn LayoutTree) -> Result<bool, LayoutRefusal> {
        let minor = self.minor;
        let major = 1 - minor;
        match self.phase {
            Phase::Gather(i) => {
                let node = match self.children.step(tree) {
                    Some(Some(node)) => node,
                    Some(None) => return Ok(false),
                    None => {
                        if self.ordered.is_empty() {
                            self.occupied.origin = self.first;
                            self.phase = Phase::Start;
                        } else {
                            self.order_zero = core::mem::take(&mut self.items);
                            self.order_zero_cursor = 0;
                            for q in &mut self.queue {
                                q.first = 0..0;
                                q.rest.clear();
                            }
                            self.items
                                .reserve(self.order_zero.len() + self.ordered.len());
                            self.phase = Phase::Sort;
                        }
                        return Ok(false);
                    }
                };
                self.phase = Phase::Gather(i + 1);
                let style = tree.style(node);
                if matches!(style.position, Position::Absolute | Position::Fixed) {
                    self.out_of_flow.push(node);
                    return Ok(false);
                }
                let cell = style.display == Display::TableCell;
                self.has_table_cells |= self.table && cell;
                self.has_table_parts |= self.table && (cell || style.part.is_some());
                if self
                    .intrinsic_grid_mode
                    .is_some_and(|mode| mode.is_vertical() != style.writing.mode.is_vertical())
                    && orthogonal_fit_reads_edges(style, tree.calc_table())
                {
                    self.measure_intrinsic_rows = true;
                    self.intrinsic_grid_mode = None;
                }
                let axes: [_; 2] = core::array::from_fn(|axis| {
                    if self.lanes && axis == major {
                        return (None, 1);
                    }
                    placement(style.grid_item.placement[axis], self.explicit[axis])
                });
                let definite = axes.map(|(start, _)| start);
                let span = axes.map(|(_, span)| span);
                for axis in 0..2 {
                    if span[axis] > self.max_tracks as i64 {
                        return Err(track_limit_for(self.max_tracks));
                    }
                    if let Some(start) = definite[axis] {
                        self.end[axis] = extent_after(
                            self.first[axis],
                            self.end[axis],
                            start,
                            span[axis],
                            self.max_tracks,
                        )?;
                        self.first[axis] = self.first[axis].min(start);
                    } else if axis == minor {
                        self.max_auto_span = self.max_auto_span.max(span[axis]);
                    }
                }
                let item = Item {
                    node,
                    definite,
                    start: [0; 2],
                    span,
                };
                self.reordered |= style.order != 0;
                if style.order == 0 {
                    self.enqueue_item(item, major, minor);
                } else {
                    self.ordered.insert((style.order, i), item);
                }
            }
            Phase::Sort => {
                let negative = self
                    .ordered
                    .first_key_value()
                    .is_some_and(|(&(ord, _), _)| ord < 0);
                let next = if negative {
                    self.ordered.pop_first().map(|(_, item)| item)
                } else if self.order_zero_cursor < self.order_zero.len() {
                    let item = self.order_zero[self.order_zero_cursor];
                    self.order_zero_cursor += 1;
                    Some(item)
                } else {
                    self.ordered.pop_first().map(|(_, item)| item)
                };
                if let Some(item) = next {
                    self.enqueue_item(item, major, minor);
                } else {
                    self.order_zero = Vec::new();
                    self.occupied.origin = self.first;
                    self.phase = Phase::Start;
                }
            }
            Phase::Start if self.lanes => {
                self.finish_lanes()?;
                return Ok(true);
            }
            Phase::Start => {
                let Some(index) = self.queue[self.group].get(self.index) else {
                    if self.group == 2 {
                        self.end_at_last_item();
                        self.phase = Phase::ClearOccupancy;
                        return Ok(false);
                    }
                    self.group += 1;
                    self.index = 0;
                    if self.group == 2 {
                        self.end[minor] = extent_after(
                            self.first[minor],
                            self.end[minor],
                            self.first[minor],
                            self.max_auto_span,
                            self.max_tracks,
                        )?;
                        self.cursor = self.first;
                    }
                    return Ok(false);
                };
                let item = self.items[index];
                let mut start = self.first;
                let axes = item.definite;
                match self.group {
                    0 => {
                        let placed = axes.map(Option::unwrap);
                        if self.queue[1].first.is_empty() && self.queue[2].first.is_empty() {
                            // No auto-placed items will ever probe occupancy, so skip
                            // cell-by-cell occupancy bitset marking for O(1) definite placement.
                            self.items[index].start = placed;
                            self.phase = Phase::Placed;
                        } else {
                            self.phase = Phase::Mark(Candidate::new(placed));
                        }
                        return Ok(false);
                    }
                    1 => {
                        start[major] = axes[major].unwrap();
                        if !self.dense {
                            start[minor] = self
                                .locked_cursor
                                .get(&start[major])
                                .copied()
                                .unwrap_or(start[minor]);
                        }
                    }
                    _ => {
                        if self.dense {
                            if let Some(&saved) = self.dense_cursor.get(&(axes[minor], item.span)) {
                                start = saved;
                            } else if let Some(locked) = axes[minor] {
                                if locked < start[minor] {
                                    start[major] += 1;
                                }
                                start[minor] = locked;
                            }
                        } else {
                            start = self.cursor;
                            if let Some(locked) = axes[minor] {
                                if locked < start[minor] {
                                    start[major] += 1;
                                }
                                start[minor] = locked;
                            }
                        }
                    }
                }
                self.phase = Phase::Probe(Candidate::new(start));
            }
            Phase::Probe(candidate) => {
                let item = self.items[self.queue[self.group].get(self.index).unwrap()];
                self.phase = self.probe(candidate, item)?;
            }
            Phase::Mark(mut candidate) => {
                let idx = self.queue[self.group].get(self.index).unwrap();
                let item = &mut self.items[idx];
                for _ in 0..CELLS_PER_CHARGE {
                    self.occupied.set(candidate.cell);
                    if candidate.advance(item.span) {
                        item.start = candidate.start;
                        self.phase = Phase::Placed;
                        return Ok(false);
                    }
                }
                self.phase = Phase::Mark(candidate);
            }
            Phase::Placed => {
                let item = self.items[self.queue[self.group].get(self.index).unwrap()];
                for axis in 0..2 {
                    self.end[axis] = extent_after(
                        self.first[axis],
                        self.end[axis],
                        item.start[axis],
                        item.span[axis],
                        self.max_tracks,
                    )?;
                    self.last[axis] = self.last[axis].max(Some(item.start[axis] + item.span[axis]));
                    if let Some(coverage) = &mut self.coverage[axis] {
                        let start = item.start[axis];
                        *coverage.entry(start).or_default() += 1;
                        *coverage.entry(start + item.span[axis]).or_default() -= 1;
                    }
                }
                if self.group == 1 && !self.dense {
                    self.phase = Phase::LockRows(item.start[major]);
                    return Ok(false);
                }
                if self.group == 2 {
                    if self.dense {
                        let mut next = item.start;
                        if item.definite[minor].is_some() {
                            next[major] += item.span[major];
                        } else {
                            next[minor] += item.span[minor];
                        }
                        self.dense_cursor
                            .insert((item.definite[minor], item.span), next);
                    } else {
                        self.cursor = item.start;
                    }
                }
                self.index += 1;
                self.phase = Phase::Start;
            }
            Phase::LockRows(row) => {
                let item = self.items[self.queue[self.group].get(self.index).unwrap()];
                let end = item.start[minor] + item.span[minor];
                self.locked_cursor
                    .entry(row)
                    .and_modify(|locked| *locked = (*locked).max(end))
                    .or_insert(end);
                if row + 1 == item.start[major] + item.span[major] {
                    self.index += 1;
                    self.phase = Phase::Start;
                } else {
                    self.phase = Phase::LockRows(row + 1);
                }
            }
            Phase::ClearOccupancy => {
                for _ in 0..CELLS_PER_CHARGE {
                    if self.occupied.clear_step()
                        && self.locked_cursor.pop_first().is_none()
                        && self.dense_cursor.pop_first().is_none()
                    {
                        self.phase = Phase::Done;
                        return Ok(true);
                    }
                }
            }
            Phase::Done => return Ok(true),
        }
        Ok(false)
    }

    fn probe(&self, mut candidate: Candidate, item: Item) -> Result<Phase, LayoutRefusal> {
        let minor = self.minor;
        let major = 1 - minor;
        for _ in 0..CELLS_PER_CHARGE {
            if self.group == 2 && candidate.start[minor] + item.span[minor] > self.end[minor] {
                candidate.start[major] += 1;
                candidate.start[minor] = self.first[minor];
                candidate = Candidate::new(candidate.start);
            }
            if candidate.cell == candidate.start {
                for axis in 0..2 {
                    if candidate.start[axis] < self.first[axis]
                        || candidate.start[axis].saturating_add(item.span[axis]) > self.end[axis]
                    {
                        extent_after(
                            self.first[axis],
                            self.end[axis],
                            candidate.start[axis],
                            item.span[axis],
                            self.max_tracks,
                        )?;
                    }
                }
            }
            if self.occupied.is_set(candidate.cell) {
                if self.group == 2 && item.definite[minor].is_some() {
                    candidate.start[major] += 1;
                } else {
                    candidate.start[minor] += 1;
                }
                candidate = Candidate::new(candidate.start);
            } else if candidate.advance(item.span) {
                return Ok(Phase::Mark(Candidate::new(candidate.start)));
            }
        }
        Ok(Phase::Probe(candidate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_occupied_probe_batch_stops_after_64_cells() {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, BoxStyle::default());
        let mut grid = GridPlacement::new(&tree, root, [2_000, 1], BoxChildren::new).unwrap();
        for column in 0..2_000 {
            grid.occupied.set([column, 0]);
        }
        grid.group = 2;
        let item = Item {
            node: NodeKey::default(),
            definite: [None; 2],
            start: [0, 0],
            span: [1, 1],
        };
        let mut candidate = Candidate::new([0, 0]);
        for batch in 1..=16 {
            let Phase::Probe(next) = grid.probe(candidate, item).unwrap() else {
                panic!("the probe ran past the occupied tracks");
            };
            assert_eq!(next.start, [batch * 64, 0]);
            candidate = next;
        }
    }
}
