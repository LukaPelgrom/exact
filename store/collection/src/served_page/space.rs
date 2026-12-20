//! The load spaces of a paged collection (LLP 1172.026.005, pages).
//!
//! A load writes its records, order entries, coverage and fields apart in one space. Space 0
//! is the collection's own families `C7/01` to `C7/06`; space g ≥ 1 holds the same families
//! under `C7/0A/g`. The checkpoint names the space every read sees and the space an
//! unfinished reload stages in, so a reload publishes by naming another space. A retired
//! space is deleted in bounded slices from its job `C7/0B/g`.

use crate::{
    storage::{collection_prefix, range, span_range},
    store_refusal,
};
use exact_collection_api::{CollectionId, Refusal, Size, DELETE_RECORD_BYTES, LOG_RECORD_HEADER};
use exact_store_api::{
    Batch, Bound, Durability, Operation, Range, Refusal as StoreRefusal, Space, Store,
    ENTRY_HEADER_BYTES,
};
use std::{borrow::Cow, cell::Cell};

/// `C7/0A/g/family/...`: the families of space g.
const SPACES: u8 = 0x0A;
/// `C7/0B/g`: a retired space owed to reclaim, valued by the last key deleted.
const JOBS: u8 = 0x0B;
/// A load writes families 01 to 06; 07 is the collection's layout and stays put.
const FAMILIES: std::ops::Range<u8> = 1..7;
/// `C7/0A/g/07/page`: the receipt of a staged page of space g. No space stores a layout,
/// so the receipts follow its families and leave with them.
const RECEIPTS: u8 = FAMILIES.end;
/// The most keys one reclaim slice examines.
const SLICE_KEYS: usize = 1_000;

/// The page port's store. Reads see one space; commits are written as the port built them.
pub(crate) struct Spaces<S> {
    store: S,
    prefix: [u8; 6],
    space: Cell<u32>,
}

impl<S: Store> Spaces<S> {
    pub(super) fn new(store: S, collection: CollectionId) -> Self {
        Self {
            store,
            prefix: collection_prefix(collection),
            space: Cell::new(0),
        }
    }

    pub(super) fn inner(&self) -> &S {
        &self.store
    }

    pub(super) fn into_inner(self) -> S {
        self.store
    }

    /// Reads from now on see `space`.
    pub(super) fn show(&self, space: u32) {
        self.space.set(space);
    }

    /// Run `read` with reads seeing `space`, then show the space shown before.
    pub(super) fn within<T>(&self, space: u32, read: impl FnOnce(&Self) -> T) -> T {
        let shown = self.space.replace(space);
        let result = read(self);
        self.space.set(shown);
        result
    }
}

impl<S> Spaces<S> {
    /// The key a key of the collection's own families has in the shown space. A range may
    /// end at the layout key, which then ends the space.
    fn rename<'k>(&self, key: &'k [u8], end: bool) -> Option<Cow<'k, [u8]>> {
        let space = self.space.get();
        let rest = key.strip_prefix(self.prefix.as_slice())?;
        let family = *rest.first()?;
        let renamed = FAMILIES.contains(&family) || (end && *rest == [FAMILIES.end]);
        (space != 0 && renamed).then(|| Cow::Owned(named(self.prefix, space, rest)))
    }

    fn key<'k>(&self, key: &'k [u8]) -> Cow<'k, [u8]> {
        self.rename(key, false).unwrap_or(Cow::Borrowed(key))
    }

    /// Both bounds renamed, or a range that does not reach the renamed families.
    fn bounds<'k>(&self, range: Range<'k>) -> Result<Bounds<'k>, StoreRefusal> {
        let mut renamed = 0;
        let mut each = |bound: Bound<&'k [u8]>| match bound {
            Bound::Included(key) | Bound::Excluded(key) => {
                let name = self.rename(key, true).inspect(|_| renamed += 1);
                let key = name.unwrap_or(Cow::Borrowed(key));
                match bound {
                    Bound::Included(_) => Bound::Included(key),
                    _ => Bound::Excluded(key),
                }
            }
            Bound::Unbounded => Bound::Unbounded,
        };
        let bounds = [each(range.lo), each(range.hi)];
        let own = [FAMILIES.start, FAMILIES.end].map(|family| {
            let [a, b, c, d, e, f] = self.prefix;
            [a, b, c, d, e, f, family]
        });
        let reaches = |bounds: &[Bound<Cow<'k, [u8]>>; 2]| {
            let above = match &bounds[0] {
                Bound::Unbounded => true,
                Bound::Included(lo) | Bound::Excluded(lo) => **lo < own[1][..],
            };
            let below = match &bounds[1] {
                Bound::Unbounded => true,
                Bound::Included(hi) | Bound::Excluded(hi) => **hi > own[0][..],
            };
            above && below
        };
        match renamed {
            0 if self.space.get() != 0 && reaches(&bounds) => Err(crossing()),
            1 => Err(crossing()),
            _ => Ok((bounds, renamed == 2)),
        }
    }
}

type Bounds<'k> = ([Bound<Cow<'k, [u8]>>; 2], bool);

fn borrow<'b>(bound: &'b Bound<Cow<'_, [u8]>>) -> Bound<&'b [u8]> {
    match bound {
        Bound::Included(key) => Bound::Included(key),
        Bound::Excluded(key) => Bound::Excluded(key),
        Bound::Unbounded => Bound::Unbounded,
    }
}

fn crossing() -> StoreRefusal {
    StoreRefusal::HostFailure("a range crosses a load space".into())
}

fn named(prefix: [u8; 6], space: u32, rest: &[u8]) -> Vec<u8> {
    [&prefix[..], &[SPACES], &space.to_be_bytes(), rest].concat()
}

impl<S: Store> Store for Spaces<S> {
    fn opened_durable(&self) -> bool {
        self.store.opened_durable()
    }

    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, StoreRefusal> {
        self.store.get(&self.key(key))
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Vec<u8>>>, StoreRefusal> {
        if self.space.get() == 0 {
            return self.store.get_many(keys);
        }
        let keys: Vec<_> = keys.iter().map(|key| self.key(key)).collect();
        let keys: Vec<&[u8]> = keys.iter().map(|key| &**key).collect();
        self.store.get_many(&keys)
    }

    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), StoreRefusal> {
        let ([lo, hi], renamed) = self.bounds(range)?;
        let physical = Range {
            lo: borrow(&lo),
            hi: borrow(&hi),
            ..range
        };
        if !renamed {
            return self.store.range(physical, visit);
        }
        // The visitor sees each key as the collection's own family names it.
        let skip = self.prefix.len() + 5;
        let mut logical = self.prefix.to_vec();
        self.store.range(physical, &mut |key, value| {
            logical.truncate(self.prefix.len());
            logical.extend_from_slice(key.get(skip..).unwrap_or_default());
            visit(&logical, value)
        })
    }

    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), StoreRefusal> {
        self.store.commit(batch, durability)
    }

    fn maintain(&mut self) -> Result<bool, StoreRefusal> {
        self.store.maintain()
    }

    fn space(&self) -> Result<Space, StoreRefusal> {
        self.store.space()
    }
}

/// The key a collection key has in `space`: itself in space 0.
pub(super) fn physical(collection: CollectionId, space: u32, key: Vec<u8>) -> Vec<u8> {
    let prefix = collection_prefix(collection);
    let view = Spaces {
        store: (),
        prefix,
        space: Cell::new(space),
    };
    match view.rename(&key, false) {
        Some(renamed) => renamed.into_owned(),
        None => key,
    }
}

pub(super) fn job_key(collection: CollectionId, space: u32) -> Vec<u8> {
    let [a, b, c, d, e, f] = collection_prefix(collection);
    let [s0, s1, s2, s3] = space.to_be_bytes();
    vec![a, b, c, d, e, f, JOBS, s0, s1, s2, s3]
}

pub(super) fn receipt_key(collection: CollectionId, space: u32, page: u32) -> Vec<u8> {
    let [a, b, c, d, e, f] = collection_prefix(collection);
    let [s0, s1, s2, s3] = space.to_be_bytes();
    let [p0, p1, p2, p3] = page.to_be_bytes();
    vec![
        a, b, c, d, e, f, SPACES, s0, s1, s2, s3, RECEIPTS, p0, p1, p2, p3,
    ]
}

/// The first and end keys of every family of `space`, and of its receipts.
fn extent(collection: CollectionId, space: u32) -> [Vec<u8>; 2] {
    let prefix = collection_prefix(collection);
    match space {
        0 => [FAMILIES.start, FAMILIES.end].map(|family| [&prefix[..], &[family]].concat()),
        _ => [FAMILIES.start, RECEIPTS + 1].map(|family| named(prefix, space, &[family])),
    }
}

/// The count is the prefix of deletes that fits one reserved log record.
/// In delete-only mode the batch already contains just that prefix.
pub(super) fn slice(
    store: &impl Store,
    collection: CollectionId,
    live: [u32; 2],
    limit: usize,
    delete_only: bool,
) -> Result<Option<(Batch, Option<usize>)>, Refusal> {
    let [a, b, c, d, e, f] = collection_prefix(collection);
    let (lo, hi) = ([a, b, c, d, e, f, JOBS], [a, b, c, d, e, f, JOBS + 1]);
    let mut job = None;
    store
        .range(span_range(&lo, &hi, 1, false), &mut |key, value| {
            job = Some((key.to_vec(), value.to_vec()));
            false
        })
        .map_err(store_refusal)?;
    let Some((key, cursor)) = job else {
        return Ok(None);
    };
    let space = key
        .get(lo.len()..)
        .and_then(|space| <[u8; 4]>::try_from(space).ok())
        .map(u32::from_be_bytes)
        .ok_or(Refusal::DamagedStore)?;
    let [first, end] = extent(collection, space);
    if live.contains(&space)
        || !(cursor.is_empty() || (cursor.as_slice() >= first.as_slice() && cursor < end))
    {
        return Err(Refusal::DamagedStore);
    }
    let mut deletes = Vec::new();
    let mut charged = 0;
    let mut fitting = 0;
    let mut complete = true;
    let lo = if cursor.is_empty() {
        Bound::Included(&first[..])
    } else {
        Bound::Excluded(&cursor[..])
    };
    store
        .range(
            range(lo, Bound::Excluded(&end), SLICE_KEYS + 1, false),
            &mut |found, _| {
                let entry = ENTRY_HEADER_BYTES + found.len();
                let total = charged + entry + ENTRY_HEADER_BYTES + key.len() + found.len();
                let fits = LOG_RECORD_HEADER + charged + entry <= DELETE_RECORD_BYTES;
                if deletes.len() == SLICE_KEYS || total > limit || (delete_only && !fits) {
                    complete = false;
                    return false;
                }
                charged += entry;
                fitting += usize::from(fits);
                deletes.push(found.to_vec());
                true
            },
        )
        .map_err(store_refusal)?;
    if !complete && deletes.is_empty() {
        return Err(Refusal::OversizeBatch(Size {
            actual: (ENTRY_HEADER_BYTES * 2 + key.len() + end.len()) as u64,
            limit: limit as u64,
        }));
    }
    let record = LOG_RECORD_HEADER + charged + ENTRY_HEADER_BYTES + key.len();
    let part = (!complete || record > DELETE_RECORD_BYTES).then_some(fitting);
    let tail = if delete_only && part.is_some() {
        None
    } else if complete {
        Some(Operation::Delete(key))
    } else {
        Some(Operation::Put(key, deletes.last().unwrap().clone()))
    };
    let ops = deletes.into_iter().map(Operation::Delete).chain(tail);
    Ok(Some((Batch::new(ops).map_err(store_refusal)?, part)))
}

#[cfg(test)]
#[path = "space_tests.rs"]
mod tests;
