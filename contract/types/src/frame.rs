//! One frame of a [`Scope`](crate::Scope): the names it binds, in order.
use crate::{Ref, Ty};

const EMPTY_SLOT: u32 = u32::MAX;

/// Open-addressed index into `Frame::names`, storing only `u32` positions so
/// building or cloning the index never duplicates any name `String`.
#[derive(Debug, Clone)]
struct NameIndex {
    slots: Box<[u32]>,
}

#[inline]
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

impl NameIndex {
    fn build(names: &[(String, Ref, Ty)]) -> Self {
        let capacity = (names.len() * 2).next_power_of_two();
        let mut index = Self {
            slots: vec![EMPTY_SLOT; capacity].into_boxed_slice(),
        };
        for pos in 0..names.len() {
            index.insert_if_absent(names, pos);
        }
        index
    }

    /// Return the first binding or the empty slot where it belongs.
    #[inline]
    fn slot(&self, names: &[(String, Ref, Ty)], name: &str) -> usize {
        let mask = self.slots.len() - 1;
        let mut slot = (fnv1a(name.as_bytes()) as usize) & mask;
        loop {
            let entry = self.slots[slot];
            if entry == EMPTY_SLOT || names[entry as usize].0 == name {
                return slot;
            }
            slot = (slot + 1) & mask;
        }
    }

    fn insert_if_absent(&mut self, names: &[(String, Ref, Ty)], pos: usize) {
        let slot = self.slot(names, &names[pos].0);
        if self.slots[slot] == EMPTY_SLOT {
            self.slots[slot] = pos as u32;
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Frame {
    pub(crate) names: Vec<(String, Ref, Ty)>,
    /// Whether this frame is a region scope (counts toward `Item`/`Bound` depth).
    pub(crate) region: bool,
    /// Each name's first position, built by the first lookup in a frame of
    /// at least [`Frame::INDEXED`] names (a component's declarations), so a
    /// lookup costs the same in a component of ten thousand as of ten.
    index: std::sync::OnceLock<NameIndex>,
}

impl Frame {
    const INDEXED: usize = 16;

    pub(crate) fn new(names: Vec<(String, Ref, Ty)>, region: bool) -> Self {
        Frame {
            names,
            region,
            index: std::sync::OnceLock::new(),
        }
    }

    /// The position of `name`'s first entry, as a scan from the front finds it.
    #[inline]
    pub(crate) fn find(&self, name: &str) -> Option<usize> {
        if self.names.len() < Self::INDEXED {
            return self.names.iter().position(|(n, _, _)| n == name);
        }
        let index = self.index.get_or_init(|| NameIndex::build(&self.names));
        let entry = index.slots[index.slot(&self.names, name)];
        (entry != EMPTY_SLOT).then_some(entry as usize)
    }

    /// Add a name at the end. Every later entry goes through here, so a
    /// built index takes it too (where the name is new: the first still wins).
    pub(crate) fn push_name(&mut self, entry: (String, Ref, Ty)) {
        let pos = self.names.len();
        self.names.push(entry);
        if let Some(index) = self.index.get_mut() {
            if self.names.len() > index.slots.len() / 2 {
                *index = NameIndex::build(&self.names);
            } else {
                index.insert_if_absent(&self.names, pos);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_frame_preserves_first_wins_and_grows_on_push() {
        let mut names = Vec::new();
        for i in 0..20u32 {
            names.push((format!("n{i}"), Ref::Slot(i), Ty::Number));
        }
        names.push(("n3".into(), Ref::Slot(99), Ty::String));
        let mut frame = Frame::new(names, true);
        assert_eq!(frame.find("n0"), Some(0));
        assert_eq!(frame.find("n3"), Some(3));
        assert_eq!(frame.find("missing"), None);

        for i in 20..80u32 {
            frame.push_name((format!("n{i}"), Ref::Slot(i), Ty::Number));
        }
        frame.push_name(("n5".into(), Ref::Slot(200), Ty::Bool));
        assert_eq!(frame.find("n5"), Some(5));
        assert_eq!(frame.find("n79"), Some(80));
        assert_eq!(frame.find("n80"), None);
    }
}
