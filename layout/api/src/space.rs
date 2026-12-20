#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::pages::Pages;
use crate::types::*;
use core::hash::{Hash, Hasher};
use exact_layout_unit::*;
use hashbrown::{hash_table::Entry, HashTable};

/// Fast deterministic 64-bit mixer for interned layout values (zero crypto overhead).
#[derive(Default)]
struct FastHasher(u64);

impl FastHasher {
    const K: u64 = 0x517cc1b727220a95;

    #[inline]
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(Self::K);
    }
}

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            self.mix(u64::from_ne_bytes(chunk.try_into().unwrap()));
        }
        for &b in chunks.remainder() {
            self.mix(u64::from(b));
        }
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.mix(u64::from(i));
    }
    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.mix(u64::from(i));
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.mix(u64::from(i));
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.mix(i);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.mix(i as u64);
    }
    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.mix(u64::from(i as u32));
    }
    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.mix(i as u64);
    }
}

#[inline]
pub(crate) fn fast_hash<T: Hash>(value: &T) -> u64 {
    let mut hasher = FastHasher::default();
    value.hash(&mut hasher);
    hasher.finish()
}

/// How the parent fits an automatic inline size. A grid can still need
/// this choice after receiving a fixed width to refit orthogonal items.
/// Explicit stretch takes precedence over a ratio.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum AutoInline {
    #[default]
    Normal,
    FitContent,
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, Eq)]
pub struct ConstraintSpace {
    pub available: [Available; 2],
    pub fixed: [Option<(LayoutUnit, Definite)>; 2],
    pub percent_basis: [Option<LayoutUnit>; 2],
    /// Border-box room for `stretch` when the parent has already removed
    /// margins. Percentages still resolve against the containing block.
    /// Before a float band is chosen, a content probe uses zero for a
    /// neutral stretch minimum or the largest unit for a neutral maximum.
    pub stretch_fit: [Option<LayoutUnit>; 2],
    /// When the child's axes are swapped, percentage edges use the second
    /// basis and its automatic inline size fits the content range.
    pub orthogonal_flow: bool,
    pub auto_inline: AutoInline,
    pub ignore_own_size: [bool; 2],
    pub ignore_own_bounds: [bool; 2],
    /// Assigned by the job before interning the root layout question.
    pub layout_root: bool,
    pub new_formatting_context: bool,
    pub margin_strut: MarginStrut,
    pub bfc_offset: Option<LayoutPoint>,
    /// The cleared block edge in the shared formatting context.
    pub clearance_floor: Option<LayoutUnit>,
    pub exclusions: Option<ExclusionSpaceId>,
    pub fragmentainer: Option<Fragmentainer>,
    pub incoming_break: Option<BreakTokenId>,
    pub writing: Writing,
    pub env: EnvRevision,
}

impl ConstraintSpace {
    /// A parallel block can carry the root block offer to an orthogonal
    /// descendant without making intermediate percentage heights definite.
    pub fn needs_orthogonal_fallback(&self, deps: &SubtreeDeps) -> bool {
        deps.viewport != 0 || (self.writing.mode.is_vertical() && deps.reads_basis(0, false))
    }

    pub fn intrinsic_input(&self, epoch: Epoch) -> crate::IntrinsicInput {
        crate::IntrinsicInput {
            writing: self.writing,
            epoch,
            env: self.env,
            percent_basis: self.percent_basis,
            stretch_fit: self.stretch_fit,
            orthogonal_flow: self.orthogonal_flow,
            definite_block: self.fixed[1].filter(|v| v.1 .0).map(|v| v.0),
            ignore_preferred_inline_size: self.ignore_own_size[0],
            ignore_inline_bounds: self.ignore_own_bounds[0],
        }
    }
}

impl crate::IntrinsicInput {
    pub fn constraint_space(&self) -> ConstraintSpace {
        ConstraintSpace {
            writing: self.writing,
            env: self.env,
            percent_basis: self.percent_basis,
            stretch_fit: self.stretch_fit,
            orthogonal_flow: self.orthogonal_flow,
            fixed: [None, self.definite_block.map(|v| (v, Definite(true)))],
            ignore_own_size: [self.ignore_preferred_inline_size, false],
            ignore_own_bounds: [self.ignore_inline_bounds, false],
            ..Default::default()
        }
    }

    /// Flex and grid apply the preferred inline size after measuring the lines or tracks.
    pub fn content_space(&self) -> ConstraintSpace {
        ConstraintSpace {
            ignore_own_size: [true, false],
            ..self.constraint_space()
        }
    }
}

impl ConstraintSpace {
    /// A flex item can have a definite block offer while its contribution
    /// still depends on the size of its line or grid tracks.
    pub fn block_measurement_target(&self) -> Option<LayoutUnit> {
        match self.available[1] {
            Available::Definite(v) if self.ignore_own_size[1] && self.fixed[1].is_none() => Some(v),
            _ => None,
        }
    }

    pub fn padding_basis(&self) -> Option<LayoutUnit> {
        self.percent_basis[usize::from(self.orthogonal_flow)]
    }

    #[inline(always)]
    fn has_rare(&self) -> bool {
        (self.margin_strut.positive.raw() | self.margin_strut.negative.raw()) != 0
            || self.bfc_offset.is_some()
            || self.clearance_floor.is_some()
            || self.exclusions.is_some()
            || self.fragmentainer.is_some()
            || self.incoming_break.is_some()
            || self.auto_inline != AutoInline::Normal
            || self.orthogonal_flow
            || self.stretch_fit != [None; 2]
    }

    #[cold]
    #[inline(never)]
    fn eq_rare(&self, other: &Self) -> bool {
        self.margin_strut == other.margin_strut
            && self.bfc_offset == other.bfc_offset
            && self.clearance_floor == other.clearance_floor
            && self.exclusions == other.exclusions
            && self.fragmentainer == other.fragmentainer
            && self.incoming_break == other.incoming_break
            && self.auto_inline == other.auto_inline
            && self.orthogonal_flow == other.orthogonal_flow
            && self.stretch_fit == other.stretch_fit
    }

    #[cold]
    #[inline(never)]
    fn hash_rare<H: Hasher>(&self, state: &mut H) {
        self.margin_strut.hash(state);
        self.bfc_offset.hash(state);
        self.clearance_floor.hash(state);
        self.exclusions.hash(state);
        self.fragmentainer.hash(state);
        self.incoming_break.hash(state);
        self.auto_inline.hash(state);
        self.orthogonal_flow.hash(state);
        self.stretch_fit.hash(state);
    }

    #[inline]
    pub fn normalize(&self, deps: &SubtreeDeps) -> Self {
        self.normalize_for(deps, SubtreeHints::UNPROVEN)
    }

    #[inline]
    pub fn normalize_for(&self, deps: &SubtreeDeps, hints: SubtreeHints) -> Self {
        let mut key = *self;
        if !deps.reads_basis(0, self.orthogonal_flow)
            || (hints.node_no_own_inline_basis()
                && (key.fixed[0].is_some()
                    || (hints.node_fixed_px_inline() && !key.ignore_own_size[0]))
                && key.fragmentainer.is_none()
                && key.writing.mode == WritingMode::HorizontalTb)
        {
            key.percent_basis[0] = None;
        }
        if !deps.reads_basis(1, self.orthogonal_flow) {
            key.percent_basis[1] = None;
        }
        if hints.node_fixed_px_inline()
            && matches!(key.available[0], Available::Definite(_))
            && key.fixed[0].is_none()
            && !key.ignore_own_size[0]
            && key.writing.mode == WritingMode::HorizontalTb
            && key.fragmentainer.is_none()
            && key.exclusions.is_none()
        {
            key.available[0] = Available::MaxContent;
        }
        if deps.available_block == 0
            && !self.needs_orthogonal_fallback(deps)
            && self.block_measurement_target().is_none()
        {
            key.available[1] = Available::MaxContent;
        }
        if key.exclusions.is_none() && key.clearance_floor.is_none() && deps.clearance == 0 {
            key.bfc_offset = None;
        }
        key
    }
}

impl PartialEq for ConstraintSpace {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        if self.available[0] != other.available[0]
            || self.fixed[0] != other.fixed[0]
            || self.fixed[1] != other.fixed[1]
            || self.available[1] != other.available[1]
            || self.percent_basis[0] != other.percent_basis[0]
            || self.percent_basis[1] != other.percent_basis[1]
            || self.env != other.env
            || self.new_formatting_context != other.new_formatting_context
            || self.ignore_own_size != other.ignore_own_size
            || self.ignore_own_bounds != other.ignore_own_bounds
            || self.layout_root != other.layout_root
            || self.writing != other.writing
        {
            return false;
        }
        let rare_a = self.has_rare();
        let rare_b = other.has_rare();
        if !(rare_a | rare_b) {
            true
        } else if rare_a != rare_b {
            false
        } else {
            self.eq_rare(other)
        }
    }
}

#[inline(always)]
fn pack_available(a: Available) -> (u64, u32) {
    match a {
        Available::Definite(u) => (0, u.raw() as u32),
        Available::MinContent => (1, 0),
        Available::MaxContent => (2, 0),
    }
}

#[inline(always)]
fn pack_fixed(f: Option<(LayoutUnit, Definite)>) -> (u64, u32) {
    match f {
        None => (0, 0),
        Some((u, d)) => (1 + u64::from(d.0), u.raw() as u32),
    }
}

#[inline(always)]
fn pack_opt_unit(u: Option<LayoutUnit>) -> (u64, u32) {
    match u {
        None => (0, 0),
        Some(v) => (1, v.raw() as u32),
    }
}

impl Hash for ConstraintSpace {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (ta0, va0) = pack_available(self.available[0]);
        let (ta1, va1) = pack_available(self.available[1]);
        let (tf0, vf0) = pack_fixed(self.fixed[0]);
        let (tf1, vf1) = pack_fixed(self.fixed[1]);
        let (tp0, vp0) = pack_opt_unit(self.percent_basis[0]);
        let (tp1, vp1) = pack_opt_unit(self.percent_basis[1]);
        let rare = self.has_rare();
        let flags = (ta0
            | (ta1 << 2)
            | (tf0 << 4)
            | (tf1 << 6)
            | (tp0 << 8)
            | (tp1 << 9)
            | (u64::from(self.ignore_own_size[0]) << 10)
            | (u64::from(self.ignore_own_size[1]) << 11)
            | (u64::from(self.ignore_own_bounds[0]) << 12)
            | (u64::from(self.ignore_own_bounds[1]) << 13)
            | (u64::from(self.layout_root) << 14)
            | (u64::from(self.new_formatting_context) << 15)
            | (u64::from(self.writing.mode as u8) << 16)
            | (u64::from(self.writing.direction as u8) << 18)
            | (u64::from(rare) << 19))
            ^ self.env.0.rotate_left(20);
        state.write_u64(flags);
        state.write_u64(u64::from(va0) | (u64::from(va1) << 32));
        if (tf0 | tf1) != 0 {
            state.write_u64(u64::from(vf0) | (u64::from(vf1) << 32));
        }
        if (tp0 | tp1) != 0 {
            state.write_u64(u64::from(vp0) | (u64::from(vp1) << 32));
        }
        if rare {
            self.hash_rare(state);
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExclusionRect {
    pub rect: LayoutRect,
    pub side: crate::style::FloatSide,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ExclusionSpace {
    pub rects: Box<[ExclusionRect]>,
}

fn remove_interned(
    index: &mut HashTable<u32>,
    next: &mut u32,
    id: u32,
    hash: u64,
    hash_of: impl Fn(&u32) -> u64,
) {
    index
        .find_entry(hash, |&candidate| candidate == id)
        .expect("missing interned id")
        .remove();
    let live = index.len();
    if live == 0 {
        *next = 0;
        index.shrink_to(0, hash_of);
    } else {
        if id + 1 == *next {
            *next = id;
        }
        if live <= 4096 && index.capacity() > 64 && live * 4 < index.capacity() {
            index.shrink_to(live.max(32), hash_of);
        }
    }
}

/// The index holds only ids. Growing it reads the cached hashes from the pages
/// that own the values.
pub(crate) struct Interner<T> {
    next: u32,
    by_value: HashTable<u32>,
    values: Pages<(u64, T, usize)>,
}
impl<T> Default for Interner<T> {
    fn default() -> Self {
        Self {
            next: 0,
            by_value: HashTable::new(),
            values: Pages::default(),
        }
    }
}
impl<T: Eq + Hash> Interner<T> {
    pub fn intern(&mut self, value: T) -> u32 {
        let hash = fast_hash(&value);
        self.intern_hashed(value, hash)
    }
    /// Interns `value` under `hash`, which every value equal to it is
    /// offered under.
    pub fn intern_hashed(&mut self, value: T, hash: u64) -> u32 {
        let values = &mut self.values;
        match self.by_value.entry(
            hash,
            |&id| {
                values
                    .get(&id)
                    .is_some_and(|(h, v, _)| *h == hash && *v == value)
            },
            |&id| values.get(&id).expect("unknown interned value").0,
        ) {
            Entry::Occupied(occ) => {
                let id = *occ.get();
                values.get_mut(&id).expect("unknown interned value").2 += 1;
                id
            }
            Entry::Vacant(vac) => {
                let id = self.next;
                self.next = id.checked_add(1).expect("interner exhausted");
                values.insert(id, (hash, value, 1));
                vac.insert(id);
                id
            }
        }
    }
    #[inline]
    pub fn get(&self, id: u32) -> Option<&T> {
        self.values.get(&id).map(|(_, value, _)| value)
    }
    #[inline]
    pub fn retain(&mut self, id: u32) -> &T {
        let (_, value, refs) = self.values.get_mut(&id).expect("unknown interned value");
        *refs += 1;
        value
    }
    pub fn release(&mut self, id: u32) -> bool {
        let (_, _, refs) = self.values.get_mut(&id).expect("unknown interned value");
        *refs -= 1;
        if *refs > 0 {
            return false;
        }
        let (hash, _, _) = self.values.remove(&id).unwrap();
        remove_interned(&mut self.by_value, &mut self.next, id, hash, |other| {
            self.values.get(other).expect("unknown interned value").0
        });
        true
    }
}
#[derive(Clone, Copy)]
struct KeyedSpace {
    hash: u64,
    value: ConstraintSpace,
}

const EMPTY_SPACE_SLOT: SpaceId = SpaceId(u32::MAX);
const RECENT_SPACES: usize = 256;
const RECENT_SPACES_MASK: usize = RECENT_SPACES - 1;

pub struct SpaceInterner {
    next: u32,
    by_value: HashTable<u32>,
    values: Pages<(KeyedSpace, u32)>,
    recent: [(u64, SpaceId); RECENT_SPACES],
}
impl Default for SpaceInterner {
    fn default() -> Self {
        Self {
            next: 0,
            by_value: HashTable::new(),
            values: Pages::default(),
            recent: [(0, EMPTY_SPACE_SLOT); RECENT_SPACES],
        }
    }
}
impl SpaceInterner {
    #[cfg(test)]
    pub(crate) fn starting_at(next: u32) -> Self {
        Self {
            next,
            ..Self::default()
        }
    }

    #[inline]
    pub fn lookup_hashed(&self, value: &ConstraintSpace, hash: u64) -> Option<SpaceId> {
        let (h, id) = self.recent[(hash as usize) & RECENT_SPACES_MASK];
        if h == hash && id != EMPTY_SPACE_SLOT {
            if let Some((key, _)) = self.values.get(&id.0) {
                if key.value == *value {
                    return Some(id);
                }
            }
        }
        self.by_value
            .find(hash, |&id| {
                self.values
                    .get(&id)
                    .is_some_and(|(key, _)| key.hash == hash && key.value == *value)
            })
            .copied()
            .map(SpaceId)
    }
    pub fn intern(&mut self, value: &ConstraintSpace, deps: &SubtreeDeps) -> SpaceId {
        self.intern_for(value, deps, SubtreeHints::UNPROVEN)
    }
    pub fn intern_for(
        &mut self,
        value: &ConstraintSpace,
        deps: &SubtreeDeps,
        hints: SubtreeHints,
    ) -> SpaceId {
        let norm = value.normalize_for(deps, hints);
        let hash = fast_hash(&norm);
        self.intern_hashed(norm, hash)
    }
    #[inline]
    pub fn intern_hashed(&mut self, value: ConstraintSpace, hash: u64) -> SpaceId {
        let slot = (hash as usize) & RECENT_SPACES_MASK;
        let (h, id) = self.recent[slot];
        if h == hash && id != EMPTY_SPACE_SLOT {
            if let Some((key, refs)) = self.values.get_mut(&id.0) {
                if key.value == value {
                    *refs += 1;
                    return id;
                }
            }
        }
        self.intern_hashed_slow(value, hash, slot)
    }
    #[cold]
    #[inline(never)]
    fn intern_hashed_slow(&mut self, value: ConstraintSpace, hash: u64, slot: usize) -> SpaceId {
        let values = &mut self.values;
        let sid = match self.by_value.entry(
            hash,
            |&id| {
                values
                    .get(&id)
                    .is_some_and(|(key, _)| key.hash == hash && key.value == value)
            },
            |&id| values.get(&id).expect("unknown space").0.hash,
        ) {
            Entry::Occupied(occ) => {
                let id = *occ.get();
                values.get_mut(&id).expect("unknown space").1 += 1;
                SpaceId(id)
            }
            Entry::Vacant(vac) => {
                let id = self.next;
                self.next = id.checked_add(1).expect("interner exhausted");
                values.insert_fresh(id, (KeyedSpace { hash, value }, 1));
                vac.insert(id);
                SpaceId(id)
            }
        };
        self.recent[slot] = (hash, sid);
        sid
    }
    #[inline]
    pub fn get(&self, id: SpaceId) -> Option<&ConstraintSpace> {
        self.values.get(&id.0).map(|(key, _)| &key.value)
    }
    #[inline]
    pub fn retain(&mut self, id: SpaceId) -> &ConstraintSpace {
        let (key, refs) = self.values.get_mut(&id.0).expect("unknown space");
        *refs += 1;
        &key.value
    }
    #[inline]
    fn remove_key(&mut self, id: SpaceId, hash: u64) {
        let slot = (hash as usize) & RECENT_SPACES_MASK;
        if self.recent[slot].1 == id {
            self.recent[slot] = (0, EMPTY_SPACE_SLOT);
        }
        remove_interned(&mut self.by_value, &mut self.next, id.0, hash, |other| {
            self.values.get(other).expect("unknown space").0.hash
        });
    }
    #[inline]
    pub fn release(&mut self, id: SpaceId) -> bool {
        let (_, refs) = self.values.get_mut(&id.0).expect("unknown space");
        *refs -= 1;
        if *refs > 0 {
            return false;
        }
        let (key, _) = self.values.remove(&id.0).unwrap();
        self.remove_key(id, key.hash);
        true
    }
    #[inline]
    pub fn release_edges(
        &mut self,
        id: SpaceId,
    ) -> (Option<ExclusionSpaceId>, Option<BreakTokenId>) {
        let (key, refs) = self.values.get_mut(&id.0).expect("unknown space");
        let edges = (key.value.exclusions, key.value.incoming_break);
        *refs -= 1;
        if *refs == 0 {
            let (key, _) = self.values.remove(&id.0).unwrap();
            self.remove_key(id, key.hash);
        }
        edges
    }
}
#[derive(Default)]
pub struct ExclusionSpaceInterner(Interner<ExclusionSpace>);
impl ExclusionSpaceInterner {
    pub fn intern(&mut self, value: ExclusionSpace) -> Option<ExclusionSpaceId> {
        (!value.rects.is_empty()).then(|| ExclusionSpaceId(self.0.intern(value)))
    }
    pub fn get(&self, id: ExclusionSpaceId) -> Option<&ExclusionSpace> {
        self.0.get(id.0)
    }
    pub fn retain(&mut self, id: ExclusionSpaceId) {
        self.0.retain(id.0);
    }
    pub fn release(&mut self, id: ExclusionSpaceId) -> bool {
        self.0.release(id.0)
    }
}

#[cfg(test)]
#[path = "space_tests.rs"]
mod tests;
