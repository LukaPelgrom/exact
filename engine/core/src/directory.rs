//! Sparse integer directory. Nibbles decrease along a path, bounding lookup by at most
//! sixteen steps (four for dense tables up to 65,536 slots). A retained root copies only
//! the path being written.
use alloc::{boxed::Box, rc::Rc, vec, vec::Vec};

#[derive(Clone)]
enum Node<T> {
    Entry(u64, T),
    /// A zero-sized value needs no allocation. Boxing it keeps this variant
    /// from widening every node when the directory holds larger values.
    Bits(u64, u64, Box<T>),
    /// Small values without destructors share a leaf in ascending key order.
    Leaf(u64, u16, Vec<T>),
    Branch {
        /// Bit shift of the branched nibble (`6 + 4*k` for bitmap leaves, `4*k` otherwise).
        shift: u8,
        /// Common bits strictly above this branch's nibble.
        prefix: u64,
        /// Occupied nibbles in `0..16`.
        mask: u16,
        /// Present children in ascending nibble order.
        children: Vec<Rc<Node<T>>>,
    },
}

pub struct Directory<T>(Option<Rc<Node<T>>>);

impl<T> Clone for Directory<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Default for Directory<T> {
    fn default() -> Self {
        Self(None)
    }
}

const fn use_bitmap<T>() -> bool {
    core::mem::size_of::<T>() == 0 && !core::mem::needs_drop::<T>()
}
const fn pack_leaf<T>() -> bool {
    let size = core::mem::size_of::<T>();
    !core::mem::needs_drop::<T>() && size > 0 && size <= 32
}
const fn base_shift<T>() -> u8 {
    if use_bitmap::<T>() {
        6
    } else {
        0
    }
}
const fn bits_prefix(key: u64) -> u64 {
    key & !63
}
const fn leaf_prefix(key: u64) -> u64 {
    key & !15
}
fn single_node<T>(key: u64, value: T) -> Rc<Node<T>> {
    if use_bitmap::<T>() {
        Rc::new(Node::Bits(
            bits_prefix(key),
            1u64 << (key & 63),
            Box::new(value),
        ))
    } else {
        Rc::new(Node::Entry(key, value))
    }
}
fn shrink_sparse<X>(v: &mut Vec<X>) {
    if v.capacity() > 4 && v.len() * 2 <= v.capacity() {
        v.shrink_to_fit();
    }
}
fn entry_val_mut<T: Clone>(node: &mut Rc<Node<T>>) -> &mut T {
    match Rc::make_mut(node) {
        Node::Entry(_, value) => value,
        Node::Bits(_, _, value) => value,
        _ => unreachable!(),
    }
}
#[inline]
fn branch_mut<T: Clone>(node: &mut Rc<Node<T>>) -> (&mut u16, &mut Vec<Rc<Node<T>>>) {
    let Node::Branch { mask, children, .. } = Rc::make_mut(node) else {
        unreachable!()
    };
    (mask, children)
}
#[inline]
fn leaf_mut<T: Clone>(node: &mut Rc<Node<T>>) -> (&mut u16, &mut Vec<T>) {
    let Node::Leaf(_, mask, values) = Rc::make_mut(node) else {
        unreachable!()
    };
    (mask, values)
}

impl<T> Directory<T> {
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub(crate) async fn drop_async(self) {
        self.drop_with_async(async |_| {}).await;
    }

    pub(crate) async fn drop_with_async<F>(mut self, mut drop_val: F)
    where
        F: AsyncFnMut(T),
    {
        let Some(root) = self.0.take() else {
            return;
        };
        let mut stack = vec![root];
        let mut dropped = 0usize;
        while let Some(node) = stack.pop() {
            if let Ok(node) = Rc::try_unwrap(node) {
                match node {
                    Node::Bits(_, _, val) => drop_val(*val).await,
                    Node::Entry(_, val) => drop_val(val).await,
                    Node::Leaf(_, _, values) => {
                        for val in values {
                            drop_val(val).await;
                            dropped += 1;
                            if dropped % 16 == 0 {
                                crate::stepped::yield_checkpoint().await;
                            }
                        }
                        continue;
                    }
                    Node::Branch { children, .. } => stack.extend(children),
                }
                dropped += 1;
                if dropped % 16 == 0 {
                    crate::stepped::yield_checkpoint().await;
                }
            }
        }
    }
}

#[inline]
fn nibble(key: u64, shift: u8) -> u32 {
    ((key >> shift) & 0xf) as u32
}
#[inline]
fn prefix_of(key: u64, shift: u8) -> u64 {
    if shift >= 60 {
        0
    } else {
        key & (!0u64 << (shift + 4))
    }
}
fn diff_shift<T>(a: u64, b: u64) -> u8 {
    debug_assert_ne!(a, b);
    let base = base_shift::<T>();
    let bit = (63 - (a ^ b).leading_zeros()) as u8;
    debug_assert!(bit >= base);
    base + ((bit - base) / 4) * 4
}
#[inline]
fn child_index(mask: u16, bit: u16) -> usize {
    (mask & (bit - 1)).count_ones() as usize
}

fn fork<T>(shift: u8, a_key: u64, a: Rc<Node<T>>, b_key: u64, b: Rc<Node<T>>) -> Rc<Node<T>> {
    let (na, nb) = (nibble(a_key, shift), nibble(b_key, shift));
    debug_assert_ne!(na, nb);
    let mask = (1u16 << na) | (1u16 << nb);
    let children = if na < nb { vec![a, b] } else { vec![b, a] };
    Rc::new(Node::Branch {
        shift,
        prefix: prefix_of(a_key, shift),
        mask,
        children,
    })
}

fn get_in<T>(mut node: &Node<T>, key: u64) -> Option<(&Node<T>, &T)> {
    loop {
        match node {
            Node::Entry(k, v) => return (*k == key).then_some((node, v)),
            Node::Bits(prefix, mask, unit) => {
                return (bits_prefix(key) == *prefix && (*mask & (1u64 << (key & 63))) != 0)
                    .then_some((node, unit));
            }
            Node::Leaf(prefix, mask, values) => {
                let bit = 1u16 << (key & 15);
                return (leaf_prefix(key) == *prefix && *mask & bit != 0)
                    .then(|| (node, &values[child_index(*mask, bit)]));
            }
            Node::Branch {
                shift,
                prefix,
                mask,
                children,
            } => {
                let bit = 1u16 << nibble(key, *shift);
                if prefix_of(key, *shift) != *prefix || *mask & bit == 0 {
                    return None;
                }
                node = &children[child_index(*mask, bit)];
            }
        }
    }
}

enum ActiveLeaf<'a, T> {
    Bits(u64, u64, &'a T),
    Leaf(u64, u16, &'a [T], usize),
}

impl<T> Directory<T> {
    pub fn iter(&self) -> impl Iterator<Item = (u64, &T)> {
        let mut root = self.0.as_deref();
        let mut stack: [&[Rc<Node<T>>]; 16] = [&[]; 16];
        let mut depth = 0usize;
        let mut active: Option<ActiveLeaf<'_, T>> = None;
        core::iter::from_fn(move || loop {
            if let Some(leaf) = &mut active {
                match leaf {
                    ActiveLeaf::Bits(prefix, rem, unit) if *rem != 0 => {
                        let bit = rem.trailing_zeros();
                        *rem &= *rem - 1;
                        return Some((*prefix | u64::from(bit), *unit));
                    }
                    ActiveLeaf::Leaf(prefix, rem, values, idx) if *rem != 0 => {
                        let bit = rem.trailing_zeros();
                        *rem &= *rem - 1;
                        let v = &values[*idx];
                        *idx += 1;
                        return Some((*prefix | u64::from(bit), v));
                    }
                    _ => active = None,
                }
            }
            let next = if let Some(node) = root.take() {
                node
            } else {
                loop {
                    if depth == 0 {
                        return None;
                    }
                    if let Some((child, rest)) = stack[depth - 1].split_first() {
                        stack[depth - 1] = rest;
                        break child.as_ref();
                    }
                    depth -= 1;
                }
            };
            match next {
                Node::Entry(k, value) => return Some((*k, value)),
                Node::Bits(prefix, mask, unit) => {
                    active = Some(ActiveLeaf::Bits(*prefix, *mask, unit));
                }
                Node::Leaf(prefix, mask, values) => {
                    active = Some(ActiveLeaf::Leaf(*prefix, *mask, values, 0));
                }
                Node::Branch { children, .. } => {
                    stack[depth] = children;
                    depth += 1;
                }
            }
        })
    }

    pub fn get(&self, key: u64) -> Option<&T> {
        get_in(self.0.as_deref()?, key).map(|(_, value)| value)
    }

    /// Whether both snapshots keep this key in the same allocation.
    /// Zero-sized values have no distinct address of their own.
    pub fn shares_leaf(&self, other: &Self, key: u64) -> bool {
        fn leaf<T>(dir: &Directory<T>, key: u64) -> Option<&Node<T>> {
            get_in(dir.0.as_deref()?, key).map(|(node, _)| node)
        }
        matches!((leaf(self, key), leaf(other, key)), (Some(a), Some(b)) if core::ptr::eq(a, b))
    }
}

fn make_leaf<T: Clone>(
    old_key: u64,
    old_node: &Rc<Node<T>>,
    new_key: u64,
    new_value: T,
) -> (Rc<Node<T>>, usize) {
    let Node::Entry(_, old_val) = old_node.as_ref() else {
        unreachable!()
    };
    let (na, nb) = ((old_key & 15) as u32, (new_key & 15) as u32);
    let mask = (1u16 << na) | (1u16 << nb);
    let (values, new_idx) = if na < nb {
        (vec![old_val.clone(), new_value], 1)
    } else {
        (vec![new_value, old_val.clone()], 0)
    };
    (
        Rc::new(Node::Leaf(leaf_prefix(new_key), mask, values)),
        new_idx,
    )
}

fn upsert_in<T: Clone, E, const REPLACE: bool>(
    mut node: &mut Rc<Node<T>>,
    key: u64,
    make: impl FnOnce() -> Result<T, E>,
) -> Result<&mut T, E> {
    loop {
        let (other, shift) = match node.as_ref() {
            Node::Entry(k, _) if *k == key => {
                if REPLACE {
                    let val = make()?;
                    if Rc::strong_count(node) > 1 {
                        *node = Rc::new(Node::Entry(key, val));
                    } else {
                        *entry_val_mut(node) = val;
                    }
                }
                return Ok(entry_val_mut(node));
            }
            Node::Entry(k, _) => (*k, diff_shift::<T>(*k, key)),
            Node::Bits(prefix, mask, _) if bits_prefix(key) == *prefix => {
                let bit = 1u64 << (key & 63);
                if *mask & bit == 0 {
                    let _ = make()?;
                    let Node::Bits(_, mask, unit) = Rc::make_mut(node) else {
                        unreachable!()
                    };
                    *mask |= bit;
                    return Ok(unit);
                }
                return Ok(entry_val_mut(node));
            }
            Node::Bits(prefix, ..) => (*prefix, diff_shift::<T>(*prefix, bits_prefix(key))),
            Node::Leaf(prefix, mask, _) if leaf_prefix(key) == *prefix => {
                let bit = 1u16 << (key & 15);
                let idx = child_index(*mask, bit);
                let absent = *mask & bit == 0;
                let val = (absent || REPLACE).then(make).transpose()?;
                let (mask, values) = leaf_mut(node);
                if let Some(val) = val {
                    if absent {
                        *mask |= bit;
                        values.insert(idx, val);
                    } else {
                        values[idx] = val;
                    }
                }
                return Ok(&mut values[idx]);
            }
            Node::Leaf(prefix, ..) => (*prefix, diff_shift::<T>(*prefix, leaf_prefix(key))),
            Node::Branch { shift, prefix, .. } if prefix_of(key, *shift) != *prefix => {
                (*prefix, diff_shift::<T>(*prefix, prefix_of(key, *shift)))
            }
            Node::Branch { shift, mask, .. } => {
                let bit = 1u16 << nibble(key, *shift);
                let idx = child_index(*mask, bit);
                if *mask & bit == 0 {
                    let val = make()?;
                    let (mask, children) = branch_mut(node);
                    children.insert(idx, single_node(key, val));
                    *mask |= bit;
                    return Ok(entry_val_mut(&mut children[idx]));
                }
                node = &mut branch_mut(node).1[idx];
                continue;
            }
        };
        let val = make()?;
        if pack_leaf::<T>() && shift == 0 && matches!(node.as_ref(), Node::Entry(..)) {
            let (leaf, idx) = make_leaf(other, node, key, val);
            *node = leaf;
            return Ok(&mut leaf_mut(node).1[idx]);
        }
        *node = fork(shift, other, node.clone(), key, single_node(key, val));
        let index = usize::from(nibble(other, shift) < nibble(key, shift));
        return Ok(entry_val_mut(&mut branch_mut(node).1[index]));
    }
}

fn put_in<T: Clone>(node: &mut Rc<Node<T>>, key: u64, value: T) {
    if use_bitmap::<T>() && Rc::strong_count(node) > 1 && get_in(node, key).is_some() {
        return;
    }
    let Ok(_) = upsert_in::<T, core::convert::Infallible, true>(node, key, || Ok(value));
}

impl<T: Clone> Directory<T> {
    pub fn get_mut(&mut self, key: u64) -> Option<&mut T> {
        let mut node = self.0.as_mut()?;
        let mut checked = false;
        loop {
            match node.as_ref() {
                Node::Entry(k, _) => return (*k == key).then(|| entry_val_mut(node)),
                Node::Bits(prefix, mask, _) => {
                    return (bits_prefix(key) == *prefix && (*mask & (1u64 << (key & 63))) != 0)
                        .then(|| entry_val_mut(node));
                }
                Node::Leaf(prefix, mask, _) => {
                    let bit = 1u16 << (key & 15);
                    if leaf_prefix(key) != *prefix || *mask & bit == 0 {
                        return None;
                    }
                    let idx = child_index(*mask, bit);
                    return Some(&mut leaf_mut(node).1[idx]);
                }
                Node::Branch {
                    shift,
                    prefix,
                    mask,
                    children,
                } => {
                    let bit = 1u16 << nibble(key, *shift);
                    if prefix_of(key, *shift) != *prefix || *mask & bit == 0 {
                        return None;
                    }
                    let idx = child_index(*mask, bit);
                    if !checked && Rc::strong_count(node) > 1 {
                        get_in(&children[idx], key)?;
                        checked = true;
                    }
                    node = &mut branch_mut(node).1[idx];
                }
            }
        }
    }

    pub(crate) fn get_or_insert_with<E>(
        &mut self,
        key: u64,
        make: impl FnOnce() -> Result<T, E>,
    ) -> Result<&mut T, E> {
        match &mut self.0 {
            slot @ None => Ok(entry_val_mut(slot.insert(single_node(key, make()?)))),
            Some(node) => upsert_in::<T, E, false>(node, key, make),
        }
    }

    pub fn put(&mut self, key: u64, value: T) {
        match &mut self.0 {
            Some(node) => put_in(node, key, value),
            None => self.0 = Some(single_node(key, value)),
        }
    }

    /// Keep the prepared entries and splice in disjoint subtrees as a unit.
    pub(crate) fn overlay(&mut self, incoming: Self) {
        fn path<T>(node: &Node<T>) -> (u64, Option<u8>) {
            match node {
                Node::Entry(key, _) | Node::Bits(key, ..) => (*key, None),
                Node::Leaf(prefix, ..) => (*prefix, Some(0)),
                Node::Branch { prefix, shift, .. } => (*prefix, Some(*shift)),
            }
        }
        fn leaf_demote<T: Clone>(
            prefix: u64,
            mask: u16,
            values: &[T],
            extra_key: u64,
            extra: &Rc<Node<T>>,
        ) -> Rc<Node<T>> {
            let (extra_nib, extra_bit) = ((extra_key & 15) as u32, 1u16 << (extra_key & 15));
            let out_mask = mask | extra_bit;
            let (mut rem, mut vi) = (out_mask, 0usize);
            let mut children = Vec::with_capacity(out_mask.count_ones() as usize);
            while rem != 0 {
                let b = rem.trailing_zeros();
                rem &= rem - 1;
                if b == extra_nib {
                    children.push(extra.clone());
                    vi += usize::from(mask & extra_bit != 0);
                } else {
                    children.push(Rc::new(Node::Entry(
                        prefix | u64::from(b),
                        values[vi].clone(),
                    )));
                    vi += 1;
                }
            }
            Rc::new(Node::Branch {
                shift: 0,
                prefix,
                mask: out_mask,
                children,
            })
        }
        fn merge<T: Clone>(held: &mut Rc<Node<T>>, new: &Rc<Node<T>>) {
            if Rc::ptr_eq(held, new) {
                return;
            }
            let ((a, level), (b, next)) = (path(held), path(new));
            if a != b {
                let split = diff_shift::<T>(a, b);
                if Some(split) > level.max(next) {
                    *held = fork(split, a, held.clone(), b, new.clone());
                    return;
                }
            }
            if level > next {
                match (held.as_ref(), new.as_ref()) {
                    (Node::Branch { shift, .. }, _) => {
                        let bit = 1u16 << nibble(b, *shift);
                        let (mask, children) = branch_mut(held);
                        let idx = child_index(*mask, bit);
                        if *mask & bit == 0 {
                            *mask |= bit;
                            children.insert(idx, new.clone());
                        } else {
                            merge(&mut children[idx], new);
                        }
                        return;
                    }
                    (Node::Leaf(prefix, mask, values), Node::Entry(k, _)) => {
                        *held = leaf_demote(*prefix, *mask, values, *k, new);
                        return;
                    }
                    _ => {}
                }
            }
            if let Node::Branch { children, .. } = new.as_ref() {
                for child in children {
                    merge(held, child);
                }
                return;
            }
            match (held.as_ref(), new.as_ref()) {
                (Node::Bits(_, hm, _), Node::Bits(_, nm, _)) if *hm & !*nm != 0 => {
                    let Node::Bits(_, mask, _) = Rc::make_mut(held) else {
                        unreachable!()
                    };
                    *mask |= *nm;
                }
                (held_node, Node::Leaf(prefix, nm, values)) => {
                    let covered = match held_node {
                        Node::Entry(hk, _) => *nm & (1u16 << (*hk & 15)) != 0,
                        Node::Leaf(_, hm, _) | Node::Branch { mask: hm, .. } => *hm & !*nm == 0,
                        Node::Bits(..) => false,
                    };
                    if covered {
                        *held = new.clone();
                    } else if let Node::Leaf(hp, hm, hvals) = held_node {
                        let out_mask = *hm | *nm;
                        let mut merged = Vec::with_capacity(out_mask.count_ones() as usize);
                        let (mut rem, mut hi, mut ni) = (out_mask, 0usize, 0usize);
                        while rem != 0 {
                            let bit = 1u16 << rem.trailing_zeros();
                            rem &= rem - 1;
                            let v = if *nm & bit != 0 {
                                ni += 1;
                                &values[ni - 1]
                            } else {
                                &hvals[hi]
                            };
                            hi += usize::from(*hm & bit != 0);
                            merged.push(v.clone());
                        }
                        *held = Rc::new(Node::Leaf(*hp, out_mask, merged));
                    } else {
                        let mut rem = *nm;
                        for v in values {
                            let b = rem.trailing_zeros();
                            rem &= rem - 1;
                            put_in(held, *prefix | u64::from(b), v.clone());
                        }
                    }
                }
                _ => *held = new.clone(),
            }
        }

        if let Some(root) = incoming.0 {
            match &mut self.0 {
                Some(held) => merge(held, &root),
                None => self.0 = Some(root),
            }
        }
    }

    pub fn remove(&mut self, key: u64) {
        fn erase<T: Clone>(node: &mut Rc<Node<T>>, key: u64) -> bool {
            match node.as_ref() {
                Node::Entry(k, _) => *k == key,
                Node::Bits(prefix, mask, _) => {
                    let bit = 1u64 << (key & 63);
                    if bits_prefix(key) != *prefix || *mask & bit == 0 {
                        return false;
                    }
                    if *mask == bit {
                        return true;
                    }
                    let Node::Bits(_, mask, _) = Rc::make_mut(node) else {
                        unreachable!()
                    };
                    *mask &= !bit;
                    false
                }
                Node::Leaf(prefix, mask, _) => {
                    let (prefix, bit) = (*prefix, 1u16 << (key & 15));
                    if leaf_prefix(key) != prefix || *mask & bit == 0 {
                        return false;
                    }
                    let idx = child_index(*mask, bit);
                    let leaf = Rc::make_mut(node);
                    let Node::Leaf(_, mask, values) = leaf else {
                        unreachable!()
                    };
                    *mask &= !bit;
                    values.remove(idx);
                    if values.len() == 1 {
                        let rem_key = prefix | u64::from(mask.trailing_zeros());
                        *leaf = Node::Entry(rem_key, values.pop().unwrap());
                    } else {
                        shrink_sparse(values);
                    }
                    false
                }
                Node::Branch {
                    shift,
                    prefix,
                    mask,
                    children,
                } => {
                    let bit = 1u16 << nibble(key, *shift);
                    if prefix_of(key, *shift) != *prefix || *mask & bit == 0 {
                        return false;
                    }
                    let idx = child_index(*mask, bit);
                    if Rc::strong_count(node) > 1 && get_in(&children[idx], key).is_none() {
                        return false;
                    }
                    let (mask, children) = branch_mut(node);
                    if erase(&mut children[idx], key) {
                        *mask &= !bit;
                        children.remove(idx);
                        if children.len() == 1 {
                            *node = children.pop().unwrap();
                        } else {
                            shrink_sparse(children);
                        }
                    }
                    false
                }
            }
        }
        if self.0.as_mut().is_some_and(|n| erase(n, key)) {
            self.0 = None;
        }
    }
}

#[cfg(test)]
#[path = "directory_tests.rs"]
mod tests;
