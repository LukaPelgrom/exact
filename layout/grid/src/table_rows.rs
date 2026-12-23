//! The heights of a table's rows, from its cells, rows and row groups (CSS Tables 3 §3.10,
//! LLP 1186.000 S12.3).
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::table_columns::{fill, grow, part, share, Share, WHOLE};
use crate::tracks::{unit, Track};
use alloc::collections::BTreeMap;
use core::ops::Range;
use exact_layout::*;

#[derive(Clone, Copy, Default)]
struct Row {
    share: Option<Share>,
    /// Whether the row or a cell in it has a height that is not a percentage.
    sized: bool,
    /// Whether a cell over several rows starts here.
    starts_wide: bool,
    caption: bool,
}

struct Group {
    rows: Range<usize>,
    part: BoxPart,
    share: Option<Share>,
    sized: bool,
    height: i64,
}

#[derive(Default)]
pub(crate) struct TableRows {
    rows: Vec<Row>,
    heights: Vec<i64>,
    groups: Vec<Group>,
    /// Cells over several rows and their heights.
    wide: Vec<(Range<usize>, i64)>,
    /// The first of `wide` still to apply. None have been before they are sorted.
    next: Option<usize>,
    /// The heights of the cells before they fill their rows, in a table with a height.
    pub contents: BTreeMap<NodeKey, LayoutUnit>,
    /// Whether the captions are part of the height to share out.
    captions_inside: bool,
}

impl TableRows {
    pub fn new(count: usize, captions_inside: bool) -> Self {
        Self {
            captions_inside,
            rows: vec![Row::default(); count],
            heights: vec![0; count],
            ..Self::default()
        }
    }

    /// Read what the item over `range` says about its rows. A row group has no contents of
    /// its own to `add`, and returns false.
    pub fn read(
        &mut self,
        range: Range<usize>,
        style: &BoxStyle,
        calc: &CalcTable,
    ) -> Result<bool, UnitDiagnostic> {
        // `set_part_sizes` makes a height a minimum.
        let height = resolve_length(style.min_size[1], None, calc)?;
        let share = share(style.min_size[1], calc);
        if let Some(part @ (BoxPart::TableHead | BoxPart::TableBody | BoxPart::TableFoot)) =
            style.part
        {
            self.groups.push(Group {
                rows: range,
                part,
                share,
                sized: height.is_some(),
                height: height.map_or(0, |h| h.raw().into()),
            });
            return Ok(false);
        }
        let row = &mut self.rows[range.start];
        row.caption |= style.part == Some(BoxPart::TableCaption);
        if range.len() == 1 {
            row.sized |= height.is_some();
            row.share = row.share.max(share);
        } else {
            row.starts_wide = true;
        }
        Ok(true)
    }

    pub fn add(&mut self, range: Range<usize>, height: LayoutUnit) {
        let height = height.raw().into();
        if range.len() == 1 {
            let row = &mut self.heights[range.start];
            // A caption shorter than the spacing it covers has less than no height left.
            if self.rows[range.start].caption || *row < height {
                *row = height;
            }
        } else {
            self.wide.push((range, height));
        }
    }

    /// Apply the next cell over several rows, short spans first. After the last, share out
    /// `basis`, size the tracks and return true.
    pub fn step(&mut self, gap: LayoutUnit, basis: LayoutUnit, tracks: &mut [Track]) -> bool {
        let gap = i64::from(gap.raw());
        let next = self.next.unwrap_or_else(|| {
            self.wide
                .sort_by_key(|(range, _)| (range.len(), range.start));
            self.measure_groups(gap);
            0
        });
        self.next = Some(next + 1);
        if let Some((range, height)) = self.wide.get(next).cloned() {
            self.widen(range, height, gap);
            return false;
        }
        for index in 0..self.groups.len() {
            self.fill_group(index, gap);
        }
        self.stretch_groups(i64::from(basis.raw()), gap);
        for index in 0..self.groups.len() {
            self.fill_group(index, gap);
        }
        for (track, height) in tracks.iter_mut().zip(&self.heights) {
            track.set_size(unit(*height));
        }
        true
    }

    /// Rows outside any group share one with their neighbours. A group is as high as its
    /// rows or its own height, without what cells over several rows need.
    fn measure_groups(&mut self, gap: i64) {
        self.groups.sort_by_key(|group| group.rows.start);
        let mut row = 0;
        let mut loose = Vec::new();
        let ends = self.groups.iter().map(|group| group.rows.clone());
        for rows in ends.chain([self.rows.len()..self.rows.len()]) {
            let between = (row..rows.start).filter(|&row| !self.rows[row].caption);
            if let Some(first) = between.clone().next() {
                loose.push(Group {
                    rows: first..first + between.count(),
                    part: BoxPart::TableBody,
                    share: None,
                    sized: false,
                    height: 0,
                });
            }
            row = rows.end;
        }
        self.groups.append(&mut loose);
        self.groups.sort_by_key(|group| group.rows.start);
        for group in &mut self.groups {
            let content = height(&self.heights[group.rows.clone()], gap);
            group.height = group.height.max(content);
        }
    }

    /// Make room for a cell over `range`. Rows in which another such cell starts take what is
    /// missing, or else those with contents and no height, or else all with contents.
    fn widen(&mut self, range: Range<usize>, needed: i64, gap: i64) {
        let rows = &self.rows[range.clone()];
        let heights = &mut self.heights[range];
        let left = needed - height(heights, gap);
        let old = heights.to_vec();
        let last = rows.len() - 1;
        choose(
            heights,
            left,
            &old,
            &[
                &|i| i > 0 && rows[i].starts_wide,
                &|i| old[i] > 0 && (rows[i].share.is_some() || !rows[i].sized),
                &|i| old[i] > 0,
                &|i| i == last,
            ],
        );
    }

    /// Share what `total` leaves among the groups: percentage groups up to their share, then
    /// bodies before the head and foot, and those without a height before the rest.
    fn stretch_groups(&mut self, mut total: i64, gap: i64) {
        if self.captions_inside {
            let captions = self.rows.iter().zip(&self.heights);
            let captions = captions.filter(|(row, _)| row.caption);
            total -= captions.map(|(_, height)| height + gap).sum::<i64>();
        }
        let groups = &self.groups;
        let mut heights: Vec<_> = groups.iter().map(|group| group.height).collect();
        let left = total - height(&heights, gap);
        if left <= 0 {
            return;
        }
        total -= height(&vec![0; groups.len()], gap);
        let wanted = |i: usize| {
            let group = &groups[i];
            let most = |share| part(total, share, WHOLE);
            group.share.map(|share| (most(share) - group.height).max(0))
        };
        let left = fill(&mut heights, left, wanted);
        // A second head or foot is a body.
        let is_body = |i: usize| match groups[i].part {
            BoxPart::TableHead => i > 0,
            BoxPart::TableFoot => i + 1 < groups.len(),
            _ => true,
        };
        let bodies = (0..groups.len()).any(is_body);
        let shared = |i: usize| is_body(i) == bodies && groups[i].share.is_none();
        let weights: Vec<_> = (0..groups.len())
            .map(|i| groups[i].share.unwrap_or(heights[i]))
            .collect();
        choose(
            &mut heights,
            left,
            &weights,
            &[&|i| shared(i) && !groups[i].sized, &shared, &|i| {
                is_body(i) == bodies
            }],
        );
        for (group, height) in self.groups.iter_mut().zip(heights) {
            group.height = height;
        }
    }

    /// Fill a group with its rows: percentage rows up to their share, then those without a
    /// height, or else all.
    fn fill_group(&mut self, group: usize, gap: i64) {
        let Group {
            rows,
            height: total,
            ..
        } = &self.groups[group];
        let heights = &mut self.heights[rows.clone()];
        let rows = &self.rows[rows.clone()];
        let left = total - height(heights, gap);
        if left <= 0 {
            return;
        }
        let mut free = WHOLE;
        let wanted = rows.iter().zip(&*heights).map(|(row, height)| {
            let share = row.share.unwrap_or(0).min(free);
            free -= share;
            (part(*total, share, WHOLE) - height).max(0)
        });
        let wanted: Vec<_> = wanted.collect();
        let left = fill(heights, left, |i| rows[i].share.map(|_| wanted[i]));
        let old = heights.to_vec();
        let automatic = |i: usize| rows[i].share.is_none() && !rows[i].sized;
        choose(
            heights,
            left,
            &old,
            &[
                &|i| automatic(i) && old[i] > 0,
                &automatic,
                &|i| old[i] > 0,
                &|_| true,
            ],
        );
    }
}

fn height(parts: &[i64], gap: i64) -> i64 {
    parts.iter().sum::<i64>() + gap * parts.len().saturating_sub(1) as i64
}

/// Share `amount` by `weights` among the first of `sets` that has a member.
fn choose(sizes: &mut [i64], amount: i64, weights: &[i64], sets: &[&dyn Fn(usize) -> bool]) {
    if amount > 0 {
        if let Some(set) = sets.iter().find(|set| (0..sizes.len()).any(set)) {
            grow(sizes, amount, |i| set(i).then(|| weights[i]));
        }
    }
}
