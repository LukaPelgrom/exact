use crate::{
    coverage,
    reclaim::Jobs,
    storage::{
        marker, named_record_key, order_bytes, order_parts, primary_key, read_primary,
        PrimaryRecord,
    },
    store_refusal,
};
use exact_collection_api::ordered::Map;
use exact_collection_api::{
    Collection, Counts, Delta, DeltaEdit, Descriptor, Holding, Identity, Invalid, Position,
    RecordEdit, Refusal, Row, Size, SourceId, Value,
};
use exact_store_api::{
    Batch as StoreBatch, Bound, Operation, Store, ENTRY_HEADER_BYTES, MAX_BATCH_BYTES,
};
use std::borrow::Cow;

pub(crate) struct Writes {
    entries: Map<Vec<u8>, Option<Vec<u8>>>,
    submitted: usize,
    packet: usize,
    probe: Option<Probe>,
}

struct Probe {
    limit: usize,
    remaining: usize,
}

impl Writes {
    pub(crate) fn new(limit: Option<usize>) -> Self {
        Self {
            entries: Map::new(),
            submitted: 0,
            packet: 4,
            probe: limit.map(|limit| Probe {
                limit,
                remaining: limit / 8,
            }),
        }
    }

    // Some inputs (for example, absent removes) need validation without adding a write.
    pub(crate) fn visit(&mut self) -> Result<(), Refusal> {
        if let Some(p) = &mut self.probe {
            p.remaining = p
                .remaining
                .checked_sub(1)
                .ok_or_else(|| oversize(p.limit.saturating_add(1), p.limit))?;
        }
        Ok(())
    }

    pub(crate) fn payload(&self, bytes: usize) -> Result<(), Refusal> {
        if let Some(p) = &self.probe {
            if bytes > p.limit {
                return Err(oversize(bytes, p.limit));
            }
        }
        Ok(())
    }

    pub(crate) fn row_payload(&self, row: &Row) -> Result<(), Refusal> {
        self.payload(
            row.fields
                .iter()
                .map(|f| match f {
                    Value::Bytes(b) => b.len(),
                    Value::Text(t) => t.len(),
                    _ => 0,
                })
                .sum(),
        )
    }

    pub(crate) fn put(&mut self, key: Vec<u8>, value: Vec<u8>) -> Result<(), Refusal> {
        self.write(key, Some(value), false)
    }

    pub(crate) fn delete(&mut self, key: Vec<u8>) -> Result<(), Refusal> {
        self.write(key, None, false)
    }

    pub(crate) fn mark(&mut self, key: Vec<u8>, value: Option<Vec<u8>>) -> Result<(), Refusal> {
        self.write(key, value, true)
    }

    pub(crate) fn forget_mark(&mut self, key: &[u8]) {
        if let Some(old) = self.entries.remove(key) {
            let bytes = key.len() + old.as_ref().map_or(0, Vec::len);
            self.packet -= 8 + bytes;
            self.submitted -= ENTRY_HEADER_BYTES + bytes;
        }
    }

    fn write(
        &mut self,
        key: Vec<u8>,
        value: Option<Vec<u8>>,
        collapse: bool,
    ) -> Result<(), Refusal> {
        exact_store_api::validate_key(&key).map_err(store_refusal)?;
        let bytes = key.len() + value.as_ref().map_or(0, Vec::len);
        self.packet += 8 + bytes;
        self.submitted += ENTRY_HEADER_BYTES + bytes;
        let key_len = key.len();
        if let Some(old) = self.entries.insert(key, value) {
            let bytes = key_len + old.as_ref().map_or(0, Vec::len);
            self.packet -= 8 + bytes;
            if collapse {
                self.submitted -= ENTRY_HEADER_BYTES + bytes;
            }
        }
        if let Some(probe) = &self.probe {
            if self.packet > probe.limit {
                return Err(oversize(self.packet, probe.limit));
            }
        }
        if self.submitted > MAX_BATCH_BYTES {
            return Err(oversize(self.submitted, MAX_BATCH_BYTES));
        }
        Ok(())
    }

    // LLP 1172.026.005 §4. Charge the final namespaced keys to the same write set.
    pub(crate) fn source_records(
        &mut self,
        source: SourceId,
        records: &[RecordEdit<'_>],
    ) -> Result<(), Refusal> {
        for &edit in records {
            self.visit()?;
            match edit {
                RecordEdit::Put { name, value } => {
                    let key = named_record_key(source, name)?;
                    if value.len() > MAX_BATCH_BYTES {
                        return Err(oversize(value.len(), MAX_BATCH_BYTES));
                    }
                    self.payload(value.len())?;
                    self.put(key, value.to_vec())?;
                }
                RecordEdit::Delete { name } => self.delete(named_record_key(source, name)?)?,
            }
        }
        Ok(())
    }

    pub(crate) fn local_points(
        &mut self,
        schema: &Descriptor<'_>,
        store: &impl Store,
        jobs: &Jobs,
        local: &[Delta],
    ) -> Result<(), Refusal> {
        let (mut rows, mut ignored) = (Rows::new(), Counts::default());
        for delta in local {
            self.visit()?;
            let collection = schema
                .collection(delta.collection)
                .map_err(|_| Refusal::WrongCollection)?;
            if collection.holding != Holding::Resident
                || schema
                    .sources
                    .iter()
                    .any(|s| s.collections.contains(&collection.id))
            {
                return Err(Refusal::WrongCollection);
            }
            let point = match &delta.edit {
                DeltaEdit::Put(row) => {
                    self.row_payload(row)?;
                    Point::put(collection, row)?
                }
                DeltaEdit::Remove(key) => Point::remove(collection, key)?,
                DeltaEdit::Replace(_) | DeltaEdit::Mark(_) => return Err(Refusal::WrongShape),
            };
            point.apply(store, jobs, 0, Prior::Cache(&mut rows, &mut ignored), self)?;
        }
        Ok(())
    }

    pub(crate) fn orders(&self, bounds: (Bound<&[u8]>, Bound<&[u8]>)) -> Vec<Vec<u8>> {
        self.entries
            .range::<[u8]>(bounds)
            .filter_map(|(k, v)| v.is_some().then(|| k.clone()))
            .collect()
    }

    /// The same writes under other keys; entries an earlier write replaced stay charged.
    pub(crate) fn rekey(self, rename: impl Fn(Vec<u8>) -> Vec<u8>) -> Result<Self, Refusal> {
        let kept: usize = self
            .entries
            .iter()
            .map(|(k, v)| ENTRY_HEADER_BYTES + k.len() + v.as_ref().map_or(0, Vec::len))
            .sum();
        let mut renamed = Self::new(None);
        for (key, value) in self.entries {
            renamed.write(rename(key), value, false)?;
        }
        renamed.submitted += self.submitted.saturating_sub(kept);
        Ok(renamed)
    }

    pub(crate) fn limit_submitted(&self, limit: usize) -> Result<(), Refusal> {
        if self.submitted > limit {
            return Err(oversize(self.submitted, limit));
        }
        Ok(())
    }

    pub(crate) fn finish(self, light: bool) -> Result<StoreBatch, Refusal> {
        if light && self.packet > 4096 {
            return Err(oversize(self.packet, 4096));
        }
        StoreBatch::new(self.entries.into_iter().map(|(k, v)| match v {
            Some(v) => Operation::Put(k, v),
            None => Operation::Delete(k),
        }))
        .map_err(store_refusal)
    }
}

fn oversize(actual: usize, limit: usize) -> Refusal {
    Refusal::OversizeBatch(Size {
        actual: actual as u64,
        limit: limit as u64,
    })
}

pub(crate) struct Point<'schema, 'row> {
    pub(crate) collection: &'schema Collection<'schema>,
    pub(crate) key: Vec<u8>,
    pub(crate) put: Option<(Cow<'row, Row>, Position)>,
}

pub(crate) enum PutEffect {
    Inserted,
    Edited,
    Moved,
    Identical,
}

impl PutEffect {
    pub(crate) fn add(self, counts: &mut Counts) {
        match self {
            Self::Inserted => counts.inserted += 1,
            Self::Edited => counts.edited += 1,
            Self::Moved => counts.moved += 1,
            Self::Identical => counts.identical += 1,
        }
    }
}

pub(crate) enum Prior<'a> {
    Cache(&'a mut Rows, &'a mut Counts),
    Page(Option<PrimaryRecord>, Option<u64>),
}

impl<'schema, 'row> Point<'schema, 'row> {
    pub(crate) fn remove(
        collection: &'schema Collection<'schema>,
        key: &[Value],
    ) -> Result<Self, Refusal> {
        Ok(Self {
            collection,
            key: primary_key(collection, key)?,
            put: None,
        })
    }

    pub(crate) fn put(
        collection: &'schema Collection<'schema>,
        row: &'row Row,
    ) -> Result<Self, Refusal> {
        let position = collection.position(row).map_err(position_error)?;
        Ok(Self {
            collection,
            key: primary_key(collection, &position.key)?,
            put: Some((Cow::Borrowed(row), position)),
        })
    }

    pub(crate) fn apply(
        self,
        store: &impl Store,
        jobs: &Jobs,
        seq: u64,
        prior: Prior<'_>,
        writes: &mut Writes,
    ) -> Result<Option<(Position, PutEffect)>, Refusal> {
        let Self {
            collection,
            key,
            put,
        } = self;
        let (slot, old, uniform_gen, counts) = match prior {
            Prior::Cache(rows, counts) => {
                let s = gather(store, rows, collection, &key)?;
                let old = s.take();
                (Some(s), old, None, Some(counts))
            }
            Prior::Page(old, uniform) => (None, old, uniform, None),
        };
        let id = collection.id;
        let generation_at =
            |(prefix, at): &(Vec<u8>, Vec<u8>)| coverage::generation(store, jobs, id, prefix, at);
        let previous = old
            .as_ref()
            .map(|row| order_parts(collection, &row.position))
            .transpose()
            .map_err(|_| Refusal::DamagedStore)?;
        let old_gen = counts
            .as_ref()
            .and(previous.as_ref())
            .map(generation_at)
            .transpose()?;
        let old_order = || {
            old.as_ref()
                .zip(previous.as_ref())
                .map(|(row, (prefix, at))| order_bytes(id, prefix, row.generation, at))
        };
        let visible = old.as_ref().filter(|r| Some(r.generation) == old_gen);
        let Some((body, position)) = put else {
            if let Some(c) = counts {
                c.absent += u32::from(visible.is_none());
                c.removed += u32::from(visible.is_some());
            }
            if let Some(mark) = marker(collection) {
                let mut fields = Vec::new();
                (mark.keys)(collection, &key, &mut fields);
                for field in fields {
                    writes.delete(field)?;
                }
            }
            if let Some(order) = old_order() {
                writes.delete(order)?;
                writes.delete(key)?;
            }
            return Ok(None);
        };
        let prior = old.as_ref().filter(|r| r.position == position);
        let new_parts;
        let parts = match prior.and(previous.as_ref()) {
            Some(parts) => parts,
            None => {
                new_parts = order_parts(collection, &position)?;
                &new_parts
            }
        };
        let generation = match uniform_gen.or(prior.and(old_gen)) {
            Some(g) => g,
            None => generation_at(parts)?,
        };
        let mark = marker(collection);
        let (stored, apart, same) = match mark {
            None => (body.into_owned(), Vec::new(), None),
            Some(mark) => {
                let held = old.as_ref().map_or(&[][..], |o| &o.apart[..]);
                let split = (mark.stored)(collection, &key, &body, held).map_err(row_error)?;
                for (field, bytes) in split.writes {
                    writes.write(field, bytes, false)?;
                }
                let eq = visible.map(|r| (mark.same)(&r.body, &r.apart, &body, &split.summaries));
                (split.body, split.summaries, eq)
            }
        };
        let effect = counts.map(|_| match visible {
            None => PutEffect::Inserted,
            Some(r) if r.position != position => PutEffect::Moved,
            Some(r) if !same.unwrap_or_else(|| r.body == stored) => PutEffect::Edited,
            Some(_) => PutEffect::Identical,
        });
        if prior.is_none_or(|row| row.generation != generation) {
            if let Some(prior) = old_order() {
                writes.delete(prior)?;
            }
            writes.put(order_bytes(id, &parts.0, generation, &parts.1), Vec::new())?;
        }
        let identity = old.map(|r| r.identity).unwrap_or_else(|| Identity {
            collection: collection.id,
            key: position.key.clone(),
        });
        let out = effect.map(|e| (position.clone(), e));
        let rec = PrimaryRecord {
            body: stored,
            identity,
            position,
            generation,
            stamp: seq,
            apart,
        };
        writes.put(key, rec.encode(mark).map_err(row_error)?)?;
        if let Some(slot) = slot {
            *slot = Some(rec);
        }
        Ok(out)
    }
}

/// A row whose position cannot be stored: a key too long for the store is the wrong key.
pub(crate) fn position_error(error: Invalid) -> Refusal {
    match error {
        Invalid::Length => Refusal::WrongKey,
        _ => row_error(error),
    }
}

fn row_error(error: Invalid) -> Refusal {
    match error {
        Invalid::Number => Refusal::WrongNumber,
        _ => Refusal::WrongShape,
    }
}

pub(crate) type Rows = Map<Vec<u8>, Option<PrimaryRecord>>;

pub(crate) fn gather_one(
    store: &impl Store,
    collection: &Collection<'_>,
    key: &[u8],
) -> Result<Option<PrimaryRecord>, Refusal> {
    let [value] = store
        .get_many(&[key])
        .map_err(store_refusal)?
        .try_into()
        .map_err(|_| Refusal::DamagedStore)?;
    read_primary(collection, key, value.as_deref())
}

pub(crate) fn gather<'a>(
    store: &impl Store,
    rows: &'a mut Rows,
    collection: &Collection<'_>,
    key: &[u8],
) -> Result<&'a mut Option<PrimaryRecord>, Refusal> {
    rows.get_or_try_insert(key, || {
        Ok((key.to_vec(), gather_one(store, collection, key)?))
    })
}
