//! A scene transition between two immutable roots in the same arena.
use crate::no_std_collections::HashMap;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;
use alloc::collections::BinaryHeap;
pub type SceneKey = (NodeKey, u32);
fn key(f: &Fragment) -> SceneKey {
    (f.node, f.index)
}
#[inline(always)]
fn frag(store: &crate::fragment::Storage, id: FragmentId) -> &Fragment {
    &store.fragments.get(&id).expect("unknown fragment").0
}

#[inline(always)]
fn resolve_old<'a>(
    store: &'a crate::fragment::Storage,
    patches: &mut Option<DiffOverrides<'_>>,
    mut fid: FragmentId,
) -> (FragmentId, &'a Fragment) {
    let mut f = frag(store, fid);
    if let Some(ov) = patches.as_mut() {
        if let Some(live_id) = boundary_patch(ov.live, f) {
            ov.consumed.push(f.node);
            fid = live_id;
            f = frag(store, fid);
        }
    }
    (fid, f)
}

#[inline(always)]
fn child_slice(list: &ChildList, idx: usize) -> (&[PlacedChild], usize) {
    if let Some(all) = list.single_slice() {
        (all, idx)
    } else {
        (list.chunk_slice(idx / CHUNK_SIZE), idx % CHUNK_SIZE)
    }
}

#[inline(never)]
fn emit_fresh_tree(
    store: &crate::fragment::Storage,
    root: FragmentId,
    budget: &mut Budget,
) -> Option<LayoutReceipt> {
    if !is_direct(store, budget) {
        return None;
    }
    let mut ops = Vec::with_capacity(store.fragments.len());
    let rf = frag(store, root);
    ops.push(ReceiptOp::Insert {
        key: key(rf),
        record: SceneRecord {
            geometry: Geometry::from(rf),
            placement: Placement::default(),
        },
    });
    if !rf.children.is_empty() {
        const INLINE_DEPTH: usize = 16;
        let mut cur_list = &rf.children;
        let mut cur_pkey = key(rf);
        let mut idx = 0usize;
        let mut inline_stack = [(cur_list, cur_pkey, 0usize); INLINE_DEPTH];
        let mut inline_len = 0usize;
        let mut overflow: Vec<(&ChildList, SceneKey, usize)> = Vec::new();
        loop {
            let len = cur_list.len();
            let mut descended = None;
            while idx < len {
                let (slice, start) = child_slice(cur_list, idx);
                let run = (slice.len() - start).min(len - idx);
                for ch in &slice[start..start + run] {
                    let ordinal = idx;
                    idx += 1;
                    let f = frag(store, ch.fragment);
                    let fk = key(f);
                    ops.push(ReceiptOp::Insert {
                        key: fk,
                        record: SceneRecord {
                            geometry: Geometry::from(f),
                            placement: Placement {
                                parent: Some(cur_pkey),
                                ordinal,
                                offset: ch.offset,
                            },
                        },
                    });
                    if !f.children.is_empty() {
                        descended = Some((&f.children, fk));
                        break;
                    }
                }
                if descended.is_some() {
                    break;
                }
            }
            if let Some((child_list, child_key)) = descended {
                if idx < len {
                    if inline_len < INLINE_DEPTH {
                        inline_stack[inline_len] = (cur_list, cur_pkey, idx);
                        inline_len += 1;
                    } else {
                        overflow.push((cur_list, cur_pkey, idx));
                    }
                }
                cur_list = child_list;
                cur_pkey = child_key;
                idx = 0;
            } else if let Some(next) = overflow.pop() {
                (cur_list, cur_pkey, idx) = next;
            } else if inline_len > 0 {
                inline_len -= 1;
                (cur_list, cur_pkey, idx) = inline_stack[inline_len];
            } else {
                break;
            }
        }
    }
    let charges = ops.len().div_ceil(256).max(1) as u32;
    budget.charge(charges);
    Some(LayoutReceipt {
        base_root: None,
        new_root: root,
        ops,
    })
}

#[inline(always)]
fn geometry_eq(a: &Fragment, b: &Fragment) -> bool {
    a.size == b.size
        && a.overflow == b.overflow
        && a.padding == b.padding
        && a.border == b.border
        && a.lines == b.lines
        && a.baselines == b.baselines
        && a.scroll == b.scroll
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Geometry {
    pub size: LayoutSize,
    pub overflow: LayoutRect,
    pub scroll: Option<alloc::boxed::Box<ScrollGeometry>>,
    pub padding: LayoutSides,
    pub border: LayoutSides,
    pub lines: Option<LinesId>,
    pub baselines: Baselines,
}
impl From<&Fragment> for Geometry {
    fn from(f: &Fragment) -> Self {
        Self {
            size: f.size,
            overflow: f.overflow,
            scroll: f.scroll.clone(),
            padding: f.padding,
            border: f.border,
            lines: f.lines,
            baselines: f.baselines,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    pub parent: Option<SceneKey>,
    pub offset: LayoutPoint,
    pub ordinal: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneRecord {
    pub geometry: Geometry,
    pub placement: Placement,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReceiptOp {
    Insert {
        key: SceneKey,
        record: SceneRecord,
    },
    Update {
        key: SceneKey,
        geometry: Geometry,
    },
    /// Re-place a box relative to its parent's border box.
    Replace {
        key: SceneKey,
        parent: Option<SceneKey>,
        offset: LayoutPoint,
    },
    Remove {
        key: SceneKey,
    },
    Reorder {
        key: SceneKey,
        ordinal: usize,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutReceipt {
    pub base_root: Option<FragmentId>,
    pub new_root: FragmentId,
    pub ops: Vec<ReceiptOp>,
}
#[derive(Clone, Copy)]
struct Visit {
    id: FragmentId,
    place: Placement,
}
#[derive(Default)]
struct Pair {
    old: Option<Visit>,
    new: Option<Visit>,
}
#[derive(Clone, Copy)]
struct Edge {
    visit: Visit,
    old: bool,
}

// A moving window can leave a few edges on widely separated pages. Keep
// those together, then switch once to indexed lookup for a wider change.
struct Unmatched {
    table: EdgeTable,
    // Parents are allocated after their children. Expand unmatched parents first so a
    // reparented subtree can meet its other incoming edge before either side walks it.
    by_id: BinaryHeap<(FragmentId, SceneKey)>,
    old_count: usize,
    new_count: usize,
}

enum EdgeTable {
    Small(Vec<(SceneKey, Edge)>),
    Paged { pages: Pages<Edge>, changes: usize },
}
impl Default for Unmatched {
    fn default() -> Self {
        Self {
            table: EdgeTable::Small(Vec::new()),
            by_id: BinaryHeap::new(),
            old_count: 0,
            new_count: 0,
        }
    }
}
impl Unmatched {
    const LIMIT: usize = 32;

    // At the first growth of the vector, one shared page already gives
    // direct lookup. Keep the buffer for keys spread across pages.
    fn compact(entries: &[(SceneKey, Edge)], key: SceneKey) -> bool {
        use crate::pages::PageKey;
        entries.len() < Self::LIMIT
            && (entries.len() != 4
                || entries
                    .iter()
                    .any(|(k, _)| k.slot() >> 8 != key.slot() >> 8))
    }

    // A small shift can match every edge during the walk. Order only
    // the survivors, before expanding the first one or moving to pages.
    fn index(by_id: &mut BinaryHeap<(FragmentId, SceneKey)>, entries: &[(SceneKey, Edge)]) {
        if by_id.is_empty() {
            by_id.extend(entries.iter().map(|(key, edge)| (edge.visit.id, *key)));
        }
    }

    #[inline(always)]
    fn insert(&mut self, key: SceneKey, edge: Edge) {
        self.old_count += usize::from(edge.old);
        self.new_count += usize::from(!edge.old);
        match &mut self.table {
            EdgeTable::Small(entries) if Self::compact(entries, key) => {
                entries.push((key, edge));
                if self.by_id.is_empty() {
                    return;
                }
            }
            EdgeTable::Small(entries) => {
                Self::index(&mut self.by_id, entries);
                let mut pages = Pages::default();
                for (k, v) in entries.drain(..) {
                    pages.insert_fresh(k, v);
                }
                pages.insert_fresh(key, edge);
                self.table = EdgeTable::Paged {
                    changes: pages.page_count(),
                    pages,
                };
            }
            EdgeTable::Paged { pages, changes } => {
                let before = pages.page_count();
                pages.insert_fresh(key, edge);
                *changes += pages.page_count() - before;
            }
        }
        self.by_id.push((edge.visit.id, key));
    }

    fn next_edge(&mut self) -> Option<Pair> {
        if let EdgeTable::Small(entries) = &self.table {
            Self::index(&mut self.by_id, entries);
        }
        // Its opposite may already have matched it. A stale heap entry
        // consumes one visit, just as expanding a live edge does.
        let (id, key) = self.by_id.pop()?;
        self.take(key, Some(id))
    }

    #[inline(always)]
    fn take(&mut self, key: SceneKey, expected: Option<FragmentId>) -> Option<Pair> {
        let matches = |edge: &Edge| expected.is_none_or(|id| edge.visit.id == id);
        let edge = match &mut self.table {
            EdgeTable::Small(entries) => {
                let i = entries.iter().position(|(k, e)| *k == key && matches(e))?;
                entries.swap_remove(i).1
            }
            EdgeTable::Paged { pages, changes } => {
                let before = pages.page_count();
                let edge = pages.remove_if(&key, matches)?;
                *changes += before - pages.page_count();
                edge
            }
        };
        self.old_count -= usize::from(edge.old);
        self.new_count -= usize::from(!edge.old);
        Some(Pair {
            old: edge.old.then_some(edge.visit),
            new: (!edge.old).then_some(edge.visit),
        })
    }

    fn take_page_changes(&mut self) -> usize {
        match &mut self.table {
            EdgeTable::Small(_) => 0,
            EdgeTable::Paged { changes, .. } => core::mem::take(changes),
        }
    }

    fn len(&self) -> usize {
        match &self.table {
            EdgeTable::Small(entries) => entries.len(),
            EdgeTable::Paged { pages, .. } => pages.len(),
        }
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn retire(self, arena: &FragmentArena) {
        if let EdgeTable::Paged { pages, .. } = self.table {
            pages.retire(arena);
        }
    }

    #[cfg(test)]
    fn directory_chunks(&self) -> usize {
        match &self.table {
            EdgeTable::Small(_) => 0,
            EdgeTable::Paged { pages, .. } => pages.directory_chunks(),
        }
    }
}

pub(crate) struct Children {
    old: Option<FragmentId>,
    new: Option<FragmentId>,
    index: usize,
}
/// The boundaries patched since the fragments being compared were made: the live
/// fragment of each, and for each node above one how many lie below it. Lent by the
/// job for one comparison, so a comparison costs what it visits, not what is patched.
struct DiffOverrides<'a> {
    live: &'a PatchedLive,
    above: &'a Pages<u32>,
    consumed: &'a mut Vec<NodeKey>,
}
pub(crate) type PatchedLive = Pages<(FragmentId, Vec<NodeKey>)>;

fn boundary_patch(live: &PatchedLive, fragment: &Fragment) -> Option<FragmentId> {
    if fragment.index != 0 {
        return None;
    }
    live.get(&fragment.node).map(|entry| entry.0)
}

impl<T: LayoutTree> LayoutJob<T> {
    /// Follow a child edge during a walk of the committed layout. A boundary
    /// can publish a new subtree while its parent keeps the same placement.
    /// The job retains ownership of the returned fragment.
    pub fn published_child(&self, child: FragmentId) -> FragmentId {
        let live = &self.state.patched_live;
        if live.is_empty() {
            return child;
        }
        self.arena()
            .with(child, |f| boundary_patch(live, f))
            .unwrap_or(child)
    }
}

/// Growing the receipt moves at most a chunk. Once its length is known, each
/// remaining charge copies one chunk into the flat public receipt.
#[derive(Default)]
struct Operations {
    chunks: Vec<Vec<ReceiptOp>>,
    tail: Vec<ReceiptOp>,
    collected: Vec<ReceiptOp>,
    next: usize,
}
impl Operations {
    const CHUNK: usize = 128;

    #[inline]
    fn push(&mut self, direct: bool, op: ReceiptOp) {
        if !direct && self.tail.len() == Self::CHUNK {
            self.chunks.push(core::mem::replace(
                &mut self.tail,
                Vec::with_capacity(Self::CHUNK),
            ));
        }
        self.tail.push(op);
    }

    fn collect_one(&mut self) -> Option<Vec<ReceiptOp>> {
        if self.chunks.is_empty() {
            return Some(core::mem::take(&mut self.tail));
        }
        if self.next == 0 {
            self.collected
                .reserve_exact(self.chunks.len() * Self::CHUNK + self.tail.len());
        }
        if let Some(chunk) = self.chunks.get_mut(self.next) {
            self.collected.append(&mut core::mem::take(chunk));
            self.next += 1;
            return None;
        }
        self.collected.append(&mut self.tail);
        Some(core::mem::take(&mut self.collected))
    }
}

/// Two boxes without a partner at one place of their parents' lists, the old one first.
type Unpaired = [Option<(SceneKey, Visit)>; 2];

fn unpaired(
    (id, f): (FragmentId, &Fragment),
    child: &PlacedChild,
    parent: SceneKey,
    ordinal: usize,
) -> Option<(SceneKey, Visit)> {
    let place = Placement {
        parent: Some(parent),
        offset: child.offset,
        ordinal,
    };
    Some((key(f), Visit { id, place }))
}

#[inline(always)]
fn patched_below(patches: &Option<DiffOverrides<'_>>, f: &Fragment) -> bool {
    let patches = patches.as_ref();
    patches.is_some_and(|ov| ov.above.contains_key(&f.node))
}

/// Whether `budget` pays for a charge for each of the arena's fragments.
fn is_direct(store: &crate::fragment::Storage, budget: &Budget) -> bool {
    budget.remaining >= 64 && budget.remaining as usize >= store.fragments.len()
}

/// Compares one box of both trees. Answers whether the boxes below it can differ.
#[inline(always)]
fn compare_box(
    old: (FragmentId, &Fragment),
    new: (FragmentId, &Fragment),
    patches: &Option<DiffOverrides<'_>>,
    ops: &mut Operations,
    direct: bool,
) -> bool {
    if old.0 == new.0 {
        return !new.1.children.is_empty() && patched_below(patches, new.1);
    }
    if !geometry_eq(old.1, new.1) {
        let op = ReceiptOp::Update {
            key: key(new.1),
            geometry: Geometry::from(new.1),
        };
        ops.push(direct, op);
    }
    !old.1.children.is_empty() || !new.1.children.is_empty()
}

/// One charge of a comparison: `room` is how many children it still visits.
struct Walk<'a, 'b> {
    store: &'a crate::fragment::Storage,
    patches: &'a mut Option<DiffOverrides<'b>>,
    ops: &'a mut Operations,
    lists: &'a mut Vec<Children>,
    direct: bool,
    room: usize,
}
impl<'a> Walk<'a, '_> {
    /// Compares children that share an index, from `idx` on, each with all below it, up to
    /// the first two that are different boxes. `plain`: equal entries hold equal boxes.
    #[inline(always)]
    fn pairs(
        &mut self,
        [olds, news]: [&[PlacedChild]; 2],
        (parent, plain): (SceneKey, bool),
        idx: &mut usize,
    ) -> Unpaired {
        for (o, n) in olds.iter().zip(news) {
            if self.room == 0 {
                break;
            }
            let ordinal = *idx;
            *idx += 1;
            self.room -= 1;
            if !(plain && o == n) {
                let old = resolve_old(self.store, self.patches, o.fragment);
                let new = (n.fragment, frag(self.store, n.fragment));
                if key(old.1) != key(new.1) {
                    return [
                        unpaired(old, o, parent, ordinal),
                        unpaired(new, n, parent, ordinal),
                    ];
                }
                if o.offset != n.offset {
                    let op = ReceiptOp::Replace {
                        key: key(new.1),
                        parent: Some(parent),
                        offset: n.offset,
                    };
                    self.ops.push(self.direct, op);
                }
                if compare_box(old, new, self.patches, self.ops, self.direct) {
                    let below = self.below(old, new, 0);
                    if !matches!(below, [None, None]) {
                        return below;
                    }
                }
            }
        }
        [None, None]
    }

    /// Compares the children of a box from `idx` on, each with all below it, up to the
    /// first place where the two lists hold different boxes. `lists` takes what is left.
    fn below(
        &mut self,
        old: (FragmentId, &'a Fragment),
        new: (FragmentId, &'a Fragment),
        mut idx: usize,
    ) -> Unpaired {
        let (before, after) = (&old.1.children, &new.1.children);
        let plain = !patched_below(self.patches, old.1);
        let (at, parent) = (self.lists.len(), key(new.1));
        let mut found = [None, None];
        let few = before.inline_slice().zip(after.inline_slice());
        let len = if let Some((olds, news)) = few.filter(|(a, b)| a.len() == b.len() && idx == 0) {
            found = self.pairs([olds, news], (parent, plain), &mut idx);
            olds.len()
        } else {
            before.len().max(after.len())
        };
        let shares = plain && len > crate::child_list::INLINE_LIST_CAP;
        while idx < len && self.room > 0 && matches!(found, [None, None]) {
            if shares && idx % CHUNK_SIZE == 0 && before.chunk_ptr_eq(after, idx / CHUNK_SIZE) {
                idx += CHUNK_SIZE;
                self.room -= 1;
                continue;
            }
            let [olds, news] = [before, after].map(|list| {
                let chunk = list.chunk_slice(idx / CHUNK_SIZE);
                chunk.get(idx % CHUNK_SIZE..).unwrap_or(&[])
            });
            found = self.pairs([olds, news], (parent, plain), &mut idx);
            if olds.is_empty() || news.is_empty() {
                let old = olds.first().map(|c| {
                    let old = resolve_old(self.store, self.patches, c.fragment);
                    unpaired(old, c, parent, idx)
                });
                let new = news.first().map(|c| {
                    let new = (c.fragment, frag(self.store, c.fragment));
                    unpaired(new, c, parent, idx)
                });
                found = [old.flatten(), new.flatten()];
                idx += 1;
                self.room -= 1;
            }
        }
        if idx < len {
            // Under what the boxes below left, which is compared before it.
            let rest = Children {
                old: Some(old.0),
                new: Some(new.0),
                index: idx,
            };
            self.lists.insert(at, rest);
        }
        found
    }
}

pub struct ReceiptDiffJob {
    arena: FragmentArena,
    base: Option<FragmentId>,
    root: FragmentId,
    ops: Operations,
    started: bool,
    lists: Vec<Children>,
    old_lists: u32,
    new_lists: u32,
    unmatched: Unmatched,
    finished: bool,
}
impl ReceiptDiffJob {
    #[inline(always)]
    fn push_list(&mut self, children: Children) {
        self.old_lists += u32::from(children.old.is_some());
        self.new_lists += u32::from(children.new.is_some());
        self.lists.push(children);
    }

    #[inline(always)]
    fn pop_list(&mut self) {
        if let Some(children) = self.lists.pop() {
            self.old_lists -= u32::from(children.old.is_some());
            self.new_lists -= u32::from(children.new.is_some());
        }
    }

    pub fn new(arena: &FragmentArena, base: Option<FragmentId>, root: FragmentId) -> Self {
        if let Some(id) = base {
            arena.retain(id)
        }
        arena.retain(root);
        Self {
            arena: arena.clone(),
            base,
            root,
            ops: Operations::default(),
            started: false,
            lists: core::mem::take(&mut arena.store.borrow_mut().receipt_walk),
            old_lists: 0,
            new_lists: 0,
            unmatched: Unmatched::default(),
            finished: false,
        }
    }
    /// Compare against the current boundary replacements, borrowing them in place. `resized`
    /// is for a new width of a root, which changes about as many boxes as the last one did:
    /// the receipt starts with the room that one needed.
    pub(crate) async fn diff_with_patches(
        arena: &FragmentArena,
        base: Option<FragmentId>,
        root: FragmentId,
        live: &PatchedLive,
        above: &Pages<u32>,
        resized: bool,
        slices: &LayoutCheckpoints,
    ) -> (LayoutReceipt, Vec<NodeKey>) {
        let mut consumed = Vec::new();
        let mut patches = (!live.is_empty()).then_some(DiffOverrides {
            live,
            above,
            consumed: &mut consumed,
        });
        let first = slices
            .advance(|budget| {
                Some(Self::begin(
                    arena,
                    base,
                    root,
                    resized,
                    &mut patches,
                    budget,
                ))
            })
            .await;
        let receipt = match first {
            Ok(receipt) => receipt,
            Err(mut diff) => {
                slices
                    .advance(|budget| diff.step_patched(budget, &mut patches))
                    .await
            }
        };
        if resized {
            arena.store.borrow_mut().receipt_len = receipt.ops.len().min(Operations::CHUNK);
        }
        (receipt, consumed)
    }

    /// The first charge of a comparison, without a job; `Err` is the job for what it leaves.
    /// The job is boxed, as the future that waits on it is allocated in every turn.
    fn begin(
        arena: &FragmentArena,
        base: Option<FragmentId>,
        root: FragmentId,
        resized: bool,
        patches: &mut Option<DiffOverrides<'_>>,
        budget: &mut Budget,
    ) -> Result<LayoutReceipt, Box<Self>> {
        let store = arena.store.borrow();
        let Some(old) = base else {
            let fresh = patches
                .is_none()
                .then(|| emit_fresh_tree(&store, root, budget));
            drop(store);
            return fresh
                .flatten()
                .ok_or_else(|| Box::new(Self::new(arena, None, root)));
        };
        let direct = is_direct(&store, budget);
        budget.charge(1);
        let (mut ops, mut lists) = (Operations::default(), Vec::new());
        if resized {
            ops.tail.reserve_exact(store.receipt_len);
        }
        let (old, new) = ((old, frag(&store, old)), (root, frag(&store, root)));
        let mut unpaired = [None, None];
        if compare_box(old, new, patches, &mut ops, direct) {
            let mut walk = Walk {
                store: &store,
                patches,
                ops: &mut ops,
                lists: &mut lists,
                direct,
                room: 256,
            };
            unpaired = walk.below(old, new, 0);
        }
        drop(store);
        let done = lists.is_empty() && ops.chunks.is_empty();
        if done && matches!(unpaired, [None, None]) {
            return Ok(LayoutReceipt {
                base_root: base,
                new_root: root,
                ops: ops.tail,
            });
        }
        let mut diff = Box::new(Self::new(arena, base, root));
        diff.started = true;
        diff.old_lists = lists.len() as u32;
        diff.new_lists = diff.old_lists;
        diff.lists.append(&mut lists);
        diff.ops = ops;
        for (side, old) in unpaired.into_iter().zip([true, false]) {
            if let Some((k, visit)) = side {
                diff.unmatched.insert(k, Edge { visit, old });
            }
        }
        Err(diff)
    }

    #[inline(always)]
    fn advance_list(&mut self, idx: usize, len: usize) {
        if idx >= len {
            self.pop_list();
        } else {
            self.lists.last_mut().unwrap().index = idx;
        }
    }

    #[inline(always)]
    fn emit_insert(&mut self, direct: bool, f: &Fragment, placement: Placement) {
        let record = SceneRecord {
            geometry: Geometry::from(f),
            placement,
        };
        self.ops.push(
            direct,
            ReceiptOp::Insert {
                key: key(f),
                record,
            },
        );
    }

    fn unmatched(
        &mut self,
        k: SceneKey,
        visit: Visit,
        old: bool,
        store: &crate::fragment::Storage,
        patches: &mut Option<DiffOverrides<'_>>,
        direct: bool,
    ) {
        if let Some(mut pair) = self.unmatched.take(k, None) {
            if old {
                pair.old = Some(visit);
            } else {
                pair.new = Some(visit);
            }
            self.compare(pair, store, patches, direct);
        } else {
            self.unmatched.insert(k, Edge { visit, old });
        }
    }

    fn compare(
        &mut self,
        pair: Pair,
        store: &crate::fragment::Storage,
        patches: &mut Option<DiffOverrides<'_>>,
        direct: bool,
    ) {
        let has_children = match (pair.old, pair.new) {
            (Some(a), Some(b)) => {
                if a.id == b.id && a.place == b.place && patches.is_none() {
                    return;
                }
                let new = frag(store, b.id);
                let k = key(new);
                let old = if a.id == b.id {
                    new
                } else {
                    let prev = frag(store, a.id);
                    let old_key = key(prev);
                    if old_key != k {
                        self.unmatched(old_key, a, true, store, patches, direct);
                        self.unmatched(k, b, false, store, patches, direct);
                        return;
                    }
                    prev
                };
                if a.place.parent != b.place.parent || a.place.offset != b.place.offset {
                    let op = ReceiptOp::Replace {
                        key: k,
                        parent: b.place.parent,
                        offset: b.place.offset,
                    };
                    self.ops.push(direct, op);
                }
                if a.place.ordinal != b.place.ordinal {
                    let op = ReceiptOp::Reorder {
                        key: k,
                        ordinal: b.place.ordinal,
                    };
                    self.ops.push(direct, op);
                }
                compare_box((a.id, old), (b.id, new), patches, &mut self.ops, direct)
            }
            (None, Some(b)) => {
                let f = frag(store, b.id);
                self.emit_insert(direct, f, b.place);
                !f.children.is_empty()
            }
            (Some(a), None) => {
                let f = frag(store, a.id);
                self.ops.push(direct, ReceiptOp::Remove { key: key(f) });
                !f.children.is_empty()
            }
            (None, None) => unreachable!(),
        };
        if has_children {
            self.push_list(Children {
                old: pair.old.map(|v| v.id),
                new: pair.new.map(|v| v.id),
                index: 0,
            });
        }
    }

    fn step_one_sided(
        &mut self,
        parent_id: FragmentId,
        mut idx: usize,
        is_old: bool,
        store: &crate::fragment::Storage,
        patches: &mut Option<DiffOverrides<'_>>,
        direct: bool,
        work: &mut usize,
        limit: usize,
    ) {
        let parent = frag(store, parent_id);
        let parent_key = key(parent);
        let len = parent.children.len();
        let pure = if is_old {
            self.new_lists == 0 && self.unmatched.new_count == 0
        } else {
            self.old_lists == 0 && self.unmatched.old_count == 0
        };
        let mut descended = None;
        let mut deferred = None;
        while *work < limit && idx < len {
            let (slice, start) = child_slice(&parent.children, idx);
            let run = (slice.len() - start).min(len - idx).min(limit - *work);
            let base_idx = idx;
            for (k, ch) in slice[start..start + run].iter().enumerate() {
                let cur_idx = base_idx + k;
                idx = cur_idx + 1;
                *work += 1;
                let (fid, f) = if is_old {
                    resolve_old(store, patches, ch.fragment)
                } else {
                    (ch.fragment, frag(store, ch.fragment))
                };
                let place = Placement {
                    parent: Some(parent_key),
                    ordinal: cur_idx,
                    offset: ch.offset,
                };
                if !pure {
                    deferred = Some((key(f), Visit { id: fid, place }));
                    break;
                }
                if is_old {
                    self.ops.push(direct, ReceiptOp::Remove { key: key(f) });
                } else {
                    self.emit_insert(direct, f, place);
                }
                if !f.children.is_empty() {
                    descended = Some(Children {
                        old: is_old.then_some(fid),
                        new: (!is_old).then_some(fid),
                        index: 0,
                    });
                    break;
                }
            }
            if descended.is_some() || deferred.is_some() {
                break;
            }
        }
        self.advance_list(idx, len);
        if let Some(child) = descended {
            self.push_list(child);
        } else if let Some((fk, v)) = deferred {
            self.unmatched(fk, v, is_old, store, patches, direct);
            *work += 3 * self.unmatched.take_page_changes();
        }
    }

    fn step_diff_batch(
        &mut self,
        store: &crate::fragment::Storage,
        patches: &mut Option<DiffOverrides<'_>>,
        direct: bool,
        limit: usize,
    ) {
        if !core::mem::replace(&mut self.started, true) {
            let place = Placement::default();
            let old = self.base.map(|id| Visit { id, place });
            let new = Some(Visit {
                id: self.root,
                place,
            });
            self.compare(Pair { old, new }, store, patches, direct);
        }
        let mut work = 0usize;
        while work < limit {
            let Some(last) = self.lists.last() else {
                if self.unmatched.is_empty() {
                    break;
                }
                if let Some(pair) = self.unmatched.next_edge() {
                    self.compare(pair, store, patches, direct);
                }
                work += 1 + 3 * self.unmatched.take_page_changes();
                continue;
            };
            let (old_id, new_id, idx) = (last.old, last.new, last.index);
            let (Some(oid), Some(nid)) = (old_id, new_id) else {
                let (pid, is_old) = (old_id.or(new_id).unwrap(), old_id.is_some());
                self.step_one_sided(pid, idx, is_old, store, patches, direct, &mut work, limit);
                continue;
            };
            // The pair being walked is off the stack, and goes back with children left.
            self.pop_list();
            let lists = self.lists.len();
            let mut walk = Walk {
                store,
                patches,
                ops: &mut self.ops,
                lists: &mut self.lists,
                direct,
                room: limit - work,
            };
            let unpaired = walk.below((oid, frag(store, oid)), (nid, frag(store, nid)), idx);
            work = limit - walk.room;
            let left = (self.lists.len() - lists) as u32;
            self.old_lists += left;
            self.new_lists += left;
            for (side, old) in unpaired.into_iter().zip([true, false]) {
                if let Some((k, visit)) = side {
                    self.unmatched(k, visit, old, store, patches, direct);
                }
            }
            work += 3 * self.unmatched.take_page_changes();
        }
    }
    /// Each charge admits at most 256 entries or fragment visits.
    pub fn step(&mut self, budget: &mut Budget) -> Option<LayoutReceipt> {
        self.step_patched(budget, &mut None)
    }
    /// Takes back the receipt this diff has just returned, for a job that applies the
    /// writes queued behind its layout before it accepts it: the diff holds the receipt
    /// as a list it has not finished, and `kept` returns it.
    pub(crate) fn keep(&mut self, receipt: LayoutReceipt) {
        self.arena
            .retire_values(core::mem::take(&mut self.ops.chunks));
        self.ops.tail = receipt.ops;
        self.finished = false;
    }
    /// The receipt `keep` took back.
    pub(crate) fn kept(&mut self) -> LayoutReceipt {
        self.finished = true;
        LayoutReceipt {
            base_root: self.base,
            new_root: self.root,
            ops: core::mem::take(&mut self.ops.tail),
        }
    }
    fn step_patched(
        &mut self,
        budget: &mut Budget,
        patches: &mut Option<DiffOverrides<'_>>,
    ) -> Option<LayoutReceipt> {
        if self.finished {
            return None;
        }
        let arena = self.arena.clone();
        let store = arena.store.borrow();
        // One charge per arena slot covers both walks, including page changes.
        // A later one-unit slice must never have to grow an oversized tail.
        let direct = self.ops.chunks.is_empty() && is_direct(&store, budget);
        if self.base.is_none() && patches.is_none() && !self.started {
            if let Some(receipt) = emit_fresh_tree(&store, self.root, budget) {
                drop(store);
                self.started = true;
                self.finished = true;
                return Some(receipt);
            }
        }
        while budget.charge(1) {
            self.step_diff_batch(&store, patches, direct, 256);
            if self.lists.is_empty() && self.unmatched.is_empty() {
                if let Some(ops) = self.ops.collect_one() {
                    drop(store);
                    core::mem::take(&mut self.unmatched).retire(&self.arena);
                    self.finished = true;
                    return Some(LayoutReceipt {
                        base_root: self.base,
                        new_root: self.root,
                        ops,
                    });
                }
            }
        }
        None
    }
}
impl Drop for ReceiptDiffJob {
    fn drop(&mut self) {
        if !self.finished {
            self.arena.retire_values(core::mem::take(&mut self.lists));
            core::mem::take(&mut self.unmatched).retire(&self.arena);
            self.arena
                .retire_values(core::mem::take(&mut self.ops.chunks));
        } else if self.lists.capacity() <= 64 {
            self.arena.store.borrow_mut().receipt_walk = core::mem::take(&mut self.lists);
        }
        if let Some(id) = self.base {
            self.arena.release(id)
        }
        self.arena.release(self.root)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SceneModel {
    pub root: Option<FragmentId>,
    pub records: HashMap<SceneKey, SceneRecord>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotRequired;
pub fn apply_receipt(
    scene: &mut SceneModel,
    receipt: &LayoutReceipt,
) -> Result<(), SnapshotRequired> {
    if scene.root != receipt.base_root {
        return Err(SnapshotRequired);
    }
    // A move across unmatched ancestors may retire and insert the same key in one transition.
    for op in &receipt.ops {
        if let ReceiptOp::Remove { key } = op {
            scene.records.remove(key);
        }
    }
    for op in &receipt.ops {
        match op {
            ReceiptOp::Insert { key, record } => {
                scene.records.insert(*key, record.clone());
            }
            ReceiptOp::Update { key, geometry } => {
                scene.records.get_mut(key).unwrap().geometry = geometry.clone()
            }
            ReceiptOp::Replace {
                key,
                parent,
                offset,
            } => {
                let p = &mut scene.records.get_mut(key).unwrap().placement;
                p.parent = *parent;
                p.offset = *offset;
            }
            ReceiptOp::Reorder { key, ordinal } => {
                scene.records.get_mut(key).unwrap().placement.ordinal = *ordinal
            }
            ReceiptOp::Remove { .. } => {}
        }
    }
    scene.root = Some(receipt.new_root);
    Ok(())
}
pub fn fresh_walk(arena: &FragmentArena, root: FragmentId) -> SceneModel {
    let mut records = HashMap::new();
    let mut stack = vec![(root, Placement::default())];
    while let Some((id, placement)) = stack.pop() {
        arena.with(id, |f| {
            records.insert(
                key(f),
                SceneRecord {
                    geometry: Geometry::from(f),
                    placement,
                },
            );
            for (ordinal, c) in f.children.iter().enumerate() {
                stack.push((
                    c.fragment,
                    Placement {
                        parent: Some(key(f)),
                        offset: c.offset,
                        ordinal,
                    },
                ))
            }
        });
    }
    SceneModel {
        root: Some(root),
        records,
    }
}

#[cfg(test)]
#[path = "receipt_tests.rs"]
mod tests;
