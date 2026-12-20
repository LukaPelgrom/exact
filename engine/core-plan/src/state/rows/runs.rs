//! Run-based structural matching and installation for order-changing replies (LLP 1190 C9.2).
use super::*;

/// Compact structural order change carried in [`Patch`]: surviving runs `(old, new, len)`,
/// the final length, and the newly inserted occurrences by `(new_index, identity)`.
pub(super) struct RunPatch {
    pub runs: Vec<(usize, usize, usize)>,
    pub len: usize,
    pub inserted: Vec<(usize, Rc<str>)>,
}

impl RunPatch {
    /// Map a surviving old index to its new index, or `None` if it was removed.
    pub(super) fn map_old(&self, old_idx: usize) -> Option<usize> {
        self.runs
            .iter()
            .find(|&&(o, _, l)| old_idx >= o && old_idx < o + l)
            .map(|&(o, n, _)| n + (old_idx - o))
    }

    /// Position of `id` after this patch, in O(runs + inserted).
    pub(super) fn index_of(&self, id: &str, old_at: &PositionMap) -> Option<usize> {
        if let Some((idx, _)) = self.inserted.iter().find(|(_, i)| &**i == id) {
            return Some(*idx);
        }
        let &old_idx = old_at.get(id)?;
        self.map_old(old_idx)
    }

    /// Every identity in order after this patch.
    pub(super) fn identities<'a>(&'a self, kept: &'a [Kept]) -> Vec<&'a str> {
        let mut out = vec![""; self.len];
        for &(o, n, l) in &self.runs {
            for k in 0..l {
                out[n + k] = &kept[o + k].identity;
            }
        }
        for (idx, id) in &self.inserted {
            out[*idx] = id;
        }
        out
    }
}

/// Weighted longest strictly increasing subsequence of runs (ordered by `new_start`),
/// maximizing the number of surviving rows that stay in place without moving.
fn steady_runs(runs: &[(usize, usize, usize)]) -> Vec<bool> {
    let m = runs.len();
    let mut weight = vec![0usize; m];
    let mut prev = vec![usize::MAX; m];
    let mut best = None;
    for i in 0..m {
        let (oi, _, li) = runs[i];
        weight[i] = li;
        for j in 0..i {
            if runs[j].0 < oi && weight[j] + li > weight[i] {
                weight[i] = weight[j] + li;
                prev[i] = j;
            }
        }
        if best.is_none_or(|j| weight[i] > weight[j]) {
            best = Some(i);
        }
    }
    mark_subsequence(&prev, best)
}

impl Rows {
    /// Emit order edits from surviving runs without visiting unchanged survivors.
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    pub(super) fn structure_runs(
        &self,
        turn: &Turn<'_>,
        runs: &[(usize, usize, usize)],
        new_len: usize,
        keyed: &[(usize, Keyed)],
        kept_tracker: &Recurring<'_>,
        has_live: bool,
        patch: &mut Patch,
    ) -> (Vec<Placed<Value>>, Vec<(usize, Placed<Value>)>) {
        // Combine unchanged surviving runs with any updated rows whose identity already
        // stands in `self.at`, coalescing adjacent runs so tail edits stay O(1).
        let mut all_runs = Vec::with_capacity(runs.len() + keyed.len());
        all_runs.extend_from_slice(runs);
        let mut inserted = Vec::new();
        for (idx, k) in keyed {
            match self.at.get(k.identity.as_str()) {
                Some(&old_idx) => {
                    kept_tracker.visit();
                    all_runs.push((old_idx, *idx, 1));
                }
                None => inserted.push((*idx, Rc::from(k.identity.as_str()))),
            }
        }
        all_runs.sort_unstable_by_key(|&(_, n, _)| n);
        all_runs.dedup_by(|next, prev| {
            let adjacent = prev.0 + prev.2 == next.0 && prev.1 + prev.2 == next.1;
            if adjacent {
                prev.2 += next.2;
            }
            adjacent
        });

        let ordered = all_runs.windows(2).all(|w| w[0].0 < w[1].0);
        let mut by_old = alloc::borrow::Cow::Borrowed(all_runs.as_slice());
        if !ordered {
            by_old.to_mut().sort_unstable_by_key(|&(o, _, _)| o);
        }
        let (mut edits, mut placed) = (Vec::new(), Vec::new());
        let mut len = self.kept.len();
        let mut remove_old = |j: usize| {
            kept_tracker.visit();
            let k = &self.kept[j];
            for &slot in &k.slots {
                subtree(turn, slot, &mut patch.dropped);
                edits.push(Placed::Delete(slot));
            }
            len -= 1;
            if has_live {
                patch.replaced.push(prefix(&self.path, &k.identity));
            }
            patch.kept.push((k.identity.clone(), None));
        };
        let mut cursor = 0usize;
        for &(o, _, l) in by_old.iter() {
            (cursor..o).for_each(&mut remove_old);
            cursor = o + l;
        }
        (cursor..self.kept.len()).for_each(remove_old);
        patch.all_replaced = all_runs.is_empty() && !self.kept.is_empty();
        if !ordered {
            for (&(o, n, l), steady) in all_runs.iter().zip(steady_runs(&all_runs)) {
                if steady {
                    continue;
                }
                for k in 0..l {
                    kept_tracker.visit();
                    let id = self.kept[o + k].slots[0];
                    let to = n + k;
                    edits.push(Placed::Move {
                        id,
                        to: len as u32 - 1,
                    });
                    placed.push((to, Placed::Move { id, to: to as u32 }));
                }
            }
        }
        patch.runs = Some(RunPatch {
            runs: all_runs,
            len: new_len,
            inserted,
        });
        (edits, placed)
    }

    /// The order edits that take the kept order to `items`' (one row per occurrence): the
    /// removals and the moved rows taken to the end, which apply first, then each moved row
    /// with the index it is placed at. Rows on a longest increasing run of old positions
    /// stay where they are.
    #[allow(clippy::type_complexity)]
    pub(super) fn structure(
        &self,
        turn: &Turn<'_>,
        items: &[Keyed],
        has_live: bool,
        patch: &mut Patch,
    ) -> (
        Vec<Placed<Value>>,
        Vec<(usize, Placed<Value>)>,
        Vec<Option<usize>>,
    ) {
        let survivors: Vec<_> = items
            .iter()
            .map(|k| self.at.get(k.identity.as_str()).copied())
            .collect();
        let mut kept_old = vec![false; self.kept.len()];
        for &j in survivors.iter().flatten() {
            kept_old[j] = true;
        }
        let (mut edits, mut placed) = (Vec::new(), Vec::new());
        let mut len = self.kept.len();
        for (j, kept) in self.kept.iter().enumerate() {
            if !kept_old[j] {
                let id = &kept.identity;
                for &slot in &kept.slots {
                    subtree(turn, slot, &mut patch.dropped);
                    edits.push(Placed::Delete(slot));
                }
                len -= 1;
                if has_live {
                    patch.replaced.push(prefix(&self.path, id));
                }
                patch.kept.push((id.clone(), None));
            }
        }
        patch.all_replaced = len == 0 && !self.kept.is_empty();
        if !survivors.iter().flatten().is_sorted() {
            let steady = increasing(&survivors);
            for (i, s) in survivors.iter().enumerate() {
                if let (Some(j), false) = (s, steady[i]) {
                    let id = self.kept[*j].slots[0];
                    edits.push(Placed::Move {
                        id,
                        to: len as u32 - 1,
                    });
                    placed.push((i, Placed::Move { id, to: i as u32 }));
                }
            }
        }
        patch.order = Some(
            items
                .iter()
                .zip(&survivors)
                .map(|(k, old)| match old {
                    Some(j) => self.kept[*j].identity.clone(),
                    None => Rc::from(k.identity.as_str()),
                })
                .collect(),
        );
        (edits, placed, survivors)
    }
}

/// For each entry, whether it lies on one longest strictly increasing run of the present
/// values, found by patience sorting.
fn increasing(values: &[Option<usize>]) -> Vec<bool> {
    let mut tails: Vec<usize> = Vec::new();
    let mut back = vec![usize::MAX; values.len()];
    for (i, v) in values.iter().enumerate() {
        let Some(v) = *v else { continue };
        let at = tails.partition_point(|&t| values[t].unwrap() < v);
        if at > 0 {
            back[i] = tails[at - 1];
        }
        if at == tails.len() {
            tails.push(i);
        } else {
            tails[at] = i;
        }
    }
    mark_subsequence(&back, tails.last().copied())
}

fn mark_subsequence(back: &[usize], mut at: Option<usize>) -> Vec<bool> {
    let mut on = vec![false; back.len()];
    while let Some(i) = at {
        on[i] = true;
        at = (back[i] != usize::MAX).then_some(back[i]);
    }
    on
}

impl exact_core_regions::template::Kept for Recurring<'_> {
    /// Reads the occurrence `stands` read at the same index, so it counts no visit.
    fn identity(&self, index: usize, key: &Value) -> Option<String> {
        let k = self.0.kept.get(index)?;
        equivalent(&k.key, key).then(|| String::from(&*k.identity))
    }
    fn stands(&self, index: usize, item: &Value) -> Option<usize> {
        let k = self.0.kept.get(index)?;
        self.visit();
        (k.own && identical(&k.item, item)).then_some(k.key_bytes)
    }
    fn at(&self, index: usize) -> &str {
        self.visit();
        &self.0.kept[index].identity
    }
    fn unique_len(&self, appending: bool) -> Option<usize> {
        (!self.0.duplicates && self.0.width == Some(1) && (appending || !self.0.positions))
            .then_some(self.0.kept.len())
    }
    fn identity_index(&self, id: &str) -> Option<usize> {
        self.0.at.get(id).copied()
    }
}
