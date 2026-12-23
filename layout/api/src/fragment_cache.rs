use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheKind {
    Layout,
    Measure,
    /// A measure answered by a cached layout. No measuring frame recorded what it asked, so
    /// the boxes inside answer for it only while that layout is the accepted one.
    MeasuredByLayout,
}

type Key = (SpaceId, Epoch);

#[derive(Clone, Copy)]
struct CacheEntry {
    epoch: Epoch,
    /// The solver occupies the high nibble so the tag is never zero.
    space_and_solver: core::num::NonZeroU32,
    fragment: FragmentId,
}

impl CacheEntry {
    // IDs grow even after spaces are released. The last tag asks the retained
    // fragment for its full ID, so long sessions keep the same entry size.
    const WIDE: u32 = (1 << 28) - 1;

    #[inline(always)]
    fn pack(solver: crate::Solver, space: SpaceId) -> core::num::NonZeroU32 {
        let bits = ((solver as u32 + 1) << 28) | space.0.min(Self::WIDE);
        core::num::NonZeroU32::new(bits).expect("nonzero solver tag")
    }
    #[inline(always)]
    fn new(solver: crate::Solver, key: Key, fragment: FragmentId) -> Self {
        Self {
            epoch: key.1,
            space_and_solver: Self::pack(solver, key.0),
            fragment,
        }
    }
    #[inline(always)]
    fn space(&self, arena: &FragmentArena) -> SpaceId {
        match self.space_and_solver.get() & Self::WIDE {
            Self::WIDE => arena.with(self.fragment, |f| f.key.0),
            id => SpaceId(id),
        }
    }
    #[inline(always)]
    fn matches_packed(
        &self,
        packed: core::num::NonZeroU32,
        (space, epoch): Key,
        arena: &FragmentArena,
    ) -> bool {
        self.epoch == epoch
            && self.space_and_solver == packed
            && (space.0 < Self::WIDE || arena.with(self.fragment, |f| f.key.0 == space))
    }
}

const _: () = assert!(core::mem::size_of::<Option<CacheEntry>>() == 16);

#[derive(Default)]
struct CacheOverflowFull {
    layouts: [Option<CacheEntry>; 2],
    measures: [Option<CacheEntry>; 3],
}

#[derive(Default)]
struct CacheOverflow {
    /// First measure slot kept compact for single-measure items; extra layout (2..4)
    /// and measure (1..4) slots spill lazily into `full`.
    measure0: Option<CacheEntry>,
    full: Option<Box<CacheOverflowFull>>,
}

const _: () = assert!(core::mem::size_of::<CacheOverflow>() <= 24);

/// Keep ordinary questions inline. A stretch offer adds two independent
/// lengths, so only stored questions with that offer need an allocation.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CompactIntrinsicKey {
    Inline {
        epoch: Epoch,
        env: EnvRevision,
        percent_basis: [i32; 2],
        definite_block: i32,
        writing: Writing,
        flags: u16,
    },
    Stretch(crate::Solver, Box<IntrinsicInput>),
}

impl CompactIntrinsicKey {
    #[inline(always)]
    pub(crate) fn pack(solver: crate::Solver, key: IntrinsicInput) -> Self {
        if key.stretch_fit != [None; 2] {
            return Self::Stretch(solver, Box::new(key));
        }
        let flags = (solver as u16)
            | (u16::from(key.ignore_preferred_inline_size) << 3)
            | (u16::from(key.ignore_inline_bounds) << 4)
            | (u16::from(key.percent_basis[0].is_some()) << 5)
            | (u16::from(key.percent_basis[1].is_some()) << 6)
            | (u16::from(key.definite_block.is_some()) << 7)
            | (u16::from(key.orthogonal_flow) << 8)
            | (u16::from(key.ignore_preferred_block_size) << 9)
            | (u16::from(key.max_content_only) << 10)
            | (u16::from(key.fits_nested_table) << 11);
        Self::Inline {
            epoch: key.epoch,
            env: key.env,
            percent_basis: key.percent_basis.map(|v| v.map_or(0, LayoutUnit::raw)),
            definite_block: key.definite_block.map_or(0, LayoutUnit::raw),
            writing: key.writing,
            flags,
        }
    }

    #[inline]
    pub(crate) fn matches(&self, solver: crate::Solver, key: IntrinsicInput) -> bool {
        match self {
            Self::Stretch(s, input) => *s == solver && **input == key,
            Self::Inline { .. } => key.stretch_fit == [None; 2] && *self == Self::pack(solver, key),
        }
    }

    fn epoch(&self) -> Epoch {
        match self {
            Self::Inline { epoch, .. } => *epoch,
            Self::Stretch(_, input) => input.epoch,
        }
    }

    #[inline(always)]
    pub(crate) fn unpack_input(&self) -> IntrinsicInput {
        match *self {
            Self::Stretch(_, ref input) => **input,
            Self::Inline {
                writing,
                epoch,
                env,
                percent_basis,
                definite_block,
                flags,
            } => IntrinsicInput {
                writing,
                orthogonal_flow: flags & (1 << 8) != 0,
                epoch,
                env,
                percent_basis: [
                    (flags & (1 << 5) != 0).then(|| LayoutUnit::from_raw(percent_basis[0])),
                    (flags & (1 << 6) != 0).then(|| LayoutUnit::from_raw(percent_basis[1])),
                ],
                stretch_fit: [None; 2],
                definite_block: (flags & (1 << 7) != 0)
                    .then(|| LayoutUnit::from_raw(definite_block)),
                ignore_preferred_inline_size: flags & (1 << 3) != 0,
                ignore_preferred_block_size: flags & (1 << 9) != 0,
                ignore_inline_bounds: flags & (1 << 4) != 0,
                max_content_only: flags & (1 << 10) != 0,
                fits_nested_table: flags & (1 << 11) != 0,
            },
        }
    }
}

struct CompactIntrinsicEntry {
    key: CompactIntrinsicKey,
    sizes: MinMaxSizes,
}

const _: () = assert!(core::mem::size_of::<Option<CompactIntrinsicEntry>>() == 40);

pub struct NodeCache {
    pub(crate) observed: Option<Box<crate::incremental::ObservedNode>>,
    arena: FragmentArena,
    node: NodeKey,
    layouts: [Option<CacheEntry>; 2],
    /// Extra layout slots (2..4) and four measure slots, allocated lazily.
    overflow: Option<Box<CacheOverflow>>,
    /// Intrinsic slots (1 inline indefinite + lazy overflow), allocated lazily.
    intrinsics: Option<Box<IntrinsicCache>>,
}

#[derive(Default)]
struct IntrinsicOverflow {
    indefinite: [Option<CompactIntrinsicEntry>; 3],
    definite: [Option<CompactIntrinsicEntry>; 8],
}

#[derive(Default)]
struct IntrinsicCache {
    indefinite0: Option<CompactIntrinsicEntry>,
    overflow: Option<Box<IntrinsicOverflow>>,
}

const _: () = assert!(core::mem::size_of::<IntrinsicCache>() <= 48);
const _: () = assert!(core::mem::size_of::<NodeCache>() <= 72);

fn put_lru_tail<T>(
    head: &mut Option<T>,
    tail: &mut [Option<T>],
    entry: T,
    eq: impl Fn(&T, &T) -> bool,
) -> Option<T> {
    let end = tail
        .iter()
        .position(|v| v.as_ref().is_some_and(|old| eq(old, &entry)))
        .unwrap_or(tail.len() - 1);
    let evicted = tail[end].take();
    tail[..=end].rotate_right(1);
    tail[0] = head.replace(entry);
    evicted
}

fn put_intrinsic(slots: &mut [Option<CompactIntrinsicEntry>], entry: CompactIntrinsicEntry) {
    let end = slots
        .iter()
        .position(|v| v.as_ref().is_some_and(|e| e.key == entry.key))
        .unwrap_or(slots.len() - 1);
    slots[..=end].rotate_right(1);
    slots[0] = Some(entry);
}

// Keep the most recent answers first across inline and overflow slots.
// Inserting at the front must use a vacant slot before evicting a live one.
fn retain_slots<T>(head: &mut [Option<T>], tail: &mut [Option<T>], keep: impl Fn(&T) -> bool) {
    let mut next = 0;
    for i in 0..head.len() + tail.len() {
        let slot = if i < head.len() {
            &mut head[i]
        } else {
            &mut tail[i - head.len()]
        };
        let Some(entry) = slot.as_ref() else { continue };
        if !keep(entry) {
            *slot = None;
            continue;
        }
        if next < i {
            let entry = slot.take();
            if next < head.len() {
                head[next] = entry;
            } else {
                tail[next - head.len()] = entry;
            }
        }
        next += 1;
    }
}

impl NodeCache {
    pub fn new(arena: &FragmentArena, node: NodeKey) -> Self {
        Self {
            arena: arena.clone(),
            observed: None,
            node,
            layouts: [None; 2],
            overflow: None,
            intrinsics: None,
        }
    }
    pub(crate) fn evict_older_epochs(&mut self, epoch: Epoch) {
        self.evict_epochs(epoch, core::cmp::Ordering::Less);
    }

    /// A commit makes older epochs unreachable. A rollback makes epochs
    /// newer than the restored one unreachable, even if more undo records follow.
    #[inline(never)]
    pub(crate) fn evict_epochs(&mut self, epoch: Epoch, order: core::cmp::Ordering) {
        let live = |e: Epoch| e.cmp(&epoch) != order;
        let keep = |e: &CacheEntry| {
            if live(e.epoch) {
                return true;
            }
            self.arena.release(e.fragment);
            false
        };
        if let Some(over) = self.overflow.as_deref_mut() {
            let (layouts, measures) = over
                .full
                .as_deref_mut()
                .map(|full| (full.layouts.as_mut_slice(), full.measures.as_mut_slice()))
                .unwrap_or_default();
            retain_slots(&mut self.layouts, layouts, keep);
            retain_slots(core::slice::from_mut(&mut over.measure0), measures, keep);
            if over.full.as_deref().is_some_and(|f| {
                f.layouts.iter().all(Option::is_none) && f.measures.iter().all(Option::is_none)
            }) {
                over.full = None;
            }
            if over.measure0.is_none() && over.full.is_none() {
                self.overflow = None;
            }
        } else {
            retain_slots(&mut self.layouts, &mut [], keep);
        }
        if let Some(cache) = self.intrinsics.as_deref_mut() {
            let keep = |e: &CompactIntrinsicEntry| live(e.key.epoch());
            let indefinite = match cache.overflow.as_deref_mut() {
                Some(over) => {
                    retain_slots(&mut over.definite, &mut [], keep);
                    over.indefinite.as_mut_slice()
                }
                None => &mut [],
            };
            retain_slots(
                core::slice::from_mut(&mut cache.indefinite0),
                indefinite,
                keep,
            );
            if cache.overflow.as_deref().is_some_and(|o| {
                o.indefinite.iter().all(Option::is_none) && o.definite.iter().all(Option::is_none)
            }) {
                cache.overflow = None;
            }
            if cache.indefinite0.is_none() && cache.overflow.is_none() {
                self.intrinsics = None;
            }
        }
    }
    #[cold]
    #[inline(never)]
    fn insert_slot_slow(
        &mut self,
        kind: CacheKind,
        key: Key,
        entry: CacheEntry,
    ) -> Option<FragmentId> {
        let packed = entry.space_and_solver;
        let over = self.overflow.get_or_insert_with(Box::default);
        match kind {
            CacheKind::Layout => {
                let full = over.full.get_or_insert_with(Box::default);
                let end = full
                    .layouts
                    .iter()
                    .position(|v| v.is_some_and(|e| e.matches_packed(packed, key, &self.arena)))
                    .unwrap_or(full.layouts.len() - 1);
                let old = full.layouts[end].map(|e| e.fragment);
                full.layouts[..=end].rotate_right(1);
                full.layouts[0] = self.layouts[1];
                self.layouts[1] = self.layouts[0];
                self.layouts[0] = Some(entry);
                old
            }
            CacheKind::Measure | CacheKind::MeasuredByLayout => {
                if over
                    .measure0
                    .is_some_and(|e| e.matches_packed(packed, key, &self.arena))
                {
                    let old = over.measure0.map(|e| e.fragment);
                    over.measure0 = Some(entry);
                    return old;
                }
                if over.full.is_none() && over.measure0.is_none() {
                    over.measure0 = Some(entry);
                    return None;
                }
                let full = over.full.get_or_insert_with(Box::default);
                put_lru_tail(&mut over.measure0, &mut full.measures, entry, |e, _| {
                    e.matches_packed(packed, key, &self.arena)
                })
                .map(|e| e.fragment)
            }
        }
    }

    #[inline]
    fn insert_slot(&mut self, kind: CacheKind, solver: crate::Solver, key: Key, id: FragmentId) {
        let entry = CacheEntry::new(solver, key, id);
        let evicted = if kind == CacheKind::Layout {
            let packed = entry.space_and_solver;
            if let Some(pos) = self
                .layouts
                .iter()
                .position(|v| v.is_some_and(|e| e.matches_packed(packed, key, &self.arena)))
            {
                let old = self.layouts[pos].map(|e| e.fragment);
                self.layouts[..=pos].rotate_right(1);
                self.layouts[0] = Some(entry);
                old
            } else if self
                .overflow
                .as_deref()
                .and_then(|o| o.full.as_ref())
                .is_none()
                && self.layouts[1].is_none()
            {
                self.layouts[1] = self.layouts[0];
                self.layouts[0] = Some(entry);
                None
            } else {
                self.insert_slot_slow(kind, key, entry)
            }
        } else {
            self.insert_slot_slow(kind, key, entry)
        };
        if let Some(old) = evicted {
            self.arena.release(old)
        }
    }
    pub fn store(&mut self, solver: crate::Solver, kind: CacheKind, id: FragmentId) {
        let key = {
            let mut store = self.arena.store.borrow_mut();
            let (f, refs) = store.fragments.get_mut(&id).expect("unknown fragment");
            assert_eq!(f.node, self.node);
            if f.provisional.is_some() {
                return;
            }
            let key = f.key;
            *refs += 1;
            key
        };
        self.insert_slot(kind, solver, key, id);
    }
    /// Verify `(space, epoch)`, read `(proof, provisional)`, retain for the cache when
    /// non-provisional, and release the frame's `space` reference under one arena borrow.
    #[inline]
    pub(crate) fn store_finished(
        &mut self,
        solver: crate::Solver,
        kind: CacheKind,
        id: FragmentId,
        space: SpaceId,
        epoch: Epoch,
        evict_older: bool,
    ) -> (HeightProof, Option<EstimateRevision>) {
        if evict_older && epoch.0 != 0 {
            self.evict_older_epochs(epoch);
        }
        let (proof, prov) = {
            let mut store = self.arena.store.borrow_mut();
            let (f, refs) = store.fragments.get_mut(&id).expect("unknown fragment");
            assert_eq!(f.node, self.node);
            assert_eq!(f.key, (space, epoch));
            let proof = f.proof;
            let prov = f.provisional;
            if prov.is_none() {
                *refs += 1;
            }
            store.release_space(space);
            (proof, prov)
        };
        if prov.is_none() {
            self.insert_slot(kind, solver, (space, epoch), id);
        }
        (proof, prov)
    }
    /// The fragments the cache holds a reference to.
    pub(crate) fn held(&self) -> impl Iterator<Item = FragmentId> + '_ {
        let over_m0 = self.overflow.as_deref().and_then(|o| o.measure0);
        let full = self.overflow.as_deref().and_then(|o| o.full.as_deref());
        self.layouts
            .iter()
            .copied()
            .chain(core::iter::once(over_m0))
            .chain(
                full.into_iter()
                    .flat_map(|f| f.layouts.iter().chain(f.measures.iter()).copied()),
            )
            .flatten()
            .map(|e| e.fragment)
    }
    /// The layout that answers for a box in `space`. The few spaces here are compared,
    /// not looked up: an edit or a resize asks each box above it in a space it has not had.
    pub(crate) fn layout_in(
        &self,
        solver: crate::Solver,
        info: &NodeInfo<'_>,
        space: &ConstraintSpace,
    ) -> Option<FragmentId> {
        let store = self.arena.store.borrow();
        let same = |e: &&CacheEntry| {
            e.epoch == info.epoch
                && e.space_and_solver.get() >> 28 == solver as u32 + 1
                && store.space(e.space(&self.arena)).answers(space, info)
        };
        let find = |entries: &[Option<CacheEntry>]| {
            let found = entries.iter().flatten().find(same);
            found.map(|e| e.fragment)
        };
        find(&self.layouts).or_else(|| find(&self.overflow.as_deref()?.full.as_deref()?.layouts))
    }
    /// A borrowed cache answer. Retain the id when giving it to another owner.
    #[inline]
    /// The fragment of this epoch the node was last laid out with.
    pub(crate) fn latest_layout(&self, epoch: Epoch) -> Option<FragmentId> {
        let last = self.layouts[0].as_ref()?;
        (last.epoch == epoch).then_some(last.fragment)
    }
    /// Whether a layout or measure of this epoch can be here, without reading them all.
    #[inline]
    pub(crate) fn may_answer(&self, epoch: Epoch) -> bool {
        self.latest_layout(epoch).is_some()
            || self.layouts[1].is_some_and(|e| e.epoch == epoch)
            || self.overflow.is_some()
    }
    pub fn lookup(
        &self,
        solver: crate::Solver,
        kind: CacheKind,
        key: Key,
    ) -> Option<(FragmentId, HeightProof)> {
        let packed = CacheEntry::pack(solver, key.0);
        let find = |s: &[Option<CacheEntry>]| {
            s.iter()
                .flatten()
                .find(|e| e.matches_packed(packed, key, &self.arena))
                .map(|e| e.fragment)
        };
        let id = match kind {
            CacheKind::Layout => find(&self.layouts)
                .or_else(|| find(&self.overflow.as_deref()?.full.as_deref()?.layouts))?,
            CacheKind::Measure | CacheKind::MeasuredByLayout => {
                let over = self.overflow.as_deref()?;
                find(core::slice::from_ref(&over.measure0))
                    .or_else(|| find(&over.full.as_deref()?.measures))?
            }
        };
        Some((id, self.arena.with(id, |f| f.proof)))
    }
    #[inline(never)]
    pub fn store_intrinsic(
        &mut self,
        solver: crate::Solver,
        key: IntrinsicInput,
        sizes: MinMaxSizes,
    ) {
        let entry = CompactIntrinsicEntry {
            key: CompactIntrinsicKey::pack(solver, key),
            sizes,
        };
        let cache = self.intrinsics.get_or_insert_with(Box::default);
        if key.definite_block.is_some() {
            let over = cache.overflow.get_or_insert_with(Box::default);
            put_intrinsic(&mut over.definite, entry);
        } else if cache
            .indefinite0
            .as_ref()
            .is_some_and(|e| e.key == entry.key)
            || (cache.overflow.is_none() && cache.indefinite0.is_none())
        {
            cache.indefinite0 = Some(entry);
        } else {
            let over = cache.overflow.get_or_insert_with(Box::default);
            put_lru_tail(
                &mut cache.indefinite0,
                &mut over.indefinite,
                entry,
                |e, entry| e.key == entry.key,
            );
        }
    }
    #[inline]
    pub fn intrinsic(&self, solver: crate::Solver, key: IntrinsicInput) -> Option<MinMaxSizes> {
        let cache = self.intrinsics.as_deref()?;
        let packed = (key.stretch_fit == [None; 2]).then(|| CompactIntrinsicKey::pack(solver, key));
        let find = |s: &[Option<CompactIntrinsicEntry>]| {
            s.iter()
                .flatten()
                .find(|e| {
                    packed
                        .as_ref()
                        .map_or_else(|| e.key.matches(solver, key), |k| e.key == *k)
                })
                .map(|e| e.sizes)
        };
        if key.definite_block.is_some() {
            return find(&cache.overflow.as_deref()?.definite);
        }
        find(core::slice::from_ref(&cache.indefinite0))
            .or_else(|| find(&cache.overflow.as_deref()?.indefinite))
    }
}

// The observation and the solver's cached answers have the same node key.
impl crate::pages::Pages<NodeCache> {
    pub(crate) fn cache_for(&mut self, arena: &FragmentArena, node: NodeKey) -> &mut NodeCache {
        self.get_or_insert_with(node, || NodeCache::new(arena, node))
    }
    pub(crate) fn observation(&self, node: &NodeKey) -> Option<&crate::incremental::ObservedNode> {
        self.get(node)?.observed.as_deref()
    }
    pub(crate) fn observation_mut(
        &mut self,
        node: &NodeKey,
    ) -> Option<&mut crate::incremental::ObservedNode> {
        self.get_mut(node)?.observed.as_deref_mut()
    }
    pub(crate) fn take_observation(
        &mut self,
        node: &NodeKey,
    ) -> Option<Box<crate::incremental::ObservedNode>> {
        self.get_mut(node)?.observed.take()
    }
}

impl Drop for NodeCache {
    fn drop(&mut self) {
        if let Some(observation) = &mut self.observed {
            observation.release_all(&self.arena);
        }
        for id in self.held() {
            self.arena.release(id);
        }
    }
}

#[cfg(test)]
#[path = "fragment_cache_tests.rs"]
mod tests;
