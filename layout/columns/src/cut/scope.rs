//! Cases where a column cut needs an independent layout offer.
use super::*;

fn displaced_empty_scroller(
    ctx: &StepContext<'_>,
    parent: &Fragment,
    previous: Option<(FragmentId, U, bool)>,
    child: &Fragment,
    top: U,
) -> bool {
    child.size.height == Z
        && child.children.is_empty()
        && previous.is_some_and(|(id, end, _)| {
            let before = ctx.arena.get(id);
            let style = ctx.tree.style(before.node);
            before.size.height == Z
                && style.is_scroll_container()
                && style.margin[0].is_percentage()
                && end == top
                && top > Z
                && (before.lines.is_some()
                    || parent
                        .children
                        .iter()
                        .find(|p| {
                            let s = ctx.tree.style(ctx.arena.get(p.fragment).node);
                            !positioned(s) && s.float == FloatSide::None
                        })
                        .is_none_or(|first| first.fragment != id))
        })
}

impl Pieces<'_, '_> {
    pub(super) fn supported_percentage(&self, frag: &Fragment, parent: NodeKey) -> bool {
        if parent != self.ctx.node {
            return false;
        }
        let container = self.ctx.tree.style(parent);
        if matches!(container.size[1], LengthValue::Px(_)) {
            return true;
        }
        if frag.lines.is_some() || !frag.out_of_flow.is_empty() {
            return false;
        }
        if self.ctx.arena.space(frag.key.0).percent_basis[1].is_some() {
            return frag.children.is_empty();
        }
        container.size[1] == LengthValue::Auto
            && self.ctx.tree.style(frag.node).display == Display::Block
            && !frag.children.is_empty()
            && frag.children.iter().all(|placed| {
                let child = self.ctx.arena.get(placed.fragment);
                let style = self.ctx.tree.style(child.node);
                style.display == Display::Block
                    && !positioned(style)
                    && style.float == FloatSide::None
                    && matches!(style.size[1], LengthValue::Px(_))
                    && child.lines.is_none()
                    && child.children.is_empty()
                    && child.out_of_flow.is_empty()
            })
    }

    pub(super) fn displaced_positioned_overflow(&self, frag: &Fragment) -> bool {
        let tree = self.ctx.tree;
        let style = tree.style(frag.node);
        self.start > Z
            && style.position == Position::Relative
            && style.display == Display::Flex
            && !style.is_scroll_container()
            && tree.style(self.ctx.node).is_scroll_container()
            && frag.children.iter().any(|p| {
                let child = self.ctx.arena.get(p.fragment);
                positioned(tree.style(child.node))
                    && !child.children.is_empty()
                    && p.offset.x + child.size.width > frag.size.width
            })
    }

    /// A block-end opportunity is past the last line or child. The
    /// single-item flex box has no parallel row to divide independently.
    pub(super) fn empty_flex_tail(&self, frag: &Fragment, parent: NodeKey) -> bool {
        self.purpose == CutPurpose::PlaceDefiniteSequential
            && parent == self.ctx.node
            && frag.children.len() == 1
            && self.stop_at.is_some_and(|at| {
                at.ordinal == u32::MAX
                    && (at.owner == frag.node.anonymous_text() || at.owner == frag.node)
            })
    }

    pub(super) fn shares_line_cut(&self, frag: &Fragment, style: &BoxStyle) -> bool {
        if style.flex_direction != FlexDirection::Column
            || style.size[1] != LengthValue::Auto
            || !self.stop_perfect
            || self.stop != Some(self.end)
            || frag.children.len() != 1
        {
            return false;
        }
        let placed = frag.children.get(0).unwrap();
        let paragraph = self.ctx.arena.get(placed.fragment);
        placed.offset.y == Z
            && paragraph.node == frag.node.anonymous_text()
            && paragraph.size.height == frag.size.height
            && paragraph.lines.is_some()
            && self.stop_at.is_some_and(|at| {
                at.owner == paragraph.node && at.ordinal > 0 && at.ordinal != u32::MAX
            })
    }

    pub(super) fn overlapping_forced_flex_items(&self, frag: &Fragment, style: &BoxStyle) -> bool {
        style.display == Display::Flex
            && style.flex_direction.is_column()
            && !monolithic(self.ctx.tree, frag.node)
            && !stacked(&self.ctx.arena, frag)
            && frag
                .children
                .iter()
                .zip(frag.children.iter().skip(1))
                .any(|(previous, next)| {
                    edge_break(self.ctx, previous.fragment, 1) == ColumnBreak::Force
                        || edge_break(self.ctx, next.fragment, 0) == ColumnBreak::Force
                })
    }

    pub(super) fn early_inline_overflow(&self, frag: &Fragment, top: U) -> bool {
        let Some(stop) = self.stop else { return false };
        let inline_end = (frag.overflow.x + frag.overflow.width).max(frag.size.width);
        frag.children.iter().any(|c| {
            let child = self.ctx.arena.get(c.fragment);
            let style = self.ctx.tree.style(child.node);
            let visible = child.overflow_for_parent(style);
            !positioned(style)
                && child.size.height == Z
                && visible.height == Z
                && top + c.offset.y >= self.start
                && top + c.offset.y <= stop
                && c.offset.x + visible.x + visible.width > inline_end
        })
    }

    /// Refuses, by name, a box placed across the column end whose division
    /// the cutter does not implement: a float, a nested multi-column
    /// container, or a flex or grid container whose items stand side by
    /// side (each a flow of its own that would resume independently). A
    /// grid row of empty items, divided at the column end, is implemented.
    pub(super) fn refuse_crossing(
        &self,
        frag: &Fragment,
        style: &BoxStyle,
        continues: bool,
    ) -> Result<(), LayoutRefusal> {
        if style.float != FloatSide::None {
            return Err(refuse("a float across a column boundary"));
        }
        if inner_flow(self.ctx.tree, frag.node) && !style.is_scroll_container() {
            return Err(refuse(
                "a nested multi-column container across a column boundary",
            ));
        }
        let parallel = matches!(style.display, Display::Flex | Display::Grid)
            && !stacked(&self.ctx.arena, frag);
        if continues
            && parallel
            && !self.stop_forced
            && style.display == Display::Flex
            && style.flex_direction.is_column()
        {
            return Err(refuse(
                "automatic cut through overlapping column flex items",
            ));
        }
        let simple_flex_slice = || {
            frag.children.iter().all(|c| {
                let item = self.ctx.arena.get(c.fragment);
                let style = self.ctx.tree.style(item.node);
                (positioned(style)
                    && style.inset[0] != LengthValue::Auto
                    && style.inset[3] != LengthValue::Auto)
                    || (item.children.is_empty()
                        && item.lines.is_none()
                        && !monolithic(self.ctx.tree, item.node))
            })
        };
        // A row of empty items may be sliced in parallel within a direct
        // block sequence. Text, floats and forced breaks in adjacent flows
        // have competing break points the unbroken row cannot propagate.
        let direct_sequence = || {
            self.ctx.tree.parent(frag.node) == Some(self.ctx.node)
                && self.ctx.tree.children(self.ctx.node).iter().all(|&node| {
                    let tree = self.ctx.tree;
                    let s = tree.style(node);
                    node == frag.node
                        || (s.display == Display::Block
                            && s.float == FloatSide::None
                            && tree.children(node).is_empty()
                            && tree.text(node).is_empty()
                            && s.column_style().breaks == [ColumnBreak::Auto; 2])
                })
        };
        if parallel
            && continues
            && self.first
            && style.display == Display::Flex
            && self.purpose
                == (CutPurpose::Place {
                    balanced_tracks: true,
                })
            && frag.size.height > self.end - self.start
            && self
                .stop_at
                .is_some_and(|cut| cut.owner == frag.node && cut.ordinal == u32::MAX)
            && resolve_length(
                style.margin[0],
                self.ctx.arena.space(frag.key.0).percent_basis[0],
                self.ctx.tree.calc_table(),
            )
            .ok()
            .flatten()
            .is_some_and(|m| m > Z)
            && simple_flex_slice()
            && direct_sequence()
        {
            return Err(refuse(
                "balanced parallel row divided after its leading margin",
            ));
        }
        if parallel
            && (!continues
                || style.display == Display::Flex && !(simple_flex_slice() && direct_sequence()))
        {
            return Err(refuse(
                "side-by-side flex or grid items across a column boundary",
            ));
        }
        Ok(())
    }
}

impl Cutter<'_, '_> {
    pub(super) fn check_nested_column(
        &mut self,
        frag: &Fragment,
        child: &Fragment,
        child_top: U,
        previous: Option<(FragmentId, U, bool)>,
    ) -> Result<(), LayoutRefusal> {
        let ctx = self.ctx;
        let style = ctx.tree.style(child.node);
        let direct = frag.node == ctx.node;
        let inner = inner_flow(ctx.tree, child.node);
        // Track widths and inline-relative margins resolve in the
        // unbroken offer. Empty blocks and monolithic scrollers
        // have no inner break to renegotiate with the outer row.
        if !inner {
            self.tallest = self.tallest.max(
                child.padding.top + child.border.top + child.padding.bottom + child.border.bottom,
            );
        }
        let outer = ctx.tree.style(ctx.node);
        let automatic_row = outer.size[1] == LengthValue::Auto;
        let sequential = |s: &BoxStyle| {
            s.column_style().fill == ColumnFill::Auto
                && s.size[1] == LengthValue::Auto
                && s.column_style().count.is_some_and(|n| n.get() == 1)
        };
        if direct
            && sequential(outer)
            && sequential(style)
            && !style.is_scroll_container()
            && child
                .children
                .iter()
                .any(|c| ctx.arena.get(c.fragment).index > 0)
        {
            return Err(refuse(
                "independent forced continuation of a nested sequential column",
            ));
        }
        let intrinsic_item = ctx.tree.parent(ctx.node).is_some_and(|parent| {
            matches!(
                ctx.tree.style(parent).display,
                Display::Flex | Display::Grid
            )
        });
        let depends_on_track = style.size[1] == LengthValue::Auto
            || style.size[0].is_percentage()
            || style.margin.iter().any(|s| s.is_percentage());
        if automatic_row
            && outer.column_style().fill == ColumnFill::Balance
            && direct
            && displaced_empty_scroller(ctx, frag, previous, child, child_top)
        {
            return Err(refuse(
                "empty nested column after a displaced empty scroller",
            ));
        }
        if depends_on_track
            && (outer.is_scroll_container()
                || intrinsic_item
                || (inner
                    && style.is_scroll_container()
                    && child.children.iter().any(|p| {
                        let f = ctx.arena.get(p.fragment);
                        f.lines.is_some()
                            || !f.children.is_empty()
                            || !ctx.tree.text(f.node).is_empty()
                    })))
        {
            self.nested = true;
        }
        let independent = automatic_row
            && (!inner || style.is_scroll_container())
            && style.size[1] == LengthValue::Auto;
        let definite = matches!(style.size[1], LengthValue::Px(_))
            || (!inner && style.size[1] == LengthValue::Auto);
        self.nested |= !direct
            || (!independent
                && (!definite
                    || style.size[0].is_percentage()
                    || style.margin.iter().any(|v| v.is_percentage())))
            || (inner
                && ctx
                    .tree
                    .children(child.node)
                    .iter()
                    .any(|&n| positioned(ctx.tree.style(n))))
            || (inner
                && !style.is_scroll_container()
                && (!style.column_style().avoid_inside
                    || style.column_style().breaks.contains(&ColumnBreak::Force)));
        Ok(())
    }
}

pub(super) fn parallel_items(ctx: &StepContext<'_>, row: &Fragment, style: &BoxStyle) -> bool {
    (style.display == Display::Grid
        || style.flex_wrap != FlexWrap::Nowrap
        || !style.flex_direction.is_column())
        && row
            .children
            .iter()
            .filter(|c| {
                let item = ctx.tree.style(ctx.arena.get(c.fragment).node);
                !positioned(item) && item.float == FloatSide::None
            })
            .nth(1)
            .is_some()
}

/// Each parallel item can carry an edge at the start or end of its row.
/// An edge strictly inside the row needs a continuation for that item.
pub(super) fn check_parallel_edges(
    ctx: &StepContext<'_>,
    row: &Fragment,
    parent: &Fragment,
    offset: U,
    depth: u32,
    outer: [bool; 2],
) -> Result<(), LayoutRefusal> {
    let in_flow = |placed: &&PlacedChild| {
        let child = ctx.arena.get(placed.fragment);
        let style = ctx.tree.style(child.node);
        !positioned(style) && style.float == FloatSide::None
    };
    let mut children = parent.children.iter().filter(in_flow).peekable();
    let mut first = true;
    while let Some(placed) = children.next() {
        let child = ctx.arena.get(placed.fragment);
        let style = ctx.tree.style(child.node);

        let top = offset + placed.offset.y;
        let edges = [top, top + child.size.height];
        let row_style = ctx.tree.style(row.node);
        let shared_edge = parent.node == row.node
            && row_style.display == Display::Flex
            && row_style.flex_wrap == FlexWrap::Nowrap;
        let boundary = if shared_edge {
            [true; 2]
        } else {
            [outer[0] && first, outer[1] && children.peek().is_none()]
        };
        first = false;
        if edges
            .into_iter()
            .zip(style.column_style().breaks)
            .zip(boundary)
            .any(|((at, rule), shared)| {
                !shared && rule == ColumnBreak::Force && at > Z && at < row.size.height
            })
        {
            return Err(refuse("forced break inside side-by-side column items"));
        }
        if !child.children.is_empty()
            && !style.establishes_columns()
            && !(parent.node == row.node && monolithic(ctx.tree, child.node))
        {
            if depth >= MAX_DEPTH {
                return Err(refuse("boxes nested deeper than a cut visits"));
            }
            check_parallel_edges(ctx, row, &child, top, depth + 1, boundary)?;
        }
    }
    Ok(())
}
