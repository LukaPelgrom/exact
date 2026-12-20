//! Bounded FIFO formatter cache with borrowed-key hashing so warm lookups allocate nothing.

use crate::catalogue::{
    DateTimeOptions, ListKind, ListWidth, NumberNotation, NumberOptions, NumberStyle, PluralKind,
    RelativeNumeric, RelativeUnit, RelativeWidth, MAX_FORMATTER_CACHE_ENTRIES,
};

pub struct BoundedCache<K, V> {
    hashes: Vec<u64>,
    pub(crate) entries: Vec<(K, V)>,
    oldest: usize,
}

impl<K, V> Default for BoundedCache<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<O: PartialEq + Clone, V> BoundedCache<(String, O), V> {
    /// Look up a formatter before parsing the locale or allocating its canonical key.
    pub fn get_or_try_insert_locale(
        &mut self,
        tag: &str,
        options: &O,
        build: impl FnOnce(&icu_locale_core::Locale) -> Result<V, String>,
    ) -> Result<&V, String> {
        let lookup =
            |hash, name: &str| self.find(hash, |(loc, opts)| loc == name && opts == options);
        if let Some(i) = lookup(fnv_str(FNV_OFFSET, tag), tag) {
            return Ok(&self.entries[i].1);
        }
        let (canonical, locale) = crate::catalogue::canonicalize_locale_for_cache(tag, true)?;
        let hash = fnv_str(FNV_OFFSET, canonical.as_str());
        if let Some(i) = lookup(hash, canonical.as_str()) {
            return Ok(&self.entries[i].1);
        }
        let value = build(&locale)?;
        let i = self.insert(hash, (canonical.into_string(), options.clone()), value);
        Ok(&self.entries[i].1)
    }
}

impl<K, V> BoundedCache<K, V> {
    pub(crate) fn new() -> Self {
        Self {
            hashes: Vec::new(),
            entries: Vec::new(),
            oldest: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub(crate) fn find(&self, hash: u64, mut matches: impl FnMut(&K) -> bool) -> Option<usize> {
        for (idx, &h) in self.hashes.iter().enumerate() {
            if h == hash && matches(&self.entries[idx].0) {
                return Some(idx);
            }
        }
        None
    }

    #[inline]
    pub(crate) fn get_by(&self, hash: u64, matches: impl FnMut(&K) -> bool) -> Option<&V> {
        self.find(hash, matches).map(|idx| &self.entries[idx].1)
    }

    pub(crate) fn insert(&mut self, hash: u64, key: K, val: V) -> usize
    where
        K: PartialEq,
    {
        if let Some(idx) = self.find(hash, |k| *k == key) {
            self.entries[idx].1 = val;
            return idx;
        }
        if self.entries.len() == MAX_FORMATTER_CACHE_ENTRIES {
            // Replace the oldest formatter in place so eviction moves no other formatter.
            let idx = self.oldest;
            self.oldest = (idx + 1) % MAX_FORMATTER_CACHE_ENTRIES;
            self.hashes[idx] = hash;
            self.entries[idx] = (key, val);
            return idx;
        }
        let idx = self.entries.len();
        self.hashes.push(hash);
        self.entries.push((key, val));
        idx
    }
}

pub(crate) const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[inline]
fn fnv_bytes(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

#[inline]
pub(crate) fn fnv_str(h: u64, s: &str) -> u64 {
    fnv_bytes(fnv_bytes(h, s.as_bytes()), &[0xff])
}

#[inline]
fn fnv_u8(mut h: u64, v: u8) -> u64 {
    h ^= u64::from(v);
    h.wrapping_mul(FNV_PRIME)
}

#[inline]
pub(crate) fn canonical_notation(style: &NumberStyle, notation: NumberNotation) -> NumberNotation {
    match (style, notation) {
        (NumberStyle::Currency { .. }, NumberNotation::CompactLong) => NumberNotation::CompactShort,
        _ => notation,
    }
}

#[inline]
pub(crate) fn hash_number_key(locale: &str, options: &NumberOptions) -> u64 {
    let mut h = fnv_str(FNV_OFFSET, locale);
    let notation = canonical_notation(&options.style, options.notation);
    h = fnv_u8(h, notation as u8);
    h = fnv_u8(h, u8::from(options.use_grouping));
    match &options.style {
        NumberStyle::Decimal => fnv_u8(h, 0),
        NumberStyle::Percent => fnv_u8(h, 1),
        NumberStyle::Currency { code, display } => {
            h = fnv_u8(h, 2);
            h = fnv_u8(h, *display as u8);
            for b in code.bytes() {
                h = fnv_u8(h, b.to_ascii_uppercase());
            }
            h
        }
    }
}

#[inline]
pub(crate) fn number_opts_match(cached: &NumberOptions, raw: &NumberOptions) -> bool {
    if cached.use_grouping != raw.use_grouping
        || cached.notation != canonical_notation(&raw.style, raw.notation)
    {
        return false;
    }
    match (&cached.style, &raw.style) {
        (NumberStyle::Decimal, NumberStyle::Decimal) => true,
        (NumberStyle::Percent, NumberStyle::Percent) => true,
        (
            NumberStyle::Currency {
                code: kc,
                display: kd,
            },
            NumberStyle::Currency { code, display },
        ) => kd == display && kc.eq_ignore_ascii_case(code),
        _ => false,
    }
}

#[inline]
pub(crate) fn hash_date_key(locale: &str, options: &DateTimeOptions, has_tz: bool) -> u64 {
    let mut h = fnv_str(FNV_OFFSET, locale);
    h = fnv_u8(h, options.date_style.map_or(0xff, |s| s as u8));
    h = fnv_u8(h, options.time_style.map_or(0xff, |s| s as u8));
    h = fnv_u8(h, u8::from(has_tz));
    fnv_bytes(h, &options.components.pack())
}

#[inline]
pub(crate) fn hash_plural_key(locale: &str, kind: PluralKind) -> u64 {
    fnv_u8(fnv_str(FNV_OFFSET, locale), kind as u8)
}

#[inline]
pub(crate) fn hash_list_key(locale: &str, kind: ListKind, width: ListWidth) -> u64 {
    fnv_u8(fnv_u8(fnv_str(FNV_OFFSET, locale), kind as u8), width as u8)
}

#[inline]
pub(crate) fn hash_relative_key(
    locale: &str,
    unit: RelativeUnit,
    width: RelativeWidth,
    numeric: RelativeNumeric,
) -> u64 {
    let h = fnv_str(FNV_OFFSET, locale);
    fnv_u8(fnv_u8(fnv_u8(h, unit as u8), width as u8), numeric as u8)
}
