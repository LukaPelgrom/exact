//! Two-axis virtualized window (`LLP 1172.002` E1/E3/E6, `LLP 1209.010` D2).
//!
//! Realizes strictly `O(viewport)` cells over `(sticky_rows ∪ visible_rows) ×
//! (sticky_cols ∪ visible_cols)` with zero engine wake on quiet scroll frames
//! (E1) and proportional-to-change arrival/departure deltas (E3).

use crate::CoreFault;
use alloc::vec::Vec;
use core::ops::Range;

/// Logical `(row, col)` cell coordinate in a 2D virtualized grid or table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellCoord {
    pub row: u32,
    pub col: u32,
}

/// Stable realization identity assigned to a mounted 2D viewport cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellId(pub u64);

/// Delta produced by one 2D viewport step (`LLP 1172.002` E1, E3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window2DDelta {
    /// False on a quiet scroll frame: no engine wake and no batch sent (E1).
    pub woke_engine: bool,
    /// Newly realized cells strictly proportional to entered perimeter (E3).
    pub entered: Vec<(CellCoord, CellId)>,
    /// Unmounted cells strictly proportional to exited perimeter (E3).
    pub left: Vec<(CellCoord, CellId)>,
}

impl Window2DDelta {
    fn quiet() -> Self {
        Self {
            woke_engine: false,
            entered: Vec::new(),
            left: Vec::new(),
        }
    }
}

/// Two-axis viewport window supporting sticky header rows and sticky leading
/// columns with `O(viewport)` realization (`LLP 1172.002` E6).
#[derive(Clone, Debug)]
pub struct Window2D {
    total_rows: u32,
    total_cols: u32,
    sticky_rows: u32,
    sticky_cols: u32,
    visible_rows: Range<u32>,
    visible_cols: Range<u32>,
    version: u64,
    next_id: u64,
    realized_count: usize,
    dyn_row_cap: usize,
    dyn_col_cap: usize,
    cells: Vec<CellId>,
}

#[derive(Default)]
struct Axis {
    sticky: u32,
    moving: Range<u32>,
}

impl Axis {
    fn new(sticky: u32, visible: &Range<u32>) -> Self {
        Self {
            sticky,
            moving: visible.start.max(sticky)..visible.end,
        }
    }

    fn len(&self) -> usize {
        self.sticky as usize + self.moving.len()
    }

    fn capacity(&self) -> Result<usize, CoreFault> {
        match self.moving.len() {
            0 => Ok(0),
            n => n
                .checked_next_power_of_two()
                .ok_or(CoreFault::ResourceExhausted),
        }
    }

    fn intersection(&self, other: &Self) -> Self {
        Self {
            sticky: self.sticky.min(other.sticky),
            moving: self.moving.start.max(other.moving.start)
                ..self.moving.end.min(other.moving.end),
        }
    }

    fn all(&self) -> [Range<u32>; 2] {
        [0..self.sticky, self.moving.clone()]
    }

    fn outside(&self, kept: &Self) -> [Range<u32>; 3] {
        let sticky = kept.sticky..self.sticky;
        if kept.moving.is_empty() {
            [sticky, self.moving.clone(), 0..0]
        } else {
            [
                sticky,
                self.moving.start..kept.moving.start,
                kept.moving.end..self.moving.end,
            ]
        }
    }
}

#[derive(Default)]
struct Area {
    rows: Axis,
    cols: Axis,
}

impl Area {
    fn count(&self) -> Result<usize, CoreFault> {
        self.rows
            .len()
            .checked_mul(self.cols.len())
            .ok_or(CoreFault::AllocationRefused)
    }

    // Walk either perimeter in row order. When only rows changed, skip
    // retained rows entirely. Otherwise each row has a changed column.
    fn outside(&self, kept: &Self, mut visit: impl FnMut(CellCoord)) {
        let all_cols = self.cols.all();
        let changed_cols = self.cols.outside(&kept.cols);
        let mut visit_row = |row, cols: &[Range<u32>]| {
            for range in cols {
                for col in range.clone() {
                    visit(CellCoord { row, col });
                }
            }
        };
        if self.cols.len() == kept.cols.len() {
            for row in self.rows.outside(&kept.rows).into_iter().flatten() {
                visit_row(row, &all_cols);
            }
        } else {
            for row in self.rows.all().into_iter().flatten() {
                if row < kept.rows.sticky || kept.rows.moving.contains(&row) {
                    visit_row(row, &changed_cols);
                } else {
                    visit_row(row, &all_cols);
                }
            }
        }
    }
}

impl Window2D {
    /// Create a 2D virtualized window over `total_rows × total_cols` with
    /// pinned `sticky_rows` and `sticky_cols`.
    pub fn new(
        total_rows: u32,
        total_cols: u32,
        sticky_rows: u32,
        sticky_cols: u32,
    ) -> Result<Self, CoreFault> {
        if sticky_rows > total_rows || sticky_cols > total_cols {
            return Err(CoreFault::OutOfBounds);
        }
        Ok(Self {
            total_rows,
            total_cols,
            sticky_rows,
            sticky_cols,
            visible_rows: 0..0,
            visible_cols: 0..0,
            version: 0,
            next_id: 1,
            realized_count: 0,
            dyn_row_cap: 0,
            dyn_col_cap: 0,
            cells: Vec::new(),
        })
    }

    pub fn visible_rows(&self) -> Range<u32> {
        self.visible_rows.clone()
    }

    pub fn visible_cols(&self) -> Range<u32> {
        self.visible_cols.clone()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn realized_count(&self) -> usize {
        self.realized_count
    }

    #[inline]
    fn stride(&self) -> usize {
        self.sticky_cols as usize + self.dyn_col_cap
    }

    // Sticky slots stay fixed. A moving range fits in one turn of its
    // power-of-two ring, so overlapping viewports agree on every kept slot.
    #[inline]
    fn slot_index(coord: u32, sticky: u32, dyn_cap: usize) -> usize {
        if coord < sticky {
            coord as usize
        } else {
            sticky as usize + (coord as usize & (dyn_cap - 1))
        }
    }

    fn index(&self, coord: CellCoord) -> usize {
        let row = Self::slot_index(coord.row, self.sticky_rows, self.dyn_row_cap);
        let col = Self::slot_index(coord.col, self.sticky_cols, self.dyn_col_cap);
        row * self.stride() + col
    }

    pub fn cell_id(&self, coord: CellCoord) -> Option<CellId> {
        let row = coord.row < self.sticky_rows || self.visible_rows.contains(&coord.row);
        let col = coord.col < self.sticky_cols || self.visible_cols.contains(&coord.col);
        (self.realized_count > 0 && row && col).then(|| self.cells[self.index(coord)])
    }

    fn area(&self, rows: &Range<u32>, cols: &Range<u32>) -> Area {
        Area {
            rows: Axis::new(self.sticky_rows, rows),
            cols: Axis::new(self.sticky_cols, cols),
        }
    }

    fn resize(&mut self, next: &Area, kept: &Area) -> Result<(), CoreFault> {
        if next.rows.len() == 0 || next.cols.len() == 0 {
            self.cells = Vec::new();
            self.dyn_row_cap = 0;
            self.dyn_col_cap = 0;
            return Ok(());
        }

        // Size both axes from the same viewport. Combining their historical
        // maxima can turn two narrow strips into a large square.
        let rows = next.rows.capacity()?;
        let cols = next.cols.capacity()?;
        let height = rows
            .checked_add(self.sticky_rows as usize)
            .ok_or(CoreFault::ResourceExhausted)?;
        let stride = cols
            .checked_add(self.sticky_cols as usize)
            .ok_or(CoreFault::ResourceExhausted)?;
        let len = height
            .checked_mul(stride)
            .ok_or(CoreFault::ResourceExhausted)?;
        let grow = self.cells.is_empty() || rows > self.dyn_row_cap || cols > self.dyn_col_cap;
        let shrink = self.cells.len() > 256 && len <= self.cells.len() / 4;
        if !grow && !shrink {
            return Ok(());
        }

        let mut cells = Vec::new();
        cells.try_reserve_exact(len)?;
        cells.resize(len, CellId(0));
        if kept.cols.len() > 0 {
            for row in kept.rows.all().into_iter().flatten() {
                let base = Self::slot_index(row, self.sticky_rows, rows) * stride;
                for col in kept.cols.all().into_iter().flatten() {
                    let at = base + Self::slot_index(col, self.sticky_cols, cols);
                    cells[at] = self.cells[self.index(CellCoord { row, col })];
                }
            }
        }
        self.cells = cells;
        self.dyn_row_cap = rows;
        self.dyn_col_cap = cols;
        Ok(())
    }

    /// Advance the viewport to `next_rows × next_cols`.
    ///
    /// - Returns a quiet delta (`woke_engine: false`) if the active window is
    ///   unchanged (`LLP 1172.002` E1).
    /// - Retains the `CellId` of every cell in the intersection and touches
    ///   strictly arrived/departed cells (`LLP 1172.002` E3, E6).
    pub fn scroll_step(
        &mut self,
        next_rows: Range<u32>,
        next_cols: Range<u32>,
    ) -> Result<Window2DDelta, CoreFault> {
        if next_rows.start > next_rows.end
            || next_rows.end > self.total_rows
            || next_cols.start > next_cols.end
            || next_cols.end > self.total_cols
        {
            return Err(CoreFault::OutOfBounds);
        }
        if next_rows == self.visible_rows && next_cols == self.visible_cols {
            return Ok(Window2DDelta::quiet());
        }

        let old = if self.realized_count == 0 {
            Area::default()
        } else {
            self.area(&self.visible_rows, &self.visible_cols)
        };
        let next = self.area(&next_rows, &next_cols);
        let kept = Area {
            rows: old.rows.intersection(&next.rows),
            cols: old.cols.intersection(&next.cols),
        };
        let kept_count = kept.count()?;
        let new_count = next.count()?;
        let left_count = self.realized_count - kept_count;
        let entered_count = new_count - kept_count;

        let next_id_after = self
            .next_id
            .checked_add(entered_count as u64)
            .ok_or(CoreFault::ResourceExhausted)?;
        let next_version = self
            .version
            .checked_add(1)
            .ok_or(CoreFault::ResourceExhausted)?;

        let mut left = Vec::new();
        let mut entered = Vec::new();
        left.try_reserve_exact(left_count)?;
        entered.try_reserve_exact(entered_count)?;
        if left_count > 0 {
            old.outside(&kept, |coord| {
                left.push((coord, self.cells[self.index(coord)]))
            });
        }
        self.resize(&next, &kept)?;
        if entered_count > 0 {
            next.outside(&kept, |coord| {
                let id = CellId(self.next_id + entered.len() as u64);
                let at = self.index(coord);
                self.cells[at] = id;
                entered.push((coord, id));
            });
        }

        self.visible_rows = next_rows;
        self.visible_cols = next_cols;
        self.realized_count = new_count;
        self.next_id = next_id_after;
        self.version = next_version;

        Ok(Window2DDelta {
            woke_engine: !entered.is_empty() || !left.is_empty(),
            entered,
            left,
        })
    }
}

#[cfg(test)]
mod tests;
