//! The retained part of navigation validation and input coverage, allocated when entries arrive.
//! Every relation is a range of one ordered set, tagged in the first word of its keys, so the
//! set's code is linked once for all of them.
use crate::*;
use std::collections::BTreeSet;
use std::ops::Range;

/// A relation's key: its tag and first field in one word, then two more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key(u64, u64, u64);

// Ordered by hand rather than as a tuple, so the comparison is linked as the scene's own code.
impl Ord for Key {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.cmp(&other.0).then(self.1.cmp(&other.1)).then(self.2.cmp(&other.2))
    }
}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// (node, visit, 0): the entry names the node as its content or outlet.
const REF: u64 = 0;
/// (outlet, order, visit): the entry's place in its outlet.
const OUTLET: u64 = 1 << 56;
/// (outlet, order, 0): the outlet's top order.
const TOP: u64 = 2 << 56;
/// (0, visit, node << 1 | sheet): what the placed entry does to its content.
const EFFECT: u64 = 3 << 56;
/// (node, visit, 0): a covered entry shows the node.
const COVERED: u64 = 4 << 56;
/// (node, visit, 0): a top modal entry shows the node.
const MODAL: u64 = 5 << 56;
/// (order, visit, outlet): a selected tab's entry.
const SELECTED: u64 = 9 << 56;
/// A pane that was visible before applying the desktop projection.
#[cfg(any(
    debug_assertions,
    target_os = "linux",
    target_os = "windows",
    all(target_os = "macos", not(exact_host_appkit))
))]
const PANE: u64 = 10 << 56;
/// (order, visit, outlet): a placed entry.
#[cfg(not(exact_native))]
const BOUND: u64 = 6 << 56;
/// (order, visit, 0): an entry not yet placed.
#[cfg(not(exact_native))]
const UNBOUND: u64 = 7 << 56;
/// (selected << 55 | modal_group, order, visit): an entry belonging to a modal presentation group.
const MODAL_ENTRY: u64 = 8 << 56;
#[cfg(not(exact_native))]
const TAG: u64 = 0xff << 56;
/// Small inline-first `u64` set for navigation update scratch buffers.
enum SmallU64Set {
    Inline { buf: [u64; 16], len: usize },
    Heap(Vec<u64>),
}

impl SmallU64Set {
    fn new() -> Self {
        Self::Inline { buf: [0; 16], len: 0 }
    }

    fn insert(&mut self, value: u64) {
        match self {
            Self::Inline { buf, len } => {
                if buf[..*len].contains(&value) {
                    return;
                }
                if *len < buf.len() {
                    buf[*len] = value;
                    *len += 1;
                } else {
                    let mut v = Vec::with_capacity(32);
                    v.extend_from_slice(&buf[..]);
                    v.push(value);
                    *self = Self::Heap(v);
                }
            }
            Self::Heap(v) => v.push(value),
        }
    }

    fn extend(&mut self, iter: impl Iterator<Item = u64>) {
        for v in iter {
            self.insert(v);
        }
    }

    fn as_sorted_unique(&mut self) -> &[u64] {
        match self {
            Self::Inline { buf, len } => {
                let slice = &mut buf[..*len];
                if slice.len() > 1 {
                    slice.sort_unstable();
                }
                slice
            }
            Self::Heap(v) => {
                v.sort_unstable();
                v.dedup();
                v.as_slice()
            }
        }
    }
}

const SMALL_KEYS_MAX: usize = 128;
const SMALL_KEYS_DEMOTE: usize = 32;

/// Flat sorted vector for typical navigation stacks, spilling to `BTreeSet` only on large bursts
/// and demoting back after dismissal so B-tree node allocations are reclaimed.
#[derive(Clone, Debug)]
enum CompactKeys {
    Vec(Vec<Key>),
    Tree(BTreeSet<Key>),
}

impl Default for CompactKeys {
    fn default() -> Self {
        Self::Vec(Vec::new())
    }
}

impl PartialEq for CompactKeys {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Vec(a), Self::Vec(b)) => a == b,
            (Self::Tree(a), Self::Tree(b)) => a == b,
            (Self::Vec(v), Self::Tree(t)) | (Self::Tree(t), Self::Vec(v)) => {
                v.len() == t.len() && v.iter().eq(t.iter())
            }
        }
    }
}

enum KeyRange<'a> {
    Slice(core::slice::Iter<'a, Key>),
    Tree(std::collections::btree_set::Range<'a, Key>),
}

impl<'a> Iterator for KeyRange<'a> {
    type Item = &'a Key;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Slice(it) => it.next(),
            Self::Tree(it) => it.next(),
        }
    }
}

impl CompactKeys {
    fn insert(&mut self, key: Key) {
        match self {
            Self::Vec(v) => match v.binary_search(&key) {
                Ok(_) => {}
                Err(pos) if v.len() < SMALL_KEYS_MAX => v.insert(pos, key),
                Err(_) => {
                    let mut tree: BTreeSet<Key> = v.iter().copied().collect();
                    tree.insert(key);
                    *self = Self::Tree(tree);
                }
            },
            Self::Tree(t) => {
                t.insert(key);
            }
        }
    }

    fn remove(&mut self, key: &Key) {
        match self {
            Self::Vec(v) => {
                if let Ok(pos) = v.binary_search(key) {
                    v.remove(pos);
                }
            }
            Self::Tree(t) => {
                t.remove(key);
            }
        }
    }

    fn range(&self, keys: Range<Key>) -> KeyRange<'_> {
        match self {
            Self::Vec(v) => {
                let lo = v.partition_point(|k| *k < keys.start);
                let hi = lo + v[lo..].partition_point(|k| *k < keys.end);
                KeyRange::Slice(v[lo..hi].iter())
            }
            Self::Tree(t) => KeyRange::Tree(t.range(keys)),
        }
    }

    fn first(&self, keys: Range<Key>) -> Option<Key> {
        match self {
            Self::Vec(v) => {
                let lo = v.partition_point(|k| *k < keys.start);
                v.get(lo).copied().filter(|k| *k < keys.end)
            }
            Self::Tree(t) => t.range(keys).next().copied(),
        }
    }

    fn last(&self, keys: Range<Key>) -> Option<Key> {
        match self {
            Self::Vec(v) => {
                let hi = v.partition_point(|k| *k < keys.end);
                hi.checked_sub(1).and_then(|i| v.get(i).copied()).filter(|k| *k >= keys.start)
            }
            Self::Tree(t) => t.range(keys).next_back().copied(),
        }
    }

    fn maybe_shrink(&mut self) {
        if let Self::Tree(t) = self {
            if t.len() <= SMALL_KEYS_DEMOTE {
                let v: Vec<Key> = t.iter().copied().collect();
                *self = Self::Vec(v);
            }
        }
        if let Self::Vec(v) = self {
            if v.is_empty() {
                *v = Vec::new();
            } else if v.capacity() > 32 && v.len().saturating_mul(4) < v.capacity() {
                v.shrink_to((v.len() * 2).max(16));
            }
        }
    }
}

#[cfg_attr(not(debug_assertions), derive(Clone, Debug, Default, PartialEq))]
#[cfg_attr(debug_assertions, derive(Debug, Default))]
pub(crate) struct EntryIndex(CompactKeys, #[cfg(debug_assertions)] std::sync::atomic::AtomicBool);

/// Whether two versions of the same visit produce identical index keys and coverage effects.
#[inline]
fn same_index_fields(a: Entry, b: Entry) -> bool {
    order(a) == order(b)
        && a.node == b.node
        && outlet(a) == outlet(b)
        && a.modal_group == b.modal_group
        && is_modal(a) == is_modal(b)
}

/// An entry's order in its outlet: stack order, then visit.
fn order(entry: Entry) -> (u64, u64) {
    (u64::from(entry.stack_order()), entry.visit)
}

/// Whether the active sheet or full screen covers the presenter.
fn blocks_presenter(entry: Entry) -> bool {
    entry.modal_group != 0 && !entry.presenter_live()
}

/// Whether `entry` acts as a modal root or descendant for inert escape and chrome blocking.
fn is_modal(entry: Entry) -> bool {
    entry.modal_group != 0 || entry.presentation == Presentation::Sheet as u32
}

/// An entry's `(outlet, column)` partition, and whether it sits in a selected tab's stack (`LLP 1212.000` D2).
fn outlet(entry: Entry) -> u64 {
    let selected = entry.stack().is_some();
    // An undimmed sheet has its own stack top. It cannot displace a presenter
    // in any split column, and a later blocking group still covers both.
    if entry.presenter_live() {
        return (1 << 35) | (u64::from(entry.modal_group) << 1) | u64::from(selected);
    }
    (u64::from(entry.outlet) << 3) | (u64::from(entry.column & 3) << 1) | u64::from(selected)
}

/// First word of a `MODAL_ENTRY` key for `entry`.
fn modal_entry_word(entry: Entry) -> u64 {
    let selected = u64::from(entry.stack().is_some()) << 55;
    MODAL_ENTRY | selected | u64::from(entry.modal_group)
}

/// The keys whose first word is `a`, and whose second is `b` when given.
fn prefix(a: u64, b: Option<u64>) -> Range<Key> {
    match b {
        Some(b) if b < u64::MAX => Key(a, b, 0)..Key(a, b + 1, 0),
        _ => Key(a, b.unwrap_or(0), 0)..Key(a + 1, 0, 0),
    }
}

/// Every key of a relation.
fn relation(tag: u64) -> Range<Key> {
    Key(tag, 0, 0)..Key(tag + (1 << 56), 0, 0)
}

impl EntryIndex {
    fn set(&mut self, key: Key, present: bool) {
        if present {
            self.0.insert(key);
        } else {
            self.0.remove(&key);
        }
    }

    fn first(&self, keys: Range<Key>) -> Option<Key> {
        #[cfg(debug_assertions)]
        self.record_query(keys.start.0);
        self.0.first(keys)
    }

    fn last(&self, keys: Range<Key>) -> Option<Key> {
        #[cfg(debug_assertions)]
        self.record_query(keys.start.0);
        self.0.last(keys)
    }

    /// The visits whose entry names `node` as its content or outlet.
    pub(crate) fn referring(&self, node: u32) -> impl Iterator<Item = u64> + '_ {
        self.0.range(prefix(REF | u64::from(node), None)).map(|key| key.1)
    }

    /// The outlet of the last placed visit before `order`, in any outlet.
    #[cfg(not(exact_native))]
    fn previous_outlet(&self, (order, visit): (u64, u64)) -> u64 {
        self.last(Key(BOUND, 0, 0)..Key(BOUND | order, visit, 0)).map_or(0, |key| key.2 << 1)
    }

    /// Add or drop an entry's references and places, noting each outlet whose top can change.
    fn place(&mut self, entry: Entry, present: bool, affected: &mut SmallU64Set) {
        let (order, visit) = order(entry);
        for node in references(entry) {
            self.set(Key(REF | u64::from(node), visit, 0), present);
        }
        if blocks_presenter(entry) {
            self.set(Key(modal_entry_word(entry), order, visit), present);
        }
        #[cfg(not(exact_native))]
        if entry.stack().is_none() {
            // With no selected stack an unplaced visit follows the last placed visit, even across outlets.
            affected.insert(self.previous_outlet((order, visit)));
            if entry.node == 0 {
                return self.set(Key(UNBOUND | order, visit, 0), present);
            }
            self.set(Key(BOUND | order, visit, outlet(entry) >> 1), present);
        }
        if entry.stack().is_some() {
            self.set(Key(SELECTED | order, visit, u64::from(entry.outlet)), present);
        }
        let outlet = outlet(entry);
        affected.insert(outlet);
        self.set(Key(OUTLET | outlet, order, visit), present);
    }

    fn top(&self, outlet: u64) -> Option<u64> {
        let last = self.last(prefix(OUTLET | outlet, None)).map(|key| (key.1, key.2));
        #[cfg(not(exact_native))]
        if outlet & 1 == 0 && (last.is_some() || outlet >> 3 == 0) {
            // The unplaced visits after the top and before the next placed visit join it.
            let from = |tag| last.map_or(Key(tag, 0, 0), |(o, v)| prefix(tag | o, Some(v)).end);
            let next = self.first(from(BOUND)..relation(BOUND).end);
            let until =
                next.map_or(relation(UNBOUND).end, |key| Key(key.0 & !TAG | UNBOUND, key.1, 0));
            if let Some(key) = self.last(from(UNBOUND)..until) {
                return Some(key.0 & !TAG);
            }
        }
        last.map(|(order, _)| order)
    }

    /// `(tabbed, pending, modal_top)`: whether any tab is selected, whether the selected top
    /// waits for its outlet, and the top `(modal_group, stack_order)` among active modal-group
    /// entries (`LLP 1212` D3).
    pub(crate) fn mode(&self) -> (bool, bool, Option<(u32, u64)>) {
        // The selected entries sort just after the modal ones, so one search serves an app without tabs.
        let last = self.last(relation(MODAL_ENTRY).start..relation(SELECTED).end);
        let selected = last.filter(|key| key.0 >= SELECTED);
        let (tabbed, pending) = (selected.is_some(), selected.is_some_and(|key| key.2 == 0));
        let modal = if tabbed {
            self.last(Key(MODAL_ENTRY | (1 << 55), 0, 0)..relation(MODAL_ENTRY).end)
        } else {
            last
        };
        let modal_top = modal.map(|key| (key.0 as u32, key.1));
        (tabbed, pending, modal_top)
    }

    // Kept out of line: it touches no field whose place differs between the scene crates.
    #[inline(never)]
    pub(crate) fn update(
        &mut self,
        changes: impl IntoIterator<Item = (Option<Entry>, Option<Entry>)>,
        entries: &Rows<Entry>,
        covered: &mut Ids,
        modals: &mut Ids,
        #[cfg(test)] keep_empty_top: bool,
    ) {
        let mut previous_mode = None;
        let mut affected = SmallU64Set::new();
        let mut visits = SmallU64Set::new();
        for (old, new) in changes {
            if let (Some(a), Some(b)) = (old, new) {
                if same_index_fields(a, b) {
                    continue;
                }
            }
            for (entry, present) in [(old, false), (new, true)] {
                if let Some(entry) = entry {
                    if previous_mode.is_none() {
                        previous_mode = Some(self.mode());
                    }
                    self.place(entry, present, &mut affected);
                    visits.insert(entry.visit);
                }
            }
        }
        let Some(previous_mode) = previous_mode else {
            return;
        };

        let mode = self.mode();
        for &outlet in affected.as_sorted_unique() {
            let previous = self.first(prefix(TOP | outlet, None)).map(|key| key.1);
            let next = self.top(outlet);
            if previous != next {
                for (order, present) in [(previous, false), (next, true)] {
                    if let Some(order) = order {
                        #[cfg(test)]
                        if !present && next.is_none() && keep_empty_top {
                            continue;
                        }
                        self.set(Key(TOP | outlet, order, 0), present);
                        let rows = self.0.range(prefix(OUTLET | outlet, Some(order)));
                        visits.extend(rows.map(|key| key.2));
                    }
                }
            }
        }
        if mode != previous_mode {
            // A tab change, pending top, or modal-group top change alters which outlet tops
            // or modal entries take input.
            for &Key(top, order, _) in self.0.range(relation(TOP)) {
                let rows = self.0.range(prefix(top - TOP + OUTLET, Some(order)));
                visits.extend(rows.map(|key| key.2));
            }
            let selected_bits: &[u64] =
                if mode.0 || previous_mode.0 { &[0, 1 << 55] } else { &[0] };
            let modal_tops = if previous_mode.2 == mode.2 {
                [previous_mode.2, None]
            } else {
                [previous_mode.2, mode.2]
            };
            for (modal_group, order) in modal_tops.into_iter().flatten() {
                for &bit in selected_bits {
                    let rows = self
                        .0
                        .range(prefix(MODAL_ENTRY | bit | u64::from(modal_group), Some(order)));
                    visits.extend(rows.map(|key| key.2));
                }
            }
        }

        let (tabbed, pending, modal_top) = mode;
        let mut cached_top: Option<(u64, Option<u64>)> = None;
        for &visit in visits.as_sorted_unique() {
            #[cfg(test)]
            entries.count(|sample| sample.entry_reads += 1);
            let next_effect =
                entries.get(&visit).filter(|(entry, _)| entry.node != 0).and_then(|&(entry, _)| {
                    let outlet = outlet(entry);
                    let order = u64::from(entry.stack_order());
                    let covered_entry = if pending || (tabbed && outlet & 1 == 0) {
                        true
                    } else if let Some((top_group, top_order)) =
                        modal_top.filter(|(group, _)| entry.modal_group <= *group)
                    {
                        !(entry.modal_group == top_group && order == top_order)
                    } else {
                        let top_order = match cached_top {
                            Some((o, t)) if o == outlet => t,
                            _ => {
                                let t = self.first(prefix(TOP | outlet, None)).map(|key| key.1);
                                cached_top = Some((outlet, t));
                                t
                            }
                        };
                        top_order != Some(order)
                    };
                    let sheet = if covered_entry {
                        false
                    } else if is_modal(entry) {
                        true
                    } else {
                        return None;
                    };
                    Some((entry.node, sheet, u64::from(entry.node) << 1 | u64::from(sheet)))
                });
            let existing = self.first(prefix(EFFECT, Some(visit)));
            if existing.map(|k| k.2) == next_effect.map(|(_, _, payload)| payload) {
                continue;
            }
            if let Some(effect) = existing {
                self.0.remove(&effect);
                let (node, sheet) = (effect.2 >> 1, effect.2 & 1 != 0);
                let (tag, ids) =
                    if sheet { (MODAL, &mut *modals) } else { (COVERED, &mut *covered) };
                self.0.remove(&Key(tag | node, visit, 0));
                if self.first(prefix(tag | node, None)).is_none() {
                    ids.remove(&(node as u32));
                }
            }
            if let Some((node_u32, sheet, payload)) = next_effect {
                let node = u64::from(node_u32);
                self.0.insert(Key(EFFECT, visit, payload));
                let (tag, ids) =
                    if sheet { (MODAL, &mut *modals) } else { (COVERED, &mut *covered) };
                self.0.insert(Key(tag | node, visit, 0));
                ids.insert(node_u32);
            }
        }
        self.0.maybe_shrink();
    }

    /// Each node's referring visits.
    #[cfg(test)]
    pub(crate) fn refs(&self) -> BTreeMap<u32, BTreeSet<u64>> {
        let mut refs = BTreeMap::<u32, BTreeSet<u64>>::new();
        for &Key(node, visit, _) in self.0.range(relation(REF)) {
            refs.entry(node as u32).or_default().insert(visit);
        }
        refs
    }
}

fn references(entry: Entry) -> impl Iterator<Item = u32> {
    [entry.node, if entry.outlet == entry.node { 0 } else { entry.outlet }]
        .into_iter()
        .filter(|&node| node != 0)
}

// A clone has the same keys and starts its own query history.
#[cfg(debug_assertions)]
impl Clone for EntryIndex {
    fn clone(&self) -> Self {
        Self(self.0.clone(), Default::default())
    }
}

#[cfg(debug_assertions)]
impl PartialEq for EntryIndex {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

// The outlet mount applies this projection only to plans with splits.
#[cfg(any(
    target_os = "linux",
    target_os = "windows",
    all(target_os = "macos", not(exact_host_appkit))
))]
mod desktop {
    use super::*;

    /// (root order, parent, child index) restores the owner before the next delta.
    const LAYER: u64 = 11 << 56;

    impl Snapshot {
        pub fn inactive_panes(&self) -> impl Iterator<Item = u32> + '_ {
            #[cfg(debug_assertions)]
            if let Some(index) = &self.entry_index {
                index.record_query(PANE);
            }
            self.entry_index.iter().flat_map(|i| i.0.range(relation(PANE))).map(|k| k.1 as u32)
        }

        /// Restore the entry tree before the next delta or menu validation.
        pub fn restore_panes(&mut self) {
            let Some(index) = &mut self.entry_index else { return };
            while let Some(key) = index.last(relation(LAYER)) {
                index.0.remove(&key);
                let node = self.roots.pop().unwrap();
                let parent = key.1 as u32;
                self.parents.insert(node, parent);
                self.items.get_mut(&parent).unwrap().children.insert(key.2 as usize, node);
            }
            while let Some(key) = index.first(relation(PANE)) {
                index.0.remove(&key);
                self.covered.remove(&(key.1 as u32));
            }
        }

        /// Keep the pane mounted. An open dialog or menu above it has its own root.
        pub fn cover_panes(
            &mut self,
            panes: impl Iterator<Item = u32>,
            layers: impl Iterator<Item = u32>,
        ) {
            let index = self.entry_index.get_or_insert_with(Default::default);
            for pane in panes {
                if self.covered.insert(pane) {
                    index.0.insert(Key(PANE, u64::from(pane), 0));
                }
            }
            if index.first(relation(PANE)).is_none() {
                return;
            }
            for layer in layers {
                let Some(&parent) = self.parents.get(&layer) else { continue };
                let mut ancestors =
                    std::iter::successors(Some(parent), |id| self.parents.get(id).copied());
                if !ancestors.any(|id| index.first(prefix(PANE, Some(id.into()))).is_some()) {
                    continue;
                }
                let children = &mut self.items.get_mut(&parent).unwrap().children;
                let at = children.iter().position(|&id| id == layer).unwrap();
                children.remove(at);
                self.parents.remove(&layer);
                self.roots.push(layer);
                // Undo in reverse order so sibling offsets still refer to the same slots.
                index.0.insert(Key(LAYER | self.roots.len() as u64, u64::from(parent), at as u64));
            }
        }
    }
}

#[cfg(debug_assertions)]
impl EntryIndex {
    fn record_query(&self, tag: u64) {
        if tag >= PANE {
            self.1.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

#[cfg(debug_assertions)]
impl Snapshot {
    #[doc(hidden)]
    pub fn queried_panes(&self) -> bool {
        self.entry_index.as_ref().is_some_and(|i| i.1.load(std::sync::atomic::Ordering::Relaxed))
    }
}
