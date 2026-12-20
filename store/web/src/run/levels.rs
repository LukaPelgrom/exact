//! A part of native format 2 is format 1's run whose pages are read `LIFT` levels up: a
//! leaf entry there holds the CRC-32C of the block it names after its filter, 34 bytes
//! before its key, and a read compares it with the block's own (LLP 1172.026.004.002.001
//! §5). Every test of a page's level is one of these macros, so a build without the native
//! store reads a run exactly as format 1 alone does.
#[cfg(unix)]
use super::*;

#[cfg(not(unix))]
mod format1 {
    /// Whether a page of `level` holds leaf entries.
    macro_rules! leaf {
        ($level:expr) => {
            ($level == 1)
        };
    }
    macro_rules! upper {
        ($level:expr) => {
            ($level > 1)
        };
    }
    /// The bytes before the key of an entry of a page of `level`, and of its children.
    macro_rules! head {
        ($level:expr) => {
            if $level > 1 {
                UPPER
            } else {
                LEAF
            }
        };
    }
    macro_rules! child {
        ($level:expr) => {
            if $level > 2 {
                UPPER
            } else {
                LEAF
            }
        };
    }
    /// Where an entry's checksum begins, and where its filter ends.
    macro_rules! sum_at {
        ($level:expr) => {
            14
        };
    }
    macro_rules! filter_end {
        ($level:expr, $head:expr) => {
            $head
        };
    }
    /// What an open is told of the run, and the level its root reads at.
    macro_rules! order {
        ($newer:ident, $oldest:ident, $lift:ident) => {
            ($newer, $oldest)
        };
    }
    macro_rules! lifted {
        ($depth:expr, $lift:ident) => {
            $depth
        };
    }
    /// Whether a block read is the one its leaf entry names.
    macro_rules! same {
        ($filters:expr, $run:expr, $block:expr, $bytes:expr) => {
            $filters
        };
    }
    /// What a tree being written puts before a leaf entry's key, the level its leaves read
    /// at, and its depth as the footer states it.
    macro_rules! before {
        ($named:expr) => {
            LEAF
        };
    }
    macro_rules! bottom {
        ($depth:expr) => {
            1
        };
    }
    macro_rules! real {
        ($depth:expr) => {
            $depth
        };
    }
    /// Where an entry lies in its block, its decoding, and a held request's mark: format
    /// 1's entries hold no pointer.
    macro_rules! tagged {
        ($run:expr, $left:ident, $bytes:ident) => {
            $bytes.len() - CHECKSUM - $left.len() + ENTRY_HEADER
        };
    }
    macro_rules! entry_of {
        ($run:expr, $left:ident) => {
            decode_entry(&mut $left)
        };
    }
    macro_rules! untag {
        ($start:expr) => {
            $start
        };
    }
    macro_rules! held {
        ($at:expr, $position:expr) => {
            HELD
        };
    }
    pub(crate) use {
        before, bottom, child, entry_of, filter_end, head, held, leaf, lifted, order, real, same,
        sum_at, tagged, untag, upper,
    };
    pub(crate) type Order = (Result<u64, u64>, bool);
}
#[cfg(not(unix))]
pub(crate) use format1::*;

/// How far up a part's pages are read. A run's depth is at most `MAX_DEPTH`, below it.
#[cfg(unix)]
pub(crate) const LIFT: usize = 64;

#[cfg(unix)]
mod parts {
    macro_rules! leaf {
        ($level:expr) => {
            ($level % LIFT == 1)
        };
    }
    macro_rules! upper {
        ($level:expr) => {
            ($level % LIFT > 1)
        };
    }
    macro_rules! head {
        ($level:expr) => {
            if $level % LIFT > 1 {
                UPPER
            } else if $level > LIFT {
                LEAF + CHECKSUM
            } else {
                LEAF
            }
        };
    }
    macro_rules! child {
        ($level:expr) => {
            if $level % LIFT > 2 {
                UPPER
            } else if $level > LIFT {
                LEAF + CHECKSUM
            } else {
                LEAF
            }
        };
    }
    macro_rules! sum_at {
        ($level:expr) => {
            if $level % LIFT == 1 {
                LEAF
            } else {
                14
            }
        };
    }
    macro_rules! filter_end {
        ($level:expr, $head:expr) => {
            if $level % LIFT == 1 {
                LEAF
            } else {
                $head
            }
        };
    }
    macro_rules! order {
        ($newer:ident, $oldest:ident, $lift:ident) => {
            ($newer, $oldest, $lift)
        };
    }
    macro_rules! lifted {
        ($depth:expr, $lift:ident) => {
            $depth + $lift
        };
    }
    macro_rules! same {
        ($filters:expr, $run:expr, $block:expr, $bytes:expr) => {
            $filters && bound($run, $block, $bytes)
        };
    }
    macro_rules! before {
        ($named:expr) => {
            14 + $named.len()
        };
    }
    macro_rules! bottom {
        ($depth:expr) => {
            $depth + 1
        };
    }
    macro_rules! real {
        ($depth:expr) => {
            $depth % LIFT
        };
    }
    /// A part's entry whose value length carries `POINTER_FLAG` holds a pointer: its place
    /// in the block is tagged, and a request it answers is marked `POINTED` less its
    /// position, so the caller reads the value the pointer names.
    macro_rules! tagged {
        ($run:expr, $left:ident, $bytes:ident) => {
            ($bytes.len() - CHECKSUM - $left.len() + ENTRY_HEADER) | pointer_tag($run, $left)
        };
    }
    macro_rules! entry_of {
        ($run:expr, $left:ident) => {
            part_entry($run, &mut $left)
        };
    }
    macro_rules! untag {
        ($start:expr) => {
            $start & !TAG
        };
    }
    macro_rules! held {
        ($at:expr, $position:expr) => {
            if $at & TAG != 0 {
                POINTED - $position
            } else {
                HELD
            }
        };
    }
    pub(crate) use {
        before, bottom, child, entry_of, filter_end, head, held, leaf, lifted, order, real, same,
        sum_at, tagged, untag, upper,
    };
    /// What an open is told: the newer run's last commit or the logs' first, whether the
    /// run is the oldest, and how far up its pages are read: zero for format 1's run.
    pub(crate) type Order = (Result<u64, u64>, bool, usize);
}
#[cfg(unix)]
pub(crate) use parts::*;

/// A part's leaf entry states the checksum its block closes with. A part read twice `LIFT`
/// up is a seeded reader that does not compare them.
#[cfg(unix)]
pub(crate) fn bound(run: &Run, block: &Entry<'_>, bytes: &[u8]) -> bool {
    let lift = run.root.level / LIFT * LIFT;
    let stated = bytes
        .len()
        .checked_sub(CHECKSUM)
        .and_then(|end| u32_at(bytes, end));
    lift == 0 || (cfg!(feature = "observe") && lift == 2 * LIFT) || stated == Some(block.sum)
}

#[cfg(unix)]
impl Tree {
    /// The index of a part being written, whose leaf entries carry their blocks' sums.
    pub(crate) fn part(wide: Rc<Wide>) -> Self {
        Self {
            depth: LIFT,
            wide: Some(wide),
            ..Self::default()
        }
    }
}

#[cfg(unix)]
impl BlockBuilder {
    /// As `finish_into`, for a part: appends the block into `out` and reuses `self.bytes`.
    pub(crate) fn finish_part_into(
        &mut self,
        at: u64,
        tree: &mut Tree,
        wide: Option<&Wide>,
        out: &mut Vec<u8>,
    ) -> Result<(), Refusal> {
        let sum = append_checksum(&mut self.bytes, wide);
        let (first, _) = any_entry(&mut self.bytes.as_slice())
            .ok_or_else(|| damage("missing first run block entry"))?;
        let mut named = [0; FILTER + CHECKSUM];
        named[..FILTER].copy_from_slice(&self.filter);
        named[FILTER..].copy_from_slice(&sum.to_le_bytes());
        tree.push(first, at, self.bytes.len(), &named);
        out.extend_from_slice(&self.bytes);
        self.filter = [0; FILTER];
        self.bytes.clear();
        if self.bytes.capacity() > BLOCK_BYTES {
            self.bytes = Vec::new();
        }
        Ok(())
    }
}

/// The top bit of an entry's place in its block: the entry holds a pointer.
#[cfg(unix)]
pub(crate) const TAG: usize = !(usize::MAX >> 1);
/// A request a part held as a pointer is marked `POINTED - position`.
#[cfg(unix)]
pub(crate) const POINTED: usize = HELD - 1;
/// A part's entry whose value length has this bit holds a pointer of `POINTER` bytes in
/// place of its value (LLP 1172.026.004.002.002 §2.2).
#[cfg(unix)]
pub(crate) const POINTER_FLAG: u32 = 1 << 31;
#[cfg(unix)]
pub(crate) const POINTER: usize = 20;

#[cfg(unix)]
fn flagged(bytes: &[u8]) -> bool {
    u32_at(bytes, 2).is_some_and(|size| size != u32::MAX && size & POINTER_FLAG != 0)
}

/// `TAG` where the entry `left` begins with holds a pointer in a part.
#[cfg(unix)]
pub(crate) fn pointer_tag(run: &Run, left: &[u8]) -> usize {
    if run.root.level >= LIFT && flagged(left) {
        TAG
    } else {
        0
    }
}

/// An entry of a part: format 1's, or a pointer, whose bytes are the value it answers.
#[cfg(unix)]
pub(crate) fn part_entry<'a>(
    run: &Run,
    bytes: &mut &'a [u8],
) -> Option<(&'a [u8], Option<&'a [u8]>)> {
    if run.root.level >= LIFT {
        any_entry(bytes)
    } else {
        decode_entry(bytes)
    }
}

#[cfg(unix)]
fn any_entry<'a>(bytes: &mut &'a [u8]) -> Option<(&'a [u8], Option<&'a [u8]>)> {
    if !flagged(bytes) {
        return decode_entry(bytes);
    }
    if u32_at(bytes, 2)? != POINTER_FLAG | POINTER as u32 {
        return None;
    }
    let key_size = u16::from_le_bytes(word(bytes, 0)?) as usize;
    let (key, rest) = bytes.get(ENTRY_HEADER..)?.split_at_checked(key_size)?;
    validate_key(key).ok()?;
    let (value, rest) = rest.split_at_checked(POINTER)?;
    *bytes = rest;
    Some((key, Some(value)))
}

#[cfg(unix)]
impl BlockBuilder {
    /// Adds a row holding `pointer` in place of its value.
    pub(crate) fn push_pointer(
        &mut self,
        key: &[u8],
        pointer: &[u8],
        hash: Option<u32>,
        wide: Option<&Wide>,
    ) {
        self.bytes.extend((key.len() as u16).to_le_bytes());
        self.bytes
            .extend((POINTER_FLAG | pointer.len() as u32).to_le_bytes());
        self.bytes.extend(key);
        self.bytes.extend(pointer);
        mark(&mut self.filter, hash.unwrap_or_else(|| hashed(key, wide)));
    }
}

#[cfg(unix)]
impl Cursor {
    /// Whether the entry the cursor is on holds a pointer.
    pub(crate) fn pointer(&self) -> bool {
        self.index
            .is_some_and(|index| self.data.entries[index].0 & TAG != 0)
    }

    /// Positions a loaded, ordered block within the query's bounds. A block crossing
    /// the trailing bound ends this part's walk.
    pub(crate) fn limit_block(
        &mut self,
        (lo_bound, hi_bound): (Bound<&[u8]>, Bound<&[u8]>),
    ) -> usize {
        if self.index.is_none() {
            return 0;
        }
        let length = self.data.len();
        let key = |at| self.data.entry(at).0;
        let first = match lo_bound {
            Bound::Included(lo) | Bound::Excluded(lo) => {
                let below = |at| match lo.cmp(key(at)) {
                    std::cmp::Ordering::Greater => true,
                    std::cmp::Ordering::Equal => matches!(lo_bound, Bound::Excluded(_)),
                    std::cmp::Ordering::Less => false,
                };
                if below(0) {
                    cut(1, length, below)
                } else {
                    0
                }
            }
            Bound::Unbounded => 0,
        };
        let end = match hi_bound {
            Bound::Included(hi) | Bound::Excluded(hi) if first < length => {
                let within = |at| match hi.cmp(key(at)) {
                    std::cmp::Ordering::Greater => true,
                    std::cmp::Ordering::Equal => matches!(hi_bound, Bound::Included(_)),
                    std::cmp::Ordering::Less => false,
                };
                if within(length - 1) {
                    length
                } else {
                    cut(first, length - 1, within)
                }
            }
            _ => length,
        };
        self.done |= if self.reverse {
            first != 0
        } else {
            end != length
        };
        self.index = (first < end).then(|| if self.reverse { end - 1 } else { first });
        end - first
    }

    pub(crate) fn finish_block(&mut self) {
        self.index = None;
    }
}

#[cfg(unix)]
fn cut(mut first: usize, mut end: usize, before: impl Fn(usize) -> bool) -> usize {
    while first < end {
        let middle = first + (end - first) / 2;
        if before(middle) {
            first = middle + 1;
        } else {
            end = middle;
        }
    }
    first
}

#[cfg(unix)]
impl Run {
    /// A descent from the root cannot read more than one page per level below it.
    pub(crate) fn index_read_bound(&self) -> u64 {
        ((real!(self.root.level) - 1) * BLOCK_BYTES) as u64
    }

    pub(crate) fn open_read_bound() -> u64 {
        HEADER + (FOOTER + BLOCK_BYTES) as u64
    }
}

#[cfg(unix)]
impl Cursor {
    /// Positions a forward maintenance cursor before admitting its next block read.
    /// On a yield the path already names that block, so resumption does not seek again.
    pub(crate) fn load_forward(
        &mut self,
        run: &Run,
        files: &mut impl FileLayer,
        (lo, hi): (Bound<&[u8]>, Bound<&[u8]>),
        positioned: &mut bool,
        room: impl Fn() -> u64,
    ) -> Result<bool, Refusal> {
        if !*positioned {
            if run.index_read_bound() > room() {
                return Ok(false);
            }
            let (cached, path) = (self.cached, &mut self.path);
            let mut seek = |seek| {
                run.seek(
                    files,
                    path,
                    seek,
                    cached,
                    #[cfg(test)]
                    Defect::None,
                )
            };
            let moved = if self.started {
                run.step(
                    files,
                    path,
                    false,
                    cached,
                    #[cfg(test)]
                    Defect::None,
                )?
            } else {
                let found = match lo {
                    Bound::Included(key) | Bound::Excluded(key) => seek(Seek::Key(key))?,
                    Bound::Unbounded => false,
                };
                found || seek(Seek::First)?
            };
            #[cfg(feature = "observe")]
            if !self.started {
                crate::observe::run();
            }
            self.started = true;
            if !moved {
                self.done = true;
                return Ok(true);
            }
            *positioned = true;
        }
        let (block, next) = self.path.block().ok_or_else(invalid)?;
        let within = match hi {
            Bound::Included(key) => block.first <= key,
            Bound::Excluded(key) => block.first < key,
            Bound::Unbounded => true,
        };
        if !within {
            self.done = true;
            *positioned = false;
            return Ok(true);
        }
        let at = block.offset;
        let length = block.length as u64;
        let Ahead(start, held, most) = &self.ahead;
        let held_block =
            length < *most as u64 && at >= *start && at + length <= *start + held.len() as u64;
        let remaining = room();
        if !held_block && length > remaining {
            return Ok(false);
        }
        let most = self.ahead.2;
        if !held_block {
            self.ahead.2 = most.min(remaining as usize);
        }
        let ahead = Some(&mut self.ahead).filter(|ahead| ahead.2 > 0);
        let read = run.read_block(
            files,
            &block,
            (next, self.wide.as_deref(), ahead),
            &mut self.data,
            self.cached,
            #[cfg(test)]
            Defect::None,
        );
        self.ahead.2 = most;
        read?;
        self.index = Some(0);
        *positioned = false;
        Ok(true)
    }
}

/// A checked block of equal-length keys and value pointers. The key length gives
/// every row's position without a separate offset table.
#[cfg(unix)]
pub(crate) struct PointerRows {
    key_bytes: std::num::NonZeroU16,
    filter: [u8; FILTER],
}

#[cfg(unix)]
impl PointerRows {
    pub(crate) fn checked(block: &Entry<'_>, bytes: &[u8]) -> Option<Self> {
        let data = bytes.get(..bytes.len().checked_sub(CHECKSUM)?)?;
        let header = data.get(..ENTRY_HEADER)?;
        let key_bytes = std::num::NonZeroU16::new(u16::from_le_bytes(word(header, 0)?))?;
        let width = ENTRY_HEADER + usize::from(key_bytes.get()) + POINTER;
        if u32_at(header, 2)? != POINTER_FLAG | POINTER as u32 || !data.len().is_multiple_of(width)
        {
            return None;
        }
        data.chunks_exact(width)
            .all(|row| row.starts_with(header))
            .then(|| Self {
                key_bytes,
                filter: block.filter.try_into().expect("a leaf filter"),
            })
    }

    /// The bytes were validated together with the filter. Check the current leaf's
    /// references and fences before using the positions in the immutable copy.
    pub(crate) fn matches(
        &self,
        bytes: &[u8],
        run: &Run,
        block: &Entry<'_>,
        next: Option<&[u8]>,
    ) -> bool {
        let end = bytes.len() - CHECKSUM;
        let key_bytes = usize::from(self.key_bytes.get());
        let key_end = ENTRY_HEADER + key_bytes;
        let width = key_end + POINTER;
        let count = end / width;
        let key = |n: usize| &bytes[n * width + ENTRY_HEADER..n * width + key_end];
        run.max_key >= key_bytes
            && block.filter == self.filter
            && bound(run, block, bytes)
            && block.first == key(0)
            && next.is_none_or(|next| key(count - 1) < next)
    }

    pub(crate) fn load(&self, bytes: &[u8], data: &mut DataBlock) {
        let key = usize::from(self.key_bytes.get());
        let width = ENTRY_HEADER + key + POINTER;
        let count = (bytes.len() - CHECKSUM) / width;
        data.entries.clear();
        data.entries.extend((0..count).map(|row| {
            let start = row * width + ENTRY_HEADER;
            (start | TAG, key, Some(POINTER), None)
        }));
        data.bytes.clear();
        data.bytes.extend_from_slice(bytes);
    }

    pub(crate) fn answer(
        &self,
        bytes: &[u8],
        group: &mut [(&[u8], usize)],
        answers: &mut [Option<Vec<u8>>],
    ) {
        let end = bytes.len() - CHECKSUM;
        let key_bytes = usize::from(self.key_bytes.get());
        let key_end = ENTRY_HEADER + key_bytes;
        let width = key_end + POINTER;
        let count = end / width;
        let key = |n: usize| &bytes[n * width + ENTRY_HEADER..n * width + key_end];
        for (asked, position) in group {
            let mut rows = 0..count;
            while rows.start < rows.end {
                let mid = rows.start + (rows.end - rows.start) / 2;
                match key(mid).cmp(asked) {
                    std::cmp::Ordering::Less => rows.start = mid + 1,
                    std::cmp::Ordering::Greater => rows.end = mid,
                    std::cmp::Ordering::Equal => {
                        answers[*position] =
                            Some(bytes[mid * width + key_end..(mid + 1) * width].to_vec());
                        *position = POINTED - *position;
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
#[path = "../../tests/checks/pointer_hits.rs"]
pub(crate) mod pointer_hits;
