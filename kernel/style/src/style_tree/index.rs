//! Compact node indexing and inline DFS stack for [`super::StyleTree`].

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

pub(super) const ABSENT: u32 = u32::MAX;
pub(super) const DENSE_LIMIT: usize = 1 << 16;

#[derive(Default, Clone)]
struct U32Hasher(u64);

impl Hasher for U32Hasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h = h.wrapping_mul(0x517c_c1b7_2722_0a95) ^ u64::from(b);
        }
        self.0 = h;
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = u64::from(i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type U32BuildHasher = BuildHasherDefault<U32Hasher>;

#[derive(Debug, Clone, Default)]
pub(super) struct NodeIndex {
    dense: Vec<u32>,
    sparse: HashMap<u32, usize, U32BuildHasher>,
}

impl NodeIndex {
    #[inline]
    pub(super) fn get(&self, id: u32) -> Option<usize> {
        if let Some(&slot) = self.dense.get(id as usize) {
            if slot != ABSENT {
                return Some(slot as usize);
            }
            if self.sparse.is_empty() {
                return None;
            }
        }
        self.sparse.get(&id).copied()
    }

    pub(super) fn insert(&mut self, id: u32, idx: usize, total_nodes: usize) {
        let slot = id as usize;
        let packed = u32::try_from(idx).ok().filter(|&p| p != ABSENT);
        if slot < self.dense.len() {
            if !self.sparse.is_empty() {
                self.sparse.remove(&id);
            }
            if let Some(packed) = packed {
                self.dense[slot] = packed;
                return;
            }
        } else if let Some(packed) = packed {
            if slot < DENSE_LIMIT && slot <= total_nodes.saturating_mul(2).saturating_add(64) {
                if !self.sparse.is_empty() {
                    self.sparse.remove(&id);
                }
                self.dense.resize(slot + 1, ABSENT);
                self.dense[slot] = packed;
                return;
            }
        }
        self.sparse.insert(id, idx);
    }

    pub(super) fn reserve_dense(&mut self, max_id: usize, total_nodes: usize) {
        if max_id < DENSE_LIMIT
            && max_id <= total_nodes.saturating_mul(2).saturating_add(64)
            && self.dense.len() <= max_id
        {
            self.dense.reserve(max_id + 1 - self.dense.len());
        }
    }
}

pub(super) struct SmallStack<T: Copy, const N: usize> {
    inline: [T; N],
    len: usize,
    overflow: Vec<T>,
}

impl<T: Copy, const N: usize> SmallStack<T, N> {
    #[inline]
    pub(super) fn new(fill: T) -> Self {
        Self {
            inline: [fill; N],
            len: 0,
            overflow: Vec::new(),
        }
    }

    #[inline]
    pub(super) fn push(&mut self, value: T) {
        if self.len < N {
            self.inline[self.len] = value;
            self.len += 1;
        } else {
            self.overflow.push(value);
        }
    }

    #[inline]
    pub(super) fn pop(&mut self) -> Option<T> {
        if !self.overflow.is_empty() {
            self.overflow.pop()
        } else if self.len > 0 {
            self.len -= 1;
            Some(self.inline[self.len])
        } else {
            None
        }
    }
}
