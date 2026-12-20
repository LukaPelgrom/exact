//! A child's position in its parent's source order. The first child of each group
//! holds the group's absolute position. The others hold offsets from that child.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::ops::Range;

const GROUP: usize = 128;

#[derive(Clone, Copy, Default)]
pub(super) struct Ordinal {
    /// The absolute position for an anchor, or its tree slot for a follower.
    at: u32,
    length: u8,
    offset: u8,
}

enum BitmapOperation {
    Insert(usize, bool),
    Remove(usize, usize),
    Move(usize, usize),
}

impl SimpleTree {
    #[inline]
    pub fn child_index(&self, child: NodeKey) -> Option<usize> {
        let row = self.node(child);
        row.parent?;
        let anchor = self.anchor(&row.ordinal);
        Some(anchor.at as usize + usize::from(row.ordinal.offset))
    }

    #[inline]
    fn anchor<'a>(&'a self, position: &'a Ordinal) -> &'a Ordinal {
        if position.length != 0 {
            return position;
        }
        // A group's anchor belongs to the same parent and is replaced before
        // its slot can be reused.
        &self.slots[position.at as usize]
            .1
            .as_deref()
            .unwrap()
            .ordinal
    }

    fn group(&self, child: NodeKey) -> Range<usize> {
        let first = self.anchor(&self.node(child).ordinal);
        let start = first.at as usize;
        start..start + usize::from(first.length)
    }

    fn number_group(&mut self, parent: NodeKey, range: Range<usize>) {
        let Some(&first) = self
            .children(parent)
            .get(range.start)
            .filter(|_| !range.is_empty())
        else {
            return;
        };
        #[cfg(test)]
        {
            self.ordinal_writes += range.len();
        }
        self.node_mut(first).ordinal = Ordinal {
            at: range.start as u32,
            length: range.len() as u8,
            offset: 0,
        };
        for (offset, i) in range.enumerate().skip(1) {
            let child = self.children(parent)[i];
            self.node_mut(child).ordinal = Ordinal {
                at: first.index,
                length: 0,
                offset: offset as u8,
            };
        }
    }

    #[inline(never)]
    fn split_group(&mut self, parent: NodeKey, start: usize, end: usize) {
        if end - start > GROUP {
            let split = start + (end - start) / 2;
            self.number_group(parent, start..split);
            self.number_group(parent, split..end);
        } else {
            self.number_group(parent, start..end);
        }
    }

    fn shift_groups(&mut self, parent: NodeKey, mut at: usize, end: usize) {
        while at < end {
            let first = self.children(parent)[at];
            let ordinal = &mut self.node_mut(first).ordinal;
            debug_assert_ne!(ordinal.length, 0);
            ordinal.at = at as u32;
            at += usize::from(ordinal.length);
            #[cfg(test)]
            {
                self.ordinal_writes += 1;
            }
        }
    }

    fn shift_offsets(&mut self, parent: NodeKey, group_start: usize, displaced: Range<usize>) {
        #[cfg(test)]
        {
            self.ordinal_writes += displaced.len();
        }
        for i in displaced {
            let child = self.children(parent)[i];
            self.node_mut(child).ordinal.offset = (i - group_start) as u8;
        }
    }

    fn extend_group(&mut self, parent: NodeKey, start: usize, at: usize, child: NodeKey) {
        let anchor = self.children(parent)[start];
        self.node_mut(anchor).ordinal.length += 1;
        self.node_mut(child).ordinal = Ordinal {
            at: anchor.index,
            length: 0,
            offset: (at - start) as u8,
        };
        #[cfg(test)]
        {
            // Count the new position. The anchor's absolute position stays put.
            self.ordinal_writes += 1;
        }
    }

    pub(super) fn append_child(&mut self, parent: NodeKey, child: NodeKey) {
        let refused = self.unsupported_boxes(child) != 0;
        if refused || self.node(parent).refusing_children.count() != 0 {
            let end = self.children(parent).len();
            self.edit_refusal_flags(parent, |flags| flags.set(end, refused));
        }
        self.append_order(parent, child);
    }

    fn append_order(&mut self, parent: NodeKey, child: NodeKey) {
        let list = self.children(parent);
        let end = list.len();
        let tail = list.last().map(|&last| self.group(last));
        self.node_mut(parent).children.push(child);
        if let Some(tail) = tail.filter(|group| group.len() < GROUP) {
            self.extend_group(parent, tail.start, end, child);
        } else {
            self.number_group(parent, end..end + 1);
        }
    }

    #[inline(never)]
    pub(super) fn detach_at(
        &mut self,
        parent: NodeKey,
        child: NodeKey,
        undo: Option<&mut AncestorUndo>,
    ) {
        let i = self.child_index(child).unwrap();
        let group = self.group(child);
        let end = self.children(parent).len();
        let next = if group.len() <= GROUP / 2 && group.end < end {
            Some(self.group(self.children(parent)[group.end]))
        } else {
            None
        };
        self.edit_bitmap(parent, BitmapOperation::Remove(i, end - 1), undo);
        let removed = self.node_mut(parent).children.remove(i);
        debug_assert_eq!(removed, child);
        let stop = next.as_ref().map_or(group.end, |next| next.end) - 1;
        if i != group.start && next.is_none() {
            let anchor = self.children(parent)[group.start];
            self.node_mut(anchor).ordinal.length -= 1;
            #[cfg(test)]
            {
                self.ordinal_writes += 1;
            }
            self.shift_offsets(parent, group.start, i..stop);
        } else {
            self.split_group(parent, group.start, stop);
        }
        self.shift_groups(parent, stop, end - 1);
    }

    #[inline(never)]
    pub(super) fn insert_at(
        &mut self,
        parent: NodeKey,
        i: usize,
        child: NodeKey,
        undo: Option<&mut AncestorUndo>,
    ) {
        let end = self.children(parent).len();
        let refused = self.unsupported_boxes(child) != 0;
        self.edit_bitmap(parent, BitmapOperation::Insert(i, refused), undo);
        if i == end {
            self.append_order(parent, child);
            return;
        }
        let group = self.group(self.children(parent)[i]);
        self.node_mut(parent).children.insert(i, child);
        if i != group.start && group.len() < GROUP {
            self.extend_group(parent, group.start, i, child);
            self.shift_offsets(parent, group.start, i + 1..group.end + 1);
        } else {
            self.split_group(parent, group.start, group.end + 1);
        }
        self.shift_groups(parent, group.end + 1, end + 1);
    }

    #[inline(never)]
    pub(super) fn move_at(
        &mut self,
        parent: NodeKey,
        child: NodeKey,
        to: usize,
        undo: Option<&mut AncestorUndo>,
    ) {
        let from = self.child_index(child).unwrap();
        if from == to {
            return;
        }
        let source = self.group(child);
        let target = self.group(self.children(parent)[to]);
        let (start, end) = (from.min(to), from.max(to) + 1);
        self.edit_bitmap(parent, BitmapOperation::Move(from, to), undo);
        let items = &mut self.node_mut(parent).children[start..end];
        if from < to {
            items.rotate_left(1);
        } else {
            items.rotate_right(1);
        }
        if source == target {
            if start == source.start {
                self.number_group(parent, source);
            } else {
                self.shift_offsets(parent, source.start, start..end);
            }
            return;
        }
        let (first, last, delta) = if from < to {
            (source, target, -1)
        } else {
            (target, source, 1)
        };
        self.finish_move(parent, first, last, delta);
    }

    #[inline(never)]
    fn edit_bitmap(
        &mut self,
        parent: NodeKey,
        operation: BitmapOperation,
        undo: Option<&mut AncestorUndo>,
    ) {
        let node = self.node(parent);
        let flags = &node.refusing_children;
        let mut edit = match operation {
            BitmapOperation::Insert(index, refused) if index == node.children.len() => {
                admission::BitmapEdit::setting(index, refused)
            }
            BitmapOperation::Insert(index, refused) => flags.inserting(index, refused),
            BitmapOperation::Remove(index, remaining) => flags.removing(index, remaining),
            BitmapOperation::Move(from, to) => flags.rotating(from, to),
        };
        if edit.is_empty() {
            return;
        }
        if let Some(undo) = undo {
            undo.bitmap = Some((parent, edit));
        } else {
            let mut left = usize::MAX;
            self.advance_bitmap(parent, &mut edit, &mut left);
        }
    }

    fn finish_move(
        &mut self,
        parent: NodeKey,
        first: Range<usize>,
        last: Range<usize>,
        delta: isize,
    ) {
        let shifted_first = first.end.saturating_add_signed(delta);
        let shifted_last = last.start.saturating_add_signed(delta);
        if first.end == last.start
            && (shifted_first - first.start < GROUP / 2 || last.end - shifted_last < GROUP / 2)
        {
            self.split_group(parent, first.start, last.end);
            return;
        }
        self.split_group(parent, first.start, shifted_first);
        self.shift_groups(parent, shifted_first, shifted_last);
        self.split_group(parent, shifted_last, last.end);
        // A move may shrink a boundary below the minimum. Join its nearest
        // group inside the moved interval before another edit can shrink it.
        if shifted_first - first.start < GROUP / 2 && shifted_first < shifted_last {
            let next = self.group(self.children(parent)[shifted_first]);
            self.split_group(parent, first.start, next.end);
        }
        if last.end - shifted_last < GROUP / 2 && shifted_first < shifted_last {
            let previous = self.group(self.children(parent)[shifted_last - 1]);
            self.split_group(parent, previous.start, last.end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_move_and_tail_removal_only_write_changed_ordinals() {
        for size in [128, 16] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, BoxStyle::default());
            let mut children: Vec<_> = (0..size)
                .map(|_| tree.insert(Some(root), BoxStyle::default()))
                .collect();
            let start = std::time::Instant::now();
            let before = tree.ordinal_writes;
            tree.reparent(children[1], root, 2);
            let moved = tree.ordinal_writes - before;
            children.swap(1, 2);
            assert_eq!(tree.children(root), children);
            assert!(children
                .iter()
                .enumerate()
                .all(|(i, &child)| tree.child_index(child) == Some(i)));

            let before = tree.ordinal_writes;
            tree.remove_one_local(children.pop().unwrap(), &mut Vec::new());
            let removed = tree.ordinal_writes - before;
            assert_eq!(
                (moved, removed),
                (2, 1),
                "{size} children: move and tail removal"
            );
            assert_eq!(tree.children(root), children);
            assert!(children
                .iter()
                .enumerate()
                .all(|(i, &child)| tree.child_index(child) == Some(i)));
            assert_eq!(tree.group(children[0]), 0..size - 1);

            let child = tree.insert(None, BoxStyle::default());
            let at = children.len() - 1;
            let before = tree.ordinal_writes;
            tree.reparent(child, root, at);
            let inserted = tree.ordinal_writes - before;
            assert_eq!(
                inserted, 2,
                "{size} children: insertion before the last child"
            );
            children.insert(at, child);
            assert_eq!(tree.children(root), children);
            assert_eq!(tree.group(child), 0..size);
            assert!(children
                .iter()
                .enumerate()
                .all(|(i, &child)| tree.child_index(child) == Some(i)));
            println!(
                "{size} children: {moved} move writes, {removed} tail writes and {inserted} insertion writes in {:?}",
                start.elapsed()
            );
        }
    }

    #[test]
    fn deleting_first_child_renumbers_groups_and_the_rewritten_boundary() {
        for size in [8_192, 65_536] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, BoxStyle::default());
            let children: Vec<_> = (0..size)
                .map(|_| tree.insert(Some(root), BoxStyle::default()))
                .collect();
            let start = std::time::Instant::now();
            let before = tree.ordinal_writes;
            tree.remove_one_local(children[0], &mut Vec::new());
            let writes = tree.ordinal_writes - before;
            assert!(
                writes <= 2 * GROUP + size / (GROUP / 2),
                "{writes} ordinal writes for {size} children"
            );
            assert_eq!(tree.children(root), &children[1..]);
            assert!(children[1..]
                .iter()
                .enumerate()
                .all(|(i, &child)| tree.child_index(child) == Some(i)));
            println!(
                "{size} children, {writes} ordinal writes in {:?}",
                start.elapsed()
            );
        }
    }
}
