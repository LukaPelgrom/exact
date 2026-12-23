pub(super) fn write(w: &mut String) {
    w.push_str(
        r#"
mod rows {
    use super::BindingsRow;
    use alloc::{boxed::Box, vec, vec::Vec};

    pub trait Row: Copy {
        const WIDTH: usize;
        fn read(bytes: &[u8]) -> Self;
    }

    #[derive(Clone)]
    enum Storage<R> {
        Owned(Vec<R>),
        Lent(&'static [u8]),
        Copied(Box<[u8]>),
        Indexed(Box<Dictionary<R>>),
    }

    #[derive(Clone)]
    enum Ids {
        U8(Box<[u8]>),
        U16(Box<[u16]>),
    }

    impl Ids {
        #[inline]
        fn len(&self) -> usize {
            match self {
                Self::U8(ids) => ids.len(),
                Self::U16(ids) => ids.len(),
            }
        }

        #[inline]
        fn get(&self, i: usize) -> Option<usize> {
            match self {
                Self::U8(ids) => ids.get(i).map(|&id| id as usize),
                Self::U16(ids) => ids.get(i).map(|&id| id as usize),
            }
        }

        #[inline]
        fn at(&self, i: usize) -> usize {
            self.get(i).expect("binding index in range")
        }
    }

    // Keep the extra pointers out of small plans and tables of nodes.
    #[derive(Clone)]
    struct Dictionary<R> {
        values: Box<[R]>,
        ids: Ids,
    }

    /// Fixed-width rows, materialized or read from validated plan bytes.
    #[derive(Clone)]
    pub struct Rows<R> {
        storage: Storage<R>,
    }

    impl<R> Default for Rows<R> {
        fn default() -> Self {
            Self { storage: Storage::Owned(Vec::new()) }
        }
    }

    enum IdsBuf {
        None,
        U8(Vec<u8>),
        U16(Vec<u16>),
    }

    // Build the dictionary directly with progressive growth. Allocating the
    // full table or worst-case hash table up front leaves dirty pages in the
    // allocator even after the temporary buffers are freed or shrunk.
    pub(super) struct Bindings {
        count: usize,
        limit: usize,
        max_slots: usize,
        values: Vec<BindingsRow>,
        ids: IdsBuf,
        slots: Vec<u16>,
    }

    impl Bindings {
        #[inline]
        fn bucket(row: BindingsRow, len: usize) -> usize {
            let key = row.expr.offset
                ^ row.expr.len.rotate_left(16)
                ^ u32::from(row.id).rotate_left(8);
            (key.wrapping_mul(0x9e37_79b9) >> (32 - len.ilog2())) as usize
        }

        #[inline]
        fn probes(row: BindingsRow, len: usize) -> impl Iterator<Item = usize> {
            let hash = Self::bucket(row, len);
            (0..32).map(move |probe| (hash + probe) & (len - 1))
        }

        pub(super) fn new(count: usize) -> Self {
            if count < 64 {
                return Self {
                    count,
                    limit: 0,
                    max_slots: 0,
                    values: Vec::with_capacity(count),
                    ids: IdsBuf::None,
                    slots: Vec::new(),
                };
            }
            // At most half a row plus one or two bytes per id. Reserve u16::MAX
            // for an empty slot in the temporary lookup table.
            let limit = (count / 2).min(u16::MAX as usize);
            Self {
                count,
                limit,
                max_slots: 4 * limit.next_power_of_two(),
                values: Vec::with_capacity(limit.min(64)),
                ids: IdsBuf::U8(Vec::with_capacity(count)),
                slots: vec![u16::MAX; 128],
            }
        }

        fn grow_slots(&mut self) -> Option<()> {
            let len = self.slots.len() * 2;
            let mut slots = vec![u16::MAX; len];
            for (id, &row) in self.values.iter().enumerate() {
                let pos = Self::probes(row, len).find(|&pos| slots[pos] == u16::MAX)?;
                slots[pos] = id as u16;
            }
            self.slots = slots;
            Some(())
        }

        pub(super) fn push(&mut self, row: BindingsRow) {
            if !self.slots.is_empty() {
                if let Some(id) = self.intern(row) {
                    match &mut self.ids {
                        IdsBuf::U8(ids) => {
                            if id <= u16::from(u8::MAX) {
                                ids.push(id as u8);
                                return;
                            }
                            let mut wide = Vec::with_capacity(self.count);
                            wide.extend(ids.iter().map(|&b| u16::from(b)));
                            wide.push(id);
                            self.ids = IdsBuf::U16(wide);
                        }
                        IdsBuf::U16(ids) => ids.push(id),
                        IdsBuf::None => unreachable!(),
                    }
                    return;
                }
                // Fall back once, preserving every id already handed out.
                let mut flat = Vec::with_capacity(self.count);
                match &self.ids {
                    IdsBuf::U8(ids) => {
                        flat.extend(ids.iter().map(|&id| self.values[id as usize]));
                    }
                    IdsBuf::U16(ids) => {
                        flat.extend(ids.iter().map(|&id| self.values[id as usize]));
                    }
                    IdsBuf::None => {}
                }
                self.values = flat;
                self.ids = IdsBuf::None;
                self.slots = Vec::new();
            }
            self.values.push(row);
        }

        fn intern(&mut self, row: BindingsRow) -> Option<u16> {
            // Bound work on colliding input. Only full row equality permits reuse.
            for pos in Self::probes(row, self.slots.len()) {
                let slot = &mut self.slots[pos];
                if *slot == u16::MAX {
                    if self.values.len() == self.limit {
                        return None;
                    }
                    let id = self.values.len() as u16;
                    *slot = id;
                    self.values.push(row);
                    if self.values.len() * 2 >= self.slots.len()
                        && self.slots.len() < self.max_slots
                    {
                        self.grow_slots()?;
                    }
                    return Some(id);
                }
                if self.values[*slot as usize] == row {
                    return Some(*slot);
                }
            }
            if self.slots.len() < self.max_slots {
                self.grow_slots()?;
                return self.intern(row);
            }
            None
        }

        pub(super) fn finish(self) -> Rows<BindingsRow> {
            let storage = match self.ids {
                IdsBuf::None => Storage::Owned(self.values),
                IdsBuf::U8(ids) => Storage::Indexed(Box::new(Dictionary {
                    values: self.values.into_boxed_slice(),
                    ids: Ids::U8(ids.into_boxed_slice()),
                })),
                IdsBuf::U16(ids) => Storage::Indexed(Box::new(Dictionary {
                    values: self.values.into_boxed_slice(),
                    ids: Ids::U16(ids.into_boxed_slice()),
                })),
            };
            Rows { storage }
        }
    }

    /// Scratch facts for one pass over an immutable plan. Flat binding tables
    /// can repeat hot rows even when their full dictionary would be too large.
    pub struct BindingCache<T>(Box<[Option<(BindingsRow, T)>]>);

    impl<T: Copy> BindingCache<T> {
        /// A collision only costs a miss. Zero slots bypass the cache.
        pub fn new(count: usize) -> Self {
            let slots = if count == 0 { 0 } else { count.clamp(2, 4096).next_power_of_two() };
            Self(vec![None; slots].into_boxed_slice())
        }

        /// Forget positions when a pass moves to the next page.
        pub fn clear(&mut self) {
            self.0.fill(None);
        }

        /// Reuse a fact only for the same property, written bit and expression range.
        pub fn get_or_insert_with(&mut self, row: BindingsRow, make: impl FnOnce() -> T) -> T {
            if self.0.is_empty() {
                return make();
            }
            let pos = Bindings::bucket(row, self.0.len());
            if let Some((_, value)) = self.0[pos].filter(|(cached, _)| *cached == row) {
                return value;
            }
            let value = make();
            self.0[pos] = Some((row, value));
            value
        }
    }

    impl Rows<BindingsRow> {
        /// Small tables need no scratch space. Indexed tables already share facts.
        pub fn cacheable_len(&self) -> usize {
            if self.len() < 128 || matches!(self.storage, Storage::Indexed(_)) {
                0
            } else {
                self.len()
            }
        }

        /// Size and index for a parallel table of facts that depend only on
        /// a binding's contents. Slots are dense in first occurrence order.
        pub fn fact_slots(&self) -> (usize, impl Fn(super::BindingsId) -> usize + '_) {
            let (len, ids) = match &self.storage {
                Storage::Indexed(table) => (table.values.len(), Some(&table.ids)),
                _ => (self.len(), None),
            };
            (len, move |id| {
                let i = id.0 as usize;
                ids.map_or(i, |ids| ids.at(i))
            })
        }

        /// Visit each dictionary entry once, or every row for a flat table.
        #[inline]
        pub fn unique_iter(&self) -> RowsIter<'_, BindingsRow> {
            match &self.storage {
                Storage::Indexed(table) => RowsIter::Owned(table.values.iter()),
                _ => self.iter(),
            }
        }

        // Each dictionary entry is checked at its first wire position.
        // Equal rows have identical references under the same admission mask.
        pub(super) fn validation_rows(&self) -> impl Iterator<Item = (usize, BindingsRow)> + '_ {
            let mut next = 0;
            self.iter().enumerate().filter(move |&(i, _)| {
                let Storage::Indexed(table) = &self.storage else { return true };
                if table.ids.at(i) < next {
                    return false;
                }
                next += 1;
                true
            })
        }
    }

    impl<R: Row> Rows<R> {
        // Only the validating decoder may lend bytes to a table.
        pub(super) fn lent(bytes: &'static [u8]) -> Self {
            Self { storage: Storage::Lent(bytes) }
        }

        pub(super) fn copied(bytes: &[u8]) -> Self {
            Self { storage: Storage::Copied(Box::from(bytes)) }
        }

        /// Number of rows.
        #[inline]
        pub fn len(&self) -> usize {
            match &self.storage {
                Storage::Owned(rows) => rows.len(),
                Storage::Lent(bytes) => bytes.len() / R::WIDTH,
                Storage::Copied(bytes) => bytes.len() / R::WIDTH,
                Storage::Indexed(table) => table.ids.len(),
            }
        }

        /// Whether the table has no rows.
        #[inline]
        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }

        /// Read one row by index.
        #[inline]
        pub fn get(&self, i: usize) -> Option<R> {
            match &self.storage {
                Storage::Owned(rows) => rows.get(i).copied(),
                Storage::Indexed(table) => Some(table.values[table.ids.get(i)?]),
                Storage::Lent(bytes) => {
                    let start = i.checked_mul(R::WIDTH)?;
                    bytes.get(start..start.checked_add(R::WIDTH)?).map(R::read)
                }
                Storage::Copied(bytes) => {
                    let start = i.checked_mul(R::WIDTH)?;
                    bytes.get(start..start.checked_add(R::WIDTH)?).map(R::read)
                }
            }
        }

        /// Read rows in table order.
        #[inline]
        pub fn iter(&self) -> RowsIter<'_, R> {
            match &self.storage {
                Storage::Owned(rows) => RowsIter::Owned(rows.iter()),
                Storage::Lent(bytes) => RowsIter::Lent(bytes.chunks_exact(R::WIDTH)),
                Storage::Copied(bytes) => RowsIter::Lent(bytes.chunks_exact(R::WIDTH)),
                Storage::Indexed(table) => match &table.ids {
                    Ids::U8(ids) => RowsIter::Indexed8(&table.values, ids.iter()),
                    Ids::U16(ids) => RowsIter::Indexed16(&table.values, ids.iter()),
                },
            }
        }

        /// Materialize one row per id on first mutation.
        pub fn to_mut(&mut self) -> &mut Vec<R> {
            if !matches!(self.storage, Storage::Owned(_)) {
                let mut rows = Vec::with_capacity(self.len());
                rows.extend(self.iter());
                self.storage = Storage::Owned(rows);
            }
            match &mut self.storage {
                Storage::Owned(rows) => rows,
                _ => unreachable!(),
            }
        }

        #[doc(hidden)]
        pub fn is_lent(&self) -> bool {
            matches!(self.storage, Storage::Lent(_))
        }
    }

    /// [`Rows::iter`]: rows by value, encoded rows are read from their bytes in turn.
    pub enum RowsIter<'a, R> {
        Owned(core::slice::Iter<'a, R>),
        Lent(core::slice::ChunksExact<'a, u8>),
        Indexed8(&'a [R], core::slice::Iter<'a, u8>),
        Indexed16(&'a [R], core::slice::Iter<'a, u16>),
    }

    impl<R: Row> Iterator for RowsIter<'_, R> {
        type Item = R;
        #[inline]
        fn next(&mut self) -> Option<R> {
            match self {
                RowsIter::Owned(rows) => rows.next().copied(),
                RowsIter::Lent(rows) => rows.next().map(R::read),
                RowsIter::Indexed8(rows, ids) => ids.next().map(|&id| rows[id as usize]),
                RowsIter::Indexed16(rows, ids) => ids.next().map(|&id| rows[id as usize]),
            }
        }
        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            match self {
                RowsIter::Owned(rows) => rows.size_hint(),
                RowsIter::Lent(rows) => rows.size_hint(),
                RowsIter::Indexed8(_, ids) => ids.size_hint(),
                RowsIter::Indexed16(_, ids) => ids.size_hint(),
            }
        }
    }

    impl<R: Row> DoubleEndedIterator for RowsIter<'_, R> {
        #[inline]
        fn next_back(&mut self) -> Option<R> {
            match self {
                RowsIter::Owned(rows) => rows.next_back().copied(),
                RowsIter::Lent(rows) => rows.next_back().map(R::read),
                RowsIter::Indexed8(rows, ids) => ids.next_back().map(|&id| rows[id as usize]),
                RowsIter::Indexed16(rows, ids) => ids.next_back().map(|&id| rows[id as usize]),
            }
        }
    }

    impl<R: Row> ExactSizeIterator for RowsIter<'_, R> {}

    impl<R: Row + core::fmt::Debug> core::fmt::Debug for Rows<R> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.debug_list().entries(self.iter()).finish()
        }
    }

    impl<R: Row + PartialEq> PartialEq for Rows<R> {
        fn eq(&self, other: &Self) -> bool {
            self.len() == other.len() && self.iter().eq(other.iter())
        }
    }
}
pub use rows::{BindingCache, Rows, RowsIter};
"#,
    );
}
