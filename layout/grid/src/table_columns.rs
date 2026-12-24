//! The widths of a table's columns, from the sizes of its cells (CSS Tables 3 §3.8–3.9,
//! LLP 1186.000 S12.2).
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::tracks::Track;
use core::ops::Range;
use exact_layout::*;

/// A share of the table's width, in parts of `WHOLE`. Parts of a sum of percentages add up
/// exactly, which tells whether they leave any width.
pub(crate) type Share = i64;
pub(crate) const WHOLE: Share = 100_000_000;

/// The width of a table whose percentages leave no room for its other columns, in raw units.
const UNBOUNDED: i64 = 1_000_000 * 64;

pub(crate) struct CellWidths {
    min: i64,
    max: i64,
    share: Option<Share>,
    /// Whether the cell has a width that is not a percentage.
    sized: bool,
}

impl CellWidths {
    /// Border-box widths from `content`, that of the cell's contents.
    pub fn new(
        style: &BoxStyle,
        content: MinMaxSizes,
        edges: LayoutUnit,
        calc: &CalcTable,
    ) -> Result<Self, UnitDiagnostic> {
        let border = |v| style.specified_border_size(v, 0, edges);
        let size = resolve_length(style.size[0], None, calc)?.map(border);
        let least = resolve_minimum(style.min_size[0], None, calc)?.map_or(edges, border);
        let cap = resolve_length(style.max_size[0], None, calc)?.map_or(LayoutUnit::MAX, border);
        let min = content.min_content.min(cap).max(least);
        let max = size.unwrap_or(content.max_content).min(cap).max(min);
        let most = share(style.max_size[0], calc).unwrap_or(WHOLE);
        Ok(Self {
            min: min.raw().into(),
            max: max.raw().into(),
            share: share(style.size[0], calc).map(|s| s.min(most)),
            sized: size.is_some(),
        })
    }
}

/// The share a percentage stands for.
pub(crate) fn share(size: LengthValue, calc: &CalcTable) -> Option<Share> {
    let percent = size.is_percentage().then(|| size.sum(calc)).flatten()?;
    let fraction = percent.percent.fraction() + percent.fraction;
    Some((fraction.clamp(0., 1.) * WHOLE as f64 + 0.5) as Share)
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Percentage,
    Sized,
    Automatic,
}

#[derive(Clone, Copy, Default)]
struct Column {
    min: i64,
    max: i64,
    share: Option<Share>,
    sized: bool,
    /// A column that no cell starts in merges into the one before it.
    starts: bool,
}

impl Column {
    fn class(&self) -> Class {
        match self.share {
            Some(_) => Class::Percentage,
            None if self.sized => Class::Sized,
            None => Class::Automatic,
        }
    }
}

#[derive(Default)]
pub(crate) struct TableColumns {
    columns: Vec<Column>,
    /// Cells over several columns.
    wide: Vec<(Range<usize>, CellWidths)>,
    /// The first of `wide` still to apply. None have been before they are sorted.
    next: Option<usize>,
    /// The least width of all columns, from the captions.
    floor: LayoutUnit,
    /// Whether the percentages can widen the table.
    shares: bool,
}

impl TableColumns {
    pub fn new(count: usize, shares: bool) -> Self {
        Self {
            columns: vec![Column::default(); count],
            shares,
            ..Self::default()
        }
    }

    pub fn caption(&mut self, min: LayoutUnit) {
        // A caption alone spans one implicit track. No cell starts it.
        if let [only] = self.columns.as_mut_slice() {
            only.starts = true;
        }
        self.floor = self.floor.max(min);
    }

    pub fn cell(&mut self, range: Range<usize>, cell: CellWidths) {
        let column = &mut self.columns[range.start];
        column.starts = true;
        if range.len() > 1 {
            self.wide.push((range, cell));
            return;
        }
        column.min = column.min.max(cell.min);
        // A sized cell speaks for its column over the cells that are not.
        if cell.sized && !column.sized {
            column.max = cell.max;
        } else if cell.sized == column.sized {
            column.max = column.max.max(cell.max);
        }
        column.sized |= cell.sized;
        column.max = column.max.max(column.min);
        column.share = column.share.max(cell.share);
    }

    /// Apply the next wide cell, narrow spans first. After the last, size the tracks for
    /// `basis`, or for the columns' own least or preferred width, and return true.
    pub fn step(
        &mut self,
        gap: LayoutUnit,
        basis: Option<LayoutUnit>,
        min_content: bool,
        tracks: &mut [Track],
    ) -> bool {
        let gap = i64::from(gap.raw());
        let next = self.next.unwrap_or_else(|| {
            self.wide
                .sort_by_key(|(range, _)| (range.len(), range.start));
            0
        });
        self.next = Some(next + 1);
        if let Some((range, cell)) = self.wide.get(next) {
            spread(&mut self.columns[range.clone()], cell, gap);
            return false;
        }
        let mut left = WHOLE;
        for share in self.columns.iter_mut().filter_map(|c| c.share.as_mut()) {
            *share = (*share).min(left);
            left -= *share;
        }
        let gaps = gaps(&self.columns, gap);
        let least = self.columns.iter().map(|c| c.min).sum::<i64>();
        let width = match basis {
            Some(basis) => i64::from(basis.raw()) - gaps,
            None if min_content => 0,
            None if self.shares => preferred(&self.columns),
            None => self.columns.iter().map(|c| c.max).sum(),
        };
        let width = width.max(least).max(i64::from(self.floor.raw()) - gaps);
        let widths = fit(&self.columns, width, true);
        for ((track, column), width) in tracks.iter_mut().zip(&self.columns).zip(widths) {
            let width = LayoutSum::from_raw(width).saturate_to_unit();
            track.set_size(width);
            track.collapsed = !column.starts;
        }
        true
    }
}

fn gaps(columns: &[Column], gap: i64) -> i64 {
    let count = columns.iter().filter(|c| c.starts).count();
    gap * count.saturating_sub(1) as i64
}

/// Widen `columns` for a cell over all of them.
fn spread(columns: &mut [Column], cell: &CellWidths, gap: i64) {
    let gaps = gaps(columns, gap);
    if let Some(share) = cell.share {
        let left = share - columns.iter().filter_map(|c| c.share).sum::<Share>();
        let free = |c: &Column| c.starts && c.share.is_none();
        let total: i64 = columns.iter().filter(|c| free(c)).map(|c| c.max).sum();
        let count = columns.iter().filter(|c| free(c)).count() as i64;
        for column in columns.iter_mut().filter(|c| left > 0 && free(c)) {
            column.share = Some(if total > 0 {
                part(left, column.max, total)
            } else {
                left / count
            });
        }
    }
    let least = fit(columns, cell.min - gaps, true);
    for (column, min) in columns.iter_mut().zip(least) {
        column.min = column.min.max(min);
    }
    // Only a cell with a width can prefer more of columns that all have one.
    let fixed = columns
        .iter()
        .all(|c| !c.starts || c.class() == Class::Sized);
    if cell.sized || !fixed {
        let most = fit(columns, cell.max - gaps, cell.sized);
        for (column, max) in columns.iter_mut().zip(most) {
            column.max = column.max.max(max);
        }
    }
    for column in columns {
        column.max = column.max.max(column.min);
    }
}

pub(crate) fn part(amount: i64, weight: i64, total: i64) -> i64 {
    (i128::from(amount) * i128::from(weight) / i128::from(total)) as i64
}

/// The table's max-content width. Each percentage column needs a table in which its share
/// holds its content, and the other columns one in which the rest holds theirs.
fn preferred(columns: &[Column]) -> i64 {
    let shares: Share = columns.iter().filter_map(|c| c.share).sum();
    let (mut widest, mut rest) = (0, 0);
    for column in columns {
        match column.share {
            Some(share) if share > 0 => widest = widest.max(part(column.max, WHOLE, share)),
            Some(_) if shares < WHOLE => {}
            _ => rest += column.max,
        }
    }
    if shares > 0 && rest > 0 {
        rest = if shares < WHOLE {
            part(rest, WHOLE, WHOLE - shares)
        } else {
            UNBOUNDED
        };
    }
    let max = columns.iter().map(|c| c.max).sum::<i64>();
    widest.max(rest).max(max)
}

/// Fit `columns` to `width`. From their minimums, first the percentage columns grow to their
/// share, then the sized and then the automatic ones to their maximum. What is left goes to
/// the automatic columns or, without any, to the sized ones if `widen_sized`, or else to the
/// percentage ones.
fn fit(columns: &[Column], width: i64, widen_sized: bool) -> Vec<i64> {
    let mut widths: Vec<_> = columns.iter().map(|c| c.min).collect();
    let mut left = width - widths.iter().sum::<i64>();
    let is = |class, i: usize| columns[i].starts && columns[i].class() == class;
    for class in [Class::Percentage, Class::Sized, Class::Automatic] {
        if left <= 0 {
            return widths;
        }
        let room = |i: usize| {
            let column = &columns[i];
            let most = column.share.map_or(column.max, |s| part(width, s, WHOLE));
            is(class, i).then(|| (most - column.min).max(0))
        };
        left = fill(&mut widths, left, room);
    }
    if left > 0 {
        let has = |class| (0..columns.len()).any(|i| is(class, i));
        let class = if has(Class::Automatic) {
            Class::Automatic
        } else if has(Class::Sized) && (widen_sized || !has(Class::Percentage)) {
            Class::Sized
        } else {
            Class::Percentage
        };
        let weight = |i: usize| columns[i].share.unwrap_or(columns[i].max);
        grow(&mut widths, left, |i| is(class, i).then(|| weight(i)));
    }
    widths
}

/// Let the sizes that have room grow by up to that much, in proportion to it. Returns what
/// is left of `amount`, negative if there was not enough.
pub(crate) fn fill(sizes: &mut [i64], amount: i64, room: impl Fn(usize) -> Option<i64>) -> i64 {
    let total = (0..sizes.len()).filter_map(&room).sum();
    grow(sizes, amount.min(total), room);
    amount - total
}

/// Share `amount` among the sizes that have a weight, in proportion to it, or equally if all
/// weights are zero. The last one takes the rounding remainder.
pub(crate) fn grow(sizes: &mut [i64], amount: i64, weight: impl Fn(usize) -> Option<i64>) {
    let weights = || (0..sizes.len()).filter_map(&weight);
    let (count, total) = (weights().count(), weights().sum());
    let (mut left, mut seen) = (amount, 0);
    for (index, size) in sizes.iter_mut().enumerate() {
        let Some(weight) = weight(index) else {
            continue;
        };
        seen += 1;
        let increase = if seen == count {
            left
        } else if total != 0 {
            part(amount, weight, total)
        } else {
            amount / count as i64
        };
        *size += increase;
        left -= increase;
    }
}
