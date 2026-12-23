#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::ops::{Deref, DerefMut, Range};
use exact_layout::*;

pub(crate) const ONE_FR: i128 = 1 << 43;

/// A definite grid accumulates its flex factors in track order. The fixed
/// weight scale is a power of two, so it can be kept across this conversion.
pub(crate) fn add_fr_weight(sum: i128, weight: i128) -> i128 {
    (sum as f32 + weight as f32) as i128
}

#[derive(Default)]
pub(crate) struct FrRemainder(f32);

impl FrRemainder {
    /// The fraction and the carried sub-unit share have binary32 precision.
    /// A frozen minimum spends the carry only if the share reaches its base.
    pub fn expand(&mut self, space: i64, sum: i128, weight: i128, base: LayoutUnit) -> LayoutUnit {
        let fraction = space as f32 / (sum as f32 / ONE_FR as f32);
        let pending = fraction * (weight as f32 / ONE_FR as f32) + self.0;
        let raw = (pending + f32::EPSILON) as i64;
        if raw < i64::from(base.raw()) {
            return base;
        }
        self.0 = pending - raw as f32;
        unit(raw)
    }
}

pub(crate) fn share(total: i64, weight: i128, denominator: i128) -> i64 {
    if total <= i64::from(i32::MAX)
        && denominator <= i128::from(i64::MAX)
        && weight <= i128::from(i64::MAX)
    {
        return i64::from(
            mul_div(
                LayoutUnit::from_raw(total as i32),
                weight as i64,
                denominator as i64,
                Rounding::Floor,
            )
            .0
            .raw(),
        );
    }
    (i128::from(total) * weight / denominator) as i64
}

pub(crate) fn unit(raw: i64) -> LayoutUnit {
    LayoutSum::from_raw(raw).saturate_to_unit()
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Breadth {
    Fixed(LayoutUnit),
    Auto,
    MinContent,
    MaxContent,
    Fit(LayoutUnit),
    Flex(u64),
}

fn breadth(
    track: &GridTrackSize,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<Breadth, UnitDiagnostic> {
    use Breadth::*;
    use GridTrackSize as G;
    Ok(match track {
        G::Auto | G::MinMax(_) => Auto,
        G::MinContent => MinContent,
        G::MaxContent => MaxContent,
        G::Fr(f) => {
            if f.is_nan() {
                return Err(UnitDiagnostic::NanInput);
            }
            if f.is_infinite() {
                return Err(UnitDiagnostic::Saturated);
            }
            let factor = if *f > 0. {
                f.clamp(1. / 1048576., 1048576.)
            } else {
                0.
            };
            Flex((f64::from(factor) * ONE_FR as f64) as u64)
        }
        G::FitContent(v) => {
            resolve_length(*v, basis, calc)?.map_or(Auto, |v| Fit(v.max(LayoutUnit::ZERO)))
        }
        G::Length(v) => {
            resolve_length(*v, basis, calc)?.map_or(Auto, |v| Fixed(v.max(LayoutUnit::ZERO)))
        }
        G::MinLength(lengths) => match resolve_lengths(*lengths, [basis; 2], calc)? {
            [Some(a), Some(b)] => Fixed(a.min(b).max(LayoutUnit::ZERO)),
            _ => Auto,
        },
    })
}

pub(crate) fn track_reads_basis(track: &GridTrackSize, calc: &CalcTable) -> bool {
    #[inline(never)]
    fn reads(track: &GridTrackSize, calc: &CalcTable) -> bool {
        match track {
            GridTrackSize::Length(v) | GridTrackSize::FitContent(v) => v.reads_basis(calc),
            GridTrackSize::MinLength(values) => values.iter().any(|&v| v.reads_basis(calc)),
            _ => false,
        }
    }
    match track {
        GridTrackSize::MinMax(pair) => reads(&pair.0, calc) || reads(&pair.1, calc),
        _ => reads(track, calc),
    }
}

pub(crate) fn counting_breadth(
    track: &GridTrackSize,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<i64, UnitDiagnostic> {
    let fixed = |track| {
        Ok(match breadth(track, basis, calc)? {
            Breadth::Fixed(v) => i64::from(v.raw()),
            _ => 0,
        })
    };
    match track {
        GridTrackSize::MinMax(pair) => Ok(fixed(&pair.0)?.max(fixed(&pair.1)?)),
        _ => fixed(track),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Track {
    pub min: Breadth,
    pub max: Breadth,
    pub base: LayoutUnit,
    pub limit: Option<LayoutUnit>,
    pub start: i64,
    pub collapsed: bool,
    pub fr_frozen: bool,
    growing_limit_group: u32,
}

impl Track {
    #[inline]
    pub const fn simple(min: Breadth, max: Breadth) -> Self {
        Self {
            min,
            max,
            base: LayoutUnit::ZERO,
            limit: None,
            start: 0,
            collapsed: false,
            fr_frozen: false,
            growing_limit_group: 0,
        }
    }

    pub fn new(
        index: i64,
        explicit: (usize, Option<&GridTrackSize>),
        implicit: &[GridTrackSize],
        basis: Option<LayoutUnit>,
        calc: &CalcTable,
    ) -> Result<(Self, bool), UnitDiagnostic> {
        let (count, explicit) = explicit;
        let value = explicit
            .or_else(|| {
                if implicit.is_empty() {
                    return None;
                }
                let index = if index < 0 {
                    index
                } else {
                    index - count as i64
                };
                implicit.get(index.rem_euclid(implicit.len() as i64) as usize)
            })
            .unwrap_or(&GridTrackSize::Auto);
        let (mut min, max) = match value {
            GridTrackSize::MinMax(pair) => (
                breadth(&pair.0, basis, calc)?,
                breadth(&pair.1, basis, calc)?,
            ),
            _ => {
                let value = breadth(value, basis, calc)?;
                (value, value)
            }
        };
        if matches!(min, Breadth::Flex(_) | Breadth::Fit(_)) {
            min = Breadth::Auto;
        }
        let base = if let Breadth::Fixed(v) = min {
            v
        } else {
            LayoutUnit::ZERO
        };
        let limit = if let Breadth::Fixed(v) = max {
            Some(v.max(base))
        } else {
            None
        };
        Ok((
            Self {
                min,
                max,
                base,
                limit,
                start: 0,
                collapsed: false,
                fr_frozen: false,
                growing_limit_group: 0,
            },
            basis.is_none() && track_reads_basis(value, calc),
        ))
    }

    pub fn collapsed() -> Self {
        let zero = Breadth::Fixed(LayoutUnit::ZERO);
        Self {
            min: zero,
            max: zero,
            base: LayoutUnit::ZERO,
            limit: Some(LayoutUnit::ZERO),
            start: 0,
            collapsed: true,
            fr_frozen: false,
            growing_limit_group: 0,
        }
    }

    /// Fix the used size of a table's column or row.
    pub fn set_size(&mut self, size: LayoutUnit) {
        self.base = size;
        self.limit = Some(size);
    }

    pub fn weight(&self) -> i128 {
        if let Breadth::Flex(w) = self.max {
            i128::from(w)
        } else {
            0
        }
    }

    pub fn limit(&self) -> LayoutUnit {
        self.limit.unwrap_or(self.base).max(self.base)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Contribution {
    /// Sharing edge (true for end) and baseline distances at min-content and max-content.
    pub baseline: Option<(bool, [LayoutUnit; 2])>,
    pub specified_size: bool,
    pub cap_automatic_minimum: bool,
    pub minimum: LayoutUnit,
    pub authored_minimum: LayoutUnit,
    pub explicit_minimum: LayoutUnit,
    pub min_content: LayoutUnit,
    pub max_content: LayoutUnit,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub(crate) enum IntrinsicStage {
    #[default]
    Minimum,
    MinContent,
    MaxContent,
    MinLimit,
    MaxLimit,
}

impl IntrinsicStage {
    pub fn single_track_limit(
        self,
        track: &Track,
        target: LayoutUnit,
        flexible: bool,
    ) -> Option<i64> {
        if self.grows_base() || !self.affected(track, flexible, false) {
            return None;
        }
        let cap = match track.max {
            Breadth::Fit(cap) => cap,
            _ => LayoutUnit::MAX,
        };
        Some(i64::from(target.min(cap).max(track.limit()).raw()))
    }

    /// Direct single-track update for `grows_base()` stages, avoiding `Spread` allocation.
    #[inline]
    pub fn apply_single_track_base(self, track: &mut Track, target: LayoutUnit, flexible: bool) {
        if self.affected(track, flexible, false) {
            track.base = track.base.max(target);
        }
    }

    pub fn next(self) -> Option<Self> {
        match self {
            Self::Minimum => Some(Self::MinContent),
            Self::MinContent => Some(Self::MaxContent),
            Self::MaxContent => Some(Self::MinLimit),
            Self::MinLimit => Some(Self::MaxLimit),
            Self::MaxLimit => None,
        }
    }

    pub fn grows_base(self) -> bool {
        !matches!(self, Self::MinLimit | Self::MaxLimit)
    }

    fn affected(self, t: &Track, flexible: bool, spanning: bool) -> bool {
        use Breadth::*;
        if flexible && !matches!(t.max, Flex(_)) {
            return false;
        }
        match self {
            Self::Minimum => {
                t.min == Auto || (spanning && matches!(t.min, MinContent | MaxContent))
            }
            Self::MinContent => matches!(t.min, MinContent | MaxContent),
            Self::MaxContent => t.min == MaxContent,
            Self::MinLimit => {
                !flexible
                    && (t.max == MinContent
                        || (spanning && matches!(t.max, Auto | MaxContent | Fit(_))))
            }
            Self::MaxLimit => !flexible && matches!(t.max, Auto | MaxContent | Fit(_)),
        }
    }

    pub fn value(self, c: Contribution, spanning: bool, flexible: bool) -> LayoutUnit {
        match self {
            Self::Minimum if spanning && flexible => c.explicit_minimum,
            Self::Minimum => c.minimum,
            Self::MinContent | Self::MinLimit => c.min_content,
            Self::MaxContent | Self::MaxLimit => c.max_content,
        }
    }

    pub fn apply(self, track: &mut Track, proposed: i64, group: usize) {
        if self.grows_base() {
            track.base = unit(proposed);
        } else {
            if self == Self::MinLimit && track.limit.is_none() {
                track.growing_limit_group = group as u32;
            }
            track.limit = Some(unit(proposed));
        }
    }

    fn size(self, track: &Track) -> LayoutUnit {
        if self.grows_base() {
            track.base
        } else {
            track.limit()
        }
    }

    fn preferred(self, max: Breadth) -> bool {
        match self {
            Self::MaxContent => {
                matches!(max, Breadth::Auto | Breadth::MaxContent | Breadth::Fit(_))
            }
            _ => !matches!(max, Breadth::Fixed(_)),
        }
    }
}

#[derive(Clone, Copy)]
enum Targets {
    Affected,
    Preferred,
    Beyond,
}

impl Targets {
    fn next(self) -> Option<Self> {
        match self {
            Self::Affected => Some(Self::Preferred),
            Self::Preferred => Some(Self::Beyond),
            Self::Beyond => None,
        }
    }
}

struct SpreadEntry {
    size: LayoutUnit,
    cap: LayoutUnit,
    beyond: LayoutUnit,
    weight: i128,
    room: i64,
    increase: i64,
    affected: bool,
    preferred: bool,
}

pub(crate) enum SmallBuf<T, const N: usize> {
    One(T),
    Inline { data: [T; N], len: usize },
    Heap(Vec<T>),
}

impl<T: Copy + Default, const N: usize> Default for SmallBuf<T, N> {
    fn default() -> Self {
        Self::from_elem(T::default(), 0)
    }
}

impl<T: Copy, const N: usize> SmallBuf<T, N> {
    pub fn with_capacity(cap: usize) -> Self
    where
        T: Default,
    {
        if cap <= N {
            Self::Inline {
                data: [T::default(); N],
                len: 0,
            }
        } else {
            Self::Heap(Vec::with_capacity(cap))
        }
    }

    pub fn from_elem(elem: T, len: usize) -> Self {
        if len == 1 {
            Self::One(elem)
        } else if len <= N {
            Self::Inline {
                data: [elem; N],
                len,
            }
        } else {
            Self::Heap(vec![elem; len])
        }
    }

    #[inline]
    pub fn push(&mut self, value: T) {
        match self {
            Self::One(first) => {
                if N >= 2 {
                    let mut data = [*first; N];
                    data[1] = value;
                    *self = Self::Inline { data, len: 2 };
                } else {
                    let mut vec = Vec::with_capacity(4);
                    vec.push(*first);
                    vec.push(value);
                    *self = Self::Heap(vec);
                }
            }
            Self::Inline { data, len } if *len < N => {
                data[*len] = value;
                *len += 1;
            }
            Self::Inline { data, len } => {
                let mut vec = Vec::with_capacity(N * 2);
                vec.extend_from_slice(&data[..*len]);
                vec.push(value);
                *self = Self::Heap(vec);
            }
            Self::Heap(vec) => vec.push(value),
        }
    }

    #[inline]
    pub fn clear(&mut self) {
        match self {
            Self::One(v) => {
                *self = Self::Inline {
                    data: [*v; N],
                    len: 0,
                };
            }
            Self::Inline { len, .. } => *len = 0,
            Self::Heap(vec) => vec.clear(),
        }
    }
}

impl<T, const N: usize> Deref for SmallBuf<T, N> {
    type Target = [T];

    #[inline]
    fn deref(&self) -> &[T] {
        match self {
            Self::One(v) => core::slice::from_ref(v),
            Self::Inline { data, len } => &data[..*len],
            Self::Heap(data) => data,
        }
    }
}

impl<T, const N: usize> DerefMut for SmallBuf<T, N> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        match self {
            Self::One(v) => core::slice::from_mut(v),
            Self::Inline { data, len } => &mut data[..*len],
            Self::Heap(data) => data,
        }
    }
}

#[derive(Default)]
pub(crate) struct PlannedTracks {
    vals: Vec<i64>,
    stamp: Vec<u32>,
    dirty: Vec<usize>,
    entries: Vec<SpreadEntry>,
    gen: u32,
}

impl PlannedTracks {
    #[inline]
    pub fn clear_entries(&mut self) {
        self.entries.clear();
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.dirty.is_empty()
    }

    #[inline]
    pub fn ensure_len(&mut self, len: usize) {
        if self.vals.len() < len {
            self.vals.resize(len, 0);
            self.stamp.resize(len, 0);
        }
        if self.gen == 0 {
            self.gen = 1;
        }
    }

    #[inline]
    pub fn or_insert(&mut self, index: usize, value: i64) {
        if self.stamp[index] != self.gen {
            self.stamp[index] = self.gen;
            self.vals[index] = value;
            self.dirty.push(index);
        }
    }

    #[inline]
    pub fn max_insert(&mut self, index: usize, value: i64) {
        if self.stamp[index] != self.gen {
            self.stamp[index] = self.gen;
            self.vals[index] = value;
            self.dirty.push(index);
        } else if value > self.vals[index] {
            self.vals[index] = value;
        }
    }

    #[inline]
    pub fn pop(&mut self) -> Option<(usize, i64)> {
        let index = self.dirty.pop()?;
        let value = self.vals[index];
        if self.dirty.is_empty() {
            self.gen = self.gen.wrapping_add(1);
            if self.gen == 0 {
                self.stamp.fill(0);
                self.gen = 1;
            }
        }
        Some((index, value))
    }
}

pub(crate) struct Spread {
    first: usize,
    end: usize,
    cursor: usize,
    stage: IntrinsicStage,
    flexible: bool,
    group: usize,
    space: i64,
    affected: usize,
    factor_sum: i128,
    weight: i128,
    next_weight: i128,
    prefix: i128,
    distributed: i64,
    applied: i64,
    targets: Targets,
    phase: SpreadPhase,
}

enum SpreadPhase {
    Scan,
    Prepare,
    Distribute,
}

impl Spread {
    pub fn new(
        range: Range<usize>,
        stage: IntrinsicStage,
        target: LayoutUnit,
        gap: LayoutUnit,
        flexible: bool,
        group: usize,
    ) -> Self {
        let space =
            i64::from(target.raw()) - i64::from(gap.raw()) * range.len().saturating_sub(1) as i64;
        Self {
            first: range.start,
            end: range.end,
            cursor: 0,
            stage,
            flexible,
            group,
            space,
            affected: 0,
            factor_sum: 0,
            weight: 0,
            next_weight: 0,
            prefix: 0,
            distributed: 0,
            applied: 0,
            targets: Targets::Affected,
            phase: SpreadPhase::Scan,
        }
    }

    // Each scan or allocation touches one track. Planned increases are committed
    // only after every item in this span group has proposed its increase.
    pub fn step(
        &mut self,
        tracks: &[Track],
        planned: &mut PlannedTracks,
        #[cfg(debug_assertions)] budget: &mut Budget,
    ) -> bool {
        if self.space <= 0 && (self.stage.grows_base() || !matches!(self.phase, SpreadPhase::Scan))
        {
            return true;
        }
        if self.first + self.cursor == self.end {
            return self.finish_round();
        }
        match self.phase {
            SpreadPhase::Scan => {
                let index = self.first + self.cursor;
                let track = &tracks[index];
                self.scan(track, &mut planned.entries);
                if !self.stage.grows_base() {
                    // Every track the growth-limit scan visits is counted,
                    // affected or not.
                    #[cfg(debug_assertions)]
                    {
                        budget.layout_work.grid_limit_tracks += 1;
                    }
                    if planned.entries[self.cursor].affected && track.limit.is_none() {
                        planned.or_insert(index, i64::from(track.base.raw()));
                    }
                }
            }
            SpreadPhase::Prepare => self.prepare(&mut planned.entries),
            SpreadPhase::Distribute => self.distribute(planned),
        }
        self.cursor += 1;
        false
    }

    fn scan(&mut self, track: &Track, entries: &mut Vec<SpreadEntry>) {
        let size = self.stage.size(track);
        self.space -= i64::from(size.raw());
        let spanning = self.end - self.first > 1;
        let affected = self
            .stage
            .affected(track, self.flexible, spanning || self.flexible);
        let fit = if let Breadth::Fit(cap) = track.max {
            cap
        } else {
            LayoutUnit::MAX
        };
        let limit = track.limit.unwrap_or(LayoutUnit::MAX);
        let cap = if self.stage.grows_base() {
            limit
        } else if spanning && track.growing_limit_group as usize != self.group {
            limit.min(fit)
        } else {
            fit
        };
        let beyond = if self.stage.grows_base() {
            LayoutUnit::MAX
        } else {
            fit
        };
        let weight = if self.flexible { track.weight() } else { 1 };
        if affected {
            self.affected += 1;
            self.factor_sum += weight;
        }
        entries.push(SpreadEntry {
            size,
            cap,
            beyond,
            weight,
            room: 0,
            increase: 0,
            affected,
            preferred: self.stage.preferred(track.max),
        });
    }

    fn prepare(&mut self, entries: &mut [SpreadEntry]) {
        let entry = &mut entries[self.cursor];
        let cap = match self.targets {
            Targets::Affected if entry.affected => entry.cap,
            Targets::Preferred if entry.affected && entry.preferred => entry.beyond,
            Targets::Beyond if entry.affected => entry.beyond,
            _ => LayoutUnit::ZERO,
        };
        entry.room = (i64::from(cap.raw()) - i64::from(entry.size.raw()) - entry.increase).max(0);
        if entry.room > 0 {
            self.next_weight += self.weight_for(entry.weight);
        }
    }

    fn weight_for(&self, weight: i128) -> i128 {
        if self.flexible && self.factor_sum < ONE_FR {
            weight * self.affected as i128 + ONE_FR - self.factor_sum
        } else {
            weight
        }
    }

    fn distribute(&mut self, planned: &mut PlannedTracks) {
        let entry = &mut planned.entries[self.cursor];
        let weight = self.weight_for(entry.weight);
        if entry.room == 0 || weight == 0 {
            return;
        }
        self.prefix += weight;
        let end = share(self.space, self.prefix, self.weight);
        let increase = (end - self.distributed).min(entry.room);
        self.distributed = end;
        entry.room -= increase;
        entry.increase += increase;
        self.applied += increase;
        if entry.room > 0 {
            self.next_weight += weight;
        }
        if increase > 0 {
            let proposed = i64::from(entry.size.raw()) + entry.increase;
            planned.max_insert(self.first + self.cursor, proposed);
        }
    }

    fn finish_round(&mut self) -> bool {
        self.space -= core::mem::take(&mut self.applied);
        if self.space <= 0 || self.affected == 0 {
            return true;
        }
        self.cursor = 0;
        self.prefix = 0;
        self.distributed = 0;
        self.weight = core::mem::take(&mut self.next_weight);
        if matches!(self.phase, SpreadPhase::Scan) {
            self.phase = SpreadPhase::Prepare;
        } else if self.weight > 0 {
            self.phase = SpreadPhase::Distribute;
        } else if let Some(targets) = self.targets.next() {
            self.targets = targets;
            self.phase = SpreadPhase::Prepare;
        } else {
            return true;
        }
        false
    }
}
