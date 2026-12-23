//! Support helpers for the synchronous inline flex fast path: compact item model,
//! CSS §9.7 distribution, read-only intrinsic probing, and simple `position: absolute`
//! child placement.
use super::abs::abs_child_is_simple;
use crate::distribution::{factor, PhaseShares};
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

pub(super) const MAX_INLINE_ITEMS: usize = 16;
pub(super) const MAX_VEC_INLINE_ITEMS: usize = 16_384;
pub(super) const MAX_NESTED_CHECK_ITEMS: usize = 256;
pub(super) const SIMPLE_FLEX_SLOT: u8 = 3;
/// Whether the box's own children pass, though not all below them do: enough where each
/// child is checked in its turn, which an earlier layout of the box brings about.
const SIMPLE_CHILDREN_SLOT: u8 = 8;
/// Whether the box reads its height once that is given, and the same where it keeps it.
pub(super) const READS_HEIGHT: [u8; 2] = [4, 5];
const MAX_CACHED_FLEX_HEIGHT: u8 = 28;
pub(super) const ALLOW_BLOCK: u8 = 1 << 0;
pub(super) const ALLOW_GRID: u8 = 1 << 1;
pub(super) const ALLOW_LEAF: u8 = 1 << 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SubtreeCheck {
    Yes(u8),
    No,
    TooDeep,
}

/// Compact optional non-negative `LayoutUnit` (4 bytes instead of 8).
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub(super) struct OptU(i32);

impl OptU {
    pub(super) const NONE: Self = Self(i32::MIN);

    #[inline(always)]
    pub(super) fn from_opt(v: Option<U>) -> Self {
        match v {
            Some(u) => {
                debug_assert!(u.raw() != i32::MIN);
                Self(u.raw())
            }
            None => Self::NONE,
        }
    }

    #[inline(always)]
    pub(super) fn some(u: U) -> Self {
        debug_assert!(u.raw() != i32::MIN);
        Self(u.raw())
    }

    #[inline(always)]
    pub(super) fn get(self) -> Option<U> {
        (self.0 != i32::MIN).then(|| U::from_raw(self.0))
    }

    #[inline(always)]
    pub(super) fn is_some(self) -> bool {
        self.0 != i32::MIN
    }

    #[inline(always)]
    pub(super) fn unwrap_or(self, default: U) -> U {
        if self.0 == i32::MIN {
            default
        } else {
            U::from_raw(self.0)
        }
    }
}

macro_rules! item_flag {
    ($field:ident, $bit:literal, $get:ident, $set:ident) => {
        #[inline(always)]
        pub(super) fn $get(&self) -> bool {
            self.$field & (1 << $bit) != 0
        }

        #[inline(always)]
        pub(super) fn $set(&mut self, on: bool) {
            let mask = 1 << $bit;
            if on {
                self.$field |= mask;
            } else {
                self.$field &= !mask;
            }
        }
    };
}

#[derive(Clone, Copy)]
pub(super) struct SimpleItem {
    pub(super) obs_serial: u64,
    pub(super) through: f64,
    pub(super) node: NodeKey,
    pub(super) padding: LayoutSides,
    pub(super) border: LayoutSides,
    pub(super) edges: [U; 2],
    pub(super) margin: [U; 4],
    pub(super) min: [U; 2],
    pub(super) max: [OptU; 2],
    pub(super) size: [OptU; 2],
    pub(super) grow: f32,
    pub(super) shrink: f32,
    pub(super) base: U,
    pub(super) min_content_main: U,
    /// An upper bound on an automatic minimum left unmeasured, with `min_content_main`
    /// zero: the line declines if a target would fall below it.
    pub(super) min_bound: OptU,
    pub(super) hypothetical: U,
    pub(super) target: U,
    pub(super) cross_known: OptU,
    pub(super) cross_used: U,
    pub(super) prebuilt_size: [U; 2],
    pub(super) prebuilt_overflow: LayoutRect,
    // A leaf replaces its natural first baseline during cross sizing. Containers
    // keep both fragment baselines. Negative margins can take either to U::MIN.
    pub(super) baselines: Baselines,
    pub(super) nat_min_w: U,
    pub(super) nat_w: U,
    pub(super) nat_h: U,
    pub(super) nat_block_cap: OptU,
    pub(super) align: AlignItems,
    pub(super) child_display: Display,
    pub(super) prebuilt_proof: HeightProof,
    pub(super) flags: u8,
    pub(super) auto_margin: u8,
    pub(super) viol_sign: i8,
    pub(super) frozen: bool,
    pub(super) obs_flags: u8,
}

const ZERO_SIDES: LayoutSides = LayoutSides {
    top: ZERO,
    right: ZERO,
    bottom: ZERO,
    left: ZERO,
};

impl SimpleItem {
    pub(super) const EMPTY: Self = Self {
        obs_serial: 0,
        through: 0.,
        node: NodeKey {
            index: 0,
            generation: 0,
        },
        padding: ZERO_SIDES,
        border: ZERO_SIDES,
        edges: [ZERO; 2],
        margin: [ZERO; 4],
        min: [ZERO; 2],
        max: [OptU::NONE; 2],
        size: [OptU::NONE; 2],
        grow: 0.,
        shrink: 1.,
        base: ZERO,
        min_content_main: ZERO,
        min_bound: OptU::NONE,
        hypothetical: ZERO,
        target: ZERO,
        cross_known: OptU::NONE,
        cross_used: ZERO,
        prebuilt_size: [ZERO; 2],
        prebuilt_overflow: LayoutRect {
            x: ZERO,
            y: ZERO,
            width: ZERO,
            height: ZERO,
        },
        baselines: Baselines {
            first: None,
            last: None,
        },
        nat_min_w: ZERO,
        nat_w: ZERO,
        nat_h: ZERO,
        nat_block_cap: OptU::NONE,
        align: AlignItems::Stretch,
        child_display: Display::Flex,
        prebuilt_proof: HeightProof::Measured,
        flags: 0,
        auto_margin: 0,
        viol_sign: 0,
        frozen: false,
        obs_flags: 0,
    };

    item_flag!(flags, 0, stretch, set_stretch);
    item_flag!(flags, 1, basis_definite, set_basis_definite);
    item_flag!(flags, 2, is_leaf, set_is_leaf);
    item_flag!(flags, 3, is_container, set_is_container);
    item_flag!(flags, 4, measured_unconstrained, set_measured_unconstrained);
    item_flag!(flags, 5, measured_constrained, set_measured_constrained);
    item_flag!(flags, 6, has_ratio, set_has_ratio);
    item_flag!(flags, 7, needs_auto_min, set_needs_auto_min);
    item_flag!(obs_flags, 0, obs_content_main, set_obs_content_main);
    item_flag!(obs_flags, 1, obs_reused_prev, set_obs_reused_prev);
    item_flag!(obs_flags, 2, has_rel_inset, set_has_rel_inset);
    // The leaf's min-content width is not measured yet: `nat_min_w` is zero and
    // `min_content_main` holds no automatic minimum until a shrinking line fills it.
    item_flag!(obs_flags, 3, min_deferred, set_min_deferred);
    // A content-sized item held at its maximum: its flex base size is unknown. A shrinking
    // line that weighs it declines; a growing one freezes it (CSS Flexbox 1 §9.7 step 2).
    item_flag!(obs_flags, 4, base_clamped, set_base_clamped);
    // A content-sized item whose subtree reads its main size once that size is definite:
    // its probe resolved those lengths against an indefinite size, so it is laid out again.
    item_flag!(obs_flags, 5, reads_definite_main, set_reads_definite_main);
    // Its layout holds an answer the cold solvers did not work out in this run.
    item_flag!(obs_flags, 6, holds_taken_answer, set_holds_taken_answer);
    // Recorded for an item its line can shrink.
    item_flag!(obs_flags, 7, shrinks, set_shrinks);

    #[inline(always)]
    pub(super) fn clamp(&self, axis: usize, border: U) -> U {
        border
            .min(self.max[axis].unwrap_or(U::MAX))
            .max(self.min[axis])
    }

    #[inline(always)]
    pub(super) fn content_minimum(&self, axis: usize, border: U) -> U {
        let (size, max) = (self.size[axis].get(), self.max[axis].get());
        content_minimum(border, size, max, self.edges[axis])
    }

    /// Whether a content-sized container was measured held at its minimum: its flex base
    /// size, which a line that grows it reads, is then unknown.
    #[inline]
    pub(super) fn base_held_at_minimum(&self, a: usize) -> bool {
        self.is_container()
            && !self.basis_definite()
            && self.min[a] > self.edges[a]
            && self.base + self.edges[a] <= self.min[a]
    }

    #[inline(always)]
    pub(super) fn margin_sum(&self, axis: usize) -> i64 {
        if axis == 0 {
            i64::from(self.margin[3].raw()) + i64::from(self.margin[1].raw())
        } else {
            i64::from(self.margin[0].raw()) + i64::from(self.margin[2].raw())
        }
    }

    #[inline(always)]
    pub(super) fn auto_side(&self, side: usize) -> bool {
        (self.auto_margin & (1 << side)) != 0
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct SimpleLine {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) extras: i64,
    pub(super) hyp_sum: i64,
    pub(super) grow_total: f64,
    pub(super) grow_clamped: bool,
    pub(super) any_shrink: bool,
    pub(super) auto_main_margins: usize,
    pub(super) cross: U,
    pub(super) main_used: i64,
    pub(super) offset: i64,
}

pub(super) enum SmallLines {
    One([SimpleLine; 1]),
    Many(Vec<SimpleLine>),
}

impl SmallLines {
    #[inline]
    pub(super) fn new_one() -> Self {
        Self::One([SimpleLine::default()])
    }

    #[inline]
    pub(super) fn as_slice(&self) -> &[SimpleLine] {
        match self {
            Self::One(arr) => arr,
            Self::Many(v) => v,
        }
    }

    #[inline]
    pub(super) fn as_mut_slice(&mut self) -> &mut [SimpleLine] {
        match self {
            Self::One(arr) => arr,
            Self::Many(v) => v,
        }
    }

    #[inline]
    pub(super) fn last_mut(&mut self) -> &mut SimpleLine {
        match self {
            Self::One(arr) => &mut arr[0],
            Self::Many(v) => v.last_mut().unwrap(),
        }
    }

    #[inline]
    pub(super) fn push(&mut self, line: SimpleLine) {
        match self {
            Self::One(arr) => {
                let first = arr[0];
                let mut v = Vec::with_capacity(8);
                v.push(first);
                v.push(line);
                *self = Self::Many(v);
            }
            Self::Many(v) => v.push(line),
        }
    }
}

/// A leaf's min-content and max-content widths, natural block size and baseline.
/// With `defer`, a leaf that can answer its natural size alone is not asked for
/// min-content: the item is marked `min_deferred` and the width reads as zero.
pub(super) fn leaf_widths(
    it: &mut SimpleItem,
    tree: &dyn LayoutTree,
    src: &dyn MeasureLeaf,
    env: EnvRevision,
    known_b: Option<U>,
    defer: bool,
    memos: &mut Pages<LeafMemo>,
) -> Option<(U, U, U, Option<U>)> {
    if defer && known_b.is_none() && src.natural_block_is_final() {
        // An invalid reply declines to the general path, which refuses it.
        if let Some((min_w, max_w, h, b)) =
            measure_leaf_natural(tree, it.node, src, env, memos).ok()?
        {
            it.set_min_deferred(min_w.is_none());
            return Some((min_w.unwrap_or(ZERO), max_w, h, b));
        }
    }
    measure_leaf_cached(tree, it.node, src, env, [None, known_b], memos)
}

/// The content-based minimum of an item whose min-content border box is `border`, without
/// its edges (CSS Flexbox 1 §4.5).
#[inline(always)]
pub(super) fn content_minimum(border: U, size: Option<U>, max: Option<U>, edges: U) -> U {
    let border = border.min(size.unwrap_or(U::MAX));
    (border.min(max.unwrap_or(U::MAX)) - edges).max(ZERO)
}

/// Measures the min-content width `leaf_widths` deferred.
pub(super) fn fill_minimum(
    it: &mut SimpleItem,
    tree: &dyn LayoutTree,
    env: EnvRevision,
    memos: &mut Pages<LeafMemo>,
) -> Option<U> {
    let src = tree.leaf_source(it.node).flatten()?;
    let (min_w, _, _, _) = measure_leaf_cached(tree, it.node, src.as_ref(), env, [None; 2], memos)?;
    it.set_min_deferred(false);
    it.nat_min_w = min_w;
    Some(min_w)
}

/// Measures the minimum width each deferred leaf of a shrinking row left unread and,
/// where its minimum is automatic, its content-based minimum (CSS Flexbox 1 §4.5).
pub(super) fn fill_deferred_minimums(
    line: &mut [SimpleItem],
    tree: &dyn LayoutTree,
    env: EnvRevision,
    memos: &mut Pages<LeafMemo>,
) -> Option<()> {
    for it in line.iter_mut().filter(|it| it.min_deferred()) {
        let min_w = fill_minimum(it, tree, env, memos)?;
        if tree.style(it.node).automatic_content_minimum(0) {
            it.min_content_main = it.content_minimum(0, min_w + it.edges[0]);
        }
    }
    Some(())
}

/// Full CSS Flexbox §9.7 freeze loop matching `distribution::Resolution` bit-for-bit.
#[inline(never)]
pub(super) fn resolve_line_flex(
    line: &mut [SimpleItem],
    capacity: i64,
    growing: bool,
    a: usize,
) -> Option<()> {
    if !growing {
        for it in line.iter() {
            if it.needs_auto_min() && factor(it.shrink) > 0. {
                return None;
            }
        }
    }
    let mut initial = capacity;
    for it in line.iter_mut() {
        let f = factor(if growing { it.grow } else { it.shrink });
        let frozen = f == 0.
            || if growing {
                it.base > it.hypothetical || it.base_clamped()
            } else {
                it.base < it.hypothetical
            };
        it.frozen = frozen;
        it.target = if frozen { it.hypothetical } else { it.base };
        initial -= i64::from(it.target.raw());
    }
    loop {
        let mut free = capacity;
        let mut factors = 0.0f64;
        let mut weights = 0.0f64;
        let mut active = 0usize;
        for it in line.iter_mut() {
            if it.frozen {
                free -= i64::from(it.target.raw());
            } else {
                let base = i64::from(it.base.raw());
                free -= base;
                active += 1;
                let f = factor(if growing { it.grow } else { it.shrink });
                factors += f;
                let w = if growing {
                    f
                } else {
                    f * f64::from(it.base.raw().max(0))
                };
                weights += w;
                it.through = weights;
            }
        }
        if active == 0 {
            return Some(());
        }
        if factors < 1. {
            let part = (initial as f64 * factors) as i64;
            if part.abs() < free.abs() {
                free = part;
            }
        }
        let mut shares = PhaseShares::new(free);
        let mut violations = 0i64;
        for it in line.iter_mut().rev() {
            if it.frozen {
                continue;
            }
            let f = factor(if growing { it.grow } else { it.shrink });
            let w = if growing {
                f
            } else {
                f * f64::from(it.base.raw().max(0))
            };
            let raw = i64::from(it.base.raw()) + shares.next(w, it.through);
            let max_c = i64::from((it.max[a].unwrap_or(U::MAX) - it.edges[a]).raw());
            // A target at or above the bound leaves the unmeasured minimum inactive.
            if it
                .min_bound
                .get()
                .is_some_and(|bound| raw.min(max_c) < i64::from(bound.raw()))
            {
                return None;
            }
            let min_c = i64::from(it.min_content_main.raw());
            let clamped = raw.min(max_c).max(min_c).max(0);
            it.target = U::from_raw(clamped as i32);
            let viol = clamped - raw;
            it.viol_sign = viol.signum() as i8;
            violations += viol;
        }
        if violations == 0 {
            return Some(());
        }
        let target_sign = violations.signum() as i8;
        for it in line.iter_mut() {
            if !it.frozen && it.viol_sign == target_sign {
                it.frozen = true;
            }
        }
    }
}

#[inline]
pub(super) fn ratio_transfer(
    r: AspectRatio,
    cs: &BoxStyle,
    edges: [U; 2],
    to: usize,
    from: U,
) -> U {
    let re = match cs.ratio_box_sizing() {
        BoxSizing::ContentBox => edges,
        BoxSizing::BorderBox => [ZERO; 2],
    };
    r.transfer(from - re[1 - to], to == 0) + re[to]
}

/// The automatic minimum content size on `a` of a box with a preferred ratio: its size
/// transferred through the ratio, held to its own bounds.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn ratio_minimum(
    r: AspectRatio,
    cs: &BoxStyle,
    edges: [U; 2],
    a: usize,
    cross_known: Option<U>,
    min_cross: U,
    max: [Option<U>; 2],
    size: Option<U>,
) -> U {
    let across = |from| ratio_transfer(r, cs, edges, a, from);
    let mut least = edges[a].max(across(min_cross));
    if let Some(max_cross) = max[1 - a].filter(|_| a != 0 || cross_known.is_none()) {
        least = least.min(across(max_cross.max(min_cross)));
    }
    if let Some(cross) = cross_known {
        least = least.max(across(cross));
    }
    least = least
        .min(size.unwrap_or(U::MAX))
        .min(max[a].unwrap_or(U::MAX));
    (least - edges[a]).max(ZERO)
}

/// Releases any speculatively built child fragments if the fast-path bails out.
pub(super) struct PrebuiltGuard<'a> {
    pub(super) arena: &'a FragmentArena,
    pub(super) ids: &'a mut [Option<FragmentId>],
    held: usize,
}

impl<'a> PrebuiltGuard<'a> {
    #[inline]
    pub(super) fn new(arena: &'a FragmentArena, ids: &'a mut [Option<FragmentId>]) -> Self {
        Self {
            arena,
            ids,
            held: 0,
        }
    }
    #[inline]
    pub(super) fn set(&mut self, idx: usize, id: FragmentId) {
        if let Some(old) = self.ids[idx].replace(id) {
            self.arena.release(old);
        } else {
            self.held += 1;
        }
    }
    #[inline]
    pub(super) fn take(&mut self, idx: usize) -> Option<FragmentId> {
        let id = self.ids[idx].take();
        if id.is_some() {
            self.held -= 1;
        }
        id
    }
    /// The box declines: keeps its solved children for the solver that answers it.
    #[cold]
    pub(super) fn keep(&mut self, tree: &dyn LayoutTree, cold: &mut ColdContext<'_>) {
        if self.held == 0 || !cold.answers_generally() {
            return;
        }
        for &id in self.ids.iter().flatten() {
            let node = self.arena.with(id, |f| f.node);
            cold.keep_layout(node, tree.style(node).display.child_solver(), id);
        }
    }
}

impl Drop for PrebuiltGuard<'_> {
    fn drop(&mut self) {
        if self.held == 0 {
            return;
        }
        for slot in self.ids.iter_mut() {
            if let Some(id) = slot.take() {
                self.arena.release(id);
            }
        }
    }
}

pub(super) struct ContainerMetrics {
    pub(super) node: NodeKey,
    pub(super) a: usize,
    pub(super) b: usize,
    pub(super) c_pad: [U; 4],
    pub(super) c_border: LayoutSides,
    pub(super) c_edges: [U; 2],
    pub(super) c_min: [U; 2],
    pub(super) c_max: [Option<U>; 2],
    pub(super) c_inner: [Option<U>; 2],
    pub(super) c_definite: [bool; 2],
    pub(super) fit_offer: Option<U>,
    pub(super) col_max_content: bool,
    pub(super) c_gap: [U; 2],
    pub(super) item_basis: [Option<U>; 2],
    pub(super) sole_flex: Option<NodeKey>,
    pub(super) abs_count: usize,
}

impl ContainerMetrics {
    #[inline]
    pub(super) fn clamp(&self, axis: usize, v: U) -> U {
        v.min(self.c_max[axis].unwrap_or(U::MAX))
            .max(self.c_min[axis])
    }
}

#[inline]
pub(super) fn prebuilt_info(
    arena: &FragmentArena,
    id: FragmentId,
    cs: &BoxStyle,
) -> ([U; 2], LayoutRect, Baselines, HeightProof, bool) {
    let clips = cs.overflow[0] != Overflow::Visible || cs.overflow[1] != Overflow::Visible;
    arena.with(id, |f| {
        (
            [f.size.width, f.size.height],
            if clips {
                f.overflow_for_parent(cs)
            } else {
                f.overflow
            },
            f.baselines,
            f.proof,
            f.out_of_flow.is_empty(),
        )
    })
}

impl SimpleItem {
    /// Reads the item's layout into it. Returns whether nothing out of flow waits there for
    /// a box above.
    #[inline]
    pub(super) fn read_layout(
        &mut self,
        arena: &FragmentArena,
        id: FragmentId,
        s: &BoxStyle,
    ) -> bool {
        let settled;
        (
            self.prebuilt_size,
            self.prebuilt_overflow,
            self.baselines,
            self.prebuilt_proof,
            settled,
        ) = prebuilt_info(arena, id, s);
        settled
    }
}

/// Whether a container laid out at its content size on `axis` is laid out the same once
/// that size is given. The cold solvers' own layouts are, unless one holds a grid at its
/// maximum height, whose rows then share that height. One that holds an answer of the
/// general solver needs that solver's natural-size proof, or to be a wrapping column in a
/// column of indefinite height: its own is then indefinite too, and it keeps its single line.
#[inline(always)]
pub(super) fn stands_at_its_size(
    it: &SimpleItem,
    axis: usize,
    m: &ContainerMetrics,
    ctx: &StepContext<'_>,
    cold: &ColdContext<'_>,
) -> bool {
    if axis == 1 && it.prebuilt_proof == HeightProof::Unproved {
        return false;
    }
    let grid = it.child_display.child_solver() == Solver::Grid;
    if !it.holds_taken_answer() && (axis == 0 || cold.answers_generally() && !grid) {
        return true;
    }
    read_stands(it, axis, m, ctx, cold)
}

#[inline(never)]
fn read_stands(
    it: &SimpleItem,
    axis: usize,
    m: &ContainerMetrics,
    ctx: &StepContext<'_>,
    cold: &ColdContext<'_>,
) -> bool {
    let node = it.node;
    let s = ctx.tree.style(node);
    if axis == 1 && !(it.holds_taken_answer() && cold.answers_generally()) {
        let grid = s.display.child_solver() == Solver::Grid;
        // An edit does not tell a general answer it finds again from the cold solvers' own,
        // which hold no column that breaks and no grid that reads its height.
        return cold.answers_generally()
            || !crate::intrinsic::breaks_at_content_height(ctx.tree, ctx.arena, node)
                && !(grid && own_reads_block_basis(s, false, ctx.tree.calc_table()));
    }
    if axis == 0 {
        // An edit takes answers from earlier runs, which need no proof without a column that
        // its given width can break or fit.
        !cold.answers_generally()
            && !crate::intrinsic::holds_wrapping_column(ctx.tree, ctx.arena, node)
            || crate::item::natural_width_item(ctx.tree, ctx.arena, node, s)
    } else {
        (m.a == 1 && !m.c_definite[1] && crate::intrinsic::wraps_as_column(s))
            || natural_height_item(ctx.tree, ctx.arena, node, s)
    }
}

#[inline]
pub(super) fn container_is_simple(tree: &dyn LayoutTree, node: NodeKey, s: &BoxStyle) -> bool {
    root_container_is_simple(tree, node, s)
        && (s.aspect_ratio.is_none() || block_has_only_abs_children(tree, tree.children(node)))
}

#[inline(always)]
pub(super) fn needs_general_sizing(s: &BoxStyle) -> bool {
    // An intrinsic block limit can depend on the distributed main size.
    s.uses_stretch(0)
        || s.size[1].is_stretch()
        || matches!(s.min_size[1], LengthValue::Keyword(_))
        || matches!(s.max_size[1], LengthValue::Keyword(_))
        || matches!(s.flex_basis, LengthValue::Keyword(_))
}

#[inline]
pub(super) fn zero_gutter_overflow(s: &BoxStyle) -> bool {
    s.gutter_extent(0) == ZERO
        && s.gutter_extent(1) == ZERO
        && !(s.is_scroll_container() && s.align_items == AlignItems::Baseline)
}

/// The physical axes a scroll container scrolls from their end.
#[inline]
pub(super) fn scroll_axes(s: &BoxStyle) -> [bool; 2] {
    let (reversed, column) = (s.flex_direction.is_reverse(), s.flex_direction.is_column());
    [reversed && !column, reversed && column]
}

#[inline]
pub(super) fn root_container_is_simple(tree: &dyn LayoutTree, node: NodeKey, s: &BoxStyle) -> bool {
    s.display == Display::Flex
        && s.writing == Writing::default()
        && matches!(s.flex_wrap, FlexWrap::Nowrap | FlexWrap::Wrap)
        && zero_gutter_overflow(s)
        && s.block.is_none()
        && !s.uses_intrinsic_keyword(0)
        && !needs_general_sizing(s)
        && tree.text(node).is_empty()
}

/// Whether the height of an item's container `m` can break the lines of a wrapping column in
/// the item and so set its width, which its intrinsic widths, read as one line, would miss.
#[inline]
pub(super) fn height_sets_width(
    m: &ContainerMetrics,
    ctx: &StepContext<'_>,
    cold: &ColdContext<'_>,
    item: NodeKey,
) -> bool {
    (m.c_definite[1] || m.c_max[1].is_some())
        && crate::intrinsic::holds_wrapping_column(ctx.tree, ctx.arena, item)
        && (!keeps_content_height(m, ctx, cold)
            || crate::intrinsic::breaks_at_content_height(ctx.tree, ctx.arena, item))
}

/// Whether the container's height is at least its content height, which its earlier layout at
/// an automatic height found: every box in it then keeps its natural height.
#[inline(never)]
fn keeps_content_height(
    m: &ContainerMetrics,
    ctx: &StepContext<'_>,
    cold: &ColdContext<'_>,
) -> bool {
    let (Some(prev), [Some(width), Some(height)]) = (cold.prev, m.c_inner) else {
        return false;
    };
    let s = ctx.tree.style(m.node);
    // An edit can replay this layout without the question that found the content height.
    (!cold.recording_obs() || cold.prev_of_this_run)
        && s.size[1] == LengthValue::Auto
        && s.max_size[1] == LengthValue::Auto
        && ctx.arena.with(prev, |f| {
            f.key.1 == ctx.tree.epoch(m.node)
                && f.size.width == width + m.c_edges[0]
                && f.size.height <= height + m.c_edges[1]
                && ctx.arena.space(f.key.0).fixed[1].is_none()
        })
        && !crate::intrinsic::grows_by_percentage(ctx.tree, m.node)
}

#[inline]
pub(super) fn block_has_only_abs_children(tree: &dyn LayoutTree, kids: &[NodeKey]) -> bool {
    !kids.is_empty()
        && kids.iter().all(|&c| {
            let cs = tree.style(c);
            cs.display == Display::None || cs.position == Position::Absolute
        })
}

#[inline]
fn nested_child_unsolvable(
    tree: &dyn LayoutTree,
    a: usize,
    cs: &BoxStyle,
    kids: &[NodeKey],
) -> bool {
    // A column item's automatic minimum is its content height, its flex base size: a
    // growing line keeps it, and a shrinking one declines.
    a == 0
        && cs.flex_grow > 0.
        && cs.size[a] == LengthValue::Auto
        && cs.flex_basis == LengthValue::Auto
        && cs.automatic_content_minimum(a)
        && !(cs.display == Display::Block && block_has_only_abs_children(tree, kids))
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn child_is_simple(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    parent: &BoxStyle,
    a: usize,
    ch: NodeKey,
    cinfo: &NodeInfo<'_>,
    depth: u8,
    allowed: u8,
    recurse_flex: bool,
) -> SubtreeCheck {
    let cs = cinfo.style;
    let simple_pos = cs.position == Position::Static || cs.position == Position::Relative;
    let has_kids = !cinfo.children.is_empty();
    let is_grid = matches!(cs.display, Display::Grid | Display::GridLanes);
    let empty_grid = cs.display == Display::Grid
        && !has_kids
        && !cinfo.has_leaf
        && !cs.is_scroll_container()
        && cs.aspect_ratio.is_none()
        && cs.grid.columns.is_empty()
        && cs.grid.rows.is_empty()
        && cs.grid_container.auto_repeat == [None, None]
        && !cs.grid_container.projected_subgrid
        && cs.gap[0].is_zero_px()
        && cs.gap[1].is_zero_px();
    let blockified_inline = cs.display == Display::Inline && !has_kids;
    if (!matches!(cs.display, Display::Block | Display::Flex)
        && !blockified_inline
        && !empty_grid
        && !(is_grid && has_kids))
        || !simple_pos
        || cs.order != 0
        || cs.float != FloatSide::None
        || cs.writing != Writing::default()
        || cs.block.is_some()
        || crate::item::has_item_keywords(cs)
        || needs_general_sizing(cs)
        || cinfo.has_text
        || cinfo.deps.nan_lengths != 0
        || matches!(
            cs.alignment_in(parent),
            AlignItems::Baseline | AlignItems::LastBaseline
        )
    {
        return SubtreeCheck::No;
    }
    if has_kids {
        let abs_ratio_ok = a == 1
            && cs.display == Display::Flex
            && cs.size[0] != LengthValue::Auto
            && cs.size[1] == LengthValue::Auto
            && cs.flex_basis == LengthValue::Auto
            && cs.min_size[1] == LengthValue::Auto
            && cs.max_size[1] == LengthValue::Auto
            && block_has_only_abs_children(tree, cinfo.children);
        if nested_child_unsolvable(tree, a, cs, cinfo.children)
            || cinfo.has_leaf
            || (cs.aspect_ratio.is_some() && !abs_ratio_ok)
            || !(if matches!(cs.display, Display::Flex | Display::Block) {
                zero_gutter_overflow(cs)
            } else {
                non_scrolling_overflow(cs)
            })
            || (cs.flex_basis == LengthValue::Auto
                && cs.size[a] == LengthValue::Auto
                && cs.flex_grow == 0.
                && a == 0
                && !(cs.min_size[0] == LengthValue::Auto
                    || matches!(cs.min_size[0], LengthValue::Px(_)))
                && !(cs.display == Display::Block
                    && block_has_only_abs_children(tree, cinfo.children)))
        {
            return SubtreeCheck::No;
        }
        if depth == 0 {
            return SubtreeCheck::TooDeep;
        }
        match cs.display {
            Display::Flex => {
                if !recurse_flex {
                    // Not looked into, so no box above has the first of the two marks.
                    SubtreeCheck::Yes(u8::MAX)
                } else {
                    match can_simple_flex_subtree(tree, arena, ch, depth - 1, allowed) {
                        SubtreeCheck::Yes(h) => SubtreeCheck::Yes(h.saturating_add(1)),
                        other => other,
                    }
                }
            }
            Display::Block | Display::Grid | Display::GridLanes => {
                let solver_ok = if cs.display == Display::Block {
                    (allowed & ALLOW_BLOCK) != 0
                } else {
                    (allowed & ALLOW_GRID) != 0
                };
                if !solver_ok {
                    return SubtreeCheck::No;
                }
                let known_min = !cs.automatic_content_minimum(0);
                if a == 1
                    || cs.size[0] != LengthValue::Auto
                    || cs.flex_basis != LengthValue::Auto
                    || (cs.flex_grow >= 1. && cs.flex_shrink >= 1. && known_min)
                    || (cs.display == Display::Grid
                        && cs.flex_grow == 0.
                        && matches!(cs.min_size[0], LengthValue::Px(_)))
                    || (cs.display == Display::Block
                        && ((cs.flex_grow == 0.
                            && crate::item::natural_width_item(tree, arena, ch, cs))
                            || block_has_only_abs_children(tree, cinfo.children)))
                {
                    SubtreeCheck::Yes(1)
                } else {
                    SubtreeCheck::No
                }
            }
            _ => SubtreeCheck::No,
        }
    } else {
        simple_childless_box(tree, ch, cinfo, allowed)
    }
}

pub(super) fn simple_childless_box(
    tree: &dyn LayoutTree,
    node: NodeKey,
    info: &NodeInfo<'_>,
    allowed: u8,
) -> SubtreeCheck {
    let style = info.style;
    // A scroll container with no child, or a text leaf that clips its overflow, has its
    // padding box as its scrollport unless a scrollbar gutter takes room.
    if !zero_gutter_overflow(style) {
        return SubtreeCheck::No;
    }
    let simple = if info.has_leaf {
        allowed & ALLOW_LEAF != 0
            && style.aspect_ratio.is_none()
            && tree.text_style(node).properties.is_none()
            && crate::item::reusable_leaf(tree, node, style)
    } else if style.display == Display::Grid {
        allowed & ALLOW_GRID != 0
    } else {
        !matches!(style.display, Display::Block | Display::Inline) || allowed & ALLOW_BLOCK != 0
    };
    if simple {
        SubtreeCheck::Yes(0)
    } else {
        SubtreeCheck::No
    }
}

/// Read-only eligibility check for nested child flex containers, memoized per tree
/// generation in `FragmentArena::natural_flag` so ineligible subtrees fail in O(1).
pub(super) fn can_simple_flex_subtree(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
    depth: u8,
    allowed: u8,
) -> SubtreeCheck {
    let gen = tree.natural_gen();
    let deny = || {
        if let Some(g) = gen {
            arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, false);
        }
    };
    if let Some(g) = gen {
        if let Some(ok) = arena.natural_flag(node, g, SIMPLE_FLEX_SLOT) {
            if !ok {
                return SubtreeCheck::No;
            }
            if depth >= MAX_CACHED_FLEX_HEIGHT {
                return SubtreeCheck::Yes(MAX_CACHED_FLEX_HEIGHT);
            }
        }
    }
    let info = tree.node_info(node);
    let s = info.style;
    let kids = info.children;
    if !container_is_simple(tree, node, s) || kids.is_empty() || kids.len() > MAX_NESTED_CHECK_ITEMS
    {
        deny();
        return SubtreeCheck::No;
    }
    let a = usize::from(s.flex_direction.is_column());
    let mut has_items = false;
    let mut max_h = 0u8;
    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None {
            continue;
        }
        let check = if cs.position != Position::Absolute {
            child_is_simple(tree, arena, s, a, ch, &cinfo, depth, allowed, true)
        } else if s.position == Position::Static {
            SubtreeCheck::No
        } else {
            abs_child_is_simple(tree, ch, &cinfo, depth, allowed)
        };
        match check {
            SubtreeCheck::Yes(h) => max_h = max_h.max(h),
            SubtreeCheck::No => {
                deny();
                return SubtreeCheck::No;
            }
            SubtreeCheck::TooDeep => return SubtreeCheck::TooDeep,
        }
        has_items = true;
    }
    if !has_items {
        deny();
        return SubtreeCheck::No;
    }
    if max_h <= MAX_CACHED_FLEX_HEIGHT {
        if let Some(g) = gen {
            arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, true);
        }
    }
    SubtreeCheck::Yes(max_h)
}

#[inline(never)]
pub(super) fn resolve_border_axis(
    value: LengthValue,
    basis: Option<U>,
    box_sizing: BoxSizing,
    edge: U,
    calc: &CalcTable,
) -> Option<Option<U>> {
    if matches!(value, LengthValue::Keyword(_)) {
        return None;
    }
    let resolved = resolve_length(value, basis, calc).ok()?;
    Some(resolved.map(|n| box_sizing.border_size(n, edge).max(edge)))
}

#[inline]
pub(super) fn all_zero_edges(edges: &[LengthValue; 4]) -> bool {
    edges[0].is_zero_px() && edges[1].is_zero_px() && edges[2].is_zero_px() && edges[3].is_zero_px()
}

/// An item's max-content border-box width, read without a layout and held to its bounds.
pub(super) fn held_max_content_width(
    it: &SimpleItem,
    m: &ContainerMetrics,
    env: EnvRevision,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<U> {
    item_max_content_width(it.node, m, env, ctx, cold, budget, depth).map(|w| it.clamp(0, w))
}

/// An item's max-content border-box width, read without a layout. `m` is its
/// container's.
pub(super) fn item_max_content_width(
    node: NodeKey,
    m: &ContainerMetrics,
    env: EnvRevision,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<U> {
    if height_sets_width(m, ctx, cold, node) {
        return None;
    }
    simple_max_content_width(node, env, ctx, cold, budget, depth)
}

pub(super) use crate::intrinsic::{cold_child_intrinsic, simple_max_content_width};

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn validate_flex_children(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
    s: &BoxStyle,
    a: usize,
    kids: &[NodeKey],
    prev: Option<FragmentId>,
    depth: u8,
    allowed: u8,
    mut validated: bool,
    shallow: bool,
) -> Option<(Option<NodeKey>, usize, usize, bool, bool)> {
    let nat_gen = tree.natural_gen();
    let cache_root =
        !shallow && !validated && kids.len() <= MAX_NESTED_CHECK_ITEMS && s.aspect_ratio.is_none();
    let deny = || {
        if let Some(g) = nat_gen.filter(|_| cache_root) {
            arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, false);
        }
    };
    if let Some(g) = nat_gen.filter(|_| cache_root) {
        let mark = |slot| arena.natural_flag(node, g, slot);
        let children = prev.is_some() && mark(SIMPLE_CHILDREN_SLOT).is_some();
        let whole = Some(true)
            .filter(|_| children)
            .or_else(|| mark(SIMPLE_FLEX_SLOT));
        if whole == Some(false) {
            return None;
        }
        validated = whole.is_some() && depth > MAX_CACHED_FLEX_HEIGHT;
        // Looks again, with no mark and no earlier layout to rely on.
        debug_assert!(
            !validated || {
                let marks = FragmentArena::default();
                validate_flex_children(
                    tree, &marks, node, s, a, kids, None, depth, allowed, false, children,
                )
                .is_some()
            },
            "a wrong mark"
        );
    }
    // The levels below.
    let mut height = (cache_root && !validated).then_some(0);
    let mut sole_flex = None;
    let mut flex_count = 0u8;
    let mut visible_kids = 0usize;
    let mut abs_count = 0usize;
    let mut has_container = false;
    let mut any_explicit_flex_basis = false;
    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None {
            continue;
        }
        if cs.position == Position::Absolute {
            if s.position == Position::Static {
                deny();
                return None;
            }
            if !validated {
                let depth = depth.max(u8::from(shallow));
                match abs_child_is_simple(tree, ch, &cinfo, depth, allowed) {
                    SubtreeCheck::Yes(h) => height = height.map(|max| h.max(max)),
                    SubtreeCheck::No => {
                        deny();
                        return None;
                    }
                    SubtreeCheck::TooDeep => return None,
                }
            }
            abs_count += 1;
            continue;
        }
        // A clean previous child can skip recursive validation above us.
        if s.aspect_ratio.is_some() || validated && needs_general_sizing(cs) {
            return None;
        }
        let inflow_idx = visible_kids;
        visible_kids += 1;
        has_container |= !cinfo.children.is_empty();
        any_explicit_flex_basis |= cs.flex_basis != LengthValue::Auto;
        if !validated {
            let clean_prev = prev.is_some_and(|pf| {
                arena
                    .prev_child_at(pf, inflow_idx, ch)
                    .is_some_and(|(_, pe)| pe == cinfo.epoch)
            });
            let recurse = !shallow && !clean_prev;
            // A container too deep for the cold path is answered by the general solver.
            let depth = depth.max(u8::from(shallow));
            match child_is_simple(tree, arena, s, a, ch, &cinfo, depth, allowed, recurse) {
                SubtreeCheck::Yes(h) => height = height.map(|max| h.max(max)),
                SubtreeCheck::No => {
                    deny();
                    return None;
                }
                SubtreeCheck::TooDeep => return None,
            }
        }
        if cs.flex_grow > 0. || cs.flex_shrink > 0. {
            flex_count = flex_count.saturating_add(1);
            sole_flex = (flex_count == 1).then_some(ch);
        }
    }
    if let (Some(g), Some(h)) = (nat_gen, height) {
        let slot = if h <= MAX_CACHED_FLEX_HEIGHT {
            SIMPLE_FLEX_SLOT
        } else {
            SIMPLE_CHILDREN_SLOT
        };
        arena.set_natural_flag(node, g, slot, true);
    }
    Some((
        sole_flex,
        visible_kids,
        abs_count,
        has_container,
        any_explicit_flex_basis,
    ))
}

#[inline]
pub(super) fn leaf_layout_space(
    ctx: &StepContext<'_>,
    space: &ConstraintSpace,
    m: &ContainerMetrics,
    single_line: bool,
    it: &SimpleItem,
    style: &BoxStyle,
    cross: U,
) -> ConstraintSpace {
    let (a, b) = (m.a, m.b);
    // Match the question the general solver keeps. A fixed size in place
    // of the natural measurement would hide a later change in content.
    let stretch = it.stretch()
        && !(a == 0
            && (!single_line || m.c_inner[b].is_none())
            && cross == it.cross_used
            && (it.has_ratio() || natural_height_item(ctx.tree, ctx.arena, it.node, style)));
    let fitted = a == 1 && !it.stretch() && !it.has_ratio() && m.c_inner[0].is_some();
    let natural = !it.basis_definite()
        && it.target == it.base
        && (it.grow == 0. || m.c_inner[a].is_none())
        && (!stretch || it.cross_known.get() == Some(cross))
        && if a == 0 {
            space.available[0] != Available::MinContent
                && crate::item::natural_width_item(ctx.tree, ctx.arena, it.node, style)
        } else {
            ((single_line && it.stretch() && m.c_definite[0] && !it.size[0].is_some())
                || (!it.stretch() && (it.size[0].is_some() || fitted)))
                && natural_height_item(ctx.tree, ctx.arena, it.node, style)
        };
    child_layout_space(
        space.env,
        m,
        it,
        !natural,
        (stretch || fitted).then_some(cross),
    )
}

#[inline]
pub(super) fn child_layout_space(
    env: EnvRevision,
    m: &ContainerMetrics,
    it: &SimpleItem,
    fix_main: bool,
    stretched_cross: Option<U>,
) -> ConstraintSpace {
    let (a, b) = (m.a, m.b);
    let mut child_space = ConstraintSpace {
        env,
        new_formatting_context: true,
        percent_basis: m.item_basis,
        ..Default::default()
    };
    if fix_main {
        let main = it.target + it.edges[a];
        child_space.fixed[a] = Some((main, Definite(m.c_definite[a] || it.basis_definite())));
        child_space.available[a] = Available::Definite(main);
    }
    if let Some(cb) = stretched_cross.or_else(|| it.cross_known.get()) {
        child_space.fixed[b] = Some((cb, Definite(true)));
        child_space.available[b] = Available::Definite(cb);
    } else if let Some(v) = m.c_inner[b] {
        child_space.ignore_own_size[b] = b == 0;
        child_space.available[b] = Available::Definite(unit(i64::from(v.raw()) - it.margin_sum(b)));
    } else if b == 0 {
        child_space.ignore_own_size[0] = true;
    }
    child_space
}

/// How many levels below a box to look for a reader of its size. Below them one is assumed.
const READER_LEVELS: u8 = 16;

/// Whether making `node`'s cross axis `axis` definite can be observed by its own gap or by any
/// unshielded descendant percentage/calc length on `axis`. With `same_height`, `node` was laid
/// out at its automatic height, no maximum held it below its content, and it keeps that height.
/// Resizes ask the same of a height one after another, so they keep the answer. Elsewhere
/// keeping it costs more than most searches.
pub(super) fn reads_incoming_percent(
    ctx: &StepContext<'_>,
    cold: &ColdContext<'_>,
    node: NodeKey,
    axis: usize,
    same_height: bool,
) -> bool {
    let tree = ctx.tree;
    let info = tree.node_info(node);
    if !info_may_read_basis(&info, axis) {
        return false;
    }
    let search = || {
        info.style.gap[axis].reads_basis(tree.calc_table())
            || reads_percent_inside(tree, &info, axis, same_height, READER_LEVELS)
    };
    if axis == 0 || !cold.resizes() {
        return search();
    }
    let slot = READS_HEIGHT[usize::from(same_height)];
    ctx.arena.known(tree, node, slot, search)
}

fn reads_percent_inside(
    tree: &dyn LayoutTree,
    &NodeInfo {
        style: node_s,
        children,
        ..
    }: &NodeInfo<'_>,
    axis: usize,
    same_height: bool,
    depth: u8,
) -> bool {
    let calc = tree.calc_table();
    let col_flex = axis == 1
        && matches!(node_s.display, Display::Flex | Display::InlineFlex)
        && node_s.flex_direction.is_column();
    // The only growing item of a line that does not overflow takes the space its siblings
    // leave, whether its `0%` basis is its content height or zero (CSS Flexbox 1 §9.7).
    let keeps_height = same_height && col_flex && node_s.flex_wrap == FlexWrap::Nowrap;
    let sole_grower = || children.iter().filter(|&&c| grows(tree, c)).count() == 1;
    for &ch in children {
        // Without a reader in the summary, only the basis of a column's item can read a height.
        // It is then counted as a width.
        let info = tree.node_info(ch);
        let counted = info.deps.reads_basis(axis, false);
        if !counted
            && (axis == 0
                || !info.deps.reads_basis(0, false)
                || !col_flex && !may_hold_column_basis(&info))
        {
            continue;
        }
        let cs = info.style;
        // An absolute box resolves percentages against its containing block's final size.
        if cs.display == Display::None
            || matches!(cs.position, Position::Absolute | Position::Fixed)
        {
            continue;
        }
        let basis = col_flex && cs.flex_basis.reads_basis(calc);
        let fills = basis && keeps_height && fills_column(cs, calc) && sole_grower();
        if basis && !fills {
            return true;
        }
        if !counted && (info.children.is_empty() || !may_hold_column_basis(&info)) {
            continue;
        }
        if cs.writing.mode != WritingMode::HorizontalTb {
            return true;
        }
        let in_flow = |s: &BoxStyle| s.display != Display::None && crate::fast_path::in_flow(s);
        let full = keeps_height
            && counted
            && keeps_item_full(node_s)
            && is_full_height(cs)
            && children.iter().filter(|&&c| in_flow(tree.style(c))).count() == 1;
        let reads_itself = if !counted || full {
            false
        } else if axis == 1 {
            own_reads_block_basis(cs, col_flex && !fills, calc)
        } else {
            let own = cs.dependencies(calc);
            own.percentage[0] != 0 || own.calc[0] != 0
        };
        if reads_itself {
            return true;
        }
        if cs.size[axis].is_nonneg_finite_px()
            && matches!(
                cs.display,
                Display::Block | Display::Flex | Display::Grid | Display::GridLanes
            )
            && cs.aspect_ratio.is_none()
            && !matches!(cs.min_size[axis], LengthValue::Keyword(_))
            && !matches!(cs.max_size[axis], LengthValue::Keyword(_))
            && cs.flex_item_keywords == FlexItemKeywords::default()
        {
            continue;
        }
        // No sibling that shares the column's height reads it, so this one keeps its own.
        let same_height = keeps_height
            && (fills || cs.flex_basis == LengthValue::Auto)
            && (full || cs.size[1] == LengthValue::Auto)
            && cs.max_size[1] == LengthValue::Auto;
        if depth == 0 || reads_percent_inside(tree, &info, axis, same_height, depth - 1) {
            return true;
        }
    }
    false
}

/// Whether an item laid out at its content's main size, which it keeps, lays out differently
/// once that size is definite.
pub(super) fn reads_main(
    it: &SimpleItem,
    a: usize,
    ctx: &StepContext<'_>,
    cold: &ColdContext<'_>,
) -> bool {
    it.reads_definite_main()
        && (a == 0 || reads_incoming_percent(ctx, cold, it.node, 1, !it.max[1].is_some()))
}

pub(super) fn grows(tree: &dyn LayoutTree, item: NodeKey) -> bool {
    let s = tree.style(item);
    s.flex_grow > 0. && s.display != Display::None && crate::fast_path::in_flow(s)
}

/// Fill exact automatic content minimums for shrinking row container items.
pub(super) fn fill_container_minimums(
    line: &mut [SimpleItem],
    m: &ContainerMetrics,
    env: EnvRevision,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
    budget: &mut Budget,
    depth: u8,
) -> Option<()> {
    for it in line.iter_mut() {
        if !it.needs_auto_min() || factor(it.shrink) == 0. || !it.is_container() {
            continue;
        }
        if height_sets_width(m, ctx, cold, it.node) {
            return None;
        }
        let min_w =
            crate::intrinsic::simple_min_content_width(it.node, env, ctx, cold, budget, depth)?;
        it.min_content_main = it.content_minimum(0, min_w);
        it.set_needs_auto_min(false);
        it.set_obs_content_main(true);
    }
    Some(())
}

#[cfg(test)]
#[path = "support_tests.rs"]
mod tests;
