use crate::fragment::Storage;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{FragmentArena, FragmentId, LayoutPoint};
use alloc::rc::{Rc, Weak};
use core::{
    cell::{Cell, RefCell},
    hash::{Hash, Hasher},
};

pub const CHUNK_SIZE: usize = 32;
pub(crate) const INLINE_LIST_CAP: usize = 4;
const INLINE_UNHELD: u8 = 0;
const INLINE_HELD: u8 = 1;
const INLINE_BORROWED: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlacedChild {
    pub offset: LayoutPoint,
    pub fragment: FragmentId,
}

const ZERO_PLACED: PlacedChild = PlacedChild {
    offset: LayoutPoint {
        x: exact_layout_unit::LayoutUnit::ZERO,
        y: exact_layout_unit::LayoutUnit::ZERO,
    },
    fragment: FragmentId(0),
};

/// A shared group retains its edges once per arena. A list installed in a
/// second arena receives its own group for that arena's fragment ids.
pub(crate) struct Chunk {
    values: Vec<PlacedChild>,
    arena: RefCell<Weak<RefCell<Storage>>>,
    owners: Cell<usize>,
}

impl Clone for Chunk {
    fn clone(&self) -> Self {
        Self::new(self.values.clone())
    }
}
impl core::fmt::Debug for Chunk {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.values.as_slice().fmt(f)
    }
}
impl PartialEq for Chunk {
    fn eq(&self, other: &Self) -> bool {
        self.values.as_slice() == other.values.as_slice()
    }
}
impl Eq for Chunk {}
impl Hash for Chunk {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.values.as_slice().hash(state)
    }
}
impl core::ops::Deref for Chunk {
    type Target = [PlacedChild];
    #[inline]
    fn deref(&self) -> &Self::Target {
        self.values.as_slice()
    }
}
impl Chunk {
    fn new(values: Vec<PlacedChild>) -> Self {
        Self {
            values,
            arena: Default::default(),
            owners: Cell::new(0),
        }
    }
    fn with_capacity(cap: usize) -> Self {
        Self::new(Vec::with_capacity(cap))
    }
    fn foreign(&self, arena: &Rc<RefCell<Storage>>) -> bool {
        self.owners.get() != 0 && self.arena.borrow().as_ptr() != Rc::as_ptr(arena)
    }
    pub(crate) fn retain(&self, arena: &Rc<RefCell<Storage>>) -> bool {
        let first = self.owners.get() == 0;
        if first {
            *self.arena.borrow_mut() = Rc::downgrade(arena);
        }
        self.owners.set(self.owners.get() + 1);
        first
    }
    pub(crate) fn release(&self) -> bool {
        let n = self.owners.get() - 1;
        self.owners.set(n);
        n == 0
    }
}

/// A box's children: up to four inline with zero heap allocation, and chunks of
/// 32 that lists share once a container grows past four.
///
/// A list is written as a frame places its children, one `extend` or `replace` a child
/// (LLP 1186 §3.3). A list that is written holds its references itself: a child
/// placed takes one, and a chunk first written over takes its 32. The fragment it is
/// given to takes them over as they are, so no step takes a list's references whole.
/// One dropped before it has a fragment goes to its arena, which releases a chunk a step.
pub struct ChildList(Chunks);

const _: () = assert!(core::mem::size_of::<ChildList>() <= 64);

impl Default for ChildList {
    #[inline]
    fn default() -> Self {
        Self(Chunks::Empty { hint: 0 })
    }
}

impl core::fmt::Debug for ChildList {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// A list is its children: whether it owns its chunks is no part of its value.
impl PartialEq for ChildList {
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        match (&self.0, &other.0) {
            (Chunks::Empty { .. }, Chunks::Empty { .. }) => true,
            (
                Chunks::Inline {
                    len: al, buf: a, ..
                },
                Chunks::Inline {
                    len: bl, buf: b, ..
                },
            ) => a[..*al as usize] == b[..*bl as usize],
            (Chunks::One { chunk: a, .. }, Chunks::One { chunk: b, .. }) => a == b,
            (Chunks::Many { chunks: a, .. }, Chunks::Many { chunks: b, .. }) => a == b,
            _ => false,
        }
    }
}
impl Eq for ChildList {}
impl Hash for ChildList {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.len() as u32).hash(state);
        match &self.0 {
            Chunks::Empty { .. } => {}
            Chunks::Inline { len, buf, .. } => buf[..*len as usize].hash(state),
            Chunks::One { chunk, .. } => chunk.hash(state),
            Chunks::Many { chunks, .. } => chunks.hash(state),
        }
    }
}
/// A copy holds nothing.
impl Clone for ChildList {
    fn clone(&self) -> Self {
        Self(match &self.0 {
            Chunks::Empty { .. } => Chunks::Empty { hint: 0 },
            Chunks::Inline { len, buf, .. } => Chunks::inline_from(&buf[..usize::from(*len)]),
            Chunks::One { chunk, .. } => Chunks::one(chunk.clone()),
            Chunks::Many { len, chunks, .. } => Chunks::many(*len as usize, chunks.clone()),
        })
    }
}
impl Drop for ChildList {
    #[inline]
    fn drop(&mut self) {
        if self.is_held() {
            self.abandon()
        }
    }
}

/// A list's storage. Lists of 1..=4 children live inline with zero heap allocation;
/// lists of 5..=32 hold a single `Rc<Chunk>`; longer lists hold a shared chunk directory.
enum Chunks {
    Empty {
        hint: u16,
    },
    Inline {
        len: u8,
        state: u8,
        hint: u16,
        arena: Weak<RefCell<Storage>>,
        buf: [PlacedChild; INLINE_LIST_CAP],
    },
    One {
        held: bool,
        hint: u16,
        chunk: Rc<Chunk>,
    },
    Many {
        held: bool,
        hint: u16,
        len: u32,
        chunks: Rc<Vec<Rc<Chunk>>>,
    },
}

impl Chunks {
    #[inline]
    fn chunk_slice_all(&self) -> &[Rc<Chunk>] {
        match self {
            Self::Empty { .. } | Self::Inline { .. } => &[],
            Self::One { chunk, .. } => core::slice::from_ref(chunk),
            Self::Many { chunks, .. } => chunks,
        }
    }
}

enum ChildIterInner<'a> {
    Slice(core::slice::Iter<'a, PlacedChild>),
    Many {
        chunks: core::slice::Iter<'a, Rc<Chunk>>,
        current: core::slice::Iter<'a, PlacedChild>,
    },
}

pub struct ChildIter<'a>(ChildIterInner<'a>);

impl<'a> Iterator for ChildIter<'a> {
    type Item = &'a PlacedChild;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.0 {
            ChildIterInner::Slice(it) => it.next(),
            ChildIterInner::Many { chunks, current } => loop {
                if let Some(item) = current.next() {
                    return Some(item);
                }
                let next = chunks.next()?;
                *current = next.iter();
            },
        }
    }
}

impl Chunks {
    fn inline_from(slice: &[PlacedChild]) -> Self {
        let mut buf = [ZERO_PLACED; INLINE_LIST_CAP];
        buf[..slice.len()].copy_from_slice(slice);
        Self::Inline {
            len: slice.len() as u8,
            state: INLINE_UNHELD,
            hint: 0,
            arena: Weak::new(),
            buf,
        }
    }
    fn one(chunk: Rc<Chunk>) -> Self {
        Self::One {
            held: false,
            hint: 0,
            chunk,
        }
    }
    fn many(len: usize, chunks: Rc<Vec<Rc<Chunk>>>) -> Self {
        Self::Many {
            held: false,
            hint: 0,
            len: len as u32,
            chunks,
        }
    }
}

impl FromIterator<PlacedChild> for ChildList {
    fn from_iter<T: IntoIterator<Item = PlacedChild>>(items: T) -> Self {
        let mut iter = items.into_iter().fuse().peekable();
        if iter.peek().is_none() {
            return Self::default();
        }
        let mut buf = [ZERO_PLACED; INLINE_LIST_CAP];
        let mut len = 0usize;
        while len < INLINE_LIST_CAP {
            let Some(item) = iter.next() else { break };
            buf[len] = item;
            len += 1;
        }
        if iter.peek().is_none() {
            return Self(Chunks::inline_from(&buf[..len]));
        }
        let lo = iter.size_hint().0.saturating_add(INLINE_LIST_CAP);
        let mut first_vec = Vec::with_capacity(lo.clamp(INLINE_LIST_CAP + 1, CHUNK_SIZE));
        first_vec.extend_from_slice(&buf);
        first_vec.extend(iter.by_ref().take(CHUNK_SIZE - INLINE_LIST_CAP));
        if iter.peek().is_none() && first_vec.capacity() > first_vec.len() + 4 {
            first_vec.shrink_to_fit();
        }
        let mut total = first_vec.len();
        let first = Rc::new(Chunk::new(first_vec));
        if iter.peek().is_none() {
            return Self(Chunks::one(first));
        }
        let mut directory = Vec::with_capacity((lo.saturating_sub(1) / CHUNK_SIZE + 1).max(2));
        directory.push(first);
        while iter.peek().is_some() {
            let next = Rc::new(Chunk::new(iter.by_ref().take(CHUNK_SIZE).collect()));
            total += next.len();
            directory.push(next);
        }
        Self(Chunks::many(total, Rc::new(directory)))
    }
}
impl From<Vec<PlacedChild>> for ChildList {
    fn from(mut value: Vec<PlacedChild>) -> Self {
        let len = value.len();
        if len == 0 {
            return Self::default();
        }
        if len <= INLINE_LIST_CAP {
            return Self(Chunks::inline_from(&value));
        }
        if len <= CHUNK_SIZE {
            if value.capacity() > len + 4 {
                value.shrink_to_fit();
            }
            return Self(Chunks::one(Rc::new(Chunk::new(value))));
        }
        let dir = value
            .chunks(CHUNK_SIZE)
            .map(|slice| Rc::new(Chunk::new(slice.to_vec())))
            .collect();
        Self(Chunks::many(len, Rc::new(dir)))
    }
}
impl ChildList {
    #[inline]
    fn is_held(&self) -> bool {
        match self.0 {
            Chunks::Empty { .. } => false,
            Chunks::Inline { state, .. } => state == INLINE_HELD,
            Chunks::One { held, .. } | Chunks::Many { held, .. } => held,
        }
    }
    #[inline]
    fn is_retained(&self) -> bool {
        match self.0 {
            Chunks::Empty { .. } => false,
            Chunks::Inline { state, .. } => state != INLINE_UNHELD,
            Chunks::One { held, .. } | Chunks::Many { held, .. } => held,
        }
    }
    /// An empty list that sizes each new chunk for up to `expected` total children.
    #[inline]
    pub fn with_hint(expected: usize) -> Self {
        Self(Chunks::Empty {
            hint: expected.min(u16::MAX as usize) as u16,
        })
    }
    /// Contiguous slice when the list fits in a single inline buffer or single chunk.
    #[inline(always)]
    pub(crate) fn single_slice(&self) -> Option<&[PlacedChild]> {
        match &self.0 {
            Chunks::Empty { .. } => Some(&[]),
            Chunks::Inline { len, buf, .. } => Some(&buf[..*len as usize]),
            Chunks::One { chunk, .. } => Some(chunk.as_ref()),
            Chunks::Many { .. } => None,
        }
    }
    #[inline]
    pub fn len(&self) -> usize {
        match &self.0 {
            Chunks::Empty { .. } => 0,
            Chunks::Inline { len, .. } => *len as usize,
            Chunks::One { chunk, .. } => chunk.len(),
            Chunks::Many { len, .. } => *len as usize,
        }
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        matches!(self.0, Chunks::Empty { .. })
    }
    #[inline(always)]
    pub fn get(&self, idx: usize) -> Option<&PlacedChild> {
        self.chunk_slice(idx / CHUNK_SIZE).get(idx % CHUNK_SIZE)
    }
    #[inline]
    pub(crate) fn inline_slice(&self) -> Option<&[PlacedChild]> {
        match &self.0 {
            Chunks::Inline { len, buf, .. } => Some(&buf[..*len as usize]),
            _ => None,
        }
    }
    /// Slice of placed children for chunk `chunk_idx` (or inline storage when `chunk_idx == 0`).
    #[inline]
    pub(crate) fn chunk_slice(&self, chunk_idx: usize) -> &[PlacedChild] {
        match &self.0 {
            Chunks::Many { chunks, .. } => chunks.get(chunk_idx).map_or(&[], |c| c.as_ref()),
            _ if chunk_idx == 0 => self.single_slice().unwrap(),
            _ => &[],
        }
    }
    #[inline]
    pub fn iter(&self) -> ChildIter<'_> {
        ChildIter(match &self.0 {
            Chunks::Empty { .. } => ChildIterInner::Slice([].iter()),
            Chunks::Inline { len, buf, .. } => ChildIterInner::Slice(buf[..*len as usize].iter()),
            Chunks::One { chunk, .. } => ChildIterInner::Slice(chunk.iter()),
            Chunks::Many { chunks, .. } => ChildIterInner::Many {
                chunks: chunks.iter(),
                current: [].iter(),
            },
        })
    }
    #[inline]
    pub fn chunk_ptr_eq(&self, other: &Self, chunk: usize) -> bool {
        self.0
            .chunk_slice_all()
            .get(chunk)
            .zip(other.0.chunk_slice_all().get(chunk))
            .is_some_and(|(a, b)| Rc::ptr_eq(a, b))
    }
    /// Writes `item` over the child at `idx`, in this list alone: a chunk another list
    /// holds too is copied by the first write to it, and one whose child is `item`
    /// already is left shared.
    pub fn replace(&mut self, arena: &FragmentArena, idx: usize, item: PlacedChild) {
        if self.get(idx) == Some(&item) {
            return;
        }
        self.hold(arena);
        if let Chunks::Inline { buf, .. } = &mut self.0 {
            let old = core::mem::replace(&mut buf[idx], item);
            if old.fragment != item.fragment {
                arena.retain(item.fragment);
                arena.release(old.fragment);
            }
            return;
        }
        if let Chunks::Many { chunks, .. } = &mut self.0 {
            Rc::make_mut(chunks);
        }
        let chunk = self.chunk_mut(idx / CHUNK_SIZE).expect("a child's chunk");
        if Rc::strong_count(chunk) != 1 {
            let copy = Rc::new((**chunk).clone());
            arena.own(&copy);
            arena.disown(core::mem::replace(chunk, copy));
        }
        let chunk = Rc::get_mut(chunk).expect("a list written alone");
        let old = core::mem::replace(&mut chunk.values[idx % CHUNK_SIZE], item);
        if old.fragment != item.fragment {
            arena.retain(item.fragment);
            arena.release(old.fragment);
        }
    }
    /// Shift `offset.y += dy` for every child in `start..self.len()`, copying only
    /// shared chunks that overlap `start..self.len()` and leaving prefix chunks shared.
    pub fn shift_y_from(
        &mut self,
        arena: &FragmentArena,
        start: usize,
        dy: exact_layout_unit::LayoutUnit,
    ) {
        self.shift_from(
            arena,
            start,
            LayoutPoint {
                x: exact_layout_unit::LayoutUnit::ZERO,
                y: dy,
            },
        );
    }

    pub(crate) fn shift_from(&mut self, arena: &FragmentArena, start: usize, delta: LayoutPoint) {
        let len = self.len();
        if delta == LayoutPoint::default() || start >= len {
            return;
        }
        let shift = |p: &mut PlacedChild| {
            p.offset.x = p.offset.x + delta.x;
            p.offset.y = p.offset.y + delta.y;
        };
        self.hold(arena);
        match &mut self.0 {
            Chunks::Empty { .. } => {}
            Chunks::Inline { len: l, buf, .. } => {
                for p in &mut buf[start..usize::from(*l)] {
                    shift(p);
                }
            }
            Chunks::One { chunk, .. } => {
                if Rc::strong_count(chunk) != 1 {
                    let copy = Rc::new((**chunk).clone());
                    arena.own(&copy);
                    arena.disown(core::mem::replace(chunk, copy));
                }
                for p in &mut Rc::get_mut(chunk).expect("a list written alone").values[start..] {
                    shift(p);
                }
            }
            Chunks::Many { chunks, .. } => {
                let dir = Rc::make_mut(chunks);
                let first_chunk = start / CHUNK_SIZE;
                for (ci, chunk) in dir.iter_mut().enumerate().skip(first_chunk) {
                    if Rc::strong_count(chunk) != 1 {
                        let copy = Rc::new((**chunk).clone());
                        arena.own(&copy);
                        arena.disown(core::mem::replace(chunk, copy));
                    }
                    let lo = if ci == first_chunk {
                        start % CHUNK_SIZE
                    } else {
                        0
                    };
                    for p in &mut Rc::get_mut(chunk).expect("a list written alone").values[lo..] {
                        shift(p);
                    }
                }
            }
        }
    }
    /// Places `child` at the list's end.
    #[inline]
    pub fn push(&mut self, arena: &FragmentArena, child: PlacedChild) {
        self.push_inner(arena, child);
        arena.retain(child.fragment);
    }
    /// Places `child` at the list's end, taking ownership of one retained reference
    /// the caller already holds for `child.fragment`.
    #[inline]
    pub fn push_retained(&mut self, arena: &FragmentArena, child: PlacedChild) {
        self.push_inner(arena, child);
    }
    #[inline]
    fn push_inner(&mut self, arena: &FragmentArena, child: PlacedChild) {
        match &mut self.0 {
            Chunks::Empty { hint } if (*hint as usize) <= INLINE_LIST_CAP => {
                let mut buf = [ZERO_PLACED; INLINE_LIST_CAP];
                buf[0] = child;
                let hint = *hint;
                self.0 = Chunks::Inline {
                    len: 1,
                    state: INLINE_HELD,
                    hint,
                    arena: Rc::downgrade(&arena.store),
                    buf,
                };
                return;
            }
            Chunks::Inline {
                len,
                state,
                arena: inline_arena,
                buf,
                ..
            } if (*len as usize) < INLINE_LIST_CAP => {
                debug_assert!(
                    *state != INLINE_UNHELD,
                    "a child placed in a list that is not being written"
                );
                debug_assert!(
                    *state == INLINE_BORROWED || inline_arena.as_ptr() == Rc::as_ptr(&arena.store),
                    "a child placed in an arena that does not hold its list"
                );
                buf[*len as usize] = child;
                *len += 1;
                return;
            }
            _ => {}
        }
        self.push_chunked(arena, child);
    }
    #[inline(never)]
    fn push_chunked(&mut self, arena: &FragmentArena, child: PlacedChild) {
        debug_assert!(
            self.is_retained() || self.is_empty(),
            "a child placed in a list that is not being written"
        );
        self.written_in(arena);
        if let Chunks::Inline { len, hint, buf, .. } = &self.0 {
            let len = *len as usize;
            let hint = *hint;
            let cap = (hint as usize).clamp(INLINE_LIST_CAP + 1, CHUNK_SIZE);
            let mut vec = Vec::with_capacity(cap);
            vec.extend_from_slice(&buf[..len]);
            vec.push(child);
            let chunk = Rc::new(Chunk::new(vec));
            chunk.retain(&arena.store);
            self.0 = Chunks::One {
                held: true,
                hint,
                chunk,
            };
            return;
        }
        let len = self.len();
        let hint = match self.0 {
            Chunks::Empty { hint } | Chunks::One { hint, .. } | Chunks::Many { hint, .. } => hint,
            Chunks::Inline { .. } => unreachable!(),
        };
        let last = len / CHUNK_SIZE;
        if len % CHUNK_SIZE == 0 {
            let cap = (hint as usize).saturating_sub(len).clamp(1, CHUNK_SIZE);
            let chunk = Rc::new(Chunk::with_capacity(cap));
            chunk.retain(&arena.store);
            match &mut self.0 {
                Chunks::Many { held, chunks, .. } => {
                    *held = true;
                    Rc::get_mut(chunks)
                        .expect("a list written alone")
                        .push(chunk);
                }
                slot => {
                    let prev = core::mem::replace(slot, Chunks::Empty { hint: 0 });
                    *slot = match prev {
                        Chunks::One { chunk: first, .. } => {
                            let mut dir =
                                Vec::with_capacity((hint as usize).div_ceil(CHUNK_SIZE).max(2));
                            dir.extend([first, chunk]);
                            Chunks::Many {
                                held: true,
                                hint,
                                len: len as u32,
                                chunks: Rc::new(dir),
                            }
                        }
                        _ => Chunks::One {
                            held: true,
                            hint,
                            chunk,
                        },
                    };
                }
            }
        }
        let chunk = self.chunk_mut(last).and_then(Rc::get_mut);
        chunk.expect("a list written alone").values.push(child);
        if let Chunks::Many { len: l, .. } = &mut self.0 {
            *l += 1;
        }
    }
    /// A list is written in the arena that holds it.
    fn written_in(&self, arena: &FragmentArena) {
        debug_assert!(
            !self.is_held()
                || match &self.0 {
                    Chunks::Empty { .. } => true,
                    Chunks::Inline {
                        arena: inline_arena,
                        ..
                    } => inline_arena.as_ptr() == Rc::as_ptr(&arena.store),
                    Chunks::One { chunk: c, .. } => !c.foreign(&arena.store),
                    Chunks::Many { chunks: cs, .. } => {
                        cs.first().is_none_or(|c| !c.foreign(&arena.store))
                    }
                },
            "a child placed in an arena that does not hold its list"
        );
    }
}
/// Places each child at the list's end, in its arena.
impl<'a> Extend<(&'a FragmentArena, PlacedChild)> for ChildList {
    fn extend<T: IntoIterator<Item = (&'a FragmentArena, PlacedChild)>>(&mut self, placed: T) {
        for (arena, child) in placed {
            self.push(arena, child)
        }
    }
}
/// The offset of a child.
impl core::ops::Index<usize> for ChildList {
    type Output = LayoutPoint;
    fn index(&self, idx: usize) -> &LayoutPoint {
        &self.get(idx).expect("a child").offset
    }
}
/// The offset of a child placed in a list that shares none of its chunks, to be moved.
impl core::ops::IndexMut<usize> for ChildList {
    fn index_mut(&mut self, idx: usize) -> &mut LayoutPoint {
        assert!(idx < self.len(), "a child");
        match &mut self.0 {
            Chunks::Empty { .. } => panic!("a child"),
            Chunks::Inline { buf, .. } => &mut buf[idx].offset,
            Chunks::One { chunk, .. } => {
                &mut Rc::get_mut(chunk).expect("a list written alone").values[idx].offset
            }
            Chunks::Many { chunks, .. } => {
                let chunk = Rc::get_mut(chunks)
                    .and_then(|v| v.get_mut(idx / CHUNK_SIZE))
                    .and_then(Rc::get_mut)
                    .expect("a list written alone");
                &mut chunk.values[idx % CHUNK_SIZE].offset
            }
        }
    }
}

impl ChildList {
    /// A chunk of the list's own directory.
    fn chunk_mut(&mut self, at: usize) -> Option<&mut Rc<Chunk>> {
        match &mut self.0 {
            Chunks::Empty { .. } | Chunks::Inline { .. } => None,
            Chunks::One { chunk, .. } => Some(chunk),
            Chunks::Many { chunks, .. } => Rc::get_mut(chunks)?.get_mut(at),
        }
    }
    /// The list owns its chunks (or inline edges): those that held no references take them.
    /// A list that owns them already has nothing to take.
    #[inline]
    pub(crate) fn hold(&mut self, arena: &FragmentArena) {
        self.written_in(arena);
        if !self.is_retained() && !self.is_empty() {
            self.hold_slow(arena);
        }
    }
    #[inline(never)]
    fn hold_slow(&mut self, arena: &FragmentArena) {
        match &mut self.0 {
            Chunks::Empty { .. } => {}
            Chunks::Inline {
                len,
                state,
                arena: inline_arena,
                buf,
                ..
            } => {
                for child in &buf[..*len as usize] {
                    arena.retain(child.fragment);
                }
                *inline_arena = Rc::downgrade(&arena.store);
                *state = INLINE_HELD;
            }
            Chunks::One { .. } | Chunks::Many { .. } => {
                self.bind(&arena.store);
                for chunk in self.chunks() {
                    arena.own(chunk);
                }
                match &mut self.0 {
                    Chunks::One { held, .. } | Chunks::Many { held, .. } => *held = true,
                    _ => unreachable!(),
                }
            }
        }
    }
    /// The list gives what it owns to the fragment that holds it.
    #[inline]
    pub(crate) fn give(&mut self) {
        match &mut self.0 {
            Chunks::Empty { .. } => {}
            Chunks::Inline { state, arena, .. } => {
                if *state == INLINE_HELD {
                    *arena = Weak::new();
                }
                *state = INLINE_UNHELD;
            }
            Chunks::One { held, .. } | Chunks::Many { held, .. } => {
                *held = false;
            }
        }
    }
    /// Transfers ownership of `self` to a fragment inserted into `arena`,
    /// retaining edges only if the list did not already hold them.
    #[inline]
    pub(crate) fn take_into(&mut self, arena: &FragmentArena) {
        self.written_in(arena);
        match &mut self.0 {
            Chunks::Empty { .. } => {}
            Chunks::Inline {
                state,
                arena: inline_arena,
                ..
            } if *state == INLINE_BORROWED => {
                *state = INLINE_UNHELD;
                debug_assert_eq!(inline_arena.strong_count(), 0);
            }
            Chunks::Inline {
                state,
                arena: inline_arena,
                ..
            } if *state == INLINE_HELD => {
                *state = INLINE_UNHELD;
                *inline_arena = Weak::new();
            }
            Chunks::One { held, .. } | Chunks::Many { held, .. } if *held => {
                *held = false;
            }
            _ => {
                self.hold_slow(arena);
                self.give();
            }
        }
    }
    #[cold]
    #[inline(never)]
    fn abandon(&mut self) {
        match &self.0 {
            Chunks::Empty { .. } => {}
            Chunks::Inline {
                len,
                arena: inline_arena,
                buf,
                ..
            } => {
                if let Some(store) = inline_arena.upgrade() {
                    let arena = FragmentArena { store };
                    for child in &buf[..*len as usize] {
                        arena.release(child.fragment);
                    }
                }
            }
            Chunks::One { .. } | Chunks::Many { .. } => {
                let chunk = self.chunks().next();
                let store = chunk.and_then(|chunk| chunk.arena.borrow().upgrade());
                if let Some(store) = store {
                    FragmentArena { store }.retire_children(self.released());
                }
            }
        }
    }
    /// Its first `len` children: inline for <= 4, otherwise whole shared chunks plus tail.
    pub fn prefix(&self, arena: &FragmentArena, len: usize) -> Self {
        if len == 0 {
            return Self::default();
        }
        let chunks = if len <= INLINE_LIST_CAP {
            Chunks::inline_from(&self.chunk_slice(0)[..len])
        } else {
            let (whole, rem) = (len / CHUNK_SIZE, len % CHUNK_SIZE);
            if whole == 0 {
                Chunks::one(Rc::new(Chunk::new(self.chunk_slice(0)[..rem].to_vec())))
            } else if whole == 1 && rem == 0 {
                Chunks::one(self.0.chunk_slice_all()[0].clone())
            } else {
                let mut dir = Vec::with_capacity(whole + usize::from(rem > 0));
                dir.extend_from_slice(&self.0.chunk_slice_all()[..whole]);
                if rem > 0 {
                    dir.push(Rc::new(Chunk::new(self.chunk_slice(whole)[..rem].to_vec())));
                }
                Chunks::many(len, Rc::new(dir))
            }
        };
        let mut list = Self(chunks);
        list.hold(arena);
        list
    }
    fn bind(&mut self, arena: &Rc<RefCell<Storage>>) {
        if !self.chunks().any(|chunk| chunk.foreign(arena)) {
            return;
        }
        let chunks = match &mut self.0 {
            Chunks::Empty { .. } | Chunks::Inline { .. } => return,
            Chunks::One { chunk, .. } => core::slice::from_mut(chunk),
            Chunks::Many { chunks, .. } => Rc::make_mut(chunks).as_mut_slice(),
        };
        for chunk in chunks {
            if chunk.foreign(arena) {
                *chunk = Rc::new((**chunk).clone());
            }
        }
    }
    #[inline]
    pub(crate) fn chunks(&self) -> impl Iterator<Item = &Rc<Chunk>> {
        self.0.chunk_slice_all().iter()
    }
}

/// Chunked storage being released, one chunk per step. Inline lists never enter
/// `Released`; their <= 4 child references are released directly.
enum ReleasedChunks {
    Empty,
    One(Rc<Chunk>),
    Many(Rc<Vec<Rc<Chunk>>>),
}

pub(crate) struct Released {
    chunks: ReleasedChunks,
    len: usize,
}
impl ChildList {
    /// The list's shared chunks, to be released.
    pub(crate) fn released(&self) -> Released {
        let chunks = match &self.0 {
            Chunks::Empty { .. } | Chunks::Inline { .. } => ReleasedChunks::Empty,
            Chunks::One { chunk: c, .. } => ReleasedChunks::One(c.clone()),
            Chunks::Many { chunks: cs, .. } => ReleasedChunks::Many(cs.clone()),
        };
        Released {
            chunks,
            len: self.len(),
        }
    }
}
impl Released {
    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }
    // When this cursor owns the directory, retire its chunk pointers incrementally too.
    pub(crate) fn take_last_chunk(&mut self) -> Option<Rc<Chunk>> {
        if self.len == 0 {
            return None;
        }
        let index = (self.len - 1) / CHUNK_SIZE;
        let chunk = match &mut self.chunks {
            ReleasedChunks::Empty => return None,
            ReleasedChunks::One(_) => {
                match core::mem::replace(&mut self.chunks, ReleasedChunks::Empty) {
                    ReleasedChunks::One(chunk) => chunk,
                    _ => unreachable!(),
                }
            }
            ReleasedChunks::Many(chunks) => match Rc::get_mut(chunks) {
                Some(dir) if dir.len() == index + 1 => dir.pop().unwrap(),
                _ => chunks[index].clone(),
            },
        };
        self.len -= chunk.len();
        Some(chunk)
    }
    pub(crate) fn take_directory(self) -> Option<Vec<Rc<Chunk>>> {
        match self.chunks {
            ReleasedChunks::Empty => Some(vec![]),
            ReleasedChunks::One(chunk) => Some(vec![chunk]),
            ReleasedChunks::Many(chunks) => Rc::try_unwrap(chunks).ok(),
        }
    }
}

/// Stack-local builder for `ChildList` borrowing `&FragmentArena` so inline
/// lists (1..=4 children) avoid downgrading and dropping a `Weak` arena handle.
pub struct PlacedChildren<'a> {
    arena: &'a FragmentArena,
    list: ChildList,
}

impl<'a> PlacedChildren<'a> {
    #[inline]
    pub fn with_hint(arena: &'a FragmentArena, expected: usize) -> Self {
        Self {
            arena,
            list: ChildList::with_hint(expected),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.list.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    #[inline]
    pub fn push_retained(&mut self, child: PlacedChild) {
        match &mut self.list.0 {
            Chunks::Empty { hint } => {
                let mut buf = [ZERO_PLACED; INLINE_LIST_CAP];
                buf[0] = child;
                let hint = *hint;
                self.list.0 = Chunks::Inline {
                    len: 1,
                    state: INLINE_BORROWED,
                    hint,
                    arena: Weak::new(),
                    buf,
                };
                return;
            }
            Chunks::Inline { len, buf, .. } if (*len as usize) < INLINE_LIST_CAP => {
                buf[*len as usize] = child;
                *len += 1;
                return;
            }
            _ => {}
        }
        self.list.push_chunked(self.arena, child);
    }

    #[inline]
    pub fn finish(mut self) -> ChildList {
        core::mem::take(&mut self.list)
    }
}

impl Drop for PlacedChildren<'_> {
    #[inline]
    fn drop(&mut self) {
        if let Chunks::Inline {
            len,
            state: INLINE_BORROWED,
            buf,
            ..
        } = &self.list.0
        {
            for child in &buf[..usize::from(*len)] {
                self.arena.release(child.fragment);
            }
        }
    }
}

#[cfg(test)]
#[path = "child_list_tests.rs"]
mod tests;
