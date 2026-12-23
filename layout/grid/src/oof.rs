//! Out-of-flow positioning and fragment publication helpers for `GridFrame`.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

impl GridBaselines {
    /// The shared baselines of the first and last rows, or an item's where none is shared
    /// and in lanes.
    fn export(&self, rows: &AxisSizing, start: LayoutUnit, lanes: bool) -> Baselines {
        let line = |row, last, fallback| {
            if lanes {
                return fallback;
            }
            let first = self.shared[1][0].get(&row);
            let end = self.shared[1][1].get(&(row + 1));
            if first.is_none() && end.is_none() {
                return fallback;
            }
            let (origin, size) = rows.area(row..row + 1);
            let row_start = i64::from(start.raw()) + origin;
            let first = first.map(|distance| unit(row_start + distance));
            let end = end.map(|distance| unit(row_start + i64::from(size.raw()) - distance));
            if last { end.or(first) } else { first.or(end) }.unwrap_or(fallback)
        };
        Baselines {
            first: self.first.map(|((row, _), b)| line(row, false, b)),
            last: self.last.map(|((end, _), b)| line(end - 1, true, b)),
        }
    }
}

impl GridFrame {
    #[cold]
    #[inline(never)]
    pub(crate) fn position_next(
        &mut self,
        ctx: &StepContext<'_>,
    ) -> Result<Option<FrameStep>, UnitDiagnostic> {
        let placement = self.placement.as_ref().unwrap();
        let direct = placement.out_of_flow.get(self.index).copied();
        let (node, inherited) = if let Some(node) = direct {
            self.index += 1;
            (node, None)
        } else if let Some(entry) = self.positioned.pop_front() {
            (entry.node, Some(entry))
        } else {
            self.phase = Phase::Publish;
            return Ok(None);
        };
        let geometry = self.geometry.as_ref().unwrap();
        let size = self.logical_size();
        let style = ctx.tree.style(node);
        let root = matches!(&self.kind, QuestionKind::Layout(s) | QuestionKind::Measure(s) if s.layout_root);
        // The grid area is the containing block only where the grid
        // establishes it (CSS Grid 2 §10). A root grid also resolves a child
        // nobody above it can, but a static one keeps the child's static
        // position and its own padding box.
        let establishes = inherited.is_some_and(|entry| entry.containing_block.is_some())
            || (ctx.tree.style(ctx.node).position != Position::Static
                && style.position != Position::Fixed);
        let contains = establishes || root || ctx.tree.parent(ctx.node).is_none();
        if !contains {
            if let Some(entry) = inherited {
                self.out_of_flow.push(entry);
                return Ok(None);
            }
        }
        let mut edges = [[None; 2]; 2];
        if establishes
            && style.position == Position::Absolute
            && inherited.is_none_or(|entry| entry.containing_block.is_none())
        {
            edges = core::array::from_fn(|axis| {
                if self.stack_axis() == Some(axis) {
                    return [None; 2];
                }
                let sizing = self.axes[axis].as_ref().unwrap();
                let lines = placement.positioned_lines(axis, style.grid_item.placement[axis]);
                core::array::from_fn(|side| {
                    lines[side]
                        .and_then(|line| sizing.positioned_edge(line, side == 0))
                        .map(|edge| edge + geometry.start[axis])
                })
            });
        }
        let position = Positioned::new(ctx, geometry, size, node, inherited, establishes, edges)?;
        if !contains {
            self.out_of_flow.push(position.static_entry());
            return Ok(None);
        }
        Ok(Some(self.ask_positioned(ctx, position)))
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn ask_positioned(
        &mut self,
        ctx: &StepContext<'_>,
        position: Positioned,
    ) -> FrameStep {
        let kind = position.fit.question(
            ctx.tree.epoch(position.node),
            matches!(self.kind, QuestionKind::Measure(_)),
        );
        let step = Self::child_question(ctx, position.node, kind);
        self.pending = Some(Pending::Positioned(position));
        step
    }

    #[inline(never)]
    pub(crate) fn place_child(
        &mut self,
        ctx: &StepContext<'_>,
        index: usize,
    ) -> Result<(), UnitDiagnostic> {
        let item = self.item(index);
        let style = ctx.tree.style(item.node);
        let LaidOutItem { id, geometry } = &self.laid_out[index];
        let id = *id;
        let (f_size, f_baselines, f_overflow, has_oof) = ctx.arena.with(id, |f| {
            (
                f.size,
                f.baselines,
                f.overflow_for_parent(style),
                !f.out_of_flow.is_empty(),
            )
        });
        let parent = self.geometry.as_ref().unwrap();
        let writing = parent.writing;
        let size = logical_size(writing, f_size);
        let row = self.range(item, 1);
        let column = self.range(item, 0).start;
        let mut offset = core::array::from_fn(|axis| geometry.offset(axis, size[axis]));
        let mut area = geometry.size.map(Some);
        let stack = self.stack_axis();
        if let Some(stack) = stack {
            offset[stack] += self.axes[stack].as_ref().unwrap().tracks[0].start;
            area[stack] = parent.definite(stack);
        }
        for axis in 0..2 {
            let Some((b, use_end)) = geometry.baseline(parent, axis, size[axis], f_baselines)
            else {
                continue;
            };
            let (side, line) = sharing_edge(self.range(item, axis), use_end);
            let Some(&distance) = self.baselines.shared[axis][side].get(&line) else {
                continue;
            };
            let shared = if use_end {
                i64::from(geometry.size[axis].raw()) - distance
            } else {
                distance
            };
            offset[axis] = geometry.origin[axis] + shared - i64::from(b.raw());
        }
        let lines = &mut self.baselines;
        let first = (row.start, column);
        let last = (row.end, column);
        if self.placement.as_ref().unwrap().has_table_parts {
            // A row without a shared baseline uses the furthest content edge of the cells
            // that start in it, within the row, or else its top (CSS Tables 3 §3.10).
            let cell =
                style.display == Display::TableCell || style.part == Some(BoxPart::TableCell);
            if cell || style.part == Some(BoxPart::TableRow) {
                let mut height = LayoutUnit::ZERO;
                if cell {
                    let edges = ctx.arena.with(id, |f| {
                        logical_sides(writing, f.padding)[1][1]
                            + logical_sides(writing, f.border)[1][1]
                    });
                    let rows = self.axes[1].as_ref().unwrap();
                    let (_, room) = rows.area(row.start..row.start + 1);
                    height = (size[1].min(room) - edges).max(LayoutUnit::ZERO);
                }
                let edge = unit(offset[1] + i64::from(height.raw()));
                let key = (row.start, 0);
                if lines
                    .first
                    .is_none_or(|(k, b)| key < k || key == k && edge > b)
                {
                    lines.first = Some((key, edge));
                }
                let key = (row.start + 1, 0);
                if lines.last.is_none_or(|last| (key, edge) > last) {
                    lines.last = Some((key, edge));
                }
            }
        } else if !style.grid_container.projected_subgrid && stack != Some(1) {
            let [start, end] = f_baselines
                .for_export(
                    writing.mode,
                    parent.text_orientation,
                    style.writing.mode,
                    size[1],
                )
                .map(|b| unit(offset[1] + i64::from(b.raw())));
            if lines.first.is_none_or(|(key, _)| first < key) {
                lines.first = Some((first, start));
            }
            // Row lanes export the first item of their last row, and a grid the last one.
            if lines
                .last
                .is_none_or(|(key, _)| last > key || last == key && stack.is_none())
            {
                lines.last = Some((last, end));
            }
        }
        let flow = physical_offset(writing, self.logical_size(), size, offset);
        let mut relative = LayoutPoint::default();
        if style.position == Position::Relative {
            relative = relative_offset(style.inset, area, writing, ctx.tree.calc_table())?;
        }
        let offset = LayoutPoint {
            x: flow.x + relative.x,
            y: flow.y + relative.y,
        };
        if self.lanes.is_some() {
            self.note_placed(index, f_size, f_overflow, offset, relative);
            self.note_lines(ctx, index, f_baselines);
        }
        let placed = PlacedChild {
            offset,
            fragment: id,
        };
        self.place_fragment(ctx, placed, f_overflow, has_oof, true);
        self.laid_out_held_from = index + 1;
        Ok(())
    }

    /// A grid scroll container's reversed physical axes; content alignment
    /// opens no start side (the pinned browser's `scroll-content-alignment`
    /// controls).
    pub(crate) fn scroll_axes(style: &BoxStyle) -> [bool; 2] {
        style.writing.reversed_physical_axes()
    }

    pub(crate) fn place_fragment(
        &mut self,
        ctx: &StepContext<'_>,
        placed: PlacedChild,
        overflow: LayoutRect,
        has_oof: bool,
        in_flow: bool,
    ) {
        let offset = placed.offset;
        // One accumulator a contribution: a scroll container publishes its
        // scroll bounds; any other grid its overflow rectangle, which a
        // child's contribution already unites with its border box.
        if self.scroll_content.is_some() {
            let style = ctx.tree.style(ctx.node);
            let port = style.scrollport(physical_size(style.writing, self.logical_size()));
            let axes = Self::scroll_axes(style);
            let scroll = self.scroll_content.as_mut().unwrap();
            scroll.include_reachable(overflow, offset, port, axes);
        } else {
            self.overflow = union(self.overflow, overflow, offset);
        }
        // In-flow fragments are held from layout through placement.
        if in_flow {
            self.children.push_retained(ctx.arena, placed);
        } else {
            self.children.push(ctx.arena, placed);
        }
        if has_oof {
            self.phase = Phase::Forward(0, in_flow);
        }
    }

    pub(crate) fn finish_layout(&mut self) -> FrameStep {
        FrameStep::Finish(FrameAnswer::Layout(self.refs.root.take().unwrap()))
    }

    #[inline(never)]
    pub(crate) fn publish(&mut self, ctx: &StepContext<'_>) {
        let geometry = self.geometry.as_ref().unwrap();
        let inner = self.axes[1].as_ref().unwrap().fit.inner;
        let proof = geometry.height_proof(inner, self.measured_block, self.lanes.is_some());
        let style = ctx.tree.style(ctx.node);
        let size = physical_size(geometry.writing, self.logical_size());
        let reverse = Self::scroll_axes(style);
        // The tracks hold the items' margins and end before the padding (CSS Grid 2 §7.1);
        // an item itself adds visual overflow only. Chromium counts a stack from the start
        // of its container, wherever it is aligned.
        let spans = [0, 1].map(|axis| {
            let [start, end] = self.axes[axis].as_ref()?.track_span();
            Some(match self.stack_axis() == Some(axis) {
                true => [0, end - start],
                false => [start, end],
            })
        });
        let container = self.logical_size();
        if let (Some(scroll), [Some(inline), Some(block)]) = (&mut self.scroll_content, spans) {
            let span = [inline, block];
            let logical = span.map(|[start, end]| unit(end - start));
            let offset =
                core::array::from_fn(|axis| i64::from(geometry.start[axis].raw()) + span[axis][0]);
            scroll.include_flow(
                physical_offset(geometry.writing, container, logical, offset),
                physical_size(geometry.writing, logical),
                LayoutSides::default(),
                geometry.padding,
                geometry.writing.reversed_physical_axes(),
            );
        }
        let scroll = self
            .scroll_content
            .and_then(|content| content.finish(style, size, reverse));
        let rows = self.axes[1].as_ref().unwrap();
        let lanes = self.lanes.as_ref();
        let baselines = lanes
            .and_then(|lanes| lanes.baselines())
            .unwrap_or_else(|| {
                self.baselines
                    .export(rows, geometry.start[1], lanes.is_some())
            });
        let root = ctx.arena.insert(Fragment {
            node: ctx.node,
            key: ctx.key.expect("grid layout has a space key"),
            size,
            children: core::mem::take(&mut self.children),
            out_of_flow: core::mem::take(&mut self.out_of_flow).into_boxed_slice(),
            baselines,
            padding: geometry.padding,
            border: style.border,
            overflow: scroll
                .as_deref()
                .map_or(self.overflow, |scroll| scroll.border_overflow(size)),
            scroll,
            proof,
            provisional: ctx.provisional,
            ..Default::default()
        });
        if self.lanes.is_some() {
            self.record_lanes(ctx, root);
        }
        self.refs.root = Some(root);
        self.phase = Phase::Release;
    }
}
