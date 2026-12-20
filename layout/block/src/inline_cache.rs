//! Session-owned bounded LRU cache for immutable plain single-style
//! `Rc<PreparedCore>` paragraphs (`LLP 1186.004` D3).
//!
//! Linked only through `layout/block/src/inline.rs` (`P9`: 0 B in
//! `block_factory_without_inline`), stored on `FragmentArena` (`P12`: zero
//! global state), and retired incrementally through `FragmentArena`.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::{collections::BTreeSet, rc::Rc, vec::Vec};
use core::hash::BuildHasherDefault;
use exact_layout::no_std_collections::{DefaultHasher, HashMap};
use exact_layout::{Direction, Epoch, InlineCacheTable, NodeKey};
use exact_text::lines::PreparedCore;

/// Default session byte cap for cached `Rc<PreparedCore>` entries (8 MiB).
pub(crate) const DEFAULT_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Hard entry cap preventing unbounded hash-table growth on tiny paragraphs.
const MAX_ENTRIES: usize = 4096;
const NONE_SLOT: u32 = u32::MAX;

type Unseeded = BuildHasherDefault<DefaultHasher>;

/// Sound O(1) cache key for strictly plain single-style text runs
/// (`LLP 1186.004` D3, `1186/bounded-runs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PreparedCacheKey {
    pub(crate) block_node: NodeKey,
    pub(crate) run_index: u32,
    pub(crate) block_epoch: Epoch,
    pub(crate) text_digest: u64,
    pub(crate) source_len: usize,
    pub(crate) env_revision: u64,
    pub(crate) direction: Direction,
    pub(crate) tab_size_bits: u64,
}

struct LruSlot {
    key: PreparedCacheKey,
    core: Rc<PreparedCore>,
    bytes: usize,
    prev: u32,
    next: u32,
}

pub(crate) struct PreparedCoreCache {
    index: HashMap<(NodeKey, u32), usize, Unseeded>,
    slots: Vec<LruSlot>,
    head: u32,
    tail: u32,
    bytes: usize,
    max_bytes: usize,
    // Most blocks have only run zero. Track just the other resident runs
    // so removing a block never scans gaps left by earlier evictions.
    extra_runs: BTreeSet<(NodeKey, u32)>,
}

impl Default for PreparedCoreCache {
    fn default() -> Self {
        Self::with_max_bytes(DEFAULT_MAX_BYTES)
    }
}

impl PreparedCoreCache {
    pub(crate) fn with_max_bytes(max_bytes: usize) -> Self {
        Self {
            index: HashMap::default(),
            slots: Vec::new(),
            head: NONE_SLOT,
            tail: NONE_SLOT,
            bytes: 0,
            max_bytes,
            extra_runs: BTreeSet::new(),
        }
    }

    // `NONE_SLOT` denotes the head or tail of the recency list.
    #[inline]
    fn link(&mut self, prev: u32, next: u32) {
        if prev != NONE_SLOT {
            self.slots[prev as usize].next = next;
        } else {
            self.head = next;
        }
        if next != NONE_SLOT {
            self.slots[next as usize].prev = prev;
        } else {
            self.tail = prev;
        }
    }

    #[inline]
    fn push_back(&mut self, slot: u32) {
        self.link(self.tail, slot);
        self.link(slot, NONE_SLOT);
    }

    #[inline]
    fn move_to_back(&mut self, slot: usize) {
        let slot_u32 = slot as u32;
        if self.tail == slot_u32 {
            return;
        }
        self.link(self.slots[slot].prev, self.slots[slot].next);
        self.push_back(slot_u32);
    }

    fn remove_slot(&mut self, slot: usize) -> Rc<PreparedCore> {
        let (prev, next) = (self.slots[slot].prev, self.slots[slot].next);
        self.link(prev, next);
        let removed = self.slots.swap_remove(slot);
        let key = (removed.key.block_node, removed.key.run_index);
        self.index.remove(&key);
        if key.1 != 0 {
            self.extra_runs.remove(&key);
        }
        self.bytes -= removed.bytes;
        if slot < self.slots.len() {
            let LruSlot {
                key, prev, next, ..
            } = self.slots[slot];
            *self
                .index
                .get_mut(&(key.block_node, key.run_index))
                .expect("resident cache slot") = slot;
            let slot_u32 = slot as u32;
            self.link(prev, slot_u32);
            self.link(slot_u32, next);
        }
        removed.core
    }

    #[inline]
    pub(crate) fn get(&mut self, key: PreparedCacheKey) -> Option<Rc<PreparedCore>> {
        let slot = *self.index.get(&(key.block_node, key.run_index))?;
        if self.slots[slot].key != key {
            return None;
        }
        self.move_to_back(slot);
        Some(self.slots[slot].core.clone())
    }

    /// Inserts `core` under `key`, returning any replaced or LRU-evicted cores
    /// so the caller can retire them via `FragmentArena::retire_values` outside
    /// the arena borrow.
    pub(crate) fn insert(
        &mut self,
        key: PreparedCacheKey,
        core: Rc<PreparedCore>,
    ) -> Vec<Rc<PreparedCore>> {
        let mut evicted = Vec::new();
        let cost = core.estimated_bytes().max(64);
        if cost > self.max_bytes {
            return evicted;
        }
        let slot_key = (key.block_node, key.run_index);
        if let Some(&slot) = self.index.get(&slot_key) {
            self.slots[slot].key = key;
            let prev_core = core::mem::replace(&mut self.slots[slot].core, core);
            let prev_bytes = core::mem::replace(&mut self.slots[slot].bytes, cost);
            self.bytes = self.bytes.saturating_sub(prev_bytes).saturating_add(cost);
            self.move_to_back(slot);
            evicted.push(prev_core);
        } else {
            let slot = self.slots.len();
            self.slots.push(LruSlot {
                key,
                core,
                bytes: cost,
                prev: NONE_SLOT,
                next: NONE_SLOT,
            });
            self.index.insert(slot_key, slot);
            if key.run_index != 0 {
                self.extra_runs.insert(slot_key);
            }
            self.bytes = self.bytes.saturating_add(cost);
            self.push_back(slot as u32);
        }
        while self.bytes > self.max_bytes || self.slots.len() > MAX_ENTRIES {
            let head = self.head;
            debug_assert!(head != NONE_SLOT, "over-budget cache has a head");
            evicted.push(self.remove_slot(head as usize));
        }
        evicted
    }
}

impl InlineCacheTable for PreparedCoreCache {
    fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
        self
    }

    fn evict_node(&mut self, node: NodeKey, arena: &exact_layout::FragmentArena) {
        if let Some(&slot) = self.index.get(&(node, 0)) {
            arena.retire_values(core::iter::once(self.remove_slot(slot)));
        }
        if !self.extra_runs.is_empty() {
            let mut retired = Vec::new();
            while let Some(&key) = self.extra_runs.range((node, 1)..=(node, u32::MAX)).next() {
                retired.push(self.remove_slot(self.index[&key]));
            }
            if !retired.is_empty() {
                arena.retire_list(retired);
            }
        }
        if self.slots.capacity() > 64 && self.slots.len() * 4 <= self.slots.capacity() {
            let target = self.slots.len().max(64);
            self.slots.shrink_to(target);
            self.index.shrink_to(target);
        }
    }

    fn close(self: alloc::boxed::Box<Self>, arena: &exact_layout::FragmentArena) {
        arena.retire_values(self.index);
        arena.retire_values(self.extra_runs);
        arena.retire_values(self.slots);
    }
}

/// Mixes one text node's identity, epoch, and optional `TextVersion` into the
/// run's O(1) incremental digest (`1186/bounded-runs`).
#[inline]
pub(crate) fn mix_text_node(
    digest: u64,
    node: NodeKey,
    epoch: Epoch,
    version: Option<exact_layout::TextVersion>,
) -> u64 {
    const K: u64 = 0x517cc1b727220a95;
    let mut h = digest;
    h = (h.rotate_left(7) ^ u64::from(node.index)).wrapping_mul(K);
    h = (h.rotate_left(7) ^ u64::from(node.generation)).wrapping_mul(K);
    h = (h.rotate_left(7) ^ epoch.0).wrapping_mul(K);
    h = (h.rotate_left(7) ^ version.map_or(0, |v| v.0.wrapping_add(1))).wrapping_mul(K);
    h
}

#[cfg(test)]
#[path = "inline_cache_tests.rs"]
mod tests;
