//! The cells that hold entries, by key: kept one after another, in the order
//! their edits leave them, and found by an open-addressed table of their keys.
//! A lookup reads one slot for each key the probe passes; nothing reads the
//! order they are kept in but a walk of every cell, whose every reader takes
//! the cells in any order.
//!
//! Beside that table, where the cells from the least held to the greatest are
//! not many against those held ([`dense`]), a dense table over them, by
//! coordinates: a cell's slot is found by arithmetic, with no key made and no
//! probe, and the slots of a row of cells are adjacent. A slot says what a
//! query needs to pass a cell over (whether it holds anything, and the union of
//! its runs' masks) and where it is kept.

use crate::index::Key;
use crate::members::Members;
use crate::search::{inside, volume};
use crate::shape::axes;
use crate::Seed;
use std::mem::take;

/// The cells, and the tables that find them: each slot of the open-addressed
/// one holds a key and its cell's place, and it is at most half full.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cells<T = Members> {
    slots: Vec<(Key, u32)>,
    held: Vec<(Key, T)>,
    /// The places of cells taken out, which the next cells made take; a cell
    /// kept is never moved, so no table's place of it changes.
    free: Vec<u32>,
    dense: Option<Dense>,
    /// The slots of a dense table dropped, which the next one laid takes.
    spare: Vec<Slot>,
    /// Whether a cell was made outside the dense table, which then is laid
    /// again before a query reads it.
    stale: bool,
}

/// A cell as the dense table holds it: where it is kept, and the union of
/// its runs' masks. Eight bytes; a cell that holds nothing is not kept, and
/// its place is [`EMPTY`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Slot {
    pub place: u32,
    pub layers: u32,
}

const NONE: Slot = Slot {
    place: EMPTY,
    layers: 0,
};

impl Slot {
    /// The slot of a cell kept at `place`; under a seed, its masks `but` one.
    fn of(place: usize, cell: &Members, but: u32) -> Slot {
        let (place, layers) = (place as u32, cell.layers() & !but);
        Slot { place, layers }
    }
}

/// The slots of the cells from `lo` to `hi`, the last axis fastest.
#[derive(Clone, Debug)]
struct Dense {
    lo: Key,
    hi: Key,
    slots: Vec<Slot>,
}

impl Dense {
    /// A key's place in the slots. Inside the table it is below their count,
    /// so the arithmetic cannot wrap; its wrapping forms spare the checks.
    #[inline]
    fn at(&self, key: &Key) -> Option<usize> {
        let (lo, hi) = (self.lo, self.hi);
        let o = |i: usize| key[i].wrapping_sub(lo[i]) as u32 as usize;
        let n = |i: usize| hi[i].wrapping_sub(lo[i]) as u32 as usize + 1;
        let row = o(0).wrapping_mul(n(1)).wrapping_add(o(1));
        inside(key, (lo, hi)).then(|| row.wrapping_mul(n(2)).wrapping_add(o(2)))
    }
}

/// Whether a dense table of `cells` slots is kept for `held` cells: when it
/// has at most four slots for each cell held, and 4,096 more. So it costs at
/// most 48 bytes a cell held and 48 KiB, and a request reads no more of its
/// slots than four times the cells held, and 4,096.
pub(crate) fn dense(cells: u64, held: u64) -> bool {
    cells <= 4 * held + 4096
}

/// A slot that holds no key.
const EMPTY: u32 = u32::MAX;

/// Where a key's probe starts in a table of `2^bits` slots.
fn home(key: &Key, mask: usize) -> usize {
    let [x, y, z] = axes(|i| u64::from(key[i] as u32));
    let h = x.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ y.wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ z.wrapping_mul(0x1656_67b1_9e37_79f9);
    (h ^ h >> 32) as usize & mask
}

/// Only the entity grid can leave a vacant slot after a removal.
pub(crate) trait Occupied {
    fn occupied(&self) -> bool;
}

impl Occupied for Members {
    fn occupied(&self) -> bool {
        self.len() > 0
    }
}

impl<T: Occupied> Cells<T> {
    pub fn len(&self) -> usize {
        self.held.len() - self.free.len()
    }

    /// Every cell, in the order they are kept.
    pub fn iter(&self) -> impl Iterator<Item = &(Key, T)> {
        self.live().map(|(_, cell)| cell)
    }

    /// Every cell, with its place.
    fn live(&self) -> impl Iterator<Item = (usize, &(Key, T))> {
        self.held.iter().enumerate().filter(|(_, c)| c.1.occupied())
    }

    /// The slot that holds a key, or the empty one its probe ends at.
    fn probe(&self, key: &Key) -> (usize, bool) {
        let mask = self.slots.len() - 1;
        let mut at = home(key, mask);
        loop {
            match &self.slots[at] {
                (_, EMPTY) => return (at, false),
                (k, _) if k == key => return (at, true),
                _ => at = (at + 1) & mask,
            }
        }
    }

    /// Where a key's cell is kept.
    #[inline]
    fn place(&self, key: &Key) -> Option<usize> {
        let (at, found) = (!self.slots.is_empty()).then(|| self.probe(key))?;
        found.then(|| self.slots[at].1 as usize)
    }

    /// A key's cell.
    #[inline(always)]
    pub fn get(&self, key: &Key) -> Option<&T> {
        self.place(key).map(|p| &self.held[p].1)
    }

    /// A key's cell, made empty when `make` and there is none; and whether it
    /// was made.
    #[inline(always)]
    pub fn get_mut(&mut self, key: Key, make: impl FnOnce() -> T) -> (&mut T, bool) {
        if self.slots.len() < 2 * (self.len() + 1) {
            self.grow();
        }
        let (at, found) = self.probe(&key);
        if !found {
            let place = self.free.pop().unwrap_or(self.held.len() as u32);
            self.slots[at] = (key, place);
            match self.held.get_mut(place as usize) {
                Some(cell) => cell.0 = key,
                None => self.held.push((key, make())),
            }
            match self.dense_mut(&key) {
                Some(slot) => slot.place = place,
                None => self.stale = true,
            }
        }
        (&mut self.held[self.slots[at].1 as usize].1, !found)
    }

    /// A key's slot in the dense table, to write, if the table covers it.
    fn dense_mut(&mut self, key: &Key) -> Option<&mut Slot> {
        let d = self.dense.as_mut()?;
        let at = d.at(key)?;
        Some(&mut d.slots[at])
    }

    /// Doubles the table, and places every key again.
    #[inline(always)]
    fn grow(&mut self) {
        let size = (self.slots.len() * 2).max(16);
        self.slots = vec![([0; 3], EMPTY); size];
        for (place, (key, cell)) in self.held.iter().enumerate() {
            if !cell.occupied() {
                continue;
            }
            let mut at = home(key, size - 1);
            while self.slots[at].1 != EMPTY {
                at = (at + 1) & (size - 1);
            }
            self.slots[at] = (*key, place as u32);
        }
    }
}

impl Cells {
    /// Writes the union of a key's cell's masks into its dense slot, after an
    /// edit that made or took a run.
    pub fn touch(&mut self, key: &Key) {
        let Some(d) = self.dense.as_mut() else { return };
        if let Some(at) = d.at(key) {
            d.slots[at].layers = self.held[d.slots[at].place as usize].1.layers();
        }
    }

    /// A key's slot in the dense table, if the table covers it.
    #[inline]
    pub fn slot(&self, key: &Key) -> Option<Slot> {
        let d = self.dense.as_ref()?;
        Some(d.slots[d.at(key)?])
    }

    /// Where the cell nearest a key in the dense table comes in a walk of its
    /// first two axes in tiles eight cells wide on the first, row by row of
    /// the second within a tile: requests taken in this order reach cells
    /// those just before them reached, whichever way they go.
    pub fn order(&self, key: &Key) -> Option<usize> {
        let d = self.dense.as_ref()?;
        let at = |i: usize| (key[i].clamp(d.lo[i], d.hi[i]) - d.lo[i]) as usize;
        let (x, rows) = (at(0), (d.hi[1] - d.lo[1] + 1) as usize);
        Some((((x >> 3) * rows + at(1)) << 3) + (x & 7))
    }

    /// Hands `each` the key and slot of every cell of a range of the dense
    /// table whose slot says it holds an entry, row by row of adjacent slots;
    /// and says how many slots it read.
    pub fn rows(&self, (lo, hi): (Key, Key), mut each: impl FnMut(Key, Slot)) -> u64 {
        let d = self.dense.as_ref().expect("a dense table");
        let n = (hi[2] - lo[2] + 1) as usize;
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                let at = d
                    .at(&[x, y, lo[2]])
                    .expect("the dense table covers the range");
                for (z, slot) in (lo[2]..).zip(&d.slots[at..at + n]) {
                    if slot.place != EMPTY {
                        each([x, y, z], *slot);
                    }
                }
            }
        }
        volume((lo, hi))
    }

    /// The cell a slot says is kept.
    #[inline]
    pub fn kept(&self, slot: Slot) -> Option<&Members> {
        Some(&self.held.get(slot.place as usize)?.1)
    }

    /// Lays the dense table over the cells `bounds` hold, widened by an eighth
    /// on each side where the rule allows. Whether a table is kept is the
    /// rule's, for the cells held now alone: so it is what a rebuild makes.
    /// Only then is the table laid kept as it is, while it covers every cell
    /// and is within twice the rule. A table dropped keeps its slots'
    /// allocation for the next. Under the seeds: no table; a table kept within
    /// twice the rule whatever the rule says; a table laid again after it was
    /// dropped keeps the slots it held; each slot leaves out the first layer.
    /// Says how many slots it wrote.
    pub fn settle(&mut self, bounds: Option<(Key, Key)>, seeded: impl Fn(Seed) -> bool) -> u64 {
        let held = self.len() as u64;
        let laid = self.dense.as_ref().map(|d| volume((d.lo, d.hi)));
        let kept = !self.stale && laid.is_some_and(|n| n <= 2 * (4 * held + 4096));
        let called = bounds.filter(|b| !seeded(Seed::ProbeEveryCell) && dense(volume(*b), held));
        if kept && (called.is_some() || seeded(Seed::Remembers)) {
            return 0;
        }
        self.spare = self.dense.take().map_or(take(&mut self.spare), |d| d.slots);
        let Some((lo, hi)) = called else { return 0 };
        let by = axes(|i| (hi[i] - lo[i]) / 8);
        let wide = (axes(|i| lo[i] - by[i]), axes(|i| hi[i] + by[i]));
        let (lo, hi) = Some(wide)
            .filter(|w| dense(volume(*w), held))
            .unwrap_or((lo, hi));
        let slots = take(&mut self.spare);
        let mut d = Dense { lo, hi, slots };
        if !(laid.is_none() && seeded(Seed::Revived)) {
            d.slots.clear();
        }
        d.slots.resize(volume((lo, hi)) as usize, NONE);
        for (place, (key, cell)) in self.live() {
            let s = d.at(key).expect("bounds hold every cell");
            d.slots[s] = Slot::of(place, cell, u32::from(seeded(Seed::Unmasked)));
        }
        let written = d.slots.len() as u64;
        (self.dense, self.stale) = (Some(d), false);
        written
    }

    /// A key's cell, if there is one.
    pub fn find_mut(&mut self, key: &Key) -> Option<&mut Members> {
        let place = match self.slot(key) {
            Some(slot) => (slot.place != EMPTY).then_some(slot.place as usize),
            None => self.place(key),
        };
        place.map(|p| &mut self.held[p].1)
    }

    /// Takes a key's cell, which holds nothing, out: its place is free, and
    /// each key its probe passed over moves back toward its own start.
    pub fn remove(&mut self, key: &Key) {
        let (mut gap, found) = self.probe(key);
        assert!(found, "a cell that is taken out is held");
        self.free.push(self.slots[gap].1);
        if let Some(slot) = self.dense_mut(key) {
            *slot = NONE;
        }
        let mask = self.slots.len() - 1;
        let mut next = (gap + 1) & mask;
        while self.slots[next].1 != EMPTY {
            let start = home(&self.slots[next].0, mask);
            // The key at `next` may fill the gap when its start is not between
            // the gap and it, going round.
            if (next.wrapping_sub(start) & mask) >= (next.wrapping_sub(gap) & mask) {
                self.slots[gap] = self.slots[next];
                gap = next;
            }
            next = (next + 1) & mask;
        }
        self.slots[gap] = ([0; 3], EMPTY);
    }

    /// Whether the tables find each cell by its key, and hold no other key;
    /// and whether a dense table is laid where the `rebuilt` cells lay one,
    /// each slot of both saying what its cell holds. Where a cell is kept, and
    /// how far a table reaches past the cells held, may differ.
    pub fn found(&self, rebuilt: &Cells) -> bool {
        let full = self.slots.iter().filter(|s| s.1 != EMPTY).count();
        let at = |(p, (k, _)): (usize, &(Key, Members))| self.place(k) == Some(p);
        let dense = self.dense.as_ref().is_none_or(|d| {
            let full = d.slots.iter().filter(|s| s.place != EMPTY).count();
            let slot = |(p, (k, c)): (usize, &(Key, Members))| {
                let theirs = rebuilt.slot(k).map(|s| (s.place != EMPTY, s.layers));
                d.at(k).map(|s| d.slots[s]) == Some(Slot::of(p, c, 0))
                    && theirs == Some((true, c.layers()))
            };
            !self.stale && full == self.len() && self.live().all(slot)
        });
        let laid = self.dense.is_some() == rebuilt.dense.is_some();
        full == self.len() && self.live().all(at) && dense && laid
    }

    /// Empties the slots of the first cell kept, which a seed alone does.
    pub fn forget(&mut self) {
        let key = self.held[0].0;
        let (at, _) = self.probe(&key);
        self.slots[at].1 = EMPTY;
        if let Some(slot) = self.dense_mut(&key) {
            *slot = NONE;
        }
    }

    /// The cells, by key, for a comparison of two indexes.
    pub fn sorted(&self) -> Vec<&(Key, Members)> {
        let mut all: Vec<_> = self.iter().collect();
        all.sort_unstable_by_key(|c| c.0);
        all
    }
}
