use super::{
    change::Body,
    run::{end, Held, KeyBytes, Rows},
    Lease,
};
use crate::{
    coverage::{at_encoded, cut_prefix, split_version, SpanKeys},
    storage::{
        decode_cut, marker, order_bytes, primary_from_position, primary_key, range, read_row,
        span_range, visit_order, PrimaryRecord,
    },
    store_refusal, Engine,
};
use exact_collection_api::*;
use exact_store_api::{Bound, Store};
use std::sync::Arc;

pub(super) struct Reader<'a, 'schema, S> {
    engine: &'a Engine<'schema, S>,
    pub collection: &'a Collection<'a>,
    pub prefix: &'a [Value],
    pub keys: SpanKeys,
    cut_family: Vec<u8>,
    pub source: SourceId,
}

pub(super) struct Side {
    pub positions: Vec<(KeyBytes, u64)>,
    pub stop: Option<Edge>,
    pub target: Option<usize>,
}

type LocatedRow = (KeyBytes, Arc<Held>);

impl<'a, 'schema, S: Store> Reader<'a, 'schema, S> {
    pub fn new(engine: &'a Engine<'schema, S>, demand: &'a Demand) -> Result<Self, Refusal> {
        if !demand.velocity_rows_per_second.is_finite() {
            return Err(Refusal::WrongNumber);
        }
        let (collection, source) = engine.collection_source(demand.collection)?;
        let keys = SpanKeys::from_cuts(collection, &demand.prefix, (&Cut::Low, &Cut::High))?;
        if let Anchor::At(at) = &demand.anchor {
            let matches =
                at.identity.collection == collection.id && at.identity.key == at.position.key;
            if !matches || !at.position.order.starts_with(&demand.prefix) {
                return Err(Refusal::WrongKey);
            }
            primary_key(collection, &at.identity.key)?;
            collection
                .position_key(&at.position)
                .map_err(|_| Refusal::WrongKey)?;
        }
        Ok(Self {
            engine,
            collection,
            prefix: &demand.prefix,
            cut_family: cut_prefix(collection.id, &keys.prefix),
            keys,
            source,
        })
    }

    pub fn locate(&self, at: &Located) -> Result<Option<LocatedRow>, Refusal> {
        let key = primary_key(self.collection, &at.identity.key)?;
        let Some(record) = self.engine.lookup_record(self.collection, &key)? else {
            return Ok(None);
        };
        if !record.position.order.starts_with(self.prefix) || record.identity != at.identity {
            return Ok(None);
        }
        let position = Arc::from(self.position(&record.position)?.as_slice());
        let row = Held::new(Arc::from(key.as_slice()), &position, record)?;
        Ok(Some((position, Arc::new(row))))
    }

    pub fn position(&self, position: &Position) -> Result<Vec<u8>, Refusal> {
        self.collection
            .position_key(position)
            .map_err(|_| Refusal::WrongKey)
    }

    pub fn scan(&self, mut at: Vec<u8>, forward: bool, limit: usize) -> Result<Side, Refusal> {
        let mut positions = Vec::new();
        let boundary = if forward {
            &self.keys.hi
        } else {
            &self.keys.lo
        };
        let mut stop = Some(end(forward));
        let family_len = ORDER_KEY_OVERHEAD + self.keys.prefix.len();
        while &at != boundary {
            let cover = at_encoded(
                &self.engine.store,
                &self.engine.jobs,
                self.collection.id,
                &self.keys.prefix,
                &at,
                !forward,
            )?;
            if cover.state() == Coverage::Hole {
                stop = Some(self.gap(&at, forward)?);
                break;
            }
            let next = self.next_cut(&at, boundary, forward)?;
            let (lo, hi) = if forward { (&at, &next) } else { (&next, &at) };
            let [lo_key, hi_key] = [lo, hi].map(|cut| {
                order_bytes(self.collection.id, &self.keys.prefix, cover.generation, cut)
            });
            let r = span_range(&lo_key, &hi_key, limit - positions.len(), !forward);
            visit_order(&self.engine.store, r, |key| {
                positions.push((Arc::from(&key[family_len..]), cover.generation));
                Ok(())
            })?;
            if positions.len() == limit {
                stop = None;
                break;
            }
            at = next;
        }
        Ok(Side {
            positions,
            stop,
            target: None,
        })
    }

    fn next_cut(&self, at: &[u8], boundary: &[u8], forward: bool) -> Result<Vec<u8>, Refusal> {
        let nearer = |cut: &[u8], other: &[u8]| {
            if forward {
                at < cut && cut < other
            } else {
                other < cut && cut < at
            }
        };
        let mut next = boundary.to_vec();
        if let Some(jobs) = self.engine.jobs.get(&self.collection.id) {
            for job in jobs
                .values()
                .filter(|job| job.span.prefix == self.keys.prefix)
            {
                for cut in [&job.span.lo, &job.span.hi] {
                    if nearer(cut, &next) {
                        next.clone_from(cut);
                    }
                }
            }
        }
        let (lo, hi, tail) = if forward {
            (at, next.as_slice(), &u64::MAX.to_be_bytes()[..])
        } else {
            (next.as_slice(), at, &[][..])
        };
        let lo_key = [self.cut_family.as_slice(), lo, tail].concat();
        let hi_key = [self.cut_family.as_slice(), hi].concat();
        let mut point = Ok(None);
        self.engine
            .store
            .range(
                range(
                    Bound::Excluded(&lo_key),
                    Bound::Excluded(&hi_key),
                    1,
                    !forward,
                ),
                &mut |key, _| {
                    point = split_version(&key[self.cut_family.len()..])
                        .map(|(cut, _)| Some(cut.to_vec()));
                    false
                },
            )
            .map_err(store_refusal)?;
        Ok(point?.unwrap_or(next))
    }

    fn gap(&self, at: &[u8], forward: bool) -> Result<Edge, Refusal> {
        let tickets = self.engine.tickets.borrow();
        let loading = tickets.covers(self.collection.id, &self.keys.prefix, at, forward);
        let state = if loading {
            EdgeState::Loading
        } else {
            EdgeState::Hole
        };
        Ok(Edge {
            state,
            cut: decode_cut(self.collection, self.prefix, at)?,
        })
    }

    pub fn patch(&self, lease: &Lease) -> Result<Rows, Refusal> {
        let mut held = lease.view.rows.as_ref().clone();
        if lease.points.is_empty() {
            return Ok(held);
        }
        for (key, _) in lease.points.iter() {
            if let Some(row) = lease.view.keys.get(key.as_slice()) {
                held.remove(&*row.position);
            }
        }
        // Each point's completion is computed once; a row that needs a field read is gathered.
        let mut missing = Vec::new();
        let mut ready = Vec::with_capacity(lease.points.len());
        for (key, point) in lease.points.iter() {
            let record = match &point.body {
                Body::Ready(bytes, fields) => self.complete(lease, key, bytes, fields)?,
                Body::Deleted | Body::Gather => None,
            };
            if record.is_none() && !matches!(point.body, Body::Deleted) {
                missing.push(key.as_slice());
            }
            ready.push(record);
        }
        let mut fetched = self.read_rows(&missing)?.into_iter();
        let low = self.cut(&lease.view.low.cut)?;
        let high = self.cut(&lease.view.high.cut)?;
        for ((key, point), ready) in lease.points.iter().zip(ready) {
            if matches!(point.body, Body::Deleted) {
                continue;
            }
            let record = match ready {
                Some(record) => record,
                None => {
                    read_row(self.collection, key, &mut fetched)?.ok_or(Refusal::DamagedStore)?
                }
            };
            if record.position.order.starts_with(self.prefix) {
                let position = self.position(&record.position)?;
                if low < position && position < high {
                    let position = Arc::from(position.as_slice());
                    let row = Held::new(Arc::from(key.as_slice()), &position, record)?;
                    held.insert(position, Arc::new(row));
                }
            }
        }
        Ok(held)
    }

    /// A changed record with its fields apart from the commit, or from the held row whose
    /// summary is equal. None: a field must be read.
    fn complete(
        &self,
        lease: &Lease,
        key: &[u8],
        bytes: &[u8],
        fields: &[Option<Vec<u8>>],
    ) -> Result<Option<PrimaryRecord>, Refusal> {
        let mark = marker(self.collection);
        let mut record = PrimaryRecord::decode(bytes, mark).map_err(|_| Refusal::DamagedStore)?;
        let Some(mark) = mark else {
            return Ok(Some(record));
        };
        let held = lease
            .view
            .keys
            .get(key)
            .map(|row| (&row.value.row, &row.apart[..]));
        match (mark.complete)(
            self.collection,
            &mut record.body,
            &record.apart,
            fields,
            held,
        ) {
            None => Err(Refusal::DamagedStore),
            Some(false) => Ok(None),
            Some(true) => Ok(Some(record)),
        }
    }

    /// Whole rows in one `get_many`, in `row_keys` order: today's key list with no field apart.
    fn read_rows(&self, records: &[&[u8]]) -> Result<Vec<Option<Vec<u8>>>, Refusal> {
        if records.is_empty() {
            return Ok(Vec::new());
        }
        let store = &self.engine.store;
        if let Some(mark) = marker(self.collection) {
            return (mark.rows)(self.collection, records, store);
        }
        let values = store.get_many(records).map_err(store_refusal)?;
        if values.len() != records.len() {
            return Err(Refusal::DamagedStore);
        }
        Ok(values)
    }

    pub fn cut(&self, cut: &Cut) -> Result<Vec<u8>, Refusal> {
        self.collection
            .cut_key(self.prefix, cut)
            .map_err(|_| Refusal::WrongKey)
    }

    pub fn gather<'b>(
        &self,
        staged: impl Iterator<Item = &'b (KeyBytes, u64)>,
        mut rows: Rows,
    ) -> Result<Rows, Refusal> {
        let mut missing = Vec::new();
        for (position, generation) in staged {
            if rows
                .get(&**position)
                .is_some_and(|row| row.generation == *generation)
            {
                continue;
            }
            let key = primary_from_position(self.collection, position)?;
            missing.push((position, *generation, key));
        }
        if missing.is_empty() {
            return Ok(rows);
        }
        let keys: Vec<_> = missing.iter().map(|(_, _, key)| key.as_slice()).collect();
        let mut values = self.read_rows(&keys)?.into_iter();
        for (position, generation, key) in missing {
            let record =
                read_row(self.collection, &key, &mut values)?.ok_or(Refusal::DamagedStore)?;
            if record.generation != generation || self.position(&record.position)? != **position {
                return Err(Refusal::DamagedStore);
            }
            let row = Held::new(Arc::from(key.as_slice()), position, record)?;
            rows.insert(position.clone(), Arc::new(row));
        }
        Ok(rows)
    }
}
