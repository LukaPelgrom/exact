#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{repeat::RepeatPlan, style::ContentAlign, table::TableTracks, tracks::*};
use alloc::collections::BTreeMap;
use core::ops::Range;
use exact_layout::*;

type GroupKey = (bool, usize);
type Group = Vec<(Range<usize>, Contribution)>;

#[derive(Default)]
enum Phase {
    #[default]
    Initialize,
    Collect,
    BaselineContributions,
    BeginGroup,
    Intrinsic,
    Commit,
    Fit,
}

#[derive(Default)]
enum FitPhase {
    #[default]
    Summarize,
    Maximize,
    Flex,
    IntrinsicFlex,
    Expand,
    Align,
}

#[derive(Clone, Copy, Default)]
struct Fraction {
    numerator: i64,
    denominator: i128,
}

impl Fraction {
    fn new(numerator: i64, denominator: i128) -> Self {
        Self {
            numerator,
            denominator,
        }
    }

    fn include(&mut self, other: Self) {
        if i128::from(other.numerator) * self.denominator
            > i128::from(self.numerator) * other.denominator
        {
            *self = other;
        }
    }
}

struct FindFr {
    range: Range<usize>,
    index: usize,
    remaining: i64,
    weights: i128,
    fraction: Option<Fraction>,
    changed: bool,
}

impl FindFr {
    fn new(range: Range<usize>, target: i64, gaps: i64) -> Self {
        let remaining = target - gaps;
        Self {
            index: range.start,
            range,
            remaining,
            weights: 0,
            fraction: None,
            changed: false,
        }
    }

    fn add_weight(&mut self, delta: i128, definite: bool) {
        self.weights = if definite {
            add_fr_weight(self.weights, delta)
        } else {
            self.weights + delta
        };
    }

    fn step<const N: usize>(
        &mut self,
        tracks: &mut [Track],
        definite: bool,
        nonzero_flex: &mut SmallBuf<u32, N>,
    ) -> Option<Fraction> {
        if let Some(fraction) = self.fraction {
            if self.index == nonzero_flex.len() {
                if !self.changed {
                    return Some(fraction);
                }
                if self.weights == 0 || self.remaining <= 0 {
                    return Some(Fraction::new(0, ONE_FR));
                }
                self.fraction = Some(Fraction::new(self.remaining, self.weights.max(ONE_FR)));
                self.index = 0;
                self.changed = false;
                return None;
            }
            let track_index = nonzero_flex[self.index] as usize;
            self.index += 1;
            let track = &mut tracks[track_index];
            let weight = track.weight();
            let base = i64::from(track.base.raw());
            if !track.fr_frozen
                && i128::from(base) * fraction.denominator > i128::from(fraction.numerator) * weight
            {
                track.fr_frozen = true;
                self.remaining -= base;
                self.add_weight(-weight, definite);
                self.changed = true;
            }
            return None;
        }
        if self.index == self.range.end {
            if self.weights == 0 || self.remaining <= 0 {
                return Some(Fraction::new(0, ONE_FR));
            }
            let fraction = Fraction::new(self.remaining, self.weights.max(ONE_FR));
            if nonzero_flex.is_empty() {
                return Some(fraction);
            }
            self.fraction = Some(fraction);
            self.index = 0;
            self.changed = false;
            return None;
        }
        let index = self.index;
        self.index += 1;
        let track = &mut tracks[index];
        let weight = track.weight();
        let base = i64::from(track.base.raw());
        if weight != 0 {
            // Overlapping intrinsic spans start independent freeze searches.
            track.fr_frozen = false;
            self.add_weight(weight, definite);
            if base > 0 {
                nonzero_flex.push(index as u32);
            }
        } else {
            self.remaining -= base;
        }
        None
    }
}

/// The track whose baseline group an item shares: its first, or its last for last baselines.
pub(crate) fn sharing_track(span: &Range<usize>, end: bool) -> usize {
    if end {
        span.end - 1
    } else {
        span.start
    }
}

#[inline]
fn merge_single(dst: &mut Contribution, src: Contribution) {
    dst.minimum = dst.minimum.max(src.minimum);
    dst.authored_minimum = dst.authored_minimum.max(src.authored_minimum);
    dst.explicit_minimum = dst.explicit_minimum.max(src.explicit_minimum);
    dst.min_content = dst.min_content.max(src.min_content);
    dst.max_content = dst.max_content.max(src.max_content);
}

pub(crate) enum Progress {
    Refused(LayoutRefusal),
    Continue,
    Initialized,
    Collect(usize),
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContributionNeed {
    None,
    MinOnly,
    Full,
}

#[derive(Clone, Copy, Default)]
struct TrackPrefix {
    intrinsic: u32,
    full_content: u32,
    flexible: u32,
    auto_min: u32,
    unfixed_max: u32,
    fixed_max: i64,
}

const FLAG_MIN_AUTO: u8 = 1 << 0;
const FLAG_MIN_MIN_CONTENT: u8 = 1 << 1;
const FLAG_MIN_MAX_CONTENT: u8 = 1 << 2;
const FLAG_MAX_MIN_CONTENT: u8 = 1 << 3;
const FLAG_MAX_AUTO_FIT_MAX: u8 = 1 << 4;

#[derive(Default)]
pub(crate) struct AxisSizing {
    phase: Phase,
    first: i64,
    count: usize,
    pub tracks: Vec<Track>,
    track_flags: u8,
    // Resolve span bounds from their endpoints, without walking the tracks.
    counts: Vec<TrackPrefix>,
    single_nonflex: Group,
    single_flex: Group,
    span_groups: Vec<(GroupKey, Group)>,
    groups_sorted: bool,
    single_nonflex_slot: Vec<u32>,
    single_flex_slot: Vec<u32>,
    single_flex_item_slot: Vec<u32>,
    has_spanning_flex: bool,
    baselines: Vec<(Range<usize>, Contribution)>,
    baseline_groups: Vec<[LayoutUnit; 2]>,
    /// By track and edge, whether an item that sizes tracks shares a baseline there.
    pub sized_baselines: Option<Vec<[bool; 2]>>,
    group_key: GroupKey,
    group_serial: usize,
    group: Group,
    group_index: usize,
    intrinsic_stage: IntrinsicStage,
    spread: Option<Spread>,
    planned: PlannedTracks,
    index: usize,
    pub fit_range: Option<Range<i64>>,
    covered: i64,
    pub cyclic_percentages: bool,
    pub used_by_columns: bool,
    pub table: Option<Box<TableTracks>>,
    pub fit: TrackFit,
}

// The inline path borrows stack tracks. Resumable layout retains this
// same cursor between charges and owns the tracks in AxisSizing.
#[derive(Default)]
pub(crate) struct TrackFit {
    phase: FitPhase,
    flexible: bool,
    flex_items: Vec<(Range<usize>, LayoutUnit)>,
    find_fr: Option<FindFr>,
    nonzero_flex: SmallBuf<u32, 8>,
    fraction: Fraction,
    fr_remainder: FrRemainder,
    index: usize,
    base_sum: LayoutSum,
    growth_count: usize,
    next_growth_count: usize,
    auto_count: usize,
    free: i64,
    distributed: i64,
    prefix: i128,
    grown: i64,
    offset: i64,
    pub gap: LayoutUnit,
    pub basis: Option<LayoutUnit>,
    pub min: LayoutUnit,
    max: LayoutUnit,
    pub min_content: bool,
    align: ContentAlign,
    pub ratio_minimum: bool,
    pub intrinsic_bounds: [bool; 2],
    active_count: usize,
    leading_collapsed: usize,
    pub inner: LayoutUnit,
}

impl AxisSizing {
    pub fn new(
        bounds: Range<i64>,
        gap: LayoutUnit,
        basis: Option<LayoutUnit>,
        limits: [LayoutUnit; 2],
        min_content: bool,
        align: ContentAlign,
    ) -> Self {
        let count = (bounds.end - bounds.start) as usize;
        Self {
            first: bounds.start,
            count,
            tracks: Vec::with_capacity(count),
            counts: Vec::with_capacity(count + 1),
            fit: TrackFit {
                min_content,
                ..TrackFit::new(gap, basis, limits, align)
            },
            ..Default::default()
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// The axis grid lanes stack items in, which has no tracks. One area as wide as the
    /// content box stands in for them until `fit_stack`.
    pub fn stack(basis: Option<LayoutUnit>, limits: [LayoutUnit; 2], align: ContentAlign) -> Self {
        let inner = basis.unwrap_or_default();
        let mut area = Track::simple(Breadth::Auto, Breadth::Auto);
        area.base = inner;
        let content = TrackPrefix {
            intrinsic: 1,
            full_content: 1,
            auto_min: 1,
            unfixed_max: 1,
            ..Default::default()
        };
        Self {
            count: 1,
            index: 1,
            tracks: vec![area],
            counts: vec![TrackPrefix::default(), content],
            fit: TrackFit {
                phase: FitPhase::Align,
                index: 1,
                inner,
                ..TrackFit::new(LayoutUnit::ZERO, basis, limits, align)
            },
            ..Default::default()
        }
    }

    /// Fits the container to the extent of the stacked items and aligns it as one track.
    /// Chromium aligns nothing in a container whose block size is automatic, and centers
    /// the stack for `space-around` and `space-evenly` even if it overflows.
    pub fn fit_stack(&mut self, content: LayoutUnit) {
        let TrackFit {
            basis, min, max, ..
        } = self.fit;
        let align = match self.fit.align {
            _ if basis.is_none() => ContentAlign::Start,
            ContentAlign::Around | ContentAlign::Evenly => ContentAlign::Center,
            align => align,
        };
        self.fit = TrackFit {
            ratio_minimum: self.fit.ratio_minimum,
            intrinsic_bounds: self.fit.intrinsic_bounds,
            ..TrackFit::new(LayoutUnit::ZERO, basis, [min, max], align)
        };
        let fixed = Breadth::Fixed(content);
        self.tracks[0] = Track::simple(fixed, fixed);
        self.tracks[0].base = content;
        while !self.fit.step(&mut self.tracks) {}
    }

    // A definite grid can size a flexible track without measuring its
    // items. The track still excludes cyclic baselines (CSS Grid 2 §11.5).
    pub fn intrinsic_or_flexible(&self, span: &Range<usize>) -> bool {
        let start = self.counts[span.start];
        let end = self.counts[span.end];
        start.intrinsic != end.intrinsic || start.flexible != end.flexible
    }

    /// Whether an item has no automatic minimum because it spans several tracks of an axis
    /// of known size, one of them flexible (CSS Grid 2 §6.6), and none of the flexible ones,
    /// which alone it adds to, asks for its content.
    pub fn shares_flexible(&self, span: &Range<usize>) -> bool {
        let tracks = self.tracks[span.clone()].iter();
        let mut flexible = tracks
            .filter(|t| matches!(t.max, Breadth::Flex(_)))
            .peekable();
        self.fit.basis.is_some()
            && span.len() > 1
            && flexible.peek().is_some()
            && flexible.all(|t| !matches!(t.min, Breadth::MinContent | Breadth::MaxContent))
    }

    pub fn prepared_for(&self, basis: Option<LayoutUnit>) -> bool {
        self.fit.basis == basis
            && matches!(self.phase, Phase::Collect | Phase::Fit)
            && matches!(self.fit.phase, FitPhase::Summarize)
    }

    pub fn fixed_maximum(&self, span: &Range<usize>) -> Option<LayoutUnit> {
        let start = self.counts[span.start];
        let end = self.counts[span.end];
        let gaps = span.len().saturating_sub(1) as i64 * i64::from(self.fit.gap.raw());
        (start.unfixed_max == end.unfixed_max).then(|| unit(end.fixed_max - start.fixed_max + gaps))
    }

    pub fn depends_on_resolved_size(&self) -> bool {
        self.fit.basis.is_none()
            && (self.cyclic_percentages || self.counts[self.count].flexible > 0)
    }

    pub fn contribution_need(&self, span: &Range<usize>) -> ContributionNeed {
        let start = self.counts[span.start];
        let end = self.counts[span.end];
        if start.intrinsic == end.intrinsic {
            ContributionNeed::None
        } else if start.full_content == end.full_content {
            ContributionNeed::MinOnly
        } else {
            ContributionNeed::Full
        }
    }

    pub fn contribution(&mut self, span: Range<usize>, mut contribution: Contribution) {
        if let Some((end, [distance, _])) = contribution.baseline {
            if self.baseline_groups.is_empty() {
                self.baseline_groups
                    .resize(self.count, [LayoutUnit::MIN; 2]);
            }
            let shared = &mut self.baseline_groups[sharing_track(&span, end)][usize::from(end)];
            *shared = (*shared).max(distance);
            if self.contribution_need(&span) != ContributionNeed::None {
                self.baselines.push((span, contribution));
            }
            return;
        }
        if let Some(TableTracks::Rows(rows)) = self.table.as_deref_mut() {
            rows.add(span, contribution.min_content);
            return;
        }
        let start = self.counts[span.start];
        let end = self.counts[span.end];
        let flexible = start.flexible != end.flexible;
        let single = span.len() == 1;
        // CSS Grid 2 §6.6 gives an item over no automatic track no automatic minimum, and
        // limits it by the maximum of the spanned tracks and intervening gaps otherwise.
        // Authored minima still win.
        let max = if start.auto_min != end.auto_min {
            self.fixed_maximum(&span)
        } else {
            Some(LayoutUnit::ZERO)
        };
        if let Some(max) = max.filter(|_| contribution.cap_automatic_minimum) {
            contribution.minimum = contribution
                .minimum
                .min(max)
                .max(contribution.authored_minimum);
        }
        if flexible && !self.fit.min_content && self.fit.basis.is_none() {
            if single {
                if self.single_flex_item_slot.is_empty() {
                    self.single_flex_item_slot.resize(self.count, u32::MAX);
                }
                let slot = &mut self.single_flex_item_slot[span.start];
                if *slot == u32::MAX {
                    *slot = self.fit.flex_items.len() as u32;
                    self.fit
                        .flex_items
                        .push((span.clone(), contribution.max_content));
                } else {
                    let entry = &mut self.fit.flex_items[*slot as usize].1;
                    *entry = (*entry).max(contribution.max_content);
                }
            } else {
                self.fit
                    .flex_items
                    .push((span.clone(), contribution.max_content));
            }
        }
        if single && !flexible {
            if self.single_nonflex_slot.is_empty() {
                self.single_nonflex_slot.resize(self.count, u32::MAX);
            }
            let slot = &mut self.single_nonflex_slot[span.start];
            if *slot == u32::MAX {
                *slot = self.single_nonflex.len() as u32;
                self.single_nonflex.push((span, contribution));
            } else {
                merge_single(&mut self.single_nonflex[*slot as usize].1, contribution);
            }
            return;
        }
        if flexible {
            if single {
                if self.single_flex_slot.is_empty() {
                    self.single_flex_slot.resize(self.count, u32::MAX);
                }
                let slot = &mut self.single_flex_slot[span.start];
                if *slot == u32::MAX {
                    *slot = self.single_flex.len() as u32;
                    self.single_flex.push((span, contribution));
                } else {
                    merge_single(&mut self.single_flex[*slot as usize].1, contribution);
                }
                return;
            }
            self.has_spanning_flex = true;
            self.single_flex.push((span, contribution));
            return;
        }
        let key = (false, span.len());
        if let Some((_, g)) = self.span_groups.iter_mut().find(|(k, _)| *k == key) {
            if self.count > crate::MAX_GRID_TRACKS as usize {
                if let Some((_, existing)) = g.iter_mut().rev().take(4).find(|(r, _)| *r == span) {
                    merge_single(existing, contribution);
                    return;
                }
            }
            g.push((span, contribution));
        } else {
            self.span_groups.push((key, vec![(span, contribution)]));
        }
    }

    pub fn gap(&self) -> LayoutUnit {
        self.fit.gap
    }

    pub fn reviewed_basis(&self) -> Option<LayoutUnit> {
        let from_content = self.fit.basis.is_none() || self.fit.ratio_minimum;
        (self.depends_on_resolved_size() || from_content && self.used_by_columns)
            .then_some(self.fit.inner)
    }

    /// Whether the tracks change once the container's size is known. A flex factor below
    /// one takes only its share of that size (CSS Grid 2 §12.7.1).
    pub fn needs_definite_pass(&self) -> bool {
        let shrinks = |track: &Track| (1..ONE_FR).contains(&track.weight());
        self.reviewed_basis().is_some()
            && (self.cyclic_percentages
                || unit(self.fit.total()) != self.fit.inner
                || self.tracks.iter().any(shrinks))
    }

    pub fn area(&self, range: Range<usize>) -> (i64, LayoutUnit) {
        let start = self.tracks[range.start].start;
        let last = &self.tracks[range.end - 1];
        (start, unit(last.start - start + i64::from(last.base.raw())))
    }

    /// The extent of tracks for sizing the other axis again. In a container that takes its
    /// size from its content, browsers leave out the space `align-content` puts between.
    pub fn review_extent(&self, range: Range<usize>) -> LayoutUnit {
        if self.fit.basis.is_some() {
            return self.area(range).1;
        }
        let tracks = self.tracks[range].iter().filter(|t| !t.collapsed);
        let gap = i64::from(self.fit.gap.raw());
        let sum: i64 = tracks.map(|t| i64::from(t.base.raw()) + gap).sum();
        unit((sum - gap).max(0))
    }

    /// The aligned start of the first track and end of the last, in raw units. An empty
    /// axis has one line (CSS Grid 2 §7.1).
    pub fn track_span(&self) -> [i64; 2] {
        let (Some(first), Some(last)) = (self.tracks.first(), self.tracks.last()) else {
            return [self.fit.alignment().0; 2];
        };
        [first.start, last.start + i64::from(last.base.raw())]
    }

    pub fn positioned_edge(&self, line: i64, start: bool) -> Option<LayoutUnit> {
        let index = usize::try_from(line - self.first).ok()?;
        // An empty axis still has one aligned line (CSS Grid 2 §7.1).
        if index == 0 {
            return Some(unit(self.fit.alignment().0));
        }
        let previous = self.tracks.get(index - 1)?;
        let mut edge = previous.start + i64::from(previous.base.raw());
        // Across collapsed tracks, end lines stay at the previous track.
        // Interior start lines include one gutter, even after the last item.
        if start && index < self.tracks.len() && index > self.fit.leading_collapsed {
            edge += self.fit.alignment().1;
        }
        Some(unit(edge))
    }

    pub fn step(
        &mut self,
        ctx: &StepContext<'_>,
        axis: usize,
        item_count: usize,
        repeat: &RepeatPlan,
        coverage: Option<&BTreeMap<i64, i64>>,
        #[cfg(debug_assertions)] budget: &mut Budget,
    ) -> Progress {
        match self.phase {
            Phase::Initialize => {
                if self.counts.is_empty() {
                    self.counts.push(TrackPrefix::default());
                }
                if self.index == self.count {
                    self.index = 0;
                    self.fit.flexible = self.counts[self.count].flexible > 0;
                    self.phase = if self.counts[self.count].intrinsic == 0 {
                        Phase::Fit
                    } else {
                        Phase::Collect
                    };
                    return Progress::Initialized;
                }
                let style = ctx.tree.style(ctx.node);
                let shared = [&style.grid.columns, &style.grid.rows][axis];
                let index = self.first + self.index as i64;
                if let Some(coverage) = coverage {
                    self.covered += coverage.get(&index).copied().unwrap_or_default();
                }
                let explicit = repeat.track(
                    index,
                    shared,
                    style.grid_container.auto_repeat[axis].as_ref(),
                );
                let track = Track::new(
                    index,
                    (repeat.count(shared.len()), explicit),
                    &style.grid_container.auto_tracks[axis],
                    self.fit.basis,
                    ctx.tree.calc_table(),
                );
                let (mut track, mut cyclic_percentage) = match track {
                    Ok(track) => track,
                    Err(error) => return Progress::Refused(LayoutRefusal::InvalidLength(error)),
                };
                if self.covered == 0 && self.fit_range.as_ref().is_some_and(|r| r.contains(&index))
                {
                    track = Track::collapsed();
                    cyclic_percentage = false;
                }
                self.cyclic_percentages |= cyclic_percentage;
                let mut prefix = self.counts[self.index];
                let no_content = matches!(track.min, Breadth::Fixed(_))
                    && (matches!(track.max, Breadth::Fixed(_))
                        || (self.fit.basis.is_some() && matches!(track.max, Breadth::Flex(_))));
                let min_only = self.fit.basis.is_some()
                    && track.min == Breadth::Auto
                    && matches!(track.max, Breadth::Fixed(_) | Breadth::Flex(_));
                prefix.intrinsic += u32::from(!no_content);
                prefix.full_content += u32::from(!no_content && !min_only);
                prefix.flexible += u32::from(matches!(track.max, Breadth::Flex(_)));
                if let Breadth::Fixed(_) = track.max {
                    prefix.fixed_max += i64::from(track.limit().raw());
                } else {
                    prefix.unfixed_max += 1;
                }
                match track.min {
                    Breadth::Auto => {
                        prefix.auto_min += 1;
                        self.track_flags |= FLAG_MIN_AUTO;
                    }
                    Breadth::MinContent => self.track_flags |= FLAG_MIN_MIN_CONTENT,
                    Breadth::MaxContent => self.track_flags |= FLAG_MIN_MAX_CONTENT,
                    _ => {}
                }
                match track.max {
                    Breadth::MinContent => self.track_flags |= FLAG_MAX_MIN_CONTENT,
                    Breadth::Auto | Breadth::MaxContent | Breadth::Fit(_) => {
                        self.track_flags |= FLAG_MAX_AUTO_FIT_MAX;
                    }
                    _ => {}
                }
                self.counts.push(prefix);
                self.tracks.push(track);
                self.index += 1;
            }
            Phase::Collect => {
                if self.index < item_count {
                    let index = self.index;
                    self.index += 1;
                    return Progress::Collect(index);
                }
                self.phase = Phase::BaselineContributions;
            }
            Phase::BaselineContributions => {
                if let Some((span, mut item)) = self.baselines.pop() {
                    // CSS Grid 2 §12.5 applies the baseline adjustment before
                    // capping a content-based automatic minimum.
                    let (end, [min_distance, max_distance]) = item.baseline.take().unwrap();
                    let shared = self.baseline_groups[sharing_track(&span, end)][usize::from(end)];
                    let shim = shared - min_distance;
                    if item.specified_size || item.cap_automatic_minimum {
                        item.minimum = item.minimum + shim;
                        item.authored_minimum = item.authored_minimum + shim;
                        item.explicit_minimum = item.explicit_minimum + shim;
                    }
                    item.min_content = item.min_content + shim;
                    item.max_content = item.max_content + (shared - max_distance);
                    self.contribution(span, item);
                } else {
                    self.phase = Phase::BeginGroup;
                }
            }
            Phase::BeginGroup if self.table.is_some() => {
                if self
                    .table
                    .as_mut()
                    .unwrap()
                    .step(&self.fit, &mut self.tracks)
                {
                    self.index = 0;
                    self.phase = Phase::Fit;
                }
            }
            Phase::BeginGroup => {
                if !self.groups_sorted {
                    self.groups_sorted = true;
                    if self.span_groups.len() > 1 {
                        self.span_groups.sort_unstable_by(|a, b| b.0.cmp(&a.0));
                    }
                }
                let next = if !self.single_nonflex.is_empty() {
                    Some(((false, 1), core::mem::take(&mut self.single_nonflex)))
                } else if let Some(entry) = self.span_groups.pop() {
                    Some(entry)
                } else if !self.single_flex.is_empty() {
                    Some(((true, 0), core::mem::take(&mut self.single_flex)))
                } else {
                    None
                };
                if let Some((key, group)) = next {
                    self.group_key = key;
                    self.group_serial += 1;
                    self.group = group;
                    self.group_index = 0;
                    self.intrinsic_stage = IntrinsicStage::Minimum;
                    self.advance_to_active_stage();
                } else {
                    self.index = 0;
                    self.phase = Phase::Fit;
                }
            }
            Phase::Intrinsic => {
                if let Some(spread) = &mut self.spread {
                    self.planned.ensure_len(self.count);
                    if spread.step(
                        &self.tracks,
                        &mut self.planned,
                        #[cfg(debug_assertions)]
                        budget,
                    ) {
                        self.spread = None;
                    }
                } else if let Some((range, c)) = self.group.get(self.group_index) {
                    self.group_index += 1;
                    let flexible = self.group_key.0;
                    let spanning = range.len() > 1;
                    let target = self.intrinsic_stage.value(*c, spanning, flexible);
                    if !spanning && !(flexible && self.has_spanning_flex) {
                        let index = range.start;
                        if self.intrinsic_stage.grows_base() {
                            self.intrinsic_stage.apply_single_track_base(
                                &mut self.tracks[index],
                                target,
                                flexible,
                            );
                        } else if let Some(limit) = self.intrinsic_stage.single_track_limit(
                            &self.tracks[index],
                            target,
                            flexible,
                        ) {
                            #[cfg(debug_assertions)]
                            {
                                budget.layout_work.grid_limit_tracks += 1;
                            }
                            self.intrinsic_stage.apply(
                                &mut self.tracks[index],
                                limit,
                                self.group_serial,
                            );
                        }
                        return Progress::Continue;
                    }
                    if target > LayoutUnit::ZERO
                        || (!flexible && !self.intrinsic_stage.grows_base())
                    {
                        self.planned.clear_entries();
                        self.spread = Some(Spread::new(
                            range.clone(),
                            self.intrinsic_stage,
                            target,
                            self.fit.gap,
                            flexible,
                            self.group_serial,
                        ));
                    }
                } else if self.planned.is_empty() {
                    self.next_intrinsic_stage();
                } else {
                    self.phase = Phase::Commit;
                }
            }
            Phase::Commit => {
                if let Some((index, increase)) = self.planned.pop() {
                    self.intrinsic_stage.apply(
                        &mut self.tracks[index],
                        increase,
                        self.group_serial,
                    );
                } else {
                    self.next_intrinsic_stage();
                }
            }
            Phase::Fit => {
                if self.fit.step(&mut self.tracks) {
                    return Progress::Done;
                }
            }
        }
        Progress::Continue
    }

    fn stage_has_work(&self, stage: IntrinsicStage) -> bool {
        let (flexible, span_len) = self.group_key;
        let may_span = span_len > 1 || flexible;
        let f = self.track_flags;
        match stage {
            IntrinsicStage::Minimum => {
                (f & FLAG_MIN_AUTO) != 0
                    || (may_span && (f & (FLAG_MIN_MIN_CONTENT | FLAG_MIN_MAX_CONTENT)) != 0)
            }
            IntrinsicStage::MinContent => (f & (FLAG_MIN_MIN_CONTENT | FLAG_MIN_MAX_CONTENT)) != 0,
            IntrinsicStage::MaxContent => (f & FLAG_MIN_MAX_CONTENT) != 0,
            IntrinsicStage::MinLimit => {
                !flexible
                    && ((f & FLAG_MAX_MIN_CONTENT) != 0
                        || (span_len > 1 && (f & FLAG_MAX_AUTO_FIT_MAX) != 0))
            }
            IntrinsicStage::MaxLimit => !flexible && (f & FLAG_MAX_AUTO_FIT_MAX) != 0,
        }
    }

    fn advance_to_active_stage(&mut self) {
        while !self.stage_has_work(self.intrinsic_stage) {
            if let Some(next) = self.intrinsic_stage.next() {
                self.intrinsic_stage = next;
            } else {
                self.phase = Phase::BeginGroup;
                return;
            }
        }
        self.group_index = 0;
        self.phase = Phase::Intrinsic;
    }

    fn next_intrinsic_stage(&mut self) {
        if let Some(stage) = self.intrinsic_stage.next() {
            self.intrinsic_stage = stage;
            self.advance_to_active_stage();
        } else {
            self.phase = Phase::BeginGroup;
        }
    }
}

impl TrackFit {
    fn new(
        gap: LayoutUnit,
        basis: Option<LayoutUnit>,
        [min, max]: [LayoutUnit; 2],
        align: ContentAlign,
    ) -> Self {
        Self {
            gap,
            basis,
            min,
            max,
            align,
            fraction: Fraction::new(0, ONE_FR),
            ..Default::default()
        }
    }

    fn gap_sum(&self) -> i64 {
        i64::from(self.gap.raw()) * self.active_count.saturating_sub(1) as i64
    }

    pub fn total(&self) -> i64 {
        self.base_sum.raw() + self.gap_sum()
    }

    fn step(&mut self, tracks: &mut [Track]) -> bool {
        match self.phase {
            FitPhase::Summarize => self.summarize(tracks),
            FitPhase::Maximize => self.maximize(tracks),
            FitPhase::Flex => self.flex(tracks),
            FitPhase::IntrinsicFlex => self.intrinsic_flex(tracks),
            FitPhase::Expand => self.expand(tracks),
            FitPhase::Align if self.index == tracks.len() => return true,
            FitPhase::Align => self.position(tracks),
        }
        false
    }

    fn summarize(&mut self, tracks: &mut [Track]) {
        if let Some(t) = tracks.get_mut(self.index) {
            if self.basis.is_none() && !self.min_content {
                t.base = t.limit();
            }
            self.active_count += usize::from(!t.collapsed);
            self.leading_collapsed += usize::from(self.active_count == 0);
            self.base_sum = self.base_sum.add_unit(t.base);
            self.growth_count += usize::from(t.limit() > t.base);
            self.auto_count += usize::from(t.max == Breadth::Auto);
            if t.weight() > 0 {
                // Only the full sizing pass collects intrinsic flex contributions.
                self.flexible |= self.basis.is_some();
                self.fraction.include(Fraction::new(
                    i64::from(t.base.raw()),
                    t.weight().max(ONE_FR),
                ));
            }
            self.index += 1;
            return;
        }
        self.free = self
            .basis
            .map_or(0, |basis| (i64::from(basis.raw()) - self.total()).max(0));
        self.index = 0;
        self.phase = FitPhase::Maximize;
    }

    fn maximize(&mut self, tracks: &mut [Track]) {
        if self.free == 0 || self.growth_count == 0 {
            if !self.flexible {
                self.index = tracks.len();
                self.phase = FitPhase::Expand;
                return;
            }
            self.index = 0;
            if let Some(basis) = self.basis {
                self.nonzero_flex.clear();
                self.find_fr = Some(FindFr::new(
                    0..tracks.len(),
                    i64::from(basis.raw()),
                    self.gap_sum(),
                ));
                self.phase = FitPhase::Flex;
            } else if self.min_content {
                self.fraction = Fraction::new(0, ONE_FR);
                self.phase = FitPhase::Expand;
            } else {
                self.phase = FitPhase::IntrinsicFlex;
            }
            return;
        }
        if self.index == tracks.len() {
            self.free -= self.grown;
            self.grown = 0;
            self.prefix = 0;
            self.distributed = 0;
            self.index = 0;
            self.growth_count = core::mem::take(&mut self.next_growth_count);
            return;
        }
        let t = &mut tracks[self.index];
        self.index += 1;
        let room = t.limit() - t.base;
        if room > LayoutUnit::ZERO {
            self.prefix += 1;
            let end = share(self.free, self.prefix, self.growth_count as i128);
            let increase = unit(end - self.distributed).min(room);
            self.distributed = end;
            t.base = t.base + increase;
            self.base_sum = self.base_sum.add_unit(increase);
            self.grown += i64::from(increase.raw());
            self.next_growth_count += usize::from(t.limit() > t.base);
        }
    }

    fn flex(&mut self, tracks: &mut [Track]) {
        let search = self.find_fr.as_mut().unwrap();
        if let Some(fraction) = search.step(tracks, true, &mut self.nonzero_flex) {
            self.find_fr = None;
            self.fraction = fraction;
            self.phase = FitPhase::Expand;
        }
    }

    fn intrinsic_flex(&mut self, tracks: &mut [Track]) {
        if let Some(search) = &mut self.find_fr {
            if let Some(fraction) = search.step(tracks, false, &mut self.nonzero_flex) {
                self.fraction.include(fraction);
                self.find_fr = None;
            }
        } else if let Some((span, target)) = self.flex_items.pop() {
            let gaps = i64::from(self.gap.raw()) * span.len().saturating_sub(1) as i64;
            self.nonzero_flex.clear();
            self.find_fr = Some(FindFr::new(span, i64::from(target.raw()), gaps));
        } else {
            self.phase = FitPhase::Expand;
        }
    }

    fn expand(&mut self, tracks: &mut [Track]) {
        if let Some(t) = tracks.get_mut(self.index) {
            let weight = t.weight();
            let fraction = self.fraction;
            if weight > 0 {
                let base = self.fr_remainder.expand(
                    fraction.numerator,
                    fraction.denominator,
                    weight,
                    t.base,
                );
                self.base_sum = self.base_sum.add_unit(base - t.base);
                t.base = base;
            }
            self.index += 1;
            return;
        }
        let used = unit(self.total());
        let preferred = self.basis.unwrap_or(used);
        // An automatic track absorbs the remaining space during alignment.
        // Its stretched extent already includes the preferred block size.
        let stretch = self.align == ContentAlign::Stretch && self.auto_count > 0;
        if self.basis.is_none() && self.intrinsic_bounds[0] {
            self.min = self.min.max(used);
        }
        self.inner = if self.ratio_minimum {
            preferred.max(used)
        } else {
            preferred
        }
        .min(self.max)
        .max(self.min);
        self.free = i64::from(self.inner.raw()) - self.total();
        if self.intrinsic_bounds != [false; 2] {
            self.apply_keyword_limits(stretch);
        }
        self.index = 0;
        self.offset = 0;
        self.prefix = 0;
        self.distributed = 0;
        self.phase = FitPhase::Align;
    }

    /// Chromium aligns the tracks in a definite height before its keyword limits apply. The
    /// content height these refer to then includes the space put between the tracks.
    #[cold]
    fn apply_keyword_limits(&mut self, stretch: bool) {
        let between = self.alignment().1 - i64::from(self.gap.raw());
        let gutters = (self.active_count as i64 - 1).max(0);
        let content = unit(self.total() + between * gutters);
        if self.intrinsic_bounds[1] && !stretch {
            self.inner = self.inner.min(content).max(self.min);
        }
        if self.intrinsic_bounds[0] {
            self.inner = self.inner.max(content);
        }
    }

    // Quantize the alignment share once per gutter (CSS Grid 2 §11.1).
    fn alignment(&self) -> (i64, i64) {
        let count = self.active_count as i64;
        let positive = self.free.max(0);
        let (start, extra) = match self.align {
            ContentAlign::End => (self.free, 0),
            ContentAlign::Center => (self.free / 2, 0),
            ContentAlign::Between if count > 1 => (0, positive / (count - 1)),
            ContentAlign::Around if count > 0 => (positive / (2 * count), positive / count),
            ContentAlign::Around => (positive / 2, 0),
            ContentAlign::Evenly => (positive / (count + 1), positive / (count + 1)),
            _ => (0, 0),
        };
        (start, i64::from(self.gap.raw()) + extra)
    }

    fn position(&mut self, tracks: &mut [Track]) {
        let (start, gutter) = self.alignment();
        let track = &mut tracks[self.index];
        if !track.collapsed && self.index > self.leading_collapsed {
            self.offset += gutter;
        }
        track.start = self.offset + start;
        let positive = self.free.max(0);
        if self.align == ContentAlign::Stretch && track.max == Breadth::Auto && positive > 0 {
            let remaining = (self.auto_count as i128 - self.prefix) as i64;
            let increase = (positive - self.distributed) / remaining;
            track.base = track.base + unit(increase);
            self.distributed += increase;
            self.prefix += 1;
        }
        self.offset += i64::from(track.base.raw());
        self.index += 1;
    }
}

pub(crate) fn finalize_simple_tracks(
    tracks: &mut [Track],
    gap: LayoutUnit,
    geometry: &crate::geometry::BoxGeometry,
    axis: usize,
) -> LayoutUnit {
    if let [t] = tracks {
        if !t.collapsed && t.weight() == 0 {
            let basis = geometry.basis[axis];
            if basis.is_none() {
                t.base = t.limit();
            } else if let Some(b) = basis {
                let free = (i64::from(b.raw()) - i64::from(t.base.raw())).max(0);
                let room = t.limit() - t.base;
                if free > 0 && room > LayoutUnit::ZERO {
                    t.base = t.base + unit(free).min(room);
                }
            }
            let [min, max] = geometry.limits[axis];
            let inner = basis.unwrap_or(t.base).min(max).max(min);
            let free = i64::from(inner.raw()) - i64::from(t.base.raw());
            let positive = free.max(0);
            t.start = match geometry.align[axis] {
                ContentAlign::End => free,
                ContentAlign::Center => free / 2,
                ContentAlign::Around | ContentAlign::Evenly => positive / 2,
                _ => 0,
            };
            if geometry.align[axis] == ContentAlign::Stretch
                && t.max == Breadth::Auto
                && positive > 0
            {
                t.base = t.base + unit(positive);
            }
            return inner;
        }
    }
    let mut fit = TrackFit::new(
        gap,
        geometry.basis[axis],
        geometry.limits[axis],
        geometry.align[axis],
    );
    while !fit.step(tracks) {}
    fit.inner
}
