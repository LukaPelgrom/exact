//! Opt-in virtualized list row replacement pairs (`Revision::replaces`, LLP 1251.000).
//!
//! Computes one-to-one `Replace { node, from }` hints directly across the consumer's
//! acknowledged `Tables` and the outgoing delta `Revision` for active virtualized list
//! containers. Compiled into both `exact-scene` and `exact-scene-images` (`P11`) and linked
//! strictly via function-pointer opt-in so non-list products and Android pay `+0 B` (`P9`).

#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{flag, Host, Item, Kind, Node, Replace, Revision, Role, Table, Tables};
#[cfg(exact_core_no_std)]
use alloc::collections::{BTreeMap as FastMap, BTreeSet as FastSet};
#[cfg(test)]
use alloc::collections::{BTreeMap, VecDeque};
use core::ops::Range;
#[cfg(not(exact_core_no_std))]
type FastMap<K, V> =
    std::collections::HashMap<K, V, std::hash::BuildHasherDefault<exact_schema::IdHasher>>;
#[cfg(not(exact_core_no_std))]
type FastSet<K> =
    std::collections::HashSet<K, std::hash::BuildHasherDefault<exact_schema::IdHasher>>;

#[inline]
fn fast_map_with_capacity<K, V>(cap: usize) -> FastMap<K, V> {
    #[cfg(not(exact_core_no_std))]
    {
        FastMap::with_capacity_and_hasher(cap, Default::default())
    }
    #[cfg(exact_core_no_std)]
    {
        let _ = cap;
        FastMap::new()
    }
}

#[inline]
fn fast_set_with_capacity<K>(cap: usize) -> FastSet<K> {
    #[cfg(not(exact_core_no_std))]
    {
        FastSet::with_capacity_and_hasher(cap, Default::default())
    }
    #[cfg(exact_core_no_std)]
    {
        let _ = cap;
        FastSet::new()
    }
}

/// Node flags that affect concrete UIKit view construction or gesture setup, matching
/// `apple/swift/RowRecycle.swift` and `apple/tool/src/build/swift_hooks.rs`.
/// `flag::NATIVEHOVER` is only set when hover is bound, so one uniform mask agrees with
/// both hover and non-hover products.
pub const SHAPE_FLAGS: u32 =
    flag::PRESSABLE | flag::SCROLLS | flag::NATIVEHOVER | flag::FIELDMULTILINE;

/// Function-pointer signature for opt-in row-pair collection (`P9`).
///
/// `held_pos` optionally provides sorted `(node_id, index_in_held_items)` pairs for the
/// active list parents, removed nodes and held nodes entering a list as rows.
pub type PairFn = fn(&Tables, &Revision, &[u32], Option<&[(u32, usize)]>) -> Vec<Replace>;

/// Upper bound on nodes per paired row subtree to bound pathological rows.
const MAX_ROW_SUBTREE_NODES: usize = 512;

/// Maximum symmetric leaf insertions/deletions allowed under one non-leaf parent in Pass 2.
const MAX_LEAF_EDITS_PER_PARENT: usize = 1;

/// Maximum total symmetric leaf insertions/deletions across one row in Pass 2.
const MAX_LEAF_EDITS_PER_ROW: usize = 2;

const FIELD_KIND: u32 = Kind::Field as u32;
const CANVAS_KIND: u32 = Kind::Canvas as u32;
const WEBVIEW_KIND: u32 = Kind::WebView as u32;
const VIDEO_KIND: u32 = Kind::Video as u32;
const NATIVE_VIEW_KIND: u32 = Kind::NativeView as u32;
const LISTITEM_ROLE: u32 = Role::Listitem as u32;

/// Test-only fault seeds for W1 negative-control verification.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PairSeed {
    #[default]
    None,
    /// Ignore `Kind::Field` exclusion (allows rows containing fields to pair).
    AllowFields,
    /// Ignore `Role::Listitem` filter (allows spacers or non-row children to pair).
    SkipRoleFilter,
    /// Compute UIKit tier without `flag::FOCUSABLE` promotion.
    IgnoreFocusableTier,
    /// Match Pass 2 by bare root wrapper shape instead of non-leaf skeleton + leaf edits.
    BareRootPass2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ShapeNode {
    kind: u32,
    tier: u32,
    shape_flags: u32,
    children: u32,
}

const ZERO_SHAPE: ShapeNode = ShapeNode { kind: 0, tier: 0, shape_flags: 0, children: 0 };

type NonLeafKey = (u32, u32, u32);

#[derive(Clone, Copy)]
struct RowSlot {
    root: u32,
    shape_start: u32,
    shape_end: u32,
    matched: bool,
}

impl RowSlot {
    #[inline]
    fn shape_range(&self) -> Range<usize> {
        self.shape_start as usize..self.shape_end as usize
    }
}

const ZERO_ROW_SLOT: RowSlot = RowSlot { root: 0, shape_start: 0, shape_end: 0, matched: false };

enum SmallVec<T: Copy, const N: usize> {
    Inline { buf: [T; N], len: usize },
    Heap(Vec<T>),
}

impl<T: Copy, const N: usize> SmallVec<T, N> {
    #[inline]
    fn new(zero: T) -> Self {
        Self::Inline { buf: [zero; N], len: 0 }
    }

    #[inline]
    fn len(&self) -> usize {
        match self {
            Self::Inline { len, .. } => *len,
            Self::Heap(v) => v.len(),
        }
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    fn as_slice(&self) -> &[T] {
        match self {
            Self::Inline { buf, len } => &buf[..*len],
            Self::Heap(v) => v,
        }
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [T] {
        match self {
            Self::Inline { buf, len } => &mut buf[..*len],
            Self::Heap(v) => v,
        }
    }

    #[inline]
    fn clear(&mut self) {
        match self {
            Self::Inline { len, .. } => *len = 0,
            Self::Heap(v) => v.clear(),
        }
    }

    #[inline]
    fn truncate(&mut self, new_len: usize) {
        match self {
            Self::Inline { len, .. } => *len = (*len).min(new_len),
            Self::Heap(v) => v.truncate(new_len),
        }
    }

    #[inline]
    fn reserve(&mut self, additional: usize) {
        match self {
            Self::Inline { buf, len } => {
                if *len + additional > N {
                    let mut v = Vec::with_capacity(*len + additional);
                    v.extend_from_slice(&buf[..*len]);
                    *self = Self::Heap(v);
                }
            }
            Self::Heap(v) => v.reserve(additional),
        }
    }

    #[inline]
    fn push(&mut self, value: T) {
        match self {
            Self::Inline { buf, len } => {
                if *len < N {
                    buf[*len] = value;
                    *len += 1;
                } else {
                    let mut v = Vec::with_capacity(N * 2);
                    v.extend_from_slice(&buf[..]);
                    v.push(value);
                    *self = Self::Heap(v);
                }
            }
            Self::Heap(v) => v.push(value),
        }
    }

    #[inline]
    fn pop(&mut self) -> Option<T> {
        match self {
            Self::Inline { buf, len } => {
                if *len == 0 {
                    None
                } else {
                    *len -= 1;
                    Some(buf[*len])
                }
            }
            Self::Heap(v) => v.pop(),
        }
    }
}

struct SmallU32Set<const N: usize> {
    min: u32,
    max: u32,
    inner: SmallU32SetInner<N>,
}

enum SmallU32SetInner<const N: usize> {
    Inline { buf: [u32; N], len: usize },
    Heap(FastSet<u32>),
}

impl<const N: usize> SmallU32Set<N> {
    #[inline]
    fn with_expected(cap: usize) -> Self {
        let inner = if cap <= N {
            SmallU32SetInner::Inline { buf: [0; N], len: 0 }
        } else {
            SmallU32SetInner::Heap(fast_set_with_capacity(cap))
        };
        Self { min: u32::MAX, max: 0, inner }
    }

    #[inline]
    fn len(&self) -> usize {
        match &self.inner {
            SmallU32SetInner::Inline { len, .. } => *len,
            SmallU32SetInner::Heap(s) => s.len(),
        }
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    fn contains(&self, id: &u32) -> bool {
        let v = *id;
        if v < self.min || v > self.max {
            return false;
        }
        match &self.inner {
            SmallU32SetInner::Inline { buf, len } => buf[..*len].contains(id),
            SmallU32SetInner::Heap(s) => s.contains(id),
        }
    }

    #[inline]
    fn insert(&mut self, id: u32) -> bool {
        let inserted = match &mut self.inner {
            SmallU32SetInner::Inline { buf, len } => {
                if id >= self.min && id <= self.max && buf[..*len].contains(&id) {
                    return false;
                }
                if *len < N {
                    buf[*len] = id;
                    *len += 1;
                    true
                } else {
                    let mut set = fast_set_with_capacity(N * 2);
                    set.extend(buf.iter().copied());
                    set.insert(id);
                    self.inner = SmallU32SetInner::Heap(set);
                    true
                }
            }
            SmallU32SetInner::Heap(s) => s.insert(id),
        };
        self.min = self.min.min(id);
        self.max = self.max.max(id);
        inserted
    }

    #[inline]
    fn remove(&mut self, id: &u32) {
        if *id < self.min || *id > self.max {
            return;
        }
        match &mut self.inner {
            SmallU32SetInner::Inline { buf, len } => {
                if let Some(pos) = buf[..*len].iter().position(|x| x == id) {
                    *len -= 1;
                    buf[pos] = buf[*len];
                }
            }
            SmallU32SetInner::Heap(s) => {
                s.remove(id);
            }
        }
    }
}

enum RevNodes<'a> {
    Sorted { nodes: &'a [Node], min: u32, max: u32 },
    Inline(&'a [Node]),
    Heap(FastMap<u32, &'a Node>),
}

impl<'a> RevNodes<'a> {
    fn build(nodes: &'a [Node]) -> Option<Self> {
        if nodes.windows(2).all(|pair| pair[0].node < pair[1].node) {
            let min = nodes.first().map_or(u32::MAX, |n| n.node);
            let max = nodes.last().map_or(0, |n| n.node);
            return Some(Self::Sorted { nodes, min, max });
        }
        if nodes.len() <= 8 {
            for (i, n) in nodes.iter().enumerate() {
                if nodes[..i].iter().any(|prev| prev.node == n.node) {
                    return None;
                }
            }
            Some(Self::Inline(nodes))
        } else {
            let mut map = fast_map_with_capacity(nodes.len());
            for n in nodes {
                if map.insert(n.node, n).is_some() {
                    return None;
                }
            }
            Some(Self::Heap(map))
        }
    }

    #[inline]
    fn get(&self, id: &u32) -> Option<&'a Node> {
        match self {
            Self::Sorted { nodes, min, max } => {
                let v = *id;
                if v < *min || v > *max {
                    return None;
                }
                nodes.binary_search_by_key(&v, |n| n.node).ok().map(|i| &nodes[i])
            }
            Self::Inline(nodes) => nodes.iter().find(|n| n.node == *id),
            Self::Heap(m) => m.get(id).copied(),
        }
    }

    #[inline]
    fn contains_key(&self, id: &u32) -> bool {
        self.get(id).is_some()
    }
}

/// Collect one-to-one `Replace { node, from }` row pairs across `(held, rev)` for active
/// virtualized list containers in `list_parents`. A supplied index must include
/// held list parents, removed nodes and any existing node gaining a list item role.
pub fn collect_from_revision(
    held: &Tables,
    rev: &Revision,
    list_parents: &[u32],
    held_pos: Option<&[(u32, usize)]>,
) -> Vec<Replace> {
    collect_inner(
        held,
        rev,
        list_parents,
        held_pos.map(Positions::Sorted),
        #[cfg(test)]
        PairSeed::None,
        #[cfg(test)]
        None,
    )
}

/// Look up a host node in the same projection that owns the held tables.
pub fn collect_indexed(
    held: &Tables,
    rev: &Revision,
    list_parents: &[u32],
    lookup: &dyn Fn(u32) -> Option<usize>,
) -> Vec<Replace> {
    collect_inner(
        held,
        rev,
        list_parents,
        Some(Positions::Index(lookup)),
        #[cfg(test)]
        PairSeed::None,
        #[cfg(test)]
        None,
    )
}

enum Positions<'a> {
    Sorted(&'a [(u32, usize)]),
    Index(&'a dyn Fn(u32) -> Option<usize>),
}

#[cfg(test)]
pub(crate) fn collect_from_revision_measured(
    held: &Tables,
    rev: &Revision,
    list_parents: &[u32],
    held_pos: Option<&[(u32, usize)]>,
    seed: PairSeed,
    held_visits: Option<&core::cell::Cell<usize>>,
) -> Vec<Replace> {
    collect_inner(held, rev, list_parents, held_pos.map(Positions::Sorted), seed, held_visits)
}

fn collect_inner(
    held: &Tables,
    rev: &Revision,
    list_parents: &[u32],
    held_pos: Option<Positions<'_>>,
    #[cfg(test)] seed: PairSeed,
    #[cfg(test)] held_visits: Option<&core::cell::Cell<usize>>,
) -> Vec<Replace> {
    if rev.header.whole != 0
        || rev.removals.is_empty()
        || rev.nodes.is_empty()
        || list_parents.is_empty()
    {
        return Vec::new();
    }

    #[cfg(test)]
    let skip_role = seed == PairSeed::SkipRoleFilter;
    #[cfg(not(test))]
    let skip_role = false;
    // Non-list turns (overlays, sidebars, edits) emit no listitem role rows: exit before
    // allocating hash tables or scanning held items.
    if !skip_role && !rev.roles.iter().any(|r| r.role == LISTITEM_ROLE) {
        return Vec::new();
    }

    let node_table = Table::Node as u32;
    let node_removals = rev.removals.iter().filter(|r| r.table == node_table).count();
    if node_removals == 0 {
        return Vec::new();
    }

    // Index `rev.nodes` with duplicate-record refusal, matching `RowRecycle.swift:71`.
    let Some(rev_nodes) = RevNodes::build(&rev.nodes) else {
        return Vec::new();
    };

    let mut removed: SmallU32Set<16> = SmallU32Set::with_expected(node_removals);
    // Any node that is both removed and upserted is a generation-only replacement whose
    // parent's child-ID list might be unchanged (so the parent may not appear in `rev.nodes`).
    let mut replaced_in_place: SmallU32Set<8> = SmallU32Set::with_expected(0);
    for r in &rev.removals {
        if r.table == node_table {
            let id = r.key as u32;
            if removed.insert(id) && rev_nodes.contains_key(&id) {
                replaced_in_place.insert(id);
            }
        }
    }
    if removed.is_empty() {
        return Vec::new();
    }

    // Filter to unique live list parents that were not themselves removed.
    // When there are no in-place generation replacements, only list parents whose child list
    // changed (and therefore appear in `rev_nodes`) can possibly have leaving/entering rows.
    let mut candidate_parents: SmallVec<u32, 8> = SmallVec::new(0);
    let filter_changed = replaced_in_place.is_empty();
    for &p in list_parents {
        if !removed.contains(&p)
            && (!filter_changed || rev_nodes.contains_key(&p))
            && !candidate_parents.as_slice().contains(&p)
        {
            candidate_parents.push(p);
        }
    }
    if candidate_parents.is_empty() {
        return Vec::new();
    }

    // A standalone producer can lack the projection that owns the row index.
    let built_pos: FastMap<u32, usize> = if held_pos.is_some() {
        fast_map_with_capacity(0)
    } else {
        let mut extra_wanted: FastSet<u32> = fast_set_with_capacity(candidate_parents.len() + 8);
        extra_wanted.extend(candidate_parents.as_slice().iter().copied());
        // A node gaining a list item role can have moved here from another parent.
        for r in &rev.roles {
            if r.role == LISTITEM_ROLE && !removed.contains(&r.node) {
                extra_wanted.insert(r.node);
            }
        }
        let mut map = fast_map_with_capacity(removed.len() + candidate_parents.len());
        for (idx, item) in held.items.iter().enumerate() {
            #[cfg(test)]
            if let Some(c) = held_visits {
                c.set(c.get() + 1);
            }
            let id = item.node.node;
            if removed.contains(&id) || extra_wanted.contains(&id) {
                map.insert(id, idx);
            }
        }
        map
    };

    let lookup_held = |id: u32| -> Option<usize> {
        #[cfg(test)]
        if let Some(c) = held_visits {
            c.set(c.get() + 1);
        }
        match held_pos {
            Some(Positions::Index(lookup)) => lookup(id),
            Some(Positions::Sorted(slice)) => {
                slice.binary_search_by_key(&id, |&(nid, _)| nid).ok().map(|i| slice[i].1)
            }
            None => built_pos.get(&id).copied(),
        }
    };

    let rev_listitems: SmallU32Set<16> = if skip_role {
        SmallU32Set::with_expected(0)
    } else {
        let mut set = SmallU32Set::with_expected(0);
        for r in &rev.roles {
            if r.role == LISTITEM_ROLE {
                set.insert(r.node);
            } else if !set.is_empty() {
                set.remove(&r.node);
            }
        }
        if set.is_empty() {
            return Vec::new();
        }
        set
    };
    let track_used = candidate_parents.len() > 1;
    let mut replaces = Vec::new();
    let mut used_from: SmallU32Set<8> = SmallU32Set::with_expected(0);
    let mut used_node: SmallU32Set<8> = SmallU32Set::with_expected(0);
    let mut shape_arena: SmallVec<ShapeNode, 32> = SmallVec::new(ZERO_SHAPE);
    let mut walk_stack: SmallVec<u32, 16> = SmallVec::new(0);
    let mut leaving_roots: SmallVec<u32, 8> = SmallVec::new(0);
    let mut entering_roots: SmallVec<u32, 8> = SmallVec::new(0);
    let mut leaving: SmallVec<RowSlot, 8> = SmallVec::new(ZERO_ROW_SLOT);
    let mut entering: SmallVec<RowSlot, 8> = SmallVec::new(ZERO_ROW_SLOT);
    let mut buckets = Buckets::default();
    let mut skel_arena: Vec<NonLeafKey> = Vec::new();
    let mut leaving_skels: Vec<Range<usize>> = Vec::new();
    let mut ent_skel: Vec<NonLeafKey> = Vec::new();

    for &p in candidate_parents.as_slice() {
        let Some(p_idx) = lookup_held(p) else {
            continue;
        };
        let Some(held_parent) = held.items.get(p_idx) else {
            continue;
        };
        if held_parent.node.node != p {
            continue;
        }
        let parent_changed = rev_nodes.contains_key(&p);
        if !parent_changed && !held_parent.children.iter().any(|c| replaced_in_place.contains(c)) {
            continue;
        }
        let new_children: &[u32] = match rev_nodes.get(&p) {
            Some(next_p) => {
                let Some(slice) = rev_children_slice(rev, next_p) else {
                    continue;
                };
                slice
            }
            None => &held_parent.children,
        };

        // Direct leaving row wrappers under `p` in `held` order.
        leaving_roots.clear();
        leaving_roots.reserve(held_parent.children.len().min(removed.len()));
        for &c in &held_parent.children {
            if !removed.contains(&c) || (track_used && used_from.contains(&c)) {
                continue;
            }
            if !skip_role && !is_held_listitem(held, c) {
                continue;
            }
            leaving_roots.push(c);
        }
        if leaving_roots.is_empty() {
            continue;
        }

        // Direct entering row wrappers under `p` in `rev` order.
        entering_roots.clear();
        entering_roots.reserve(if skip_role {
            new_children.len().min(rev.nodes.len())
        } else {
            new_children.len().min(rev_listitems.len())
        });
        let need_held_kids_check = parent_changed && matches!(held_pos, Some(Positions::Sorted(_)));
        let mut held_kids: Option<FastSet<u32>> = None;
        for &c in new_children {
            if (track_used && used_node.contains(&c)) || (!skip_role && !rev_listitems.contains(&c))
            {
                continue;
            }
            let Some(next_node) = rev_nodes.get(&c) else {
                continue;
            };
            let is_created = if let Some(old_idx) = lookup_held(c) {
                if let Some(old_item) = held.items.get(old_idx) {
                    old_item.node.node == c
                        && removed.contains(&c)
                        && old_item.node.generation != next_node.generation
                } else {
                    false
                }
            } else if removed.contains(&c) || !need_held_kids_check {
                true
            } else if held_parent.children.len() <= 128 {
                !held_parent.children.contains(&c)
            } else {
                let set = held_kids.get_or_insert_with(|| {
                    let mut s = fast_set_with_capacity(held_parent.children.len());
                    s.extend(held_parent.children.iter().copied());
                    s
                });
                !set.contains(&c)
            };
            if !is_created {
                continue;
            }
            entering_roots.push(c);
        }
        if entering_roots.is_empty() {
            continue;
        }

        // Build preorder shapes into the flat arena for each eligible leaving and entering row.
        shape_arena.clear();
        let est_nodes = leaving_roots.len().saturating_add(entering_roots.len()).saturating_mul(8);
        shape_arena.reserve(est_nodes);
        leaving.clear();
        leaving.reserve(leaving_roots.len());
        for &root in leaving_roots.as_slice() {
            let Some(start) = lookup_held(root) else {
                continue;
            };
            let Some(shape) = walk_held_subtree(
                &held.items,
                start,
                root,
                &mut shape_arena,
                &mut walk_stack,
                #[cfg(test)]
                seed,
                #[cfg(test)]
                held_visits,
            ) else {
                continue;
            };
            leaving.push(RowSlot {
                root,
                shape_start: shape.start as u32,
                shape_end: shape.end as u32,
                matched: false,
            });
        }
        entering.clear();
        entering.reserve(entering_roots.len());
        for &root in entering_roots.as_slice() {
            let Some(shape) = walk_rev_subtree(
                rev,
                &rev_nodes,
                root,
                &mut shape_arena,
                &mut walk_stack,
                #[cfg(test)]
                seed,
            ) else {
                continue;
            };
            entering.push(RowSlot {
                root,
                shape_start: shape.start as u32,
                shape_end: shape.end as u32,
                matched: false,
            });
        }
        if leaving.is_empty() || entering.is_empty() {
            continue;
        }

        // Both passes prepend rows in reverse order so the first match is the
        // earliest compatible row in the held list, even on a hash collision.
        let arena = shape_arena.as_slice();
        buckets.reset(leaving.len());
        for (i, row) in leaving.as_slice().iter().enumerate().rev() {
            buckets.prepend(hash_shape(&arena[row.shape_range()]), i);
        }
        replaces.reserve(leaving.len().min(entering.len()));
        let mut pair = |old: &mut RowSlot, new: &mut RowSlot| {
            old.matched = true;
            new.matched = true;
            if track_used {
                used_from.insert(old.root);
                used_node.insert(new.root);
            }
            replaces.push(Replace::new(new.root, old.root));
        };
        let mut matched_count = 0;
        let leaving_slice = leaving.as_mut_slice();
        for ent in entering.as_mut_slice() {
            let shape = &arena[ent.shape_range()];
            if let Some(i) =
                buckets.take(hash_shape(shape), |i| &arena[leaving_slice[i].shape_range()] == shape)
            {
                pair(&mut leaving_slice[i], ent);
                matched_count += 1;
            }
        }
        if matched_count == leaving_slice.len() || matched_count == entering.len() {
            continue;
        }

        // Pass 2: symmetric bounded conditional-leaf variant fallback on remaining unmatched rows.
        #[cfg(test)]
        if seed == PairSeed::BareRootPass2 {
            let mut root_buckets: BTreeMap<NonLeafKey, VecDeque<usize>> = BTreeMap::new();
            for (i, row) in leaving_slice.iter().enumerate() {
                if !row.matched {
                    let r = arena[row.shape_start as usize];
                    root_buckets.entry((r.kind, r.tier, r.shape_flags)).or_default().push_back(i);
                }
            }
            for ent in entering.as_mut_slice() {
                if ent.matched {
                    continue;
                }
                let r = arena[ent.shape_start as usize];
                if let Some(bucket) = root_buckets.get_mut(&(r.kind, r.tier, r.shape_flags)) {
                    if let Some(li) = bucket.pop_front() {
                        pair(&mut leaving_slice[li], ent);
                    }
                }
            }
            continue;
        }

        skel_arena.clear();
        let unmatched_leaving = leaving_slice.len() - matched_count;
        skel_arena.reserve(unmatched_leaving.saturating_mul(4));
        ent_skel.reserve(8);
        leaving_skels.clear();
        leaving_skels.resize(leaving_slice.len(), 0..0);
        buckets.reset(leaving_slice.len());
        for (i, row) in leaving_slice.iter().enumerate().rev() {
            if row.matched {
                continue;
            }
            let skel = push_non_leaf_skeleton(&arena[row.shape_range()], &mut skel_arena);
            // Require at least one non-leaf descendant beyond the listitem wrapper root so
            // flat or unrelated 1-level rows cannot collide on bare `(Box, Nothing, 0)`.
            if skel.len() >= 2 {
                let h = hash_skeleton(&skel_arena[skel.clone()]);
                leaving_skels[i] = skel;
                buckets.prepend(h, i);
            }
        }
        if buckets.is_empty() {
            continue;
        }
        for ent in entering.as_mut_slice() {
            if ent.matched {
                continue;
            }
            ent_skel.clear();
            let ent_shape = &arena[ent.shape_range()];
            push_non_leaf_skeleton(ent_shape, &mut ent_skel);
            if ent_skel.len() < 2 {
                continue;
            }
            let h = hash_skeleton(&ent_skel);
            if let Some(i) = buckets.take(h, |i| {
                &skel_arena[leaving_skels[i].clone()] == ent_skel.as_slice()
                    && symmetric_leaf_edits_within(
                        &arena[leaving_slice[i].shape_range()],
                        ent_shape,
                        MAX_LEAF_EDITS_PER_PARENT,
                        MAX_LEAF_EDITS_PER_ROW,
                    )
            }) {
                pair(&mut leaving_slice[i], ent);
            }
        }
    }

    replaces
}

const BUCKET_INLINE_CAP: usize = 16;

struct Buckets {
    inline: [(u64, usize); BUCKET_INLINE_CAP],
    inline_len: usize,
    heads: FastMap<u64, usize>,
    next: Vec<usize>,
}

impl Default for Buckets {
    fn default() -> Self {
        Self {
            inline: [(0, 0); BUCKET_INLINE_CAP],
            inline_len: 0,
            heads: fast_map_with_capacity(0),
            next: Vec::new(),
        }
    }
}

impl Buckets {
    fn reset(&mut self, rows: usize) {
        if rows <= BUCKET_INLINE_CAP {
            self.inline_len = 0;
        } else {
            self.inline_len = usize::MAX;
            self.heads.clear();
            #[cfg(not(exact_core_no_std))]
            self.heads.reserve(rows);
            self.next.resize(rows, usize::MAX);
        }
    }

    #[inline]
    fn is_empty(&self) -> bool {
        if self.inline_len != usize::MAX {
            self.inline_len == 0
        } else {
            self.heads.is_empty()
        }
    }

    #[inline]
    fn prepend(&mut self, hash: u64, row: usize) {
        if self.inline_len != usize::MAX {
            self.inline[self.inline_len] = (hash, row);
            self.inline_len += 1;
        } else {
            self.next[row] = self.heads.insert(hash, row).unwrap_or(usize::MAX);
        }
    }

    fn take(&mut self, hash: u64, matches: impl Fn(usize) -> bool) -> Option<usize> {
        if self.inline_len != usize::MAX {
            for entry in self.inline[..self.inline_len].iter_mut().rev() {
                if entry.1 != usize::MAX && entry.0 == hash && matches(entry.1) {
                    let row = entry.1;
                    entry.1 = usize::MAX;
                    return Some(row);
                }
            }
            return None;
        }
        let head = self.heads.get_mut(&hash)?;
        let mut prev = None;
        let mut i = *head;
        while i != usize::MAX {
            if matches(i) {
                if let Some(p) = prev {
                    self.next[p] = self.next[i];
                } else {
                    *head = self.next[i];
                }
                return Some(i);
            }
            prev = Some(i);
            i = self.next[i];
        }
        None
    }
}

fn is_held_listitem(held: &Tables, node: u32) -> bool {
    held.sides
        .roles
        .get(&u64::from(node))
        .is_some_and(|(authored, _)| authored.role == LISTITEM_ROLE)
}

fn rev_children_slice<'a>(rev: &'a Revision, node: &Node) -> Option<&'a [u32]> {
    let start = usize::try_from(node.children_offset).ok()?;
    let count = usize::try_from(node.children_count).ok()?;
    let end = start.checked_add(count)?;
    rev.children.get(start..end)
}

fn make_shape_node(
    root: u32,
    node: &Node,
    children: usize,
    #[cfg(test)] seed: PairSeed,
) -> Option<ShapeNode> {
    #[cfg(test)]
    let allow_fields = seed == PairSeed::AllowFields;
    #[cfg(not(test))]
    let allow_fields = false;
    if (!allow_fields && node.kind == FIELD_KIND)
        || matches!(node.kind, CANVAS_KIND | WEBVIEW_KIND | VIDEO_KIND)
        // AppKit can reuse the wrapper while retiring the native leaf separately.
        || (node.kind == NATIVE_VIEW_KIND
            && (!cfg!(exact_host_appkit) || node.node == root || children != 0))
    {
        return None;
    }
    let kind = Kind::of(node.kind)?;
    #[cfg(test)]
    let tier_flags = if seed == PairSeed::IgnoreFocusableTier {
        node.flags & !flag::FOCUSABLE
    } else {
        node.flags
    };
    #[cfg(not(test))]
    let tier_flags = node.flags;
    let tier = kind.tier(Host::Uikit, tier_flags) as u32;
    let children = u32::try_from(children).ok()?;
    Some(ShapeNode { kind: node.kind, tier, shape_flags: node.flags & SHAPE_FLAGS, children })
}

/// Walk a held subtree starting at its strict-preorder index `start` in `items`.
/// Verifies parent/child preorder consistency and bounds nodes to `MAX_ROW_SUBTREE_NODES`.
fn walk_held_subtree(
    items: &[Item],
    start: usize,
    root: u32,
    arena: &mut SmallVec<ShapeNode, 32>,
    expected: &mut SmallVec<u32, 16>,
    #[cfg(test)] seed: PairSeed,
    #[cfg(test)] held_visits: Option<&core::cell::Cell<usize>>,
) -> Option<Range<usize>> {
    let first = items.get(start)?;
    if first.node.node != root {
        return None;
    }
    let arena_start = arena.len();
    expected.clear();
    expected.push(root);
    let mut cursor = start;
    while let Some(want_id) = expected.pop() {
        if arena.len() - arena_start >= MAX_ROW_SUBTREE_NODES {
            arena.truncate(arena_start);
            return None;
        }
        let Some(item) = items.get(cursor) else {
            arena.truncate(arena_start);
            return None;
        };
        #[cfg(test)]
        if let Some(c) = held_visits {
            c.set(c.get() + 1);
        }
        if item.node.node != want_id {
            arena.truncate(arena_start);
            return None;
        }
        cursor += 1;
        let Some(shape_node) = make_shape_node(
            root,
            &item.node,
            item.children.len(),
            #[cfg(test)]
            seed,
        ) else {
            arena.truncate(arena_start);
            return None;
        };
        arena.push(shape_node);
        for &child in item.children.iter().rev() {
            expected.push(child);
        }
    }
    Some(arena_start..arena.len())
}

/// Walk an entering subtree in `rev` via `rev_nodes` + `rev.children` in preorder.
fn walk_rev_subtree(
    rev: &Revision,
    rev_nodes: &RevNodes<'_>,
    root: u32,
    arena: &mut SmallVec<ShapeNode, 32>,
    stack: &mut SmallVec<u32, 16>,
    #[cfg(test)] seed: PairSeed,
) -> Option<Range<usize>> {
    let arena_start = arena.len();
    stack.clear();
    stack.push(root);
    while let Some(id) = stack.pop() {
        if arena.len() - arena_start >= MAX_ROW_SUBTREE_NODES {
            arena.truncate(arena_start);
            return None;
        }
        let Some(node) = rev_nodes.get(&id) else {
            arena.truncate(arena_start);
            return None;
        };
        let Some(kids) = rev_children_slice(rev, node) else {
            arena.truncate(arena_start);
            return None;
        };
        let Some(shape_node) = make_shape_node(
            root,
            node,
            kids.len(),
            #[cfg(test)]
            seed,
        ) else {
            arena.truncate(arena_start);
            return None;
        };
        arena.push(shape_node);
        for &child in kids.iter().rev() {
            stack.push(child);
        }
    }
    Some(arena_start..arena.len())
}

fn push_non_leaf_skeleton(shape: &[ShapeNode], out: &mut Vec<NonLeafKey>) -> Range<usize> {
    let start = out.len();
    out.extend(shape.iter().filter(|n| n.children > 0).map(|n| (n.kind, n.tier, n.shape_flags)));
    start..out.len()
}

/// Verify that two preorder subtrees with identical non-leaf skeletons differ only by
/// bounded symmetric leaf insertions/deletions at each parent (`<= max_per_parent` edits
/// per parent, `<= max_total` edits across the whole row).
fn symmetric_leaf_edits_within(
    a: &[ShapeNode],
    b: &[ShapeNode],
    max_per_parent: usize,
    max_total: usize,
) -> bool {
    let mut ai = 0usize;
    let mut bi = 0usize;
    let mut total_edits = 0usize;
    if !compare_node(a, &mut ai, b, &mut bi, max_per_parent, max_total, &mut total_edits) {
        return false;
    }
    ai == a.len() && bi == b.len() && total_edits <= max_total
}

fn compare_node(
    a: &[ShapeNode],
    ai: &mut usize,
    b: &[ShapeNode],
    bi: &mut usize,
    max_per_parent: usize,
    max_total: usize,
    total_edits: &mut usize,
) -> bool {
    let (Some(&na), Some(&nb)) = (a.get(*ai), b.get(*bi)) else {
        return false;
    };
    if (na.kind, na.tier, na.shape_flags) != (nb.kind, nb.tier, nb.shape_flags) {
        return false;
    }
    *ai += 1;
    *bi += 1;
    if na.children == 0 && nb.children == 0 {
        return true;
    }
    if na.children == 0 || nb.children == 0 {
        return false;
    }

    // Partition each parent's direct children into contiguous leaf slices separated by non-leaf anchors.
    let mut a_rem = na.children as usize;
    let mut b_rem = nb.children as usize;
    let mut parent_edits = 0usize;

    loop {
        let a_start = *ai;
        while a_rem > 0 {
            let Some(&child) = a.get(*ai) else {
                return false;
            };
            if child.children > 0 {
                break;
            }
            *ai += 1;
            a_rem -= 1;
        }
        let a_leaves = &a[a_start..*ai];

        let b_start = *bi;
        while b_rem > 0 {
            let Some(&child) = b.get(*bi) else {
                return false;
            };
            if child.children > 0 {
                break;
            }
            *bi += 1;
            b_rem -= 1;
        }
        let b_leaves = &b[b_start..*bi];

        let Some(edits) = leaf_run_edit_distance(a_leaves, b_leaves, max_per_parent - parent_edits)
        else {
            return false;
        };
        parent_edits += edits;
        *total_edits += edits;
        if parent_edits > max_per_parent || *total_edits > max_total {
            return false;
        }

        match (a_rem > 0, b_rem > 0) {
            (false, false) => return true,
            (true, true) => {
                a_rem -= 1;
                b_rem -= 1;
                if !compare_node(a, ai, b, bi, max_per_parent, max_total, total_edits) {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

/// Exact insertion/deletion edit distance between two direct-leaf runs when `<= max_edits`
/// (currently `<= 1`), requiring exact equality on all remaining leaves.
fn leaf_run_edit_distance(a: &[ShapeNode], b: &[ShapeNode], max_edits: usize) -> Option<usize> {
    if a == b {
        return Some(0);
    }
    if max_edits == 0 {
        return None;
    }
    let diff = a.len().abs_diff(b.len());
    if diff != 1 {
        return None;
    }
    let (shorter, longer) = if a.len() < b.len() { (a, b) } else { (b, a) };
    let mut i = 0;
    while i < shorter.len() && shorter[i] == longer[i] {
        i += 1;
    }
    if shorter[i..] == longer[i + 1..] {
        Some(1)
    } else {
        None
    }
}

const SHAPE_HASH_SEED: u64 = 0xcbf2_9ce4_8422_2325;
const SHAPE_HASH_MUL: u64 = 0x517c_c1b7_2722_0a95;

#[inline]
fn mix_u64(hash: u64, word: u64) -> u64 {
    (hash.rotate_left(5) ^ word).wrapping_mul(SHAPE_HASH_MUL)
}

fn hash_shape(shape: &[ShapeNode]) -> u64 {
    let mut h = mix_u64(SHAPE_HASH_SEED, shape.len() as u64);
    for n in shape {
        let w0 = u64::from(n.kind) | (u64::from(n.tier) << 32);
        let w1 = u64::from(n.shape_flags) | (u64::from(n.children) << 32);
        h = mix_u64(mix_u64(h, w0), w1);
    }
    h
}

fn hash_skeleton(skeleton: &[NonLeafKey]) -> u64 {
    let mut h = mix_u64(SHAPE_HASH_SEED, skeleton.len() as u64);
    for &(k, t, f) in skeleton {
        let w0 = u64::from(k) | (u64::from(t) << 32);
        h = mix_u64(mix_u64(h, w0), u64::from(f));
    }
    h
}
