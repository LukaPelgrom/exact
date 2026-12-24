//! Queries over level geometry in authored order.

use crate::cells::{Cells, Occupied};
use crate::index::{cell, span, Key};
use crate::search::{inside, volume};
use crate::shape::{axes, Wide};
use crate::{Aabb, Grid};
use std::cell::Cell;
use std::marker::PhantomData;

/// An immutable index borrowing a level's boxes. Its keys are slice offsets.
/// Each box contributes at most [`Grid::COARSE`] offsets across the cells.
/// Oversized boxes and those outside the grid contribute one offset each
/// to a coarse list checked by every query.
pub struct StaticGrid<'a, G> {
    boxes: &'a [Aabb],
    cells: Cells<Vec<usize>>,
    coarse: Vec<usize>,
    scratch: Cell<Vec<usize>>,
    grid: PhantomData<G>,
    #[cfg(test)]
    examined: Cell<usize>,
}

impl Occupied for Vec<usize> {
    fn occupied(&self) -> bool {
        !self.is_empty()
    }
}

fn keys((lo, hi): (Key, Key), mut each: impl FnMut(Key)) {
    for x in lo[0]..=hi[0] {
        for y in lo[1]..=hi[1] {
            for z in lo[2]..=hi[2] {
                each([x, y, z]);
            }
        }
    }
}

impl<'a, G: Grid> StaticGrid<'a, G> {
    fn range(b: Aabb) -> (Key, Key) {
        assert!(
            b.finite() && b.intersects(&b),
            "StaticGrid requires finite box corners with min <= max on each axis"
        );
        let (lo, hi) = b.wide();
        let key = |p: Wide| axes(|i| cell(G::CELL, p[i]));
        (key(lo), key(hi))
    }

    /// Build once from a slice in collision order. Panics for nonfinite
    /// or inverted boxes, or if the grid exhausts its 32-bit cell indices.
    pub fn new(boxes: &'a [Aabb]) -> Self {
        crate::validate_grid::<G>();
        let mut cells = Cells::default();
        let mut coarse = Vec::new();
        for (i, &b) in boxes.iter().enumerate() {
            if let Some(range) = span(Self::range(b), G::COARSE.into()) {
                keys(range, |key| {
                    let next = cells.len();
                    let (offsets, _) = cells.get_mut(key, || {
                        assert!(
                            next < u32::MAX as usize,
                            "StaticGrid cell limit reached, increase Grid::CELL"
                        );
                        Vec::new()
                    });
                    offsets.push(i);
                });
            } else {
                coarse.push(i);
            }
        }
        Self {
            boxes,
            cells,
            coarse,
            scratch: Cell::default(),
            grid: PhantomData,
            #[cfg(test)]
            examined: Cell::default(),
        }
    }

    /// Visit each offset intersecting `area` once in ascending order, including
    /// face, edge and corner contacts. The index reuses space for matching
    /// offsets between calls. Panics for a nonfinite or inverted query box.
    pub fn query(&self, area: Aabb, mut visit: impl FnMut(usize)) {
        let mut hits = self.scratch.take();
        self.candidates(area, |i| {
            #[cfg(test)]
            self.examined.set(self.examined.get() + 1);
            if self.boxes[i].intersects(&area) {
                hits.push(i);
            }
        });
        hits.sort_unstable();
        hits.dedup();
        for i in hits.drain(..) {
            visit(i);
        }
        self.scratch.set(hits);
    }

    // A wide query can span billions of empty cells. Walk occupied keys
    // instead when there are fewer of them than cells in the query.
    fn candidates(&self, area: Aabb, mut each: impl FnMut(usize)) {
        let range = Self::range(area);
        self.coarse.iter().copied().for_each(&mut each);
        if volume(range) <= self.cells.len() as u64 {
            keys(range, |key| {
                if let Some(offsets) = self.cells.get(&key) {
                    offsets.iter().copied().for_each(&mut each);
                }
            });
        } else {
            for (key, offsets) in self.cells.iter() {
                if inside(key, range) {
                    offsets.iter().copied().for_each(&mut each);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "static_grid_tests.rs"]
mod tests;
