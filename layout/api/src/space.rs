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
    /// A block measurement can stop when later children cannot change
    /// the leading margin. Its fragment cannot answer a full size query.
    pub leading_margin_only: bool,
    /// Block coordinate before the adjoining margins, in the float's formatting context.
    pub margin_origin: LayoutUnit,
    /// Bits 0 and 1 mark left and right floats that move with the start
    /// margin. Bit 2 marks an edge fixed by clearing such a float.
    pub adjoining_floats: u8,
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
            ignore_preferred_block_size: self.ignore_own_size[1],
            ignore_inline_bounds: self.ignore_own_bounds[0],
            max_content_only: false,
            fits_nested_table: false,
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
            ignore_own_size: [
                self.ignore_preferred_inline_size,
                self.ignore_preferred_block_size,
            ],
            ignore_own_bounds: [self.ignore_inline_bounds, false],
            ..Default::default()
        }
    }

    /// Flex and grid apply the preferred inline size after measuring the lines or tracks.
    pub fn content_space(&self) -> ConstraintSpace {
        ConstraintSpace {
            ignore_own_size: [true, self.ignore_preferred_block_size],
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
        ((self.margin_strut.positive.raw()
            | self.margin_strut.negative.raw()
            | self.margin_origin.raw())
            != 0)
            | self.leading_margin_only
            | (self.adjoining_floats != 0)
            | (self.auto_inline != AutoInline::Normal)
            | self.orthogonal_flow
            | self.bfc_offset.is_some()
            | self.clearance_floor.is_some()
            | self.exclusions.is_some()
            | self.fragmentainer.is_some()
            | self.incoming_break.is_some()
            | self.stretch_fit[0].is_some()
            | self.stretch_fit[1].is_some()
    }

    #[cold]
    #[inline(never)]
    fn eq_rare(&self, other: &Self) -> bool {
        self.margin_strut == other.margin_strut
            && self.leading_margin_only == other.leading_margin_only
            && self.margin_origin == other.margin_origin
            && self.adjoining_floats == other.adjoining_floats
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
        self.leading_margin_only.hash(state);
        self.margin_origin.hash(state);
        self.adjoining_floats.hash(state);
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

    /// Whether the box sets the width that percentages inside it refer to, and reads no
    /// percentage of its container's to do so.
    #[inline(always)]
    fn own_box_reads_no_inline_basis(&self, hints: SubtreeHints) -> bool {
        if self.fixed[0].is_some() {
            hints.node_no_inline_basis_at_given_width()
        } else {
            hints.node_fixed_px_inline() && !self.ignore_own_size[0]
        }
    }

    #[inline]
    pub fn normalize_in_place(&mut self, deps: &SubtreeDeps, hints: SubtreeHints) {
        if !deps.reads_basis(0, self.orthogonal_flow)
            || (self.own_box_reads_no_inline_basis(hints)
                && self.fragmentainer.is_none()
                && self.writing.mode == WritingMode::HorizontalTb)
        {
            self.percent_basis[0] = None;
        }
        if !deps.reads_basis(1, self.orthogonal_flow)
            || (hints.node_no_own_block_basis()
                && self.fragmentainer.is_none()
                && !self.orthogonal_flow
                && self.writing.mode == WritingMode::HorizontalTb)
        {
            self.percent_basis[1] = None;
        }
        if hints.node_fixed_px_inline()
            && matches!(self.available[0], Available::Definite(_))
            && self.fixed[0].is_none()
            && !self.ignore_own_size[0]
            && self.writing.mode == WritingMode::HorizontalTb
            && self.fragmentainer.is_none()
            && self.exclusions.is_none()
        {
            self.available[0] = Available::MaxContent;
        }
        if deps.available_block == 0
            && !self.needs_orthogonal_fallback(deps)
            && self.block_measurement_target().is_none()
        {
            self.available[1] = Available::MaxContent;
        }
        if self.exclusions.is_none() && self.clearance_floor.is_none() && deps.clearance == 0 {
            self.bfc_offset = None;
        }
    }

    /// Whether `self`, a space some box was laid out in, is `asked` normalized for that box.
    /// Normalizing keeps every fixed size and can only change `available[0]` to max-content,
    /// so in a resize the width alone mostly answers.
    #[inline(always)]
    pub fn answers(&self, asked: &Self, info: &crate::style::NodeInfo<'_>) -> bool {
        let same_width = self.fixed[0] == asked.fixed[0]
            && (self.available[0] == asked.available[0]
                || self.available[0] == Available::MaxContent);
        debug_assert!(same_width || !self.is_normal_form_of(asked, info));
        same_width && self.is_normal_form_of(asked, info)
    }

    #[inline(never)]
    fn is_normal_form_of(&self, asked: &Self, info: &crate::style::NodeInfo<'_>) -> bool {
        *self == asked.normalize_for(info.deps, info.hints)
    }

    #[inline]
    pub fn normalize_for(&self, deps: &SubtreeDeps, hints: SubtreeHints) -> Self {
        let mut key = *self;
        key.normalize_in_place(deps, hints);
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

const RARE_COMPACT_BIT: u64 = 1 << 20;
const RARE_COMPACT: [u64; 4] = [RARE_COMPACT_BIT, 0, 0, 0];

#[inline(always)]
fn pack_fields(
    a0: Available,
    a1: Available,
    f0: Option<(LayoutUnit, Definite)>,
    f1: Option<(LayoutUnit, Definite)>,
    p0: Option<LayoutUnit>,
    p1: Option<LayoutUnit>,
    space: &ConstraintSpace,
) -> [u64; 4] {
    let (ta0, va0) = pack_available(a0);
    let (ta1, va1) = pack_available(a1);
    let (tf0, vf0) = pack_fixed(f0);
    let (tf1, vf1) = pack_fixed(f1);
    let (tp0, vp0) = pack_opt_unit(p0);
    let (tp1, vp1) = pack_opt_unit(p1);
    let w0 = ta0
        | (ta1 << 2)
        | (tf0 << 4)
        | (tf1 << 6)
        | (tp0 << 8)
        | (tp1 << 9)
        | (u64::from(space.ignore_own_size[0]) << 10)
        | (u64::from(space.ignore_own_size[1]) << 11)
        | (u64::from(space.ignore_own_bounds[0]) << 12)
        | (u64::from(space.ignore_own_bounds[1]) << 13)
        | (u64::from(space.layout_root) << 14)
        | (u64::from(space.new_formatting_context) << 15)
        | (u64::from(space.writing.mode as u8) << 16)
        | (u64::from(space.writing.direction as u8) << 19)
        | (space.env.0 << 32);
    [
        w0,
        u64::from(va0) | (u64::from(va1) << 32),
        u64::from(vf0) | (u64::from(vf1) << 32),
        u64::from(vp0) | (u64::from(vp1) << 32),
    ]
}

#[inline(always)]
fn hash_compact(c: [u64; 4]) -> u64 {
    let mut h = FastHasher::default();
    h.mix(c[0]);
    h.mix(c[1]);
    if (c[0] & 0xf0) != 0 {
        h.mix(c[2]);
    }
    if (c[0] & 0x300) != 0 {
        h.mix(c[3]);
    }
    h.finish()
}

impl ConstraintSpace {
    #[inline(always)]
    fn pack_compact(&self) -> Option<[u64; 4]> {
        if self.has_rare() || self.env.0 > u64::from(u32::MAX) {
            return None;
        }
        Some(pack_fields(
            self.available[0],
            self.available[1],
            self.fixed[0],
            self.fixed[1],
            self.percent_basis[0],
            self.percent_basis[1],
            self,
        ))
    }

    #[inline(always)]
    fn pack_normalized_compact(&self, deps: &SubtreeDeps, hints: SubtreeHints) -> Option<[u64; 4]> {
        if self.has_rare() || self.env.0 > u64::from(u32::MAX) {
            return None;
        }
        let horiz = self.writing.mode == WritingMode::HorizontalTb;
        let p0 = if !deps.reads_basis(0, false)
            || (self.own_box_reads_no_inline_basis(hints) && horiz)
        {
            None
        } else {
            self.percent_basis[0]
        };
        let p1 = if !deps.reads_basis(1, false) || (hints.node_no_own_block_basis() && horiz) {
            None
        } else {
            self.percent_basis[1]
        };
        let a0 = if hints.node_fixed_px_inline()
            && matches!(self.available[0], Available::Definite(_))
            && self.fixed[0].is_none()
            && !self.ignore_own_size[0]
            && horiz
        {
            Available::MaxContent
        } else {
            self.available[0]
        };
        let a1 = if deps.available_block == 0
            && !self.needs_orthogonal_fallback(deps)
            && self.block_measurement_target().is_none()
        {
            Available::MaxContent
        } else {
            self.available[1]
        };
        Some(pack_fields(
            a0,
            a1,
            self.fixed[0],
            self.fixed[1],
            p0,
            p1,
            self,
        ))
    }
}

impl Hash for ConstraintSpace {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        if let Some(c) = self.pack_compact() {
            state.write_u64(c[0]);
            state.write_u64(c[1]);
            if (c[0] & 0xf0) != 0 {
                state.write_u64(c[2]);
            }
            if (c[0] & 0x300) != 0 {
                state.write_u64(c[3]);
            }
            return;
        }
        let c = pack_fields(
            self.available[0],
            self.available[1],
            self.fixed[0],
            self.fixed[1],
            self.percent_basis[0],
            self.percent_basis[1],
            self,
        );
        state.write_u64((c[0] | RARE_COMPACT_BIT) ^ self.env.0.rotate_left(20));
        state.write_u64(c[1]);
        if (c[0] & 0xf0) != 0 {
            state.write_u64(c[2]);
        }
        if (c[0] & 0x300) != 0 {
            state.write_u64(c[3]);
        }
        self.hash_rare(state);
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
    /// Block offset in the shared formatting context from which lines
    /// and boxes reuse float bands. `None` means no query has needed a
    /// band. `LayoutUnit::MIN` retains every float. This offset is part
    /// of the intern key because identical rectangles can yield different gaps.
    pub bands_from: Option<LayoutUnit>,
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
struct SpaceEntry {
    hash: u64,
    compact: [u64; 4],
    refs: u32,
    value: ConstraintSpace,
}

const EMPTY_SPACE_SLOT: SpaceId = SpaceId(u32::MAX);
const RECENT_SPACES: usize = 256;
const RECENT_SPACES_MASK: usize = RECENT_SPACES - 1;

pub struct SpaceInterner {
    next: u32,
    by_value: HashTable<u32>,
    values: Pages<SpaceEntry>,
    recent: [(u64, SpaceId); RECENT_SPACES],
    last_id: SpaceId,
    last_compact: [u64; 4],
}
impl Default for SpaceInterner {
    fn default() -> Self {
        Self {
            next: 0,
            by_value: HashTable::new(),
            values: Pages::dense(),
            recent: [(0, EMPTY_SPACE_SLOT); RECENT_SPACES],
            last_id: EMPTY_SPACE_SLOT,
            last_compact: RARE_COMPACT,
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
    fn lookup_compact(&self, compact: [u64; 4]) -> Option<SpaceId> {
        if self.last_id != EMPTY_SPACE_SLOT && self.last_compact == compact {
            return Some(self.last_id);
        }
        let hash = hash_compact(compact);
        let (h, id) = self.recent[(hash as usize) & RECENT_SPACES_MASK];
        if h == hash && id != EMPTY_SPACE_SLOT {
            if let Some(entry) = self.values.get(&id.0) {
                if entry.compact == compact {
                    return Some(id);
                }
            }
        }
        self.by_value
            .find(hash, |&id| {
                self.values
                    .get(&id)
                    .is_some_and(|entry| entry.hash == hash && entry.compact == compact)
            })
            .copied()
            .map(SpaceId)
    }
    #[inline]
    pub fn lookup_normalized(&self, value: &ConstraintSpace) -> Option<SpaceId> {
        if let Some(compact) = value.pack_compact() {
            return self.lookup_compact(compact);
        }
        self.lookup_hashed(value, fast_hash(value))
    }
    /// Interns the space that `compact` packs, which `value` builds when it is new.
    #[inline(always)]
    fn intern_compact(
        &mut self,
        compact: [u64; 4],
        value: impl FnOnce() -> ConstraintSpace,
    ) -> SpaceId {
        if self.last_id != EMPTY_SPACE_SLOT && self.last_compact == compact {
            self.values
                .get_mut(&self.last_id.0)
                .expect("unknown space")
                .refs += 1;
            return self.last_id;
        }
        let hash = hash_compact(compact);
        let slot = (hash as usize) & RECENT_SPACES_MASK;
        let (h, id) = self.recent[slot];
        let recent = (h == hash && id != EMPTY_SPACE_SLOT)
            .then(|| self.values.get_mut(&id.0))
            .flatten()
            .filter(|entry| entry.compact == compact);
        let id = if let Some(entry) = recent {
            entry.refs += 1;
            id
        } else {
            let new = || SpaceEntry {
                hash,
                compact,
                refs: 1,
                value: value(),
            };
            self.intern_entry_slow(hash, slot, |entry| entry.compact == compact, new)
        };
        self.last_id = id;
        self.last_compact = compact;
        id
    }
    #[inline]
    pub fn intern_normalized(&mut self, value: &ConstraintSpace) -> SpaceId {
        if let Some(compact) = value.pack_compact() {
            return self.intern_compact(compact, || *value);
        }
        self.intern_hashed(*value, fast_hash(value))
    }
    #[inline]
    pub fn lookup_hashed(&self, value: &ConstraintSpace, hash: u64) -> Option<SpaceId> {
        let (h, id) = self.recent[(hash as usize) & RECENT_SPACES_MASK];
        if h == hash && id != EMPTY_SPACE_SLOT {
            if let Some(entry) = self.values.get(&id.0) {
                if entry.value == *value {
                    return Some(id);
                }
            }
        }
        self.by_value
            .find(hash, |&id| {
                self.values
                    .get(&id)
                    .is_some_and(|entry| entry.hash == hash && entry.value == *value)
            })
            .copied()
            .map(SpaceId)
    }
    pub fn intern(&mut self, value: &ConstraintSpace, deps: &SubtreeDeps) -> SpaceId {
        self.intern_for(value, deps, SubtreeHints::UNPROVEN)
    }
    #[inline(never)]
    pub fn intern_for(
        &mut self,
        value: &ConstraintSpace,
        deps: &SubtreeDeps,
        hints: SubtreeHints,
    ) -> SpaceId {
        if let Some(compact) = value.pack_normalized_compact(deps, hints) {
            return self.intern_compact(compact, || value.normalize_for(deps, hints));
        }
        self.intern_rare(value, deps, hints)
    }
    #[cold]
    #[inline(never)]
    fn intern_rare(
        &mut self,
        value: &ConstraintSpace,
        deps: &SubtreeDeps,
        hints: SubtreeHints,
    ) -> SpaceId {
        let norm = value.normalize_for(deps, hints);
        let hash = fast_hash(&norm);
        self.intern_hashed(norm, hash)
    }
    #[cold]
    #[inline(never)]
    fn intern_entry_slow(
        &mut self,
        hash: u64,
        slot: usize,
        eq: impl Fn(&SpaceEntry) -> bool,
        make: impl FnOnce() -> SpaceEntry,
    ) -> SpaceId {
        let values = &mut self.values;
        let sid = match self.by_value.entry(
            hash,
            |&id| values.get(&id).is_some_and(|e| e.hash == hash && eq(e)),
            |&id| values.get(&id).expect("unknown space").hash,
        ) {
            Entry::Occupied(occ) => {
                let id = *occ.get();
                values.get_mut(&id).expect("unknown space").refs += 1;
                SpaceId(id)
            }
            Entry::Vacant(vac) => {
                let id = self.next;
                self.next = id.checked_add(1).expect("interner exhausted");
                values.insert_fresh_with(id, make);
                vac.insert(id);
                SpaceId(id)
            }
        };
        // The 8th space makes room for a screen's, instead of at every doubling.
        if self.by_value.len() == 7 && self.by_value.capacity() == 7 {
            self.by_value
                .reserve(64, |&id| values.get(&id).expect("unknown space").hash);
        }
        self.recent[slot] = (hash, sid);
        sid
    }
    #[inline]
    pub fn intern_hashed(&mut self, value: ConstraintSpace, hash: u64) -> SpaceId {
        let slot = (hash as usize) & RECENT_SPACES_MASK;
        let (h, id) = self.recent[slot];
        if h == hash && id != EMPTY_SPACE_SLOT {
            if let Some(entry) = self.values.get_mut(&id.0) {
                if entry.value == value {
                    entry.refs += 1;
                    return id;
                }
            }
        }
        self.intern_hashed_slow(value, hash, slot)
    }
    #[cold]
    #[inline(never)]
    fn intern_hashed_slow(&mut self, value: ConstraintSpace, hash: u64, slot: usize) -> SpaceId {
        self.intern_entry_slow(
            hash,
            slot,
            |entry| entry.value == value,
            || SpaceEntry {
                hash,
                compact: value.pack_compact().unwrap_or(RARE_COMPACT),
                refs: 1,
                value,
            },
        )
    }
    #[inline]
    pub fn get(&self, id: SpaceId) -> Option<&ConstraintSpace> {
        self.values.get(&id.0).map(|entry| &entry.value)
    }
    #[inline]
    pub fn retain(&mut self, id: SpaceId) -> &ConstraintSpace {
        let entry = self.values.get_mut(&id.0).expect("unknown space");
        entry.refs += 1;
        &entry.value
    }
    #[inline]
    fn remove_key(&mut self, id: SpaceId, hash: u64) {
        if self.last_id == id {
            self.last_id = EMPTY_SPACE_SLOT;
        }
        let slot = (hash as usize) & RECENT_SPACES_MASK;
        if self.recent[slot].1 == id {
            self.recent[slot] = (0, EMPTY_SPACE_SLOT);
        }
        remove_interned(&mut self.by_value, &mut self.next, id.0, hash, |other| {
            self.values.get(other).expect("unknown space").hash
        });
    }
    #[inline]
    pub fn release(&mut self, id: SpaceId) -> bool {
        let entry = self.values.get_mut(&id.0).expect("unknown space");
        entry.refs -= 1;
        if entry.refs > 0 {
            return false;
        }
        let entry = self.values.remove(&id.0).unwrap();
        self.remove_key(id, entry.hash);
        true
    }
    #[inline]
    pub fn release_edges(
        &mut self,
        id: SpaceId,
    ) -> (Option<ExclusionSpaceId>, Option<BreakTokenId>) {
        let entry = self.values.get_mut(&id.0).expect("unknown space");
        let edges = if (entry.compact[0] & RARE_COMPACT_BIT) != 0 {
            (entry.value.exclusions, entry.value.incoming_break)
        } else {
            (None, None)
        };
        entry.refs -= 1;
        if entry.refs == 0 {
            let entry = self.values.remove(&id.0).unwrap();
            self.remove_key(id, entry.hash);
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
