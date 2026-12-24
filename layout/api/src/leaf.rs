//! Retained content-box measurements, in logical inline and block order.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;
use alloc::rc::Rc;

mod memo;
use memo::*;

type U = LayoutUnit;
const ZERO: U = U::ZERO;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LeafSizing {
    #[default]
    Intrinsic,
    /// A block whose content size is `em` multiples of its own font size,
    /// whatever its host reports, and whose automatic inline size in a block
    /// container fills the offer (a determinate progress: 10 by 1).
    Block {
        em: [u8; 2],
    },
    /// A block-level host-measured text leaf: in block flow (or as a layout root)
    /// its automatic inline size fills a definite inline offer and wraps there,
    /// while still answering intrinsic min/max contributions and constrained
    /// widths from the host source.
    BlockText,
    Replaced {
        ratio_from_host: bool,
    },
    /// HTML button sizing uses the anonymous content box and keeps it
    /// monolithic in an enclosing fragmentation context.
    Button,
}
impl LeafSizing {
    pub fn is_replaced(self) -> bool {
        matches!(self, Self::Replaced { .. })
    }

    pub(crate) fn ratio_from_host(self) -> bool {
        matches!(
            self,
            Self::Replaced {
                ratio_from_host: true
            }
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafFailure {
    Unavailable,
    InvalidReply,
    HasChildren,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeafMetrics {
    pub size: [U; 2],
    pub has_natural_size: bool,
    /// Whether a percentage width resolves against zero in the least contribution (CSS Sizing 3
    /// §5.2.2), as a text field's does.
    pub compresses: bool,
    pub contributions: [MinMaxSizes; 2],
    pub ratio: Option<f64>,
    pub baseline: Option<U>,
    /// The widest line of text, which can exceed the inline size it was given. An answer
    /// read from a memo has zero: its lines fit, or its style shows none past the box.
    pub widest_line: U,
}

/// A read of immutable, already acquired host data. A changed source is installed
/// through a tree write. A constrained answer must echo each known content size.
pub trait MeasureLeaf {
    /// The sole inline offer, natural block size and unclamped baseline if
    /// these determine every retained answer. Recheck at the given width.
    fn text_offer(&self, _: Option<U>) -> Result<Option<[U; 3]>, LeafFailure> {
        Ok(None)
    }
    /// Whether the source is text that shows past its box, not a control that scrolls it.
    fn text_can_overflow(&self) -> bool {
        false
    }
    /// Unwrapped text width, height and baseline when no minimum is requested.
    fn unwrapped_text(&self) -> Result<Option<[U; 3]>, LeafFailure> {
        Ok(None)
    }
    /// The last measured first line from the content top, wherever the box puts its baseline.
    fn first_line(&self) -> i32 {
        0
    }
    /// At a fixed inline size the source has no ratio and both block contributions equal its natural height.
    /// Supplying the returned block size again preserves the size and baseline.
    fn natural_block_is_final(&self) -> bool {
        false
    }
    /// Whether the baseline moves up to the bottom edge of a box too short for it, as a control's
    /// does. A line of text overflows such a box and keeps its baseline.
    fn baseline_stays_in_box(&self) -> bool {
        true
    }
    /// Minimum inline width from which the most recent constrained measurement is guaranteed
    /// width-invariant (e.g. `Some(ZERO)` for `white-space: nowrap|pre`, or an unwrapped line's
    /// intrinsic width), allowing `LeafMemo` to reuse it across wider or equal offers.
    fn width_invariant_from(&self) -> Option<U> {
        None
    }
    fn measure(&self, known: [Option<U>; 2]) -> Result<LeafMetrics, LeafFailure>;
}

impl LeafMetrics {
    pub fn fixed(size: [U; 2]) -> Self {
        Self {
            size,
            has_natural_size: true,
            compresses: false,
            contributions: size.map(MinMaxSizes::fixed),
            ratio: None,
            baseline: None,
            widest_line: ZERO,
        }
    }

    #[cold]
    fn compress(&mut self, tree: &dyn LayoutTree, node: NodeKey) {
        let (style, calc) = (tree.style(node), tree.calc_table());
        let width = resolve_length(style.size[0], Some(ZERO), calc);
        let edges = box_edges(style, Some(ZERO), calc);
        if let (true, Ok(Some(width)), Ok([edges, _])) =
            (style.size[0].reads_basis(calc), width, edges)
        {
            let widths = &mut self.contributions[0];
            widths.min_content = style.box_sizing.border_size(width, edges) - edges;
            widths.max_content = widths.max_content.max(widths.min_content);
        }
    }

    /// How far the lines reach across. One within a unit of its offer fits.
    #[inline]
    fn reach(&self) -> U {
        let past = self.widest_line > self.size[0] + U::from_raw(1);
        if past {
            self.widest_line
        } else {
            self.size[0]
        }
    }

    /// Whether lines reach past the box.
    #[inline]
    fn overflows(&self) -> bool {
        self.reach() > self.size[0] || self.contributions[1].max_content > self.size[1]
    }

    fn cacheable(&self, width: Option<U>) -> bool {
        self.ratio.is_none()
            && self.has_natural_size
            && self.contributions[1].min_content == self.contributions[1].max_content
            && (width.is_some() || self.size[0] == self.contributions[0].max_content)
    }

    pub(crate) fn valid(&self, known: [Option<U>; 2]) -> bool {
        self.ratio.is_none_or(|r| r.is_finite() && r > 0.)
            && (0..2).all(|a| {
                let pair = self.contributions[a];
                self.size[a] >= ZERO
                    && known[a].is_none_or(|v| v == self.size[a])
                    && pair.min_content >= ZERO
                    && pair.min_content <= pair.max_content
            })
    }
}

fn ratio_components(ratio: f64, size: [U; 2]) -> Option<[U; 2]> {
    let [inline, block] = size;
    (inline > ZERO && block > ZERO && ratio == inline.to_f64() / block.to_f64()).then_some(size)
}

fn transfer_natural(
    ratio: f64,
    components: Option<[U; 2]>,
    axis: usize,
    from: U,
) -> Result<U, UnitDiagnostic> {
    if let Some(parts) = components {
        let [num, den] = [parts[1 - axis].raw(), parts[axis].raw()].map(i64::from);
        return Ok(mul_div(from, num, den, Rounding::Trunc).0);
    }
    let from = from.to_f64();
    let scaled = if axis == 0 {
        from / ratio
    } else {
        from * ratio
    };
    U::saturating_from_f64(scaled, Rounding::Trunc)
}

/// Deterministic fixed metrics, optionally related by a natural content-box ratio.
impl MeasureLeaf for LeafMetrics {
    fn measure(&self, known: [Option<U>; 2]) -> Result<LeafMetrics, LeafFailure> {
        let mut answer = *self;
        if !self.valid([None; 2]) {
            return Err(LeafFailure::InvalidReply);
        }
        for axis in 0..2 {
            if let Some(v) = known[axis] {
                answer.size[axis] = v;
                if let Some(ratio) = self.ratio.filter(|_| known[1 - axis].is_none()) {
                    answer.size[1 - axis] =
                        transfer_natural(ratio, ratio_components(ratio, self.size), axis, v)
                            .map_err(|_| LeafFailure::InvalidReply)?;
                    answer.contributions[1 - axis] = MinMaxSizes::fixed(answer.size[1 - axis]);
                }
            }
        }
        Ok(answer)
    }
}

type Source = Rc<dyn MeasureLeaf>;

/// A refused post: the node was written after the epoch the measurement cites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeafSuperseded;

/// Each measured node's posted source, or `None` while the node awaits a post
/// for its current font. The first post creates it, so a tree that measures no
/// leaf carries no table and links none of this.
pub(crate) trait LeafTable {
    fn get(&self, node: NodeKey) -> Option<Option<&Source>>;
    fn set(&mut self, node: NodeKey, entry: Option<Option<Source>>);
    fn save(&mut self, node: NodeKey) -> bool;
    fn saved(&self, i: usize) -> &Source;
    fn restore(&mut self, node: NodeKey, was_present: bool);
    fn clear_saved(&mut self, keep: usize);
    fn retire_saved(&mut self) -> bool;
}

#[derive(Default)]
struct MeasuredLeaves {
    entries: crate::pages::Pages<Option<Source>>,
    // Posted and awaiting entries in undo order. The job records only membership.
    saved: Vec<Option<Source>>,
}

impl LeafTable for MeasuredLeaves {
    fn get(&self, node: NodeKey) -> Option<Option<&Source>> {
        self.entries.get(&node).map(Option::as_ref)
    }
    fn set(&mut self, node: NodeKey, entry: Option<Option<Source>>) {
        match entry {
            Some(entry) => self.entries.insert(node, entry),
            None => self.entries.remove(&node),
        };
    }
    fn saved(&self, i: usize) -> &Source {
        self.saved[i].as_ref().unwrap()
    }
    fn save(&mut self, node: NodeKey) -> bool {
        let Some(entry) = self.entries.get(&node) else {
            return false;
        };
        self.saved.push(entry.clone());
        true
    }
    fn restore(&mut self, node: NodeKey, was_present: bool) {
        let entry = was_present.then(|| self.saved.pop().expect("saved measured leaf"));
        self.set(node, entry);
    }
    fn retire_saved(&mut self) -> bool {
        self.saved.pop().is_some()
    }
    fn clear_saved(&mut self, keep: usize) {
        if self.saved.capacity() > keep {
            self.saved = Vec::new();
        } else {
            self.saved.clear();
        }
    }
}

/// Whether `new` is the source a box has: posting it again changes nothing.
fn same_source(current: Option<Option<&Source>>, new: Option<&Source>) -> bool {
    match (current, new) {
        (None, None) => true,
        (Some(Some(old)), Some(new)) => core::ptr::addr_eq(Rc::as_ptr(old), Rc::as_ptr(new)),
        _ => false,
    }
}

impl SimpleTree {
    /// Whether `source` is the one `node` has.
    #[cfg(debug_assertions)]
    pub(crate) fn has_source(&self, node: NodeKey, source: Option<&Source>) -> bool {
        same_source(self.leaves.as_ref().and_then(|t| t.get(node)), source)
    }

    /// Post the host's measurement of `node`, taken against the node as it
    /// stood at `measured_at` (its epoch when the host read it), or `None` when
    /// the node is no longer a measured leaf. A post that cites an older epoch
    /// is refused, so a late write cannot replace newer metrics; reposting the
    /// installed source, or absence, changes nothing.
    pub fn set_measured_leaf(
        &mut self,
        node: NodeKey,
        measured_at: Epoch,
        source: Option<Source>,
    ) -> Result<(), LeafSuperseded> {
        assert!(self.contains(node), "measured leaf requires a live node");
        let current = self.leaves.as_ref().and_then(|t| t.get(node));
        let was = current.is_some();
        if same_source(current, source.as_ref()) {
            return Ok(());
        }
        if measured_at != self.epoch(node) {
            return Err(LeafSuperseded);
        }
        let old_final = current.and_then(|c| c.as_ref().map(|s| s.natural_block_is_final()));
        self.install_leaf(node, source, was, old_final);
        self.touch(node);
        Ok(())
    }

    /// Replace an existing measured leaf's source without walking ancestor epochs.
    /// Returns `true` when table membership (and therefore `SubtreeDeps`) did not
    /// change, so only `node`'s local epoch was bumped.
    pub fn replace_measured_leaf_local(&mut self, node: NodeKey, source: Option<Source>) -> bool {
        assert!(self.contains(node), "measured leaf requires a live node");
        let current = self.leaves.as_ref().and_then(|t| t.get(node));
        let was = current.is_some();
        if same_source(current, source.as_ref()) {
            return true;
        }
        let old_final = current.and_then(|c| c.as_ref().map(|s| s.natural_block_is_final()));
        let local = self.install_leaf(node, source, was, old_final);
        self.touch_local(node);
        local
    }

    fn install_leaf(
        &mut self,
        node: NodeKey,
        source: Option<Source>,
        was: bool,
        old_final: Option<bool>,
    ) -> bool {
        let present = source.is_some();
        let new_final = source.as_ref().map(|s| s.natural_block_is_final());
        let was_unfinal = was && old_final != Some(true);
        let now_unfinal = present && new_final != Some(true);
        self.leaves
            .get_or_insert_with(|| Box::<MeasuredLeaves>::default())
            .set(node, source.map(Some));
        if was != present {
            self.set_node_has_leaf(node, present);
            if !present {
                self.refresh_node_flags(node, None);
            }
        }
        if was != present || old_final != new_final {
            self.bump_natural_gen();
        }
        if was != present || was_unfinal != now_unfinal {
            let reads_d = |on: bool| SubtreeDeps {
                available_block: u32::from(on),
                ..Default::default()
            };
            let reads_h = |unfinal: bool| SubtreeHints {
                unproven_natural_height: u32::from(unfinal),
                ..Default::default()
            };
            self.adjust(
                Some(node),
                reads_d(was),
                reads_d(present),
                reads_h(was_unfinal),
                reads_h(now_unfinal),
            );
        }
        was == present
    }

    /// The source posted for `node`'s current inputs, if any.
    pub fn measured_leaf(&self, node: NodeKey) -> Option<&Source> {
        self.leaves.as_ref()?.get(node)?
    }
}

struct LeafFrame {
    source: Option<Source>,
    space: ConstraintSpace,
    query: Query,
}

/// Project the formatting parent's offer into the question before cache lookup.
pub(crate) fn apply_block_offer(
    tree: &dyn LayoutTree,
    node: NodeKey,
    space: &mut ConstraintSpace,
) -> Result<(), LayoutRefusal> {
    let Available::Definite(width) = space.available[0] else {
        return Ok(());
    };
    if space.fixed[0].is_some() || !tree.has_measured_leaf(node) {
        return Ok(());
    }
    let style = tree.style(node);
    if style.size[0].is_intrinsic_keyword()
        || style.aspect_ratio.is_some()
        || matches!(style.position, Position::Absolute | Position::Fixed)
    {
        return Ok(());
    }
    let calc = tree.calc_table();
    let automatic = resolve_length(style.size[0], space.percent_basis[0], calc)?.is_none();
    let ignored = space.ignore_own_size[0];
    let fills = if style.leaf_sizing == LeafSizing::BlockText {
        // An aligned box with a keyword limit fits its content instead.
        let fits = space.auto_inline == AutoInline::FitContent && style.has_intrinsic_bounds(0);
        automatic && !ignored && !fits
    } else {
        automatic || ignored
    };
    if fills && fills_block(tree, node, style) {
        space.fixed[0] = Some((width, Definite(true)));
    }
    Ok(())
}

/// Whether a leaf's automatic inline size fills its offer, as a block's does in block flow.
fn fills_block(tree: &dyn LayoutTree, node: NodeKey, style: &BoxStyle) -> bool {
    let can_fill = match style.leaf_sizing {
        LeafSizing::BlockText => style.float == FloatSide::None,
        LeafSizing::Block { .. } => true,
        _ => false,
    };
    can_fill
        && tree.parent(node).is_none_or(|p| {
            matches!(
                tree.style(p).display,
                Display::Block | Display::FlowRoot | Display::InlineBlock
            )
        })
}

pub(crate) fn frame(kind: &QuestionKind, source: Option<Source>) -> Box<dyn SolverFrame> {
    let (space, query) = match kind {
        QuestionKind::Intrinsic(i) => (
            i.constraint_space(),
            Query::Intrinsic {
                max_content_only: i.max_content_only,
            },
        ),
        QuestionKind::Measure(s) | QuestionKind::Layout(s) => (*s, Query::Box),
    };
    Box::new(LeafFrame {
        source,
        space,
        query,
    })
}

pub(crate) fn answer_inline(
    kind: &QuestionKind,
    source: Option<&dyn MeasureLeaf>,
    ctx: &StepContext<'_>,
    epoch: Epoch,
    memos: &mut Pages<LeafMemo>,
    budget: &mut Budget,
) -> Result<FrameAnswer, LayoutRefusal> {
    match kind {
        QuestionKind::Intrinsic(i) => {
            let space = i.constraint_space();
            let query = Query::Intrinsic {
                max_content_only: i.max_content_only,
            };
            answer(source, &space, query, ctx, epoch, Some(memos), budget)
        }
        QuestionKind::Measure(space) | QuestionKind::Layout(space) => {
            answer(source, space, Query::Box, ctx, epoch, Some(memos), budget)
        }
    }
}

#[inline(never)]
fn read_memoized_miss(
    source: Option<&dyn MeasureLeaf>,
    ctx: &StepContext<'_>,
    env: EnvRevision,
    epoch: Epoch,
    known: [Option<U>; 2],
    memos: &mut Pages<LeafMemo>,
) -> Result<LeafMetrics, LayoutRefusal> {
    let m = read(source, ctx, known)?;
    if let Some(source) = source.filter(|_| m.cacheable(known[0])) {
        if !(m.overflows() && shows_overflow(source, ctx.tree, ctx.node)) {
            let inv =
                known[0].and_then(|_| invariant_from(source, ctx.tree, ctx.node, m.widest_line));
            record_memo(memos.current(ctx.node, epoch, env), known, &m, inv);
        }
    }
    Ok(m)
}

/// Whether lines that reach past the box show there.
#[cold]
pub fn shows_overflow(source: &dyn MeasureLeaf, tree: &dyn LayoutTree, node: NodeKey) -> bool {
    source.text_can_overflow() && tree.style(node).overflow.contains(&Overflow::Visible)
}

/// The inline size from which a memoized answer holds. Below its longest line, text that
/// shows reaches past the box by another amount at each size.
fn invariant_from(
    source: &dyn MeasureLeaf,
    tree: &dyn LayoutTree,
    node: NodeKey,
    line: U,
) -> Option<U> {
    let floor = source.width_invariant_from()?;
    Some(if floor < line && shows_overflow(source, tree, node) {
        line
    } else {
        floor
    })
}

/// Measures a `natural_block_is_final()` leaf using the session `LeafMemo` cache.
/// Returns `(min_w, max_w, nat_h, baseline)` (with `min_w == max_w == w` when `known[0]` is `Some(w)`),
/// or `None` for text that shows outside its box: only the general solver reports its overflow.
#[inline(never)]
pub fn measure_leaf_cached(
    tree: &dyn LayoutTree,
    node: NodeKey,
    src: &dyn MeasureLeaf,
    env: EnvRevision,
    known: [Option<U>; 2],
    leaf_memos: &mut Pages<LeafMemo>,
) -> Option<(U, U, U, Option<U>)> {
    let epoch = tree.epoch(node);
    let hit = leaf_memos
        .get(&node)
        .filter(|m| m.epoch == epoch && m.env == env)
        .and_then(|m| lookup_memo(m, Some(src), known, false));
    let fits = |m: &LeafMetrics| !(m.overflows() && shows_overflow(src, tree, node));
    let measure = || {
        let mut m = src.measure(known).ok()?;
        if m.compresses {
            m.compress(tree, node);
        }
        let m = Some(m).filter(|m| m.cacheable(known[0]) && fits(m))?;
        let inv = known[0].and_then(|_| invariant_from(src, tree, node, m.widest_line));
        record_memo(leaf_memos.current(node, epoch, env), known, &m, inv);
        Some(m)
    };
    let m = hit.or_else(measure).filter(fits)?;
    Some((
        known[0].unwrap_or(m.contributions[0].min_content),
        known[0].unwrap_or(m.contributions[0].max_content),
        m.contributions[1].max_content,
        m.baseline,
    ))
}

/// A `natural_block_is_final()` leaf's unconstrained `(min_w, max_w, nat_h, baseline)`,
/// with `min_w` only when it is known without a host question: a source that answers
/// `unwrapped_text()` is asked for no minimum, and an invalid answer refuses. Any other
/// source is measured in full.
#[inline(never)]
pub fn measure_leaf_natural(
    tree: &dyn LayoutTree,
    node: NodeKey,
    src: &dyn MeasureLeaf,
    env: EnvRevision,
    leaf_memos: &mut Pages<LeafMemo>,
) -> Result<Option<(Option<U>, U, U, Option<U>)>, LeafFailure> {
    let epoch = tree.epoch(node);
    if let Some(m) = leaf_memos.get(&node).filter(|m| {
        m.epoch == epoch
            && m.env == env
            && m.max_w != NO_LEAF_UNIT
            && baseline_safe(m.nat_baseline, m.nat_block_cap, None)
    }) {
        let h = U::from_raw(m.nat_h);
        let min = (m.min_w != NO_LEAF_UNIT).then(|| U::from_raw(m.min_w));
        return Ok(Some((
            min,
            U::from_raw(m.max_w),
            h,
            memo_baseline(m.nat_baseline),
        )));
    }
    if let Some([w, h, b]) = src.unwrapped_text()? {
        if w < ZERO || b < ZERO || b > h {
            return Err(LeafFailure::InvalidReply);
        }
        let memo = leaf_memos.current(node, epoch, env);
        (
            memo.max_w,
            memo.nat_h,
            memo.nat_baseline,
            memo.nat_block_cap,
        ) = (w.raw(), h.raw(), b.raw(), NO_LEAF_UNIT);
        if let Some(floor) = invariant_from(src, tree, node, w).filter(|&f| f < w) {
            memo.invariant_from = floor.raw();
        }
        return Ok(Some((None, w, h, Some(b))));
    }
    let measured = measure_leaf_cached(tree, node, src, env, [None, None], leaf_memos);
    Ok(measured.map(|(min, max, h, b)| (Some(min), max, h, b)))
}

struct LeafConstraints {
    min: [U; 2],
    max: [U; 2],
    known: [Option<U>; 2],
}

impl LeafConstraints {
    fn new(
        style: &BoxStyle,
        space: &ConstraintSpace,
        edges: [U; 2],
        calc: &CalcTable,
        intrinsic_query: bool,
        content_block: Option<U>,
    ) -> Result<Self, UnitDiagnostic> {
        let resolve_axis = |values: [LengthValue; 2]| -> Result<_, UnitDiagnostic> {
            let mut out = [None; 2];
            for a in 0..2 {
                let size = if values[a].is_stretch() {
                    space.border_size(style, a, values[a], edges[a], calc)?
                } else {
                    resolve_length(values[a], space.percent_basis[a], calc)?
                        .map(|v| style.specified_border_size(v, a, edges[a]))
                };
                out[a] = size.map(|v| v - edges[a]);
            }
            Ok(out)
        };
        let specified = if style.size == [LengthValue::Auto; 2] {
            [None; 2]
        } else {
            resolve_axis(style.size)?
        };
        let mut min = if (style.min_size[0] == LengthValue::Auto || style.min_size[0].is_zero_px())
            && (style.min_size[1] == LengthValue::Auto || style.min_size[1].is_zero_px())
        {
            [ZERO; 2]
        } else {
            let mut min = resolve_axis(style.min_size)?;
            for a in 0..2 {
                if min[a].is_none() {
                    min[a] = space
                        .border_minimum(style, a, edges[a], calc)?
                        .map(|v| v - edges[a]);
                }
            }
            min.map(Option::unwrap_or_default)
        };
        if intrinsic_query && style.leaf_sizing.is_replaced() && space.percent_basis[0].is_none() {
            if let Some(v) = resolve_length(style.min_size[0], Some(ZERO), calc)? {
                min[0] = style.box_sizing.border_size(v, edges[0]) - edges[0];
            }
        }
        let mut max = if style.max_size == [LengthValue::Auto; 2] {
            [U::MAX; 2]
        } else {
            resolve_axis(style.max_size)?.map(|v| v.unwrap_or(U::MAX))
        };
        if let Some(content) = content_block {
            if style.min_size[1].is_intrinsic_keyword() {
                min[1] = content;
            }
            if style.max_size[1].is_intrinsic_keyword() {
                max[1] = content;
            }
        }
        for a in 0..2 {
            if space.ignore_own_bounds[a] {
                (min[a], max[a]) = (ZERO, U::MAX);
            }
        }
        let clamp = |a: usize, v: U| v.min(max[a]).max(min[a]);
        let mut known = [0, 1].map(|a| {
            space.fixed[a]
                .map(|(v, _)| clamp(a, (v - edges[a]).max(ZERO)))
                .or_else(|| {
                    specified[a]
                        .filter(|_| !space.ignore_own_size[a])
                        .map(|v| clamp(a, v))
                })
        });
        // An out-of-flow box is offered its shrink-to-fit width (CSS Positioned Layout 3
        // §5.1), so its text wraps there.
        if known[0].is_none()
            && matches!(style.position, Position::Absolute | Position::Fixed)
            && !intrinsic_query
            && !style.leaf_sizing.is_replaced()
            && !style.size[0].is_intrinsic_keyword()
            && (known[1].is_none() || style.aspect_ratio.is_none())
        {
            if let Available::Definite(v) = space.available[0] {
                known[0] = Some(clamp(0, (v - edges[0]).max(ZERO)));
            }
        }
        Ok(Self { min, max, known })
    }
}

/// Measure a horizontal, non-replaced leaf whose natural block size is final.
/// The returned size includes the edges. The baseline is relative to the content.
pub fn measure_simple_leaf(
    tree: &dyn LayoutTree,
    node: NodeKey,
    src: &dyn MeasureLeaf,
    space: &ConstraintSpace,
    edges: [U; 2],
    memos: &mut Pages<LeafMemo>,
) -> Option<([U; 2], Option<U>, HeightProof)> {
    let style = tree.style(node);
    if style.has_intrinsic_bounds(1) && !space.ignore_own_bounds[1] {
        return None;
    }
    let LeafConstraints { min, max, known } =
        LeafConstraints::new(style, space, edges, tree.calc_table(), false, None).ok()?;
    let mut measure = |sizes| measure_leaf_cached(tree, node, src, space.env, sizes, memos);
    let (_, natural_width, mut natural_height, mut baseline) = measure(known)?;
    let width = natural_width.min(max[0]).max(min[0]);
    if width != natural_width {
        (_, _, natural_height, baseline) = measure([Some(width), known[1]])?;
    }
    let height = known[1].unwrap_or_else(|| natural_height.min(max[1]).max(min[1]));
    if known[1].is_none() && height != natural_height {
        baseline = measure([Some(width), Some(height)])?.3;
    }
    let proof = if known[1].is_some() && space.fixed[1].is_none_or(|(_, d)| d.0) {
        HeightProof::Definite
    } else {
        HeightProof::Measured
    };
    Some(([width + edges[0], height + edges[1]], baseline, proof))
}

#[inline(never)]
fn read_memoized(
    source: Option<&dyn MeasureLeaf>,
    ctx: &StepContext<'_>,
    env: EnvRevision,
    epoch: Epoch,
    known: [Option<U>; 2],
    allow_definite_reuse: bool,
    memos: Option<&mut Pages<LeafMemo>>,
) -> Result<LeafMetrics, LayoutRefusal> {
    let style = ctx.tree.style(ctx.node);
    // A memo holds what the host said, which is not the size of a contained object.
    let can_memo = !matches!(style.leaf_sizing, LeafSizing::Block { .. })
        && source.is_some_and(|s| s.natural_block_is_final())
        && contained_object(style).is_none();
    let Some(memos) = memos.filter(|_| can_memo) else {
        return read(source, ctx, known);
    };
    if let Some(hit) = memos
        .get(&ctx.node)
        .filter(|m| m.epoch == epoch && m.env == env)
        .and_then(|m| lookup_memo(m, source, known, allow_definite_reuse))
    {
        return Ok(hit);
    }
    read_memoized_miss(source, ctx, env, epoch, known, memos)
}

#[cold]
#[inline(never)]
fn read_em_block(
    em: [u8; 2],
    ctx: &StepContext<'_>,
    known: [Option<U>; 2],
) -> Result<LeafMetrics, LayoutRefusal> {
    let font = f64::from(ctx.tree.text_style(ctx.node).font.size);
    let size = |a: usize| U::saturating_from_f64(f64::from(em[a]) * font, Rounding::Trunc);
    let mut answer = LeafMetrics::fixed([size(0)?, size(1)?]);
    for (size, known) in answer.size.iter_mut().zip(known) {
        *size = known.unwrap_or(*size);
    }
    Ok(answer)
}

/// The size overrides of a replaced object under size containment.
#[inline]
fn contained_object(style: &BoxStyle) -> Option<&SizeContainment> {
    if !style.leaf_sizing.is_replaced() {
        return None;
    }
    style.size_containment()
}

#[inline(never)]
fn read(
    source: Option<&dyn MeasureLeaf>,
    ctx: &StepContext<'_>,
    known: [Option<U>; 2],
) -> Result<LeafMetrics, LayoutRefusal> {
    let style = ctx.tree.style(ctx.node);
    if let LeafSizing::Block { em } = style.leaf_sizing {
        return read_em_block(em, ctx, known);
    }
    // CSS Containment 2 §3.1 removes the object's natural ratio as well as
    // its dimensions. The host is still asked, at the size this leaves, for
    // the object's baseline.
    let contained = contained_object(style)
        .map(|size| {
            let inner = [size.inline, size.block].map(|size| size.unwrap_or(ZERO));
            LeafMetrics::fixed(inner).measure(known)
        })
        .transpose()
        .map_err(LayoutRefusal::Leaf)?;
    let known = contained.map_or(known, |object| object.size.map(Some));
    let mut answer = source
        .ok_or(LeafFailure::Unavailable)
        .and_then(|source| source.measure(known))
        .map_err(LayoutRefusal::Leaf)?;
    if answer.compresses {
        answer.compress(ctx.tree, ctx.node);
    }
    if !answer.valid(known) {
        return Err(LayoutRefusal::Leaf(LeafFailure::InvalidReply));
    }
    Ok(contained.map_or(answer, |object| LeafMetrics {
        baseline: answer.baseline,
        ..object
    }))
}

#[cold]
#[inline(never)]
fn check_unsupported_measurement(text: &TextStyle, writing: Writing) -> Result<(), LayoutRefusal> {
    if let Some(name) = text
        .properties
        .as_ref()
        .and_then(|props| props.unsupported_measurement(text, writing))
    {
        return Err(LayoutRefusal::UnlinkedSolver(name));
    }
    Ok(())
}

/// What a leaf is asked: an intrinsic contribution, or a box in a space.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Query {
    Intrinsic { max_content_only: bool },
    Box,
}

#[inline(never)]
fn answer(
    source: Option<&dyn MeasureLeaf>,
    space: &ConstraintSpace,
    query: Query,
    ctx: &StepContext<'_>,
    epoch: Epoch,
    mut memos: Option<&mut Pages<LeafMemo>>,
    budget: &mut Budget,
) -> Result<FrameAnswer, LayoutRefusal> {
    let intrinsic_query = query != Query::Box;
    let info = ctx.tree.node_info(ctx.node);
    if !info.children.is_empty() || info.has_text {
        return Err(LayoutRefusal::Leaf(LeafFailure::HasChildren));
    }
    let style = info.style;
    if matches!(
        style.leaf_sizing,
        LeafSizing::BlockText | LeafSizing::Button
    ) {
        let text = ctx.tree.text_style(ctx.node);
        if text.properties.is_some() {
            check_unsupported_measurement(text, style.writing)?;
        }
    }
    let calc = ctx.tree.calc_table();
    let padding = resolve_nonneg_edges(&style.padding, space.padding_basis(), calc)?;
    let edges = edge_extents(style.writing, padding, style.padding_edge_inset());
    let content =
        if style.has_content_block_limits() && !intrinsic_query && !space.ignore_own_bounds[1] {
            Some(content_block(source, space, ctx, epoch, memos.as_deref_mut(), budget)? - edges[1])
        } else {
            None
        };
    let LeafConstraints { min, max, known } =
        LeafConstraints::new(style, space, edges, calc, intrinsic_query, content)?;
    let clamp = |a: usize, v: U| v.min(max[a]).max(min[a]);
    // Both sizes can be known and still not tell how far text reaches past them.
    let allow_definite_reuse = style.aspect_ratio.is_none()
        && !style.leaf_sizing.is_replaced()
        && !source.is_some_and(|source| source.text_can_overflow());
    let authored = AspectRatio::preferred(style.aspect_ratio)?
        .filter(|_| !style.leaf_sizing.ratio_from_host());
    let replaced = style.leaf_sizing.is_replaced();
    let intrinsic_bounds = !space.ignore_own_bounds[0] && style.has_intrinsic_bounds(0);
    let probe = if replaced
        && ((!space.ignore_own_bounds[1] && style.has_intrinsic_bounds(1))
            || (!space.ignore_own_size[1] && style.size[1].is_intrinsic_keyword()))
        && (known[0].is_none() || intrinsic_bounds)
    {
        // A host given a block target can transfer it through its own ratio
        // before we have fitted the limits or applied an authored ratio.
        [None; 2]
    } else if !replaced && intrinsic_bounds {
        // Constrained text reports the offered width as both contributions.
        [None, known[1]]
    } else {
        known
    };
    let publish =
        |size, text: &LeafMetrics| leaf_fragment(ctx, space, style, padding, size, text, known[1]);
    // A question that reads no min-content contribution takes the natural size
    // alone, so a text leaf asks its host for no minimum. A box offered a definite or
    // max-content inline size reads only the measured size.
    let reads_minimum = match query {
        Query::Intrinsic { max_content_only } => !max_content_only,
        Query::Box => space.available.contains(&Available::MinContent),
    };
    let mut natural = None;
    if !reads_minimum
        && probe == [None; 2]
        && !replaced
        && style.aspect_ratio.is_none()
        && !style.is_scroll_container()
        && !style.size[0].is_intrinsic_keyword()
        && !intrinsic_bounds
        && !matches!(style.leaf_sizing, LeafSizing::Block { .. })
    {
        if let Some(src) = source.filter(|s| s.natural_block_is_final()) {
            // A frame resumed without the job's memos measures into a scratch table.
            let mut scratch = Pages::default();
            let memos = memos.as_deref_mut().unwrap_or(&mut scratch);
            natural = measure_leaf_natural(ctx.tree, ctx.node, src, space.env, memos)
                .map_err(LayoutRefusal::Leaf)?;
        }
    }
    if let (Some((_, max_w, _, _)), true) = (natural, intrinsic_query) {
        return Ok(FrameAnswer::Intrinsic(MinMaxSizes {
            min_content: clamp(0, ZERO) + edges[0],
            max_content: clamp(0, max_w) + edges[0],
        }));
    }
    let mut measure = |constraints| {
        read_memoized(
            source,
            ctx,
            space.env,
            epoch,
            constraints,
            allow_definite_reuse,
            memos.as_deref_mut(),
        )
    };
    let answer = match natural {
        Some((_, w, h, baseline)) => LeafMetrics {
            baseline,
            ..LeafMetrics::fixed([w, h])
        },
        None => measure(probe)?,
    };
    let simple = !replaced
        && style.aspect_ratio.is_none()
        && answer.ratio.is_none()
        && !style.is_scroll_container()
        && !style.size[0].is_intrinsic_keyword()
        && !intrinsic_bounds;
    if !simple {
        return answer_complex(
            source,
            space,
            intrinsic_query,
            ctx,
            style,
            padding,
            edges,
            min,
            max,
            known,
            authored,
            answer,
            budget,
        );
    }
    if intrinsic_query {
        let intrinsic = answer.contributions[0];
        // Every path answers a max-content-only question with the same lower bound.
        let min_content = if reads_minimum {
            intrinsic.min_content
        } else {
            ZERO
        };
        return Ok(FrameAnswer::Intrinsic(MinMaxSizes {
            min_content: known[0].unwrap_or_else(|| clamp(0, min_content)) + edges[0],
            max_content: known[0].unwrap_or_else(|| clamp(0, intrinsic.max_content)) + edges[0],
        }));
    }
    let offered = |metrics: &LeafMetrics| {
        [0, 1].map(|a| match space.available[a] {
            Available::MinContent => metrics.contributions[a].min_content,
            Available::MaxContent => metrics.contributions[a].max_content,
            Available::Definite(_) => metrics.size[a],
        })
    };
    let requested = offered(&answer);
    let mut size = [0, 1].map(|a| known[a].unwrap_or_else(|| clamp(a, requested[a])) + edges[a]);
    let mut measured = answer;
    if known == [None; 2] {
        let used = [0, 1].map(|a| size[a] - edges[a]);
        let measured_at = [answer.size[0], requested[1]];
        if let Some(axis) = (0..2).find(|&a| used[a] != measured_at[a]) {
            let mut constrained = [None; 2];
            constrained[axis] = Some(used[axis]);
            measured = measure(constrained)?;
            let mut revised = offered(&measured);
            revised[axis] = used[axis];
            size = [0, 1].map(|a| known[a].unwrap_or_else(|| clamp(a, revised[a])) + edges[a]);
        }
    }
    let final_known = [0, 1].map(|a| Some(size[a] - edges[a]));
    if final_known.map(Option::unwrap) != measured.size {
        measured = measure(final_known)?;
    }
    Ok(publish(size, &measured))
}

/// The border-box height of the leaf at its used width, which its `min-content` and other
/// keyword limits in the block axis refer to (CSS Sizing 3 §5.2).
#[cold]
#[inline(never)]
fn content_block(
    source: Option<&dyn MeasureLeaf>,
    space: &ConstraintSpace,
    ctx: &StepContext<'_>,
    epoch: Epoch,
    memos: Option<&mut Pages<LeafMemo>>,
    budget: &mut Budget,
) -> Result<U, LayoutRefusal> {
    let mut space = space.clone();
    space.fixed[1] = None;
    space.ignore_own_size[1] = true;
    space.ignore_own_bounds[1] = true;
    let natural = answer(source, &space, Query::Box, ctx, epoch, memos, budget)?;
    let FrameAnswer::Layout(id) = natural else {
        unreachable!("a box question returns a layout")
    };
    let vertical = ctx.tree.style(ctx.node).writing.mode.is_vertical();
    let size = ctx.arena.with(id, |f| f.size);
    ctx.arena.release(id);
    Ok(if vertical { size.width } else { size.height })
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn answer_complex(
    source: Option<&dyn MeasureLeaf>,
    space: &ConstraintSpace,
    intrinsic_query: bool,
    ctx: &StepContext<'_>,
    style: &BoxStyle,
    padding: [U; 4],
    edges: [U; 2],
    mut min: [U; 2],
    mut max: [U; 2],
    mut known: [Option<U>; 2],
    authored: Option<AspectRatio>,
    mut answer: LeafMetrics,
    _budget: &mut Budget,
) -> Result<FrameAnswer, LayoutRefusal> {
    let calc = ctx.tree.calc_table();
    let replaced = style.leaf_sizing.is_replaced();
    let clamp_bounds = |a: usize, min: [U; 2], max: [U; 2], v: U| v.min(max[a]).max(min[a]);
    let available_inline = space.inline_offer().map(|v| (v - edges[0]).max(ZERO));
    let positioned = matches!(style.position, Position::Absolute | Position::Fixed);
    let natural = answer.ratio.filter(|_| authored.is_none());
    let natural_components = natural
        .filter(|_| replaced)
        .and_then(|ratio| ratio_components(ratio, answer.size));
    let has_ratio = natural.is_some() || authored.is_some();
    let cyclic_inline = intrinsic_query && replaced && space.percent_basis[0].is_none();
    let cyclic_preferred =
        cyclic_inline && !space.ignore_own_size[0] && style.size[0].reads_basis(calc);
    let cyclic_maximum =
        cyclic_inline && !space.ignore_own_bounds[0] && style.max_size[0].reads_basis(calc);
    let round_trip_default = cyclic_preferred && style.size[0].is_percentage_in(calc);
    if replaced && !answer.has_natural_size && has_ratio {
        answer.contributions[0].min_content = ZERO;
        if !style.size[0].reads_basis(calc) {
            answer.contributions[0].max_content = ZERO;
        }
    }
    let ratio_edges = if authored.is_some() && style.ratio_box_sizing() == BoxSizing::BorderBox {
        edges
    } else {
        [ZERO; 2]
    };
    let transfer = |axis: usize, value: U| -> Result<U, UnitDiagnostic> {
        let from = value + ratio_edges[axis];
        let vertical = style.writing.mode.is_vertical();
        let to_width = (axis == 1) ^ vertical;
        let to = match (natural, authored) {
            (Some(ratio), _) => transfer_natural(ratio, natural_components, axis, from)?,
            (None, Some(ratio)) => ratio.transfer(from, to_width),
            (None, None) => unreachable!("a ratio was selected"),
        };
        Ok((to - ratio_edges[1 - axis]).max(ZERO))
    };
    if intrinsic_query && !replaced && !has_ratio && style.uses_intrinsic_keyword(0) {
        let (preferred, specified) = if space.ignore_own_size[0] {
            (None, None)
        } else {
            (style.size[0].intrinsic_keyword(), known[0])
        };
        let sizes = answer.contributions[0].contribution(
            style,
            [min[0], max[0]],
            space.ignore_own_bounds[0],
            preferred,
            specified,
        );
        return Ok(FrameAnswer::Intrinsic(MinMaxSizes {
            min_content: sizes.min_content + edges[0],
            max_content: sizes.max_content + edges[0],
        }));
    }
    if replaced || style.uses_intrinsic_keyword(0) {
        // Fit the definite inline size before it supplies block limits.
        // Otherwise a constrained block size can determine the inline size.
        let ratio_only = replaced && has_ratio && !answer.has_natural_size;
        let inline_limits = answer.contributions[0].inline_limits(
            style,
            [min[0], max[0]],
            available_inline,
            space.ignore_own_bounds[0],
        );
        let natural_block = || {
            let inline = if ratio_only {
                available_inline.unwrap_or(ZERO)
            } else {
                answer.contributions[0].max_content
            };
            transfer(0, inline.min(inline_limits[1]).max(inline_limits[0]))
        };
        let pending_bounds =
            replaced && !space.ignore_own_bounds[1] && style.has_intrinsic_bounds(1);
        let order: &[usize] = if !replaced {
            &[0]
        } else if known[0].is_some() {
            &[0, 1]
        } else {
            &[1, 0]
        };
        for &axis in order {
            if !style.uses_intrinsic_keyword(axis) {
                continue;
            }
            let available = match space.available[axis] {
                Available::Definite(v) => Some((v - edges[axis]).max(ZERO)),
                Available::MinContent if !replaced => Some(ZERO),
                _ => None,
            };
            let sizes = match (axis, known[1 - axis]) {
                (_, block) if has_ratio && !replaced => {
                    let upper = match max[1] {
                        U::MAX => U::MAX,
                        max => transfer(1, max)?,
                    };
                    InlineTransfer {
                        size: block.map(|v| transfer(1, v)).transpose()?,
                        limits: [transfer(1, min[1])?, upper],
                        content_minimum: style.ratio_can_grow_to_content(0),
                    }
                    .apply(answer.contributions[0])
                }
                (0, Some(block))
                    if has_ratio
                        && answer.has_natural_size
                        && known[0].is_some()
                        && pending_bounds =>
                {
                    // The block target still depends on the inline fit. Start
                    // with the natural size, then transfer the fitted inline size.
                    let fit = BlockFit {
                        target: Some(block),
                        limits: [min[1], max[1]],
                    };
                    let block = fit.resolve(style, natural_block()?);
                    MinMaxSizes::fixed(transfer(1, block)?)
                }
                (_, Some(other)) if has_ratio => MinMaxSizes::fixed(transfer(1 - axis, other)?),
                // A ratio alone contributes zero during intrinsic measurement.
                // Leave the inline size automatic until layout has an offer.
                (0, None) if ratio_only => continue,
                (0, None) if replaced && has_ratio => {
                    let lower = transfer(1, min[1])?;
                    let upper = if max[1] == U::MAX {
                        U::MAX
                    } else if pending_bounds && style.min_size[1].is_intrinsic_keyword() {
                        transfer(1, max[1].max(natural_block()?))?
                    } else {
                        transfer(1, max[1])?
                    };
                    answer.contributions[0].constrained([lower, upper], None, None)
                }
                (1, None) if has_ratio => MinMaxSizes::fixed(natural_block()?),
                _ => answer.contributions[axis],
            };
            let keyword =
                |value: LengthValue| value.intrinsic_keyword()?.evaluate(sizes, available);
            if !space.ignore_own_bounds[axis] {
                if let Some(v) = keyword(style.min_size[axis]) {
                    min[axis] = min[axis].max(v);
                }
                if let Some(v) = keyword(style.max_size[axis]) {
                    max[axis] = max[axis].min(v);
                }
            }
            // Fit-content text contributes both endpoints until it has an offer.
            // A ratio-only block size follows the used inline size to avoid rounding twice.
            let fit_query = !replaced
                && intrinsic_query
                && style.size[axis] == LengthValue::Keyword(SizeKeyword::FitContent);
            if !space.ignore_own_size[axis] && !fit_query && !(axis == 1 && ratio_only) {
                known[axis] = known[axis].or_else(|| keyword(style.size[axis]));
            }
            known[axis] = known[axis].map(|v| clamp_bounds(axis, min, max, v));
        }
    }
    if has_ratio && !replaced {
        // The block solver's steps for a preferred ratio (CSS Sizing 4 §§5.1–5.2).
        let mut size = known;
        let mut grows = [false; 2];
        if size == [None; 2] && !space.ignore_own_size[0] {
            if style.min_size[1] != LengthValue::Auto {
                min[0] = clamp_bounds(0, min, max, transfer(1, min[1])?);
            }
            if max[1] != U::MAX {
                max[0] = max[0].min(transfer(1, max[1])?.max(min[0]));
            }
        }
        let clamp = |a: usize, v: U| clamp_bounds(a, min, max, v);
        if let ([None, Some(block)], false) = (size, space.ignore_own_size[0]) {
            size[0] = Some(clamp(0, transfer(1, block)?));
            grows[0] = style.automatic_content_minimum(0);
        }
        let content = if size[0].is_none() || grows[0] {
            read(source, ctx, [None; 2])?.contributions[0]
        } else {
            answer.contributions[0]
        };
        let inline = |content: U| match size[0] {
            Some(size) if grows[0] => size.max(clamp(0, content)),
            Some(size) => size,
            None => clamp(0, content),
        };
        let least = inline(content.min_content);
        if intrinsic_query {
            return Ok(FrameAnswer::Intrinsic(MinMaxSizes {
                min_content: least + edges[0],
                max_content: size[0].map_or_else(|| inline(content.max_content), |_| least)
                    + edges[0],
            }));
        }
        let width = match (size[0], available_inline) {
            (None, Some(offer)) if fills_block(ctx.tree, ctx.node, style) => clamp(0, offer),
            (None, Some(offer)) => inline(content.max_content.min(offer).max(content.min_content)),
            (None, None) if space.available[0] == Available::MaxContent => {
                inline(content.max_content)
            }
            _ => least,
        };
        let mut measured = read(source, ctx, [Some(width), None])?;
        let transferred = transfer(0, width)?;
        let limited = space.fit_ratio_block(style, size[1], [min[1], max[1]], || Some(transferred));
        let height = match limited.or(size[1]) {
            Some(height) => height,
            None => {
                let height = clamp(1, transferred);
                if space.ratio_block_grows_to_content(style) {
                    height.max(clamp(1, measured.size[1]))
                } else {
                    height
                }
            }
        };
        if measured.size != [width, height] {
            measured = read(source, ctx, [Some(width), Some(height)])?;
        }
        return Ok(leaf_fragment(
            ctx,
            space,
            style,
            padding,
            [width + edges[0], height + edges[1]],
            &measured,
            known[1],
        ));
    }
    let clamp = |a: usize, v: U| clamp_bounds(a, min, max, v);
    let size_for = |inline: U, block: U| -> Result<[U; 2], LayoutRefusal> {
        let mut size = [known[0].unwrap_or(inline), known[1].unwrap_or(block)];
        if has_ratio {
            if known[0].is_none() && known[1].is_some() {
                size[0] = transfer(1, size[1])?;
            } else if known[1].is_none() {
                if !answer.has_natural_size && known[0].is_none() {
                    size[0] = size[0].max(transfer(1, ZERO)?);
                }
                size[0] = clamp(0, size[0]);
                size[1] = transfer(0, size[0])?;
                let block = clamp(1, size[1]);
                if known[0].is_none()
                    && (block != size[1]
                        || replaced
                            && (answer.has_natural_size || positioned || round_trip_default))
                {
                    size[0] = transfer(1, block)?;
                }
            }
        }
        Ok([0, 1].map(|a| known[a].unwrap_or_else(|| clamp(a, size[a])) + edges[a]))
    };
    let intrinsic = answer.contributions[0];
    if intrinsic_query {
        let min_content = if cyclic_preferred || cyclic_maximum {
            #[cfg(debug_assertions)]
            {
                _budget.layout_work.cyclic_leaf_preferred += u32::from(cyclic_preferred);
                _budget.layout_work.cyclic_leaf_maxima += u32::from(cyclic_maximum);
            }
            min[0] + edges[0]
        } else {
            size_for(intrinsic.min_content, answer.size[1])?[0]
        };
        return Ok(FrameAnswer::Intrinsic(MinMaxSizes {
            min_content,
            max_content: size_for(intrinsic.max_content, answer.size[1])?[0],
        }));
    }
    let offered = |metrics: &LeafMetrics| {
        [0, 1].map(|a| match space.available[a] {
            Available::MinContent => metrics.contributions[a].min_content,
            Available::MaxContent => metrics.contributions[a].max_content,
            Available::Definite(_) if a == 0 && !metrics.has_natural_size && has_ratio => {
                available_inline.unwrap()
            }
            Available::Definite(_) if a == 0 && space.auto_inline == AutoInline::FitContent => {
                available_inline
                    .unwrap()
                    .min(intrinsic.max_content)
                    .max(intrinsic.min_content)
            }
            Available::Definite(_) => metrics.size[a],
        })
    };
    let requested = offered(&answer);
    let mut size = size_for(requested[0], requested[1])?;
    let mut measured = answer;
    if !has_ratio && (known == [None; 2] || known[0].is_some_and(|w| w != answer.size[0])) {
        let used = [0, 1].map(|a| size[a] - edges[a]);
        let measured_at = [answer.size[0], requested[1]];
        if let Some(axis) = (0..2).find(|&a| used[a] != measured_at[a]) {
            let mut constrained = known;
            constrained[axis] = Some(used[axis]);
            measured = read(source, ctx, constrained)?;
            let mut revised = offered(&measured);
            revised[axis] = used[axis];
            size = size_for(revised[0], revised[1])?;
        }
    }
    let final_known = [0, 1].map(|a| Some(size[a] - edges[a]));
    if final_known.map(Option::unwrap) != measured.size {
        measured = read(source, ctx, final_known)?;
    }
    Ok(leaf_fragment(
        ctx, space, style, padding, size, &measured, known[1],
    ))
}

/// The box with the lines that reach past it. A line wider than the box starts at the
/// box's start edge (CSS Text 3 §6.1).
#[cold]
#[inline(never)]
fn text_overflow(
    style: &BoxStyle,
    size: LayoutSize,
    [top, right, left]: [U; 3],
    measured: &LeafMetrics,
) -> LayoutRect {
    let inset = style.padding_edge_inset();
    let width = measured.reach();
    let text = LayoutSize {
        width,
        height: measured.contributions[1].max_content,
    };
    let x = match style.writing.direction {
        Direction::Ltr => left + inset.left,
        Direction::Rtl => size.width - right - inset.right - width,
    };
    let y = top + inset.top;
    let mut bounds = ScrollContent::default();
    bounds.include(border_box(text), LayoutPoint { x, y });
    bounds.border_overflow(size)
}

#[inline]
fn leaf_fragment(
    ctx: &StepContext<'_>,
    space: &ConstraintSpace,
    style: &BoxStyle,
    [top, right, bottom, left]: [U; 4],
    size: [U; 2],
    measured: &LeafMetrics,
    known_block: Option<U>,
) -> FrameAnswer {
    let border = style.padding_edge_inset();
    let block_start = match style.writing.mode {
        WritingMode::HorizontalTb => top + border.top,
        WritingMode::VerticalRl | WritingMode::SidewaysRl => right + border.right,
        WritingMode::VerticalLr | WritingMode::SidewaysLr => left + border.left,
    };
    let baseline = measured.baseline.map(|b| b + block_start);
    let [width, height] = if style.writing.mode.is_vertical() {
        [size[1], size[0]]
    } else {
        size
    };
    let size = LayoutSize { width, height };
    let scroll = style
        .is_scroll_container()
        .then(|| {
            ScrollContent::default().finish(style, size, space.writing.reversed_physical_axes())
        })
        .flatten();
    let source = || ctx.tree.leaf_source(ctx.node).flatten();
    let shows_text = measured.overflows()
        && style.writing.mode == WritingMode::HorizontalTb
        && source().is_some_and(|source| shows_overflow(&**source, ctx.tree, ctx.node));
    FrameAnswer::Layout(ctx.arena.insert(Fragment {
        node: ctx.node,
        key: ctx.key.unwrap(),
        size,
        overflow: if shows_text {
            text_overflow(style, size, [top, right, left], measured)
        } else {
            LayoutRect {
                width,
                height,
                ..Default::default()
            }
        },
        padding: LayoutSides {
            top,
            right,
            bottom,
            left,
        },
        border: style.border,
        scroll,
        baselines: Baselines {
            first: baseline,
            last: baseline,
        },
        bfc_block_offset: (!space.new_formatting_context).then(|| {
            space.bfc_offset.map_or(
                space.margin_strut.positive + space.margin_strut.negative,
                |p| p.y,
            )
        }),
        exclusions_out: space.exclusions.filter(|_| !space.new_formatting_context),
        proof: if known_block.is_some() && space.fixed[1].is_none_or(|(_, d)| d.0) {
            HeightProof::Definite
        } else {
            HeightProof::Measured
        },
        ..Default::default()
    }))
}

impl SolverFrame for LeafFrame {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        answer(
            self.source.as_deref(),
            &self.space,
            self.query,
            ctx,
            Epoch(0),
            None,
            budget,
        )
        .map_or_else(FrameStep::Refuse, FrameStep::Finish)
    }
}
