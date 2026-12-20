//! Little-endian descriptor records. Offsets are relative to the payload.
//! The 12-byte header and each 12-byte directory entry keep word fields aligned.
use crate::CoreFault::{self, MalformedRecord};
use alloc::{boxed::Box, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableDesc {
    pub tag: u16,
    pub key_size: u16,
    pub row_size: u16,
    pub row_align: u16,
}

const INLINE_KEY: usize = 22;
#[derive(Clone, Debug)]
enum KeyBytes {
    Inline(u8, [u8; INLINE_KEY]),
    Heap(Box<[u8]>),
}
impl KeyBytes {
    const EMPTY: Self = Self::Inline(0, [0; INLINE_KEY]);
    fn from_slice(key: &[u8]) -> Result<Self, CoreFault> {
        if key.len() <= INLINE_KEY {
            let mut buf = [0u8; INLINE_KEY];
            buf[..key.len()].copy_from_slice(key);
            return Ok(Self::Inline(key.len() as u8, buf));
        }
        let mut v = Vec::new();
        v.try_reserve_exact(key.len())?;
        v.extend_from_slice(key);
        Ok(Self::Heap(v.into_boxed_slice()))
    }
    #[inline]
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Inline(len, b) => &b[..usize::from(*len)],
            Self::Heap(b) => b,
        }
    }
}
const _: () = assert!(core::mem::size_of::<KeyBytes>() <= 24);

#[derive(Clone, Debug)]
struct Entry {
    key: KeyBytes,
    value: usize,
}
#[derive(Clone, Debug)]
enum Bucket {
    One(Entry),
    Many(Vec<Entry>),
}
const _: () = assert!(core::mem::size_of::<Bucket>() <= 32);
impl Bucket {
    fn entries(&self) -> &[Entry] {
        match self {
            Self::One(e) => core::slice::from_ref(e),
            Self::Many(v) => v,
        }
    }
    fn entries_mut(&mut self) -> &mut [Entry] {
        match self {
            Self::One(e) => core::slice::from_mut(e),
            Self::Many(v) => v,
        }
    }
    fn push(&mut self, entry: Entry) -> Result<(), CoreFault> {
        match self {
            Self::One(existing) => {
                let mut v = Vec::new();
                v.try_reserve_exact(2)?;
                let empty = Entry {
                    key: KeyBytes::EMPTY,
                    value: 0,
                };
                v.push(core::mem::replace(existing, empty));
                v.push(entry);
                *self = Self::Many(v);
            }
            Self::Many(v) => {
                v.try_reserve(1)?;
                v.push(entry);
            }
        }
        Ok(())
    }
    fn remove_at(&mut self, i: usize) -> (usize, bool) {
        match self {
            Self::One(e) => (e.value, true),
            Self::Many(v) => {
                let value = v.swap_remove(i).value;
                if v.len() == 1 {
                    *self = Self::One(v.pop().unwrap());
                }
                (value, false)
            }
        }
    }
}

#[derive(Clone, Default)]
struct Work(#[cfg(debug_assertions)] core::cell::Cell<u64>);
impl Work {
    fn get(&self) -> u64 {
        #[cfg(debug_assertions)]
        return self.0.get();
        #[cfg(not(debug_assertions))]
        0
    }
    fn add(&self, _n: u64) {
        #[cfg(debug_assertions)]
        self.0.set(self.0.get() + _n);
    }
    #[inline]
    fn find(&self, entries: &[Entry], key: &[u8]) -> Option<usize> {
        entries.iter().position(|e| {
            self.add(1);
            e.key.as_slice() == key
        })
    }
}

/// A bounded-depth hash directory grows one collision bucket at a time.
#[derive(Clone)]
pub struct KeyedIndex {
    seed: u64,
    #[cfg(test)]
    forced_hash: Option<u64>,
    work: Work,
    buckets: crate::directory::Directory<Bucket>,
}
impl KeyedIndex {
    pub fn new(session_seed: u64) -> Self {
        Self {
            seed: session_seed,
            #[cfg(test)]
            forced_hash: None,
            work: Work::default(),
            buckets: Default::default(),
        }
    }
    /// Hashed bytes, directory requests and collision probes.
    pub fn operations(&self) -> u64 {
        self.work.get()
    }
    fn hash(&self, key: &[u8]) -> u64 {
        #[cfg(test)]
        if let Some(hash) = self.forced_hash {
            return hash;
        }
        self.work.add(1 + key.len() as u64);
        fn mix(mut x: u64) -> u64 {
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
            x ^ (x >> 31)
        }
        let mut hash = mix(self.seed ^ key.len() as u64);
        for chunk in key.chunks(8) {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            hash = mix(hash ^ u64::from_le_bytes(word));
        }
        hash
    }
    pub fn lookup(&self, key: &[u8]) -> Option<usize> {
        let entries = self.buckets.get(self.hash(key))?.entries();
        Some(entries[self.work.find(entries, key)?].value)
    }
    pub fn insert(&mut self, key: &[u8], value: usize) -> Result<(), CoreFault> {
        self.upsert(key, value, false)
    }
    pub(crate) fn increment(&mut self, key: &[u8]) -> Result<(), CoreFault> {
        self.upsert(key, 1, true)
    }
    fn upsert(&mut self, key: &[u8], value: usize, add: bool) -> Result<(), CoreFault> {
        let hash = self.hash(key);
        if let Some(bucket) = self.buckets.get_mut(hash) {
            if let Some(i) = self.work.find(bucket.entries(), key) {
                if !add {
                    return Err(MalformedRecord);
                }
                bucket.entries_mut()[i].value += value;
                return Ok(());
            }
            bucket.push(Entry {
                key: KeyBytes::from_slice(key)?,
                value,
            })
        } else {
            let entry = Entry {
                key: KeyBytes::from_slice(key)?,
                value,
            };
            self.buckets.put(hash, Bucket::One(entry));
            Ok(())
        }
    }
    pub fn erase(&mut self, key: &[u8]) -> Option<usize> {
        let hash = self.hash(key);
        let bucket = self.buckets.get_mut(hash)?;
        let i = self.work.find(bucket.entries(), key)?;
        let (value, empty) = bucket.remove_at(i);
        if empty {
            self.buckets.remove(hash);
        }
        Some(value)
    }
    pub(crate) fn decrement(&mut self, key: &[u8]) {
        let hash = self.hash(key);
        let bucket = self.buckets.get_mut(hash).expect("live source key");
        let i = self
            .work
            .find(bucket.entries(), key)
            .expect("live source key");
        let slot = &mut bucket.entries_mut()[i].value;
        *slot -= 1;
        if *slot == 0 && bucket.remove_at(i).1 {
            self.buckets.remove(hash);
        }
    }
}

struct Slab {
    bytes: Vec<u8>,
    base: usize,
    occupied: u64,
}
pub struct ByteTable {
    desc: TableDesc,
    stride: usize,
    page_shift: u8,
    index: KeyedIndex,
    slabs: Vec<Option<Slab>>,
    free: Vec<usize>,
    next_slot: usize,
}
impl ByteTable {
    pub fn new(desc: TableDesc, session_seed: u64) -> Result<Self, CoreFault> {
        if desc.key_size == 0 || desc.row_size == 0 || !desc.row_align.is_power_of_two() {
            return Err(MalformedRecord);
        }
        let align = usize::from(desc.row_align);
        let stride = (usize::from(desc.row_size) + align - 1) & !(align - 1);
        // Fit up to 64 aligned rows in 4 KiB. A larger row gets a slab of its own.
        let page_shift = 12usize
            .saturating_sub(stride.next_power_of_two().trailing_zeros() as usize)
            .min(6) as u8;
        Ok(Self {
            desc,
            stride,
            page_shift,
            index: KeyedIndex::new(session_seed),
            slabs: Vec::new(),
            free: Vec::new(),
            next_slot: 0,
        })
    }
    fn address(&self, i: usize) -> (usize, usize) {
        (i >> self.page_shift, i & ((1usize << self.page_shift) - 1))
    }
    fn range(&self, slab: &Slab, slot: usize) -> core::ops::Range<usize> {
        let start = slab.base + slot * self.stride;
        start..start + usize::from(self.desc.row_size)
    }
    pub fn lookup(&self, key: &[u8]) -> Option<&[u8]> {
        let (p, slot) = self.address(self.index.lookup(key)?);
        let slab = self.slabs.get(p)?.as_ref()?;
        (slab.occupied & (1u64 << slot) != 0).then(|| &slab.bytes[self.range(slab, slot)])
    }
    pub fn insert(&mut self, key: &[u8], bytes: &[u8]) -> Result<(), CoreFault> {
        if key.len() != usize::from(self.desc.key_size)
            || bytes.len() != usize::from(self.desc.row_size)
        {
            return Err(MalformedRecord);
        }
        let i = self.free.last().copied().unwrap_or(self.next_slot);
        let (p, slot) = self.address(i);
        if p >= self.slabs.len() {
            self.slabs.try_reserve(p + 1 - self.slabs.len())?;
            self.slabs.resize_with(p + 1, || None);
        }
        let created = self.slabs[p].is_none();
        if created {
            let align = usize::from(self.desc.row_align);
            let size = (1usize << self.page_shift) * self.stride + align - 1;
            let mut buf = Vec::new();
            buf.try_reserve_exact(size)?;
            buf.resize(size, 0);
            let base = buf.as_ptr().align_offset(align);
            self.slabs[p] = Some(Slab {
                bytes: buf,
                base,
                occupied: 0,
            });
        }
        if let Err(err) = self.index.insert(key, i) {
            if created {
                self.slabs[p] = None;
            }
            return Err(err);
        }
        if self.free.pop().is_none() {
            self.next_slot += 1;
        }
        let range = self.range(self.slabs[p].as_ref().unwrap(), slot);
        let slab = self.slabs[p].as_mut().unwrap();
        slab.bytes[range].copy_from_slice(bytes);
        slab.occupied |= 1u64 << slot;
        Ok(())
    }
    pub fn update(&mut self, key: &[u8], bytes: &[u8]) -> Result<(), CoreFault> {
        if bytes.len() != usize::from(self.desc.row_size) {
            return Err(MalformedRecord);
        }
        let (p, slot) = self.address(self.index.lookup(key).ok_or(MalformedRecord)?);
        let slab = self
            .slabs
            .get_mut(p)
            .and_then(Option::as_mut)
            .filter(|s| s.occupied & (1u64 << slot) != 0)
            .ok_or(MalformedRecord)?;
        let start = slab.base + slot * self.stride;
        slab.bytes[start..start + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }
    pub fn erase(&mut self, key: &[u8]) -> Result<(), CoreFault> {
        let live = self.next_slot - self.free.len();
        if live > 1 {
            self.free.try_reserve(1)?;
        }
        let i = self.index.erase(key).ok_or(MalformedRecord)?;
        if live == 1 {
            self.slabs = Vec::new();
            self.free = Vec::new();
            self.next_slot = 0;
            return Ok(());
        }
        let (p, slot) = self.address(i);
        let slab = self.slabs[p].as_mut().unwrap();
        slab.occupied &= !(1u64 << slot);
        if slab.occupied == 0 {
            self.slabs[p] = None;
            while self.slabs.last().is_some_and(Option::is_none) {
                self.slabs.pop();
            }
            if self.slabs.capacity() > 8 && self.slabs.len() * 4 <= self.slabs.capacity() {
                self.slabs.shrink_to_fit();
            }
        }
        self.free.push(i);
        Ok(())
    }
    pub fn copy(&self, key: &[u8], dest: &mut [u8]) -> Result<(), CoreFault> {
        let row = self
            .lookup(key)
            .filter(|r| r.len() == dest.len())
            .ok_or(MalformedRecord)?;
        dest.copy_from_slice(row);
        Ok(())
    }
    /// One upsert or erase against the receiver's table of the same tag.
    pub fn encode_delta(&self, key: &[u8], out: &mut Vec<u8>) -> Result<(), CoreFault> {
        if key.len() != usize::from(self.desc.key_size) {
            return Err(MalformedRecord);
        }
        let row = self.lookup(key);
        out.try_reserve(3 + key.len() + row.map_or(0, |r| r.len()))?;
        out.extend_from_slice(&self.desc.tag.to_le_bytes());
        out.push(u8::from(row.is_some()));
        out.extend_from_slice(key);
        if let Some(row) = row {
            out.extend_from_slice(row);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WireKind {
    Bool = 1,
    U32,
    I64,
    Bytes,
    Utf8,
    Null,
}
#[derive(Clone, Copy, Debug)]
pub struct FieldDesc {
    pub id: u16,
    pub wire_kind: WireKind,
    pub offset: u16,
    pub max_len: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct TypeDesc {
    pub tag: u16,
    pub version: u16,
    pub fields: &'static [FieldDesc],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldValue<'a> {
    Null,
    Bool(bool),
    U32(u32),
    I64(i64),
    Bytes(&'a [u8]),
    Utf8(&'a str),
}
impl FieldValue<'_> {
    fn width(self) -> (WireKind, usize) {
        match self {
            Self::Null => (WireKind::Null, 0),
            Self::Bool(_) => (WireKind::Bool, 1),
            Self::U32(_) => (WireKind::U32, 4),
            Self::I64(_) => (WireKind::I64, 8),
            Self::Bytes(b) => (WireKind::Bytes, b.len()),
            Self::Utf8(s) => (WireKind::Utf8, s.len()),
        }
    }
    fn write(self, b: &mut [u8]) {
        match self {
            Self::Null => (),
            Self::Bool(v) => b[0] = v.into(),
            Self::U32(v) => b.copy_from_slice(&v.to_le_bytes()),
            Self::I64(v) => b.copy_from_slice(&v.to_le_bytes()),
            Self::Bytes(v) => b.copy_from_slice(v),
            Self::Utf8(v) => b.copy_from_slice(v.as_bytes()),
        }
    }
}
fn span(
    f: &FieldDesc,
    kind: WireKind,
    len: usize,
    prev_end: usize,
) -> Result<core::ops::Range<usize>, CoreFault> {
    let offset = usize::from(f.offset);
    let fixed = match kind {
        WireKind::Bool => 1,
        WireKind::U32 => 4,
        WireKind::I64 => 8,
        _ => 0,
    };
    if (kind == WireKind::Null && len != 0)
        || kind != f.wire_kind
        || len > f.max_len as usize
        || offset < prev_end
        || (fixed != 0 && (len != fixed || !offset.is_multiple_of(fixed)))
    {
        return Err(MalformedRecord);
    }
    Ok(offset..offset.checked_add(len).ok_or(MalformedRecord)?)
}
fn prefix(desc: &TypeDesc) -> Result<usize, CoreFault> {
    if desc.fields.len() > u16::MAX as usize || desc.fields.windows(2).any(|f| f[0].id >= f[1].id) {
        return Err(MalformedRecord);
    }
    // Align the start of the payload even when it contains 64-bit fields.
    Ok((12 + desc.fields.len() * 12).next_multiple_of(8))
}
#[derive(Default)]
pub struct BinaryCodec {
    #[cfg(debug_assertions)]
    fields_decoded: u64,
}
impl BinaryCodec {
    pub fn fields_decoded(&self) -> u64 {
        #[cfg(debug_assertions)]
        return self.fields_decoded;
        #[cfg(not(debug_assertions))]
        0
    }
    pub fn encode(&self, desc: &TypeDesc, values: &[FieldValue<'_>]) -> Result<Vec<u8>, CoreFault> {
        let start = prefix(desc)?;
        if values.len() != desc.fields.len() {
            return Err(MalformedRecord);
        }
        let mut end = 0;
        for (f, v) in desc.fields.iter().zip(values) {
            let (kind, len) = v.width();
            end = span(f, kind, len, end)?.end;
        }
        let length = u32::try_from(end).map_err(|_| MalformedRecord)?;
        let total = start.checked_add(end).ok_or(MalformedRecord)?;
        let mut out = Vec::new();
        out.try_reserve_exact(total)?;
        out.resize(total, 0);
        out[..2].copy_from_slice(&desc.tag.to_le_bytes());
        out[2..4].copy_from_slice(&desc.version.to_le_bytes());
        out[4..6].copy_from_slice(&(values.len() as u16).to_le_bytes());
        out[8..12].copy_from_slice(&length.to_le_bytes());
        for (i, (f, v)) in desc.fields.iter().zip(values).enumerate() {
            let entry = 12 + 12 * i;
            let (kind, len) = v.width();
            out[entry..entry + 2].copy_from_slice(&f.id.to_le_bytes());
            out[entry + 2] = kind as u8;
            out[entry + 4..entry + 8].copy_from_slice(&u32::from(f.offset).to_le_bytes());
            out[entry + 8..entry + 12].copy_from_slice(&(len as u32).to_le_bytes());
            let pos = start + usize::from(f.offset);
            v.write(&mut out[pos..pos + len]);
        }
        Ok(out)
    }
    #[inline]
    fn parse<'a>(
        desc: &TypeDesc,
        bytes: &'a [u8],
        scratch: &mut [FieldValue<'a>],
    ) -> Result<RecordView<'a>, CoreFault> {
        let start = prefix(desc)?;
        let (header, body) = bytes.split_at_checked(start).ok_or(MalformedRecord)?;
        let body_len = u32::try_from(body.len()).map_err(|_| MalformedRecord)?;
        if header[..2] != desc.tag.to_le_bytes()
            || header[2..4] != desc.version.to_le_bytes()
            || header[4..6] != (desc.fields.len() as u16).to_le_bytes()
            || header[6..8] != [0, 0]
            || header[8..12] != body_len.to_le_bytes()
            || header[12 + 12 * desc.fields.len()..]
                .iter()
                .any(|&b| b != 0)
        {
            return Err(MalformedRecord);
        }
        let mut end = 0;
        let directory = &header[12..12 + 12 * desc.fields.len()];
        for (i, (e, f)) in directory.chunks_exact(12).zip(desc.fields).enumerate() {
            if e[..2] != f.id.to_le_bytes()
                || e[2] != f.wire_kind as u8
                || e[3] != 0
                || e[4..8] != u32::from(f.offset).to_le_bytes()
            {
                return Err(MalformedRecord);
            }
            let range = span(f, f.wire_kind, word(&e[8..])? as usize, end)?;
            let data = body.get(range.clone()).ok_or(MalformedRecord)?;
            if body[end..range.start].iter().any(|&b| b != 0) {
                return Err(MalformedRecord);
            }
            let parsed = value(f.wire_kind, data)?;
            if let Some(field) = scratch.get_mut(i) {
                *field = parsed;
            }
            end = range.end;
        }
        if end != body.len() {
            return Err(MalformedRecord);
        }
        Ok(RecordView {
            directory,
            body,
            fields: desc.fields,
        })
    }
    pub fn validate<'a>(desc: &TypeDesc, bytes: &'a [u8]) -> Result<RecordView<'a>, CoreFault> {
        Self::parse(desc, bytes, &mut [])
    }
    pub fn decode<'a>(
        &mut self,
        desc: &TypeDesc,
        bytes: &'a [u8],
    ) -> Result<Vec<FieldValue<'a>>, CoreFault> {
        // Keep short records in one pass without reserving output for malformed input.
        let mut scratch = [FieldValue::Null; 8];
        let view = Self::parse(desc, bytes, &mut scratch)?;
        let mut result = Vec::new();
        let count = desc.fields.len();
        result.try_reserve_exact(count)?;
        result.extend_from_slice(&scratch[..count.min(scratch.len())]);
        if count > scratch.len() {
            result.extend(view.fields().skip(scratch.len()));
        }
        #[cfg(debug_assertions)]
        {
            self.fields_decoded = self.fields_decoded.saturating_add(result.len() as u64);
        }
        Ok(result)
    }
}
/// A borrowed record is constructed only after every field has passed validation.
pub struct RecordView<'a> {
    directory: &'a [u8],
    body: &'a [u8],
    fields: &'static [FieldDesc],
}
impl<'a> RecordView<'a> {
    pub fn fields(&self) -> impl Iterator<Item = FieldValue<'a>> + '_ {
        self.directory
            .chunks_exact(12)
            .zip(self.fields)
            .map(|(e, f)| {
                let pos = usize::from(f.offset);
                let len = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
                value(f.wire_kind, &self.body[pos..pos + len]).expect("validated immutable record")
            })
    }
}
fn word(bytes: &[u8]) -> Result<u32, CoreFault> {
    bytes
        .try_into()
        .map(u32::from_le_bytes)
        .map_err(|_| MalformedRecord)
}
fn value(kind: WireKind, data: &[u8]) -> Result<FieldValue<'_>, CoreFault> {
    Ok(match kind {
        WireKind::Null => FieldValue::Null,
        WireKind::Bool => FieldValue::Bool(match data {
            [0] => false,
            [1] => true,
            _ => return Err(MalformedRecord),
        }),
        WireKind::U32 => FieldValue::U32(word(data)?),
        WireKind::I64 => FieldValue::I64(
            data.try_into()
                .map(i64::from_le_bytes)
                .map_err(|_| MalformedRecord)?,
        ),
        WireKind::Utf8 => {
            FieldValue::Utf8(core::str::from_utf8(data).map_err(|_| MalformedRecord)?)
        }
        WireKind::Bytes => FieldValue::Bytes(data),
    })
}

#[cfg(test)]
#[path = "codec_tests.rs"]
mod tests;
