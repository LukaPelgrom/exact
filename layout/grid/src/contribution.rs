//! What each item asks of the tracks it spans (CSS Grid 2 §12.5): the questions and the
//! contributions that the answers give.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;

impl GridFrame {
    // Sizing and placement both visit items in order, including those
    // without a contribution. Advance once even if a repeat skips the item.
    pub(super) fn next_column(&mut self, index: usize) -> Option<&InlineContribution> {
        let (item, value) = self.inline_contributions.get(self.inline_cursor)?;
        if *item != index {
            return None;
        }
        self.inline_cursor += 1;
        Some(value)
    }

    #[inline(never)]
    pub(super) fn collect(
        &mut self,
        ctx: &StepContext<'_>,
        axis: usize,
        index: usize,
    ) -> Result<Option<FrameStep>, UnitDiagnostic> {
        let fills_rows = self.stack_axis() == Some(0);
        if fills_rows && axis == 0 {
            self.choose_lanes(index);
        }
        let item = self.item(index);
        let prior = if axis == 0 {
            self.next_column(index).copied()
        } else {
            None
        };
        let need = self.axes[axis]
            .as_ref()
            .unwrap()
            .contribution_need(&self.sizing_range(item, axis));
        if need == sizing::ContributionNeed::None && !self.moves_baseline(ctx, item, axis) {
            return Ok(None);
        }
        if axis == 1 {
            let mut geometry = self.item_geometry(ctx, item, Some(1))?;
            let parent = self.geometry.as_ref().unwrap();
            let child = ctx.tree.style(item.node);
            if parent.writing.mode.is_vertical() != child.writing.mode.is_vertical() {
                // The column supplies the padding basis. Inline lengths
                // that depend on the row cannot size that row (Grid §11.5).
                let space = &geometry.space;
                let kind =
                    QuestionKind::Intrinsic(inline_content(space, ctx.tree.epoch(item.node)));
                self.pending = Some(Pending::Contribution(index, ContributionProbe::Row(None)));
                return Ok(Some(Self::child_question(ctx, item.node, kind)));
            }
            if fills_rows && parent.basis[0].is_none() {
                geometry.space.percent_basis[0] = None;
                geometry.space.available[0] = Available::Definite(LayoutUnit::MAX);
                geometry.fit_inline |= !child.leaf_sizing.is_replaced()
                    && child.size[0].reads_basis(ctx.tree.calc_table());
            }
            if let Some(saved) = self.row_measured.get(index).and_then(Option::as_ref) {
                if self.try_reuse_row_measured(ctx, saved, &geometry) {
                    let id = saved.id;
                    return self.advance_contribution(
                        ctx,
                        index,
                        ContributionProbe::Row(None),
                        FrameAnswer::Layout(id),
                    );
                }
                if let Some(old) = self.row_measured[index].take() {
                    ctx.arena.release(old.id);
                }
            }
            return Ok(Some(self.ask_in_flow(ctx, index, geometry, true, false)?));
        }
        let parent = self.geometry.as_ref().unwrap();
        let child = ctx.tree.style(item.node);
        if let Some(contribution) = prior {
            let part = match contribution.revised {
                Some((max_pass, revised))
                    if self.reviewed_columns && max_pass == self.intrinsic_min.is_some() =>
                {
                    revised
                }
                _ => contribution.initial,
            };
            self.contribute_to(ctx, axis, item, part)?;
            return Ok(None);
        }
        let calc = ctx.tree.calc_table();
        let content_reads_block = ctx.tree.hints(item.node).intrinsic_depends_on_block != 0;
        if self.axes[1].is_none()
            && (parent.writing.mode.is_vertical() != child.writing.mode.is_vertical()
                || content_reads_block && block_reads_percentage(child, calc)
                || row_dependent_ratio(child, calc)?.is_some())
        {
            // An orthogonal, ratio or percentage contribution needs the row maxima.
            // Initialize their prefix once, then resume this column measurement.
            self.start_axis(ctx, 1, None)?;
            self.phase = Phase::PrepareRows(index);
            return Ok(None);
        }
        let specified = resolve_length(child.size[0], None, calc)?;
        let authored_min = resolve_minimum(child.min_size[0], None, calc)?;
        let can_skip_intrinsic = child.writing == parent.writing
            && child.display != Display::Table
            && child.part != Some(BoxPart::TableCell)
            && child.aspect_ratio.is_none()
            && child.leaf_sizing == LeafSizing::Intrinsic
            && !ctx.tree.has_measured_leaf(item.node)
            && !content_reads_block
            && child.flex_item_keywords == FlexItemKeywords::default()
            && !child.uses_intrinsic_keyword(0)
            && (specified.is_some()
                || (need == sizing::ContributionNeed::MinOnly
                    && (authored_min.is_some()
                        || !matches!(child.overflow[0], Overflow::Visible | Overflow::Clip))));
        if can_skip_intrinsic {
            return self.advance_contribution(
                ctx,
                index,
                ContributionProbe::Column,
                FrameAnswer::Intrinsic(MinMaxSizes::default()),
            );
        }
        self.measure_column(ctx, index).map(Some)
    }

    /// Items stacked in lanes read percentages from the container and do not stretch.
    fn stacks_items(&self) -> bool {
        self.lanes.as_ref().is_some_and(|l| l.grid_axis == 0)
    }

    /// The height of an item's grid area, where it is known before the rows are sized.
    fn known_area_height(&self, item: Item) -> Option<LayoutUnit> {
        if self.stacks_items() {
            self.geometry.as_ref().unwrap().basis[1]
        } else {
            let rows = self.axes[1].as_ref()?;
            let span = self.range(item, 1);
            if self.lanes.is_some() {
                Some(rows.area(span).1)
            } else {
                rows.fixed_maximum(&span)
            }
        }
    }

    pub(super) fn measure_column(
        &mut self,
        ctx: &StepContext<'_>,
        index: usize,
    ) -> Result<FrameStep, UnitDiagnostic> {
        let item = self.item(index);
        let parent = self.geometry.as_ref().unwrap();
        let child = ctx.tree.style(item.node);
        let calc = ctx.tree.calc_table();
        if parent.writing.mode.is_vertical() != child.writing.mode.is_vertical() {
            let (probe, kind) = self.orthogonal_column(ctx, item)?;
            self.pending = Some(Pending::Contribution(index, probe));
            return Ok(Self::child_question(ctx, item.node, kind));
        }
        let row_dependent = row_dependent_ratio(child, calc)?.is_some();
        let content_only =
            row_dependent || child.part == Some(BoxPart::TableCell) && has_inline_sizes(child);
        // A replaced item's ratio can come from its host. Measure the
        // leaf again once the rows supply the missing block constraint.
        let reads_height = child.part != Some(BoxPart::TableCell);
        let waits_for_rows = reads_height
            && !self.stacks_items()
            && (child.leaf_sizing.is_replaced() || holds_row_dependent(ctx, item));
        let (block_basis, definite_block) = if !waits_for_rows {
            (
                self.known_area_height(item)
                    .filter(|_| reads_height && !row_dependent),
                None,
            )
        } else if self.lanes.is_some() || matches!(self.phase, Phase::ReviewInline) {
            let rows = self.axes[1].as_ref().unwrap();
            let area = self.item_geometry(ctx, item, Some(0))?;
            let fixed = area.space.fixed[1].map(|(v, _)| v);
            let layout = !matches!(self.kind, QuestionKind::Intrinsic(_));
            let basis = if self.lanes.is_some()
                || fixed.is_some()
                || matches!(self.column_review, Some(ColumnReview::RowArea))
                || layout && rows.depends_on_resolved_size()
                || block_reads_percentage(child, calc)
            {
                Some(area.size[1])
            } else {
                rows.fixed_maximum(&self.range(item, 1))
            };
            (basis, fixed)
        } else {
            (None, None)
        };
        let kind = QuestionKind::Intrinsic(IntrinsicInput {
            writing: child.writing,
            epoch: ctx.tree.epoch(item.node),
            env: parent.env,
            percent_basis: [None, block_basis],
            definite_block,
            ignore_preferred_inline_size: content_only,
            ignore_inline_bounds: content_only,
            ..Default::default()
        });
        self.pending = Some(Pending::Contribution(index, ContributionProbe::Column));
        Ok(Self::child_question(ctx, item.node, kind))
    }

    #[inline(never)]
    pub(super) fn advance_contribution(
        &mut self,
        ctx: &StepContext<'_>,
        index: usize,
        probe: ContributionProbe,
        answer: FrameAnswer,
    ) -> Result<Option<FrameStep>, UnitDiagnostic> {
        let axis = usize::from(matches!(probe, ContributionProbe::Row(_)));
        let item = self.item(index);
        let parent = self.geometry.as_ref().unwrap();
        let style = ctx.tree.style(item.node);
        let caption = style.part == Some(BoxPart::TableCaption);
        let inline_basis = if axis == 0 {
            None
        } else {
            let width = self.axes[0].as_ref().unwrap().area(self.range(item, 0)).1;
            Some(if caption {
                width + parent.edges[0]
            } else {
                width
            })
        };
        let margin = logical_edges(
            parent.writing,
            resolve_signed_edges(&style.margin, inline_basis, ctx.tree.calc_table())?,
        )[axis];
        let mut margins = margin[0] + margin[1];
        if caption {
            margins = margins - self.caption_extra(item, axis);
        }
        let calc = ctx.tree.calc_table();
        let orthogonal = parent.writing.mode.is_vertical() != style.writing.mode.is_vertical();
        let axis_edges = box_edges(style, inline_basis, calc)?;
        let (content, measured_baseline, orthogonal_inline) = match answer {
            FrameAnswer::Intrinsic(sizes) => {
                if let ContributionProbe::RatioColumn(ratio, mut space) = probe {
                    let inline = ratio_column_inline(style, &space, sizes, axis_edges, calc)?;
                    if style.size[1].is_auto_or_intrinsic() && style.ratio_can_grow_to_content(1) {
                        // The ratio supplies a floor. Measure the block contents
                        // at the fitted inline size in case they need more room.
                        space.fixed[0] = Some((inline, Definite(true)));
                        space.ignore_own_bounds[0] = true;
                        space.ignore_own_size[0] = true;
                        self.pending =
                            Some(Pending::Contribution(index, ContributionProbe::Column));
                        return Ok(Some(Self::child_question(
                            ctx,
                            item.node,
                            QuestionKind::Measure(space),
                        )));
                    }
                    let size = style.transfer_border_size(ratio, axis_edges, 1, inline);
                    (MinMaxSizes::fixed(size), None, Some(inline))
                } else {
                    (sizes, None, None)
                }
            }
            FrameAnswer::Layout(id) => {
                let (proof, f_size, f_baselines, can_reuse) = ctx.arena.with(id, |fragment| {
                    (
                        fragment.proof,
                        fragment.size,
                        fragment.baselines,
                        fragment.proof != HeightProof::Unproved
                            && fragment.out_of_flow.is_empty()
                            && (fragment.scroll.is_none() || non_scrolling_overflow(style)),
                    )
                });
                self.measured_block &= proof != HeightProof::Unproved;
                if let ContributionProbe::Row(Some(spec)) = probe {
                    if can_reuse {
                        if self.row_measured.is_empty() {
                            let count = self.placement.as_ref().unwrap().items.len();
                            self.row_measured.resize_with(count, || None);
                        }
                        ctx.arena.retain(id);
                        self.row_measured[index] = Some(RowMeasured { id, spec });
                    }
                }
                let measured = logical_size(parent.writing, f_size);
                let mut size = measured[axis];
                // A row-dependent height contributes the fitted width through
                // the ratio. A table grows to fit taller cells instead.
                if axis == 1
                    && !orthogonal
                    && style.display != Display::Table
                    && !style.leaf_sizing.is_replaced()
                    && depends_on_area(style.size[1], calc)
                {
                    if let Some(ratio) = AspectRatio::preferred(style.aspect_ratio)? {
                        size = style.transfer_border_size(ratio, axis_edges, 1, measured[0]);
                    }
                }
                (
                    MinMaxSizes::fixed(size),
                    Some(f_baselines),
                    (axis == 0 && orthogonal).then_some(measured[1]),
                )
            }
        };
        let child_axis = axis ^ usize::from(orthogonal);
        let column_ratio = if axis == 0 && !orthogonal {
            row_dependent_ratio(style, calc)?
        } else {
            None
        };
        let reviews = matches!(self.phase, Phase::ReviewInline);
        if reviews && column_ratio.is_some() {
            self.review_ratio_column(ctx, item, content)?;
            self.index += 1;
            return Ok(None);
        }
        let preferred = resolve_length(style.size[child_axis], None, calc)?;
        let edges = axis_edges[child_axis];
        let outer_size = |v: LayoutUnit| style.specified_border_size(v, child_axis, edges);
        let min_bound =
            resolve_minimum(style.min_size[child_axis], None, calc)?.map_or(edges, outer_size);
        let max_bound = resolve_length(style.max_size[child_axis], None, calc)?
            .map_or(LayoutUnit::MAX, outer_size);
        let limits = [min_bound, max_bound];
        // A replaced item's cyclic percentage can shrink its min-content
        // contribution to the independent minimum. Its max-content size
        // still uses the natural dimensions (CSS Sizing 3 §5.2.2).
        let shrinks = child_axis == 0
            && style.leaf_sizing.is_replaced()
            && (style.size[0].reads_basis(calc) || style.max_size[0].reads_basis(calc));
        let MinMaxSizes {
            min_content,
            max_content,
        } = if axis == 1 && orthogonal {
            let content = self.orthogonal_row_content(ctx, item, axis_edges, content)?;
            let limits = content.inline_limits(style, limits, None, false);
            let mut sizes = content.constrained(
                limits,
                style.size[0].intrinsic_keyword(),
                preferred.map(outer_size),
            );
            if shrinks {
                sizes.min_content = limits[0];
            } else if let Some(block) = parent.basis[1] {
                sizes.max_content = sizes
                    .max_content
                    .min(block - margins)
                    .max(sizes.min_content);
            }
            sizes
        } else if let Some(ratio) = column_ratio {
            let area = self
                .known_area_height(item)
                .map(|row| {
                    ItemGeometry::with_block_basis(
                        (parent, ctx.tree.style(ctx.node)),
                        (style, ctx.tree.has_measured_leaf(item.node)),
                        [(0, LayoutUnit::ZERO), (0, row)],
                        self.stacks_items(),
                        Some(row),
                        calc,
                    )
                })
                .transpose()?;
            ratio_column_sizes(style, ratio, axis_edges, content, area.as_ref(), calc)?
        } else if style.display == Display::Table
            || axis == 0 && style.part == Some(BoxPart::TableCell)
            || style.min_size[child_axis].is_intrinsic_keyword()
        {
            // A table's cells or an intrinsic minimum can exceed a numeric maximum.
            content
        } else {
            let specified = preferred.filter(|_| !style.has_intrinsic_bounds(child_axis));
            let mut sizes = content.constrained(limits, None, specified.map(outer_size));
            if shrinks {
                sizes.min_content = limits[0];
            }
            sizes
        };
        let mut baseline = None;
        let align = item_alignment(ctx.tree.style(ctx.node), style, axis).0;
        let last = align == AlignSelf::LastBaseline;
        let lines = measured_baseline.unwrap_or_default();
        if (last || align == AlignSelf::Baseline)
            && self.allows_baseline_sharing(axis, style.display)
            && !logical_edges(parent.writing, style.margin)[axis].contains(&LengthValue::Auto)
            && !self.excludes_baseline(
                style,
                [axis, child_axis],
                &self.range(item, axis),
                lines,
                last,
                calc,
            )
        {
            let group = |size| {
                lines.in_axis(
                    parent.writing,
                    parent.text_orientation,
                    axis,
                    style.writing.mode,
                    size,
                    last,
                )
            };
            let (min, end) = group(min_content);
            let (max, _) = group(max_content);
            let distances = if end {
                [min_content - min, max_content - max]
            } else {
                [min, max]
            };
            baseline = Some((end, distances.map(|b| b + margin[usize::from(end)])));
        }
        let specified_size =
            preferred.is_some() || prefers_intrinsic_endpoint(style.size[child_axis]);
        let automatic = !specified_size && style.automatic_content_minimum(child_axis);
        let explicit_minimum =
            if specified_size || child_axis == 0 && style.min_size[0].is_intrinsic_keyword() {
                min_content
            } else {
                min_bound
            };
        let minimum = if automatic {
            min_content
        } else {
            explicit_minimum
        };
        let contribution = Contribution {
            baseline,
            specified_size,
            cap_automatic_minimum: automatic,
            minimum: minimum + margins,
            authored_minimum: min_bound + margins,
            explicit_minimum: explicit_minimum + margins,
            min_content: min_content + margins,
            max_content: max_content + margins,
            ..Default::default()
        };
        let replaced = style.leaf_sizing.is_replaced();
        let reads_row = replaced && block_reads_row(ctx.tree.style(ctx.node), style, calc);
        if reviews {
            let input = self.inline_contributions[self.index].1.input;
            if let (ColumnInput::Orthogonal(initial, prior), Some(inline)) =
                (input, orthogonal_inline)
            {
                self.inline_contributions[self.index].1.input =
                    self.review_row_fit(item, initial, prior, inline);
            }
            let stretches = orthogonal || replaced;
            let reads = orthogonal || !replaced || reads_row;
            self.revise_column(item, contribution, reads, stretches);
            self.index += 1;
            return Ok(None);
        }
        if axis == 0 && !self.reviewed_columns {
            if self.inline_contributions.capacity() == 0 {
                self.inline_contributions =
                    Vec::with_capacity(self.placement.as_ref().unwrap().items.len());
            }
            let input = if orthogonal {
                self.column_review = Some(ColumnReview::RowArea);
                orthogonal_inline
                    .filter(|_| {
                        !matches!(self.kind, QuestionKind::Intrinsic(_))
                            && orthogonal_fit_reads_edges(style, calc)
                    })
                    .map_or(ColumnInput::Remeasure, |v| ColumnInput::Orthogonal(v, None))
            } else if reads_row || replaced && style.uses_stretch(1) {
                self.column_review.get_or_insert(ColumnReview::ReplacedOnly);
                ColumnInput::Remeasure
            } else if !self.stacks_items() && holds_row_dependent(ctx, item) {
                self.column_review = Some(ColumnReview::RowArea);
                ColumnInput::Remeasure
            } else {
                if column_ratio.is_some() {
                    self.column_review = Some(ColumnReview::RowArea);
                }
                ColumnInput::Content(content)
            };
            self.inline_contributions.push((
                index,
                InlineContribution {
                    input,
                    initial: contribution,
                    revised: None,
                },
            ));
        }
        self.contribute_to(ctx, axis, item, contribution)?;
        Ok(None)
    }

    /// Add an item's contribution to the tracks by the rules of a grid or a table.
    fn contribute_to(
        &mut self,
        ctx: &StepContext<'_>,
        axis: usize,
        item: Item,
        contribution: Contribution,
    ) -> Result<(), UnitDiagnostic> {
        if self.axes[axis].as_ref().unwrap().table.is_none()
            || self.read_table_item(ctx, axis, item, contribution)?
        {
            self.contribute(axis, item, self.range(item, axis), contribution);
        }
        Ok(())
    }

    pub(super) fn revise_column(
        &mut self,
        item: Item,
        contribution: Contribution,
        reads_row: bool,
        stretches: bool,
    ) {
        let (mut repeats, mut assumed) = (true, false);
        if reads_row {
            let span = self.range(item, 1);
            let uses_content = self.column_uses_content(item);
            let rows = self.axes[1].as_mut().unwrap();
            // Browsers size columns first as if rows had their fixed maximum (CSS Grid 2
            // §12.1), so rows of that size tell them nothing new.
            assumed = rows.fixed_maximum(&span) == Some(rows.area(span.clone()).1);
            if uses_content {
                // The column used the row even if its contribution stayed the same.
                rows.used_by_columns |= stretches && !assumed;
            } else if rows.intrinsic_or_flexible(&span) {
                // An explicit minimum that helped size the row it now depends on
                // changes only if another item repeats the columns.
                repeats = false;
            }
        }
        let stored = &mut self.inline_contributions[self.index].1;
        if contribution != stored.initial {
            stored.revised = Some((self.intrinsic_min.is_some(), contribution));
            self.repeat_columns |= repeats;
            self.axes[1].as_mut().unwrap().used_by_columns |= repeats && !assumed;
        }
    }
}
