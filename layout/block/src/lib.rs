//! Resumable block and inline formatting (LLP 1186).
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use exact_layout::no_std_prelude::{self, *};
mod bands;
mod button;
mod button_scope;
pub use button_scope::check_button_contents;

// CSS Box Alignment 3 §9.1: flex and grid containers contribute their first
// baseline to the surrounding flow when one is available.
fn alignment_baseline(display: Display, baselines: Baselines) -> Option<LayoutUnit> {
    if display.is_flex_or_grid() {
        baselines.first.or(baselines.last)
    } else {
        baselines.last
    }
}

mod clamp;
mod content_alignment;
mod flow;
mod geometry;
mod inline;
mod inline_cache;
mod line_output;
mod logical;
mod lookahead;
mod margin_trim;
pub use margin_trim::BlockMarginTrim;
#[cfg(all(test, debug_assertions))]
mod overflow_seed;
#[cfg(all(test, debug_assertions))]
mod place_seed;
mod position;
pub mod positioned;
mod resume;
mod shaper;
mod simple_inline;
#[cfg(all(test, debug_assertions))]
mod work_seed;

pub use button::{button_fits, configure_button_content, ButtonFrame};
pub use clamp::{ClampFrame, ClampSizes};
use exact_layout::*;
pub use flow::requests_alignment;
use flow::Child;
pub use geometry::Metrics as BlockMetrics;
use geometry::*;
pub use geometry::{is_inline, positioned, separate as isolates_floats, sides, solver};
/// The published line records, read and cut by the columns crate.
pub mod lines {
    pub use super::line_output::{
        cut_lines, cut_lines_with_baselines, line_boxes, line_inline_extents,
    };
}
use alloc::collections::VecDeque;
use inline::InlineStep;
use positioned::{PositionedBox, PositionedStep};

/// A block rule a development build can leave out, so that a control family
/// captured from the pinned browser shows which of its matched controls
/// depend on it (LLP 1177.010 W1). A release build cannot leave one out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockRule {
    /// A block-level child of a right-to-left container is placed from its
    /// right content edge, an over-constrained one resolving on the left.
    RightToLeftPlacement,
    /// A right-to-left scroll container's scrollable overflow extends left
    /// from its right padding edge.
    RightToLeftOverflow,
    /// Margins adjoin through a block with an alignment as through any
    /// other block.
    AlignedBlockMargins,
    /// A positioned box that was inline-level takes its place in a line.
    InlineStaticPosition,
    /// A line of only positioned boxes' places is a phantom line.
    PlaceholderPhantomLine,
    /// A block-level positioned box on a line starts below it only when
    /// in-flow content precedes it from the line's inline-start side.
    BlockStaticPositionOnLine,
    /// An empty inline box before a block-level positioned box on a line
    /// is content before it: the box starts below the line.
    BoxBeforeBlockPlace,
    /// A positioned box's place is marked out of flow for the text engine,
    /// so a collapsible space before it at a line's end is trailing.
    SpaceBeforePlaceTrails,
    /// What follows the last child of a `display: contents` element is
    /// what follows the element.
    InlineFollowsContents,
    /// A block-level positioned box stays in the inline run whose in-flow
    /// inline content stands before it.
    InlineBeforePlaceKeepsIt,
    /// A block-level positioned box opens the inline run of the inline
    /// content that follows it.
    PlaceOpensItsRun,
    /// A `display: contents` sibling is inline content only where it holds
    /// some.
    InlineInsideContents,
    /// A `display: contents` element makes no box, so its own `position`
    /// places nothing: what it holds is read as its parent's content.
    ContentsMakesNoPlace,
    /// Once a block-level box in flow stands before it in its container,
    /// only the last positioned box before inline content opens that
    /// content's run.
    LastPlaceOpensItsRun,
    /// A block-level positioned box in an inline run is aligned about its
    /// static position.
    PlaceAlignedAboutItsPoint,
    /// A part of the text engine's place rule, in this frame's paragraphs.
    Place(exact_text::items::PlaceRule),
    /// A safe start exported to this containing block is held at the start
    /// of the space when the box overflows it.
    SafeStartHeld,
    /// A static midpoint outside this containing block leaves an empty
    /// space at the midpoint.
    CentredSpaceInContainingBlock,
    /// A static rectangle exported to this containing block is read from
    /// its exporter's inline start.
    StaticRectangleFromItsStart,
    /// A static position exported with an alignment to resolve is resolved
    /// in the space this containing block leaves around it, with this
    /// box's padding box and direction.
    StaticPositionInContainingBlock,
}

pub fn block_factory(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(BlockFrame::new(kind)))
}
pub fn register_block(registry: &mut SolverRegistry) {
    registry.block = block_factory;
}

/// Block flow with inline formatting and without the look-ahead that places
/// a positioned box beside inline content: a product whose plan lays out
/// text and positions no box registers this and links none of that
/// look-ahead. A positioned box whose place the look-ahead would decide is
/// refused as `UnlinkedSolver("place")`.
pub fn block_factory_without_places(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(BlockFrame::without_places(kind)))
}

/// Block flow without inline formatting: a product whose plan lays out no
/// text registers this and links none of the text crates. A box with text
/// or inline content is refused as `UnlinkedSolver("inline")`.
pub fn block_factory_without_inline(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(BlockFrame::without_inline(kind)))
}

/// Block flow for a tree that supplies all its text through measured leaves.
pub fn block_factory_with_measured_leaves(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(MeasuredBlockFrame::new(kind)))
}

/// Block flow for measured leaves with block and static-position alignment.
pub fn block_factory_with_measured_leaves_and_alignment(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    let mut frame = MeasuredBlockFrame::new(kind);
    frame.justify = Some(&flow::ALIGNMENT);
    Ok(Box::new(frame))
}

/// Block flow for measured leaves that always exports out-of-flow children to the caller
/// (used by multi-column wrappers that widen the container box before positioning children).
pub fn block_factory_with_measured_leaves_and_alignment_exporting_oof(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    let mut frame = MeasuredBlockFrame::new(kind);
    frame.justify = Some(&flow::ALIGNMENT);
    frame.export_all_oof = true;
    Ok(Box::new(frame))
}

/// The inline formatting phase of one run of inline content, linked only by
/// a frame built with it.
pub(crate) trait InlinePhase {
    fn step(
        &mut self,
        f: &mut MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        budget: &mut Budget,
        scan: &mut ScanText<'_>,
    ) -> InlineStep;
}

/// Starts the inline phase of a run at the frame's cursor and leaves the
/// frame in it: the box whose own text the run is, if any.
type InlineEntry = fn(&mut MeasuredBlockFrame, &StepContext<'_>, Option<NodeKey>);

/// Whether inline content follows the positioned child at the walk's
/// position, once its scan has ended (`MeasuredBlockFrame::inline_follows`): the
/// look-ahead, linked only by a frame registered with it.
type Follows = fn(&mut MeasuredBlockFrame, &StepContext<'_>) -> Option<bool>;
type ScanText<'a> = dyn FnMut(&dyn LayoutTree, NodeKey) -> Option<bool> + 'a;

#[derive(Default)]
pub(crate) enum QuestionTag {
    #[default]
    Layout,
    Measure,
    Intrinsic,
}

#[derive(Default)]
pub(crate) enum Phase {
    #[default]
    Init,
    Resume,
    ResumeAnswer,
    Children,
    MaxMeasure,
    NaturalWidth,
    Inline,
    Flow,
    Intrinsic(NodeKey),
    AlignContent,
    Position,
    Publish,
    Release,
}
enum FlowChild {
    Box(NodeKey),
    Text(NodeKey),
    Advanced,
    End,
}
struct Bubble {
    fragment: FragmentId,
    offset: LayoutPoint,
    index: usize,
}
/// Optional line policies supplied by the plan that links them.
pub type BandResolver = fn(
    &[ExclusionRect],
    LayoutPoint,
    LayoutUnit,
    LayoutUnit,
    LayoutUnit,
) -> Vec<(LayoutUnit, LayoutUnit)>;
pub struct BlockFrame {
    flow: MeasuredBlockFrame,
    text_checkpoint: Option<Box<TextScan>>,
}

#[derive(Default)]
pub(crate) struct BlockExtras {
    /// display: contents children being walked, with the next index in each.
    pub(crate) walk: Vec<(NodeKey, usize)>,
    pub(crate) refs: Vec<FragmentId>,
    pub(crate) root: Option<FragmentId>,
    pub(crate) owned_exclusions: Option<ExclusionSpaceId>,
    pub(crate) dirty_exclusions: bool,
    pub(crate) rects: Vec<ExclusionRect>,
    float_index: Option<Box<bands::FloatIndex>>,
    /// The top of the float that starts the earliest band a box or line has read.
    bands_from: Option<U>,
    pub(crate) pending_oof: VecDeque<OutOfFlow>,
    pub(crate) exported: Vec<OutOfFlow>,
    pub(crate) position: Option<Box<PositionedBox>>,
    pub(crate) bubbles: VecDeque<Bubble>,
    pub(crate) float_bottom: U,
    pub(crate) float_top: Option<U>,
    pub(crate) adjoining_floats: u8,
    pub(crate) clear_bottom: [Option<U>; 2],
    pub(crate) alignment: content_alignment::Alignment,
    pub(crate) scroll_content: Option<ScrollContent>,
    pub(crate) shared_chunks: u32,
    pub(crate) resume: Option<Box<dyn resume::Resuming>>,
}

impl BlockExtras {
    /// Indexes a few more floats. Returns whether any are left.
    fn index_floats(&mut self) -> bool {
        let index = self.float_index.get_or_insert_default();
        let end = (index.len + 16).min(self.rects.len());
        for i in index.len..end {
            index.append(&self.rects[..=i]);
        }
        end < self.rects.len()
    }
    // A query above the retained bands restarts at the last float top
    // strictly above it. Floats starting at the query share the new band.
    fn query_bands(&mut self, y: U) {
        if self.bands_from.is_some_and(|top| top <= y)
            || self.clear_bottom.iter().all(|&b| b <= Some(y))
        {
            return;
        }
        let earlier = self.rects.partition_point(|e| e.rect.y < y);
        self.bands_from = Some(self.rects[..earlier].last().map_or(U::MIN, |e| e.rect.y));
        self.dirty_exclusions = true;
    }
    fn record_edges(&mut self, e: ExclusionRect, origin: U) {
        let top = e.rect.y - origin;
        let side = usize::from(e.side != FloatSide::Left);
        self.float_top = self.float_top.max(Some(top));
        self.clear_bottom[side] = self.clear_bottom[side].max(Some(e.rect.y + e.rect.height));
    }
    fn add_float(&mut self, e: ExclusionRect, origin: U) {
        self.record_edges(e, origin);
        self.adjoining_floats |= 1 << usize::from(e.side != FloatSide::Left);
        self.float_bottom = self.float_bottom.max(e.rect.y + e.rect.height - origin);
        self.rects.push(e);
        self.dirty_exclusions = true;
    }
}

#[derive(Default)]
pub(crate) struct MeasuredBlockFrame {
    shape_bands: Option<BandResolver>,
    /// What the inline phase keeps for the frame between its runs, held
    /// opaquely: the frame's type names nothing of the text crates.
    held: Option<Box<dyn core::any::Any>>,
    /// The inline phase; none in a frame built without inline formatting.
    inline: Option<InlineEntry>,
    /// The look-ahead that places a positioned box beside inline content;
    /// none in a frame whose plan positions no box.
    follows: Option<Follows>,
    font_services: Option<Box<dyn Shaper>>,
    kind: QuestionTag,
    space: ConstraintSpace,
    metrics: Metrics,
    phase: Phase,
    index: usize,
    inline_run_index: u32,
    /// A block-level box in flow stands before the walk's position.
    after_block: bool,
    child: Option<Box<Child>>,
    paragraph: Option<Box<dyn InlinePhase>>,
    /// Inline alignment of block-level and positioned children, when built in.
    justify: Option<&'static flow::Alignment>,
    quirks_percentage_heights: bool,
    arena: Option<FragmentArena>,
    /// Exclusion probes of independent boxes: one per index query, one per
    /// rectangle a linear scan would read.
    #[cfg(debug_assertions)]
    exclusion_visits: u32,
    #[cfg(debug_assertions)]
    exclusion_reported: u32,
    children: ChildList,
    /// Rarely used float, out-of-flow, scroll, content-alignment, and contents state.
    pub(crate) extras: Option<Box<BlockExtras>>,
    cursor: LayoutSum,
    leading: MarginStrut,
    resolved_leading: U,
    pending: MarginStrut,
    cleared_end_margin: bool,
    adjoins: bool,
    separate: bool,
    has_content: bool,
    preceding_block: bool,
    own_text: bool,
    width: U,
    height: U,
    baselines: Baselines,
    intrinsics: MinMaxSizes,
    float_run: [U; 2],
    /// Peak `float_run[0] + float_run[1]` reached across preceding floats that
    /// were cleared before entering the next line/inline run.
    float_run_peak: U,
    lines: Option<Box<dyn line_output::PendingLines>>,
    overflow: LayoutRect,
    #[cfg(debug_assertions)]
    unused_overflow_folds: u32,
    pub(crate) measured: bool,
    pub(crate) independent: bool,
    export_all_oof: bool,
    /// Records translated by content alignment, counted where each moves.
    #[cfg(debug_assertions)]
    aligned_records: u32,
    /// A rule this development frame leaves out.
    #[cfg(debug_assertions)]
    omitted: Option<BlockRule>,
    /// Reads made to place positioned boxes in inline runs, not yet reported.
    #[cfg(debug_assertions)]
    place_reads: u32,
    #[cfg(all(test, debug_assertions))]
    place_excess: Option<place_seed::Excess>,
}
impl BlockFrame {
    pub fn new(kind: &QuestionKind) -> Self {
        let mut frame = Self::without_places(kind);
        frame.flow.follows = Some(MeasuredBlockFrame::inline_follows);
        frame
    }
    /// A frame with inline formatting whose plan positions no box: it links
    /// none of the look-ahead that places one beside inline content.
    pub fn without_places(kind: &QuestionKind) -> Self {
        let mut frame = Self::without_inline(kind);
        frame.flow.inline = Some(inline::paragraph);
        frame
    }
    /// The recording's integer line limit for a block containing only its own paragraph.
    pub fn with_paragraph_clamping(mut self) -> Self {
        self.flow.inline = Some(inline::clamped_paragraph);
        self
    }

    /// A frame that refuses inline content: it links no text crate.
    pub fn without_inline(kind: &QuestionKind) -> Self {
        Self {
            flow: MeasuredBlockFrame::new(kind),
            text_checkpoint: None,
        }
    }

    fn scan_raw_text(
        checkpoint: &mut Option<Box<TextScan>>,
        tree: &dyn LayoutTree,
        node: NodeKey,
    ) -> Option<bool> {
        if let Some(scan) = checkpoint {
            return scan.step(tree, node);
        }
        let mut scan = TextScan::default();
        let result = scan.step(tree, node);
        if result.is_none() {
            *checkpoint = Some(Box::new(scan));
        }
        result
    }

    /// Metrics, fallback, segmentation and capabilities for this frame's host.
    /// Glyph requests still cross the job's ticketed batch boundary.
    pub fn with_font_services(mut self, host: Box<dyn Shaper>) -> Self {
        self.flow.font_services = Some(host);
        self
    }
    /// Leaves one rule out of this development frame (a seed).
    #[cfg(debug_assertions)]
    pub fn omitting(mut self, rule: BlockRule) -> Self {
        self.flow.omitted = Some(rule);
        self
    }
    /// Links inline alignment for block-level boxes and both axes of a
    /// positioned child's static rectangle (CSS Box Alignment 3 §6).
    pub fn with_block_alignment(mut self) -> Self {
        self.flow.justify = Some(&flow::ALIGNMENT);
        self
    }
    /// Quirks Mode §3.5 for static horizontal blocks. Enable only where
    /// height is the sole property that can read the inherited block basis.
    pub fn with_quirks_percentage_heights(mut self, enabled: bool) -> Self {
        self.flow.quirks_percentage_heights = enabled;
        self
    }
    pub fn with_inline_policies(
        mut self,
        bands: Option<BandResolver>,
        balance: Option<exact_text::lines::BalancePolicy>,
    ) -> Self {
        self.flow.shape_bands = bands;
        self.flow.held = balance.map(|policy| {
            Box::new(inline::Held {
                balance: Some(policy),
                lookahead: None,
            }) as Box<dyn core::any::Any>
        });
        self
    }
}

impl MeasuredBlockFrame {
    fn new(kind: &QuestionKind) -> Self {
        let mut frame = Self::default();
        (frame.kind, frame.space) = match kind {
            QuestionKind::Intrinsic(i) => (QuestionTag::Intrinsic, i.constraint_space()),
            QuestionKind::Layout(s) => (QuestionTag::Layout, *s),
            QuestionKind::Measure(s) => (QuestionTag::Measure, *s),
        };
        frame.measured = true;
        frame
    }
    /// The part of the place rule this development frame's paragraphs leave
    /// out.
    #[cfg(debug_assertions)]
    pub(crate) fn omitted_place(&self) -> Option<exact_text::items::PlaceRule> {
        match self.omitted {
            Some(BlockRule::Place(rule)) => Some(rule),
            _ => None,
        }
    }
    /// Whether the frame applies a rule: always, but in a development frame
    /// that leaves it out.
    #[inline(always)]
    pub(crate) fn applies(&self, rule: BlockRule) -> bool {
        #[cfg(debug_assertions)]
        {
            self.omitted != Some(rule)
        }
        #[cfg(not(debug_assertions))]
        {
            let _ = rule;
            true
        }
    }
    fn intrinsic(&self) -> bool {
        matches!(self.kind, QuestionTag::Intrinsic)
    }
    fn origin(&self) -> LayoutPoint {
        self.space.bfc_offset.unwrap_or_default()
    }
    fn cursor(&self) -> U {
        self.cursor.saturate_to_unit()
    }
    #[inline]
    pub(crate) fn extras(&mut self) -> &mut BlockExtras {
        self.extras.get_or_insert_with(Box::default)
    }
    #[inline]
    pub(crate) fn rects(&self) -> &[ExclusionRect] {
        self.extras.as_deref().map_or(&[], |e| &e.rects)
    }
    #[inline]
    pub(crate) fn walk(&self) -> &[(NodeKey, usize)] {
        self.extras.as_deref().map_or(&[], |e| &e.walk)
    }
    #[inline]
    pub(crate) fn scroll_content(&self) -> Option<&ScrollContent> {
        self.extras
            .as_deref()
            .and_then(|e| e.scroll_content.as_ref())
    }
    #[inline]
    pub(crate) fn scroll_content_mut(&mut self) -> Option<&mut ScrollContent> {
        self.extras
            .as_deref_mut()
            .and_then(|e| e.scroll_content.as_mut())
    }
    fn hold(&mut self, ctx: &StepContext<'_>, id: FragmentId) {
        ctx.arena.retain(id);
        self.extras().refs.push(id);
    }
    fn border_box_size(&self, writing: Writing) -> LayoutSize {
        physical_size(writing, [self.metrics.used(0, self.width), self.height])
    }
    /// The width that percentages inside resolve against. While the content is measured
    /// for the minimum of a width from the ratio, that width is not known.
    fn inline_basis(&self) -> Option<U> {
        self.metrics
            .inner(0)
            .filter(|_| !(self.intrinsic() && self.metrics.grows[0]))
    }
    fn child_percent_basis(&self) -> [Option<U>; 2] {
        [
            self.inline_basis(),
            if self.column_content() {
                self.space.percent_basis[1]
            } else {
                self.space
                    .block_measurement_target()
                    .map(|target| (target - self.metrics.edges[1]).max(Z))
                    .or_else(|| self.metrics.inner(1).filter(|_| self.metrics.definite[1]))
            },
        ]
    }
    fn column_content(&self) -> bool {
        self.space
            .fragmentainer
            .is_some_and(|offer| offer.break_rules == BreakRules::COLUMN_CONTENT)
    }
    #[inline(never)]
    fn child_space(&self, ctx: &StepContext<'_>, n: NodeKey) -> ConstraintSpace {
        let child = ctx.tree.style(n);
        let writing = child.writing;
        let parent = ctx.tree.style(ctx.node);
        let orthogonal = logical::is_orthogonal(parent.writing, writing);
        let mut basis = self.child_percent_basis();
        let mut available = [
            basis[0].map_or(self.space.available[0], Available::Definite),
            basis[1].map_or(Available::MaxContent, Available::Definite),
        ];
        let calc = ctx.tree.calc_table();
        basis[1] = self.metrics.cell_basis(parent, child, basis[1], calc);
        if orthogonal {
            // CSS Writing Modes §7.3.1. Only calculations needing a definite
            // inline basis use the fallback. Auto sizing still fits content.
            if let (None, Available::Definite(limit)) = (basis[1], self.space.available[1]) {
                let cap = self.metrics.clamp(1, U::MAX) - self.metrics.edges[1];
                basis[1] = Some(limit.min(cap));
            }
            basis.swap(0, 1);
            available.swap(0, 1);
        } else if solver(child) == Solver::Block
            && self.space.needs_orthogonal_fallback(ctx.tree.deps(n))
        {
            // Parallel blocks pass the root offer through independently of
            // the local percentage basis, even through fixed-height ancestors.
            available[1] = self.space.available[1];
        }
        let mut space = ConstraintSpace {
            available,
            percent_basis: basis,
            orthogonal_flow: orthogonal,
            new_formatting_context: orthogonal,
            writing,
            env: self.space.env,
            ..Default::default()
        };
        // An automatic wrapper passes on the percentage basis without
        // offering that height as available space. Stretch ends the walk.
        if self.quirks_percentage_heights
            && !orthogonal
            && parent.writing.mode == WritingMode::HorizontalTb
            && parent.display == Display::Block
            && parent.position == Position::Static
            && parent.size[1] == LengthValue::Auto
            && basis[1].is_none()
        {
            space.percent_basis[1] = self.space.percent_basis[1];
        }
        space
    }
    fn ask_box(&self, ctx: &StepContext<'_>, node: NodeKey, space: ConstraintSpace) -> FrameStep {
        let kind = if space.leading_margin_only || matches!(self.kind, QuestionTag::Measure) {
            QuestionKind::Measure(space)
        } else {
            QuestionKind::Layout(space)
        };
        FrameStep::Ask(Question {
            node,
            solver: solver(ctx.tree.style(node)),
            kind,
        })
    }
    fn ask_intrinsic(&self, ctx: &StepContext<'_>, node: NodeKey) -> FrameStep {
        let space = self.child_space(ctx, node);
        if space.orthogonal_flow {
            // An orthogonal child contributes its measured block size (CSS Writing Modes §7.3).
            return FrameStep::Ask(Question {
                node,
                solver: solver(ctx.tree.style(node)),
                kind: QuestionKind::Measure(space),
            });
        }
        Self::intrinsic_question(ctx, node, &space)
    }
    fn intrinsic_question(
        ctx: &StepContext<'_>,
        node: NodeKey,
        space: &ConstraintSpace,
    ) -> FrameStep {
        FrameStep::Ask(Question {
            node,
            solver: solver(ctx.tree.style(node)),
            kind: QuestionKind::Intrinsic(IntrinsicInput {
                percent_basis: space
                    .normalize_for(ctx.tree.deps(node), ctx.tree.hints(node))
                    .percent_basis,
                ..space.intrinsic_input(ctx.tree.epoch(node))
            }),
        })
    }
    #[cold]
    #[inline(never)]
    fn exclusion_id(&mut self, ctx: &StepContext<'_>) -> Option<ExclusionSpaceId> {
        if let Some(ex) = self.extras.as_deref_mut() {
            if ex.dirty_exclusions {
                if let Some(id) = ex.owned_exclusions.take() {
                    ctx.arena.release_exclusions(id)
                }
                ex.owned_exclusions = ctx.arena.intern_exclusions(ExclusionSpace {
                    rects: ex.rects.clone().into(),
                    bands_from: ex.bands_from,
                });
                ex.dirty_exclusions = false;
            }
            if ex.owned_exclusions.is_some() {
                return ex.owned_exclusions;
            }
        }
        self.space.exclusions
    }
    #[inline(never)]
    fn place(&mut self, ctx: &StepContext<'_>, id: FragmentId, offset: LayoutPoint) {
        let placed = PlacedChild {
            fragment: id,
            offset,
        };
        self.children.push(ctx.arena, placed);
        let owner = ctx.tree.style(ctx.node);
        let vertical = owner.writing.mode.is_vertical();
        // Vertical flow gets physical offsets at finalization. Positioned
        // children placed afterwards already have physical offsets.
        if vertical && !matches!(self.phase, Phase::Position) {
            return;
        }
        let child = ctx.arena.borrow(id);
        if !child.out_of_flow.is_empty() {
            self.extras().bubbles.push_back(Bubble {
                fragment: id,
                offset,
                index: 0,
            });
        }
        if vertical {
            return;
        }
        let style = ctx.tree.style(child.node);
        let r = child.overflow_for_parent(style);
        let size = self.border_box_size(owner.writing);
        if let Some(scroll) = self.scroll_content_mut() {
            let port = owner.scrollport(size);
            let axes = owner.writing.reversed_physical_axes();
            scroll.include_reachable(r, offset, port, axes);
        } else if has_scrollable_area(r) {
            self.include_overflow(r, offset);
        }
    }
    fn include_overflow(&mut self, r: LayoutRect, offset: LayoutPoint) {
        // A scroll container discards this rectangle; a fold into it is
        // counted with the scroll work, so the work law sees it.
        #[cfg(debug_assertions)]
        if self.scroll_content().is_some() {
            self.unused_overflow_folds += 1;
        }
        extend_overflow(&mut self.overflow, r, offset);
    }
    fn baseline(&mut self, first: Option<U>, last: Option<U>, y: U) {
        if self.baselines.first.is_none() {
            self.baselines.first = first.map(|n| y + n);
        }
        if let Some(n) = last {
            self.baselines.last = Some(y + n);
        }
    }
    #[inline(never)]
    fn init(&mut self, ctx: &StepContext<'_>, scan: &mut ScanText<'_>) -> FrameStep {
        // Block flow lays out anonymous column contents unbroken, at the
        // column width; the columns crate cuts the columns from it.
        if let Some(offer) = self.space.fragmentainer {
            if offer.break_rules != BreakRules::COLUMN_CONTENT
                || offer.available_block != U::MAX
                || self.space.incoming_break.is_some()
            {
                return FrameStep::Refuse(LayoutRefusal::UnsupportedSpace);
            }
        } else if self.space.incoming_break.is_some() {
            return FrameStep::Refuse(LayoutRefusal::UnsupportedSpace);
        }
        let s = ctx.tree.style(ctx.node);
        if s.display == Display::None {
            // CSS Display 3 §2.6: no box; reached only as a job's root.
            self.arena = Some(ctx.arena.clone());
            self.phase = Phase::Publish;
            return FrameStep::Continue;
        }
        // Collapsible white space alone starts no anonymous block (CSS Text 3 §4.1.1).
        let Some(own_text) = scan(ctx.tree, ctx.node) else {
            return FrameStep::Continue;
        };
        self.own_text = own_text;
        self.arena = Some(ctx.arena.clone());
        let column_content = self.column_content();
        let metrics = if column_content {
            let Available::Definite(width) = self.space.available[0] else {
                return FrameStep::Refuse(LayoutRefusal::UnsupportedSpace);
            };
            Ok(Metrics::column_content(width))
        } else {
            Metrics::new(s, &self.space, ctx.tree.calc_table())
        };
        match metrics {
            Ok(metrics) => self.metrics = metrics,
            Err(error) => return error.into(),
        }
        if let (true, Some(size)) = (self.intrinsic(), s.size_containment()) {
            self.intrinsics = MinMaxSizes::fixed(size.inline.unwrap_or(Z));
            self.phase = Phase::Publish;
            return FrameStep::Continue;
        }
        self.separate = ctx.tree.parent(ctx.node).is_none()
            || self.space.new_formatting_context
            || column_content
            || separate(s);
        let children_len = ctx.tree.children(ctx.node).len();
        let leaf = children_len == 0;
        if !self.separate && (!leaf || self.own_text) {
            if let Some(id) = self.space.exclusions {
                let origin = self.origin();
                let sides = self.space.adjoining_floats;
                let ex = self.extras();
                ex.adjoining_floats = sides;
                let inherited = ctx.arena.exclusions(id);
                ex.bands_from = inherited.bands_from;
                let rects = inherited.rects.into_vec();
                for &rect in &rects {
                    ex.record_edges(rect, origin.y);
                }
                ex.rects = rects;
            }
        }
        self.leading = self.space.margin_strut;
        self.resolved_leading = sum(self.leading);
        self.cursor = LayoutSum::ZERO.add_unit(self.metrics.start.y);
        self.adjoins = !self.separate && self.metrics.start.y == Z;
        if self.adjoins {
            self.pending = self.leading;
        }
        if !column_content {
            if s.is_scroll_container() {
                if self.scroll_content().is_some() {
                    self.height = self.metrics.used(1, Z);
                    self.has_content = true;
                    self.independent = true;
                    self.phase = Phase::Publish;
                    return FrameStep::Continue;
                }
                self.extras().scroll_content = Some(ScrollContent::default());
            }
            let alignment = content_alignment::Alignment::new(s);
            if alignment.is_active() {
                self.extras().alignment = alignment;
            }
        }
        let can_independent = matches!(self.kind, QuestionTag::Layout)
            && !self.own_text
            && !column_content
            && children_len > 0
            && (resume::container(&self.metrics, s, &self.space, self.separate)
                || resume::scroll_container(ctx, &self.metrics, s, &self.space));
        #[cfg(debug_assertions)]
        let can_independent = can_independent && self.omitted.is_none();
        if self.extras.as_deref().is_some_and(|e| e.resume.is_some()) {
            if can_independent {
                self.independent = true;
                self.phase = Phase::Resume;
                return FrameStep::Continue;
            }
            self.extras().resume = None;
        }
        self.independent = can_independent;
        self.children = ChildList::with_hint(children_len);
        self.phase = Phase::Children;
        let simple_leaf = leaf && s.size_containment().is_none();
        if simple_leaf && !self.own_text {
            if !self.intrinsic() && self.metrics.size[0].is_none() {
                let empty = MinMaxSizes::fixed(self.metrics.edges[0]);
                if let Err(error) = self.set_natural_width(ctx, empty) {
                    return error.into();
                }
            }
            self.complete_flow(ctx);
        } else if simple_leaf
            && matches!(self.kind, QuestionTag::Measure)
            && matches!(self.space.available[0], Available::Definite(_))
            && self.space.exclusions.is_none()
            && s.size[0] == LengthValue::Auto
            && self.space.fixed[0].is_none()
            && s.aspect_ratio.is_none()
        {
            let mut max = self.space.clone();
            max.available[0] = Available::MaxContent;
            self.phase = Phase::MaxMeasure;
            return self.ask_box(ctx, ctx.node, max);
        } else if !self.intrinsic() && self.metrics.width_without_content().is_none() {
            self.phase = Phase::NaturalWidth;
            return Self::natural_width_question(ctx, ctx.node, &self.space, &self.metrics);
        }
        FrameStep::Continue
    }
    fn natural_width_question(
        ctx: &StepContext<'_>,
        node: NodeKey,
        space: &ConstraintSpace,
        metrics: &Metrics,
    ) -> FrameStep {
        let has_kw = ctx.tree.style(node).uses_intrinsic_keyword(0);
        let deferred_edges =
            metrics.grows[0] && space.orthogonal_flow && space.padding_basis().is_none();
        FrameStep::Ask(Question {
            node,
            solver: Solver::Block,
            kind: QuestionKind::Intrinsic(IntrinsicInput {
                // A ratio must see the same fitted height when measuring
                // its content minimum as when laying out the box.
                definite_block: if metrics.grows[0] && space.stretch_fit[1].is_some() {
                    metrics.size[1]
                } else {
                    space.fixed[1].map(|p| p.0)
                },
                ignore_preferred_inline_size: space.ignore_own_size[0] || has_kw,
                ignore_inline_bounds: space.ignore_own_bounds[0]
                    || has_kw
                    || deferred_edges
                    || space.stretch_fit[0].is_some(),
                ..space.intrinsic_input(ctx.tree.epoch(node))
            }),
        })
    }
    fn set_natural_width(
        &mut self,
        ctx: &StepContext<'_>,
        sizes: MinMaxSizes,
    ) -> Result<(), UnitDiagnostic> {
        let style = ctx.tree.style(ctx.node);
        let calc = ctx.tree.calc_table();
        let mut space = self.space;
        let (width, definite) = self
            .metrics
            .resolve_natural_width(style, &space, calc, sizes)?;
        space.fixed[0] = Some((width, Definite(definite)));
        self.metrics = Metrics::new(style, &space, calc)?;
        Ok(())
    }
    #[inline(never)]
    fn complete_flow(&mut self, ctx: &StepContext<'_>) {
        let mut end = self.cursor;
        if (self.separate || self.metrics.measures_end_margin() || self.cleared_end_margin)
            && !self.adjoins
        {
            end = end.add_unit(sum(self.pending));
        }
        if self.separate {
            if let Some(ex) = self.extras.as_deref() {
                end = end.max(LayoutSum::ZERO.add_unit(ex.float_bottom));
            }
        }
        self.height = self
            .metrics
            .used(1, end.sub_unit(self.metrics.start.y).saturate_to_unit());
        let free = LayoutSum::ZERO
            .add_unit(self.height)
            .sub_unit(self.metrics.edges[1])
            .sub_unit(end.sub_unit(self.metrics.start.y).saturate_to_unit().max(Z))
            .saturate_to_unit();
        if self
            .extras
            .as_deref_mut()
            .is_some_and(|ex| ex.alignment.begin(free))
        {
            self.phase = Phase::AlignContent;
        } else {
            self.after_flow(ctx);
        }
    }
    fn after_flow(&mut self, ctx: &StepContext<'_>) {
        let writing = ctx.tree.style(ctx.node).writing;
        if writing.mode.is_vertical() {
            let parent_physical = self.border_box_size(writing);
            let mut pending = self
                .extras
                .as_deref_mut()
                .map(|ex| core::mem::take(&mut ex.pending_oof))
                .unwrap_or_default();
            logical::finalize_vertical_flow(
                writing,
                parent_physical,
                &mut self.children,
                &mut pending,
                ctx.arena,
                ctx.tree,
            );
            if !pending.is_empty() {
                self.extras().pending_oof = pending;
            }
        }
        self.phase = if self
            .extras
            .as_deref()
            .is_some_and(|ex| !ex.pending_oof.is_empty())
        {
            Phase::Position
        } else {
            Phase::Publish
        };
    }
    /// Visit at most one contents edge per frame step. Its anonymous text
    /// precedes its element children in the parent's flow (CSS Display 3 §2.5).
    fn peek(&mut self, ctx: &StepContext<'_>, scan: &mut ScanText<'_>) -> FlowChild {
        let (parent, i) = *self.walk().last().unwrap_or(&(ctx.node, self.index));
        match ctx.tree.children(parent).get(i).copied() {
            Some(n) if ctx.tree.style(n).display == Display::Contents => {
                let Some(renders) = scan(ctx.tree, n) else {
                    return FlowChild::Advanced;
                };
                self.bump();
                self.extras().walk.push((n, 0));
                if !renders {
                    FlowChild::Advanced
                } else {
                    FlowChild::Text(n)
                }
            }
            Some(n) => FlowChild::Box(n),
            None if !self.walk().is_empty() => {
                self.extras().walk.pop();
                FlowChild::Advanced
            }
            None => FlowChild::End,
        }
    }
    /// Whether a positioned box's hypothetical static box is inline-level
    /// (CSS 2.2 §10.3.7): it opens an inline run where none is open, its
    /// place decided with the run's lines. A line that holds only such
    /// boxes is a phantom line (CSS 2 §9.4.2).
    pub(crate) fn inline_place(&self, s: &BoxStyle) -> bool {
        positioned(s) && s.hypothetical_inline && self.applies(BlockRule::InlineStaticPosition)
    }
    /// The static-position rectangle of a block-level positioned box in an
    /// inline run carries alignment about the point where it stands. A
    /// frame built without the alignment rules refuses a box that asks for
    /// one, as it does outside a run.
    pub(crate) fn place_alignment(
        &self,
        ctx: &StepContext<'_>,
        n: NodeKey,
    ) -> Result<Option<StaticPositionRect>, LayoutRefusal> {
        let (s, parent) = (ctx.tree.style(n), ctx.tree.style(ctx.node));
        if self.inline_place(s) || !self.applies(BlockRule::PlaceAlignedAboutItsPoint) {
            return Ok(None);
        }
        match self.justify {
            Some(rules) => Ok((rules.positioned)(s, parent, Z)),
            None if flow::requests_alignment(s, parent) => {
                Err(LayoutRefusal::UnlinkedSolver("block alignment"))
            }
            None => Ok(None),
        }
    }
    /// Whether a positioned child met outside an inline run opens one: an
    /// inline-level one does, and a block-level one that inline content
    /// follows, which is then in that content's run. The look-ahead is
    /// selected at registration: without it a frame with an inline phase
    /// opens a run whose phase refuses the box by name, and a frame without
    /// one refuses the content that follows where it meets it. Nothing
    /// while the look-ahead has siblings to read.
    fn opens_line(&mut self, ctx: &StepContext<'_>, n: NodeKey) -> Option<bool> {
        let s = ctx.tree.style(n);
        if self.intrinsic() || !positioned(s) {
            return Some(false);
        }
        if self.inline_place(s) {
            return Some(true);
        }
        match self.follows {
            Some(follows) if self.applies(BlockRule::PlaceOpensItsRun) => follows(self, ctx),
            Some(_) => Some(false),
            None => Some(self.inline.is_some()),
        }
    }
    fn bump(&mut self) {
        match self.extras.as_deref_mut().and_then(|e| e.walk.last_mut()) {
            Some((_, i)) => *i += 1,
            None => self.index += 1,
        }
    }
    fn next(&mut self, ctx: &StepContext<'_>, scan: &mut ScanText<'_>) -> FrameStep {
        if self.margin_probe() && !self.adjoins {
            self.phase = Phase::Publish;
            return FrameStep::Continue;
        }
        let child = if self.own_text {
            FlowChild::Text(ctx.node)
        } else {
            self.peek(ctx, scan)
        };
        let text = match child {
            FlowChild::Text(n) => Some(n),
            _ => None,
        };
        let opens = match child {
            FlowChild::Box(n) if !is_inline(ctx.tree.style(n)) => match self.opens_line(ctx, n) {
                Some(opens) => opens,
                None => return FrameStep::Continue,
            },
            FlowChild::Box(_) => true,
            _ => text.is_some(),
        };
        if opens {
            self.independent = false;
            let Some(inline) = self.inline else {
                return FrameStep::Refuse(LayoutRefusal::UnlinkedSolver("inline"));
            };
            inline(self, ctx, text);
            return FrameStep::Continue;
        }
        let n = match child {
            FlowChild::Box(n) => n,
            FlowChild::End => {
                self.complete_flow(ctx);
                return FrameStep::Continue;
            }
            FlowChild::Advanced => return FrameStep::Continue,
            FlowChild::Text(_) => unreachable!(),
        };
        let s = ctx.tree.style(n);
        if !self.walk().is_empty() {
            self.independent = false;
        }
        self.bump();
        if s.display == Display::None {
            self.independent = false;
            return FrameStep::Continue;
        }
        if self.justify.is_none()
            && !self.intrinsic()
            && flow::requests_alignment(s, ctx.tree.style(ctx.node))
        {
            return FrameStep::Refuse(LayoutRefusal::UnlinkedSolver("block alignment"));
        }
        self.preceding_block |= !positioned(s) && s.float == FloatSide::None;
        if positioned(s) {
            self.independent = false;
            if !self.intrinsic() {
                let writing = ctx.tree.style(ctx.node).writing;
                let aligned = self
                    .justify
                    .zip(self.metrics.inner(0))
                    .and_then(|(rules, inner)| {
                        (rules.positioned)(s, ctx.tree.style(ctx.node), inner)
                    });
                let x = match self.metrics.inner(0) {
                    Some(inner) if writing.direction == Direction::Rtl && aligned.is_none() => {
                        self.metrics.start.x + inner
                    }
                    _ => self.metrics.start.x,
                };
                let at = point(
                    x,
                    self.cursor() + if self.adjoins { Z } else { sum(self.pending) },
                );
                self.extras().pending_oof.push_back(OutOfFlow {
                    node: n,
                    static_position: at,
                    static_writing: writing,
                    containing_block: None,
                    static_rect: aligned,
                });
            }
        } else if self.intrinsic() {
            self.phase = Phase::Intrinsic(n);
            return self.ask_intrinsic(ctx, n);
        } else {
            if self.independent {
                let scroll = self.scroll_content().is_some();
                let quirks = self.quirks_percentage_heights;
                self.independent = resume::reusable_row(s, scroll)
                    && (!scroll || resume::independent_height(ctx.tree, n, s, quirks));
            }
            self.after_block |= s.float == FloatSide::None;
            match Child::new(self, ctx, n) {
                Ok(child) => match &mut self.child {
                    Some(slot) => **slot = child,
                    None => self.child = Some(Box::new(child)),
                },
                Err(error) => return error.into(),
            }
            self.phase = Phase::Flow;
        }
        FrameStep::Continue
    }
    // `publish` is implemented in `position.rs` to keep `lib.rs` compact.
}
impl MeasuredBlockFrame {
    #[inline(always)]
    fn advance(
        &mut self,
        ctx: &mut StepContext<'_>,
        budget: &mut Budget,
        scan: &mut ScanText<'_>,
    ) -> FrameStep {
        if let Some(ex) = self.extras.as_deref_mut() {
            if let Some(b) = ex.bubbles.front_mut() {
                let child = ctx.arena.borrow(b.fragment);
                ex.pending_oof
                    .push_back(child.out_of_flow[b.index].forwarded(b.offset, &child, ctx.tree));
                b.index += 1;
                if b.index == child.out_of_flow.len() {
                    ex.bubbles.pop_front();
                }
                return FrameStep::Continue;
            }
        }
        match self.phase {
            Phase::Init => return self.init(ctx, scan),
            Phase::Resume => return self.step_resume(ctx, false),
            Phase::ResumeAnswer => return self.step_resume(ctx, true),
            Phase::NaturalWidth => {
                let FrameAnswer::Intrinsic(s) = ctx.child.unwrap().unwrap() else {
                    unreachable!()
                };
                if let Err(error) = self.set_natural_width(ctx, s) {
                    return error.into();
                }
                self.phase = Phase::Children;
            }
            Phase::MaxMeasure => {
                let FrameAnswer::Layout(id) = ctx.child.unwrap().unwrap() else {
                    unreachable!()
                };
                let natural = ctx.arena.get(id);
                let writing = ctx.tree.style(ctx.node).writing;
                if logical::logical_size(writing, natural.size)[0] <= self.metrics.used(0, Z) {
                    return FrameStep::Finish(FrameAnswer::Layout(ctx.arena.insert(Fragment {
                        key: ctx.key.unwrap(),
                        ..(*natural).clone()
                    })));
                }
                self.phase = Phase::Children;
            }
            Phase::Children => return self.next(ctx, scan),
            Phase::Flow => {
                let mut child = self.child.take().unwrap();
                let step = child.step(self, ctx);
                // Keep the allocated `Child` box for reuse by subsequent children.
                self.child = Some(child);
                return step;
            }
            Phase::Inline => {
                let mut p = self.paragraph.take().unwrap();
                match p.step(self, ctx, budget, scan) {
                    InlineStep::Done => self.phase = Phase::Children,
                    InlineStep::Work(step) => {
                        self.paragraph = Some(p);
                        return step;
                    }
                }
            }
            Phase::Intrinsic(n) => {
                let v = match ctx.child.unwrap().unwrap() {
                    FrameAnswer::Intrinsic(v) => v,
                    FrameAnswer::Layout(id) => {
                        let parent_writing = ctx.tree.style(ctx.node).writing;
                        let inline_sz = ctx
                            .arena
                            .with(id, |f| logical::logical_size(parent_writing, f.size)[0]);
                        MinMaxSizes {
                            min_content: inline_sz,
                            max_content: inline_sz,
                        }
                    }
                };
                if let Err(error) = self.record_intrinsic_child(ctx, n, v) {
                    return error.into();
                }
                self.phase = Phase::Children
            }
            Phase::AlignContent => {
                let mut alignment = core::mem::take(&mut self.extras().alignment);
                if alignment.step(self, ctx) {
                    self.after_flow(ctx);
                }
                self.extras().alignment = alignment;
            }
            Phase::Position => return self.position_step(ctx),
            Phase::Publish => return self.publish(ctx, budget),
            Phase::Release => {
                let ex = self.extras();
                if let Some(id) = ex.refs.pop() {
                    ctx.arena.release(id)
                } else {
                    return FrameStep::Finish(FrameAnswer::Layout(ex.root.take().unwrap()));
                }
            }
        }
        FrameStep::Continue
    }
}
impl SolverFrame for BlockFrame {
    fn prepare_for_pool(&mut self) -> bool {
        self.text_checkpoint = None;
        self.flow.prepare_for_pool()
    }
    fn recycle(&mut self, node: NodeKey, kind: &QuestionKind) -> bool {
        self.text_checkpoint = None;
        self.flow.recycle(node, kind)
    }
    fn allows_cold_inline_dispatch(&self) -> bool {
        self.flow.allows_cold_inline_dispatch()
    }
    fn finished_children(&self, run: CompletedChildren<'_>) {
        self.flow.finished_children(run);
    }
    fn resume(&mut self, saved: &SavedChildren<'_>) -> bool {
        self.flow.resume(saved)
    }
    fn try_answer_inline(
        &self,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        self.flow.try_answer_inline(kind, ctx, budget)
    }
    fn try_answer_cold_inline(
        &self,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        self.flow.try_answer_cold_inline(kind, ctx, cold, budget)
    }
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        let checkpoint = &mut self.text_checkpoint;
        self.flow.step_with_text(ctx, budget, &mut |tree, node| {
            Self::scan_raw_text(checkpoint, tree, node)
        })
    }
}

impl SolverFrame for MeasuredBlockFrame {
    fn prepare_for_pool(&mut self) -> bool {
        if self.held.is_some() {
            return false;
        }
        self.arena = None;
        self.extras = None;
        self.lines = None;
        self.paragraph = None;
        self.children = ChildList::default();
        true
    }
    fn recycle(&mut self, _node: NodeKey, kind: &QuestionKind) -> bool {
        let mut fresh = Self::new(kind);
        fresh.justify = self.justify;
        fresh.quirks_percentage_heights = self.quirks_percentage_heights;
        fresh.export_all_oof = self.export_all_oof;
        fresh.shape_bands = self.shape_bands;
        fresh.inline = self.inline;
        fresh.follows = self.follows;
        fresh.font_services = self.font_services.take();
        fresh.child = self.child.take();
        #[cfg(debug_assertions)]
        {
            fresh.omitted = self.omitted;
        }
        *self = fresh;
        true
    }
    fn try_answer_inline(
        &self,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        #[cfg(debug_assertions)]
        if self.omitted.is_some() {
            return None;
        }
        geometry::try_answer_empty_block(kind, ctx, budget)
    }
    fn allows_cold_inline_dispatch(&self) -> bool {
        #[cfg(debug_assertions)]
        if self.omitted.is_some() {
            return false;
        }
        // Simple block layout only forwards the immediate parent's basis.
        !self.quirks_percentage_heights
    }
    fn finished_children(&self, run: CompletedChildren<'_>) {
        if self.independent {
            if let Some(content) = self.scroll_content() {
                run.keep_scroll(*content, self.baselines);
            } else {
                run.keep();
            }
        }
    }
    fn resume(&mut self, saved: &SavedChildren<'_>) -> bool {
        self.try_resume(saved)
    }
    fn try_answer_cold_inline(
        &self,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        #[cfg(debug_assertions)]
        if self.omitted.is_some() {
            return None;
        }
        simple_inline::try_answer_cold_block(kind, ctx, cold, budget)
    }
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        self.step_with_text(ctx, budget, &mut |_, _| Some(false))
    }
}

impl MeasuredBlockFrame {
    fn step_with_text(
        &mut self,
        ctx: &mut StepContext<'_>,
        budget: &mut Budget,
        scan: &mut ScanText<'_>,
    ) -> FrameStep {
        let mut steps = 0;
        while budget.remaining > 0 && steps < 64 {
            steps += 1;
            let before = budget.remaining;
            #[cfg(debug_assertions)]
            let scroll_before = self.scroll_content().map_or(0, |s| s.visits());
            #[cfg(debug_assertions)]
            let aligned_before = self.aligned_records;
            let result = self.advance(ctx, budget, scan);
            #[cfg(debug_assertions)]
            {
                budget.layout_work.scroll_rectangles +=
                    self.scroll_content().map_or(0, |s| s.visits()) - scroll_before;
                budget.layout_work.scroll_rectangles +=
                    core::mem::take(&mut self.unused_overflow_folds);
                budget.layout_work.aligned_block_records += self.aligned_records - aligned_before;
                budget.layout_work.exclusion_visits +=
                    self.exclusion_visits - self.exclusion_reported;
                self.exclusion_reported = self.exclusion_visits;
                budget.layout_work.positioned_place_reads += core::mem::take(&mut self.place_reads);
            }
            if before == budget.remaining {
                budget.charge(1);
            }
            if !matches!(result, FrameStep::Continue) {
                return result;
            }
        }
        FrameStep::Continue
    }
}
impl Drop for MeasuredBlockFrame {
    fn drop(&mut self) {
        if let Some(arena) = &self.arena {
            if let Some(ex) = self.extras.as_deref_mut() {
                if !ex.refs.is_empty() {
                    // A frame that ends before its release phase holds a reference for each
                    // child it placed, and its lines: the arena takes them, one a step.
                    let held = arena.clone();
                    let refs = core::mem::take(&mut ex.refs).into_iter();
                    arena.retire_values(refs.map(move |id| held.release(id)));
                }
                if let Some(id) = ex.root.take() {
                    arena.release(id)
                }
                if let Some(e) = ex.owned_exclusions.take() {
                    arena.release_exclusions(e)
                }
            }
            if let Some(lines) = &mut self.lines {
                lines.retire(arena)
            }
        }
    }
}
