//! Ordered working sets over the byte store's retained indexes.

use std::borrow::Borrow;
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::ops::{Bound, Index};

type Leaf<K, V> = Vec<(K, V)>;
const LEAF_CAP: usize = 64;

/// One vector for small sets. Split large staging sets so an insert moves at most one leaf.
#[derive(Clone, Debug)]
pub struct Map<K, V> {
    first: Leaf<K, V>,
    rest: VecDeque<Leaf<K, V>>,
    len: usize,
    #[cfg(test)]
    moved: usize,
    #[cfg(test)]
    leaf_moves: usize,
}

pub type Set<K> = Map<K, ()>;

// The web module shares the search across entry layouts. Native staging inlines its comparator.
#[cfg_attr(target_arch = "wasm32", inline(never))]
#[cfg_attr(not(target_arch = "wasm32"), inline(always))]
fn search(
    mut end: usize,
    #[cfg(target_arch = "wasm32")] compare: &dyn Fn(usize) -> Ordering,
    #[cfg(not(target_arch = "wasm32"))] compare: &impl Fn(usize) -> Ordering,
) -> Result<usize, usize> {
    let mut start = 0;
    while start < end {
        let mid = start + (end - start) / 2;
        match compare(mid) {
            Ordering::Less => start = mid + 1,
            Ordering::Greater => end = mid,
            Ordering::Equal => return Ok(mid),
        }
    }
    Err(start)
}

impl<K, V> Map<K, V> {
    pub const fn new() -> Self {
        Self {
            first: Vec::new(),
            rest: VecDeque::new(),
            len: 0,
            #[cfg(test)]
            moved: 0,
            #[cfg(test)]
            leaf_moves: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn clear(&mut self) {
        self.first.clear();
        if self.first.capacity() > LEAF_CAP {
            self.first = Vec::new();
        }
        self.rest.clear();
        if self.rest.capacity() > 8 {
            self.rest = VecDeque::new();
        }
        self.len = 0;
    }

    fn leaf(&self, leaf: usize) -> &Leaf<K, V> {
        if leaf == 0 {
            &self.first
        } else {
            &self.rest[leaf - 1]
        }
    }

    fn leaf_mut(&mut self, leaf: usize) -> &mut Leaf<K, V> {
        if leaf == 0 {
            &mut self.first
        } else {
            &mut self.rest[leaf - 1]
        }
    }

    fn leaves(&self) -> impl DoubleEndedIterator<Item = &Leaf<K, V>> {
        std::iter::once(&self.first).chain(&self.rest)
    }

    pub fn first_key_value(&self) -> Option<(&K, &V)> {
        self.first.first().map(pair)
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&K, &V)> {
        self.leaves().flatten().map(pair)
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &K> {
        self.iter().map(|(key, _)| key)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> + ExactSizeIterator {
        Exact {
            items: self.iter().map(|(_, value)| value),
            len: self.len,
        }
    }

    fn trim_first(&mut self) {
        if self.first.is_empty() {
            if let Some(next) = self.rest.pop_front() {
                #[cfg(test)]
                {
                    self.leaf_moves += 1;
                }
                self.first = next;
            }
        }
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&K, &mut V) -> bool) {
        self.first.retain_mut(|(key, value)| keep(key, value));
        let mut len = self.first.len();
        self.rest.retain_mut(|leaf| {
            leaf.retain_mut(|(key, value)| keep(key, value));
            len += leaf.len();
            !leaf.is_empty()
        });
        self.len = len;
        self.trim_first();
    }

    fn search<Q: Ord + ?Sized>(&self, key: &Q) -> (usize, Result<usize, usize>)
    where
        K: Borrow<Q>,
    {
        let leaf = if self.rest.is_empty()
            || self
                .first
                .last()
                .is_some_and(|(last, _)| last.borrow() >= key)
        {
            0
        } else {
            let (Ok(leaf) | Err(leaf)) = search(self.rest.len(), &|i| {
                self.rest[i].last().unwrap().0.borrow().cmp(key)
            });
            1 + leaf.min(self.rest.len() - 1)
        };
        let entries = self.leaf(leaf);
        let found = search(entries.len(), &|index| entries[index].0.borrow().cmp(key));
        (leaf, found)
    }

    pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        let (leaf, found) = self.search(key);
        found.ok().map(|index| &self.leaf(leaf)[index].1)
    }

    pub fn get_mut<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        let (leaf, found) = self.search(key);
        found.ok().map(|index| &mut self.leaf_mut(leaf)[index].1)
    }

    pub fn contains<Q: Ord + ?Sized>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.search(key).1.is_ok()
    }

    fn remove_at(&mut self, leaf: usize, index: usize) -> (K, V) {
        #[cfg(test)]
        {
            self.moved += self.leaf(leaf).len() - index - 1;
        }
        let entries = self.leaf_mut(leaf);
        let entry = entries.remove(index);
        if entries.is_empty() && leaf != 0 {
            #[cfg(test)]
            {
                self.leaf_moves += (leaf - 1).min(self.rest.len() - leaf);
            }
            self.rest.remove(leaf - 1);
        }
        self.len -= 1;
        self.trim_first();
        entry
    }

    pub fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let (leaf, found) = self.search(key);
        found.ok().map(|index| self.remove_at(leaf, index).1)
    }

    fn bound<Q: Ord + ?Sized>(&self, bound: Bound<&Q>, end: bool) -> (usize, usize)
    where
        K: Borrow<Q>,
    {
        let (key, after) = match bound {
            Bound::Included(key) => (key, end),
            Bound::Excluded(key) => (key, !end),
            Bound::Unbounded if end => {
                let leaf = self.rest.len();
                return (leaf, self.leaf(leaf).len());
            }
            Bound::Unbounded => return (0, 0),
        };
        let (leaf, found) = self.search(key);
        let offset = match found {
            Ok(index) => index + usize::from(after),
            Err(index) => index,
        };
        (leaf, offset)
    }

    pub fn range<Q: Ord + ?Sized>(
        &self,
        (lo, hi): (Bound<&Q>, Bound<&Q>),
    ) -> impl DoubleEndedIterator<Item = (&K, &V)>
    where
        K: Borrow<Q>,
    {
        let (start, lo) = self.bound(lo, false);
        let (end, hi) = self.bound(hi, true);
        (start..=end).flat_map(move |leaf| {
            let leaf_entries = self.leaf(leaf);
            let from = if leaf == start { lo } else { 0 };
            let to = if leaf == end { hi } else { leaf_entries.len() };
            leaf_entries[from..to.max(from)].iter().map(pair)
        })
    }

    fn insert_at(&mut self, mut leaf: usize, mut index: usize, entry: (K, V)) -> &mut V {
        let len = self.leaf(leaf).len();
        if len >= LEAF_CAP {
            let split = if index == len { index } else { LEAF_CAP / 2 };
            #[cfg(test)]
            {
                self.moved += len - split;
                let leaves = self.rest.len();
                self.leaf_moves += leaf.min(leaves - leaf);
                if leaves == self.rest.capacity() {
                    self.leaf_moves += leaves;
                }
            }
            let right = self.leaf_mut(leaf).split_off(split);
            self.rest.insert(leaf, right);
            if index >= split {
                leaf += 1;
                index -= split;
            }
        }
        #[cfg(test)]
        {
            let entries = self.leaf(leaf);
            let growth = if entries.len() == entries.capacity() {
                entries.len()
            } else {
                0
            };
            self.moved += entries.len() - index + growth;
        }
        self.len += 1;
        let entries = self.leaf_mut(leaf);
        entries.insert(index, entry);
        &mut entries[index].1
    }

    pub fn get_or_try_insert<Q, E>(
        &mut self,
        key: &Q,
        entry: impl FnOnce() -> Result<(K, V), E>,
    ) -> Result<&mut V, E>
    where
        Q: Ord + ?Sized,
        K: Borrow<Q>,
    {
        let (leaf, found) = self.search(key);
        Ok(match found {
            Ok(index) => &mut self.leaf_mut(leaf)[index].1,
            Err(index) => self.insert_at(leaf, index, entry()?),
        })
    }
}

impl<K: Ord, V> Map<K, V> {
    fn insertion(&self, key: &K) -> (usize, Result<usize, usize>) {
        let leaf = self.rest.len();
        let last = self.leaf(leaf);
        if last.last().is_none_or(|(last, _)| last < key) {
            (leaf, Err(last.len()))
        } else {
            self.search(key)
        }
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        let (leaf, found) = self.insertion(&key);
        match found {
            Ok(index) => Some(std::mem::replace(&mut self.leaf_mut(leaf)[index].1, value)),
            Err(index) => {
                self.insert_at(leaf, index, (key, value));
                None
            }
        }
    }

    pub fn get_or_insert(&mut self, key: K, value: impl FnOnce() -> V) -> &mut V {
        let (leaf, found) = self.insertion(&key);
        match found {
            Ok(index) => &mut self.leaf_mut(leaf)[index].1,
            Err(index) => self.insert_at(leaf, index, (key, value())),
        }
    }
}

impl<K> Set<K> {
    pub fn pop_first(&mut self) -> Option<K> {
        (!self.is_empty()).then(|| self.remove_at(0, 0).0)
    }
}

impl<K: Ord> Set<K> {
    pub fn add(&mut self, key: K) -> bool {
        self.insert(key, ()).is_none()
    }
}

fn pair<K, V>((key, value): &(K, V)) -> (&K, &V) {
    (key, value)
}

struct Exact<I> {
    items: I,
    len: usize,
}

impl<I: Iterator> Iterator for Exact<I> {
    type Item = I::Item;

    fn next(&mut self) -> Option<Self::Item> {
        self.items.next().inspect(|_| self.len -= 1)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<I: DoubleEndedIterator> DoubleEndedIterator for Exact<I> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.items.next_back().inspect(|_| self.len -= 1)
    }
}

impl<I: Iterator> ExactSizeIterator for Exact<I> {}

impl<K: PartialEq, V: PartialEq> PartialEq for Map<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}

impl<K, V> Default for Map<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Borrow<Q>, V, Q: Ord + ?Sized> Index<&Q> for Map<K, V> {
    type Output = V;

    fn index(&self, key: &Q) -> &V {
        self.get(key).unwrap()
    }
}

impl<K, V> IntoIterator for Map<K, V> {
    type Item = (K, V);
    type IntoIter = std::iter::Chain<
        std::vec::IntoIter<Self::Item>,
        std::iter::Flatten<std::collections::vec_deque::IntoIter<Leaf<K, V>>>,
    >;

    fn into_iter(self) -> Self::IntoIter {
        self.first
            .into_iter()
            .chain(self.rest.into_iter().flatten())
    }
}

impl<K: Ord, V> Extend<(K, V)> for Map<K, V> {
    fn extend<T: IntoIterator<Item = (K, V)>>(&mut self, entries: T) {
        for (key, value) in entries {
            self.insert(key, value);
        }
    }
}

impl<K: Ord, V> FromIterator<(K, V)> for Map<K, V> {
    fn from_iter<T: IntoIterator<Item = (K, V)>>(entries: T) -> Self {
        let mut map = Self::new();
        map.extend(entries);
        map
    }
}

impl<K: Ord> FromIterator<K> for Set<K> {
    fn from_iter<T: IntoIterator<Item = K>>(keys: T) -> Self {
        keys.into_iter().map(|key| (key, ())).collect()
    }
}

impl<K: Ord, V, const N: usize> From<[(K, V); N]> for Map<K, V> {
    fn from(entries: [(K, V); N]) -> Self {
        entries.into_iter().collect()
    }
}

#[cfg(test)]
#[path = "ordered_tests.rs"]
mod tests;
