//! Float edges over a block interval. A zero-height float counts only
//! when the interval spans its position.
use super::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;
use exact_text::lines::Settings;

const SMALL_LIMIT: usize = 16;
/// The gaps a line tries at one height before it takes the full width there. The search for
/// them is one part of a poll, so a page of narrowing floats must not set its length.
pub(super) const LINE_GAPS: usize = 32;
const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Edges {
    left: U,
    right: U,
}
impl Edges {
    const FREE: Self = Self {
        left: U::MIN,
        right: U::MAX,
    };
    #[inline]
    fn intersect(self, b: Self) -> Self {
        Self {
            left: self.left.max(b.left),
            right: self.right.min(b.right),
        }
    }
    pub fn clipped(self, origin: U, low: U, high: U) -> (U, U) {
        let left = if self.left == U::MIN {
            low
        } else {
            low.max(self.left - origin)
        };
        let right = if self.right == U::MAX {
            high
        } else {
            high.min(self.right - origin)
        };
        (left, right)
    }
    pub fn crossed(self) -> bool {
        self.left > self.right
    }
    fn misses(self, rect: LayoutRect) -> bool {
        rect.x > self.right || rect.x + rect.width < self.left
    }
    fn narrows(self, band: Self) -> bool {
        self.left > band.left || self.right < band.right
    }
}

impl Default for Edges {
    fn default() -> Self {
        Self::FREE
    }
}

#[derive(Clone, Copy)]
struct Band {
    cover: Edges,
    subtree: Edges,
    children: [u32; 2],
}
impl Default for Band {
    fn default() -> Self {
        Self {
            cover: Edges::FREE,
            subtree: Edges::FREE,
            children: [NONE, NONE],
        }
    }
}

#[derive(Default)]
struct BandTree {
    nodes: Vec<Band>,
}
impl BandTree {
    fn insert(&mut self, top: i64, bottom: i64, edges: Edges) {
        if self.nodes.is_empty() {
            self.nodes.push(Band::default());
        }
        // Reserve a point at each coordinate for zero-height floats. A
        // query skips its starting point and stops before its ending point.
        self.insert_at(0, START, END, 2 * top, (2 * bottom).max(2 * top + 1), edges);
    }
    fn insert_at(&mut self, idx: usize, start: i64, end: i64, top: i64, bottom: i64, edges: Edges) {
        self.nodes[idx].subtree = self.nodes[idx].subtree.intersect(edges);
        if top <= start && end <= bottom {
            self.nodes[idx].cover = self.nodes[idx].cover.intersect(edges);
            return;
        }
        let mid = (start + end).div_euclid(2);
        if top < mid {
            let mut left = self.nodes[idx].children[0];
            if left == NONE {
                left = self.nodes.len() as u32;
                self.nodes.push(Band::default());
                self.nodes[idx].children[0] = left;
            }
            self.insert_at(left as usize, start, mid, top, bottom, edges);
        }
        if mid < bottom {
            let mut right = self.nodes[idx].children[1];
            if right == NONE {
                right = self.nodes.len() as u32;
                self.nodes.push(Band::default());
                self.nodes[idx].children[1] = right;
            }
            self.insert_at(right as usize, mid, end, top, bottom, edges);
        }
    }
    fn last_obstruction(
        &self,
        idx: u32,
        start: i64,
        end: i64,
        limit: i64,
        gap: Edges,
    ) -> Option<U> {
        if idx == NONE || start >= limit {
            return None;
        }
        let node = self.nodes[idx as usize];
        if !node.subtree.narrows(gap) {
            return None;
        }
        if node.cover.narrows(gap) {
            debug_assert!(end <= limit);
            // The low bit reserves a point for zero-height floats.
            return Some(U::from_raw(end.div_euclid(2) as i32));
        }
        let mid = (start + end).div_euclid(2);
        self.last_obstruction(node.children[1], mid, end, limit, gap)
            .or_else(|| self.last_obstruction(node.children[0], start, mid, limit, gap))
    }
    fn query(&self, top: i64, bottom: i64) -> Edges {
        if self.nodes.is_empty() {
            return Edges::FREE;
        }
        self.query_at(0, START, END, 2 * top + 1, 2 * bottom)
    }
    fn query_at(&self, idx: usize, start: i64, end: i64, top: i64, bottom: i64) -> Edges {
        let node = self.nodes[idx];
        if top <= start && end <= bottom {
            return node.subtree;
        }
        let mid = (start + end).div_euclid(2);
        let mut edges = node.cover;
        if top < mid && node.children[0] != NONE {
            edges =
                edges.intersect(self.query_at(node.children[0] as usize, start, mid, top, bottom));
        }
        if mid < bottom && node.children[1] != NONE {
            edges =
                edges.intersect(self.query_at(node.children[1] as usize, mid, end, top, bottom));
        }
        edges
    }
}

#[derive(Default)]
pub(super) struct Bands {
    /// Small inline buffer avoiding segment-tree allocation for <= SMALL_LIMIT exclusions.
    small: Vec<ExclusionRect>,
    tree: BandTree,
    bottoms: alloc::collections::BTreeSet<U>,
    using_tree: bool,
}
const START: i64 = 2 * i32::MIN as i64;
const END: i64 = -START;

#[inline]
fn rect_interval(e: ExclusionRect) -> Option<(i64, i64, Edges)> {
    let r = e.rect;
    let lo = i64::from(r.y.raw());
    let hi = i64::from((r.y + r.height).raw());
    if lo > hi || r.width <= Z {
        return None;
    }
    let edge = if e.side == FloatSide::Left {
        Edges {
            left: r.x + r.width,
            ..Edges::FREE
        }
    } else {
        Edges {
            right: r.x,
            ..Edges::FREE
        }
    };
    Some((lo, hi, edge))
}

/// The interval index combines floats at the same height. For a block the
/// first float to narrow a gap matters, even among equal tops. Each level
/// summarizes twice as many consecutive floats as the one below it.
#[derive(Default)]
pub(super) struct FloatStarts {
    levels: Vec<Vec<Edges>>,
    all: Edges,
}

impl FloatStarts {
    pub fn append(&mut self, rects: &[ExclusionRect]) {
        let Some(&e) = rects.last() else {
            return;
        };
        if let Some((_, _, edge)) = rect_interval(e) {
            self.all = self.all.intersect(edge);
        }
        if !rects.len().is_multiple_of(SMALL_LIMIT) {
            return;
        }
        let mut edges = rects[rects.len() - SMALL_LIMIT..]
            .iter()
            .filter_map(|&e| rect_interval(e).map(|(_, _, edge)| edge))
            .fold(Edges::FREE, Edges::intersect);
        for level in 0.. {
            if level == self.levels.len() {
                self.levels.push(Vec::new());
            }
            let groups = &mut self.levels[level];
            groups.push(edges);
            if !groups.len().is_multiple_of(2) {
                break;
            }
            edges = edges.intersect(groups[groups.len() - 2]);
        }
    }

    /// Find the longest prefix satisfying a monotone test on its inner
    /// edges. Skip aligned groups in descending size at each boundary.
    fn prefix(
        &self,
        rects: &[ExclusionRect],
        mut i: usize,
        mut band: Edges,
        accept: impl Fn(Edges) -> bool,
    ) -> (usize, Edges) {
        'search: while i < rects.len() {
            if i.is_multiple_of(SMALL_LIMIT) {
                let group = i / SMALL_LIMIT;
                let levels = self.levels.len().min(group.trailing_zeros() as usize + 1);
                for k in (0..levels).rev() {
                    if let Some(&edges) = self.levels[k].get(group >> k) {
                        let next = band.intersect(edges);
                        if accept(next) {
                            band = next;
                            i += SMALL_LIMIT << k;
                            continue 'search;
                        }
                    }
                }
            }
            if let Some((_, _, edge)) = rect_interval(rects[i]) {
                let next = band.intersect(edge);
                if !accept(next) {
                    break;
                }
                band = next;
            }
            i += 1;
        }
        (i, band)
    }

    pub fn can_narrow(&self, band: Edges) -> bool {
        self.all.narrows(band)
    }
}

/// Where one box stands among the gaps at its top.
#[derive(Default)]
pub(super) struct GapSearch {
    /// The narrowest gap left to try.
    pub min: U,
    /// The widest gap tried, while a wider one is left.
    pub tried: Option<U>,
    /// The height known before the width, once a gap has given another.
    pub own_height: Option<U>,
    /// The gap that no later float ends is left, and comes last.
    pub open_left: bool,
}

/// The floats as independent boxes and lines read them, built when one asks.
#[derive(Default)]
pub(super) struct FloatIndex {
    /// How many floats are indexed.
    pub(super) len: usize,
    pub(super) bands: Bands,
    pub(super) starts: FloatStarts,
    pub(super) search: GapSearch,
}

impl FloatIndex {
    /// Adds the last of `rects`, whose others are indexed.
    pub fn append(&mut self, rects: &[ExclusionRect]) {
        if let Some(&e) = rects.last() {
            self.bands.add(e);
        }
        self.starts.append(rects);
        self.len = rects.len();
    }

    /// Whether no later float ends the gap between `top` and `bottom`.
    pub fn is_open(&self, top: U, bottom: U) -> bool {
        self.bands.edges(top, U::MAX) == self.bands.edges(top, bottom)
    }

    /// Whether a line from `top` to `bottom` had only one gap to take at its height, so that
    /// it passed over none.
    pub fn is_only_gap(&self, rects: &[ExclusionRect], top: U, bottom: U) -> bool {
        rects.last().is_none_or(|e| e.rect.y < bottom)
            && self.bands.edges(top, top + U::from_raw(1)) == self.bands.edges(top, bottom)
    }

    /// The first `most` gaps a line can take from `top` to `bottom`, in the order it tries
    /// them, and then the widest. Each is wider than the one before.
    pub fn line_gaps(
        &self,
        rects: &[ExclusionRect],
        origin: LayoutPoint,
        [top, bottom]: [U; 2],
        settings: &Settings,
        from_top: Option<U>,
        most: usize,
    ) -> Vec<(U, U)> {
        let width = settings.width;
        let (y, bottom) = (origin.y + top, origin.y + bottom);
        let band = self.bands.edges(y, bottom);
        let widest = band.clipped(origin.x, Z, width);
        if width == Z {
            let start = match settings.direction {
                Direction::Ltr => widest.0,
                Direction::Rtl => widest.1,
            };
            return vec![(start, start)];
        }
        let later = rects.last().is_some_and(|e| e.rect.y >= bottom);
        if !later || widest.0 > widest.1 || !self.starts.can_narrow(band) {
            return vec![widest];
        }
        let area = LayoutRect {
            x: origin.x,
            y,
            width,
            height: bottom - y,
        };
        let mut gaps = Vec::new();
        let mut required = Z;
        while gaps.len() < most {
            let Some(edges) = self.opening(rects, area, required, band, from_top) else {
                return gaps;
            };
            let gap = edges.clipped(origin.x, Z, width);
            if gap == widest || gap.1 - gap.0 < required {
                break;
            }
            gaps.push(gap);
            required = gap.1 - gap.0 + U::from_raw(1);
        }
        gaps.push(widest);
        gaps
    }

    pub fn opening(
        &self,
        rects: &[ExclusionRect],
        area: LayoutRect,
        required: U,
        band: Edges,
        from_top: Option<U>,
    ) -> Option<Edges> {
        let Self { bands, starts, .. } = self;
        let top = area.y;
        let bottom = top + area.height;
        // Float tops never move up. Among equal tops the first narrowing
        // float decides whether the gap above it is usable.
        let from = rects.partition_point(|e| e.rect.y < bottom);
        let (first, _) = starts.prefix(rects, from, band, |next| next == band);
        let Some(edge) = rects.get(first) else {
            return Some(band);
        };
        if band.misses(edge.rect) {
            return None;
        }
        let fits = |gap: Edges| {
            let left = gap.left.max(area.x);
            let right = gap.right.min(area.x + area.width);
            right - left >= required || left == area.x && right == area.x + area.width
        };
        if first + 1 == rects.len() || !fits(band) || !bands.ends_by(top) {
            return Some(band);
        }
        // A gap bounded below by a float takes precedence in order of its
        // original top. A later float can restore an edge that ended above
        // this box, making a narrower gap start earlier than the current one.
        let (stop, last) = starts.prefix(rects, from, band, fits);
        if last == band {
            return Some(band);
        }
        let end = match rects.get(stop) {
            Some(e) if !last.misses(e.rect) => e.rect.y,
            _ => {
                let (i, _) = starts.prefix(rects, from, band, |gap| last.narrows(gap));
                rects[i].rect.y
            }
        };
        if end <= edge.rect.y {
            return Some(band);
        }
        // The narrowest fitting gap reaches the earliest possible top.
        // Choose the widest gap with that same top.
        let tight = bands.edges(top, end);
        let start = bands
            .last_obstruction(bottom, tight)
            .max(from_top.unwrap_or(U::MIN));
        let prior = bands.edges(start, bottom);
        if !prior.narrows(band) {
            return Some(band);
        }
        let (i, _) = starts.prefix(rects, from, band, |gap| prior.narrows(gap));
        // The restored gap includes every float starting at this height.
        let end = rects.get(i).map_or(end, |e| e.rect.y + U::from_raw(1));
        Some(bands.edges(top, end))
    }
}

impl Bands {
    pub fn add(&mut self, e: ExclusionRect) {
        let Some((lo, hi, edge)) = rect_interval(e) else {
            return;
        };
        if !self.using_tree {
            if self.small.len() < SMALL_LIMIT {
                self.small.push(e);
                return;
            }
            self.using_tree = true;
            for prev in core::mem::take(&mut self.small) {
                if let Some((plo, phi, pedge)) = rect_interval(prev) {
                    self.bottoms.insert(prev.rect.y + prev.rect.height);
                    self.tree.insert(plo, phi, pedge);
                }
            }
        }
        self.bottoms.insert(e.rect.y + e.rect.height);
        self.tree.insert(lo, hi, edge);
    }
    pub fn next_bottom(&self, y: U) -> Option<U> {
        if !self.using_tree {
            let mut best: Option<U> = None;
            for e in &self.small {
                let b = e.rect.y + e.rect.height;
                if b > y {
                    best = Some(best.map_or(b, |cur| cur.min(b)));
                }
            }
            return best;
        }
        use core::ops::Bound::{Excluded, Unbounded};
        self.bottoms.range((Excluded(y), Unbounded)).next().copied()
    }
    /// Last bottom of a float above the probe that intrudes on `gap`.
    /// The gap already includes every float crossing `bottom`, so an
    /// obstruction ends at or above that boundary.
    fn last_obstruction(&self, bottom: U, gap: Edges) -> U {
        if !self.using_tree {
            return self
                .small
                .iter()
                .filter_map(|&e| {
                    let (_, _, edge) = rect_interval(e)?;
                    (e.rect.y < bottom && edge.narrows(gap)).then_some(e.rect.y + e.rect.height)
                })
                .max()
                .unwrap_or(U::MIN);
        }
        let limit = 2 * i64::from(bottom.raw());
        self.tree
            .last_obstruction(0, START, END, limit, gap)
            .unwrap_or(U::MIN)
    }

    fn ends_by(&self, top: U) -> bool {
        if self.using_tree {
            self.bottoms.first().is_some_and(|&b| b <= top)
        } else {
            self.small.iter().any(|e| e.rect.y + e.rect.height <= top)
        }
    }

    /// Innermost float edges over the half-open interval, in the
    /// coordinates the rectangles were added in.
    pub fn edges(&self, top: U, bottom: U) -> Edges {
        if top >= bottom {
            return Edges::FREE;
        }
        self.query_edges(i64::from(top.raw()), i64::from(bottom.raw()))
    }
    #[inline]
    fn query_edges(&self, lo: i64, hi: i64) -> Edges {
        if !self.using_tree {
            let mut edges = Edges::FREE;
            for &e in &self.small {
                let r = e.rect;
                let rlo = i64::from(r.y.raw());
                let rhi = i64::from((r.y + r.height).raw());
                if rlo < hi && lo < rhi {
                    if e.side == FloatSide::Left {
                        edges.left = edges.left.max(r.x + r.width);
                    } else {
                        edges.right = edges.right.min(r.x);
                    }
                }
            }
            return edges;
        }
        self.tree.query(lo, hi)
    }
}

#[cfg(test)]
#[path = "bands_tests.rs"]
mod tests;
