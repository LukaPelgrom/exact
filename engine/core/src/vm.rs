//! A linked handler receives only the frame and its validated operand.
pub mod action;
pub mod bodies;
mod dispatch;
mod layout;
mod loader;
use crate::CoreFault;
use alloc::vec::Vec;
pub use dispatch::{arithmetic_opcode_table, text_opcode_table, VmFrame};
use dispatch::{opcode_operand, Operand};
pub use layout::{compile_layout_plan, LayoutDescriptor, LayoutProgram};
pub use loader::PlanLoader;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value<'a> {
    Text(&'a str),
    Int(i64),
}
pub struct MiniPlan<'a> {
    constants: Vec<Value<'a>>,
    node_count: usize,
    code: &'a [[u8; 5]],
    pub(crate) layout: Vec<layout::NodeLayout>,
}
#[derive(Clone, Copy)]
pub struct VmBudget {
    pub steps: u32,
    pub depth: usize,
    pub stack: usize,
}
impl VmBudget {
    /// Each static mount consumes a constant and a node instruction and claims a slot.
    pub fn mount_limit(self) -> usize {
        (self.steps as usize / 2).min(crate::slot::SLOT_LIMIT as usize)
    }
}
impl Default for VmBudget {
    fn default() -> Self {
        Self {
            steps: 100_000,
            depth: 64,
            stack: 1024,
        }
    }
}

pub type OpHandler = fn(&mut VmFrame<'_>, u32) -> Result<(), CoreFault>;
pub struct OpcodeTable(&'static [OpHandler]);
impl OpcodeTable {
    fn handler(&self, op: u8) -> Result<OpHandler, CoreFault> {
        self.0
            .get(usize::from(op))
            .copied()
            .ok_or(CoreFault::UnsupportedOpcode)
    }
}

pub(crate) fn checked_divide(lhs: i64, rhs: i64) -> Result<i64, CoreFault> {
    if rhs == 0 {
        return Err(CoreFault::DivByZero);
    }
    lhs.checked_div(rhs).ok_or(CoreFault::IntegerOverflow)
}

use alloc::{collections::BTreeMap, string::String};
pub type Counts = BTreeMap<String, usize>;

#[derive(Debug, Default)]
pub struct Admission {
    pub used: Counts,
    pub missing: Counts,
}

impl Admission {
    pub fn require_supported(&self) -> Result<(), String> {
        if self.missing.is_empty() {
            Ok(())
        } else {
            Err(alloc::format!(
                "implement missing format-7 constructs: {:?}",
                self.missing
            ))
        }
    }

    pub fn count(&mut self, key: String, count: usize, supported: bool) {
        if count > 0 {
            if !supported {
                *self.missing.entry(key.clone()).or_default() += count;
            }
            *self.used.entry(key).or_default() += count;
        }
    }

    /// Record `count` uses of `key`, allocating only on the first sighting.
    #[inline(never)]
    pub fn count_str(&mut self, key: &str, count: usize, supported: bool) {
        if count == 0 {
            return;
        }
        let add = |counts: &mut Counts| {
            if let Some(n) = counts.get_mut(key) {
                *n += count;
            } else {
                Self::set_count(counts, key, count);
            }
        };
        if !supported {
            add(&mut self.missing);
        }
        add(&mut self.used);
    }

    /// Share the map insertion code across all specialized plan readers.
    #[inline(never)]
    pub fn set_count(counts: &mut Counts, key: &str, count: usize) {
        counts.insert(key.into(), count);
    }
}

#[derive(Default)]
struct KeyIndex {
    slots: Vec<u32>,
    keys: Vec<u128>,
}

impl KeyIndex {
    #[inline]
    fn mix(k: u128) -> usize {
        let x = (k as u64) ^ ((k >> 64) as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (x.wrapping_mul(0xbf58_476d_1ce4_e5b9) ^ (x >> 31)) as usize
    }

    #[inline(never)]
    fn grow(&mut self) {
        let cap = (self.slots.len() * 2).max(16);
        let mask = cap - 1;
        let mut slots = alloc::vec![0u32; cap];
        for (idx, &k) in self.keys.iter().enumerate() {
            let mut pos = Self::mix(k) & mask;
            while slots[pos] != 0 {
                pos = (pos + 1) & mask;
            }
            slots[pos] = idx as u32 + 1;
        }
        self.slots = slots;
    }

    #[inline]
    fn lookup(&self, key: u128) -> Option<u32> {
        self.probe(key, self.slots.len().checked_sub(1)?).ok()
    }

    /// Return the dense index on a hit or the first vacant slot on a miss.
    #[inline]
    fn probe(&self, key: u128, mask: usize) -> Result<u32, usize> {
        let mut pos = Self::mix(key) & mask;
        loop {
            let slot = self.slots[pos];
            if slot == 0 {
                return Err(pos);
            }
            let idx = slot - 1;
            if self.keys[idx as usize] == key {
                return Ok(idx);
            }
            pos = (pos + 1) & mask;
        }
    }

    #[inline]
    fn insert(&mut self, key: u128) -> (u32, bool) {
        if (self.keys.len() + 1) * 10 >= self.slots.len() * 7 {
            self.grow();
        }
        match self.probe(key, self.slots.len() - 1) {
            Ok(idx) => (idx, false),
            Err(pos) => {
                let idx = self.keys.len() as u32;
                self.keys.push(key);
                self.slots[pos] = idx + 1;
                (idx, true)
            }
        }
    }
}

/// Deterministic `no_std` open-addressed map keyed by packed integer identity,
/// preserving insertion order and dense `u32` handles.
pub struct KeyTable<V> {
    index: KeyIndex,
    values: Vec<V>,
}

impl<V> Default for KeyTable<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> KeyTable<V> {
    pub fn new() -> Self {
        Self {
            index: KeyIndex::default(),
            values: Vec::new(),
        }
    }

    #[inline]
    pub fn contains_key(&self, key: u128) -> bool {
        self.index.lookup(key).is_some()
    }

    #[inline]
    pub fn get(&self, key: u128) -> Option<&V> {
        self.index.lookup(key).map(|i| &self.values[i as usize])
    }

    #[inline]
    pub fn by_index(&self, idx: u32) -> &V {
        &self.values[idx as usize]
    }

    #[inline]
    pub fn by_index_mut(&mut self, idx: u32) -> &mut V {
        &mut self.values[idx as usize]
    }

    #[inline]
    pub fn get_or_insert_with(&mut self, key: u128, value: impl FnOnce() -> V) -> (u32, bool) {
        let (idx, inserted) = self.index.insert(key);
        if inserted {
            self.values.push(value());
        }
        (idx, inserted)
    }

    #[inline]
    pub fn values(&self) -> &[V] {
        &self.values
    }
}

impl KeyTable<usize> {
    #[inline]
    pub fn bump_pair(&mut self, hi: u32, lo: u32) {
        let key = (u128::from(hi) << 32) | u128::from(lo);
        let (idx, inserted) = self.index.insert(key);
        if inserted {
            self.values.push(1);
        } else {
            self.values[idx as usize] += 1;
        }
    }

    #[inline]
    pub fn iter_pairs(&self) -> impl Iterator<Item = (u32, u32, usize)> + '_ {
        self.index
            .keys
            .iter()
            .zip(&self.values)
            .map(|(&raw, &count)| ((raw >> 32) as u32, raw as u32, count))
    }
}

#[cfg(test)]
mod key_table_tests {
    use super::{Admission, KeyTable};
    use alloc::vec::Vec;

    #[test]
    fn key_table_preserves_insertion_order_and_counts_pairs() {
        let mut pairs = KeyTable::<usize>::new();
        for i in 0..80u32 {
            pairs.bump_pair(i * 10, i + 1);
            if i % 3 == 0 {
                pairs.bump_pair(i * 10, i + 1);
            }
        }
        let collected: Vec<_> = pairs.iter_pairs().collect();
        assert_eq!(collected.len(), 80);
        for (i, &(hi, lo, count)) in collected.iter().enumerate() {
            assert_eq!((hi, lo), (i as u32 * 10, i as u32 + 1));
            assert_eq!(count, if i % 3 == 0 { 2 } else { 1 });
        }
        let mut a = Admission::default();
        a.count_str("k", 2, true);
        a.count_str("k", 3, false);
        a.count_str("zero", 0, false);
        assert_eq!(a.used.get("k"), Some(&5));
        assert_eq!(a.missing.get("k"), Some(&3));
        assert!(!a.used.contains_key("zero"));
    }
}
