//! Flat coverage change points with the open holes overlaid in generation order.

mod spans;
pub(crate) use spans::Spans;

use crate::{
    point::Writes,
    reclaim::{Job, Jobs},
    storage::{family_bytes, ordered_bytes, range, read_head},
    store_refusal,
};
use exact_collection_api::ordered::{Map, Set};
use exact_collection_api::{
    Collection, CollectionId, Coverage, Cut, Position, Refusal, Span, Value, ORDER_KEY_OVERHEAD,
};
use exact_store_api::{Bound, Store, MAX_KEY_BYTES};

#[derive(Clone, Copy)]
pub(crate) struct Cover {
    pub(crate) generation: u64,
    loaded: bool,
}

impl Cover {
    const INITIAL: Self = Self {
        generation: 0,
        loaded: false,
    };

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, Refusal> {
        let (&state, generation) = bytes.split_first().ok_or(Refusal::DamagedStore)?;
        if state > 1 {
            return Err(Refusal::DamagedStore);
        }
        Ok(Self {
            generation: number(generation)?,
            loaded: state == 1,
        })
    }

    fn encode(self) -> Vec<u8> {
        [&[u8::from(self.loaded)][..], &self.generation.to_be_bytes()].concat()
    }

    pub(crate) fn state(self) -> Coverage {
        if self.loaded {
            Coverage::Loaded
        } else {
            Coverage::Hole
        }
    }
}

pub(crate) fn number(bytes: &[u8]) -> Result<u64, Refusal> {
    bytes
        .try_into()
        .map(u64::from_be_bytes)
        .map_err(|_| Refusal::DamagedStore)
}

pub(crate) fn split_version(bytes: &[u8]) -> Result<(&[u8], u64), Refusal> {
    if bytes.len() <= 8 {
        return Err(Refusal::DamagedStore);
    }
    let (cut, version) = bytes.split_at(bytes.len() - 8);
    Ok((cut, number(version)?))
}

#[derive(Clone)]
pub(crate) struct SpanKeys {
    pub(crate) prefix: Vec<u8>,
    pub(crate) lo: Vec<u8>,
    pub(crate) hi: Vec<u8>,
}

impl SpanKeys {
    pub(crate) fn new(collection: &Collection<'_>, span: &Span) -> Result<Self, Refusal> {
        Self::from_cuts(collection, &span.prefix, (&span.lo, &span.hi))
    }

    pub(crate) fn from_cuts(
        collection: &Collection<'_>,
        prefix: &[Value],
        cuts: (&Cut, &Cut),
    ) -> Result<Self, Refusal> {
        let lo = cut_key(collection, prefix, cuts.0)?;
        let hi = cut_key(collection, prefix, cuts.1)?;
        let prefix = prefix_key(collection, prefix)?;
        if lo >= hi {
            return Err(Refusal::WrongSpan);
        }
        Ok(Self { prefix, lo, hi })
    }
    pub(crate) fn covers(&self, prefix: &[u8], cut: &[u8], before: bool) -> bool {
        self.prefix == prefix
            && if before {
                self.lo.as_slice() < cut && cut <= self.hi.as_slice()
            } else {
                self.lo.as_slice() <= cut && cut < self.hi.as_slice()
            }
    }
}

fn prefix_key(collection: &Collection<'_>, prefix: &[Value]) -> Result<Vec<u8>, Refusal> {
    collection
        .prefix_key(prefix)
        .map_err(|_| Refusal::WrongSpan)
}

fn cut_key(collection: &Collection<'_>, prefix: &[Value], cut: &Cut) -> Result<Vec<u8>, Refusal> {
    collection
        .cut_key(prefix, cut)
        .map_err(|_| Refusal::WrongSpan)
}

pub(crate) fn cut_prefix(id: CollectionId, prefix: &[u8]) -> Vec<u8> {
    [&ordered_bytes(id, 3)[..], prefix].concat()
}

fn versioned_parts(prefix: &[u8], cut: &[u8], version: u64) -> Vec<u8> {
    [prefix, cut, &version.to_be_bytes()].concat()
}

type Points = Map<Vec<u8>, Cover>;
type OpenJobs = Map<u64, Job>;

#[derive(Default)]
pub(crate) struct Marks(Map<CollectionId, Staged>);

#[derive(Default)]
struct Staged {
    counter: Option<u64>,
    jobs: OpenJobs,
    points: Points,
    retired: Set<Vec<u8>>,
    holes: Spans,
}

impl Staged {
    fn put(&mut self, writes: &mut Writes, key: Vec<u8>, cover: Cover) -> Result<(), Refusal> {
        writes.mark(key.clone(), Some(cover.encode()))?;
        self.points.insert(key, cover);
        Ok(())
    }
}

impl Marks {
    #[allow(clippy::too_many_arguments)] // Coverage semantics and the write budget share one traversal.
    pub(crate) fn stage(
        &mut self,
        store: &impl Store,
        jobs: &Jobs,
        collection: &Collection<'_>,
        span: SpanKeys,
        coverage: Coverage,
        runs: Option<&mut Vec<(Vec<u8>, u64)>>,
        writes: &mut Writes,
    ) -> Result<(), Refusal> {
        let id = collection.id;
        let open = jobs.get(&id);
        let staged = self.0.get_or_insert(id, Staged::default);
        let counter = match staged.counter {
            Some(n) => n,
            None => read_head(store.get(&family_bytes(id, 5)).map_err(store_refusal)?)?,
        };
        let prefix = cut_prefix(id, &span.prefix);
        let left = Query {
            store,
            open,
            staged: Some(staged),
        };
        let mut low = left.cover(id, &span.prefix, &span.lo, false)?;
        let high = left.cover(id, &span.prefix, &span.hi, false)?;
        let version = if coverage == Coverage::Hole {
            counter.checked_add(1).ok_or(Refusal::GenerationExhausted)?
        } else {
            counter
        };
        let low_key = versioned_parts(&prefix, &span.lo, version);
        let high_key = versioned_parts(&prefix, &span.hi, version);

        if coverage == Coverage::Hole {
            let cover = Cover {
                generation: version,
                loaded: false,
            };
            staged.put(writes, low_key, cover)?;
            staged.holes.add(&span);
            let job = Job::new(span, low.generation);
            writes.mark(job.key(id, version), Some(job.encode()?))?;
            writes.mark(
                family_bytes(id, 5).to_vec(),
                Some(version.to_be_bytes().into()),
            )?;
            staged.jobs.insert(version, job);
        } else {
            let LoadedEdits { points, retired } =
                left.loaded_edits(staged, &prefix, &span, version, writes)?;
            if let Some(runs) = runs {
                runs.push((span.lo.clone(), low.generation));
                for (key, cover) in points.iter() {
                    let (cut, _) = split_version(&key[prefix.len()..])?;
                    if runs
                        .last()
                        .is_none_or(|(_, generation)| *generation != cover.generation)
                    {
                        runs.push((cut.to_vec(), cover.generation));
                    }
                }
            }
            for (key, stored) in retired {
                staged.points.remove(&key);
                if stored || staged.retired.contains(&key) {
                    writes.mark(key.clone(), None)?;
                    staged.retired.add(key);
                } else {
                    writes.forget_mark(&key);
                }
            }
            for (key, cover) in points {
                staged.put(writes, key, cover)?;
            }
            low.loaded = true;
            staged.put(writes, low_key, low)?;
        }
        staged.put(writes, high_key, high)?;
        staged.counter = Some(version);
        Ok(())
    }

    pub(crate) fn hides(&self, collection: &Collection<'_>, position: &Position) -> bool {
        self.0.get(&collection.id).is_some_and(|staged| {
            let prefix = collection
                .prefix_key(&position.order[..collection.prefix_len])
                .unwrap_or_else(|_| crate::invariant("validated prefix"));
            let at = collection
                .position_key(position)
                .unwrap_or_else(|_| crate::invariant("validated position"));
            staged.holes.contains(&prefix, &at)
        })
    }

    pub(crate) fn into_jobs(self) -> Jobs {
        self.0
            .into_iter()
            .filter(|(_, staged)| !staged.jobs.is_empty())
            .map(|(id, staged)| (id, staged.jobs))
            .collect()
    }
}

struct LoadedEdits {
    points: Points,
    retired: Vec<(Vec<u8>, bool)>,
}

struct Query<'a, S> {
    store: &'a S,
    open: Option<&'a OpenJobs>,
    staged: Option<&'a Staged>,
}

impl<S: Store> Query<'_, S> {
    fn effective(
        &self,
        prefix: &[u8],
        cut: &[u8],
        before: bool,
        point: Option<(u64, Cover)>,
    ) -> (Cover, bool) {
        let (version, cover) = point.unwrap_or((0, Cover::INITIAL));
        let covering = self.covering_job(prefix, cut, before, version);
        match covering {
            Some((&generation, _)) => (
                Cover {
                    generation,
                    loaded: false,
                },
                true,
            ),
            None => (cover, false),
        }
    }

    fn covering_job(
        &self,
        prefix: &[u8],
        cut: &[u8],
        before: bool,
        after_version: u64,
    ) -> Option<(&u64, &Job)> {
        [self.staged.map(|marks| &marks.jobs), self.open]
            .into_iter()
            .flatten()
            .find_map(|jobs| {
                jobs.range((Bound::Excluded(&after_version), Bound::Unbounded))
                    .rev()
                    .find(|(_, job)| job.span.covers(prefix, cut, before))
            })
    }

    fn cover(
        &self,
        id: CollectionId,
        prefix: &[u8],
        cut: &[u8],
        before: bool,
    ) -> Result<Cover, Refusal> {
        if prefix.len().saturating_add(cut.len()) > MAX_KEY_BYTES - ORDER_KEY_OVERHEAD {
            return Err(Refusal::WrongSpan);
        }
        let family = ordered_bytes(id, 3);
        let start_len = family.len() + prefix.len();
        let at_len = start_len + cut.len();
        let mut key = [0; MAX_KEY_BYTES];
        let buf = &mut key[..at_len + 8];
        buf[..family.len()].copy_from_slice(&family);
        buf[family.len()..start_len].copy_from_slice(prefix);
        buf[start_len..at_len].copy_from_slice(cut);
        buf[at_len..].copy_from_slice(&u64::MAX.to_be_bytes());
        let start = &buf[..start_len];
        let limit = if before {
            Bound::Excluded(&buf[..at_len])
        } else {
            Bound::Included(&*buf)
        };
        let staged = self.staged.and_then(|m| {
            m.points
                .range::<[u8]>((Bound::Included(start), limit))
                .next_back()
        });
        let staged_key = staged.map(|(k, _)| k.as_slice());
        let mut found = None;
        self.store
            .range(
                range(Bound::Included(start), limit, 1, true),
                &mut |key, bytes| {
                    if !staged_key.is_some_and(|s| s >= key) {
                        found = Some(
                            split_version(key).and_then(|(_, v)| Ok((v, Cover::decode(bytes)?))),
                        );
                    }
                    false
                },
            )
            .map_err(store_refusal)?;
        let point = match (found, staged) {
            (Some(found), _) => Some(found?),
            (None, Some((key, cover))) => Some((split_version(key)?.1, *cover)),
            (None, None) => None,
        };
        Ok(self.effective(prefix, cut, before, point).0)
    }

    fn loaded_edits(
        &self,
        staged: &Staged,
        prefix: &[u8],
        span: &SpanKeys,
        current: u64,
        writes: &mut Writes,
    ) -> Result<LoadedEdits, Refusal> {
        let lo = [prefix, &span.lo].concat();
        let hi = versioned_parts(prefix, &span.hi, u64::MAX);
        let bounds = (
            Bound::Included(lo.as_slice()),
            Bound::Included(hi.as_slice()),
        );
        let mut points = Points::new();
        let mut retired = Vec::new();
        let mut add = |key: &[u8], cover, stored| {
            let suffix = key.strip_prefix(prefix).ok_or(Refusal::DamagedStore)?;
            let (cut, version) = split_version(suffix)?;
            let (cover, covered) = self.effective(&span.prefix, cut, false, Some((version, cover)));
            if span.lo.as_slice() < cut && cut < span.hi.as_slice() {
                points.insert(
                    versioned_parts(prefix, cut, current),
                    Cover {
                        loaded: true,
                        ..cover
                    },
                );
            }
            if version < current && !covered {
                retired.push((key.to_vec(), stored));
            }
            Ok::<_, Refusal>(())
        };
        // Merge both ordered streams as the store visits them. The staged value
        // wins a tie, but a retired key still owes a delete if it was stored.
        let mut pending = staged.points.range::<[u8]>(bounds).peekable();
        let mut result = Ok(());
        self.store
            .range(
                range(bounds.0, bounds.1, usize::MAX, false),
                &mut |key, value| {
                    result = (|| {
                        writes.visit()?;
                        let cover = Cover::decode(value)?;
                        let stored = !staged.retired.contains(key);
                        while let Some((k, &c)) = pending.next_if(|(k, _)| k.as_slice() <= key) {
                            writes.visit()?;
                            if k == key {
                                return add(k, c, stored);
                            }
                            add(k, c, false)?;
                        }
                        if stored {
                            add(key, cover, true)?;
                        }
                        Ok::<_, Refusal>(())
                    })();
                    result.is_ok()
                },
            )
            .map_err(store_refusal)?;
        result?;
        for (key, &cover) in pending {
            writes.visit()?;
            add(key, cover, false)?;
        }
        Ok(LoadedEdits { points, retired })
    }
}

pub(crate) fn at_cut(
    store: &impl Store,
    jobs: &Jobs,
    collection: &Collection<'_>,
    prefix: &[Value],
    cut: &Cut,
    before: bool,
) -> Result<Coverage, Refusal> {
    let cut = cut_key(collection, prefix, cut)?;
    let prefix = prefix_key(collection, prefix)?;
    at_encoded(store, jobs, collection.id, &prefix, &cut, before).map(Cover::state)
}

pub(crate) fn at_encoded(
    store: &impl Store,
    jobs: &Jobs,
    id: CollectionId,
    prefix: &[u8],
    cut: &[u8],
    before: bool,
) -> Result<Cover, Refusal> {
    Query {
        store,
        open: jobs.get(&id),
        staged: None,
    }
    .cover(id, prefix, cut, before)
}

pub(crate) fn at_row(
    store: &impl Store,
    jobs: &Jobs,
    collection: &Collection<'_>,
    position: &Position,
) -> Result<u64, Refusal> {
    let (prefix, at) = crate::storage::order_parts(collection, position)?;
    generation(store, jobs, collection.id, &prefix, &at)
}

pub(crate) fn generation(
    store: &impl Store,
    jobs: &Jobs,
    id: CollectionId,
    prefix: &[u8],
    at: &[u8],
) -> Result<u64, Refusal> {
    at_encoded(store, jobs, id, prefix, at, false)
        .map(|cover| cover.generation)
        .map_err(|error| match error {
            Refusal::WrongSpan => Refusal::WrongKey,
            other => other,
        })
}
