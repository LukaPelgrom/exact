//! Sequential node numbers index a vector directly. Sparse numbers and values
//! equal to the empty marker live in the overflow map.
use super::{shrink_id_map, IdMap};
use alloc::vec::Vec;

pub(crate) trait Slot: Copy {
    const EMPTY: Self;
    fn occupied(self) -> bool;
}

impl Slot for u32 {
    const EMPTY: Self = u32::MAX;
    fn occupied(self) -> bool {
        self != Self::EMPTY
    }
}

impl Slot for [f64; 2] {
    const EMPTY: Self = [f64::NAN; 2];
    fn occupied(self) -> bool {
        self[0].is_finite()
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CompactMap<T = u32> {
    dense: Vec<T>,
    occupied: usize,
    overflow: IdMap<u32, T>,
}

fn dense_limit(count: usize) -> usize {
    count.saturating_mul(2).saturating_add(64)
}

impl<T: Slot> CompactMap<T> {
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.occupied + self.overflow.len()
    }

    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        #[cfg(not(exact_core_no_std))]
        let sparse = self.overflow.capacity();
        #[cfg(exact_core_no_std)]
        let sparse = self.overflow.len();
        self.dense.capacity() + sparse
    }

    #[inline]
    pub(crate) fn get(&self, key: &u32) -> Option<&T> {
        if let Some(slot) = self.dense.get(*key as usize) {
            if slot.occupied() {
                return Some(slot);
            }
        }
        self.overflow.get(key)
    }

    #[inline]
    pub(super) fn contains_key(&self, key: &u32) -> bool {
        self.get(key).is_some()
    }

    pub(crate) fn insert(&mut self, key: u32, value: T) -> Option<T> {
        if !value.occupied() {
            let old = self.remove(&key);
            self.overflow.insert(key, value);
            return old;
        }
        let k = key as usize;
        if k >= self.dense.len() {
            if k > dense_limit(self.len()) {
                return self.overflow.insert(key, value);
            }
            self.dense.resize(k + 1, T::EMPTY);
        }
        let old = core::mem::replace(&mut self.dense[k], value);
        if old.occupied() {
            return Some(old);
        }
        self.occupied += 1;
        // The vector may have grown past a key that was originally sparse.
        if self.overflow.is_empty() {
            None
        } else {
            self.overflow.remove(&key)
        }
    }

    pub(crate) fn remove(&mut self, key: &u32) -> Option<T> {
        if let Some(slot) = self.dense.get_mut(*key as usize) {
            if slot.occupied() {
                self.occupied -= 1;
                return Some(core::mem::replace(slot, T::EMPTY));
            }
        }
        self.overflow.remove(key)
    }

    pub(super) fn clear(&mut self) {
        self.dense.clear();
        self.occupied = 0;
        self.overflow.clear();
    }

    /// Size both stores before the first insert. One high number must not
    /// reserve a full sparse table beside an otherwise dense scene.
    pub(super) fn reset_for_whole(&mut self, count: usize, ids: impl Iterator<Item = u32>) {
        self.clear();
        let limit = dense_limit(count);
        let mut end = 0;
        let mut dense_count = 0;
        for id in ids {
            if (id as usize) <= limit {
                end = end.max(id as usize + 1);
                dense_count += 1;
            }
        }
        if end > dense_limit(dense_count) + 1 {
            end = 0;
        }
        if self.dense.capacity() > 32 && end * 2 + 16 < self.dense.capacity() {
            self.dense.shrink_to(end + (end >> 2));
        }
        self.dense.resize(end, T::EMPTY);
        #[cfg(not(exact_core_no_std))]
        let sparse = count - dense_count;
        #[cfg(not(exact_core_no_std))]
        if self.overflow.capacity() > 32 && sparse * 2 + 16 < self.overflow.capacity() {
            self.overflow.shrink_to(sparse + (sparse >> 2));
        } else {
            self.overflow.reserve(sparse);
        }
    }

    pub(super) fn maybe_shrink(&mut self) {
        if self.occupied == 0 {
            self.dense = Vec::new();
        } else {
            while self.dense.last().is_some_and(|v| !v.occupied()) {
                self.dense.pop();
            }
            let len = self.dense.len();
            if len > 64 && self.occupied.saturating_mul(4) < len {
                #[cfg(not(exact_core_no_std))]
                self.overflow.reserve(self.occupied);
                for (idx, &val) in self.dense.iter().enumerate() {
                    if val.occupied() {
                        self.overflow.insert(idx as u32, val);
                    }
                }
                self.dense = Vec::new();
                self.occupied = 0;
            } else if self.dense.capacity() > 32 && len * 2 + 16 < self.dense.capacity() {
                self.dense.shrink_to((len + (len >> 2)).max(16));
            }
        }
        shrink_id_map(&mut self.overflow);
    }
}

impl CompactMap {
    pub(super) fn dense_span(&self, count: usize) -> Option<usize> {
        (count > 0 && self.overflow.is_empty() && self.dense.len() <= dense_limit(count) + 1)
            .then_some(self.dense.len())
    }

    pub(super) fn from_dense(dense: Vec<u32>, occupied: usize) -> Self {
        Self { dense, occupied, overflow: IdMap::default() }
    }

    pub(super) fn reserve(&mut self, additional: usize) {
        if self.overflow.is_empty() {
            self.dense.reserve(additional);
        } else if self.dense.is_empty() {
            #[cfg(not(exact_core_no_std))]
            self.overflow.reserve(additional);
        }
    }

    pub(super) fn retain(&mut self, keep: impl Fn(&u32) -> bool) {
        for (idx, slot) in self.dense.iter_mut().enumerate() {
            if slot.occupied() && !keep(&(idx as u32)) {
                *slot = u32::MAX;
                self.occupied -= 1;
            }
        }
        self.overflow.retain(|key, _| keep(key));
    }

    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.dense
            .iter()
            .enumerate()
            .filter_map(|(i, &v)| v.occupied().then_some((i as u32, v)))
            .chain(self.overflow.iter().map(|(&k, &v)| (k, v)))
    }
}

#[cfg(test)]
impl PartialEq for CompactMap {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().all(|(k, v)| other.get(&k) == Some(&v))
    }
}

#[cfg(test)]
impl core::ops::Index<&u32> for CompactMap {
    type Output = u32;

    fn index(&self, key: &u32) -> &u32 {
        self.get(key).expect("no entry found for key")
    }
}

#[cfg(test)]
impl Extend<(u32, u32)> for CompactMap {
    fn extend<I: IntoIterator<Item = (u32, u32)>>(&mut self, iter: I) {
        for (k, v) in iter {
            self.insert(k, v);
        }
    }
}
