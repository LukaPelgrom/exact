use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

const FLOAT_SIDES: u8 = 0b11;
const CLEARED_START: u8 = 1 << 2;

#[derive(Default)]
enum Stage {
    #[default]
    Clear,
    Intrinsic,
    Band,
    MarginWidth,
    Layout,
    Receive,
    Export,
}
#[derive(Default)]
enum InlineFit {
    #[default]
    Child,
    /// A definite block size asks for the automatic content minimum only.
    Measure(Option<U>),
    MeasureAlignment,
    AlignTo(U),
    FitContent(U),
    Stretch,
}
#[derive(Default)]
pub(super) struct Child {
    node: NodeKey,
    stage: Stage,
    space: ConstraintSpace,
    m: LayoutSides,
    strut: MarginStrut,
    bfc: bool,
    float: bool,
    clearance: Option<U>,
    /// Clearance separates an empty block's margins or a float from
    /// the adjoining margin that would otherwise move it.
    separates: bool,
    margin_probes: usize,
    previous_origin: Option<U>,
    inherited_bottom: Option<U>,
    base: U,
    y: U,
    x: U,
    scan: usize,
    l: U,
    r: U,
    band_closed: bool,
    next: Option<U>,
    required: U,
    inline_fit: InlineFit,
    inline_limits: [U; 2],
    probe_height: U,
    export_origin: LayoutPoint,
    exports: Vec<ExclusionRect>,
    justify: Justify,
}

#[derive(Clone, Copy, Default)]
enum Justify {
    #[default]
    Normal,
    /// Keep the block's used width and place overflow at inline-start.
    Legacy(SelfPosition),
    /// A positional alignment fits the content and can request safe overflow.
    Fit(SelfPosition, bool),
}

impl Justify {
    fn position(self) -> Option<(SelfPosition, bool)> {
        match self {
            Self::Normal => None,
            Self::Legacy(edge) => Some((edge, true)),
            Self::Fit(edge, safe) => Some((edge, safe)),
        }
    }

    fn fits_content(self) -> bool {
        matches!(self, Self::Fit(..))
    }

    /// Plain left-to-right placement starts at the margin edge at any width.
    fn uses_width(self, f: &MeasuredBlockFrame, child: &BoxStyle, parent: Writing) -> bool {
        self.position().is_some()
            || f.rtl_placement(parent)
            || parent
                .axis_sides(0)
                .iter()
                .any(|&i| child.margin[i] == LengthValue::Auto)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SelfPosition {
    Start,
    Center,
    End,
}
/// Block and static alignment rules, linked only by a frame built with them
/// (`BlockFrame::with_block_alignment`).
pub(crate) struct Alignment {
    block: fn(&StepContext<'_>, &BoxStyle, &BoxStyle) -> Justify,
    /// The static rectangle in physical axes, given the parent's inline size.
    pub(crate) positioned: fn(&BoxStyle, &BoxStyle, U) -> Option<StaticPositionRect>,
}
pub(crate) static ALIGNMENT: Alignment = Alignment {
    block: block_justify,
    positioned: static_rectangle,
};

/// The inline span is the parent's content box. The block position is a
/// point. Only the containing block knows the space on either side of it.
fn static_rectangle(child: &BoxStyle, parent: &BoxStyle, width: U) -> Option<StaticPositionRect> {
    use StaticAlignment as A;
    let writing = parent.writing;
    let inline = usize::from(writing.mode.is_vertical());
    let block = 1 - inline;
    let justify = match resolved_alignment(child, parent) {
        GridAlignment::Left { safe } => Some((SelfPosition::Start, safe)),
        GridAlignment::Right { safe } => Some((SelfPosition::End, safe)),
        value => self_position(value, inline, writing, child.writing),
    };
    let position = self_position(
        abspos_self_alignment(child, 1),
        block,
        writing,
        child.writing,
    );
    if justify.is_none() && position.is_none() {
        return None;
    }
    // Positions follow the parent. Overflow safety follows the child's own
    // axes and excludes a safe value supplied by justify-items.
    let mut inline_safe = child.grid_item.justify_self != GridAlignment::default()
        && justify.is_some_and(|(_, safe)| safe);
    let mut block_safe = position.is_some_and(|(_, safe)| safe);
    if logical::is_orthogonal(writing, child.writing) {
        core::mem::swap(&mut inline_safe, &mut block_safe);
    }
    let reverse = writing.reversed_physical_axes();
    let mut align = reverse.map(|reversed| if reversed { A::Far } else { A::Near });
    if let Some((edge, _)) = justify {
        align[inline] = match (edge, reverse[inline], inline_safe) {
            (SelfPosition::Center, false, true) => A::SafeCenterNear,
            (SelfPosition::Center, true, true) => A::SafeCenterFar,
            (SelfPosition::Center, ..) => A::Center,
            (SelfPosition::Start, ..) => align[inline],
            (SelfPosition::End, false, true) => A::SafeFar,
            (SelfPosition::End, true, true) => A::SafeNear,
            (SelfPosition::End, false, false) => A::Far,
            (SelfPosition::End, true, false) => A::Near,
        };
    }
    align[block] = match position.map(|(edge, _)| (edge, block_safe)) {
        Some((SelfPosition::Center, false)) => A::SpaceCenter,
        Some((SelfPosition::Center, true)) => A::SafeSpaceCenter,
        Some((SelfPosition::End, false)) => A::SpaceEnd,
        Some((SelfPosition::End, true)) => A::SafeSpaceEnd,
        Some((SelfPosition::Start, true)) => A::SafeSpaceStart,
        _ => align[block],
    };
    Some(StaticPositionRect {
        size: physical_size(writing, [width, Z]),
        align,
    })
}

pub(super) fn alignment_offset((position, safe): (SelfPosition, bool), spare: U) -> U {
    match position {
        _ if safe && spare < Z => Z,
        SelfPosition::Start => Z,
        SelfPosition::Center => U::from_raw(spare.raw() / 2),
        SelfPosition::End => spare,
    }
}

/// A frame without alignment rules refuses a box that requests an inline
/// position or a positioned box that requests a block-axis position.
/// At `display: contents`, link the parent's rule when scanning DOM edges.
/// The wrapper's `float` and `position` have no effect on its children.
#[inline(never)]
pub fn requests_alignment(child: &BoxStyle, parent: &BoxStyle) -> bool {
    child.part != Some(BoxPart::RenderedLegend)
        && (!plain_align(child.grid_item.justify_self)
            || !plain_align(parent.grid_container.justify_items)
            || parent.grid_container.legacy_text_align
                && (child.display == Display::Contents
                    || in_flow(child)
                        && legacy_alignment(resolved_alignment(child, parent), parent))
            || positioned(child) && !plain_align(child.grid_item.align_self))
}

fn in_flow(child: &BoxStyle) -> bool {
    !positioned(child) && child.float == FloatSide::None
}

fn legacy_alignment(alignment: GridAlignment, parent: &BoxStyle) -> bool {
    parent.grid_container.legacy_text_align
        && matches!(
            alignment,
            GridAlignment::Standard(AlignSelf::Auto | AlignSelf::Normal)
        )
}

fn text_position(align: TextAlign, direction: Direction) -> SelfPosition {
    match align {
        TextAlign::Center => SelfPosition::Center,
        TextAlign::Right if direction == Direction::Ltr => SelfPosition::End,
        TextAlign::Left if direction == Direction::Rtl => SelfPosition::End,
        _ => SelfPosition::Start,
    }
}

fn block_justify(ctx: &StepContext<'_>, child: &BoxStyle, parent: &BoxStyle) -> Justify {
    if !in_flow(child) {
        return Justify::Normal;
    }
    let alignment = resolved_alignment(child, parent);
    if legacy_alignment(alignment, parent) {
        return Justify::Legacy(text_position(
            ctx.tree.text_style(ctx.node).text_align,
            parent.writing.direction,
        ));
    }
    self_position(
        alignment,
        usize::from(parent.writing.mode.is_vertical()),
        parent.writing,
        child.writing,
    )
    .map_or(Justify::Normal, |(edge, safe)| Justify::Fit(edge, safe))
}

pub(super) fn self_position(
    alignment: GridAlignment,
    physical: usize,
    parent: Writing,
    child: Writing,
) -> Option<(SelfPosition, bool)> {
    use GridAlignment as G;
    use SelfPosition::{Center, End, Start};
    let parent_rev = parent.reversed_physical_axes()[physical];
    let child_rev = child.reversed_physical_axes()[physical];
    let same = parent_rev == child_rev;
    let side = |start: bool| if start { Start } else { End };
    Some(match alignment {
        G::Standard(a) | G::Safe(a) | G::Unsafe(a) => (
            match a {
                AlignSelf::Start | AlignSelf::FlexStart | AlignSelf::Baseline => Start,
                AlignSelf::End | AlignSelf::FlexEnd | AlignSelf::LastBaseline => End,
                AlignSelf::Center => Center,
                _ => return None,
            },
            matches!(alignment, G::Safe(_)),
        ),
        G::SelfStart { safe } => (side(same), safe),
        G::SelfEnd { safe } => (side(!same), safe),
        G::Left { safe } => (side(!parent_rev), safe),
        G::Right { safe } => (side(parent_rev), safe),
    })
}
fn resolved_alignment(child: &BoxStyle, parent: &BoxStyle) -> GridAlignment {
    let own = child.grid_item.justify_self;
    if own == GridAlignment::Standard(AlignSelf::Auto) {
        parent.grid_container.justify_items
    } else {
        own
    }
}
/// Whether a block carries an alignment: its own or its parent's inline
/// alignment, a block-axis `align-self` or a `text-align` other than start.
/// Read only by a development frame that leaves out the rule that such a
/// block's margins adjoin as any block's do.
fn aligned(s: &BoxStyle, text: &TextStyle, justify: Justify) -> bool {
    justify.position().is_some()
        || !plain_align(s.grid_item.align_self)
        || text.text_align != TextAlign::Start
}
fn has_children(ctx: &StepContext<'_>, node: NodeKey) -> bool {
    !ctx.tree.children(node).is_empty() || !ctx.tree.text(node).is_empty()
}
impl MeasuredBlockFrame {
    fn rtl_placement(&self, writing: Writing) -> bool {
        writing.direction == Direction::Rtl && self.applies(BlockRule::RightToLeftPlacement)
    }

    pub(super) fn margin_probe(&self) -> bool {
        self.space.leading_margin_only && matches!(self.kind, QuestionTag::Measure)
    }
    fn hypothetical(&self) -> bool {
        self.margin_probe() && self.space.bfc_offset.is_none()
    }
}
impl Child {
    pub fn new(
        f: &mut MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        node: NodeKey,
    ) -> Result<Self, UnitDiagnostic> {
        let s = ctx.tree.style(node);
        let mut space = f.child_space(ctx, node);
        let parent_style = ctx.tree.style(ctx.node);
        let parent_writing = parent_style.writing;
        let m = block_margins(s, space.padding_basis(), ctx.tree.calc_table())?;
        let lm = logical::LogicalMargins::from_physical(parent_writing, m);
        let float = s.float != FloatSide::None;
        let strut = if float {
            MarginStrut::default()
        } else {
            margin(f.pending, lm.block_start)
        };
        let base = f.cursor();
        // A float's margins do not collapse, but it starts after the margin before it.
        let before = if float { f.pending } else { strut };
        let y = if f.adjoins { base } else { base + sum(before) };
        let justify = if s.part == Some(BoxPart::RenderedLegend) {
            // Only unprefixed left, right and center move the rendered
            // legend. Its justify-self and the fieldset's justify-items
            // have no effect (LLP 1186.000 S4.4).
            let edge = if s.grid_container.legacy_text_align {
                SelfPosition::Start
            } else {
                text_position(
                    ctx.tree.text_style(node).text_align,
                    parent_writing.direction,
                )
            };
            Justify::Fit(edge, true)
        } else {
            f.justify
                .map_or(Justify::Normal, |rules| (rules.block)(ctx, s, parent_style))
        };
        let orthogonal = space.orthogonal_flow;
        let block = usize::from(!orthogonal);
        if !float && !f.separate && s.uses_stretch(block) {
            space.stretch_fit[block] =
                f.metrics
                    .flow_block_fit(space.percent_basis[block], lm.block_start, lm.block_end);
        }
        // Replaced elements, orthogonal flows, and measured controls have an independent flow box.
        let bfc = separate(s)
            || orthogonal
            || ctx.tree.has_measured_leaf(node)
            || !f.applies(BlockRule::AlignedBlockMargins)
                && aligned(s, ctx.tree.text_style(node), justify);
        space.new_formatting_context = bfc;
        if !bfc {
            space.clearance_floor = f.space.clearance_floor;
        }
        let shrink = float || justify.fits_content();
        let band = bfc && !float && !f.rects().is_empty() && s.uses_stretch(0);
        let automatic = !orthogonal && s.size[0] == LengthValue::Auto;
        let stretch = automatic
            && !shrink
            && (band
                || s.has_intrinsic_bounds(0)
                || s.aspect_ratio.is_some()
                || s.leaf_sizing.is_replaced())
            && resolved_alignment(s, parent_style) == GridAlignment::Standard(AlignSelf::Stretch);
        if automatic && (s.has_intrinsic_bounds(0) || band) {
            if shrink {
                space.auto_inline = AutoInline::FitContent;
            } else if stretch {
                space.auto_inline = AutoInline::Stretch;
            }
        }
        // An orthogonal child or one with intrinsic keywords fits its own
        // limits. Its raw content size cannot rule out a float band.
        let need_metrics =
            (shrink || bfc && !f.rects().is_empty()) && !orthogonal && !s.uses_intrinsic_keyword(0);
        let (required, inline_fit, inline_limits, probe_height) =
            if stretch && (!s.has_intrinsic_bounds(0) || s.leaf_sizing.is_replaced()) {
                // Explicit alignment fills the band before ratio transfer. A stretch
                // minimum takes the whole offer even when a maximum is smaller.
                let calc = ctx.tree.calc_table();
                let edges = box_edges(s, space.padding_basis(), calc)?[0];
                let mut limits = space.border_limits(s, 0, edges, calc)?;
                if s.min_size[0].is_stretch() {
                    limits = [edges, U::MAX];
                } else if s.max_size[0].is_stretch() {
                    limits[1] = U::MAX;
                }
                (limits[0], InlineFit::Stretch, limits, Z)
            } else if !bfc
                && space.stretch_fit[1].is_some()
                && (lm.block_start != Z || lm.block_end != Z)
                && s.aspect_ratio.is_some()
                && s.size[0].is_auto_or_intrinsic()
                && justify.uses_width(f, s, parent_writing)
            {
                (Z, InlineFit::MeasureAlignment, [Z, U::MAX], Z)
            } else if need_metrics {
                let mut measure = space.clone();
                measure.available[0] = Available::MaxContent;
                let fit_band = band && space.auto_inline == AutoInline::FitContent;
                if band {
                    // An aligned box needs its content range before the band
                    // supplies a maximum. Only an independent minimum can reject it.
                    let unbounded = fit_band && !s.min_size[0].is_stretch();
                    measure.stretch_fit[0] = Some(if unbounded { U::MAX } else { Z });
                }
                let metrics = Metrics::new(s, &measure, ctx.tree.calc_table())?;
                let fit = if !shrink {
                    InlineFit::Child
                } else if !float
                    && metrics.grows[0]
                    && (has_children(ctx, node) || ctx.tree.has_measured_leaf(node))
                {
                    InlineFit::Measure(metrics.size[1])
                } else {
                    metrics.size[0]
                        .filter(|_| !fit_band || !metrics.grows[0])
                        .map_or(InlineFit::Measure(None), InlineFit::FitContent)
                };
                (
                    metrics.size[0].unwrap_or(metrics.min[0]),
                    fit,
                    [metrics.clamp(0, U::MIN), metrics.clamp(0, U::MAX)],
                    metrics.size[1].unwrap_or(Z),
                )
            } else {
                (Z, InlineFit::Child, [Z, U::MAX], Z)
            };
        if let Some(index) = f
            .extras
            .as_deref_mut()
            .and_then(|ex| ex.float_index.as_mut())
        {
            index.search = Default::default();
        }
        let mut child = Self {
            node,
            space,
            m,
            strut,
            bfc,
            float,
            base,
            y,
            required,
            inline_fit,
            inline_limits,
            probe_height,
            justify,
            ..Self::default()
        };
        if matches!(child.inline_fit, InlineFit::MeasureAlignment) && !has_children(ctx, node) {
            child.align_ratio(ctx, None)?;
        }
        Ok(child)
    }
    // An adjoining block aligns to its fit before margin collapse. Its
    // border box uses the final stretch fit. Both use one content range.
    fn align_ratio(
        &mut self,
        ctx: &StepContext<'_>,
        content: Option<MinMaxSizes>,
    ) -> Result<(), UnitDiagnostic> {
        let style = ctx.tree.style(self.node);
        let calc = ctx.tree.calc_table();
        let mut space = self.space;
        if self.justify.fits_content() {
            space.auto_inline = AutoInline::FitContent;
        }
        let m = logical::LogicalMargins::from_physical(style.writing, self.m);
        let offer = space.percent_basis[0].map(|v| (v - m.inline_low - m.inline_high).max(Z));
        let fit = |mut probe: ConstraintSpace| {
            probe.available[0] = Available::MaxContent;
            let metrics = Metrics::new(style, &probe, calc)?;
            probe.available[0] = offer.map_or(Available::MaxContent, Available::Definite);
            let sizes = content.unwrap_or_else(|| MinMaxSizes::fixed(metrics.edges[0]));
            metrics.fit_inline(style, &probe, calc, sizes)
        };
        let (used, definite) = fit(space)?;
        space.stretch_fit[1] = None;
        self.inline_fit = InlineFit::AlignTo(fit(space)?.0);
        self.space.fixed[0] = Some((used, Definite(definite)));
        Ok(())
    }

    fn offer_width(&mut self, child: &BoxStyle, parent: &BoxStyle, width: U) {
        if !self.space.orthogonal_flow {
            if self.float || matches!(self.space.available[0], Available::Definite(_)) {
                self.space.available[0] = Available::Definite(width);
                if matches!(self.inline_fit, InlineFit::Stretch) {
                    let [min, max] = self.inline_limits;
                    self.space.fixed[0] = Some((width.min(max).max(min), Definite(true)));
                }
            }
        } else if !self.float
            && child.size[1] == LengthValue::Auto
            && resolved_alignment(child, parent) == GridAlignment::Standard(AlignSelf::Stretch)
            && parent
                .writing
                .axis_sides(0)
                .iter()
                .all(|&side| child.margin[side] != LengthValue::Auto)
        {
            self.space.fixed[1] = Some((width, Definite(true)));
        }
    }
    fn reset_band(&mut self, f: &MeasuredBlockFrame) {
        self.l = f.metrics.start.x;
        self.r = self.l + f.metrics.inner(0).unwrap_or(U::MAX);
        self.next = None;
        self.stage = Stage::Band;
    }
    fn reject_band(&mut self, f: &mut MeasuredBlockFrame, next: U, width: U) {
        let search = &mut f.extras().float_index.get_or_insert_default().search;
        if let Some(height) = search.own_height {
            self.probe_height = height;
        }
        if let Some(tried) = search.tried.take() {
            // The measured border box or its aligned position ruled out
            // this gap. Try only wider gaps at the same top.
            search.min = width.max(tried + U::from_raw(1));
        } else if core::mem::take(&mut search.open_left) {
            search.min = Z;
            self.probe_height = U::MAX;
        } else {
            search.min = Z;
            self.required = self.required.max(width);
            self.y = next;
        }
        self.reset_band(f);
    }
    // The first probe and the check at the child's actual height must
    // use the same exclusion edges. Only floats include block margins.
    fn fit_band(
        &mut self,
        f: &mut MeasuredBlockFrame,
        lm: logical::LogicalMargins,
        parent: Writing,
    ) {
        let origin = f.origin();
        let start = if self.float { lm.block_start } else { Z };
        let height = if self.float {
            self.probe_height + start + lm.block_end
        } else {
            self.probe_height
        };
        let y = origin.y + self.y - start;
        #[cfg(debug_assertions)]
        {
            f.exclusion_visits += 1;
        }
        let rtl = f.rtl_placement(parent);
        let ex = f.extras.as_deref_mut().unwrap();
        ex.query_bands(y);
        let index = ex.float_index.as_deref_mut().unwrap();
        let bands = &index.bands;
        let low = f.metrics.start.x;
        let high = low + f.metrics.inner(0).unwrap_or(U::MAX);
        let height = height.max(U::from_raw(1));
        let bottom = y + height;
        let active = bands.edges(y, bottom);
        (self.l, self.r) = active.clipped(origin.x, low, high);
        self.band_closed = active.crossed();
        if !self.float && !self.band_closed {
            if self.l > self.r {
                #[cfg(debug_assertions)]
                {
                    f.exclusion_visits += 1;
                }
                let edges = bands.edges(y, U::MAX);
                self.band_closed = edges.crossed();
                (self.l, self.r) = edges.clipped(origin.x, low, high);
            } else if ex.rects.last().is_some_and(|e| e.rect.y >= bottom)
                && index.starts.can_narrow(active)
            {
                #[cfg(debug_assertions)]
                {
                    f.exclusion_visits += 1;
                }
                let area = LayoutRect {
                    x: origin.x + low,
                    width: high - low,
                    y,
                    height,
                };
                let minimum = self.required.max(index.search.min);
                match index.opening(&ex.rects, area, minimum, active, ex.bands_from) {
                    Some(edges) => {
                        let (l, r) = edges.clipped(origin.x, low, high);
                        if (l, r) != (self.l, self.r) && r - l >= minimum {
                            (self.l, self.r) = (l, r);
                            index.search.tried = index.search.tried.max(Some(r - l));
                        }
                    }
                    None => self.band_closed = true,
                }
            }
        }
        // Inline-end cannot push the available point past inline-start.
        if rtl {
            self.l = self.l.min(if self.float { self.r } else { high });
        } else {
            self.r = self.r.max(if self.float { self.l } else { low });
        }
        self.band_closed |= (self.r - self.l).max(Z) < index.search.min;
        if self.band_closed || self.l > low || self.r < high {
            self.next = bands.next_bottom(y).map(|end| end - origin.y + start);
        }
    }
    fn band_capacity(&self, lm: logical::LogicalMargins) -> U {
        let width = self.r - self.l;
        if self.float {
            width - lm.inline_low - lm.inline_high
        } else {
            width.max(Z)
        }
    }
    /// The border box must avoid floats, but its margins may overlap them.
    fn band_offer(&self, f: &MeasuredBlockFrame, lm: logical::LogicalMargins) -> [U; 3] {
        let (low, high) = if self.float || self.next.is_none() {
            (lm.inline_low, lm.inline_high)
        } else {
            let start = f.metrics.start.x;
            let end = start + f.metrics.inner(0).unwrap_or(U::MAX);
            (
                (lm.inline_low - (self.l - start)).max(Z),
                (lm.inline_high - (end - self.r)).max(Z),
            )
        };
        // Floor the available margin box before removing the signed margins.
        let available = (self.r - self.l - low - high)
            .max(Z - lm.inline_low - lm.inline_high)
            .max(Z);
        [low, high, available]
    }
    /// CSS 2 §10.3.3: auto inline margins share the space the band leaves,
    /// never below zero, and the offset runs from the container's
    /// inline-start edge, the right one when its direction is rtl.
    fn inline_offset(&self, f: &MeasuredBlockFrame, ctx: &StepContext<'_>, width: U) -> U {
        let s = ctx.tree.style(self.node);
        let parent_writing = ctx.tree.style(ctx.node).writing;
        let rtl = f.rtl_placement(parent_writing);
        if f.metrics.inner(0).is_none() {
            return self.x;
        }
        let [lo_idx, hi_idx] = parent_writing.axis_sides(0);
        let lm = logical::LogicalMargins::from_physical(parent_writing, self.m);
        let [low, high, available] = self.band_offer(f, lm);
        let auto = |i: usize| s.margin[i] == LengthValue::Auto;
        let (start, start_auto, end_auto) = if rtl {
            (high, auto(hi_idx), auto(lo_idx))
        } else {
            (low, auto(lo_idx), auto(hi_idx))
        };
        let width = match self.inline_fit {
            InlineFit::AlignTo(estimate) => estimate,
            _ => width,
        };
        let spare = if start_auto {
            available - width
        } else {
            (self.r - self.l).max(Z) - width - lm.inline_low - lm.inline_high
        };
        let start = match (start_auto, end_auto, self.justify.position()) {
            (true, true, _) => U::from_raw(spare.raw() / 2).max(Z),
            (true, false, _) => spare.max(Z),
            (false, false, Some(position)) => start + alignment_offset(position, spare),
            _ => start,
        };
        if rtl {
            // A box narrower than its padding, borders and gutters keeps its
            // inline-end content edge where those edges put it, left of the
            // clamped content box (CSS 2 §10.3.3 measures from that edge).
            let end = match f.metrics.size[0] {
                Some(w) if w < f.metrics.edges[0] && self.r == self.l => {
                    self.l + w - f.metrics.edges[0]
                }
                _ => self.r,
            };
            end - start - width
        } else {
            self.l + start
        }
    }
    // A descendant that drops below a float loses its adjoining margin.
    // The first margin probe therefore needs the same inline origin as layout.
    fn probe_margin(
        &mut self,
        f: &MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        content: Option<MinMaxSizes>,
    ) -> FrameStep {
        let style = ctx.tree.style(self.node);
        let parent = ctx.tree.style(ctx.node).writing;
        let x = if self.justify.uses_width(f, style, parent) {
            let calc = ctx.tree.calc_table();
            let metrics = match Metrics::new(style, &self.space, calc) {
                Ok(metrics) => metrics,
                Err(error) => return error.into(),
            };
            let width = if let Some(width) = metrics.width_without_content() {
                width
            } else if let Some(range) = content {
                match metrics.resolve_natural_width(style, &self.space, calc, range) {
                    Ok((width, _)) => width,
                    Err(error) => return error.into(),
                }
            } else {
                self.stage = Stage::MarginWidth;
                return MeasuredBlockFrame::natural_width_question(
                    ctx,
                    self.node,
                    &self.space,
                    &metrics,
                );
            };
            self.inline_offset(f, ctx, width)
        } else {
            self.x
        };
        self.space.bfc_offset = Some(translate(f.origin(), point(x, self.y)));
        self.stage = Stage::Layout;
        FrameStep::Continue
    }
    // Clearance starts a new margin group. Keep any extra distance the
    // preceding margin already put between the content and the cleared edge.
    fn separate_margin(&mut self, start: U) {
        let advance = (sum(self.space.margin_strut) - start).max(Z);
        self.space.margin_origin = self.space.margin_origin + advance;
        self.space.margin_strut = margin(MarginStrut::default(), start);
    }
    // A child's start margin can include descendants. Test it before
    // adding the child's end margin or the next sibling's start margin.
    fn resolve_clearance(
        &mut self,
        f: &mut MeasuredBlockFrame,
        lead: U,
        start_margin: U,
        through: Option<MarginStrut>,
    ) -> Option<Stage> {
        if self.bfc || self.clearance.is_some() {
            return None;
        }
        let y = f.origin().y;
        if !f.adjoins {
            // An empty block can lose the preceding margin even when
            // earlier content puts its border edge below the float.
            let end = through?;
            let edge = self.space.clearance_floor?;
            if !self.separates || y + sum(end) >= edge {
                return None;
            }
            self.clearance = Some(edge - y);
            self.separate_margin(start_margin);
            return (self.space.margin_strut != self.strut).then_some(Stage::Layout);
        }
        let start = f.space.margin_origin;
        let empty = through.is_some();
        if let Some(bottom) = self.inherited_bottom.take() {
            let moving = f.extras().adjoining_floats & FLOAT_SIDES != 0;
            let anchored = moving && !f.margin_probe() && sum(f.leading) != Z;
            let fixed = f.space.adjoining_floats & CLEARED_START != 0;
            // During a leading-margin measurement the parent's own
            // position is provisional. It cannot limit a descendant's top.
            let top = if empty || f.margin_probe() || !self.space.leading_margin_only {
                start + lead
            } else {
                y.min(start + lead.max(sum(self.strut)))
            };
            if top < bottom && (!(anchored || fixed) || y < bottom) {
                self.y = bottom - y;
                self.clearance = Some(self.y);
                self.separates = !anchored;
                return (!f.margin_probe()).then_some(Stage::Band);
            }
        }
        if let Some(floor) = f.space.clearance_floor {
            if !empty && start + lead < floor && start + sum(f.leading) >= floor {
                self.y = floor - y;
                self.clearance = Some(self.y);
            }
        }
        None
    }
    fn answer(&mut self, f: &mut MeasuredBlockFrame, ctx: &StepContext<'_>) -> FrameStep {
        let FrameAnswer::Layout(id) = ctx.child.unwrap().expect("completed block child answer")
        else {
            unreachable!()
        };
        let Fragment {
            size,
            bfc_block_offset,
            exclusions_out,
            self_collapsing,
            proof,
            baselines,
            end_margin_strut,
            ..
        } = *ctx.arena.borrow(id);
        let style = ctx.tree.style(self.node);
        let parent_writing = ctx.tree.style(ctx.node).writing;
        let lm = logical::LogicalMargins::from_physical(parent_writing, self.m);
        let [child_inline, child_block] = logical::logical_size(parent_writing, size);
        if self.bfc && child_block > self.probe_height && !f.rects().is_empty() {
            let previous = (self.l, self.r, self.band_closed);
            let axis = usize::from(self.space.orthogonal_flow);
            let fluid = !self.float
                && (style.size[axis].is_auto_or_intrinsic()
                    || style.has_intrinsic_bounds(axis)
                    || style.uses_stretch(axis));
            if fluid {
                let index = f.extras().float_index.get_or_insert_default();
                index.search.own_height.get_or_insert(self.probe_height);
            }
            self.probe_height = child_block;
            self.fit_band(f, lm, parent_writing);
            if (self.l, self.r, self.band_closed) != previous {
                let top = f.origin().y + self.y;
                let index = f.extras().float_index.get_or_insert_default();
                // The box can be shorter in a wider gap, and those come before the one
                // that no later float ends.
                if fluid
                    && index.search.tried.is_some()
                    && !self.band_closed
                    && index.is_open(top, top + child_block)
                {
                    index.search.open_left = true;
                    self.reject_band(f, self.y, Z);
                } else {
                    self.reset_band(f);
                }
                return FrameStep::Continue;
            }
        }
        // CSS 2 §9.5. A float fits its margin box. An in-flow formatting
        // context must keep its aligned border box clear of the floats.
        let x = if self.float {
            if !left(style.float, parent_writing.direction) {
                self.x = self.r - lm.inline_high - child_inline;
            }
            self.x
        } else {
            self.inline_offset(f, ctx, child_inline)
        };
        if let Some(next) = self.next {
            let start = f.metrics.start.x;
            let end = start + f.metrics.inner(0).unwrap_or(U::MAX);
            let inverted = self.r < self.l;
            if child_inline > self.band_capacity(lm)
                || !self.float
                    && ((self.l > start || inverted) && x < self.l.min(self.r)
                        || (self.r < end || inverted) && x + child_inline > self.r.max(self.l))
            {
                self.reject_band(f, next, child_inline);
                return FrameStep::Continue;
            }
        }
        let origin = f.origin();
        let probing = self.space.leading_margin_only;
        let placed = self.space.bfc_offset.filter(|_| !probing);
        let lead = bfc_block_offset
            .filter(|_| !self.bfc)
            .unwrap_or_else(|| sum(self.strut));
        let collapsed = self_collapsing.then_some(end_margin_strut);
        if let Some(stage) = self.resolve_clearance(f, lead, lm.block_start, collapsed) {
            self.stage = stage;
            return FrameStep::Continue;
        }
        // An independent box can clear an inherited float at the collapsed
        // origin. Dropping to a later band for width ends that collapse.
        let adjoins = f.adjoins
            && !self.float
            && match self.clearance {
                Some(edge) => self.bfc && !self.separates && self.y == edge,
                None => self.y == self.base || f.hypothetical(),
            };
        let through = f.adjoins && self_collapsing && !self.separates;
        let mut offset = if through {
            self.base
        } else if self.bfc || f.adjoins {
            self.y
        } else if let Some(at) = placed {
            at.y - origin.y
        } else if let Some(edge) = self.clearance {
            // Both signs can reach the first content, even when they sum to zero.
            let top = if self_collapsing || probing {
                join(f.pending, end_margin_strut)
            } else {
                self.strut
            };
            edge.max(self.base + sum(top))
        } else {
            self.base + lead
        };
        if !self.bfc && !through {
            if let (Some(floor), Some(at)) = (f.space.clearance_floor, f.space.bfc_offset) {
                offset = offset.max(floor - at.y);
            }
        }
        if adjoins && placed.is_none() {
            f.resolved_leading = lead;
            if f.margin_probe() && !self_collapsing {
                f.leading = if probing {
                    end_margin_strut
                } else {
                    self.strut
                };
            }
        }
        if probing && !f.margin_probe() {
            let mut y = origin.y + offset;
            if let Some(at) = self.space.bfc_offset {
                // Losing a margin can expose another float. If the box now
                // fits above a float, restoring that margin would undo the fit.
                if self.previous_origin == Some(y) {
                    y = at.y;
                }
                self.space.leading_margin_only = y < at.y && self.margin_probes < f.rects().len();
                self.previous_origin = Some(at.y);
                self.margin_probes += 1;
            }
            if self_collapsing && self.clearance.is_some() && !self.space.leading_margin_only {
                self.separate_margin(lm.block_start);
            }
            self.space.bfc_offset = Some(point(origin.x + x, y));
            self.stage = Stage::Layout;
            return FrameStep::Continue;
        }
        let (block_offset, advance) = if style.part == Some(BoxPart::RenderedLegend) {
            let border = ctx.tree.style(ctx.node).border;
            let start = logical::physical_axis_sides(parent_writing, border)[1][0];
            f.metrics.reserve_legend(start, child_block)
        } else {
            (offset, child_block)
        };
        let p = point(x, block_offset);
        let mut visual = p;
        if style.position == Position::Relative {
            let basis = f.child_percent_basis();
            let calc = ctx.tree.calc_table();
            let shift = match relative_offset(style.inset, basis, parent_writing, calc) {
                Ok(shift) => shift,
                Err(error) => return error.into(),
            };
            visual = translate(p, logical::physical_shift_to_logical(parent_writing, shift));
        }
        f.place(ctx, id, visual);
        let parent_padding = f.metrics.padding;
        if let Some(scroll) = f.scroll_content_mut() {
            let mut sides = logical::flow_sides(parent_writing, self.m);
            if self_collapsing && !self.float {
                sides.top = Z;
                sides.bottom = Z;
            } else {
                sides.bottom = sum(margin(end_margin_strut, sides.bottom));
            }
            scroll.include_flow(
                p,
                LayoutSize {
                    width: child_inline,
                    height: child_block,
                },
                sides,
                logical::flow_sides(parent_writing, parent_padding),
                logical::flow_reverse(parent_writing),
            );
        }
        f.width = f
            .width
            .max(self.x + child_inline + lm.inline_high - f.metrics.start.x);
        if self.float {
            let rect = LayoutRect {
                x: origin.x + p.x - lm.inline_low,
                y: origin.y + p.y - lm.block_start,
                width: (child_inline + lm.inline_low + lm.inline_high).max(Z),
                height: (child_block + lm.block_start + lm.block_end).max(Z),
            };
            let side = if left(style.float, parent_writing.direction) {
                FloatSide::Left
            } else {
                FloatSide::Right
            };
            let exclusion = ExclusionRect { rect, side };
            f.extras().add_float(exclusion, origin.y);
        } else {
            if f.independent {
                let inner_w = f.metrics.inner(0).unwrap_or(Z);
                let left_edge = f.metrics.start.x;
                f.independent = ctx.arena.with(id, |frag| {
                    super::resume::child_placed_ok(frag, style, self.m, x, inner_w, left_edge)
                });
            }
            f.measured &= proof != HeightProof::Unproved;
            if style.part != Some(BoxPart::RenderedLegend)
                && parent_writing.mode == style.writing.mode
            {
                let last = super::alignment_baseline(style.display, baselines);
                f.baseline(baselines.first, last, p.y);
            }
            if self_collapsing && !self.separates {
                f.pending = margin(join(self.strut, end_margin_strut), lm.block_end);
                if adjoins {
                    f.leading = f.pending;
                    f.resolved_leading = sum(f.leading);
                }
            } else {
                f.has_content = true;
                f.adjoins = false;
                // A self-collapsing box with clearance has its border edge at
                // the clearance. The margins collapsed through it (its own top
                // and its descendants') are measured back from that edge, and
                // they and its bottom margin follow it collapsed together
                // (CSS 2 §8.3.1; the pinned browser's cleared-empty-block
                // controls and margins seed 10094).
                f.cleared_end_margin = self_collapsing;
                f.cursor = f
                    .cursor
                    .add_unit(offset - self.base)
                    .add_unit(advance)
                    .sub_unit(if f.cleared_end_margin {
                        sum(end_margin_strut)
                    } else {
                        Z
                    });
                f.pending = margin(end_margin_strut, lm.block_end);
            }
            if self_collapsing {
                let end = f.cursor.add_unit(sum(f.pending));
                let padding_end =
                    logical::physical_axis_sides(parent_writing, parent_padding)[1][1];
                if let Some(scroll) = f.scroll_content_mut() {
                    scroll.include_block_flow_end(end.add_unit(padding_end));
                }
            }
            if !self.bfc && exclusions_out != self.space.exclusions {
                if let Some(e) = exclusions_out {
                    let exported = ctx.arena.exclusions(e);
                    self.exports = exported.rects.into_vec();
                    self.scan = self.space.exclusions.map_or(0, |_| f.rects().len());
                    self.export_origin = translate(origin, p);
                    let ex = f.extras();
                    if let Some(mut from) = exported.bands_from {
                        if self.space.exclusions.is_none() && from != U::MIN {
                            from = from + self.export_origin.y;
                        }
                        if ex.bands_from != Some(from) {
                            ex.bands_from = Some(from);
                            ex.dirty_exclusions = true;
                        }
                    } else if ex.bands_from.take().is_some() {
                        ex.dirty_exclusions = true;
                    }
                    self.stage = Stage::Export;
                    return FrameStep::Continue;
                }
            }
        }
        f.phase = Phase::Children;
        FrameStep::Continue
    }
    pub fn step(&mut self, f: &mut MeasuredBlockFrame, ctx: &StepContext<'_>) -> FrameStep {
        let width_answer = || match ctx.child.unwrap().unwrap() {
            FrameAnswer::Intrinsic(sizes) => sizes,
            _ => unreachable!("an intrinsic width query returns the content range"),
        };
        let s = ctx.tree.style(self.node);
        let parent_writing = ctx.tree.style(ctx.node).writing;
        let lm = logical::LogicalMargins::from_physical(parent_writing, self.m);
        let origin = f.origin();
        match self.stage {
            Stage::Clear => {
                if matches!(self.inline_fit, InlineFit::MeasureAlignment) {
                    self.stage = Stage::Intrinsic;
                    let mut probe = self.space;
                    probe.ignore_own_size[0] = true;
                    probe.ignore_own_bounds[0] = true;
                    return MeasuredBlockFrame::intrinsic_question(ctx, self.node, &probe);
                }
                if !self.float && !self.justify.fits_content() && f.rects().is_empty() {
                    self.l = f.metrics.start.x;
                    self.r = self.l + f.metrics.inner(0).unwrap_or(U::MAX);
                    let available = (self.r - self.l - lm.inline_low - lm.inline_high).max(Z);
                    self.offer_width(s, ctx.tree.style(ctx.node), available);
                    self.x = self.l + lm.inline_low;
                    if !self.bfc {
                        self.space.exclusions = f.exclusion_id(ctx);
                        self.space.margin_strut = self.strut;
                    }
                    self.stage = Stage::Receive;
                    return f.ask_box(ctx, self.node, self.space);
                }
                if let Some(ex) = f.extras.as_deref().filter(|_| s.clear != ClearSide::None) {
                    let mut bottom = f.space.clearance_floor;
                    let mut local = false;
                    for (i, edge) in ex.clear_bottom.into_iter().enumerate() {
                        if clears(s.clear, i == 0, parent_writing.direction) {
                            bottom = bottom.max(edge);
                            local |= f.adjoins && ex.adjoining_floats & (1 << i) != 0;
                        }
                    }
                    if let Some(bottom) = bottom {
                        // Even a zero-height float moves with its adjoining margin.
                        self.separates = local || !self.bfc && !f.adjoins;
                        // Defer the floor only while a float on the other
                        // side can still move with the adjoining margins.
                        if !self.bfc && (self.separates || ex.adjoining_floats & FLOAT_SIDES == 0) {
                            self.space.clearance_floor = Some(bottom);
                        }
                        // Once the parent's start clears its float, a child
                        // with a negative margin tests its own clearance.
                        let parent_fits = f
                            .space
                            .clearance_floor
                            .is_some_and(|floor| f.space.margin_origin + sum(f.leading) >= floor);
                        if !self.bfc && f.adjoins && !local && (!f.hypothetical() || parent_fits) {
                            self.inherited_bottom = Some(bottom);
                        } else if local || !f.hypothetical() && bottom > origin.y + self.y {
                            self.y = bottom - origin.y;
                            self.clearance = Some(self.y);
                        }
                    }
                }
                if self.float {
                    let float_top = f.extras.as_deref().and_then(|e| e.float_top);
                    self.y = (self.base + if f.adjoins { Z } else { sum(f.pending) })
                        .max(self.clearance.unwrap_or(U::MIN))
                        .max(float_top.unwrap_or(U::MIN))
                        + lm.block_start;
                }
                if let InlineFit::Measure(block) = self.inline_fit {
                    self.stage = Stage::Intrinsic;
                    let mut probe = self.space;
                    probe.fixed[1] = block.map(|v| (v, Definite(true)));
                    probe.ignore_own_bounds[0] = !self.float
                        && (s.uses_stretch(0)
                            || s.uses_stretch(1)
                                && s.aspect_ratio.is_some()
                                && !s.leaf_sizing.is_replaced());
                    return MeasuredBlockFrame::intrinsic_question(ctx, self.node, &probe);
                }
                self.reset_band(f);
            }
            Stage::MarginWidth => return self.probe_margin(f, ctx, Some(width_answer())),
            Stage::Intrinsic => {
                let v = width_answer();
                if matches!(self.inline_fit, InlineFit::MeasureAlignment) {
                    if let Err(e) = self.align_ratio(ctx, Some(v)) {
                        return e.into();
                    }
                    self.stage = Stage::Clear;
                    return FrameStep::Continue;
                }
                let [min, max] = self.inline_limits;
                self.required = self.required.max(v.min_content.clamp(min, max));
                self.inline_fit = InlineFit::FitContent(
                    if matches!(self.inline_fit, InlineFit::Measure(Some(_))) {
                        self.required
                    } else {
                        v.max_content.clamp(min, max)
                    },
                );
                self.reset_band(f)
            }
            Stage::Band => {
                if self.bfc && !f.rects().is_empty() {
                    if f.extras().index_floats() {
                        #[cfg(debug_assertions)]
                        {
                            f.exclusion_visits += 1;
                        }
                        return FrameStep::Continue;
                    }
                    self.fit_band(f, lm, parent_writing);
                }
                let [low, high, available] = self.band_offer(f, lm);
                let axis = usize::from(self.space.orthogonal_flow);
                if !self.float && s.uses_stretch(axis) {
                    self.space.stretch_fit[axis] = self.next.map(|_| available);
                }
                let mut required = self.required;
                if !self.float
                    && matches!(self.inline_fit, InlineFit::FitContent(_))
                    && self.space.auto_inline == AutoInline::FitContent
                {
                    if s.max_size[0].is_stretch() {
                        required = required.min(available.max(self.inline_limits[0]));
                    }
                    if s.min_size[0].is_stretch() {
                        required = required.max(available);
                    }
                }
                if self.band_closed || required > self.band_capacity(lm) {
                    if let Some(next) = self.next {
                        self.reject_band(f, next, self.required);
                        return FrameStep::Continue;
                    }
                }
                // Earlier floats narrow the space for placing a float,
                // while its width still resolves against the containing block.
                let offer = if self.float {
                    (f.metrics.inner(0).unwrap_or(U::MAX) - low - high).max(Z)
                } else {
                    available
                };
                let width = match self.inline_fit {
                    InlineFit::FitContent(preferred) => preferred.min(offer).max(required),
                    _ => offer,
                };
                if matches!(self.inline_fit, InlineFit::FitContent(_))
                    && s.size[0] == LengthValue::Auto
                {
                    if s.display.is_grid_like() {
                        self.space.auto_inline = AutoInline::FitContent;
                    }
                    self.space.fixed[0] = Some((width.max(self.inline_limits[0]), Definite(true)))
                }
                self.offer_width(s, ctx.tree.style(ctx.node), width);
                self.x = self.l + low;
                if !self.bfc {
                    self.space.margin_strut = self.strut;
                    if !f.rects().is_empty() && has_children(ctx, self.node) {
                        self.space.exclusions = f.exclusion_id(ctx);
                        self.space.leading_margin_only = true;
                        let sides = f.extras().adjoining_floats;
                        if !f.adjoins {
                            self.space.margin_origin = origin.y + self.base;
                        } else if self.clearance.is_none() {
                            self.space.margin_origin = f.space.margin_origin;
                            self.space.adjoining_floats = sides;
                        } else {
                            // Clearing a moving float fixes the edge for
                            // the whole chain, including empty descendants.
                            self.space.margin_origin = f.space.margin_origin.min(origin.y);
                            self.space.adjoining_floats = if sides & FLOAT_SIDES != 0 {
                                CLEARED_START
                            } else {
                                0
                            };
                        }
                        // Clearing one side can leave a taller float on the
                        // other. Test the adjoining margin before fixing the
                        // origin, since that margin can clear both floats.
                        let [left, right] = f.extras().clear_bottom;
                        let past_floats = self
                            .clearance
                            .is_some_and(|edge| left.max(right) <= Some(origin.y + edge));
                        if !f.hypothetical() && (f.adjoins || past_floats) {
                            return self.probe_margin(f, ctx, None);
                        }
                    } else if self.clearance.is_some() {
                        self.space.margin_strut = margin(MarginStrut::default(), lm.block_start);
                    }
                }
                self.stage = Stage::Layout
            }
            Stage::Layout => {
                self.stage = Stage::Receive;
                return f.ask_box(ctx, self.node, self.space);
            }
            Stage::Receive => return self.answer(f, ctx),
            Stage::Export => {
                if let Some(mut e) = self.exports.get(self.scan).copied() {
                    self.scan += 1;
                    if self.space.exclusions.is_none() {
                        let p = self.export_origin;
                        e.rect.x = e.rect.x + p.x;
                        e.rect.y = e.rect.y + p.y;
                    }
                    f.extras().add_float(e, origin.y);
                } else {
                    f.phase = Phase::Children;
                }
            }
        }
        FrameStep::Continue
    }
}

#[cfg(all(test, debug_assertions))]
mod rescan {
    use super::*;
    use crate::work_seed;
    use alloc::rc::Rc;

    /// Restarts a linear scan of every exclusion at each band probe, as a
    /// scan without the interval index would.
    struct Rescan {
        frame: BlockFrame,
        seeded: bool,
    }

    impl SolverFrame for Rescan {
        fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
            let probing = matches!(self.frame.flow.phase, Phase::Flow)
                && self
                    .frame
                    .flow
                    .child
                    .as_ref()
                    .is_some_and(|c| c.bfc && matches!(c.stage, Stage::Band));
            if self.seeded && probing {
                let mut visits = 0u32;
                for e in self.frame.flow.rects() {
                    core::hint::black_box(e.rect);
                    visits += 1;
                }
                self.frame.flow.exclusion_visits += visits;
            }
            work_seed::step_once(&mut self.frame, ctx, budget)
        }
    }

    fn leaf() -> LeafMetrics {
        let px = |v: i32| U::from_raw(v * 64);
        let mut leaf = LeafMetrics::fixed([px(80), px(10)]);
        leaf.contributions[0].min_content = px(20);
        leaf
    }

    /// Exclusion probes of `n` stacked floats followed by `n` measured blocks
    /// too wide to sit beside them.
    fn probes(n: usize, seeded: bool) -> (u32, U) {
        let px = |v: f32| LengthValue::Px(v);
        let mut tree = SimpleTree::default();
        let root = tree.insert(
            None,
            BoxStyle {
                display: Display::Block,
                size: [px(100.), LengthValue::Auto],
                ..Default::default()
            },
        );
        for _ in 0..n {
            let float = BoxStyle {
                display: Display::Block,
                float: FloatSide::Left,
                size: [px(60.), px(10.)],
                ..Default::default()
            };
            tree.insert(Some(root), float);
        }
        for _ in 0..n {
            let node = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Block,
                    ..Default::default()
                },
            );
            tree.set_measured_leaf(node, tree.epoch(node), Some(Rc::new(leaf())))
                .unwrap();
        }
        let mut visits = 0;
        let frame = move |frame| -> Box<dyn SolverFrame> { Box::new(Rescan { frame, seeded }) };
        let record = |work: &LayoutWork| visits += work.exclusion_visits;
        let height = work_seed::run((tree, root), (100, 8), frame, record, |_, f| f.size.height);
        (visits, height)
    }

    /// Each float and each measured block probes the index at most twice,
    /// and the first block once more for each float bottom it passes:
    /// at most 5n probes for n floats and n blocks, at two sizes eightfold
    /// apart. Rescanning every rectangle at each probe is refused.
    #[test]
    fn band_probes_are_linear_in_floats_and_measured_blocks() {
        for n in [8, 64] {
            let start = std::time::Instant::now();
            let (visits, height) = probes(n, false);
            println!(
                "{n} floats and blocks: {visits} probes, {:?}",
                start.elapsed()
            );
            // The blocks stack below the floats.
            assert_eq!(height, U::from_raw((10 * n + 10 * n) as i32 * 64));
            let bound = 5 * n as u32;
            assert!(visits <= bound, "{n}: {visits} > {bound}");
            let (seeded, _) = probes(n, true);
            println!("{n} floats and blocks, rescanned: {seeded} probes");
            assert!(seeded > bound, "{n}: seed {seeded} within {bound}");
        }
    }
}
