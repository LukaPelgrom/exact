//! Axis mapping and the conversion between CSS sizes and used border boxes.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

pub(crate) type U = LayoutUnit;
pub(crate) const ZERO: U = U::ZERO;

#[inline]
pub(crate) fn unit(raw: i64) -> U {
    LayoutSum::from_raw(raw).saturate_to_unit()
}

#[inline]
pub(crate) fn vertical(w: Writing) -> bool {
    w.mode != WritingMode::HorizontalTb
}

#[inline]
pub(crate) fn physical(axis: usize, w: Writing) -> usize {
    axis ^ usize::from(vertical(w))
}

/// A percentage of an indefinite size counts as zero in a gap, also inside `calc()` (CSS
/// Align 3 §8.3).
pub(crate) fn used_gap(
    gap: LengthValue,
    basis: Option<U>,
    calc: &CalcTable,
) -> Result<U, UnitDiagnostic> {
    if gap.is_zero_px() {
        return Ok(ZERO);
    }
    let gap = resolve_length(gap, Some(basis.unwrap_or(ZERO)), calc)?;
    Ok(gap.unwrap_or(ZERO).max(ZERO))
}

#[inline]
pub(crate) fn side_array(s: LayoutSides) -> [U; 4] {
    [s.top, s.right, s.bottom, s.left]
}

/// A keyword needs the general solver. An unresolved percentage has no definite size.
/// Most values are automatic: only the others take a call.
#[inline(always)]
pub(crate) fn resolve_border_axis(
    value: LengthValue,
    basis: Option<U>,
    box_sizing: BoxSizing,
    edge: U,
    calc: &CalcTable,
) -> Option<Option<U>> {
    if value == LengthValue::Auto {
        return Some(None);
    }
    resolve_border_length(value, basis, box_sizing, edge, calc)
}

#[inline(never)]
fn resolve_border_length(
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
    Some(resolved.map(|n| box_sizing.border_size(n, edge)))
}

#[derive(Clone, Copy)]
pub(crate) struct BoxMetrics {
    pub padding: LayoutSides,
    pub border: LayoutSides,
    pub edges: [U; 2],
    pub size: [Option<U>; 2],
    pub min: [U; 2],
    pub max: [Option<U>; 2],
    ratio: Option<AspectRatio>,
    ratio_edges: [U; 2],
}

impl BoxMetrics {
    #[inline(never)]
    pub fn new(
        s: &BoxStyle,
        basis: [Option<U>; 2],
        inline_basis: Option<U>,
        calc: &CalcTable,
        container: Option<&ConstraintSpace>,
    ) -> Result<Self, UnitDiagnostic> {
        let include_gutter = container.is_some();
        let padding_edge = if include_gutter {
            s.padding_edge_inset()
        } else {
            s.border
        };
        let mut padding = [ZERO; 4];
        let mut edges = [ZERO; 2];
        let padded = !all_zero_edges(&s.padding);
        if padded {
            padding = resolve_nonneg_edges(&s.padding, inline_basis, calc)?;
        }
        if padded || padding_edge != LayoutSides::default() {
            edges = edge_extents(s.writing, padding, padding_edge);
        }
        let authored_edges = if include_gutter && s.is_scroll_container() {
            [0, 1].map(|a| edges[a] - s.gutter_extent(a))
        } else {
            edges
        };
        let mut min = edges;
        let mut size = [None; 2];
        let mut max = [None; 2];
        for a in 0..2 {
            let resolve = |value: LengthValue, basis: Option<U>| {
                if value.is_stretch() {
                    if let Some(space) = container {
                        return space.border_size(s, a, value, edges[a], calc);
                    }
                    return resolve_stretch(s, a, basis, inline_basis, edges[a], calc);
                }
                Ok(resolve_length(value, basis, calc)?
                    .map(|n| s.box_sizing.border_size(n, authored_edges[a]).max(edges[a])))
            };
            if s.min_size[a] != LengthValue::Auto && !s.min_size[a].is_zero_px() {
                let value = s.min_size[a];
                let basis = basis[a].or_else(|| (!value.is_stretch()).then_some(ZERO));
                min[a] = resolve(value, basis)?.unwrap_or(edges[a]);
            }
            if s.size[a] != LengthValue::Auto {
                size[a] = resolve(s.size[a], basis[a])?;
            }
            if s.max_size[a] != LengthValue::Auto {
                max[a] = resolve(s.max_size[a], basis[a])?;
            }
        }
        let ratio = s.preferred_ratio()?;
        let ratio_edges = if ratio.is_some() && s.ratio_box_sizing() == BoxSizing::ContentBox {
            authored_edges
        } else {
            [ZERO; 2]
        };
        Ok(Self {
            padding: physical_sides(padding),
            border: padding_edge,
            edges,
            ratio,
            ratio_edges,
            size,
            min,
            max,
        })
    }
    #[inline]
    pub fn clamp(&self, axis: usize, v: U) -> U {
        v.min(self.max[axis].unwrap_or(U::MAX)).max(self.min[axis])
    }
    fn fit_inner_block(
        &self,
        style: &BoxStyle,
        space: &ConstraintSpace,
        size: [Option<U>; 2],
    ) -> Option<U> {
        let [inline, block] = self.edges;
        let limits = [
            self.min[1] - block,
            self.max[1].map_or(U::MAX, |v| v - block),
        ];
        space.fit_ratio_block(style, size[1], limits, || {
            Some(self.ratio(style, 1, size[0]? + inline)? - block)
        })
    }
    pub fn has_ratio(&self) -> bool {
        self.ratio.is_some()
    }
    pub fn ratio(&self, s: &BoxStyle, to: usize, from: U) -> Option<U> {
        let edges = self.ratio_edges;
        let width = physical(to, s.writing) == 0;
        Some(self.ratio?.transfer(from - edges[1 - to], width) + edges[to])
    }
    pub fn ratio_inline_limits(&self, style: &BoxStyle) -> [U; 2] {
        let min = self.ratio(style, 0, self.min[1]);
        let max = self.max[1].and_then(|v| self.ratio(style, 0, v.max(self.min[1])));
        [min.unwrap_or(U::MIN), max.unwrap_or(U::MAX)]
    }
    pub fn constrain_ratio_inline(&self, style: &BoxStyle, size: U) -> U {
        let [min, max] = self.ratio_inline_limits(style);
        size.min(max).max(min)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Container {
    pub metrics: BoxMetrics,
    pub content_limits: ContentBlockLimits,
    pub inner: [Option<U>; 2],
    block_basis: Option<U>,
    pub definite: [bool; 2],
    /// The border-box height at which a column breaks its lines: its own height, the one that
    /// its ratio gives its width, or else its maximum. It holds even while the column is
    /// measured for its content height, without them.
    pub break_height: Option<U>,
    pub ratio_axis: Option<usize>,
    pub main: usize,
    pub reverse: [bool; 2], // physical reversal by logical axis
    pub flex_reverse: [bool; 2],
    pub gap: [U; 2],
    pub writing: Writing,
    pub text_orientation: TextOrientation,
}

// Each gap is indexed by the logical axis along which it adds space.
#[inline(always)]
pub(crate) fn gaps(
    style: &BoxStyle,
    basis: [Option<U>; 2],
    calc: &CalcTable,
) -> Result<[U; 2], UnitDiagnostic> {
    if style.gap[0].is_zero_px() && style.gap[1].is_zero_px() {
        return Ok([ZERO; 2]);
    }
    Ok([
        used_gap(style.gap[0], basis[0], calc)?,
        used_gap(style.gap[1], basis[1], calc)?,
    ])
}

impl Container {
    #[inline(never)]
    pub fn new(
        s: &BoxStyle,
        space: &ConstraintSpace,
        calc: &CalcTable,
    ) -> Result<Self, UnitDiagnostic> {
        let mut metrics = BoxMetrics::new(
            s,
            space.percent_basis,
            space.padding_basis(),
            calc,
            Some(space),
        )?;
        // A percentage does not resolve while the content is measured.
        let measuring = space.ignore_own_size[1] || space.ignore_own_bounds[1];
        let resolves = |v: LengthValue| !measuring || !v.reads_basis(calc);
        let bounded = metrics;
        for a in 0..2 {
            if space.ignore_own_bounds[a] {
                metrics.min[a] = metrics.edges[a];
                metrics.max[a] = None;
            }
        }
        let intrinsic_inline = space.needs_intrinsic_inline(s);
        let mut definite = [false; 2];
        let mut ratio_axis = None;
        let mut inner = [0, 1].map(|a| {
            if a == 0 && space.fixed[0].is_none() && intrinsic_inline {
                return None;
            }
            let specified = metrics.size[a].filter(|_| !space.ignore_own_size[a]);
            let used = space.fixed[a]
                .map(|p| p.0)
                .or_else(|| specified.map(|n| metrics.clamp(a, n)))?;
            definite[a] = space.fixed[a].is_none_or(|p| p.1 .0);
            Some((used - metrics.edges[a]).max(ZERO))
        });
        for a in 0..2 {
            if inner[a].is_none() && !space.ignore_own_size[a] && !(a == 0 && intrinsic_inline) {
                if let Some(v) =
                    inner[1 - a].and_then(|v| metrics.ratio(s, a, v + metrics.edges[1 - a]))
                {
                    inner[a] = Some(metrics.clamp(a, v) - metrics.edges[a]);
                    // A parent can fit the inline size without making the flex
                    // basis definite. The ratio still gives items a block basis.
                    definite[a] = a == 1 || definite[1 - a];
                    ratio_axis = Some(a);
                } else if a == 0 && s.display == Display::Flex && !space.orthogonal_flow {
                    if let Available::Definite(offer) = space.available[a] {
                        let inline = if space.ignore_own_size[1] {
                            offer
                        } else {
                            metrics.constrain_ratio_inline(s, offer)
                        };
                        inner[a] = Some(metrics.clamp(a, inline) - metrics.edges[a]);
                        definite[a] = true;
                    }
                }
            }
        }
        let break_height = metrics.size[1]
            .filter(|_| resolves(s.size[1]))
            .or_else(|| metrics.ratio(s, 1, inner[0]? + metrics.edges[0]))
            .or(bounded.max[1].filter(|_| resolves(s.max_size[1])))
            .map(|v| bounded.clamp(1, v));
        if let Some(block) = metrics.fit_inner_block(s, space, inner) {
            inner[1] = Some(block);
            definite[1] |= definite[0];
        }
        let main = usize::from(s.flex_direction.is_column());
        let mut content_limits = space.content_block_limits(s);
        // Descendants resolve percentages against the offer even when
        // the flex container contributes the extent of its wrapped lines.
        let offer = space
            .block_measurement_target()
            .map(|v| (v - metrics.edges[1]).max(ZERO));
        let block_basis = inner[1].filter(|_| definite[1]).or(offer);
        if let Some(target) = offer.filter(|_| s.has_content_block_limits()) {
            inner[1] = Some(target);
            definite[1] = true;
            // The line needs the definite target, but its measured extent
            // supplies the contribution for either intrinsic limit.
            content_limits = ContentBlockLimits {
                minimum: true,
                maximum: true,
            };
        }
        let mut flex_reverse = [false; 2];
        flex_reverse[main] = matches!(
            s.flex_direction,
            FlexDirection::RowReverse | FlexDirection::ColumnReverse
        );
        flex_reverse[1 - main] = s.flex_wrap.is_reverse();
        let reverse = [
            flex_reverse[0] ^ (s.writing.direction == Direction::Rtl),
            flex_reverse[1] ^ (s.writing.mode == WritingMode::VerticalRl),
        ];
        Ok(Self {
            metrics,
            content_limits,
            block_basis,
            inner,
            definite,
            break_height,
            ratio_axis,
            main,
            reverse,
            flex_reverse,
            // A fitted width resolves a column gap even when the flex basis is indefinite.
            gap: gaps(s, [inner[0], block_basis], calc)?,
            writing: s.writing,
            text_orientation: s.text_orientation,
        })
    }
    /// Whether an item stretched along `axis` has a definite size there. A line's height is
    /// definite for its items even where the container's is not (CSS Flexbox 1 §9.4,
    /// step 11).
    pub fn stretches_definitely(&self, axis: usize) -> bool {
        axis == 1 || self.definite[0]
    }
    /// Whether this is a column as wide as its widest item, whose width its items' heights
    /// can depend on. A wrapping column finds its intrinsic width by a layout, which cannot
    /// ask for it.
    pub fn fits_widest_item(&self, s: &BoxStyle, space: &ConstraintSpace) -> bool {
        self.main == 1
            && self.inner[0].is_none()
            && space.available[0] == Available::MaxContent
            && s.flex_wrap == FlexWrap::Nowrap
            && s.writing.mode == WritingMode::HorizontalTb
    }
    pub fn used_inner(&self, axis: usize, content: U) -> U {
        let target = self.inner[axis].unwrap_or_else(|| {
            self.metrics.clamp(axis, content + self.metrics.edges[axis]) - self.metrics.edges[axis]
        });
        if axis == 1 {
            self.content_limits
                .apply(target, content, self.metrics.min[1] - self.metrics.edges[1])
        } else {
            target
        }
    }
    pub fn inline_transfer(&self, style: &BoxStyle) -> Option<InlineTransfer> {
        let metrics = self.metrics;
        let block = self.inner[1].map(|h| h + metrics.edges[1]);
        let limits = [metrics.min[1], metrics.max[1].unwrap_or(U::MAX)];
        Some(InlineTransfer::new(
            style,
            metrics.ratio?,
            metrics.edges,
            block,
            limits,
        ))
    }
    pub fn set_intrinsic_inline(
        &mut self,
        style: &BoxStyle,
        border: U,
        space: &ConstraintSpace,
        calc: &CalcTable,
    ) -> Result<(), UnitDiagnostic> {
        let metrics = self.metrics;
        let automatic = !space.ignore_own_size[1] && self.inner[1].is_none();
        // An intrinsic fit already transferred the block limits before
        // resolving the preference. It can be smaller than that minimum.
        let inline = if automatic && !style.uses_intrinsic_keyword(0) {
            metrics.clamp(0, metrics.constrain_ratio_inline(style, border))
        } else {
            border
        };
        self.inner[0] = Some(metrics.clamp(0, inline) - metrics.edges[0]);
        let fitted = metrics.fit_inner_block(style, space, self.inner);
        let block = match fitted {
            None if automatic => metrics
                .ratio(style, 1, inline)
                .map(|v| metrics.clamp(1, v) - metrics.edges[1]),
            other => other,
        };
        if let Some(block) = block {
            if automatic {
                self.ratio_axis = Some(1);
            }
            self.inner[1] = Some(block);
            self.block_basis = Some(block);
            self.definite[1] = true;
        }
        self.gap = gaps(style, self.item_basis(), calc)?;
        Ok(())
    }
    pub fn basis(&self) -> [Option<U>; 2] {
        [self.inner[0].filter(|_| self.definite[0]), self.block_basis]
    }
    pub fn item_basis(&self) -> [Option<U>; 2] {
        [self.inner[0], self.block_basis]
    }
    pub fn sides(&self, axis: usize) -> [usize; 2] {
        let mut sides = self.writing.axis_sides(axis);
        if self.reverse[axis] {
            sides.swap(0, 1);
        }
        sides
    }
    pub fn point(&self, pos: [i64; 2], child: [U; 2], inner: [U; 2]) -> LayoutPoint {
        let p = side_array(self.metrics.padding);
        let b = side_array(self.metrics.border);
        let coords = [0, 1].map(|a| {
            let start = self.writing.axis_sides(a)[0];
            let v = if self.reverse[a] {
                i64::from(inner[a].raw()) - pos[a] - i64::from(child[a].raw())
            } else {
                pos[a]
            };
            unit(v + i64::from(p[start].raw()) + i64::from(b[start].raw()))
        });
        LayoutPoint {
            x: coords[physical(0, self.writing)],
            y: coords[physical(1, self.writing)],
        }
    }
    pub fn physical_reverse(&self) -> [bool; 2] {
        [0, 1].map(|axis| self.reverse[physical(axis, self.writing)])
    }
}

pub(crate) fn solver(s: &BoxStyle) -> Solver {
    match s.display {
        Display::TableRow | Display::TableCell => Solver::Table,
        display => display.child_solver(),
    }
}

pub(crate) enum SourceOrder {
    Inline {
        items: [NodeKey; 4],
        len: u8,
        head: u8,
    },
    Heap {
        items: Vec<NodeKey>,
        head: usize,
    },
}

impl Default for SourceOrder {
    fn default() -> Self {
        Self::Inline {
            items: [NodeKey::default(); 4],
            len: 0,
            head: 0,
        }
    }
}

impl SourceOrder {
    #[inline]
    pub(crate) fn from_scratch(mut items: Vec<NodeKey>) -> Self {
        items.clear();
        if items.capacity() > 0 {
            Self::Heap { items, head: 0 }
        } else {
            Self::default()
        }
    }
    #[inline]
    pub(crate) fn take_scratch(&mut self, max_cap: usize) -> Vec<NodeKey> {
        match core::mem::take(self) {
            Self::Heap { mut items, .. } if items.capacity() <= max_cap => {
                items.clear();
                items
            }
            _ => Vec::new(),
        }
    }
    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Inline { len, head, .. } => (*len - *head) as usize,
            Self::Heap { items, head } => items.len() - *head,
        }
    }
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }
    #[inline]
    pub(crate) fn push_back(&mut self, node: NodeKey, hint: usize) {
        match self {
            Self::Inline { items, len, head } => {
                if (*len as usize) < items.len() {
                    items[*len as usize] = node;
                    *len += 1;
                } else {
                    let mut vec = Vec::with_capacity(hint.max(8));
                    vec.extend_from_slice(&items[*head as usize..*len as usize]);
                    vec.push(node);
                    *self = Self::Heap {
                        items: vec,
                        head: 0,
                    };
                }
            }
            Self::Heap { items, .. } => items.push(node),
        }
    }
    #[inline]
    pub(crate) fn pop_front(&mut self) -> Option<NodeKey> {
        match self {
            Self::Inline { items, len, head } => {
                if *head < *len {
                    let node = items[*head as usize];
                    *head += 1;
                    Some(node)
                } else {
                    None
                }
            }
            Self::Heap { items, head } => {
                if *head < items.len() {
                    let node = items[*head];
                    *head += 1;
                    Some(node)
                } else {
                    None
                }
            }
        }
    }
}
