//! A turn's patch is staged against the rows it changes before the commit: the readers,
//! the positions and the instances it leaves are built beside those that stand, and room
//! is made for the order it leaves. Installing it moves what was staged, so the commit
//! allocates nothing and a refused turn leaves every record as it was.
use super::*;

/// What a patch leaves, built before the commit.
#[derive(Default)]
pub(super) struct Staged {
    pub(super) offsets: Option<Vec<(u32, i16, i16)>>,
    pub(super) row_bytes: Vec<(usize, usize)>,
    pub(super) readers: Option<readers::Readers>,
    pub(super) inner: Option<readers::Readers>,
    order: Option<Order>,
    /// The whole region's instances; a nested patch's are staged with its region's.
    live: Option<Instances<Value>>,
}

/// The order a turn leaves, with the positions it leaves.
struct Order {
    at: PositionMap,
    duplicates: bool,
    moves: Moves,
}

enum Moves {
    /// Keep the first rows in order and append any new entries in their final order.
    Prefix {
        len: usize,
        entries: Vec<usize>,
        buffer: Option<Vec<Kept>>,
    },
    /// Each position filled from where its occurrence stands or from the patch's entry.
    Moved {
        sources: Vec<Source>,
        before: Vec<Option<Kept>>,
        after: Vec<Kept>,
    },
}

#[derive(Clone, Copy)]
enum Source {
    Kept(usize),
    Patch(usize),
}

impl Patch {
    fn has_live_edits(&self) -> bool {
        self.all_replaced
            || !self.replaced.is_empty()
            || !self.dropped.is_empty()
            || !self.live.is_empty()
            || self.nested.iter().any(|(_, _, n)| n.has_live_edits())
    }

    /// The instances after this patch and its nested patches, staged from `previous`.
    fn staged_live(&mut self, previous: &Instances<Value>) -> Instances<Value> {
        if self.all_replaced && self.nested.is_empty() {
            return core::mem::take(&mut self.live);
        }
        fn apply(patch: &mut Patch, live: &mut Instances<Value>) {
            live.patch(
                &patch.replaced,
                &patch.dropped,
                core::mem::take(&mut patch.live),
            );
            for (_, _, nested) in &mut patch.nested {
                apply(nested, live);
            }
        }
        let mut live = previous.clone();
        apply(self, &mut live);
        live
    }
}

impl Rows {
    /// Stage everything `patch` changes, before the commit.
    pub(crate) fn prepare_install(&self, patch: &mut Patch, previous: &Instances<Value>) {
        if patch.kept.is_empty()
            && patch.nested.is_empty()
            && patch.order.is_none()
            && patch.runs.is_none()
            && patch.replaced.is_empty()
            && patch.dropped.is_empty()
            && patch.live.is_empty()
        {
            return;
        }
        self.prepare(patch);
        let stage_live = patch.has_live_edits();
        #[cfg(test)]
        let stage_live = stage_live || self.copy_live;
        if stage_live {
            let live = patch.staged_live(previous);
            #[cfg(test)]
            let live = if self.copy_live { live.copied() } else { live };
            patch.staged.live = Some(live);
        }
    }

    /// Stage the readers and the order `patch` leaves, its nested patches' first.
    fn prepare(&self, patch: &mut Patch) {
        let mut readers = readers::Edits::default();
        let mut inner = readers::Edits::default();
        let empty = BTreeSet::new();
        for (id, new) in &patch.kept {
            let old = (!patch.all_replaced).then(|| self.get(id)).flatten();
            let new = new.as_ref();
            let before = old.map_or(&empty, |k| k.reads.as_ref());
            let after = new.map_or(&empty, |k| k.reads.as_ref());
            if !core::ptr::eq(before, after) {
                readers.change(id, before, after);
            }
            let old_nested = old.map_or(&[][..], |k| &k.nested);
            let new_nested = new.map_or(&[][..], |k| &k.nested);
            if !old_nested.is_empty() || !new_nested.is_empty() {
                inner.change(id, &nested_cells(old_nested), &nested_cells(new_nested));
            }
        }
        let mut nested_edits = BTreeMap::<_, BTreeMap<_, _>>::new();
        for (id, at, nested) in &mut patch.nested {
            let kept = self.get(id).expect("kept occurrence");
            kept.nested[*at].rows.prepare(nested);
            nested_edits
                .entry(id.as_str())
                .or_default()
                .insert(*at, nested);
        }
        for (id, edits) in nested_edits {
            let (mut before, mut after) = (BTreeSet::new(), BTreeSet::new());
            let kept = self.get(id).expect("kept occurrence");
            for (at, n) in kept.nested.iter().enumerate() {
                n.rows.cells(None, &mut before);
                n.rows.cells(edits.get(&at).map(|p| &**p), &mut after);
            }
            inner.change(&kept.identity, &before, &after);
        }
        patch.staged.readers = readers.stage(&self.readers, patch.all_replaced);
        patch.staged.inner = inner.stage(&self.inner, patch.all_replaced);
        patch.staged.order = self.stage_order(patch);
    }

    /// The order and positions `patch` leaves, or none where it leaves the order as it is.
    fn stage_order(&self, patch: &Patch) -> Option<Order> {
        if patch.order.is_none() && patch.runs.is_none() {
            return None;
        }
        let mut entries: Vec<(&str, usize)> = Vec::new();
        let need_entries = patch.order.is_some()
            || patch.runs.as_ref().is_some_and(|r| {
                !r.inserted.is_empty() || r.runs != [(0, 0, self.kept.len().min(r.len))]
            });
        if need_entries {
            entries.extend(
                patch
                    .kept
                    .iter()
                    .enumerate()
                    .filter_map(|(j, (id, k))| k.as_ref().map(|_| (&**id, j))),
            );
            entries.sort_unstable_by_key(|&(id, _)| id);
        }
        let find = |id: &str| {
            entries
                .binary_search_by_key(&id, |&(k, _)| k)
                .ok()
                .map(|i| entries[i].1)
        };
        let moved = |sources: Vec<Source>| {
            let reuse = sources.iter().any(|s| matches!(s, Source::Kept(_)));
            Moves::Moved {
                before: Vec::with_capacity(if reuse { self.kept.len() } else { 0 }),
                after: Vec::with_capacity(sources.len()),
                sources,
            }
        };
        if let Some(order) = &patch.order {
            let mut at = PositionMap::default();
            let mut sources = Vec::with_capacity(order.len());
            for (i, id) in order.iter().enumerate() {
                at.insert(id.clone(), i);
                sources
                    .push(find(id).map_or_else(|| Source::Kept(self.position(id)), Source::Patch));
            }
            return Some(Order {
                at,
                duplicates: order.iter().any(|id| id.starts_with('d')),
                moves: moved(sources),
            });
        }
        let runs = patch.runs.as_ref()?;
        let (old, new) = (self.kept.len(), runs.len);
        let mut at = if patch.all_replaced || runs.runs.is_empty() {
            PositionMap::default()
        } else {
            let mut at = self.at.clone();
            for (id, kept) in &patch.kept {
                if kept.is_none() {
                    at.remove(id);
                }
            }
            at
        };
        for (position, id) in &runs.inserted {
            at.insert(id.clone(), *position);
        }
        let inserted = |id: &str| find(id).expect("an inserted occurrence");
        let len = old.min(new);
        let moves = if runs.runs == [(0, 0, len)] {
            let mut entries = vec![0; new - len];
            for (position, id) in &runs.inserted {
                entries[*position - len] = inserted(id);
            }
            // Double capacity on growth so repeated appends stay amortized constant time.
            let capacity = self.kept.capacity();
            let buffer = if new > capacity {
                Some(Vec::with_capacity(new.max(2 * old)))
            } else if new < old && compact_after_trim(capacity, new) {
                Some(Vec::with_capacity(new))
            } else {
                None
            };
            Moves::Prefix {
                len,
                entries,
                buffer,
            }
        } else {
            let mut sources = vec![Source::Kept(0); new];
            for &(o, n, l) in &runs.runs {
                for k in 0..l {
                    let id = &self.kept[o + k].identity;
                    sources[n + k] = find(id).map_or(Source::Kept(o + k), Source::Patch);
                    if o != n {
                        at.insert(id.clone(), n + k);
                    }
                }
            }
            for (position, id) in &runs.inserted {
                sources[*position] = Source::Patch(inserted(id));
            }
            moved(sources)
        };
        Some(Order {
            at,
            duplicates: self.duplicates,
            moves,
        })
    }

    /// Install a committed turn's patch: every record moves in as it was staged.
    pub fn install(&mut self, mut patch: Patch, live: &mut Instances<Value>) {
        #[cfg(test)]
        {
            self.replaced = patch.replaced.len();
        }
        #[cfg(test)]
        if self.stage_late {
            let live = patch.staged.live.take();
            self.prepare(&mut patch);
            patch.staged.live = live;
        }
        let staged = core::mem::take(&mut patch.staged);
        // A full publication replaces every projected position in one commit.
        if let Some(projection) = &mut self.projection {
            if let Some(offsets) = staged.offsets {
                if projection.offsets != offsets {
                    projection.revision += 1;
                    projection.offsets = offsets;
                }
            } else {
                self.projection = None;
            }
        }
        if let Some(staged) = staged.live {
            *live = staged;
        }
        if let Some(readers) = staged.readers {
            self.readers = readers;
        }
        if let Some(inner) = staged.inner {
            self.inner = inner;
        }
        let mut fresh = patch.kept;
        if let Some(order) = staged.order {
            match order.moves {
                Moves::Prefix {
                    len,
                    entries,
                    buffer,
                } => {
                    self.kept.truncate(len);
                    self.replace(&mut fresh, len);
                    if let Some(mut rows) = buffer {
                        rows.append(&mut self.kept);
                        self.kept = rows;
                    }
                    for j in entries {
                        self.kept
                            .push(fresh[j].1.take().expect("an inserted occurrence"));
                    }
                }
                Moves::Moved {
                    sources,
                    mut before,
                    mut after,
                } => {
                    if before.capacity() > 0 {
                        before.extend(self.kept.drain(..).map(Some));
                    }
                    for source in sources {
                        let kept = match source {
                            Source::Kept(i) => before[i].take(),
                            Source::Patch(j) => fresh[j].1.take(),
                        };
                        after.push(kept.expect("a kept occurrence"));
                    }
                    self.kept = after;
                }
            }
            self.at = order.at;
            self.duplicates = order.duplicates;
            if self.kept.is_empty() {
                self.width = None;
            }
        } else {
            self.replace(&mut fresh, usize::MAX);
        }
        if let Some(subject) = patch.subject {
            self.subject = subject;
        }
        for (i, bytes) in staged.row_bytes {
            self.kept[i].bytes = bytes;
        }
        self.bytes = patch.bytes;
        for (identity, k, nested) in patch.nested {
            let i = self.position(&identity);
            let kept = &mut self.kept[i];
            let before = kept.nested[k].rows.bytes;
            kept.nested[k].rows.install(nested, live);
            kept.bytes = kept.bytes - before + kept.nested[k].rows.bytes;
        }
    }

    /// Put each rendered occurrence the patch holds where it stands, below `len`.
    fn replace(&mut self, fresh: &mut [(Rc<str>, Option<Kept>)], len: usize) {
        for (identity, kept) in fresh {
            if let Some(&i) = self.at.get(identity).filter(|&&i| i < len) {
                if let Some(kept) = kept.take() {
                    self.kept[i] = kept;
                }
            }
        }
    }
}
