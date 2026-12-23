use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

/// The height of a table's captions, which its own height and flex basis leave out: what
/// its first row is moved down by.
#[cold]
fn captions_height(ctx: &StepContext<'_>, table: FragmentId, style: &BoxStyle) -> U {
    ctx.arena.with(table, |f| {
        let row = f.children.iter().find(|child| {
            let node = ctx.arena.with(child.fragment, |f| f.node);
            ctx.tree.style(node).part != Some(BoxPart::TableCaption)
        });
        let gap = resolve_length(style.gap[1], None, ctx.tree.calc_table());
        let gap = gap.ok().flatten().unwrap_or_default();
        row.map_or(ZERO, |row| {
            row.offset.y - f.border.top - f.padding.top - gap
        })
    })
}

pub(crate) fn intrinsic_input(
    tree: &dyn LayoutTree,
    node: NodeKey,
    space: &ConstraintSpace,
) -> IntrinsicInput {
    IntrinsicInput {
        writing: tree.style(node).writing,
        ignore_inline_bounds: space.ignore_own_bounds[0] || space.orthogonal_flow,
        ..space.intrinsic_input(tree.epoch(node))
    }
}

pub(crate) struct Item {
    pub node: NodeKey,
    pub mode: WritingMode,
    pub metrics: BoxMetrics,
    pub keywords: FlexItemKeywords,
    pub axis: usize, // main axis in the child's writing mode
    pub margin: [U; 4],
    pub auto: [bool; 4],
    pub align: AlignItems,
    pub stretch: bool,
    pub stretch_bound: bool,
    pub quirks_bound: bool,
    single_line: bool,
    ratio_inline_bounds: bool,
    unresolved_height: bool,
    needs_inline_fit: bool,
    pub base: Option<U>, // content box
    pub basis_from_length: bool,
    pub basis_definite: bool,
    pub minimum: Option<U>,
    pub deferred: bool,
    /// The content question asked for the max-content contribution only, so its
    /// answer supplies the base size and leaves the minimum to a shrinking line.
    pub max_content_only: bool,
    pub cross: Option<U>, // border box
    cross_size_suggestion: Option<U>,
    fitted_cross_max: Option<U>,
    pub natural: U,
    pub natural_cross: bool,
    pub relative: bool,
    pub clips_overflow: bool,
    pub final_id: Option<FragmentId>,
}

// A single column can stretch items to its fitted width before measuring
// their content. A row needs a definite height and wrapping needs line sizes.
fn stretch_line(c: &Container, stretch: bool, single_line: bool) -> Option<U> {
    c.inner[1 - c.main].filter(|_| stretch && single_line && (c.main == 1 || c.definite[1]))
}

impl Item {
    pub fn shares_baseline(&self, c: &Container) -> bool {
        matches!(self.align, AlignItems::Baseline | AlignItems::LastBaseline)
            && !c.sides(1 - c.main).into_iter().any(|side| self.auto[side])
    }

    #[inline(never)]
    pub fn new(
        node: NodeKey,
        parent: &BoxStyle,
        s: &BoxStyle,
        c: &Container,
        calc: &CalcTable,
        empty_box: bool,
    ) -> Result<Self, UnitDiagnostic> {
        let swap = usize::from(vertical(s.writing) != vertical(c.writing));
        let axis = c.main ^ swap;
        let other = 1 - axis;
        let basis = c.item_basis();
        // The gutter consumes part of the item after its CSS size is assigned.
        let mut metrics = BoxMetrics::new(s, [basis[swap], basis[1 ^ swap]], basis[0], calc, None)?;
        let basis_length = match s.flex_basis {
            LengthValue::Keyword(SizeKeyword::Content) => None,
            LengthValue::Keyword(SizeKeyword::Stretch) => {
                resolve_stretch(s, axis, basis[c.main], basis[0], metrics.edges[axis], calc)?
            }
            value => resolve_length(value, basis[c.main], calc)?,
        };
        let mut margin = resolve_signed_edges(&s.margin, basis[0], calc)?;
        if let Some(outset) = &s.flex_outset {
            // Keep automatic margins automatic. Their share of free space
            // can move the item away from an edge on a later resize.
            for (amount, by) in margin.iter_mut().zip(outset.by) {
                *amount = *amount - by;
            }
            // Exclude the extension from the shrink weight, without making
            // it a second physical minimum when padding fills the band.
            let physical = metrics.edges[axis];
            let mut edge = physical + outset.fixed;
            if s.box_sizing == BoxSizing::BorderBox {
                edge = edge
                    .min(basis_length.or(metrics.size[axis]).unwrap_or(U::MAX))
                    .min(metrics.max[axis].unwrap_or(U::MAX))
                    .max(physical);
            }
            metrics.edges[axis] = edge;
            metrics.min[axis] = metrics.min[axis].max(edge);
            metrics.size[axis] = metrics.size[axis].map(|n| n.max(edge));
        }
        let auto = s.margin.map(|v| v == LengthValue::Auto);
        let (align, stretch) = s.cross_alignment(parent, other);
        let single_line = parent.flex_wrap == FlexWrap::Nowrap;
        let mut keywords = s.flex_item_keywords;
        for a in 0..2 {
            if keywords.preferred(a).is_none() {
                if let Some(kw) = s.size[a].intrinsic_keyword() {
                    let mapped = match kw {
                        SizeKeyword::MinContent => IntrinsicSizeKeyword::MinContent,
                        SizeKeyword::MaxContent => IntrinsicSizeKeyword::MaxContent,
                        SizeKeyword::FitContent => IntrinsicSizeKeyword::FitContent,
                        _ => unreachable!(),
                    };
                    keywords.set_preferred(a, Some(mapped));
                }
            }
        }
        // Stretch already fits the border box regardless of box-sizing.
        // The shrink weight uses only the content inside it (Flexbox §9.7).
        let explicit = basis_length.map(|v| {
            if s.flex_basis.is_stretch() || s.box_sizing == BoxSizing::BorderBox {
                (v - metrics.edges[axis]).max(ZERO)
            } else {
                v.max(ZERO)
            }
        });
        let specified = metrics.size[axis].map(|v| v - metrics.edges[axis]);
        let auto_basis = s.flex_basis == LengthValue::Auto && keywords.basis().is_none();
        let base = explicit.or(specified.filter(|_| auto_basis));
        let measure_cross = leaf_fits_bounds(s, other);
        // A table's height does not cover its caption, or cells that need more.
        let sizes_itself = other == 1 && s.display == Display::Table;
        let cross = metrics.size[other]
            .filter(|_| !measure_cross && !sizes_itself)
            .map(|v| metrics.clamp(other, v));
        let transfer_cross = cross.or_else(|| {
            let line = stretch_line(c, stretch && !measure_cross, single_line)?;
            let [start, end] = c.sides(1 - c.main);
            Some(metrics.clamp(other, line - margin[start] - margin[end]))
        });
        // The contained inner size can supply the flex basis while the
        // automatic main minimum stays zero (LLP 1186.000 S5.2).
        let automatic = s.size_containment().is_none() && s.automatic_content_minimum(axis);
        let no_ratio = s.aspect_ratio.is_none() && !s.leaf_sizing.is_replaced();
        // A table in a column is measured for its caption too.
        let captioned = axis == 1 && s.display == Display::Table;
        let deferred = automatic
            && !captioned
            && base.is_some_and(|b| {
                specified.is_some_and(|sp| sp == b || (no_ratio && sp <= b))
                    || (no_ratio && metrics.max[axis].is_some_and(|m| m - metrics.edges[axis] <= b))
            });
        let ratio_block = axis == 1 && metrics.has_ratio() && !s.leaf_sizing.is_replaced();
        let ratio_inline_bounds = ratio_block && s.has_intrinsic_bounds(0);
        // Like an intrinsic height, a percentage without a basis uses the
        // fitted width to resolve the automatic minimum through the ratio.
        let unresolved_height = keywords.preferred(1).is_some()
            || s.size[1] != LengthValue::Auto && metrics.size[1].is_none();
        let ratio_column = ratio_block && c.main == 1;
        let transfer_main_limits = ratio_column && (s.has_intrinsic_bounds(1) || unresolved_height);
        let fit_cross =
            cross.is_some() || c.main == 1 && s.max_size[1].is_stretch() && specified.is_some();
        let fit_cross_bounds = axis == 1 && no_ratio && s.has_intrinsic_bounds(0);
        let needs_inline_fit = fit_cross_bounds
            || ratio_block && base.is_none() && transfer_cross.is_none()
            || ratio_inline_bounds
                && (stretch || s.min_size[0].is_intrinsic_keyword() || fit_cross)
            || transfer_main_limits && (ratio_inline_bounds || transfer_cross.is_none());
        let measure_minimum =
            s.display == Display::Table || s.min_size[axis].is_intrinsic_keyword();
        let mut item = Self {
            node,
            mode: s.writing.mode,
            metrics,
            keywords,
            axis,
            margin,
            auto,
            align,
            stretch,
            stretch_bound: s.min_size[other].is_stretch() || s.max_size[other].is_stretch(),
            quirks_bound: false,
            single_line,
            ratio_inline_bounds,
            unresolved_height,
            needs_inline_fit,
            base,
            basis_from_length: explicit.is_some(),
            basis_definite: base.is_some(),
            minimum: (!automatic && !measure_minimum)
                .then_some(metrics.min[axis] - metrics.edges[axis]),
            deferred,
            max_content_only: false,
            cross,
            cross_size_suggestion: transfer_cross,
            fitted_cross_max: None,
            natural: ZERO,
            natural_cross: false,
            relative: s.position == Position::Relative,
            clips_overflow: s.overflow[0] != Overflow::Visible
                || s.overflow[1] != Overflow::Visible,
            final_id: None,
        };
        let orthogonal = item.fit_orthogonal_preference(s, c, ZERO);
        if let Some(cross) = transfer_cross.filter(|_| base.is_none()) {
            item.base = orthogonal.or_else(|| {
                let can_transfer = ratio_column
                    || keywords.basis().is_none()
                        && (ratio_block || keywords.preferred(axis).is_none());
                if needs_inline_fit || !can_transfer {
                    return None;
                }
                let size = metrics.ratio(s, axis, cross)?;
                Some((size - metrics.edges[axis]).max(ZERO))
            });
            item.basis_definite = item.base.is_some();
            item.deferred = item.basis_definite && automatic && empty_box;
        }
        item.deferred &= !measure_minimum && !s.max_size[axis].is_intrinsic_keyword();
        if let Some(inline) =
            transfer_cross.filter(|_| transfer_main_limits && !ratio_inline_bounds)
        {
            item.fit_block_limits(s, inline);
        }
        Ok(item)
    }

    /// Whether a row's item has a height of its own, or one that stretching gives it before the
    /// row is laid out.
    pub fn has_definite_height(&self) -> bool {
        self.metrics.size[1].is_some() || self.cross_size_suggestion.is_some()
    }

    fn preferred_ratio_width(&self, s: &BoxStyle) -> Option<U> {
        let m = &self.metrics;
        m.ratio(s, 0, m.clamp(1, m.size[1]?))
    }

    /// The height and ratio of a row's item give it one width, which its content can raise to
    /// its narrowest (CSS Sizing 4 §5.1).
    pub fn ratio_sizes(&self, s: &BoxStyle, sizes: MinMaxSizes) -> MinMaxSizes {
        self.cross_size_suggestion
            .filter(|_| !s.leaf_sizing.is_replaced())
            .and_then(|height| self.metrics.ratio(s, 0, height))
            .map_or(sizes, |w| MinMaxSizes::fixed(w.max(sizes.min_content)))
    }

    // Fit the cross size to the bounds supplied by the orthogonal item's
    // preferred block size before transferring it back to the main axis.
    fn fit_orthogonal_preference(&mut self, s: &BoxStyle, c: &Container, floor: U) -> Option<U> {
        if self.axis != 1 || c.main != 0 || s.leaf_sizing.is_replaced() {
            return None;
        }
        let from_main = self.preferred_ratio_width(s)?;
        let bounds = [self.metrics.min[0], self.metrics.max[0].unwrap_or(U::MAX)];
        let [min, max] = MinMaxSizes::fixed(from_main).inline_limits(s, bounds, None, false);
        let preferred = self.cross_size_suggestion.unwrap_or(from_main);
        let inline = preferred.max(floor).min(max).max(min);
        self.cross_size_suggestion = Some(inline);
        self.fit_block_limits(s, inline)
    }

    // Flex distribution takes a content minimum and basis. The maximum
    // stays a border-box size until the item supplies its flex target.
    fn fit_block_limits(&mut self, s: &BoxStyle, inline: U) -> Option<U> {
        let block = self.metrics.ratio(s, 1, inline)?.max(self.metrics.edges[1]);
        let content = block - self.metrics.edges[1];
        if s.min_size[1].is_intrinsic_keyword() {
            self.minimum = Some(content);
        } else if self.minimum.is_none() && self.unresolved_height {
            self.minimum = Some(self.metrics.clamp(1, block) - self.metrics.edges[1]);
        }
        if s.max_size[1].is_intrinsic_keyword() {
            self.metrics.max[1] = Some(block);
        }
        Some(content)
    }

    // Non-replaced ratio items transfer their block limits from the fitted inline size.
    fn measures_main_limits(&self, style: &BoxStyle) -> bool {
        self.axis == 0 || !self.metrics.has_ratio() || style.leaf_sizing.is_replaced()
    }

    pub fn needs_base_measurement(&self, style: &BoxStyle) -> bool {
        self.base.is_none()
            || (self.minimum.is_none() && !self.deferred)
            || (style.max_size[self.axis].is_intrinsic_keyword()
                && self.measures_main_limits(style))
    }
    pub fn supply_content(&mut self, s: &BoxStyle, min: U, max: U) {
        let a = self.axis;
        let edges = self.metrics.edges[a];
        self.base.get_or_insert((max - edges).max(ZERO));
        if s.display == Display::Table {
            // A specified size or maximum cannot shrink the table below its cells.
            self.minimum = Some((min.max(self.metrics.min[a]) - edges).max(ZERO));
        } else if self.minimum.is_none() {
            let replaced = s.leaf_sizing.is_replaced();
            let cross = 1 - a;
            // A percentage width or maximum makes a replaced item's least contribution zero,
            // not its automatic minimum.
            let cyclic = !s.size[0].is_non_basis() || !s.max_size[0].is_non_basis();
            let mut suggestion = if replaced && a == 0 && cyclic {
                max
            } else {
                min
            };
            if let Some(lower) = self.metrics.ratio(s, a, self.metrics.min[cross]) {
                suggestion = suggestion.max(lower);
            }
            // A replaced leaf already fitted its intrinsic cross limits.
            // Applying a numeric maximum again could undo its minimum.
            let cross_max_caps_content = if replaced {
                !s.has_intrinsic_bounds(cross)
            } else {
                a != 0 || self.cross_size_suggestion.is_none()
            };
            if let Some(upper) = self.metrics.max[cross]
                .or(self.fitted_cross_max)
                .filter(|_| cross_max_caps_content)
                .and_then(|max| self.metrics.ratio(s, a, max.max(self.metrics.min[cross])))
            {
                suggestion = suggestion.min(upper);
            }
            if let Some(transferred) = self
                .cross_size_suggestion
                .and_then(|v| self.metrics.ratio(s, a, v))
            {
                suggestion = if replaced {
                    suggestion.min(transferred)
                } else {
                    suggestion.max(transferred)
                };
            }
            suggestion = suggestion
                .min(self.metrics.size[a].unwrap_or(U::MAX))
                .min(self.metrics.max[a].unwrap_or(U::MAX));
            self.minimum = Some((suggestion - edges).max(ZERO));
        }
    }
    pub fn target(&self, s: &BoxStyle) -> FlexItem {
        FlexItem {
            base: self.base.unwrap(),
            min: self.minimum.unwrap_or(ZERO),
            max: self.metrics.max[self.axis].unwrap_or(U::MAX) - self.metrics.edges[self.axis],
            grow: s.flex_grow,
            shrink: s.flex_shrink,
        }
    }
    pub fn margin_sum(&self, c: &Container, a: usize) -> i64 {
        let [i, j] = c.sides(a);
        i64::from(self.margin[i].raw()) + i64::from(self.margin[j].raw())
    }
    pub fn stretched(&self, c: &Container, line: U) -> U {
        self.metrics.clamp(
            1 - self.axis,
            unit(i64::from(line.raw()) - self.margin_sum(c, 1 - c.main)),
        )
    }
    /// The line can be larger than the container used to measure the item.
    /// Reapply its limits to the preferred size before placing it on that line.
    pub fn fit_line_limits(&mut self, style: &BoxStyle, c: &Container, line: U) -> U {
        let b = 1 - self.axis;
        let room =
            unit(i64::from(line.raw()) - self.margin_sum(c, 1 - c.main)).max(self.metrics.edges[b]);
        if style.min_size[b].is_stretch() {
            self.metrics.min[b] = room;
        }
        if style.max_size[b].is_stretch() {
            self.metrics.max[b] = Some(room);
        }
        self.cross = self.metrics.size[b]
            .or(self.cross)
            .map(|v| self.metrics.clamp(b, v));
        room
    }
    /// The fit-content offer in the cross axis, whatever an earlier probe fixed.
    pub fn cross_offer(&self, c: &Container) -> Option<U> {
        c.inner[1 - c.main].map(|v| unit(i64::from(v.raw()) - self.margin_sum(c, 1 - c.main)))
    }
    pub fn base_space(&self, s: &BoxStyle, c: &Container, env: EnvRevision) -> ConstraintSpace {
        let swap = usize::from(vertical(s.writing) != vertical(c.writing));
        let item_basis = c.item_basis();
        let mut space = ConstraintSpace {
            writing: s.writing,
            env,
            new_formatting_context: true,
            percent_basis: [item_basis[swap], item_basis[1 ^ swap]],
            orthogonal_flow: swap != 0,
            ..Default::default()
        };
        let b = 1 - self.axis;
        if self.stretch_bound && c.definite[1 - c.main] {
            space.stretch_fit[b] = self.cross_offer(c);
        }
        let cross = self.cross.or_else(|| {
            stretch_line(c, self.stretch, self.single_line).map(|line| self.stretched(c, line))
        });
        if let Some(v) = cross {
            space.fixed[b] = Some((v, Definite(true)));
            space.available[b] = Available::Definite(v);
            // A numeric maximum cannot undo the fitted intrinsic minimum.
            space.ignore_own_bounds[b] = self.fits_inline_bounds();
        } else if let Some(offer) = self.cross_offer(c) {
            space.ignore_own_size[b] = b == 0 && !s.leaf_sizing.is_replaced();
            space.available[b] = Available::Definite(offer);
        }
        space
    }
    pub fn fits_inline_bounds(&self) -> bool {
        self.needs_inline_fit && !self.metrics.has_ratio()
    }
    pub fn question(&self, style: &BoxStyle, kind: QuestionKind) -> Question {
        Question {
            node: self.node,
            solver: solver(style),
            kind,
        }
    }
    #[inline]
    pub fn fit_inline_question(
        &self,
        s: &BoxStyle,
        c: &Container,
        ctx: &StepContext<'_>,
        env: EnvRevision,
        minimum_only: bool,
    ) -> Option<(U, Question, bool)> {
        // A replaced leaf fits its own width, which can follow its flexed height.
        if self.axis != 1 || s.leaf_sizing.is_replaced() {
            return None;
        }
        let fixed =
            self.cross.is_some() || stretch_line(c, self.stretch, self.single_line).is_some();
        if fixed && c.main == 0 && self.metrics.size[1].is_some() && self.metrics.has_ratio() {
            return None;
        }
        let intrinsic_main = self.orthogonal_main_keyword(s, c);
        let fit = self.needs_inline_fit;
        let probe = !intrinsic_main
            && self.metrics.has_ratio()
            && (self.metrics.size[1].is_some() || fit && (fixed || self.stretch));
        if !intrinsic_main && !fit && (fixed || self.stretch && self.single_line && !probe) {
            return None;
        }
        // A definite main preference still needs a content measurement
        // when either flex limit depends on it.
        if probe {
            let needed = minimum_only
                || c.main == 1 && fit
                || s.has_intrinsic_bounds(1)
                || self.needs_base_measurement(s);
            if !needed {
                return None;
            }
        } else if minimum_only {
            return None;
        }
        self.ask_inline_fit(s, c, ctx, env, [intrinsic_main, probe, minimum_only])
    }
    /// The widths a column's item fits for its content minimum, if the width it has was fitted
    /// with its own height, which that minimum does not read (CSS Flexbox 1 §4.5).
    pub fn refit_question(
        &self,
        s: &BoxStyle,
        c: &Container,
        ctx: &StepContext<'_>,
        env: EnvRevision,
    ) -> Option<(U, Question, bool)> {
        if c.main == 0
            || self.axis == 0
            || self.cross.is_none()
            || self.metrics.size[0].is_some()
            || self.metrics.has_ratio()
            || s.has_intrinsic_bounds(0)
            || s.leaf_sizing.is_replaced()
            || ctx.tree.hints(self.node).intrinsic_depends_on_block == 0
        {
            return None;
        }
        let mut space = self.base_space(s, c, env);
        space.ignore_own_size = [true; 2];
        let input = intrinsic_input(ctx.tree, self.node, &space);
        let question = self.question(s, QuestionKind::Intrinsic(input));
        Some((self.cross_offer(c).unwrap_or(U::MAX), question, false))
    }
    #[cold]
    #[inline(never)]
    fn ask_inline_fit(
        &self,
        s: &BoxStyle,
        c: &Container,
        ctx: &StepContext<'_>,
        env: EnvRevision,
        [intrinsic_main, probe, minimum_only]: [bool; 3],
    ) -> Option<(U, Question, bool)> {
        let mut space = self.base_space(s, c, env);
        let measure_minimum = self.metrics.has_ratio() && self.uses_inline_content_minimum(s);
        space.ignore_own_size[0] =
            intrinsic_main || probe || self.needs_inline_fit || measure_minimum;
        // The preferred height can cap the automatic minimum, but cannot
        // size the content used to measure that minimum or the basis.
        space.ignore_own_size[1] = c.main == 1 && (minimum_only || self.needs_base_measurement(s));
        space.ignore_own_bounds[0] = measure_minimum || self.needs_inline_fit;
        // A fit-content bound uses the cross space between the item's
        // margins even when the item has a fixed inline size.
        let offer = if self.fits_column_width(s, c) || self.fits_inline_bounds() {
            self.cross_offer(c).unwrap_or(U::MAX)
        } else {
            match space.available[0] {
                Available::Definite(offer) => offer,
                Available::MaxContent if intrinsic_main || self.widens_before_line(c, ctx.tree) => {
                    U::MAX
                }
                _ => return None,
            }
        };
        let mut input = intrinsic_input(ctx.tree, self.node, &space);
        input.fits_nested_table =
            !intrinsic_main && c.main == 1 && s.part == Some(BoxPart::NestedTable);
        Some((
            offer,
            self.question(s, QuestionKind::Intrinsic(input)),
            probe,
        ))
    }
    fn inline_preference(&self, available: U, sizes: MinMaxSizes) -> U {
        let keyword = self
            .keywords
            .preferred(0)
            .unwrap_or(IntrinsicSizeKeyword::FitContent);
        keyword_size(keyword, available, sizes)
    }
    pub fn fit_width_limits(&mut self, s: &BoxStyle, offer: U, sizes: MinMaxSizes) {
        // A descendant can change either bound when the item flexes.
        // Start each fit with the edges, keeping numeric limits intact.
        let m = &mut self.metrics;
        let [min, max] = sizes.inline_limits(s, [m.edges[0], U::MAX], Some(offer), false);
        if s.min_size[0].is_intrinsic_keyword() {
            m.min[0] = min;
        }
        if s.max_size[0].is_intrinsic_keyword() {
            m.max[0] = Some(max);
        }
    }
    pub fn cross_preference(&mut self, s: &BoxStyle, offer: U, sizes: MinMaxSizes) -> U {
        self.fit_width_limits(s, offer, sizes);
        if self.fits_inline_bounds() {
            if let Some(width) = self.cross_size_suggestion {
                return width;
            }
        }
        self.metrics.size[0].unwrap_or_else(|| self.inline_preference(offer, sizes))
    }
    /// Whether a wrapping column that finds its max-content width lays this item out at
    /// the item's own (CSS Flexbox 1 §9.9.2): its height reads its width through a maximum
    /// or a percentage.
    fn widens_before_line(&self, c: &Container, tree: &dyn LayoutTree) -> bool {
        c.main == 1
            && !self.single_line
            && c.inner[0].is_none()
            && self.metrics.size[0].is_none()
            && (self.metrics.max[0].is_some() || tree.deps(self.node).reads_basis(0, false))
    }
    fn orthogonal_main_keyword(&self, s: &BoxStyle, c: &Container) -> bool {
        self.axis == 1
            && c.main == 0
            && (!self.stretch || !self.single_line)
            && self.metrics.has_ratio()
            && self.keywords.preferred(1).is_some()
            && self.metrics.size[0].is_none()
            && !s.leaf_sizing.is_replaced()
    }
    // An unresolved non-auto preference preserves the content floor
    // before the main limits transfer through the ratio.
    fn uses_inline_content_minimum(&self, s: &BoxStyle) -> bool {
        self.axis == 1 && self.unresolved_height && s.ratio_can_grow_to_content(0)
    }
    fn fits_column_width(&self, s: &BoxStyle, c: &Container) -> bool {
        c.main == 1
            && self.axis == 1
            && (s.has_intrinsic_bounds(0)
                || self.metrics.has_ratio() && s.size[0] == LengthValue::Auto)
    }
    // A column's intrinsic width precedes distribution. Measure the content
    // at the preferred height before fitting the item's width to its bounds.
    pub fn use_preferred_height(&self, s: &BoxStyle, space: &mut ConstraintSpace) {
        if self.axis == 1 {
            let raw = s.has_intrinsic_bounds(0) && !s.leaf_sizing.is_replaced();
            space.fixed[1] = None;
            space.ignore_own_size[0] = raw;
            space.ignore_own_bounds[0] = raw;
        }
    }
    // Transfer height limits before sizing each line. An item's content
    // can overflow its contribution once the column has a definite width.
    pub fn column_sizes(&self, s: &BoxStyle, c: &Container, mut sizes: MinMaxSizes) -> MinMaxSizes {
        if !self.fits_column_width(s, c) || s.leaf_sizing.is_replaced() {
            return sizes;
        }
        let intrinsic = c.inner[0].is_none();
        if intrinsic {
            if let Some(width) = self.preferred_ratio_width(s) {
                let auto = s.size[0] == LengthValue::Auto && s.ratio_can_grow_to_content(0);
                let floor = if auto { sizes.min_content } else { ZERO };
                sizes = MinMaxSizes::fixed(width.max(floor));
            }
        }
        if !self.metrics.has_ratio() || self.metrics.size[1].is_some() {
            return sizes;
        }
        if intrinsic || self.single_line || self.stretch_bound {
            sizes.constrained(self.metrics.ratio_inline_limits(s), None, None)
        } else {
            self.fit_to_ratio_limits(s, sizes, &self.metrics)
        }
    }
    fn fit_to_ratio_limits(&self, s: &BoxStyle, sizes: MinMaxSizes, m: &BoxMetrics) -> MinMaxSizes {
        let [min, max] = m.ratio_inline_limits(s);
        let floor = if self.uses_inline_content_minimum(s) {
            sizes.min_content
        } else {
            m.edges[0]
        };
        sizes.constrained([min.max(floor), max], None, None)
    }
    pub fn resolve_inline_fit(
        &mut self,
        s: &BoxStyle,
        available: U,
        sizes: MinMaxSizes,
        c: &Container,
        calc: &CalcTable,
    ) -> Result<U, UnitDiagnostic> {
        if self.orthogonal_main_keyword(s, c) {
            let fitted = self.fit_to_ratio_limits(s, sizes, &self.metrics);
            let inline = self
                .metrics
                .clamp(0, self.inline_preference(available, fitted));
            if let Some(block) = self.metrics.ratio(s, 1, inline) {
                self.supply_content(s, block, block);
            }
            // Distribution can change the transfer. Keep the original content floor.
            self.cross_size_suggestion = Some(sizes.min_content);
            return Ok(self.inline_preference(available, sizes));
        }
        if !self.metrics.has_ratio() {
            let width = self.cross_preference(s, available, sizes);
            return Ok(self.metrics.clamp(0, width));
        }
        let intrinsic_height = s.min_size[1].is_intrinsic_keyword();
        let dependent = |v: LengthValue| v.is_stretch() || v.reads_basis(calc);
        let sizes = if c.inner[0].is_none() {
            self.column_sizes(s, c, sizes)
        } else if c.main == 1 && !intrinsic_height && !s.leaf_sizing.is_replaced() {
            // For the content basis, a cyclic percentage resolves against
            // zero in a minimum and cancels the whole maximum (Sizing 3 §5.2.1).
            let mut m = self.metrics;
            if dependent(s.min_size[1]) {
                let min = resolve_length(s.min_size[1], Some(ZERO), calc)?.unwrap_or(ZERO);
                m.min[1] = s.box_sizing.border_size(min, m.edges[1]);
            }
            if dependent(s.max_size[1]) {
                m.max[1] = None;
            }
            self.fit_to_ratio_limits(s, sizes, &m)
        } else {
            sizes
        };
        let sizes = self.ratio_widths(s, sizes, c.main == 1);
        let m = &self.metrics;
        let limits = [m.min[0], m.max[0].unwrap_or(U::MAX)];
        let [mut min, mut max] = sizes.inline_limits(s, limits, Some(available), false);
        let mut inline = m.clamp(0, self.inline_preference(available, sizes));
        let floor = if !self.stretch && s.automatic_content_minimum(0) {
            sizes.min_content
        } else {
            ZERO
        };
        if let Some(content) = self.fit_orthogonal_preference(s, c, floor) {
            // Transfer the fitted cross size for the basis. Measure the automatic
            // minimum at the content's own fit.
            self.base.get_or_insert(content);
            return Ok(inline);
        }
        let m = &self.metrics;
        // A fitted inline size can supply both the basis and the automatic
        // minimum even when only the maximum is intrinsic.
        if self.needs_inline_fit || m.size[0].is_none() && !s.leaf_sizing.is_replaced() {
            if intrinsic_height && !dependent(s.max_size[1]) {
                // A definite block maximum caps the content measurement
                // before a wider definite or stretched width is applied.
                min = m.constrain_ratio_inline(s, min);
                if c.main == 1 && s.max_size[0].is_intrinsic_keyword() {
                    max = m.constrain_ratio_inline(s, max);
                }
                inline = m.constrain_ratio_inline(s, inline);
            }
            if s.max_size[0].is_intrinsic_keyword() {
                self.fitted_cross_max = Some(max);
            }
            if let Some(cross) = self.cross_size_suggestion {
                inline = cross.min(max).max(min);
                self.basis_definite |= self.base.is_none() && self.keywords.basis().is_none();
                self.cross_size_suggestion = Some(inline);
            } else {
                self.cross_size_suggestion = Some(if self.transfers_inline_minimum(s) {
                    min
                } else {
                    sizes.min_content.min(max).max(min)
                });
                inline = inline.min(max).max(min);
            }
            if let Some(content) = self.fit_block_limits(s, inline) {
                // A ratio can give descendants a definite height even
                // when the column's own height is automatic.
                self.basis_definite |= c.main == 1;
                self.base.get_or_insert(content);
            }
        }
        Ok(inline)
    }

    fn ratio_widths(&self, s: &BoxStyle, mut sizes: MinMaxSizes, column: bool) -> MinMaxSizes {
        let m = &self.metrics;
        if !m.has_ratio() || s.leaf_sizing.is_replaced() {
            return sizes;
        }
        let intrinsic = self.keywords.preferred(0).is_some() && m.size[1].is_none();
        if self.axis == 0 || intrinsic && !column {
            let transferred = self
                .cross_size_suggestion
                .filter(|_| self.axis == 0)
                .and_then(|cross| m.ratio(s, 0, cross));
            sizes = match transferred {
                Some(size) => MinMaxSizes::fixed(size.max(m.edges[0])),
                None => self.fit_to_ratio_limits(s, sizes, m),
            };
        }
        // Even when the main limit needs this fit, its border and padding
        // are independent. Apply their transfer before the inline limits.
        if intrinsic {
            let floor = m.ratio(s, 0, m.edges[1]).unwrap_or(ZERO);
            sizes = sizes.constrained([floor, U::MAX], None, None);
        }
        sizes
    }

    /// Return the fitted range for the flex basis. The automatic minimum
    /// still needs the original content measurement.
    pub fn resolve_inline_keywords(
        &mut self,
        s: &BoxStyle,
        offer: U,
        sizes: MinMaxSizes,
    ) -> MinMaxSizes {
        debug_assert_eq!(self.axis, 0);
        if !self.metrics.has_ratio() && !self.has_keywords(s, 0) {
            return sizes;
        }
        let sizes = self.ratio_widths(s, sizes, false);
        self.fit_width_limits(s, offer, sizes);
        if s.min_size[0].is_intrinsic_keyword() {
            self.minimum = Some((self.metrics.min[0] - self.metrics.edges[0]).max(ZERO));
        }
        let preferred = self
            .keywords
            .preferred(0)
            .map(|k| keyword_size(k, offer, sizes));
        if let Some(value) = preferred {
            self.metrics.size[0] = Some(value);
        }
        let basis = match self.keywords.basis() {
            Some(keyword) => Some(keyword_size(keyword, offer, sizes)),
            None if s.flex_basis == LengthValue::Auto => preferred,
            None => None,
        };
        if let Some(value) = basis {
            self.base = Some((value - self.metrics.edges[0]).max(ZERO));
        }
        sizes
    }
    pub fn content_question(
        &self,
        s: &BoxStyle,
        c: &Container,
        ctx: &StepContext<'_>,
        env: EnvRevision,
        fitted_inline: Option<U>,
    ) -> Question {
        let mut space = self.base_space(s, c, env);
        space.ignore_own_bounds[self.axis] = self.base.is_none()
            && (s.min_size[self.axis] != LengthValue::Auto
                || s.max_size[self.axis] != LengthValue::Auto);
        if let Some(inline) = fitted_inline {
            space.fixed[0] = Some((inline, Definite(true)));
            space.available[0] = Available::Definite(inline);
        }
        let kind = if self.axis == 0 {
            space.ignore_own_size[0] = space.orthogonal_flow
                || self.metrics.size[0].is_some()
                || s.size[0].is_intrinsic_keyword();
            space.ignore_own_bounds[0] = space.ignore_own_bounds[0] || s.has_intrinsic_bounds(0);
            // A ratio-only replaced item needs the available main size to
            // resolve its content basis (CSS Flexbox 1 §9.2, step 3E).
            if let Some(width) = c.inner[0].filter(|_| {
                c.main == 0
                    && c.definite[0]
                    && self.base.is_none()
                    && s.leaf_sizing.is_replaced()
                    && !s.has_intrinsic_bounds(0)
            }) {
                let offer = unit(i64::from(width.raw()) - self.margin_sum(c, 0));
                space.available[0] = Available::Definite(offer.max(ZERO));
                QuestionKind::Measure(space)
            } else {
                QuestionKind::Intrinsic(intrinsic_input(ctx.tree, self.node, &space))
            }
        } else {
            // A smaller maximum must not cap the width that supplies
            // the leaf’s intrinsic block minimum through its ratio.
            space.ignore_own_bounds[1] |= leaf_fits_bounds(s, 1);
            space.ignore_own_size[1] = true;
            if c.main == 0 {
                if let Some(size) = self.metrics.size[1] {
                    space.available[1] = Available::Definite(self.metrics.clamp(1, size));
                }
            }
            QuestionKind::Measure(space)
        };
        self.question(s, kind)
    }
    /// Whether this item's max-content contribution reads nothing of its content but
    /// its max-content size: no keyword, ratio, table or definite flex basis can raise
    /// its minimum above it. A max-content-only question then supplies it.
    pub fn max_content_suffices(&self, s: &BoxStyle, c: &Container) -> bool {
        (c.main == 1 || self.axis == 0 && self.base.is_none()) && self.reads_sizes_alone(s)
    }
    /// Without a ratio, keyword or wrapping-column fit, an inline fit reads
    /// min-content only where max-content overflows the offer.
    pub fn fit_reads_max_content_first(&self, s: &BoxStyle) -> bool {
        !self.needs_inline_fit && self.reads_sizes_alone(s)
    }
    fn reads_sizes_alone(&self, s: &BoxStyle) -> bool {
        !self.metrics.has_ratio()
            && !self.has_keywords(s, 0)
            && s.aspect_ratio.is_none()
            && s.display != Display::Table
            && !s.leaf_sizing.is_replaced()
    }
    pub fn has_keywords(&self, s: &BoxStyle, axis: usize) -> bool {
        self.keywords != FlexItemKeywords::default() || s.has_intrinsic_bounds(axis)
    }

    // A wrapping column collects lines at the fitted preferred width.
    // The final layout can give the same leaf its natural content basis.
    fn replaced_line_height(&mut self, s: &BoxStyle, c: &Container) -> Option<U> {
        if self.axis != 1
            || c.main != 1
            || self.single_line
            || c.inner[0].is_some()
            || !s.leaf_sizing.is_replaced()
        {
            return None;
        }
        let width = self.preferred_ratio_width(s)?;
        self.fit_width_limits(s, width, MinMaxSizes::fixed(width));
        let m = &self.metrics;
        m.ratio(s, 1, m.clamp(0, m.size[0].unwrap_or(width)))
    }

    pub fn read_content(&mut self, ctx: &StepContext<'_>, offer: Available, c: &Container) {
        let s = ctx.tree.style(self.node);
        match child_answer(ctx) {
            FrameAnswer::Intrinsic(sizes) if core::mem::take(&mut self.max_content_only) => {
                let edges = self.metrics.edges[self.axis];
                self.base
                    .get_or_insert((sizes.max_content - edges).max(ZERO));
                self.deferred = true;
            }
            FrameAnswer::Intrinsic(sizes) => {
                let available = c.inner[c.main].map_or(sizes.max_content, |v| {
                    unit(i64::from(v.raw()) - self.margin_sum(c, c.main))
                });
                let basis = self.resolve_inline_keywords(s, available, sizes);
                let max = if offer == Available::MinContent {
                    basis.min_content
                } else {
                    basis.max_content
                };
                self.supply_content(s, sizes.min_content, max);
            }
            FrameAnswer::Layout(id) => {
                let a = self.axis;
                let border = logical_size(s.writing, ctx.arena.with(id, |f| f.size));
                let mut measured = border[a];
                if a == 1 && !s.leaf_sizing.is_replaced() {
                    // The item was measured without the height its ratio gives.
                    let transferred = self.metrics.ratio(s, 1, border[0]);
                    measured = measured.max(transferred.unwrap_or(ZERO));
                }
                let mut size = measured;
                if let Some(base) = self
                    .base
                    .as_mut()
                    .filter(|_| a == 1 && s.display == Display::Table)
                {
                    *base = *base + captions_height(ctx, id, s);
                }
                if self.measures_main_limits(s) {
                    let m = &mut self.metrics;
                    // Keep the target the descendants read before the content
                    // limit replaces the independent bound.
                    if a == 1 && c.main == 0 && s.has_content_block_limits() {
                        m.size[1] = m.size[1].map(|v| m.clamp(1, v));
                    }
                    if s.max_size[a].is_intrinsic_keyword() {
                        m.max[a] = Some(m.max[a].map_or(size, |v| v.min(size)));
                    }
                    size = self.replaced_line_height(s, c).unwrap_or(size);
                    if s.min_size[a].is_intrinsic_keyword() {
                        let m = &mut self.metrics;
                        m.min[a] = m.min[a].max(measured).max(size);
                        self.minimum = Some(m.min[a] - m.edges[a]);
                    }
                }
                self.supply_content(s, size, size);
            }
        }
    }
    fn definite_main(&self, c: &Container) -> bool {
        // Even a shrink-to-fit row has assigned its inline size by now.
        // An orthogonal item uses its share as a block percentage basis.
        c.definite[c.main] || self.basis_definite || c.main == 0 && self.axis == 1
    }

    fn width_reads_height(&self, tree: &dyn LayoutTree) -> bool {
        tree.deps(self.node).available_block != 0
            || tree.hints(self.node).intrinsic_depends_on_block != 0
    }
    // Distribution can give descendants a block basis in a parallel
    // column item or an orthogonal row item. Refit the item's inline size.
    pub fn refits_inline_size(&self, c: &Container, tree: &dyn LayoutTree) -> bool {
        self.axis == 1
            && self.cross.is_some()
            && self.definite_main(c)
            && (self.needs_inline_fit || !self.stretch && self.metrics.size[0].is_none())
            && !self.metrics.has_ratio()
            && self.width_reads_height(tree)
    }

    /// Whether the item's own height, once definite, can break a wrapping column in it that
    /// resolves a percentage, which changes the width found before.
    pub fn refits_to_percentages(&self, c: &Container, tree: &dyn LayoutTree) -> bool {
        self.definite_main(c)
            && tree.hints(self.node).intrinsic_depends_on_block != 0
            && may_read_basis(tree, self.node, 1)
    }

    /// The hypothetical cross size of a flex item (Flexbox §9.4).
    pub fn cross_fit(
        &self,
        style: &BoxStyle,
        c: &Container,
        tree: &dyn LayoutTree,
        parent: &ConstraintSpace,
        kind: &mut QuestionKind,
    ) -> Option<Available> {
        if self.axis != 1 || self.single_line && !self.refits_inline_size(c, tree) {
            return None;
        }
        let measure_stretch = self.stretch && matches!(kind, QuestionKind::Measure(_));
        let (QuestionKind::Measure(space) | QuestionKind::Layout(space)) = kind else {
            unreachable!()
        };
        let offer = if c.main == 1
            && c.inner[0].is_none()
            && parent.available[0] == Available::MaxContent
            && (self.fits_column_width(style, c)
                || style.size[0].is_intrinsic_keyword()
                || self.width_reads_height(tree))
        {
            self.use_preferred_height(style, space);
            Available::MaxContent
        } else if leaf_fits_bounds(style, 0) {
            return None;
        } else if style.aspect_ratio.is_none()
            && (self.needs_inline_fit
                || style.size[0].is_intrinsic_keyword()
                || style.size[0] == LengthValue::Auto
                    // The widest item sizes its line before that line stretches it.
                    && (!self.stretch
                        || !self.single_line
                            && self.definite_main(c)
                            && self.width_reads_height(tree)))
        {
            let offer = match self.cross_offer(c) {
                Some(room) => Available::Definite(room),
                None if c.main == 0 && self.fits_inline_bounds() => Available::MaxContent,
                None => return None,
            };
            space.ignore_own_size[0] = true;
            space.ignore_own_bounds[0] |= self.needs_inline_fit;
            offer
        } else if measure_stretch
            && space.fixed[0].is_none()
            && matches!(space.available[0], Available::Definite(_))
        {
            space.available[0]
        } else {
            return None;
        };
        // Percentages do not resolve against its own height, which the flex basis replaced.
        space.ignore_own_size[1] |= space.fixed[1].is_some_and(|(_, definite)| !definite.0);
        // Keep the unconstrained fit for placement. The line can relax a
        // maximum that constrained this first measurement.
        space.ignore_own_bounds[0] |= self.stretch_bound;
        *kind = QuestionKind::Intrinsic(IntrinsicInput {
            fits_nested_table: style.part == Some(BoxPart::NestedTable),
            ..intrinsic_input(tree, self.node, space)
        });
        Some(offer)
    }

    /// The distributed height can supply a column item's automatic or
    /// intrinsic width. A stretch cap leaves room for the margins.
    fn transferred_cross(&self, s: &BoxStyle, c: &Container, main: U) -> Option<U> {
        let m = &self.metrics;
        let room = || unit(i64::from(main.raw()) - self.margin_sum(c, c.main));
        if c.main == 1 {
            let [width, height] = m.size;
            let intrinsic_width = self.keywords.preferred(0).is_some();
            if self.axis != 1
                || width.is_some()
                || intrinsic_width && height.is_some()
                || s.leaf_sizing.is_replaced()
            {
                return None;
            }
            let auto_height = height.is_none() && !self.unresolved_height;
            let stretch_max = s.max_size[1].is_stretch();
            let intrinsic_min = s.min_size[1].is_intrinsic_keyword();
            let transfer = |h| m.ratio(s, 0, h);
            let fit_height =
                self.unresolved_height && !self.transfers_inline_minimum(s) && !self.stretch;
            let inline = if intrinsic_width || fit_height {
                let size = transfer(main)?;
                if self.uses_inline_content_minimum(s) {
                    size.max(self.cross_size_suggestion.unwrap_or(ZERO))
                } else {
                    size
                }
            } else if auto_height && intrinsic_min && !stretch_max && m.max[1].is_some() {
                transfer(m.clamp(1, main))?
            } else if !s.max_size[0].is_intrinsic_keyword() {
                return None;
            } else if !self.stretch && stretch_max {
                let min = if intrinsic_min {
                    self.minimum? + m.edges[1]
                } else {
                    m.min[1]
                };
                let size = transfer(main.min(room().max(min)))?;
                if height.is_some() {
                    // Keep the measured floor within the full transfer.
                    size.max(self.cross_size_suggestion.unwrap_or(ZERO))
                        .min(transfer(main)?)
                } else {
                    size
                }
            } else if self.stretch && height.is_some() && s.has_intrinsic_bounds(1)
                || !self.stretch && s.max_size[1].is_intrinsic_keyword()
            {
                transfer(main)?
            } else {
                return None;
            };
            return Some(m.clamp(0, inline));
        }
        if !self.orthogonal_main_keyword(s, c) {
            return None;
        }
        let mut preferred = main;
        if self.keywords.preferred(0).is_none() {
            let limit = |v: LengthValue, resolved| {
                if v.is_stretch() {
                    room().max(self.metrics.edges[1])
                } else {
                    resolved
                }
            };
            let min = limit(s.min_size[1], self.metrics.min[1]);
            let max = limit(s.max_size[1], self.metrics.max[1].unwrap_or(U::MAX));
            preferred = main.min(max.max(min));
        }
        let mut inline = self.metrics.ratio(s, 0, preferred)?;
        if s.automatic_content_minimum(0) {
            inline = inline.max(self.cross_size_suggestion.unwrap_or(ZERO));
        }
        if s.max_size[0].is_intrinsic_keyword() {
            inline = inline.min(self.metrics.ratio(s, 0, main)?);
        }
        Some(self.metrics.clamp(0, inline))
    }

    #[inline(never)]
    pub fn layout_question(
        &self,
        s: &BoxStyle,
        c: &Container,
        env: EnvRevision,
        main: U,
        stretch: Option<(U, bool)>,
        measure: bool,
        ratio_content_floor: bool,
    ) -> Question {
        let mut space = self.base_space(s, c, env);
        let a = self.axis;
        let b = 1 - a;
        let main = main + self.metrics.edges[a];
        space.fixed[a] = Some((main, Definite(self.definite_main(c))));
        space.available[a] = Available::Definite(main);
        let transferred_min = self.transfers_inline_minimum(s);
        // A stretched line must not change limits already used for distribution.
        space.ignore_own_bounds[a] = s.has_intrinsic_bounds(a);
        if a == 1 && c.main == 0 && s.has_content_block_limits() {
            // Replay the original basis only when the intrinsic limit
            // determined the distributed size. Flexing can change it.
            if let Some(target) =
                self.metrics.size[1].filter(|&v| v != main && self.metrics.clamp(1, v) == main)
            {
                space.fixed[1] = Some((target, Definite(true)));
                space.ignore_own_bounds[1] = false;
            }
        }
        let fitted = self.transferred_cross(s, c, main);
        let cross = if let Some((line, definite)) = stretch {
            Some((self.stretched(c, line), Definite(definite)))
        } else if let Some(size) = fitted {
            Some((size, Definite(true)))
        } else {
            self.cross
                .filter(|_| !self.transfers_flexed_height(s))
                .map(|v| (v, Definite(true)))
        };
        let transfer_bounds = self.ratio_inline_bounds
            && (transferred_min || stretch.is_some() || self.metrics.size[0].is_some());
        let measure_cross = leaf_fits_bounds(s, b) && stretch.is_none();
        space.fixed[b] = if measure_cross {
            None
        } else if transfer_bounds {
            // The used height supplies both intrinsic inline bounds even
            // when the line stretches the item or its width is definite.
            let (width, definite) = cross.unwrap_or((self.metrics.edges[b], Definite(true)));
            let limit = self.metrics.ratio(s, b, main).unwrap();
            let [min, max] = MinMaxSizes::fixed(limit).inline_limits(
                s,
                [self.metrics.min[b], U::MAX],
                None,
                false,
            );
            Some((width.min(max).max(min), definite))
        } else if cross.is_some() || ratio_content_floor {
            // A ratio-dependent auto size can grow to its content floor.
            cross
        } else {
            self.metrics
                .ratio(s, b, main)
                .map(|v| (self.metrics.clamp(b, v), Definite(true)))
        };
        if let Some((size, _)) = &mut space.fixed[b] {
            space.ignore_own_bounds[b] |= transfer_bounds || fitted.is_some();
            // The used main size can differ from the flex basis even with
            // two definite preferences. Keep the line’s percentage definiteness.
            if b == 1 && s.has_intrinsic_bounds(b) && !s.leaf_sizing.is_replaced() {
                let m = &self.metrics;
                if let Some(block) = m.ratio(s, b, main) {
                    let target = Some(*size);
                    let limits = [m.min[b], m.max[b].unwrap_or(U::MAX)];
                    *size = BlockFit { target, limits }.resolve(s, block);
                    space.ignore_own_bounds[b] = true;
                }
            }
            space.available[b] = Available::Definite(*size);
        } else if b == 0 && space.available[b] != Available::MinContent {
            // An auto cross size without a ratio is fit-content.
            space.ignore_own_size[b] = !ratio_content_floor && !measure_cross;
        }
        let kind = if measure {
            QuestionKind::Measure(space)
        } else {
            QuestionKind::Layout(space)
        };
        self.question(s, kind)
    }

    pub fn uses_ratio_content_floor(&self, s: &BoxStyle) -> bool {
        let cross = 1 - self.axis;
        s.aspect_ratio.is_some()
            && !self.transfers_flexed_height(s)
            && s.size[cross].is_auto_or_intrinsic()
            && s.automatic_content_minimum(cross)
    }

    fn transfers_inline_minimum(&self, style: &BoxStyle) -> bool {
        self.ratio_inline_bounds && style.min_size[0].is_intrinsic_keyword()
    }

    fn transfers_flexed_height(&self, style: &BoxStyle) -> bool {
        // A replaced item resolves intrinsic cross preferences at its used height.
        let automatic = self.keywords.preferred(0).is_none()
            && (!self.unresolved_height || self.transfers_inline_minimum(style));
        self.axis == 1
            && self.metrics.has_ratio()
            && self.metrics.size == [None; 2]
            && (style.leaf_sizing.is_replaced() || automatic)
    }
}

pub(crate) fn child_answer(ctx: &StepContext<'_>) -> FrameAnswer {
    match ctx.child {
        Some(Ok(answer)) => answer,
        _ => unreachable!("a flex child refusal ends the job before its parent resumes"),
    }
}

// Only the leaf has both the natural size and the item's percentage bases.
fn leaf_fits_bounds(s: &BoxStyle, axis: usize) -> bool {
    s.leaf_sizing.is_replaced() && s.has_intrinsic_bounds(axis)
}

fn keyword_size(keyword: IntrinsicSizeKeyword, offer: U, sizes: MinMaxSizes) -> U {
    match keyword {
        IntrinsicSizeKeyword::MinContent => sizes.min_content,
        IntrinsicSizeKeyword::MaxContent => sizes.max_content,
        IntrinsicSizeKeyword::FitContent => offer.min(sizes.max_content).max(sizes.min_content),
    }
}

#[inline]
pub(crate) fn natural_fragment_matches(
    arena: &FragmentArena,
    id: FragmentId,
    axis: usize,
    target: U,
    style: &BoxStyle,
) -> bool {
    arena.with(id, |frag| {
        let fits = if axis == 0 {
            target == frag.size.width
        } else {
            target == frag.size.height && frag.proof != HeightProof::Unproved
        };
        fits && frag.out_of_flow.is_empty()
            && (frag.scroll.is_none()
                || (style.gutter_extent(0) == ZERO && style.gutter_extent(1) == ZERO))
    })
}

pub(crate) fn reusable_leaf(tree: &dyn LayoutTree, node: NodeKey, s: &BoxStyle) -> bool {
    !s.leaf_sizing.is_replaced()
        && !matches!(s.leaf_sizing, LeafSizing::Block { .. })
        && tree
            .leaf_source(node)
            .flatten()
            .is_some_and(|src| src.natural_block_is_final())
}

/// Whether laying out `node` with `available[0] = MaxContent, fixed[0] = None` produces
/// the same fragment as laying it out with `fixed[0] = Some(natural_width)` (no inline
/// percentages/calcs, no aspect ratio, horizontal flex/leaf/empty tree).
#[inline(never)]
pub(crate) fn natural_width_item(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
    s: &BoxStyle,
) -> bool {
    let gen = tree.natural_gen();
    if let Some(g) = gen {
        if let Some(cached) = arena.natural_flag(node, g, 1) {
            return cached;
        }
    }
    let result = compute_natural_width_item(tree, arena, gen, node, s);
    if let Some(g) = gen {
        arena.set_natural_flag(node, g, 1, result);
    }
    result
}

fn compute_natural_width_item(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    gen: Option<u64>,
    node: NodeKey,
    s: &BoxStyle,
) -> bool {
    if s.writing.mode != WritingMode::HorizontalTb
        || s.aspect_ratio.is_some()
        || s.size[0] != LengthValue::Auto
        || !(s.min_size[0] == LengthValue::Auto || s.min_size[0].is_zero_px())
        || s.max_size[0] != LengthValue::Auto
        || !non_scrolling_overflow(s)
        || s.block.is_some()
        || !matches!(s.position, Position::Static | Position::Relative)
        || s.float != FloatSide::None
    {
        return false;
    }
    if tree.has_measured_leaf(node) {
        return reusable_leaf(tree, node, s);
    }
    if !tree.text(node).is_empty() || tree.text_style(node).properties.is_some() {
        return false;
    }
    let deps = tree.deps(node);
    if deps.percentage[0] != 0 || deps.calc[0] != 0 {
        return false;
    }
    let children = tree.children(node);
    if children.is_empty() {
        return matches!(s.display, Display::Block | Display::Flex);
    }
    let calc = tree.calc_table();
    let is_block = s.display == Display::Block;
    if !is_block
        && (s.display != Display::Flex
            || s.flex_wrap != FlexWrap::Nowrap
            || s.gap[0].reads_basis(calc))
    {
        return false;
    }
    let mut budget = 64u16;
    natural_width_flex(tree, arena, gen, node, s, 12, &mut budget)
}

// Descendant eligibility allows a fixed-width flex child; the item predicate requires auto width.
const WIDTH_DESCENDANTS: u8 = 2;

fn natural_width_flex(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    gen: Option<u64>,
    node: NodeKey,
    s: &BoxStyle,
    depth: u8,
    budget: &mut u16,
) -> bool {
    let children = tree.children(node);
    if depth == 0 || children.len() > usize::from(*budget) {
        return false;
    }
    *budget -= children.len() as u16;
    let calc = tree.calc_table();
    let is_block = s.display == Display::Block;
    let is_row = !is_block && !s.flex_direction.is_column();
    for &c in children {
        let cs = tree.style(c);
        if cs.display == Display::None {
            continue;
        }
        if cs.position == Position::Absolute {
            if s.position == Position::Static
                || cs.writing.mode != WritingMode::HorizontalTb
                || tree.has_measured_leaf(c)
                || !(tree.children(c).is_empty() && tree.text(c).is_empty())
            {
                return false;
            }
            continue;
        }
        if cs.display == Display::Contents
            || !matches!(cs.position, Position::Static | Position::Relative)
            || cs.float != FloatSide::None
            || cs.writing.mode != WritingMode::HorizontalTb
            || cs.aspect_ratio.is_some()
            || cs.has_item_keywords()
            || !non_scrolling_overflow(cs)
            || cs.block.is_some()
            || (is_row && cs.flex_basis != LengthValue::Auto)
        {
            return false;
        }
        let block_ok =
            !is_block || (cs.display == Display::Block && tree.text_style(c).properties.is_none());
        let ok = if tree.has_measured_leaf(c) {
            block_ok && reusable_leaf(tree, c, cs)
        } else if tree.children(c).is_empty() && tree.text(c).is_empty() {
            block_ok && matches!(cs.display, Display::Block | Display::Flex)
        } else {
            cs.display == Display::Flex
                && cs.flex_wrap == FlexWrap::Nowrap
                && !cs.gap[0].reads_basis(calc)
                && tree.text(c).is_empty()
                && tree.text_style(c).properties.is_none()
                && match gen.and_then(|g| arena.natural_flag(c, g, WIDTH_DESCENDANTS)) {
                    Some(true) => true,
                    _ => {
                        let ok = natural_width_flex(tree, arena, gen, c, cs, depth - 1, budget);
                        if ok {
                            if let Some(g) = gen {
                                arena.set_natural_flag(c, g, WIDTH_DESCENDANTS, true);
                            }
                        }
                        ok
                    }
                }
        };
        if !ok {
            return false;
        }
    }
    true
}

#[cfg(test)]
#[path = "item_tests.rs"]
mod tests;
