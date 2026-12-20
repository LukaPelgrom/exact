//! Bounds-checked little-endian reading and writing for the plan codec.
//!
//! Every read reports the exact shortfall; nothing indexes a slice it has not
//! measured first. The kernel handles EXWF independently.

use crate::PlanError;
use alloc::{borrow::ToOwned, collections::BTreeSet, string::String, vec::Vec};
#[cfg(not(exact_mac_calls))]
pub(crate) use core::str::from_utf8;
#[cfg(exact_mac_calls)]
pub(crate) use simdutf8::compat::from_utf8;

/// Most rows, strings, or pool bytes one count may announce; a hostile count
/// is refused before anything is allocated from it. 64 Mi: a large app's code
/// pool passes 16 MiB, and `count` also refuses any count over the bytes left.
pub const MAX_COUNT: usize = 1 << 26;

/// Most elements reserved up front from an announced count; a larger count
/// grows the vector as elements actually decode, so a short payload cannot
/// make the decoder reserve more than it will ever fill.
pub const RESERVE: usize = 1024;

/// A cursor over a byte slice.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    /// Start at byte 0.
    #[inline]
    pub fn new(bytes: &'a [u8]) -> Self {
        Self::at(bytes, 0)
    }

    #[inline]
    pub(crate) fn at(bytes: &'a [u8], pos: usize) -> Self {
        Reader { bytes, pos }
    }

    /// Bytes not yet read.
    #[inline]
    pub fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    /// How many of `n` announced elements, each at least `each` bytes
    /// encoded, to reserve up front: what the bytes left could hold, so a
    /// short payload reserves no more than it fills and a whole one reserves
    /// exactly, with no slack from growing.
    #[inline]
    pub fn reserve(&self, n: usize, each: usize) -> usize {
        n.min(self.remaining() / each.max(1))
    }

    /// Current offset.
    #[inline]
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Whether everything has been read.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    /// Take `n` bytes.
    #[inline]
    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], PlanError> {
        if self.remaining() < n {
            return Err(PlanError::Truncated {
                needed: n,
                available: self.remaining(),
            });
        }
        let out = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    /// A count that will be allocated from: bounded before it is trusted.
    #[inline]
    pub fn count(&mut self) -> Result<usize, PlanError> {
        let n = self.u32()? as usize;
        if n > MAX_COUNT || n > self.remaining() {
            return Err(PlanError::BadCount(n as u32));
        }
        Ok(n)
    }

    /// The next byte, not read.
    #[inline]
    pub fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    /// One byte.
    #[inline]
    pub fn u8(&mut self) -> Result<u8, PlanError> {
        Ok(self.bytes(1)?[0])
    }

    /// Little-endian u16.
    #[inline]
    pub fn u16(&mut self) -> Result<u16, PlanError> {
        Ok(u16::from_le_bytes(self.bytes(2)?.try_into().unwrap()))
    }

    /// Little-endian u32.
    #[inline]
    pub fn u32(&mut self) -> Result<u32, PlanError> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }

    /// Little-endian i32.
    #[inline]
    pub fn i32(&mut self) -> Result<i32, PlanError> {
        Ok(i32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }

    /// Little-endian u64.
    #[inline]
    pub fn u64(&mut self) -> Result<u64, PlanError> {
        Ok(u64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }

    /// Little-endian f64.
    #[inline]
    pub fn f64(&mut self) -> Result<f64, PlanError> {
        Ok(f64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }

    /// A length-prefixed UTF-8 string.
    #[inline]
    pub fn string(&mut self) -> Result<String, PlanError> {
        self.str().map(str::to_owned)
    }

    /// A length-prefixed UTF-8 string, borrowed from the input.
    #[inline]
    pub fn str(&mut self) -> Result<&'a str, PlanError> {
        let n = self.count()?;
        let bytes = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        from_utf8(bytes).map_err(|_| PlanError::BadUtf8)
    }
}

/// A reader that keeps its first error. Every read after it gives zero and
/// reads nothing, so a decoder reads whole rows with no branch per field,
/// then [`Sticky::finish`] returns the error the first failing read (or
/// [`Sticky::fail`]) would have returned at once.
#[derive(Debug)]
pub struct Sticky<'a> {
    r: Reader<'a>,
    error: Option<PlanError>,
}

impl<'a> Sticky<'a> {
    /// Continue from `r`.
    pub fn new(r: Reader<'a>) -> Self {
        Sticky { r, error: None }
    }

    /// Whether a read has failed.
    pub fn failed(&self) -> bool {
        self.error.is_some()
    }

    /// Record `error` unless one came first, and go on with `placeholder`.
    pub fn fail<T>(&mut self, error: PlanError, placeholder: T) -> T {
        self.error.get_or_insert(error);
        placeholder
    }

    fn read<T: Default>(
        &mut self,
        read: impl FnOnce(&mut Reader<'a>) -> Result<T, PlanError>,
    ) -> T {
        if self.error.is_some() {
            return T::default();
        }
        read(&mut self.r).unwrap_or_else(|error| self.fail(error, T::default()))
    }

    /// [`Reader::position`].
    pub fn position(&self) -> usize {
        self.r.position()
    }

    /// [`Reader::reserve`].
    pub fn reserve(&self, n: usize, each: usize) -> usize {
        self.r.reserve(n, each)
    }

    /// Take a whole table only when all its rows fit. Otherwise leave
    /// the cursor in place for field-by-field error reporting.
    pub(crate) fn table(&mut self, n: usize, width: usize) -> Option<&'a [u8]> {
        self.r.bytes(n.checked_mul(width)?).ok()
    }

    /// Skip complete rows. Leave a partial row for the field decoder.
    pub(crate) fn skip_rows(&mut self, n: usize, width: usize) -> bool {
        let whole = self.reserve(n, width);
        self.read(|r| r.bytes(whole * width).map(|_| ()));
        whole == n
    }

    /// [`Reader::count`]; zero after a failure.
    #[inline(never)]
    pub fn count(&mut self) -> usize {
        self.read(Reader::count)
    }

    /// [`Reader::u8`].
    #[inline(never)]
    pub fn u8(&mut self) -> u8 {
        self.read(Reader::u8)
    }

    /// [`Reader::u16`].
    #[inline(never)]
    pub fn u16(&mut self) -> u16 {
        self.read(Reader::u16)
    }

    /// [`Reader::u32`].
    #[inline(never)]
    pub fn u32(&mut self) -> u32 {
        self.read(Reader::u32)
    }

    /// [`Reader::i32`].
    #[inline(never)]
    pub fn i32(&mut self) -> i32 {
        self.read(Reader::i32)
    }

    /// [`Reader::f64`].
    #[inline(never)]
    pub fn f64(&mut self) -> f64 {
        self.read(Reader::f64)
    }

    /// The reader, or the first error.
    pub fn finish(self) -> Result<Reader<'a>, PlanError> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.r),
        }
    }
}

/// A growable little-endian byte buffer.
#[derive(Debug, Default, Clone)]
pub struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    /// A writer with `cap` bytes reserved up front.
    #[inline]
    pub(crate) fn with_capacity(cap: usize) -> Self {
        Writer {
            buf: Vec::with_capacity(cap),
        }
    }

    #[inline]
    pub(crate) fn push_op(&mut self, op: u8, tail: &[u8]) {
        if self.buf.is_empty() {
            self.buf.reserve((1 + tail.len()).max(16));
        }
        self.buf.push(op);
        self.buf.extend_from_slice(tail);
    }

    /// The bytes.
    pub fn into_vec(self) -> Vec<u8> {
        self.buf
    }

    /// Bytes written so far.
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// Whether nothing has been written.
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Raw bytes.
    #[inline]
    pub fn bytes(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(b);
    }

    #[inline]
    pub(crate) fn extend_with(&mut self, f: impl FnOnce(&mut Vec<u8>)) {
        f(&mut self.buf);
    }

    /// One byte.
    #[inline]
    pub fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    /// Little-endian u16.
    #[inline]
    pub fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Little-endian u32.
    #[inline]
    pub fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Little-endian i32.
    #[inline]
    pub fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Little-endian u64.
    #[inline]
    pub fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Little-endian f64.
    #[inline]
    pub fn f64(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// A length-prefixed UTF-8 string.
    #[inline]
    pub fn string(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.bytes(s.as_bytes());
    }
}

/// Inline-first stack with heap overflow for small working sets.
#[derive(Debug)]
pub(crate) struct SmallStack<T: Copy, const N: usize> {
    buf: [T; N],
    len: usize,
    extra: Vec<T>,
}

impl<T: Copy + Default, const N: usize> Default for SmallStack<T, N> {
    #[inline]
    fn default() -> Self {
        Self {
            buf: [T::default(); N],
            len: 0,
            extra: Vec::new(),
        }
    }
}

impl<T: Copy, const N: usize> SmallStack<T, N> {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0 && self.extra.is_empty()
    }

    #[inline]
    pub(crate) fn push(&mut self, v: T) -> usize {
        let len = self.len;
        if len < N {
            self.buf[len] = v;
            self.len += 1;
            len
        } else {
            let id = N + self.extra.len();
            self.extra.push(v);
            id
        }
    }

    #[inline]
    pub(crate) fn pop(&mut self) -> Option<T> {
        self.extra.pop().or_else(|| {
            self.len = self.len.checked_sub(1)?;
            Some(self.buf[self.len])
        })
    }

    #[inline]
    pub(crate) fn get(&self, i: usize) -> T {
        if i < N {
            self.buf[..self.len][i]
        } else {
            self.extra[i - N]
        }
    }

    #[inline]
    pub(crate) fn set(&mut self, i: usize, v: T) {
        if i < N {
            self.buf[..self.len][i] = v;
        } else {
            self.extra[i - N] = v;
        }
    }

    #[inline]
    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        self.buf[..self.len].iter().chain(&self.extra)
    }
}

/// Inline-first set with `BTreeSet` overflow for small deduplication tables.
pub(crate) struct SmallSet<T: Copy + Ord, const N: usize> {
    buf: [T; N],
    len: usize,
    heap: BTreeSet<T>,
}

impl<T: Copy + Ord + Default, const N: usize> Default for SmallSet<T, N> {
    #[inline]
    fn default() -> Self {
        Self {
            buf: [T::default(); N],
            len: 0,
            heap: BTreeSet::new(),
        }
    }
}

impl<T: Copy + Ord, const N: usize> SmallSet<T, N> {
    #[inline]
    pub(crate) fn insert(&mut self, val: T) -> bool {
        if !self.heap.is_empty() {
            self.heap.insert(val)
        } else if self.buf[..self.len].contains(&val) {
            false
        } else if self.len < N {
            self.buf[self.len] = val;
            self.len += 1;
            true
        } else {
            self.heap.extend(self.buf);
            self.heap.insert(val)
        }
    }
}
