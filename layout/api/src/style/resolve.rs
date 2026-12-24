//! Length resolution from computed style values into layout units.
use super::*;
use crate::MinMaxSizes;

impl BoxStyle {
    /// A parent can read the host's ratio before it measures the leaf.
    /// Size containment suppresses that ratio at both reads (CSS Containment 2 §3.1).
    pub fn preferred_ratio(&self) -> Result<Option<AspectRatio>, UnitDiagnostic> {
        Ok(AspectRatio::preferred(self.aspect_ratio)?
            .filter(|_| !self.leaf_sizing.ratio_from_host() || self.size_containment().is_none()))
    }

    /// Transfer a border-box size through the preferred ratio in the
    /// authored sizing box. A posted gutter lies inside that box.
    pub fn transfer_border_size(
        &self,
        ratio: AspectRatio,
        edges: [LayoutUnit; 2],
        to: usize,
        from: LayoutUnit,
    ) -> LayoutUnit {
        let e = if self.ratio_box_sizing() == BoxSizing::ContentBox {
            [0, 1].map(|a| edges[a] - self.gutter_extent(a))
        } else {
            [LayoutUnit::ZERO; 2]
        };
        let width = (to == 0) ^ self.writing.mode.is_vertical();
        ratio.transfer(from - e[1 - to], width) + e[to]
    }

    /// A non-scrollable axis can use its content for an automatic minimum.
    /// The formatting context decides when that minimum applies.
    pub fn automatic_content_minimum(&self, axis: usize) -> bool {
        self.min_size[axis] == LengthValue::Auto && !self.overflow[axis].is_scrollable()
    }

    /// An intrinsic maximum caps the automatic minimum at the size
    /// transferred through the preferred ratio.
    pub fn ratio_can_grow_to_content(&self, axis: usize) -> bool {
        self.automatic_content_minimum(axis) && !self.max_size[axis].is_intrinsic_keyword()
    }

    pub fn uses_intrinsic_keyword(&self, axis: usize) -> bool {
        self.size[axis].is_intrinsic_keyword() || self.has_intrinsic_bounds(axis)
    }

    pub fn has_intrinsic_bounds(&self, axis: usize) -> bool {
        self.min_size[axis].is_intrinsic_keyword() || self.max_size[axis].is_intrinsic_keyword()
    }

    pub fn has_content_block_limits(&self) -> bool {
        self.has_intrinsic_bounds(1)
            && !self.leaf_sizing.is_replaced()
            && matches!(AspectRatio::preferred(self.aspect_ratio), Ok(None))
    }

    pub fn has_stretch_size(&self) -> bool {
        self.uses_stretch(0) || self.uses_stretch(1)
    }

    pub fn uses_stretch(&self, axis: usize) -> bool {
        self.size[axis].is_stretch()
            || self.min_size[axis].is_stretch()
            || self.max_size[axis].is_stretch()
    }

    /// Before a flex item merges its preferred sizes with flex-specific keywords,
    /// both representations can require intrinsic measurement.
    pub fn has_item_keywords(&self) -> bool {
        self.flex_item_keywords != FlexItemKeywords::default()
            || self.uses_intrinsic_keyword(0)
            || self.size[1].is_intrinsic_keyword()
    }

    #[inline]
    pub fn needs_general_sizing(&self) -> bool {
        // An intrinsic block limit can depend on the distributed main size.
        self.uses_stretch(0)
            || self.size[1].is_stretch()
            || matches!(self.min_size[1], LengthValue::Keyword(_))
            || matches!(self.max_size[1], LengthValue::Keyword(_))
            || matches!(self.flex_basis, LengthValue::Keyword(_))
    }

    /// Whether no scrollbar gutter takes room, and no scroll container aligns baselines.
    #[inline]
    pub fn has_no_gutter(&self) -> bool {
        self.gutter_extent(0) == LayoutUnit::ZERO
            && self.gutter_extent(1) == LayoutUnit::ZERO
            && !(self.is_scroll_container() && self.align_items == AlignItems::Baseline)
    }

    /// Whether the cold flex path can lay out a container of this style, whatever it holds.
    pub fn is_simple_flex(&self) -> bool {
        self.display == Display::Flex
            && self.writing == Writing::default()
            && matches!(self.flex_wrap, FlexWrap::Nowrap | FlexWrap::Wrap)
            && self.has_no_gutter()
            && self.block.is_none()
            && !self.uses_intrinsic_keyword(0)
            && !self.needs_general_sizing()
    }

    /// Whether the cold flex path can place and size an in-flow item of this style.
    pub fn is_plain_item(&self) -> bool {
        matches!(self.position, Position::Static | Position::Relative)
            && self.order == 0
            && self.float == FloatSide::None
            && self.writing == Writing::default()
            && self.block.is_none()
            && !self.has_item_keywords()
            && !self.needs_general_sizing()
    }

    /// The yes answers of `is_simple_flex` and `is_plain_item` that one short look at a style
    /// proves, for `SubtreeHints::node_flags`. Every style write pays for it.
    #[inline]
    pub(crate) fn cold_flex_flags(&self) -> u8 {
        let keyword = |v: &LengthValue| matches!(v, LengthValue::Keyword(_));
        let keywords = keyword(&self.size[0])
            | keyword(&self.size[1])
            | keyword(&self.min_size[0])
            | keyword(&self.min_size[1])
            | keyword(&self.max_size[0])
            | keyword(&self.max_size[1])
            | keyword(&self.flex_basis);
        if keywords | self.block.is_some() || self.writing != Writing::default() {
            return 0;
        }
        let flex = self.display == Display::Flex
            && matches!(self.flex_wrap, FlexWrap::Nowrap | FlexWrap::Wrap)
            && self.has_no_gutter();
        let item = matches!(self.position, Position::Static | Position::Relative)
            & (self.order == 0)
            & (self.float == FloatSide::None)
            & (self.flex_item_keywords == FlexItemKeywords::default());
        (u8::from(flex) * SubtreeHints::NODE_SIMPLE_FLEX)
            | (u8::from(item) * SubtreeHints::NODE_PLAIN_ITEM)
    }
}

pub fn min_block_is_zero_or_unresolved(style: &BoxStyle, calc: &CalcTable) -> bool {
    matches!(
        resolve_minimum(style.min_size[1], None, calc),
        Ok(None) | Ok(Some(LayoutUnit::ZERO))
    )
}

/// Overflow cannot add a scrollbar or reserve a gutter on either axis.
#[inline]
pub fn non_scrolling_overflow(style: &BoxStyle) -> bool {
    style
        .overflow
        .iter()
        .all(|value| matches!(value, Overflow::Visible | Overflow::Clip | Overflow::Hidden))
        && style.gutter_extent(0) == LayoutUnit::ZERO
        && style.gutter_extent(1) == LayoutUnit::ZERO
}

impl MinMaxSizes {
    pub fn fixed(size: LayoutUnit) -> Self {
        Self {
            min_content: size,
            max_content: size,
        }
    }

    /// The fit-content size in the offered space (CSS Sizing 3 §5.1).
    pub fn fit(&self, offer: Available) -> LayoutUnit {
        match offer {
            Available::MinContent => self.min_content,
            Available::MaxContent => self.max_content,
            Available::Definite(size) => size.min(self.max_content).max(self.min_content),
        }
    }

    /// Intrinsic bounds and numeric limits meet at the border box. During
    /// intrinsic measurement no definite offer constrains fit-content.
    pub fn inline_limits(
        self,
        style: &BoxStyle,
        [min, max]: [LayoutUnit; 2],
        offer: Option<LayoutUnit>,
        ignore_bounds: bool,
    ) -> [LayoutUnit; 2] {
        if ignore_bounds {
            return [min, max];
        }
        let bound = |v: LengthValue| v.intrinsic_keyword()?.evaluate(self, offer);
        [
            min.max(bound(style.min_size[0]).unwrap_or(min)),
            max.min(bound(style.max_size[0]).unwrap_or(max)),
        ]
    }

    /// Bound each content size by the box's limits. A `fit-content` limit is the content
    /// size itself (CSS Sizing 3 §5.1).
    pub fn contribution(
        self,
        style: &BoxStyle,
        limits: [LayoutUnit; 2],
        ignore_bounds: bool,
        preferred: Option<SizeKeyword>,
        specified: Option<LayoutUnit>,
    ) -> Self {
        let at = |offer| {
            let limits = self.inline_limits(style, limits, Some(offer), ignore_bounds);
            self.constrained(limits, preferred, specified)
        };
        Self {
            min_content: at(self.min_content).min_content,
            max_content: at(self.max_content).max_content,
        }
    }

    /// A preferred min-content or max-content collapses the range to one
    /// size. Fit-content keeps both endpoints until the offer is known.
    pub fn constrained(
        self,
        [min, max]: [LayoutUnit; 2],
        preferred: Option<SizeKeyword>,
        specified: Option<LayoutUnit>,
    ) -> Self {
        let fixed = match preferred {
            Some(SizeKeyword::MinContent) => Some(self.min_content),
            Some(SizeKeyword::MaxContent) => Some(self.max_content),
            Some(_) => None,
            None => specified,
        };
        let clamp = |v| fixed.unwrap_or(v).min(max).max(min);
        Self {
            min_content: clamp(self.min_content),
            max_content: clamp(self.max_content),
        }
    }
}

impl crate::IntrinsicInput {
    pub fn inline_contribution(
        &self,
        style: &BoxStyle,
        sizes: MinMaxSizes,
        limits: [LayoutUnit; 2],
        specified: Option<LayoutUnit>,
    ) -> MinMaxSizes {
        let (preferred, specified) = if self.ignore_preferred_inline_size {
            (None, None)
        } else {
            (style.size[0].intrinsic_keyword(), specified)
        };
        sizes.contribution(
            style,
            limits,
            self.ignore_inline_bounds,
            preferred,
            specified,
        )
    }
}

/// Total padding, border and gutter on the logical inline and block axes.
#[inline]
pub fn box_edges(
    style: &BoxStyle,
    inline: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 2], UnitDiagnostic> {
    let padding = resolve_nonneg_edges(&style.padding, inline, calc)?;
    Ok(edge_extents(
        style.writing,
        padding,
        style.padding_edge_inset(),
    ))
}

/// The inset includes any gutter already reserved by this formatting context.
#[inline]
pub fn edge_extents(
    writing: Writing,
    [top, right, bottom, left]: [LayoutUnit; 4],
    inset: LayoutSides,
) -> [LayoutUnit; 2] {
    logical_size(
        writing,
        LayoutSize {
            width: left + right + inset.left + inset.right,
            height: top + bottom + inset.top + inset.bottom,
        },
    )
}

/// A definite block size supplies both intrinsic inline sizes. Otherwise
/// the transferred block limits constrain each content contribution.
pub struct InlineTransfer {
    pub size: Option<LayoutUnit>,
    pub limits: [LayoutUnit; 2],
    pub content_minimum: bool,
}

impl InlineTransfer {
    pub fn new(
        style: &BoxStyle,
        ratio: AspectRatio,
        edges: [LayoutUnit; 2],
        block: Option<LayoutUnit>,
        [lo, hi]: [LayoutUnit; 2],
    ) -> Self {
        let transfer = |v| style.transfer_border_size(ratio, edges, 0, v).max(edges[0]);
        let upper = if hi == LayoutUnit::MAX {
            hi
        } else {
            transfer(hi)
        };
        Self {
            size: block.map(transfer),
            limits: [transfer(lo), upper],
            content_minimum: style.ratio_can_grow_to_content(0),
        }
    }

    pub fn apply(&self, content: MinMaxSizes) -> MinMaxSizes {
        if let Some(mut size) = self.size {
            if self.content_minimum {
                size = size.max(content.min_content);
            }
            MinMaxSizes::fixed(size)
        } else {
            content.constrained(self.limits, None, None)
        }
    }
}

/// Block limits that depend on the fitted inline size. With an automatic
/// target the preferred ratio supplies the block size as well.
pub struct BlockFit {
    pub target: Option<LayoutUnit>,
    pub limits: [LayoutUnit; 2],
}

impl BlockFit {
    /// The size transferred through the ratio supplies the intrinsic limits.
    pub fn resolve(self, style: &BoxStyle, content: LayoutUnit) -> LayoutUnit {
        let [min, max] = self.limits;
        let target = self.target.unwrap_or(content).min(max).max(min);
        ContentBlockLimits::from_style(style).apply(target, content, min)
    }

    pub fn apply(self, space: &mut crate::ConstraintSpace, style: &BoxStyle, content: LayoutUnit) {
        space.fixed[1] = Some((self.resolve(style, content), Definite(true)));
        space.ignore_own_bounds[1] = true;
    }
}

/// Clamp the assigned block size after laying out the contents. The
/// original offer remains the percentage basis for the children.
#[derive(Clone, Copy, Default)]
pub struct ContentBlockLimits {
    pub minimum: bool,
    pub maximum: bool,
}

impl ContentBlockLimits {
    fn from_style(style: &BoxStyle) -> Self {
        Self {
            minimum: style.min_size[1].is_intrinsic_keyword(),
            maximum: style.max_size[1].is_intrinsic_keyword(),
        }
    }

    pub fn any(self) -> bool {
        self.minimum || self.maximum
    }

    /// Supply the target, measured extent and resolved minimum in the
    /// same sizing box. An intrinsic maximum cannot lower that minimum.
    pub fn apply(self, target: LayoutUnit, content: LayoutUnit, minimum: LayoutUnit) -> LayoutUnit {
        let content = content.max(minimum);
        match (self.minimum, self.maximum) {
            (true, true) => content,
            (true, false) => target.max(content),
            (false, true) => target.min(content),
            (false, false) => target,
        }
    }
}

impl crate::ConstraintSpace {
    /// Whether a block size the ratio supplies has the content as its minimum. A percentage
    /// without a basis takes the ratio's size too, but has no such minimum.
    pub fn ratio_block_grows_to_content(&self, style: &BoxStyle) -> bool {
        (self.ignore_own_size[1] || style.size[1].is_auto_or_intrinsic())
            && style.automatic_content_minimum(1)
    }

    /// Apply intrinsic block limits after fitting the inline axis. The parent
    /// owns fixed assignments and can request the unconstrained contribution.
    pub fn fit_ratio_block(
        &self,
        style: &BoxStyle,
        target: Option<LayoutUnit>,
        limits: [LayoutUnit; 2],
        transferred: impl FnOnce() -> Option<LayoutUnit>,
    ) -> Option<LayoutUnit> {
        if self.fixed[1].is_some()
            || self.ignore_own_size[1]
            || self.ignore_own_bounds[1]
            || !style.has_intrinsic_bounds(1)
        {
            return None;
        }
        Some(BlockFit { target, limits }.resolve(style, transferred()?))
    }

    pub fn needs_intrinsic_inline(&self, style: &BoxStyle) -> bool {
        (!self.ignore_own_size[0] && style.size[0].is_intrinsic_keyword())
            || (!self.ignore_own_bounds[0] && style.has_intrinsic_bounds(0))
    }

    pub fn inline_offer(&self) -> Option<LayoutUnit> {
        match self.available[0] {
            Available::Definite(width) => Some(width),
            _ => None,
        }
    }

    /// The content range supplies intrinsic keywords. Alignment can still
    /// require a different automatic size even at the same definite offer.
    pub fn fit_intrinsic_inline(
        &self,
        style: &BoxStyle,
        sizes: MinMaxSizes,
        transfer: Option<InlineTransfer>,
    ) -> (MinMaxSizes, LayoutUnit) {
        let fit_content = self.auto_inline == crate::AutoInline::FitContent
            || self.orthogonal_flow
            || matches!(
                style.display,
                Display::InlineGrid | Display::InlineFlex | Display::InlineBlock | Display::Table
            );
        let automatic = match self.available[0] {
            Available::Definite(width) if !fit_content => width,
            offer => sizes.fit(offer),
        };
        let Some(fit) = transfer.filter(|_| !self.ignore_own_size[0]) else {
            return (sizes, automatic);
        };
        let preferred = if self.auto_inline == crate::AutoInline::Stretch {
            automatic
        } else {
            fit.size
                .unwrap_or(automatic.min(fit.limits[1]).max(fit.limits[0]))
        };
        (fit.apply(sizes), preferred)
    }

    pub fn content_block_limits(&self, style: &BoxStyle) -> ContentBlockLimits {
        if self.ignore_own_bounds[1] || !style.has_content_block_limits() {
            return ContentBlockLimits::default();
        }
        ContentBlockLimits::from_style(style)
    }

    /// Numeric and stretch bounds before resolving intrinsic keywords.
    pub fn border_limits(
        &self,
        style: &BoxStyle,
        axis: usize,
        edges: LayoutUnit,
        calc: &CalcTable,
    ) -> Result<[LayoutUnit; 2], UnitDiagnostic> {
        Ok([
            self.border_minimum(style, axis, edges, calc)?
                .unwrap_or(edges),
            self.border_size(style, axis, style.max_size[axis], edges, calc)?
                .unwrap_or(LayoutUnit::MAX),
        ])
    }

    /// The minimum size to the border box.
    #[inline]
    pub fn border_minimum(
        &self,
        style: &BoxStyle,
        axis: usize,
        edges: LayoutUnit,
        calc: &CalcTable,
    ) -> Result<Option<LayoutUnit>, UnitDiagnostic> {
        let value = style.min_size[axis];
        if let (LengthValue::Calc(_), None) = (value, self.percent_basis[axis]) {
            let size = resolve_minimum(value, None, calc)?;
            return Ok(size.map(|v| style.specified_border_size(v, axis, edges)));
        }
        self.border_size(style, axis, value, edges, calc)
    }

    /// Resolve a preferred size or limit to the border box (CSS Sizing 4 §3.2).
    #[inline(always)]
    pub fn border_size(
        &self,
        style: &BoxStyle,
        axis: usize,
        value: LengthValue,
        edges: LayoutUnit,
        calc: &CalcTable,
    ) -> Result<Option<LayoutUnit>, UnitDiagnostic> {
        if value == LengthValue::Auto {
            return Ok(None);
        }
        self.border_size_given(style, axis, value, edges, calc)
    }

    #[inline(never)]
    fn border_size_given(
        &self,
        style: &BoxStyle,
        axis: usize,
        value: LengthValue,
        edges: LayoutUnit,
        calc: &CalcTable,
    ) -> Result<Option<LayoutUnit>, UnitDiagnostic> {
        let basis = self.percent_basis[axis];
        if value.is_stretch() {
            if let Some(room) = self.stretch_fit[axis] {
                return Ok(Some(room.max(edges)));
            }
            return resolve_stretch(style, axis, basis, self.padding_basis(), edges, calc);
        }
        let size = resolve_length(value, basis, calc)?;
        Ok(size.map(|v| style.specified_border_size(v, axis, edges)))
    }
}

/// Fit the margin box to a definite size. Automatic margins count as
/// zero and the content box cannot be negative.
#[inline]
pub fn resolve_stretch(
    style: &BoxStyle,
    axis: usize,
    basis: Option<LayoutUnit>,
    inline_basis: Option<LayoutUnit>,
    edges: LayoutUnit,
    calc: &CalcTable,
) -> Result<Option<LayoutUnit>, UnitDiagnostic> {
    let Some(avail) = basis else {
        return Ok(None);
    };
    let m = resolve_margins(style, inline_basis, calc)?;
    let [a, b] = style.writing.axis_sides(axis);
    Ok(Some((avail - m[a] - m[b]).max(edges)))
}

/// Resolve an authored length once. Indefiniteness is separate from an invalid value.
#[inline]
pub fn resolve_length(
    value: LengthValue,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<Option<LayoutUnit>, UnitDiagnostic> {
    match value {
        LengthValue::Auto => Ok(None),
        LengthValue::Keyword(k) if k.is_intrinsic() || k == SizeKeyword::Stretch => Ok(None),
        LengthValue::Px(px) if (px.to_bits() & 0x7fff_ffff) == 0 => Ok(Some(LayoutUnit::ZERO)),
        LengthValue::Px(px) => {
            LayoutUnit::saturating_from_f64(f64::from(px), Rounding::Trunc).map(Some)
        }
        other => resolve_length_slow(other, basis, calc),
    }
}

#[inline(never)]
fn resolve_length_slow(
    value: LengthValue,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<Option<LayoutUnit>, UnitDiagnostic> {
    let px = match value {
        LengthValue::Auto => return Ok(None),
        LengthValue::Keyword(k) if k.is_intrinsic() || k == SizeKeyword::Stretch => {
            return Ok(None)
        }
        LengthValue::Keyword(_) => return Err(UnitDiagnostic::NeedsIntrinsicSize),
        LengthValue::Px(px) => f64::from(px),
        // A programmatic fraction that is not finite is refused whether or
        // not the basis is definite, in either representation.
        LengthValue::Percent(p) => {
            if !p.is_finite() {
                return Err(UnitDiagnostic::NanInput);
            }
            let Some(basis) = basis else { return Ok(None) };
            percent_px(basis, p)
        }
        LengthValue::AuthoredPercent(p) => return Ok(basis.map(|basis| p.against(basis))),
        LengthValue::Calc(id) => {
            let expr = calc.get(id);
            if expr.has_nan() || expr.fraction.is_infinite() {
                // A comparison's entry is marked by an infinite fraction;
                // every comparison the table holds reads its basis.
                let Some(compare) = calc.compare else {
                    return Err(UnitDiagnostic::NanInput);
                };
                let Some(basis) = basis else { return Ok(None) };
                compare(calc, id, basis)
            } else {
                let basis = if !expr.reads_basis() {
                    LayoutUnit::ZERO
                } else {
                    let Some(basis) = basis else { return Ok(None) };
                    basis
                };
                expr.at(basis)
            }
        }
    };
    LayoutUnit::saturating_from_f64(px, Rounding::Trunc).map(Some)
}

/// A minimum size. Without a basis the percentage in a sum counts as zero and the rest
/// still holds (CSS Sizing 3 §5.2.1).
#[inline]
pub fn resolve_minimum(
    value: LengthValue,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<Option<LayoutUnit>, UnitDiagnostic> {
    let cyclic = basis.is_none() && matches!(value, LengthValue::Calc(_));
    resolve_length(
        value,
        if cyclic {
            Some(LayoutUnit::ZERO)
        } else {
            basis
        },
        calc,
    )
}

/// Resolve each length against its own axis basis.
#[inline]
pub fn resolve_lengths<const N: usize>(
    values: [LengthValue; N],
    bases: [Option<LayoutUnit>; N],
    calc: &CalcTable,
) -> Result<[Option<LayoutUnit>; N], UnitDiagnostic> {
    let mut resolved = [None; N];
    for i in 0..N {
        if values[i] != LengthValue::Auto {
            resolved[i] = resolve_length(values[i], bases[i], calc)?;
        }
    }
    Ok(resolved)
}

/// An edge length: signed for a margin, and otherwise never below zero.
#[inline(always)]
fn held<const SIGNED: bool>(value: LayoutUnit) -> LayoutUnit {
    if SIGNED {
        value
    } else {
        value.max(LayoutUnit::ZERO)
    }
}

#[inline(always)]
fn resolve_edge_px<const SIGNED: bool>(px: f32) -> Result<LayoutUnit, UnitDiagnostic> {
    LayoutUnit::saturating_from_f64(f64::from(px), Rounding::Trunc).map(held::<SIGNED>)
}

#[inline]
fn resolve_edge<const SIGNED: bool>(
    value: LengthValue,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<LayoutUnit, UnitDiagnostic> {
    let basis = match value {
        LengthValue::Auto => return Ok(LayoutUnit::ZERO),
        LengthValue::Px(px) => return resolve_edge_px::<SIGNED>(px),
        // CSS Box Sizing 3 §5.2.1: a cyclic percentage in an edge resolves against 0
        // during intrinsic sizing, so `calc()` keeps its fixed length terms.
        LengthValue::Calc(_) => basis.or(Some(LayoutUnit::ZERO)),
        _ => basis,
    };
    let resolved = resolve_length_slow(value, basis, calc)?;
    Ok(held::<SIGNED>(resolved.unwrap_or(LayoutUnit::ZERO)))
}

#[inline(always)]
fn resolve_edges<const SIGNED: bool>(
    values: &[LengthValue; 4],
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 4], UnitDiagnostic> {
    if let [LengthValue::Px(t), LengthValue::Px(r), LengthValue::Px(b), LengthValue::Px(l)] =
        *values
    {
        let [tb, rb, bb, lb] = [t, r, b, l].map(f32::to_bits);
        if ((tb | rb | bb | lb) & 0x7fff_ffff) == 0 {
            return Ok([LayoutUnit::ZERO; 4]);
        }
        let top = resolve_edge_px::<SIGNED>(t)?;
        if tb == bb {
            if tb == rb && tb == lb {
                return Ok([top; 4]);
            }
            if rb == lb {
                let side = resolve_edge_px::<SIGNED>(r)?;
                return Ok([top, side, top, side]);
            }
        }
        return Ok([
            top,
            resolve_edge_px::<SIGNED>(r)?,
            resolve_edge_px::<SIGNED>(b)?,
            resolve_edge_px::<SIGNED>(l)?,
        ]);
    }
    resolve_edges_slow::<SIGNED>(values, basis, calc)
}

#[cold]
#[inline(never)]
fn resolve_edges_slow<const SIGNED: bool>(
    values: &[LengthValue; 4],
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 4], UnitDiagnostic> {
    Ok([
        resolve_edge::<SIGNED>(values[0], basis, calc)?,
        resolve_edge::<SIGNED>(values[1], basis, calc)?,
        resolve_edge::<SIGNED>(values[2], basis, calc)?,
        resolve_edge::<SIGNED>(values[3], basis, calc)?,
    ])
}

#[inline]
pub fn all_zero_edges(edges: &[LengthValue; 4]) -> bool {
    edges[0].is_zero_px() && edges[1].is_zero_px() && edges[2].is_zero_px() && edges[3].is_zero_px()
}

/// Resolve four non-negative edge lengths (such as padding) against a shared basis.
#[inline]
pub fn resolve_nonneg_edges(
    values: &[LengthValue; 4],
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 4], UnitDiagnostic> {
    if all_zero_edges(values) {
        return Ok([LayoutUnit::ZERO; 4]);
    }
    resolve_nonneg_edges_slow(values, basis, calc)
}

#[inline(never)]
fn resolve_nonneg_edges_slow(
    values: &[LengthValue; 4],
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 4], UnitDiagnostic> {
    resolve_edges::<false>(values, basis, calc)
}

/// A horizontal box's padding, and `padding` and `border` together in each axis.
#[inline(always)]
pub fn pad_and_edges(
    padding: &[LengthValue; 4],
    b: LayoutSides,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<([LayoutUnit; 4], [LayoutUnit; 2]), UnitDiagnostic> {
    if all_zero_edges(padding) {
        let edges = if b == LayoutSides::default() {
            [LayoutUnit::ZERO; 2]
        } else {
            [b.left + b.right, b.top + b.bottom]
        };
        return Ok(([LayoutUnit::ZERO; 4], edges));
    }
    let pad = resolve_nonneg_edges(padding, basis, calc)?;
    let edges = [
        pad[3] + pad[1] + b.left + b.right,
        pad[0] + pad[2] + b.top + b.bottom,
    ];
    Ok((pad, edges))
}

/// Resolve four signed edge lengths (such as margin, with `auto` mapped to zero) against a shared basis.
#[inline(never)]
pub fn resolve_signed_edges(
    values: &[LengthValue; 4],
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 4], UnitDiagnostic> {
    resolve_edges::<true>(values, basis, calc)
}

/// Used physical margins. CSS Box 4 §3.3 truncates adjoining margins before
/// sizing and placement, while leaving their computed values intact.
#[inline]
pub fn resolve_margins(
    style: &BoxStyle,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 4], UnitDiagnostic> {
    let mut margins = resolve_signed_edges(&style.margin, basis, calc)?;
    if style.trimmed_margins != [false; 4] {
        for (value, trim) in margins.iter_mut().zip(style.trimmed_margins) {
            if trim {
                *value = LayoutUnit::ZERO;
            }
        }
    }
    Ok(margins)
}
