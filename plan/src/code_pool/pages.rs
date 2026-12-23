//! Compressed storage and dispatch cache for products with owned code paging.
use super::{CodeSlice, SliceInner, CACHE_SLOTS, MIN_MATCH, PAGE_SHIFT, PAGE_SIZE, SHORT_BODY};
use alloc::{boxed::Box, vec::Vec};
#[cfg(not(exact_core_no_std))]
use core::panic::RefUnwindSafe;
use core::{fmt, ops::Range};

#[cfg(not(exact_core_no_std))]
pub(super) type SharedPage = alloc::sync::Arc<[u8]>;
#[cfg(exact_core_no_std)]
pub(super) type SharedPage = alloc::rc::Rc<[u8]>;

#[cfg(not(exact_core_no_std))]
pub(super) type SharedPaged = alloc::sync::Arc<dyn Pages + Send + Sync + RefUnwindSafe>;
#[cfg(exact_core_no_std)]
pub(super) type SharedPaged = alloc::rc::Rc<dyn Pages>;

#[cfg(not(exact_core_no_std))]
type CacheLock = std::sync::Mutex<PageCache>;
#[cfg(exact_core_no_std)]
type CacheLock = core::cell::RefCell<PageCache>;

#[cfg(not(exact_core_no_std))]
type OnceBox = std::sync::OnceLock<Box<[u8]>>;
#[cfg(exact_core_no_std)]
type OnceBox = core::cell::OnceCell<Box<[u8]>>;

/// A body of at most [`SHORT_BODY`] bytes, or a free slot when `len` is 0.
#[derive(Clone, Copy, Default)]
struct Short {
    offset: u32,
    len: u8,
    bytes: [u8; SHORT_BODY],
}

/// The fewest slots of a table of short bodies.
const MIN_SHORT: usize = 64;

/// Short bodies by offset, in a table with linear probing. A turn reads the literals of each
/// node it renders, and the compiler stores a literal once, where the app first uses it. One
/// screen can therefore read a few bytes from more pages than the page cache holds.
struct ShortBodies {
    table: Vec<Short>,
    used: usize,
    /// The most slots the table may have: a power of two, or 0 to keep no bodies.
    limit: usize,
}

impl ShortBodies {
    /// The slot that holds the body at `offset`, or the free slot it would take.
    fn slot(&self, offset: u32) -> usize {
        let mask = self.table.len() - 1;
        let mut slot = (offset.wrapping_mul(0x9e37_79b1) >> 16) as usize & mask;
        while self.table[slot].len != 0 && self.table[slot].offset != offset {
            slot = (slot + 1) & mask;
        }
        slot
    }

    fn bytes(&self) -> usize {
        core::mem::size_of_val(&self.table[..])
    }

    fn get(&self, offset: u32, len: usize) -> Option<CodeSlice<'static>> {
        if self.table.is_empty() {
            return None;
        }
        let held = self.table[self.slot(offset)];
        (held.len as usize >= len).then_some(CodeSlice {
            inner: SliceInner::Short {
                len: len as u8,
                bytes: held.bytes,
            },
        })
    }

    fn insert(&mut self, body: Short) {
        // Keep a quarter of the slots free, so that a probe is short and ends.
        if (self.used + 1) * 4 > self.table.len() * 3 {
            let slots = (self.table.len() * 2).clamp(MIN_SHORT, self.limit);
            // A full table starts again: the next turn reads its own bodies back.
            let kept = if self.table.len() == slots {
                self.table.fill(Short::default());
                Vec::new()
            } else {
                core::mem::replace(&mut self.table, alloc::vec![Short::default(); slots])
            };
            self.used = 0;
            for body in kept.into_iter().filter(|b| b.len != 0) {
                self.insert(body);
            }
        }
        let slot = self.slot(body.offset);
        self.used += usize::from(self.table[slot].len == 0);
        self.table[slot] = body;
    }
}

struct PageCache {
    pages: [u32; CACHE_SLOTS],
    ticks: [u64; CACHE_SLOTS],
    slots: [Option<SharedPage>; CACHE_SLOTS],
    clock: u64,
    live_bytes: usize,
    occupied: usize,
    capacity: usize,
    /// Whether the pages in use have outnumbered the slots, so that short bodies are kept.
    evicted: bool,
    short: ShortBodies,
}

impl PageCache {
    /// A cache of at most `budget` bytes, which hold a page at least. Whole pages come first,
    /// and short bodies may take what no page can use.
    fn new(budget: usize) -> Self {
        let capacity = (budget / PAGE_SIZE).min(CACHE_SLOTS);
        let spare = (budget - capacity * PAGE_SIZE) / core::mem::size_of::<Short>();
        Self {
            pages: [u32::MAX; CACHE_SLOTS],
            ticks: [0; CACHE_SLOTS],
            slots: core::array::from_fn(|_| None),
            clock: 0,
            live_bytes: 0,
            occupied: 0,
            capacity,
            evicted: false,
            short: ShortBodies {
                table: Vec::new(),
                used: 0,
                limit: if spare < MIN_SHORT {
                    0
                } else {
                    1 << spare.ilog2()
                },
            },
        }
    }

    /// The slot of `page`, which is now the page read last.
    #[inline]
    fn touch(&mut self, page: u32) -> Option<usize> {
        let idx = self.pages[..self.occupied]
            .iter()
            .position(|&id| id == page)?;
        self.clock = self.clock.wrapping_add(1);
        self.ticks[idx] = self.clock;
        Some(idx)
    }

    #[inline]
    fn get(&mut self, page: u32) -> Option<SharedPage> {
        self.touch(page).and_then(|idx| self.slots[idx].clone())
    }

    /// The short body at `at` of its page, if the table or the page cache holds it. A page
    /// counts as read when the table answers for it, so that the reads of one thread never
    /// decompress more pages in total than a pool without the table would.
    fn read_short(&mut self, offset: u32, at: Range<usize>) -> Option<CodeSlice<'static>> {
        let idx = self.touch(offset >> PAGE_SHIFT);
        if let Some(body) = self.short.get(offset, at.len()) {
            return Some(body);
        }
        let page = self.slots[idx?].clone()?;
        self.keep_short(&page, offset, at.clone());
        Some(CodeSlice::from_page(page, at.start, at.end))
    }

    fn keep_short(&mut self, page: &SharedPage, offset: u32, at: Range<usize>) {
        if !self.evicted || self.short.limit == 0 {
            return;
        }
        let mut bytes = [0; SHORT_BODY];
        bytes[..at.len()].copy_from_slice(&page[at.clone()]);
        self.short.insert(Short {
            offset,
            len: at.len() as u8,
            bytes,
        });
    }

    fn insert(&mut self, page: u32, bytes: SharedPage) -> SharedPage {
        if let Some(existing) = self.get(page) {
            return existing;
        }
        let slot = if self.occupied < self.capacity {
            let empty = self.occupied;
            self.occupied += 1;
            empty
        } else {
            self.evicted = true;
            let mut victim = 0;
            let mut oldest = self.ticks[0];
            for (i, &tick) in self.ticks[..self.occupied].iter().enumerate().skip(1) {
                if tick < oldest {
                    oldest = tick;
                    victim = i;
                }
            }
            if let Some(prev) = self.slots[victim].take() {
                self.live_bytes -= prev.len();
            }
            victim
        };
        self.clock = self.clock.wrapping_add(1);
        self.pages[slot] = page;
        self.ticks[slot] = self.clock;
        self.live_bytes += bytes.len();
        self.slots[slot] = Some(bytes.clone());
        bytes
    }
}

// Only the optional compressor constructs this trait object. A flat product
// has no references to the page readers or the cache destructor.
pub(crate) trait Pages: fmt::Debug {
    fn data(&self) -> &PagedCode;
    fn write_all(&self, out: &mut Vec<u8>);
    fn to_vec(&self) -> Vec<u8>;
    fn eq_slice(&self, other: &[u8]) -> bool;
    fn eq_paged(&self, other: &PagedCode) -> bool;
    fn get(&self, offset: usize, len: usize) -> Option<CodeSlice<'_>>;
    fn validate_range(
        &self,
        start: usize,
        len: usize,
        last: &mut Option<(usize, SharedPage)>,
    ) -> Option<CodeSlice<'_>>;
    fn materialize(&self) -> &[u8];
}

pub(crate) struct PagedCode {
    len: usize,
    offsets: Box<[u32]>,
    payload: Box<[u8]>,
    cache: CacheLock,
    materialized: OnceBox,
}

impl Pages for PagedCode {
    fn data(&self) -> &PagedCode {
        self
    }

    /// Borrow or reconstruct `offset..offset + len` without materializing the pool.
    fn get(&self, offset: usize, len: usize) -> Option<CodeSlice<'_>> {
        let (page, start) = (offset >> PAGE_SHIFT, offset & (PAGE_SIZE - 1));
        let short = (1..=SHORT_BODY).contains(&len)
            && start + len <= PAGE_SIZE
            && offset.checked_add(len)? <= self.len
            && self.stored_page(page).len() != self.raw_page_len(page);
        if !short {
            return self.get_with(offset, len, |i| self.load_page(i));
        }
        let at = start..start + len;
        let held = self.with_cache(|c| c.read_short(offset as u32, at.clone()));
        held.or_else(|| {
            let bytes = self.decompress(page);
            self.with_cache(|c| {
                let bytes = c.insert(page as u32, bytes);
                c.keep_short(&bytes, offset as u32, at.clone());
                Some(CodeSlice::from_page(bytes, at.start, at.end))
            })
        })
    }

    fn validate_range(
        &self,
        start: usize,
        len: usize,
        last: &mut Option<(usize, SharedPage)>,
    ) -> Option<CodeSlice<'_>> {
        self.get_with(start, len, |i| {
            if let Some((index, page)) = last {
                if *index == i {
                    return page.clone();
                }
            }
            let page = self.decompress(i);
            *last = Some((i, page.clone()));
            page
        })
    }

    /// Stream every uncompressed byte into `out` without polluting the hot-page cache.
    fn write_all(&self, out: &mut Vec<u8>) {
        let base = out.len();
        out.resize(base + self.len, 0);
        let mut pos = base;
        for page_idx in 0..self.page_count() {
            let raw_len = self.raw_page_len(page_idx);
            let stored = self.stored_page(page_idx);
            let dst = &mut out[pos..pos + raw_len];
            if stored.len() == raw_len {
                dst.copy_from_slice(stored);
            } else {
                let ok = lz4_decompress_block(stored, dst);
                assert!(ok, "internally compressed bytecode page must decode");
            }
            pos += raw_len;
        }
    }

    /// Reconstruct a fresh uncompressed copy without populating the legacy cache.
    fn to_vec(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write_all(&mut out);
        out
    }

    /// Compare uncompressed bytes against a flat slice without filling the hot cache.
    fn eq_slice(&self, other: &[u8]) -> bool {
        if self.len != other.len() {
            return false;
        }
        let mut scratch = [0u8; PAGE_SIZE];
        let mut pos = 0;
        for page_idx in 0..self.page_count() {
            let slice = self.read_page_uncached(page_idx, &mut scratch);
            if &other[pos..pos + slice.len()] != slice {
                return false;
            }
            pos += slice.len();
        }
        true
    }

    /// Compare two paged pools byte-for-byte without filling the hot cache.
    fn eq_paged(&self, other: &Self) -> bool {
        if self.len != other.len {
            return false;
        }
        if self.offsets == other.offsets && self.payload == other.payload {
            return true;
        }
        let mut a = [0u8; PAGE_SIZE];
        let mut b = [0u8; PAGE_SIZE];
        for page_idx in 0..self.page_count() {
            if self.read_page_uncached(page_idx, &mut a)
                != other.read_page_uncached(page_idx, &mut b)
            {
                return false;
            }
        }
        true
    }

    /// Legacy fallback for callers using `Plan::code(&self, c) -> &[u8]`.
    fn materialize(&self) -> &[u8] {
        self.materialized
            .get_or_init(|| self.to_vec().into_boxed_slice())
    }
}

impl fmt::Debug for PagedCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PagedCode")
            .field("len", &self.len)
            .field("pages", &self.page_count())
            .field("compressed_bytes", &self.compressed_bytes())
            .finish()
    }
}

impl PagedCode {
    pub(super) fn try_compress(raw: &[u8]) -> Option<Self> {
        let (offsets, payload, hot) = super::compress(raw)?;
        Some(Self {
            len: raw.len(),
            offsets: offsets.into_boxed_slice(),
            payload: payload.into_boxed_slice(),
            cache: CacheLock::new(PageCache::new(hot)),
            materialized: OnceBox::new(),
        })
    }

    pub(super) fn into_shared(self) -> SharedPaged {
        #[cfg(not(exact_core_no_std))]
        {
            alloc::sync::Arc::new(self)
        }
        #[cfg(exact_core_no_std)]
        {
            alloc::rc::Rc::new(self)
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn page_count(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    #[inline]
    pub(crate) fn compressed_bytes(&self) -> usize {
        self.payload.len() + self.offsets.len() * core::mem::size_of::<u32>()
    }

    /// Total heap bytes currently held by compressed pages, offset table,
    /// cached pages, short bodies, and any legacy materialized buffer.
    pub(crate) fn owned_bytes(&self) -> usize {
        let cached = self.with_cache(|c| c.live_bytes + c.short.bytes());
        let flat = self.materialized.get().map_or(0, |b| b.len());
        self.compressed_bytes() + cached + flat
    }

    /// Number of decompressed pages currently resident in the bounded hot-page cache.
    pub(crate) fn cached_pages(&self) -> usize {
        self.with_cache(|c| c.occupied)
    }

    /// Whether the legacy contiguous buffer was ever materialized.
    pub(crate) fn is_materialized(&self) -> bool {
        self.materialized.get().is_some()
    }

    fn get_with(
        &self,
        offset: usize,
        len: usize,
        mut load: impl FnMut(usize) -> SharedPage,
    ) -> Option<CodeSlice<'_>> {
        let end = offset.checked_add(len)?;
        if end > self.len {
            return None;
        }
        if len == 0 {
            return Some(CodeSlice::borrowed(&[]));
        }
        let first_page = offset >> PAGE_SHIFT;
        let last_page = (end - 1) >> PAGE_SHIFT;
        if first_page == last_page {
            let page_off = offset & (PAGE_SIZE - 1);
            let stored = self.stored_page(first_page);
            if stored.len() == self.raw_page_len(first_page) {
                return Some(CodeSlice::borrowed(&stored[page_off..page_off + len]));
            }
            let page = load(first_page);
            return Some(CodeSlice::from_page(page, page_off, page_off + len));
        }
        let mut out = Vec::with_capacity(len);
        let mut pos = offset;
        for page_idx in first_page..=last_page {
            let page_start = page_idx << PAGE_SHIFT;
            let local_start = pos - page_start;
            let take = (end - pos).min(self.raw_page_len(page_idx) - local_start);
            let stored = self.stored_page(page_idx);
            if stored.len() == self.raw_page_len(page_idx) {
                out.extend_from_slice(&stored[local_start..local_start + take]);
            } else {
                let page = load(page_idx);
                out.extend_from_slice(&page[local_start..local_start + take]);
            }
            pos += take;
        }
        Some(CodeSlice::owned(out))
    }

    #[inline]
    fn raw_page_len(&self, page_idx: usize) -> usize {
        let start = page_idx << PAGE_SHIFT;
        (self.len - start).min(PAGE_SIZE)
    }

    #[inline]
    fn stored_page(&self, page_idx: usize) -> &[u8] {
        let start = self.offsets[page_idx] as usize;
        let end = self.offsets[page_idx + 1] as usize;
        &self.payload[start..end]
    }

    fn read_page_uncached<'a>(
        &'a self,
        page_idx: usize,
        scratch: &'a mut [u8; PAGE_SIZE],
    ) -> &'a [u8] {
        let raw_len = self.raw_page_len(page_idx);
        let stored = self.stored_page(page_idx);
        if stored.len() == raw_len {
            return stored;
        }
        let dst = &mut scratch[..raw_len];
        let ok = lz4_decompress_block(stored, dst);
        assert!(ok, "internally compressed bytecode page must decode");
        dst
    }

    fn load_page(&self, page_idx: usize) -> SharedPage {
        let key = page_idx as u32;
        if let Some(hit) = self.with_cache(|c| c.get(key)) {
            return hit;
        }
        let page = self.decompress(page_idx);
        self.with_cache(|c| c.insert(key, page))
    }

    fn decompress(&self, page_idx: usize) -> SharedPage {
        #[cfg(test)]
        super::tests::DECOMPRESSED.set(super::tests::DECOMPRESSED.get() + 1);
        let raw_len = self.raw_page_len(page_idx);
        let stored = self.stored_page(page_idx);
        let mut scratch = [0u8; PAGE_SIZE];
        let ok = lz4_decompress_block(stored, &mut scratch[..raw_len]);
        assert!(ok, "internally compressed bytecode page must decode");
        SharedPage::from(&scratch[..raw_len])
    }

    #[cfg(not(exact_core_no_std))]
    #[inline]
    fn with_cache<R>(&self, f: impl FnOnce(&mut PageCache) -> R) -> R {
        let mut guard = self
            .cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&mut guard)
    }

    #[cfg(exact_core_no_std)]
    #[inline]
    fn with_cache<R>(&self, f: impl FnOnce(&mut PageCache) -> R) -> R {
        f(&mut self.cache.borrow_mut())
    }
}

/// Decompress one LZ4-framed block into `dst`, checking exact output length `dst.len()`.
pub(crate) fn lz4_decompress_block(src: &[u8], dst: &mut [u8]) -> bool {
    let src_len = src.len();
    let dst_len = dst.len();
    let mut ip = 0usize;
    let mut wp = 0usize;
    while ip < src_len {
        let token = src[ip];
        ip += 1;
        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                if ip >= src_len {
                    return false;
                }
                let extra = src[ip] as usize;
                ip += 1;
                let Some(next) = lit_len.checked_add(extra) else {
                    return false;
                };
                lit_len = next;
                if extra != 255 {
                    break;
                }
            }
        }
        let Some(src_end) = ip.checked_add(lit_len) else {
            return false;
        };
        let Some(dst_end) = wp.checked_add(lit_len) else {
            return false;
        };
        if src_end > src_len || dst_end > dst_len {
            return false;
        }
        if lit_len <= 16 && ip + 16 <= src_len && wp + 16 <= dst_len {
            let chunk: [u8; 16] = src[ip..ip + 16].try_into().unwrap();
            dst[wp..wp + 16].copy_from_slice(&chunk);
        } else {
            dst[wp..dst_end].copy_from_slice(&src[ip..src_end]);
        }
        ip = src_end;
        wp = dst_end;
        if ip == src_len {
            break;
        }
        if ip + 2 > src_len {
            return false;
        }
        let offset = u16::from_le_bytes([src[ip], src[ip + 1]]) as usize;
        ip += 2;
        if offset == 0 || offset > wp {
            return false;
        }
        let mut match_len = ((token & 0x0f) as usize) + MIN_MATCH;
        if (token & 0x0f) == 15 {
            loop {
                if ip >= src_len {
                    return false;
                }
                let extra = src[ip] as usize;
                ip += 1;
                let Some(next) = match_len.checked_add(extra) else {
                    return false;
                };
                match_len = next;
                if extra != 255 {
                    break;
                }
            }
        }
        let Some(match_end) = wp.checked_add(match_len) else {
            return false;
        };
        if match_end > dst_len {
            return false;
        }
        let start = wp - offset;
        if offset >= 16 && match_end + 16 <= dst_len {
            let mut s = start;
            let mut d = wp;
            while d < match_end {
                let chunk: [u8; 16] = dst[s..s + 16].try_into().unwrap();
                dst[d..d + 16].copy_from_slice(&chunk);
                s += 16;
                d += 16;
            }
        } else if offset >= 8 && match_end + 8 <= dst_len {
            let mut s = start;
            let mut d = wp;
            while d < match_end {
                let chunk: [u8; 8] = dst[s..s + 8].try_into().unwrap();
                dst[d..d + 8].copy_from_slice(&chunk);
                s += 8;
                d += 8;
            }
        } else if offset >= match_len {
            dst.copy_within(start..start + match_len, wp);
        } else if offset == 1 {
            let fill = dst[start];
            dst[wp..match_end].fill(fill);
        } else {
            let mut cur = wp;
            let mut copied = offset;
            dst.copy_within(start..wp, cur);
            cur += copied;
            while cur < match_end {
                let take = (match_end - cur).min(copied);
                dst.copy_within(start..start + take, cur);
                cur += take;
                copied += take;
            }
        }
        wp = match_end;
    }
    wp == dst_len && ip == src_len
}
