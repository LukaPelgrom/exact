//! Stable, two-level slot storage. The numeric range is a session resource limit.
use crate::{
    journal::{TxnJournal, Undo},
    CoreFault,
};
use alloc::{boxed::Box, vec::Vec};
use core::num::{NonZeroU32, NonZeroU64};

pub const PAGE_SIZE: usize = 64;
const PAGE_COUNT: usize = 1024;
pub const SLOT_LIMIT: u32 = (PAGE_SIZE * PAGE_COUNT) as u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlotId {
    pub slot: u32,
    pub generation: u32,
}

impl SlotId {
    /// A statically mounted site's first incarnation.
    pub const fn initial(slot: u32) -> Self {
        Self {
            slot,
            generation: 0,
        }
    }

    pub(crate) fn bits(self) -> u64 {
        u64::from(self.generation) << 32 | u64::from(self.slot)
    }
}

/// Reserve one value fallibly before boxing the exact allocation.
pub(crate) fn try_box<T>(value: T) -> Result<Box<[T; 1]>, CoreFault> {
    let mut v = Vec::new();
    v.try_reserve_exact(1)?;
    v.push(value);
    Ok(v.into_boxed_slice().try_into().ok().unwrap())
}

/// Packed `Option<SlotId>` using `u32::MAX` as the empty sentinel (`slot < SLOT_LIMIT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CompactSlot {
    slot: u32,
    generation: u32,
}

impl Default for CompactSlot {
    fn default() -> Self {
        Self::NONE
    }
}

impl CompactSlot {
    pub(crate) const NONE: Self = Self {
        slot: u32::MAX,
        generation: 0,
    };

    pub(crate) const fn some(id: SlotId) -> Self {
        Self {
            slot: id.slot,
            generation: id.generation,
        }
    }

    pub(crate) const fn from_option(id: Option<SlotId>) -> Self {
        match id {
            Some(id) => Self::some(id),
            None => Self::NONE,
        }
    }

    pub(crate) const fn get(self) -> Option<SlotId> {
        if self.slot == u32::MAX {
            None
        } else {
            Some(SlotId {
                slot: self.slot,
                generation: self.generation,
            })
        }
    }

    pub(crate) const fn is_some(self) -> bool {
        self.slot != u32::MAX
    }

    pub(crate) const fn is_none(self) -> bool {
        self.slot == u32::MAX
    }
}

const _: () = assert!(core::mem::size_of::<CompactSlot>() == 8);

/// Fixed pages keep rows in place. The directory grows by doubling up to
/// the last page used, with one pointer per page for any row width.
pub(crate) struct Pages<T, const WIDTH: usize = PAGE_SIZE> {
    pub(crate) pages: Vec<Option<Box<[T; WIDTH]>>>,
    #[cfg(test)]
    pub(crate) refuse_page: bool,
}
impl<T, const WIDTH: usize> Default for Pages<T, WIDTH> {
    fn default() -> Self {
        Self {
            pages: Vec::new(),
            #[cfg(test)]
            refuse_page: false,
        }
    }
}
impl<T, const WIDTH: usize> Pages<T, WIDTH> {
    #[inline]
    fn address(slot: u32) -> (usize, usize) {
        (slot as usize / WIDTH, slot as usize % WIDTH)
    }
    #[inline]
    pub fn get(&self, slot: u32) -> Option<&T> {
        let (p, i) = Self::address(slot);
        self.pages.get(p)?.as_ref()?.get(i)
    }
    #[inline]
    pub fn get_mut(&mut self, slot: u32) -> Option<&mut T> {
        let (p, i) = Self::address(slot);
        self.pages.get_mut(p)?.as_mut()?.get_mut(i)
    }
    /// Each row of a present page, with its slot.
    #[cfg(debug_assertions)]
    pub(crate) fn rows(&self) -> impl Iterator<Item = (u32, &T)> {
        (self.pages.iter().enumerate())
            .filter_map(|(p, page)| Some((p, page.as_ref()?)))
            .flat_map(|(p, rows)| {
                (rows.iter().enumerate()).map(move |(i, r)| ((p * WIDTH + i) as u32, r))
            })
    }
    pub fn discard_page(&mut self, slot: u32) -> Result<(), CoreFault> {
        self.pages
            .get_mut(Self::address(slot).0)
            .and_then(Option::take)
            .ok_or(CoreFault::OutOfBounds)?;
        Ok(())
    }
    /// Release page storage grown by a bulk turn once no entry needs to survive.
    pub(crate) fn release_if_bulk(&mut self) {
        if self.pages.len() > 2 && self.pages.iter().flatten().nth(2).is_some() {
            self.pages = Vec::new();
        }
    }
    /// Trim trailing holes and report whether parallel page indexes can shrink.
    pub(crate) fn trim(&mut self) -> bool {
        while self.pages.last().is_some_and(Option::is_none) {
            self.pages.pop();
        }
        let p = &mut self.pages;
        let shrink = p.is_empty() || (p.capacity() > 8 && p.len() * 4 <= p.capacity());
        if shrink {
            p.shrink_to_fit();
        }
        shrink
    }
}

impl<T: Default, const WIDTH: usize> Pages<T, WIDTH> {
    pub fn ensure(&mut self, slot: u32) -> Result<(), CoreFault> {
        let (p, _) = Self::address(slot);
        if slot >= SLOT_LIMIT {
            return Err(CoreFault::AllocationRefused);
        }
        // The directory grows to the pages used; a page keeps its address as it grows.
        if p >= self.pages.len() {
            self.pages.try_reserve(p + 1 - self.pages.len())?;
            self.pages.resize_with(p + 1, || None);
        }
        if self.pages[p].is_none() {
            #[cfg(test)]
            if core::mem::take(&mut self.refuse_page) {
                return Err(CoreFault::AllocationRefused);
            }
            let mut page = Vec::new();
            page.try_reserve_exact(WIDTH)?;
            page.resize_with(WIDTH, T::default);
            let page = page.into_boxed_slice().try_into();
            self.pages[p] = Some(page.map_err(|_| CoreFault::OutOfBounds)?);
        }
        Ok(())
    }
}

pub struct PagedColumn<T> {
    pub(crate) rows: Pages<Option<(u32, T)>>,
}
impl<T> Default for PagedColumn<T> {
    fn default() -> Self {
        Self {
            rows: Pages::default(),
        }
    }
}
impl<T> PagedColumn<T> {
    pub(crate) fn drop_empty_page(&mut self, page: usize) {
        if let Some(rows) = self.rows.pages.get_mut(page) {
            rows.take_if(|r| r.iter().all(Option::is_none));
        }
    }
    pub fn get(&self, id: SlotId) -> Option<&T> {
        let (g, v) = self.rows.get(id.slot)?.as_ref()?;
        (*g == id.generation).then_some(v)
    }
    pub(crate) fn get_mut(&mut self, id: SlotId) -> Option<&mut T> {
        let (g, v) = self.rows.get_mut(id.slot)?.as_mut()?;
        (*g == id.generation).then_some(v)
    }
    pub fn insert(&mut self, id: SlotId, value: T) -> Result<(), CoreFault> {
        self.rows.ensure(id.slot)?;
        let cell = self.rows.get_mut(id.slot).ok_or(CoreFault::OutOfBounds)?;
        if cell.as_ref().is_some_and(|(g, _)| *g != id.generation) {
            return Err(CoreFault::StaleSlot);
        }
        *cell = Some((id.generation, value));
        Ok(())
    }
    pub fn remove(&mut self, id: SlotId) -> Option<T> {
        self.rows
            .get_mut(id.slot)?
            .take_if(|(g, _)| *g == id.generation)
            .map(|(_, v)| v)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Heads {
    next: u32,
    issued: u32,
    released_mounts: u32,
    // List heads and Frozen store slot + 1 so an empty head costs no extra word.
    free: Option<NonZeroU32>,
    /// Acknowledged batches, most recent first and low slot first in each.
    ready: Option<NonZeroU32>,
    /// Last removal epoch in the unpublished suffix.
    pending: Option<NonZeroU64>,
}
// Zero retires a slot. Free slots hold the end marker or a biased slot index.
const LIVE: u32 = 1;
const WAITING: u32 = 2;
const FREE_END: u32 = 3;
const LINK: u32 = FREE_END + 1;
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Meta {
    generation: u32,
    mount: u32,
    number: u32,
    // The released generation stack uses one cell per slot, addressed by stack depth.
    released_mount: u32,
    membership: u32,
}

struct Frozen {
    epoch: u64,
    first_plus_one: NonZeroU32,
    last: u32,
}

#[derive(Default)]
pub(crate) struct RemovedPages([u64; PAGE_COUNT / 64]);

impl RemovedPages {
    pub(crate) fn mark(&mut self, id: SlotId) {
        let page = id.slot as usize / PAGE_SIZE;
        self.0[page / 64] |= 1 << (page % 64);
    }

    pub(crate) fn drain(&mut self, mut visit: impl FnMut(usize)) {
        for (i, word) in self.0.iter_mut().enumerate() {
            while *word != 0 {
                visit(i * 64 + word.trailing_zeros() as usize);
                *word &= *word - 1;
            }
        }
    }
}

#[derive(Default)]
pub struct SlotAllocator {
    pub(crate) heads: Heads,
    pub(crate) rows: Pages<Meta>,
    frozen: Option<Frozen>,
    // Acknowledgement can unlink the frozen batch before records are released.
    // A rollback can leave a bit set, so release checks that the page is empty.
    removed: Option<Box<[RemovedPages; 1]>>,
}
impl SlotAllocator {
    pub(crate) fn mount(&self, id: SlotId) -> u32 {
        self.rows.get(id.slot).expect("live mount").mount
    }
    pub(crate) fn number(&self, id: SlotId) -> u32 {
        self.rows.get(id.slot).expect("live mount").number
    }
    pub fn contains(&self, id: SlotId) -> bool {
        self.rows
            .get(id.slot)
            .is_some_and(|m| m.generation == id.generation && m.membership == LIVE)
    }
    /// The delta visits removals in slot order. A replacement for a refused
    /// revision also covers the slots already frozen for that revision.
    pub(crate) fn freeze_removals(&mut self) -> Option<impl FnMut(SlotId) + '_> {
        let epoch = self.heads.pending.take()?.get();
        Some(move |id: SlotId| {
            let row = self.rows.get_mut(id.slot).expect("removed slot");
            if row.membership == 0 {
                return;
            }
            debug_assert_eq!(row.membership, WAITING);
            row.membership = FREE_END;
            if let Some(batch) = &mut self.frozen {
                self.rows.get_mut(batch.last).unwrap().membership = id.slot + LINK;
                batch.last = id.slot;
                batch.epoch = epoch;
            } else {
                self.frozen = Some(Frozen {
                    epoch,
                    first_plus_one: NonZeroU32::new(id.slot + 1).unwrap(),
                    last: id.slot,
                });
            }
        })
    }
    pub(crate) fn drain_removed_pages(&mut self, visit: impl FnMut(usize)) {
        if let Some([removed]) = self.removed.as_deref_mut() {
            removed.drain(visit);
        }
    }
    pub fn advance_ack(&mut self, epoch: u64) {
        if let Some(batch) = self.frozen.take_if(|batch| batch.epoch <= epoch) {
            self.rows.get_mut(batch.last).unwrap().membership =
                FREE_END + self.heads.ready.map_or(0, NonZeroU32::get);
            self.heads.ready = Some(batch.first_plus_one);
        }
    }
    fn write(&mut self, slot: u32, value: Meta, journal: &mut TxnJournal) -> Result<(), CoreFault> {
        if self.rows.get(slot).is_none() {
            journal.reserve_one()?;
            self.rows.ensure(slot)?;
            journal.record(Undo::MetaPage(slot));
        }
        let row = self.rows.get_mut(slot).ok_or(CoreFault::OutOfBounds)?;
        journal.before_meta(slot, *row)?;
        *row = value;
        Ok(())
    }
    pub(crate) fn allocate(&mut self, journal: &mut TxnJournal) -> Result<SlotId, CoreFault> {
        journal.before_heads(self.heads)?;
        // Reuse cancelled, never-published slots before acknowledged batches.
        let head = if self.heads.free.is_some() {
            &mut self.heads.free
        } else {
            &mut self.heads.ready
        };
        let slot = if let Some(first) = *head {
            let slot = first.get() - 1;
            let Some(m) = self.rows.get(slot).filter(|m| m.membership >= FREE_END) else {
                return Err(CoreFault::StaleSlot);
            };
            *head = NonZeroU32::new(m.membership - FREE_END);
            slot
        } else {
            let slot = self.heads.next;
            if slot >= SLOT_LIMIT {
                return Err(CoreFault::AllocationRefused);
            }
            self.heads.next += 1;
            slot
        };
        let mut meta = self.rows.get(slot).copied().unwrap_or_default();
        meta.mount = if let Some(top) = self.heads.released_mounts.checked_sub(1) {
            self.heads.released_mounts = top;
            self.rows
                .get(top)
                .ok_or(CoreFault::StaleSlot)?
                .released_mount
        } else {
            1
        };
        meta.number = if meta.generation == 0 {
            slot + 1
        } else {
            let issued = self
                .heads
                .issued
                .checked_add(1)
                .ok_or(CoreFault::IntegerOverflow)?;
            let number = SLOT_LIMIT
                .checked_add(issued)
                .ok_or(CoreFault::IntegerOverflow)?;
            self.heads.issued = issued;
            number
        };
        meta.membership = LIVE;
        self.write(slot, meta, journal)?;
        Ok(SlotId {
            slot,
            generation: meta.generation,
        })
    }
    pub(crate) fn recycle(
        &mut self,
        id: SlotId,
        journal: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        self.release(id, None, journal)
    }
    pub(crate) fn quarantine_slot(
        &mut self,
        id: SlotId,
        removal_epoch: u64,
        journal: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        let epoch = NonZeroU64::new(removal_epoch).ok_or(CoreFault::InvalidPhase)?;
        self.release(id, Some(epoch), journal)
    }
    fn release(
        &mut self,
        id: SlotId,
        epoch: Option<NonZeroU64>,
        journal: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        let mut meta = self
            .rows
            .get(id.slot)
            .copied()
            .filter(|m| m.generation == id.generation && m.membership == LIVE)
            .ok_or(CoreFault::StaleSlot)?;
        journal.before_heads(self.heads)?;
        if let Some(next) = meta.mount.checked_add(1) {
            let top = self.heads.released_mounts;
            if top == id.slot {
                meta.released_mount = next;
            } else {
                let mut cell = *self.rows.get(top).ok_or(CoreFault::StaleSlot)?;
                cell.released_mount = next;
                self.write(top, cell, journal)?;
            }
            self.heads.released_mounts += 1;
        }
        meta.membership = 0;
        if let Some(generation) = id.generation.checked_add(1) {
            meta.generation = generation;
            if let Some(epoch) = epoch {
                self.heads.pending = Some(epoch);
                meta.membership = WAITING;
            } else {
                meta.membership = FREE_END + self.heads.free.map_or(0, NonZeroU32::get);
                self.heads.free = NonZeroU32::new(id.slot + 1);
            }
        }
        if self.removed.is_none() {
            self.removed = Some(try_box(RemovedPages::default())?);
        }
        self.removed.as_mut().unwrap()[0].mark(id);
        self.write(id.slot, meta, journal)
    }
}

#[cfg(test)]
#[path = "slot_tests.rs"]
mod tests;
