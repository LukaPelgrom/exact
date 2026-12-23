//! The producer: the revision its consumer acknowledged, the one published since, and the next.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::sides::DiffEncode;
use crate::snapshot::IdMap;
use crate::*;
use alloc::borrow::Cow;

#[cfg(not(exact_core_no_std))]
impl Snapshot {
    /// A single read of a complete walk. Portable entries number visits across all tabs.
    /// Only the selected stack competes for outlets, but inactive content stays mounted.
    /// Native entries already carry the selection.
    pub fn for_reading(
        mut tables: Tables,
        selected: Option<core::ops::Range<u32>>,
    ) -> Refused<Self> {
        let mut inactive = Vec::new();
        if let Some(stack) = selected.filter(|_| !cfg!(exact_native)) {
            tables.sides.entries.retain(|_, (entry, _)| {
                let active = stack.contains(&entry.stack_order());
                if !active && entry.node != 0 {
                    inactive.push(entry.node);
                }
                active
            });
        }
        let mut producer = Producer::new(1, 1)?;
        producer.walked(tables)?;
        producer.walked.covered.extend(inactive);
        Ok(producer.walked)
    }
}

/// Makes each revision against the last one its consumer acknowledged, and publishes nothing
/// new while one is in flight: what changes meanwhile coalesces into one change, made when the
/// acknowledgement arrives. A revision published and not taken is replaced by the next.
#[derive(Debug)]
pub struct Producer {
    pub(crate) session: u64,
    /// The revision [`Producer::walked`] took last.
    pub(crate) walked: Snapshot,
    pub(crate) generation: u32,
    pub(crate) revision: u64,
    /// The revision can be based on tables retained by the caller's projection.
    pub(crate) acknowledged: Option<(u64, Option<Tables>)>,
    /// The revision published since, with the revision itself until it is taken.
    pub(crate) out: Option<(u64, Option<Tables>, Option<Revision>)>,
    /// The newest walk while a revision is in flight.
    pub(crate) pending: Option<Tables>,
}

impl Producer {
    /// The producer of one session's document generation; its first revision is whole.
    pub fn new(session: u64, generation: u32) -> Refused<Self> {
        if session == 0 || generation == 0 {
            return Err("session or generation is zero; supply nonzero identities".into());
        }
        let (revision, acknowledged, out, pending) = (0, None, None, None);
        Ok(Self {
            session,
            generation,
            revision,
            acknowledged,
            out,
            pending,
            walked: Snapshot::default(),
        })
    }

    /// The immutable snapshot of the latest walked revision, including one in flight.
    pub fn snapshot(&self) -> &Snapshot {
        &self.walked
    }

    /// [`Producer::next`], holding what it takes as [`Producer::snapshot`]. A revision the
    /// snapshot refuses is not taken, so none is in flight and the next walk replaces it.
    pub fn walked(&mut self, tables: Tables) -> Refused<Option<Revision>> {
        self.walked_from(None, tables)
    }

    /// Compare a whole walk with the last projection when the caller owns the base.
    pub fn walked_from(
        &mut self,
        projection: Option<&Tables>,
        tables: Tables,
    ) -> Refused<Option<Revision>> {
        self.walk_projection(projection, Cow::Owned(tables))
    }

    /// The caller keeps borrowed tables as the next comparison base. An owned
    /// overlay can differ from that projection and stays with the producer.
    pub fn walk_projection(
        &mut self,
        projection: Option<&Tables>,
        tables: Cow<'_, Tables>,
    ) -> Refused<Option<Revision>> {
        self.offer_from(projection, tables)?;
        if let Some((_, _, Some(r))) = &self.out {
            self.walked.apply(r)?;
        }
        Ok(self.take())
    }

    /// Offer a fresh walk and take what that publishes, for a caller that hands each revision
    /// to its consumer as it gets it. None while one is in flight or when nothing changed.
    pub fn next(&mut self, tables: Tables) -> Refused<Option<Revision>> {
        self.offer(tables)?;
        Ok(self.take())
    }

    /// The revision published and not yet taken; it is in flight from now on.
    pub fn take(&mut self) -> Option<Revision> {
        self.out.as_mut().and_then(|o| o.2.take())
    }

    /// Whether a delta can be published directly against an acknowledged base with nothing in flight.
    pub fn based(&self) -> bool {
        self.acknowledged.is_some() && self.out.is_none()
    }

    fn encode_delta(
        &self,
        roots: &[u32],
        items: &[&Item],
        rows: &Sides,
        removals: Vec<Removal>,
    ) -> Refused<Option<Revision>> {
        if !self.based() {
            return Err("publish_delta needs an acknowledged base with nothing in flight".into());
        }
        if items.is_empty() && removals.is_empty() {
            struct AnySide<'a>(&'a Sides, bool);
            impl Visit for AnySide<'_> {
                fn side<S: Side>(&mut self) {
                    if !self.1 && !S::of(self.0).is_empty() {
                        self.1 = true;
                    }
                }
            }
            let mut any = AnySide(rows, false);
            each_side(&mut any);
            if !any.1 {
                return Ok(None);
            }
        }
        let base = self.acknowledged.as_ref().map_or(0, |(r, _)| *r);
        let revision = (self.revision.checked_add(1))
            .ok_or("revision sequence exhausted; restart the session")?;
        let header = Header {
            session: self.session,
            revision,
            base,
            schema: SCHEMA,
            generation: self.generation,
            whole: 0,
            ..<_>::default()
        };
        encode(header, roots, items, rows, removals).map(Some)
    }

    fn commit_delta(&mut self, made: Revision, tables: Option<Tables>) -> Option<Revision> {
        self.revision = made.header.revision;
        self.out = Some((self.revision, tables, None));
        Some(made)
    }

    /// Borrow the staged items only for encoding. Validate the resulting
    /// revision before moving the same items and rows into the projection,
    /// which owns the sole base for subsequent comparisons.
    #[cfg(any(exact_native, test))]
    pub fn publish_projected_delta<P: AsRef<Tables>, D>(
        &mut self,
        projection: &mut P,
        mut staged: D,
        parts: impl FnOnce(&mut D) -> (Vec<&Item>, Sides, Vec<Removal>),
        attach_replaces: impl FnOnce(&P, &mut Revision),
        install: impl FnOnce(&mut P, D, Sides, &[Removal]) -> Refusal,
    ) -> Refused<Option<Revision>> {
        let (items, rows, removals) = parts(&mut staged);
        let roots = &projection.as_ref().roots;
        let Some(mut made) = self.encode_delta(roots, &items, &rows, removals)? else {
            return Ok(None);
        };
        attach_replaces(projection, &mut made);
        self.walked.apply(&made)?;
        install(projection, staged, rows, &made.removals)?;
        Ok(self.commit_delta(made, None))
    }

    /// Publish an already-constructed incremental delta directly against the acknowledged base
    /// without rebuilding full-scene placement indexes (`LLP 1250.003` D1).
    /// Callers may invoke `attach_replaces` on the encoded revision before applying it to `walked`
    /// and pass `next_tables` produced only after encoding and validation succeed.
    pub fn publish_delta_with<F, T>(
        &mut self,
        roots: &[u32],
        items: &[&Item],
        rows: &Sides,
        removals: Vec<Removal>,
        attach_replaces: F,
        build_next_tables: T,
    ) -> Refused<Option<Revision>>
    where
        F: FnOnce(&Tables, &mut Revision),
        T: FnOnce() -> Refused<Tables>,
    {
        let Some(mut made) = self.encode_delta(roots, items, rows, removals)? else {
            return Ok(None);
        };
        attach_replaces(
            self.acknowledged_tables().ok_or("restore the projected base before publishing")?,
            &mut made,
        );
        self.walked.apply(&made)?;
        let next = build_next_tables()?;
        Ok(self.commit_delta(made, Some(next)))
    }

    /// Publish an incremental delta and mutate the acknowledged `Tables` in place without
    /// cloning the entire `Tables` set (`O(changed)` instead of `O(total)`).
    pub fn publish_delta_in_place<F, U>(
        &mut self,
        roots: &[u32],
        items: &[&Item],
        rows: &Sides,
        removals: Vec<Removal>,
        attach_replaces: F,
        update_tables: U,
    ) -> Refused<Option<Revision>>
    where
        F: FnOnce(&Tables, &mut Revision),
        U: FnOnce(&mut Tables),
    {
        let Some(mut made) = self.encode_delta(roots, items, rows, removals)? else {
            return Ok(None);
        };
        attach_replaces(
            self.acknowledged_tables().ok_or("restore the projected base before publishing")?,
            &mut made,
        );
        self.walked.apply(&made)?;
        let mut tables = self.take_acknowledged_tables().expect("the checked base");
        update_tables(&mut tables);
        Ok(self.commit_delta(made, Some(tables)))
    }

    pub fn publish_delta(
        &mut self,
        roots: &[u32],
        items: &[&Item],
        rows: &Sides,
        removals: Vec<Removal>,
        replaces: Vec<Replace>,
        next_tables: Tables,
    ) -> Refused<Option<Revision>> {
        self.publish_delta_with(
            roots,
            items,
            rows,
            removals,
            |_, made| made.replaces = replaces,
            || Ok(next_tables),
        )
    }

    /// Mutable access to the acknowledged `Tables` when `self.based()` is true so `walk_native`
    /// can take ownership without cloning the entire table set (`LLP 1250.003` D1).
    pub fn take_acknowledged_tables(&mut self) -> Option<Tables> {
        if !self.based() {
            return None;
        }
        self.acknowledged.as_mut()?.1.take()
    }

    /// Restore `Tables` back to `self.acknowledged` if a direct delta attempt falls back or refuses.
    pub fn restore_acknowledged_tables(&mut self, tables: Tables) {
        if let Some((_, slot)) = self.acknowledged.as_mut() {
            *slot = Some(tables);
        }
    }

    /// A fresh walk. With a revision in flight it waits for the acknowledgement; otherwise it
    /// is published, replacing a revision not taken. Nothing changed publishes nothing.
    pub fn offer(&mut self, tables: Tables) -> Refusal {
        self.offer_from(None, Cow::Owned(tables))
    }

    fn offer_from(&mut self, projection: Option<&Tables>, tables: Cow<'_, Tables>) -> Refusal {
        fn retained(tables: Cow<'_, Tables>) -> Option<Tables> {
            match tables {
                Cow::Borrowed(_) => None,
                Cow::Owned(tables) => Some(tables),
            }
        }
        match &mut self.out {
            Some((_, held, None)) => {
                // The queued walk can outlive the caller's projection. Keep its base
                // once, when the first walk arrives behind a projected change.
                held.get_or_insert_with(|| self.walked.tables());
                self.pending = Some(tables.into_owned());
            }
            Some((_, Some(t), _)) if t == tables.as_ref() => {}
            _ => {
                let held = match &self.acknowledged {
                    None => None,
                    Some((base, owned)) => Some((
                        *base,
                        owned
                            .as_ref()
                            .or(projection)
                            .ok_or("supply the last projection for this walk")?,
                    )),
                };
                match self.make_if_changed(held, &tables)? {
                    None => {
                        let (base, _) = held.expect("an unchanged walk has an acknowledged base");
                        // Composition can hide an edit. Even without a revision the
                        // caller replaces its projection, so keep any displayed overlay.
                        self.acknowledged = Some((base, retained(tables)));
                        self.out = None;
                    }
                    Some(mut made) => {
                        self.revision = self
                            .revision
                            .checked_add(1)
                            .ok_or("revision sequence exhausted; restart the session")?;
                        made.header.revision = self.revision;
                        self.out = Some((self.revision, retained(tables), Some(made)));
                    }
                }
            }
        }
        Ok(())
    }

    /// The consumer presented `ack.revision`, the one in flight; later changes are made
    /// against it, starting with what changed meanwhile.
    pub fn acknowledge(&mut self, ack: &Acknowledgement) -> Refusal {
        if (ack.session, ack.generation) != (self.session, self.generation) {
            return Err("an acknowledgement from another session; restart that consumer".into());
        }
        let (n, at) = (ack.revision, self.acknowledged.as_ref().map_or(0, |a| a.0));
        let refuse = |why| Err(format!("revision {n} {why}; acknowledge the revision presented"));
        match &self.out {
            _ if n == at && at != 0 => return Ok(()),
            Some((r, _, None)) if *r == n => {}
            Some((r, ..)) if *r == n => return refuse("was published but not taken"),
            _ if n > at && n <= self.revision => return refuse("was replaced before it was taken"),
            _ => return refuse("was not published since the acknowledged one"),
        }
        self.acknowledged = self.out.take().map(|(r, t, _)| (r, t));
        self.pending.take().map_or(Ok(()), |t| self.offer(t))
    }

    /// The consumer refused a revision: the next is whole, even if nothing changed.
    pub fn refused(&mut self) {
        (self.acknowledged, self.out, self.pending) = (None, None, None);
    }

    /// A revision of `tables`: whole until one is acknowledged, else a change against the
    /// acknowledged revision, or `None` when nothing changed. Either carries each node and row
    /// created or changed against what the consumer holds (nothing, for a whole snapshot),
    /// each node whose parent changed, each key removed, and the roots.
    fn make_if_changed(
        &self,
        held: Option<(u64, &Tables)>,
        tables: &Tables,
    ) -> Refused<Option<Revision>> {
        let (session, generation, schema) = (self.session, self.generation, SCHEMA);
        let base = held.map_or(0, |(n, _)| n);
        let whole = u32::from(held.is_none());
        let header = Header { session, base, schema, generation, whole, ..<_>::default() };
        let Some((_, last)) = held else {
            return encode_iter(
                header,
                &tables.roots,
                tables.items.iter(),
                &tables.sides,
                Vec::new(),
            )
            .map(Some);
        };
        if cfg!(all(exact_android_canvas, exact_text_root)) {
            return Revision::compared(header, last, tables);
        }
        Revision::encode_diff(header, last, tables, diff_items_fast(last, tables)?)
    }
}

impl Revision {
    /// Compare the engine's complete projections. Every changed tree sends
    /// its roots, even when a reorder leaves all node records in place.
    #[doc(hidden)]
    pub fn compared(header: Header, last: &Tables, tables: &Tables) -> Refused<Option<Self>> {
        if cfg!(exact_text_root) {
            return Self::compare_label(header, last, tables, cfg!(exact_android_canvas));
        }
        if last == tables {
            return Ok(None);
        }
        Self::encode_diff(header, last, tables, Some(diff_items_placed(last, tables)))
    }

    pub(crate) fn compare_label(
        header: Header,
        last: &Tables,
        tables: &Tables,
        canvas: bool,
    ) -> Refused<Option<Self>> {
        // A mounted label always has layout, so its Font row can change size but cannot disappear.
        let font = canvas && last.sides.fonts != tables.sides.fonts;
        let moved = last.items != tables.items;
        if !font && !moved {
            return Ok(None);
        }
        let changed = if moved { &tables.items[..] } else { &[] };
        let mut rev = encode_nodes_only(header, &tables.roots, changed.iter(), Vec::new())?;
        if font {
            let mut feed = sides::Feed(&mut rev, &tables.sides, Ok(()));
            feed.side::<Font>();
            feed.2?;
        }
        Ok(Some(rev))
    }

    fn encode_diff(
        header: Header,
        last: &Tables,
        tables: &Tables,
        tree_diff: Option<ItemDiff<'_>>,
    ) -> Refused<Option<Self>> {
        let same_tree = tree_diff.is_none();
        let mut rev = match tree_diff {
            None => Revision { header, ..Revision::default() },
            Some((upserts, removals)) => {
                encode_nodes_only(header, &tables.roots, upserts.iter().copied(), removals)?
            }
        };
        // Preserve removal order on the wire. Only the membership index needs sorting.
        let wiped_runs = sides::Runs::from_removals(&rev.removals);
        let mut diff = DiffEncode {
            old: &last.sides,
            new: &tables.sides,
            wiped_runs: wiped_runs.as_slice(),
            revision: &mut rev,
            result: Ok(()),
        };
        each_side(&mut diff);
        diff.result?;
        if same_tree {
            if rev.header.tables == 0 {
                return Ok(None);
            }
            rev.header.roots = len32(tables.roots.len())?;
            rev.children.extend_from_slice(&tables.roots);
        }
        Ok(Some(rev))
    }
}

type ItemDiff<'a> = (Vec<&'a Item>, Vec<Removal>);

/// Omit the tree only when both the roots and the walk are unchanged.
fn diff_items_fast<'a>(last: &Tables, tables: &'a Tables) -> Refused<Option<ItemDiff<'a>>> {
    let (old, new) = (&last.items, &tables.items);
    let mut prefix = 0;
    let mut suffix = 0;
    if last.roots == tables.roots {
        prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        if prefix == old.len() && prefix == new.len() {
            return Ok(None);
        }
        let (rem_old, rem_new) = (&old[prefix..], &new[prefix..]);
        suffix = rem_old.iter().rev().zip(rem_new.iter().rev()).take_while(|(a, b)| a == b).count();
        if old.len() == new.len() {
            if let Some(diff) = same_order_field_edits(old, new, prefix, suffix) {
                return Ok(Some(diff));
            }
        }
        if let Some(diff) = local_edits(old, new, prefix, suffix) {
            return Ok(Some(diff));
        }
    }
    diff_items(last, tables, prefix, suffix).map(Some)
}

/// Fast path for frame/flag updates in place without building full indexes.
fn same_order_field_edits<'a>(
    old: &[Item],
    new: &'a [Item],
    prefix: usize,
    suffix: usize,
) -> Option<ItemDiff<'a>> {
    let mid_end = old.len() - suffix;
    let mut upserts = Vec::with_capacity((mid_end - prefix).min(256));
    let (mut min_id, mut max_id) = (u32::MAX, 0u32);
    for (before, after) in old[prefix..mid_end].iter().zip(&new[prefix..mid_end]) {
        if before == after {
            continue;
        }
        if before.node.key() != after.node.key() || before.children != after.children {
            return None;
        }
        let id = after.node.node;
        min_id = min_id.min(id);
        max_id = max_id.max(id);
        upserts.push(after);
    }
    // Check the edited ids against one another and against untouched siblings.
    // For sparse ids prefer the general diff over a bitmap of the whole span.
    let words = (max_id - min_id) as usize / 64 + 1;
    let mut stack = [0u64; 64];
    let mut heap;
    let bits = if words <= stack.len() {
        &mut stack[..words]
    } else if words <= upserts.len() {
        heap = vec![0; words];
        &mut heap[..]
    } else {
        return None;
    };
    for item in &upserts {
        let off = (item.node.node - min_id) as usize;
        let bit = 1u64 << (off % 64);
        let word = &mut bits[off / 64];
        if *word & bit != 0 {
            return None;
        }
        *word |= bit;
    }
    let mut seen = 0;
    for item in new {
        let id = item.node.node;
        if (min_id..=max_id).contains(&id) {
            let off = (id - min_id) as usize;
            if bits[off / 64] & (1u64 << (off % 64)) != 0 {
                seen += 1;
            }
        }
    }
    (seen == upserts.len()).then_some((upserts, Vec::new()))
}

/// Avoid both indexes for field edits and a single insertion or deletion in
/// preorder. A changed edge to a retained child can be a move. Let the indexed
/// diff find its old and new parents, even if the child's own record is equal.
fn local_edits<'a>(
    old: &[Item],
    new: &'a [Item],
    prefix: usize,
    suffix: usize,
) -> Option<ItemDiff<'a>> {
    const LIMIT: usize = 16;
    if old.len().abs_diff(new.len()) > LIMIT {
        return None;
    }
    let (a, b) = (&old[prefix..], &new[prefix..]);
    let common = a.len().min(b.len()) - suffix;
    let removed = &a[common..a.len() - suffix];
    let inserted = &b[common..b.len() - suffix];
    let extra = if removed.is_empty() { inserted } else { removed };
    let mut ids = [0; LIMIT];
    let mut count = 0;
    let (mut min_id, mut max_id) = (u32::MAX, 0u32);
    let mut record = |id| {
        if count == LIMIT || ids[..count].contains(&id) {
            return None;
        }
        ids[count] = id;
        count += 1;
        min_id = min_id.min(id);
        max_id = max_id.max(id);
        Some(())
    };
    let retained = |id: &u32| !extra.iter().any(|i| i.node.node == *id);
    for item in extra {
        record(item.node.node)?;
        if item.children.iter().any(retained) {
            return None;
        }
    }
    let mut upserts = Vec::new();
    for (before, after) in a[..common].iter().zip(&b[..common]) {
        if before == after {
            continue;
        }
        if before.node.key() != after.node.key() {
            return None;
        }
        record(after.node.node)?;
        if before.children != after.children {
            let (left, right) = stripped_diff_slices(&before.children, &after.children);
            if left.iter().chain(right).any(retained) {
                return None;
            }
        }
        upserts.push(after);
    }
    // The longer walk includes every touched id. An extra occurrence outside
    // the edit needs the same duplicate handling as a whole comparison.
    let longer = if old.len() > new.len() { old } else { new };
    if longer
        .iter()
        .filter(|i| {
            let id = i.node.node;
            id >= min_id && id <= max_id && ids[..count].contains(&id)
        })
        .count()
        != count
    {
        return None;
    }
    upserts.extend(inserted);
    let removals = removed.iter().map(|i| Removal::new(i.node.key(), Table::Node as u32)).collect();
    Some((upserts, removals))
}

#[inline]
fn stripped_diff_slices<'a>(old: &'a [u32], new: &'a [u32]) -> (&'a [u32], &'a [u32]) {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let old = &old[prefix..];
    let new = &new[prefix..];
    let suffix = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
    (&old[..old.len() - suffix], &new[..new.len() - suffix])
}

/// Compact lookup from node id to slice index during `diff_items`.
enum OldIndex {
    Dense { base: u32, slots: Vec<u32> },
    Sparse(IdMap<u32, u32>),
}

impl OldIndex {
    const MISSING: u32 = u32::MAX;

    fn build(items: &[Item]) -> Option<(Self, u32, u32)> {
        if items.is_empty() {
            return Some((Self::Dense { base: 0, slots: Vec::new() }, u32::MAX, 0));
        }
        let (mut min_id, mut max_id) = (u32::MAX, 0u32);
        for item in items {
            let id = item.node.node;
            min_id = min_id.min(id);
            max_id = max_id.max(id);
        }
        let span = (max_id - min_id) as usize;
        if span <= items.len().saturating_mul(4).saturating_add(64) {
            let mut slots = vec![Self::MISSING; span + 1];
            for (idx, item) in items.iter().enumerate() {
                let slot = &mut slots[(item.node.node - min_id) as usize];
                if *slot != Self::MISSING {
                    return None;
                }
                *slot = idx as u32;
            }
            return Some((Self::Dense { base: min_id, slots }, min_id, max_id));
        }
        let mut map = IdMap::<u32, u32>::default();
        #[cfg(not(exact_core_no_std))]
        map.reserve(items.len());
        for (idx, item) in items.iter().enumerate() {
            if map.insert(item.node.node, idx as u32).is_some() {
                return None;
            }
        }
        Some((Self::Sparse(map), min_id, max_id))
    }

    #[inline]
    fn get(&self, id: u32) -> Option<u32> {
        match self {
            Self::Dense { base, slots } => {
                let off = id.checked_sub(*base)? as usize;
                let idx = *slots.get(off)?;
                (idx != Self::MISSING).then_some(idx)
            }
            Self::Sparse(map) => map.get(&id).copied(),
        }
    }
}

/// Compute node upserts and removals in walk order.
fn diff_items<'a>(
    last: &Tables,
    tables: &'a Tables,
    prefix: usize,
    suffix: usize,
) -> Refused<ItemDiff<'a>> {
    const MISSING: u32 = u32::MAX;
    const CHILD_DIFF: u32 = 1 << 31;
    const INDEX_MASK: u32 = !CHILD_DIFF;

    let old_mid = &last.items[prefix..last.items.len() - suffix];
    let new_mid = &tables.items[prefix..tables.items.len() - suffix];

    // The top bit marks a changed child list. Leave the all-ones value for missing nodes.
    if old_mid.len() > INDEX_MASK as usize || new_mid.len() > MISSING as usize {
        return Ok(diff_items_placed(last, tables));
    }

    let Some((old_idx, mut mid_min, mut mid_max)) = OldIndex::build(old_mid) else {
        return Ok(diff_items_placed(last, tables));
    };
    let mut new_for_old = vec![MISSING; old_mid.len()];
    let mut fresh_idx = IdMap::<u32, ()>::default();
    let mut old_for_new = Vec::with_capacity(new_mid.len());
    for (idx, item) in new_mid.iter().enumerate() {
        let id = item.node.node;
        if let Some(oi) = old_idx.get(id) {
            let slot = &mut new_for_old[oi as usize];
            if *slot != MISSING {
                return Err(format!("node {id} has two records in one revision"));
            }
            *slot = idx as u32;
            old_for_new.push(oi);
        } else {
            mid_min = mid_min.min(id);
            mid_max = mid_max.max(id);
            #[cfg(not(exact_core_no_std))]
            if fresh_idx.is_empty() {
                fresh_idx.reserve(new_mid.len().saturating_sub(old_mid.len()).max(64));
            }
            if fresh_idx.insert(id, ()).is_some() {
                return Err(format!("node {id} has two records in one revision"));
            }
            old_for_new.push(MISSING);
        }
    }
    let has_fresh = !fresh_idx.is_empty();
    // A held child outside the middle survives in one of the equal runs.
    let survives = |id| old_idx.get(id).is_none_or(|oi| new_for_old[oi as usize] != MISSING);
    let retained = |id| !has_fresh || !fresh_idx.contains_key(&id);
    let mut removals = Vec::with_capacity(old_mid.len().saturating_sub(new_mid.len()));
    let mut parent_diff = IdMap::<u32, (Option<u32>, Option<u32>)>::default();
    for (oi, old_item) in old_mid.iter().enumerate() {
        let id = old_item.node.node;
        let ni = new_for_old[oi];
        if ni != MISSING && new_mid[ni as usize].node.generation == old_item.node.generation {
            let new_item = &new_mid[ni as usize];
            if old_item.children != new_item.children {
                old_for_new[ni as usize] |= CHILD_DIFF;
                let (old_c, new_c) = stripped_diff_slices(&old_item.children, &new_item.children);
                for &c in old_c {
                    if survives(c) {
                        parent_diff.entry(c).or_default().0 = Some(id);
                    }
                }
                for &c in new_c {
                    if retained(c) {
                        parent_diff.entry(c).or_default().1 = Some(id);
                    }
                }
            }
        } else {
            removals.push(Removal { key: old_item.node.key(), table: Table::Node as u32 });
            for &c in &old_item.children {
                if survives(c) {
                    parent_diff.entry(c).or_default().0 = Some(id);
                }
            }
        }
    }
    for (ni, new_item) in new_mid.iter().enumerate() {
        let oi = old_for_new[ni];
        let is_fresh = oi == MISSING
            || old_mid[(oi & INDEX_MASK) as usize].node.generation != new_item.node.generation;
        if is_fresh {
            for &c in &new_item.children {
                if retained(c) {
                    parent_diff.entry(c).or_default().1 = Some(new_item.node.node);
                }
            }
        }
    }
    let moved =
        |id| !parent_diff.is_empty() && parent_diff.get(&id).is_some_and(|&(op, np)| op != np);
    // An equal record can still have a changed parent. Emit it in walk order
    // without rebuilding the index for the entire scene.
    let outer = |items: &'a [Item], upserts: &mut Vec<&'a Item>| -> Refusal {
        for item in items {
            let id = item.node.node;
            if (mid_min..=mid_max).contains(&id) && (old_idx.get(id).is_some() || !retained(id)) {
                return Err(format!("node {id} has two records in one revision"));
            }
            if moved(id) {
                upserts.push(item);
            }
        }
        Ok(())
    };
    let mut upserts = Vec::with_capacity(new_mid.len().min(removals.len() + 64));
    outer(&tables.items[..prefix], &mut upserts)?;
    for (ni, new_item) in new_mid.iter().enumerate() {
        let packed = old_for_new[ni];
        let changed = packed == MISSING
            || (packed & CHILD_DIFF) != 0
            || old_mid[(packed & INDEX_MASK) as usize].node != new_item.node
            || moved(new_item.node.node);
        if changed {
            upserts.push(new_item);
        }
    }
    outer(&tables.items[tables.items.len() - suffix..], &mut upserts)?;
    Ok((upserts, removals))
}

fn diff_items_placed<'a>(last: &Tables, tables: &'a Tables) -> ItemDiff<'a> {
    let (old, new) = (Placed::of(last), Placed::of(tables));
    let removals = last
        .items
        .iter()
        .filter(|i| new.get(i.node.node).is_none_or(|n| n.0.node.generation != i.node.generation))
        .map(|i| Removal { key: i.node.key(), table: Table::Node as u32 })
        .collect();
    let upserts: Vec<&Item> =
        tables.items.iter().filter(|i| old.get(i.node.node) != new.get(i.node.node)).collect();
    (upserts, removals)
}

/// Each node's record and parent, indexed densely when ids stay compact.
enum Placed<'a> {
    Dense(Vec<Option<(&'a Item, Option<u32>)>>),
    Sparse(alloc::collections::BTreeMap<u32, (&'a Item, Option<u32>)>),
}

impl<'a> Placed<'a> {
    fn of(t: &'a Tables) -> Self {
        let max_id = t.items.iter().map(|i| i.node.node as usize).max().unwrap_or(0);
        if max_id <= t.items.len().saturating_mul(4).saturating_add(64) {
            let mut slots = vec![None; max_id + 1];
            for item in &t.items {
                slots[item.node.node as usize] = Some((item, None));
            }
            for item in &t.items {
                for &child in &item.children {
                    if let Some(Some((_, parent))) = slots.get_mut(child as usize) {
                        *parent = Some(item.node.node);
                    }
                }
            }
            return Self::Dense(slots);
        }
        let mut placed: alloc::collections::BTreeMap<_, _> =
            t.items.iter().map(|i| (i.node.node, (i, None))).collect();
        for item in &t.items {
            for child in &item.children {
                if let Some((_, parent)) = placed.get_mut(child) {
                    *parent = Some(item.node.node);
                }
            }
        }
        Self::Sparse(placed)
    }

    #[inline]
    fn get(&self, id: u32) -> Option<(&'a Item, Option<u32>)> {
        match self {
            Self::Dense(slots) => slots.get(id as usize).copied().flatten(),
            Self::Sparse(map) => map.get(&id).copied(),
        }
    }
}

impl Producer {
    /// Publish an unchanged scene for an effect ordered by presentation.
    #[doc(hidden)]
    pub fn effect_revision(&mut self) -> Refused<Revision> {
        let Some((base, tables)) = &mut self.acknowledged else {
            return Err("publish a whole scene before its effect".into());
        };
        if self.out.is_some() {
            return Err("acknowledge the revision in flight before publishing its successor".into());
        }
        let revision = effect_revision(&self.walked, *base, self.revision)?;
        let number = revision.header.revision;
        self.walked.header = revision.header;
        self.revision = number;
        self.out = Some((number, core::mem::take(tables), None));
        Ok(revision)
    }
}

pub(super) fn effect_revision(shown: &Snapshot, base: u64, last: u64) -> Refused<Revision> {
    let revision = last.checked_add(1).ok_or("revision sequence exhausted; restart the session")?;
    let header = Header { revision, base, whole: 0, tables: 0, ..shown.header };
    encode(header, &shown.roots, &[], &Sides::default(), vec![])
}

#[cfg(exact_native)]
impl Producer {
    #[doc(hidden)]
    pub fn generation(&self) -> u32 {
        self.generation
    }
}

#[cfg(exact_native)]
impl Producer {
    /// The last revision that the consumer confirmed, if it still has a base.
    #[doc(hidden)]
    pub fn acknowledged_revision(&self) -> u64 {
        self.acknowledged.as_ref().map_or(0, |(revision, _)| *revision)
    }
}

impl Producer {
    /// The acknowledged tables when the producer owns them.
    #[doc(hidden)]
    pub fn acknowledged_tables(&self) -> Option<&Tables> {
        self.acknowledged.as_ref()?.1.as_ref()
    }

    #[doc(hidden)]
    pub fn session(&self) -> u64 {
        self.session
    }
}

impl Producer {
    #[doc(hidden)]
    #[cfg(exact_native)]
    pub fn restart_generation(&mut self, generation: u32) {
        self.generation = generation;
        self.walked = Snapshot::default();
    }
}
