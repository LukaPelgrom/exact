//! CSS Flexbox 2 §9.7. A boundary holds the best partition of the suffix
//! starting there. A greedy pass from the end groups suffixes by minimum
//! line count. Each first break must land in the preceding group.
use super::{Balancing, U};
use alloc::{boxed::Box, vec::Vec};
use core::ops::Range;

#[derive(Default)]
struct Boundary {
    position: i64,
    cost: i128,
    end: usize,
}

struct Search {
    starts: Range<usize>,
    ends: Range<usize>,
    candidate: usize,
}

#[derive(Default)]
pub(super) struct Balance {
    boundaries: Vec<Boundary>,
    limit: i64,
    gap: i64,
    group: Range<usize>,
    start: usize,
    pending: Vec<Search>,
}

pub(crate) fn balance() -> Box<dyn Balancing> {
    Box::<Balance>::default()
}

impl Balance {
    fn search(&mut self, starts: Range<usize>, ends: Range<usize>) {
        if !starts.is_empty() {
            self.pending.push(Search {
                starts,
                candidate: ends.start,
                ends,
            });
        }
    }
}

impl Balancing for Balance {
    fn reset(&mut self, count: usize, limit: U, gap: U) {
        self.pending.clear();
        // Each split leaves at most one sibling pending and halves the range.
        self.pending.reserve_exact(count.bit_width() as usize);
        self.boundaries.clear();
        self.boundaries.reserve_exact(count + 1);
        self.boundaries.push(Boundary::default());
        self.gap = i64::from(gap.raw());
        self.limit = i64::from(limit.raw());
        self.group = count..count + 1;
        self.start = count;
    }

    fn fits_scratch(&self) -> bool {
        self.boundaries.capacity() <= super::MAX_SCRATCH_CAP + 1
    }

    fn end(&self, start: usize) -> usize {
        self.boundaries[start].end
    }

    /// Charge one prefix, one greedy extension or one possible break per step.
    fn step(&mut self, outer: &dyn Fn(usize) -> i64) -> bool {
        let remaining = |start: usize, end: usize| {
            // Prefix differences include a gap after the last item.
            let used = self.boundaries[end].position - self.boundaries[start].position - self.gap;
            self.limit - used
        };
        let n = self.boundaries.len() - 1;
        if n < self.start {
            let position = self.boundaries[n].position + outer(n).max(0) + self.gap;
            self.boundaries.push(Boundary {
                position,
                ..Default::default()
            });
        } else if let Some(search) = self.pending.last_mut() {
            let i = search.starts.start + search.starts.len() / 2;
            let j = search.candidate;
            let slack = remaining(i, j);
            if slack >= 0 || j == i + 1 {
                let cost = self.boundaries[j].cost + i128::from(slack).pow(2);
                let best = &mut self.boundaries[i];
                // A tie keeps the later break, giving the first line more items.
                if best.end == 0 || cost <= best.cost {
                    best.cost = cost;
                    best.end = j;
                }
                search.candidate += 1;
                if search.candidate < search.ends.end {
                    return false;
                }
            }
            // As the start advances, a later break can only improve relative
            // to an earlier one. The midpoint's choice bounds both halves.
            let range = self.pending.pop().unwrap();
            let end = self.end(i);
            self.search(range.starts.start..i, range.ends.start..end + 1);
            self.search(i + 1..range.starts.end, end..range.ends.end);
        } else if self.start > 0
            && (self.start == self.group.start
                // A zero limit puts even empty items on separate lines (LLP 1186.000 S5.3).
                || self.limit > 0 && remaining(self.start - 1, self.group.start) >= 0)
        {
            self.start -= 1;
        } else if self.start < self.group.start {
            let group = self.start..self.group.start;
            self.search(group.clone(), self.group.clone());
            self.group = group;
        } else {
            return true;
        }
        false
    }
}
