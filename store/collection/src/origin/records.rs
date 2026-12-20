use super::{store_reason, Origin};
use crate::storage::{family_bytes, ordered_bytes, range, read_primary, PrimaryRecord};
use exact_collection_api::{
    origin::*, Collection, Cut, Holding, Identity, Invalid, Key, Position, Scalar, Value, Wire,
};
use exact_store_api::{Batch, Bound, Operation, Store};

pub(super) const CATALOG_KEY: &[u8] = b"O\x01\x01";

pub(super) fn encode_head(head: OriginHead) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(if head.last_op.is_some() { 24 } else { 8 });
    bytes.extend_from_slice(&head.seq.to_be_bytes());
    if let Some(op) = head.last_op {
        bytes.extend_from_slice(&op.epoch.to_be_bytes());
        bytes.extend_from_slice(&op.counter.to_be_bytes());
    }
    bytes
}

pub(super) fn decode_head(bytes: Option<&[u8]>) -> Result<OriginHead, OriginRefusal> {
    use OriginRefusal::Damaged;
    let mut bytes = bytes.ok_or(Damaged)?;
    let seq = u64::read(&mut bytes).map_err(|_| Damaged)?;
    let last_op = match (seq, bytes.len()) {
        (0, 0) => None,
        (1.., 16) => Some(OperationId {
            epoch: u64::read(&mut bytes).map_err(|_| Damaged)?,
            counter: u64::read(&mut bytes).map_err(|_| Damaged)?,
        }),
        _ => return Err(Damaged),
    };
    Ok(OriginHead { seq, last_op })
}

pub(super) fn catalog(origin: &Origin<'_>) -> Result<Vec<u8>, Invalid> {
    let collection = origin.collection;
    let projected = !collection.key_ascending();
    let mut bytes = vec![if projected { 2 } else { 1 }];
    origin.names.0.to_owned().write(&mut bytes)?;
    origin.names.1.to_owned().write(&mut bytes)?;
    collection.id.write(&mut bytes)?;
    collection.shape.write(&mut bytes)?;
    collection.version.write(&mut bytes)?;
    bytes.push(match collection.holding {
        Holding::Resident => 0,
        Holding::Windowed => 1,
        Holding::Scoped => 2,
    });
    collection.primary[0].write(&mut bytes)?;
    u32::try_from(collection.fields.len())
        .map_err(|_| Invalid::Length)?
        .write(&mut bytes)?;
    for field in collection.fields {
        field.number.write(&mut bytes)?;
        bytes.push(match field.scalar {
            Scalar::Unsigned => 0,
            Scalar::Signed => 1,
            Scalar::Number => 2,
            Scalar::Boolean => 3,
            Scalar::Text => 4,
            Scalar::Bytes => 5,
        });
        field.nullable.write(&mut bytes)?;
    }
    if projected {
        collection.order[0].field.write(&mut bytes)?;
        collection.order[0].descending.write(&mut bytes)?;
    }
    Ok(bytes)
}

pub(super) fn check_catalog(origin: &Origin<'_>, installed: &[u8]) -> Result<(), OriginRefusal> {
    use OriginRefusal::*;
    if installed == catalog(origin).map_err(|_| Descriptor)? {
        return Ok(());
    }
    let mut bytes = installed;
    let projected = match u8::read(&mut bytes) {
        Ok(1) => false,
        Ok(2) => true,
        _ => return Err(Damaged),
    };
    let app_id = String::read(&mut bytes).map_err(|_| Damaged)?;
    let name = String::read(&mut bytes).map_err(|_| Damaged)?;
    let id = u32::read(&mut bytes).map_err(|_| Damaged)?;
    if collection_id(&app_id, &name) != Ok(id) || !shape_reads_whole(bytes, projected) {
        return Err(Damaged);
    }
    // Ownership first: two apps' ids can give one collection id.
    if app_id != origin.names.0 {
        let (app, name) = (app_id.into(), name.into());
        return Err(OtherApp { app, name });
    }
    if id == origin.collection.id && origin.names.1 != name {
        return Err(IdCollision);
    }
    Err(Descriptor)
}

/// Whether a catalog's shape record, after its names and id, reads whole: the shape,
/// version, a known holding, the primary field, then each six-byte field with a known
/// scalar, and the explicit projection for version 2. A count the bytes left cannot hold is refused before any
/// field is read.
fn shape_reads_whole(mut bytes: &[u8], projected: bool) -> bool {
    let known = |bytes: &mut &[u8], most: u8| matches!(u8::read(bytes), Ok(b) if b <= most);
    let head = u32::read(&mut bytes).is_ok() && u32::read(&mut bytes).is_ok();
    if !head || !known(&mut bytes, 2) || u32::read(&mut bytes).is_err() {
        return false;
    }
    let Ok(count) = u32::read(&mut bytes) else {
        return false;
    };
    if usize::try_from(count)
        .ok()
        .and_then(|n| n.checked_mul(6))
        .and_then(|n| n.checked_add(5 * usize::from(projected)))
        != Some(bytes.len())
    {
        return false;
    }
    (0..count).all(|_| {
        u32::read(&mut bytes).is_ok() && known(&mut bytes, 5) && bool::read(&mut bytes).is_ok()
    }) && (!projected || (u32::read(&mut bytes).is_ok() && bool::read(&mut bytes).is_ok()))
}

/// What a point does to its key's row: a put's or an add's encoded record, a set's named
/// fields, or a removal. A set's fields are boxed so the point is the size of `main`'s.
enum Change {
    Put(Vec<u8>),
    Set(Box<[(u32, Value)]>),
    Remove,
}

const _: () = assert!(std::mem::size_of::<Change>() == std::mem::size_of::<Option<Vec<u8>>>());

struct Point {
    primary: Vec<u8>,
    locator: Vec<u8>,
    change: Change,
    add: bool,
}

fn locator(collection: &Collection<'_>, position: &Position) -> Result<Vec<u8>, Invalid> {
    let pos = collection.position_key(position)?;
    Ok([&ordered_bytes(collection.id, 2)[..], &[0; 8], &pos].concat())
}

impl Point {
    fn new<const PROJECTED: bool>(
        collection: &Collection<'_>,
        write: Write,
        stamp: u64,
    ) -> Result<Self, Invalid> {
        let add = matches!(write, Write::Add(_));
        let at = |key: Key| Position {
            order: if PROJECTED { Vec::new() } else { key.clone() },
            key,
        };
        let (position, row, set) = match write {
            Write::Add(row) | Write::Put(row) => (collection.position(&row)?, Some(row), None),
            Write::Set { key, fields } => {
                collection.check_set(&fields)?;
                (at(key), None, Some(fields))
            }
            Write::Remove(key) => (at(key), None, None),
        };
        let primary = [
            &family_bytes(collection.id, 1)[..],
            &collection.key(&position.key)?,
        ]
        .concat();
        let locator = if !PROJECTED || row.is_some() {
            locator(collection, &position)?
        } else {
            Vec::new()
        };
        let change = match (row, set) {
            (Some(body), _) => {
                let identity = Identity {
                    collection: collection.id,
                    key: position.key.clone(),
                };
                let rec = PrimaryRecord {
                    body,
                    identity,
                    position,
                    generation: 0,
                    stamp,
                    apart: Vec::new(),
                };
                Change::Put(rec.encode(None)?)
            }
            (None, Some(fields)) => Change::Set(fields.into_boxed_slice()),
            (None, None) => Change::Remove,
        };
        Ok(Self {
            primary,
            locator,
            change,
            add,
        })
    }
}

struct Staged {
    key: Vec<u8>,
    kept: Option<PrimaryRecord>,
    locator: Vec<u8>,
    prior: bool,
    outcome: Option<Outcome>,
}

enum Outcome {
    Put(Vec<u8>),
    Remove,
}

pub(super) fn stage(
    origin: &Origin<'_>,
    store: &impl Store,
    writes: Vec<Write>,
    next: OriginHead,
) -> Result<Batch, OriginRefusal> {
    if let Some(links) = origin.links {
        return (links.stage)(origin, store, writes, next);
    }
    stage_ordered::<false, _>(origin, store, writes, next)
}

#[inline(never)]
pub(super) fn stage_ordered<const PROJECTED: bool, S: Store + ?Sized>(
    origin: &Origin<'_>,
    store: &S,
    writes: Vec<Write>,
    next: OriginHead,
) -> Result<Batch, OriginRefusal> {
    use OriginRefusal::*;
    let collection = origin.collection;
    let points: Vec<_> = writes
        .into_iter()
        .map(|write| Point::new::<PROJECTED>(collection, write, next.seq))
        .collect();
    let mut staged: Vec<Staged> = Vec::with_capacity(points.len());
    for p in points.iter().flatten() {
        if !staged.iter().any(|e| e.key == p.primary) {
            staged.push(Staged {
                key: p.primary.clone(),
                kept: None,
                locator: p.locator.clone(),
                prior: false,
                outcome: None,
            });
        }
    }
    let keys: Vec<_> = staged
        .iter()
        .flat_map(|e| {
            [e.key.as_slice(), e.locator.as_slice()]
                .into_iter()
                .take(2 - usize::from(PROJECTED))
        })
        .collect();
    let values = store.get_many(&keys).map_err(store_reason)?;
    if values.len() != keys.len() {
        return Err(Damaged);
    }
    let mut values = values.into_iter();
    for entry in &mut staged {
        let raw = values.next().ok_or(Damaged)?;
        let prior = read_primary(collection, &entry.key, raw.as_deref()).map_err(|_| Damaged)?;
        if !PROJECTED {
            let loc = values.next().ok_or(Damaged)?;
            if !matches!(
                (prior.is_some(), loc.as_deref()),
                (true, Some([])) | (false, None)
            ) {
                return Err(Damaged);
            }
        }
        if let Some(prior) = prior {
            check_primary(&prior, next.seq - 1)?;
            entry.prior = true;
            if PROJECTED {
                entry.locator = locator(collection, &prior.position).map_err(|_| Damaged)?;
            }
            if points
                .iter()
                .flatten()
                .any(|p| p.primary == entry.key && matches!(p.change, Change::Set(_)))
            {
                entry.kept = Some(prior);
            }
        }
    }
    let applied = apply_points::<PROJECTED>(collection, &mut staged, points, next.seq);
    let mut destinations = if PROJECTED {
        // A refused edit still has to certify the old locators of the rows it touched.
        projected_destinations(collection, store, &staged, applied.is_ok())?
    } else {
        Vec::new()
    }
    .into_iter();
    applied?;
    let mut operations = Vec::with_capacity(1 + staged.len() * 3);
    operations.push(Operation::Put(origin.head_key.clone(), encode_head(next)));
    for entry in staged {
        let destination = PROJECTED
            .then(|| {
                destinations
                    .next()
                    .expect("a destination for each staged row")
            })
            .flatten();
        match entry.outcome {
            Some(Outcome::Put(row)) => {
                if !PROJECTED {
                    operations.push(Operation::Put(entry.locator, Vec::new()));
                } else if let Some(at) = destination {
                    if entry.prior {
                        operations.push(Operation::Delete(entry.locator));
                    }
                    operations.push(Operation::Put(at, Vec::new()));
                }
                operations.push(Operation::Put(entry.key, row));
            }
            Some(Outcome::Remove) if entry.prior => {
                operations.push(Operation::Delete(entry.key));
                operations.push(Operation::Delete(entry.locator));
            }
            Some(Outcome::Remove) | None => {}
        }
    }
    Batch::new(operations).map_err(store_reason)
}

#[inline]
fn apply_points<const PROJECTED: bool>(
    collection: &Collection<'_>,
    staged: &mut [Staged],
    points: Vec<Result<Point, Invalid>>,
    stamp: u64,
) -> Result<(), OriginRefusal> {
    use OriginRefusal::*;
    for (index, point) in points.into_iter().enumerate() {
        let point = point.map_err(|reason| InvalidWrite { index, reason })?;
        let entry = staged
            .iter_mut()
            .find(|entry| entry.key == point.primary)
            .ok_or(Damaged)?;
        let exists = match entry.outcome {
            Some(Outcome::Put(_)) => true,
            Some(Outcome::Remove) => false,
            None => entry.prior,
        };
        if point.add && exists {
            return Err(KeyPresent { index });
        }
        entry.outcome = Some(match point.change {
            Change::Put(row) => Outcome::Put(row),
            Change::Set(fields) if exists => {
                // The row this edit last staged for the key, decoded now, or the stored row
                // the gather kept: never read again.
                let invalid = |reason| InvalidWrite { index, reason };
                let mut record = match &entry.outcome {
                    Some(Outcome::Put(row)) => PrimaryRecord::decode(row, None).map_err(invalid)?,
                    _ => entry.kept.take().ok_or(Damaged)?,
                };
                record.stamp = stamp;
                let fields = fields.into_vec();
                collection
                    .merge(&mut record.body, fields)
                    .map_err(invalid)?;
                if PROJECTED {
                    record.position = collection.position(&record.body).map_err(invalid)?;
                    collection.position_key(&record.position).map_err(invalid)?;
                }
                Outcome::Put(record.encode(None).map_err(invalid)?)
            }
            Change::Set(_) => return Err(KeyMissing { index }),
            Change::Remove => Outcome::Remove,
        });
    }
    Ok(())
}

fn projected_destinations(
    collection: &Collection<'_>,
    store: &(impl Store + ?Sized),
    staged: &[Staged],
    applied: bool,
) -> Result<Vec<Option<Vec<u8>>>, OriginRefusal> {
    use OriginRefusal::Damaged;
    let destinations = applied
        .then_some(staged)
        .unwrap_or_default()
        .iter()
        .map(|entry| {
            let Some(Outcome::Put(row)) = &entry.outcome else {
                return Ok(None);
            };
            let record = PrimaryRecord::decode(row, None).map_err(|_| Damaged)?;
            let at = locator(collection, &record.position).map_err(|_| Damaged)?;
            Ok((!entry.prior || at != entry.locator).then_some(at))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut keys: Vec<_> = staged
        .iter()
        .filter(|entry| entry.prior)
        .map(|entry| entry.locator.as_slice())
        .collect();
    let present = keys.len();
    keys.extend(destinations.iter().filter_map(Option::as_deref));
    if !keys.is_empty() {
        let values = store.get_many(&keys).map_err(store_reason)?;
        let expected = (0..keys.len()).map(|i| (i < present).then_some(&[][..]));
        if !values.iter().map(Option::as_deref).eq(expected) {
            return Err(Damaged);
        }
    }
    Ok(destinations)
}

pub(crate) fn check_primary(row: &PrimaryRecord, seq: u64) -> Result<(), OriginRefusal> {
    (row.generation == 0 && row.identity.key == row.position.key && (1..=seq).contains(&row.stamp))
        .then_some(())
        .ok_or(OriginRefusal::Damaged)
}

pub(crate) fn visit_primaries(
    store: &impl Store,
    collection: &Collection<'_>,
    seq: u64,
    from: &Cut,
    reverse: bool,
    limit: usize,
    mut visit: impl FnMut(PrimaryRecord) -> Result<(), OriginRefusal>,
) -> Result<(), OriginRefusal> {
    use OriginRefusal::Damaged;
    let id = collection.id;
    let (start, end) = (family_bytes(id, 1), family_bytes(id, 2));
    let edge_buf;
    let (edge, after): (&[u8], bool) = match from {
        Cut::Low => (&start, false),
        Cut::High => (&end, false),
        Cut::Before(position) | Cut::After(position) => {
            let encode = |key| collection.key(key).map_err(OriginRefusal::InvalidWindow);
            let (order, key) = (encode(&position.order)?, encode(&position.key)?);
            let after = order < key || order == key && matches!(from, Cut::After(_));
            edge_buf = [&start[..], &order].concat();
            (&edge_buf, after)
        }
    };
    let at = if reverse == after {
        Bound::Included(edge)
    } else {
        Bound::Excluded(edge)
    };
    let (lo, hi) = if reverse {
        (Bound::Included(start.as_slice()), at)
    } else {
        (at, Bound::Excluded(end.as_slice()))
    };
    let mut checked = Ok(());
    store
        .range(range(lo, hi, limit, reverse), &mut |key, value| {
            checked = (|| {
                let row = read_primary(collection, key, Some(value))
                    .map_err(|_| Damaged)?
                    .ok_or(Damaged)?;
                check_primary(&row, seq)?;
                visit(row)
            })();
            checked.is_ok()
        })
        .map_err(store_reason)?;
    checked
}
