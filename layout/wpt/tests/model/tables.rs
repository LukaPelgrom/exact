use super::{css_whitespace, flex, grid, inline, parity, Build, Child, Document, Resolved, Units};
use exact_layout::*;
use std::collections::BTreeMap;

pub(super) fn validate_positioned(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
) -> Result<(), String> {
    let positioned_table = computed.iter().any(|node| {
        node.style.display == Display::Table
            && matches!(node.style.position, Position::Absolute | Position::Fixed)
    });
    if !positioned_table {
        return Ok(());
    }
    // Automatic margins take precedence over overflow alignment. When the
    // insets extend the available space, Chrome can divide a smaller span.
    let stable = !doc.quirks && doc.stable_when_logging();
    let local_offset = |i: usize| {
        let item = &computed[i].style;
        stable
            && super::flow::local_absolute(doc, computed, i)
            && (item.display != Display::Table || item.margin == [LengthValue::Auto; 4])
    };
    if !crate::compare::only_border_boxes(doc, local_offset) {
        return Err("positioned table".into());
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct TableStyle {
    pub(super) spacing: [f32; 2],
    pub(super) baseline: bool,
    pub(super) minimum: bool,
    bottom_caption: bool,
    allows_stretched_parts: bool,
}

impl TableStyle {
    pub(super) fn reading(&self, display: Display, rules: &BTreeMap<String, String>) -> String {
        let mut css = String::new();
        if display == Display::Table || rules.contains_key("border-spacing") {
            let [across, down] = self.spacing;
            css.push_str(&format!("border-spacing:{across}px {down}px;"));
        }
        if self.baseline {
            css.push_str("vertical-align:baseline;");
        }
        if let Some(side) = rules.get("caption-side") {
            css.push_str(&format!("caption-side:{side};"));
        }
        css
    }
}

pub(super) fn resolve(
    name: &str,
    default: Display,
    display: Display,
    rules: &BTreeMap<String, String>,
    units: Units,
    parent: Option<&Resolved>,
) -> Result<TableStyle, String> {
    if matches!(
        default,
        Display::Table | Display::TableRow | Display::TableCell
    ) && display != default
    {
        return Err("table display".into());
    }
    let align = rules.get("vertical-align").map(String::as_str);
    let baseline = match name {
        "tr" => align == Some("baseline") && rules.len() == 1,
        "td" => match align {
            None => parent.is_some_and(|p| p.table.baseline),
            Some("baseline") => true,
            _ => return Err("table cell".into()),
        },
        _ => false,
    };
    if name == "td" && !rules.iter().all(|(key, value)| cell_property(key, value)) {
        return Err("table cell".into());
    }
    let minimum =
        name == "td" && (rules.contains_key("min-width") || rules.contains_key("min-height"));
    if name == "caption" {
        if !parent.is_some_and(|p| p.display == Display::Table)
            || rules.keys().any(|key| {
                !key.starts_with("margin-")
                    && !matches!(
                        key.as_str(),
                        "caption-side"
                            | "width"
                            | "height"
                            | "background"
                            | "background-color"
                            | "color"
                    )
            })
        {
            return Err("table caption".into());
        }
    } else if rules.contains_key("caption-side") {
        return Err("caption-side context".into());
    }
    let bottom_caption = rules
        .get("caption-side")
        .is_some_and(|value| value == "bottom");
    let spacing = match rules.get("border-spacing") {
        Some(value) => units.border_spacing(value)?,
        None if name == "table" => [2.; 2],
        None => parent.map_or([0.; 2], |p| p.table.spacing),
    };
    Ok(TableStyle {
        spacing,
        baseline,
        minimum,
        bottom_caption,
        allows_stretched_parts: rules.keys().all(|key| stretch_property(name, key)),
    })
}

pub(super) fn emit_defaults(
    name: &str,
    rules: &BTreeMap<String, String>,
    mut emit: impl FnMut(&str, &str),
) {
    if name == "td" {
        for side in ["top", "right", "bottom", "left"] {
            let key = format!("padding-{side}");
            if !rules.contains_key(&key) {
                emit(&key, "1px");
            }
        }
    } else if name == "caption" && rules.get("height").is_some_and(|v| v == "stretch") {
        // The browser's default caption alignment also centers a fixed-width block.
        emit("justify-items", "center");
    }
}

fn cell_property(key: &str, value: &str) -> bool {
    (key == "height" && value == "stretch")
        || key.starts_with("padding-")
        || key.starts_with("border-")
        || key.starts_with("font-")
        || matches!(
            key,
            "line-height"
                | "vertical-align"
                | "min-width"
                | "min-height"
                | "white-space"
                | "text-align"
                | "color"
                | "background"
                | "background-color"
        )
}

fn stretch_property(name: &str, key: &str) -> bool {
    match key {
        "color" | "background" | "background-color" | "height" => true,
        "width" => name == "div",
        "margin-bottom" | "border-spacing" => name == "table",
        _ => name == "td" && (key.starts_with("border-") || key.starts_with("padding-")),
    }
}

// The line strut around fixed inline blocks affects row height. Only
// horizontal flow without an axis transfer can size the columns independently.
pub(super) fn independent_widths(doc: &Document<'_>, computed: &[parity::Computed]) -> bool {
    crate::compare::only_table_widths(doc)
        && computed.iter().all(|node| {
            let s = &node.style;
            s.float == FloatSide::None
                && !s.writing.mode.is_vertical()
                && s.aspect_ratio.is_none()
                && matches!(s.position, Position::Static | Position::Relative)
                && match s.display {
                    Display::Block
                    | Display::None
                    | Display::Table
                    | Display::TableRow
                    | Display::TableCell => true,
                    Display::InlineBlock => {
                        matches!(s.size, [LengthValue::Px(_), LengthValue::Px(_)])
                    }
                    Display::Flex => matches!(
                        s.flex_direction,
                        FlexDirection::Row | FlexDirection::RowReverse
                    ),
                    _ => false,
                }
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellLines {
    Ordinary,
    Fixed,
    Atomic,
}

#[derive(Clone, Default)]
struct TableColumn {
    next_row: i32,
    minimum: LayoutUnit,
}

impl Build<'_, '_, '_> {
    pub(super) fn validate_stretched_parts(&self) -> Result<(), String> {
        let nodes = &self.doc.elements;
        let part = |i: usize| matches!(nodes[i].name.as_str(), "tbody" | "tr" | "td" | "caption");
        if !self.computed.iter().enumerate().any(|(i, computed)| {
            part(i)
                && (computed.style.size.into_iter().any(LengthValue::is_stretch)
                    || nodes[i].attrs.contains_key("rowspan"))
        }) {
            return Ok(());
        }
        let sizes = |i| part(i) || nodes[i].name == "table";
        if self.doc.quirks
            || !self.doc.single_static_check()
            || !self.doc.stable_when_logging()
            || !crate::compare::only_local_geometry(self.doc, sizes, |_| false)
        {
            return Err("table part geometry".into());
        }
        for (i, node) in nodes.iter().enumerate() {
            let name = node.name.as_str();
            if super::metadata(name) {
                continue;
            }
            let s = &self.computed[i].style;
            let simple = match name {
                "html" | "body" => self.styles[i].unstyled,
                "div" => s
                    .size
                    .into_iter()
                    .all(|v| v == LengthValue::Auto || v.is_nonneg_finite_px()),
                "table" => {
                    s.size[0] == LengthValue::Auto
                        && (s.size[1] == LengthValue::Auto
                            || (s.size[1].is_stretch()
                                && super::flow::only_child(self.doc, i)
                                    .is_some_and(|child| nodes[child].name == "tbody")))
                }
                "tr" | "tbody" => self.styles[i].unstyled || s.size[1].is_stretch(),
                "td" => self.fixed_table_content(i).is_some(),
                "caption" => s.size[1].is_stretch() && self.fixed_table_content(i).is_some(),
                _ => false,
            };
            if !simple
                || !self.styles[i].table.allows_stretched_parts
                || s.writing != Writing::default()
                || self.before_boxes[i].is_some()
                || s.border != LayoutSides::default()
                || s.padding.iter().any(|v| !v.is_zero_px())
            {
                return Err("stretched table parts".into());
            }
        }
        Ok(())
    }

    fn fixed_table_content(&self, part: usize) -> Option<[LayoutUnit; 2]> {
        let block = super::flow::only_child(self.doc, part)?;
        let node = &self.doc.elements[block];
        let [LengthValue::Px(w), LengthValue::Px(h)] = self.computed[block].style.size else {
            return None;
        };
        (node.name == "div"
            && node
                .children
                .iter()
                .all(|c| matches!(c, Child::Text(t) if css_whitespace(t)))
            && w >= 0.
            && h >= 0.)
            .then(|| [parity::unit(w), parity::unit(h)])
    }

    pub(super) fn table(&mut self, index: usize, key: NodeKey) -> Result<(), String> {
        let mut style = self.computed[index].style.clone();
        let element = &self.doc.elements[index];
        let empty_grid_item = element.children.is_empty()
            && element.parent.is_some_and(|p| {
                grid(self.styles[p].display) && !self.styles[p].writing.mode.is_vertical()
            });
        let lines = if self.atomic_tables.contains(&index) {
            CellLines::Atomic
        } else if !self.fixed_lines.is_empty()
            && self
                .table_text_block(index)
                .is_some_and(|block| self.fixed_lines.contains_key(&block))
        {
            CellLines::Fixed
        } else {
            CellLines::Ordinary
        };
        if self.leaves[index].is_some() {
            return Err("table layout".into());
        }
        if self.styles[index].positioned {
            if style.position != Position::Absolute
                || element.name == "table"
                || style.aspect_ratio.is_some()
                || style.size != [LengthValue::Auto; 2]
                || !style.inset.iter().all(|v| matches!(v, LengthValue::Px(_)))
            {
                return Err("positioned table".into());
            }
        } else if self.before_boxes[index].is_some()
            || (style.writing.mode.is_vertical()
                && !empty_grid_item
                && lines == CellLines::Ordinary)
        {
            return Err("table layout".into());
        }
        if style.aspect_ratio.is_some() {
            let flex_item = element.parent.is_some_and(|p| flex(self.styles[p].display));
            let edges = style.border != LayoutSides::default()
                || style.padding.iter().any(|v| !v.is_zero_px());
            if flex_item
                || (edges
                    && (style.size[0] == LengthValue::Auto
                        || style.ratio_box_sizing() == BoxSizing::ContentBox))
            {
                return Err("table ratio".into());
            }
        }
        // Margins can overlap an earlier float while the table border cannot.
        if self.first_float.is_some_and(|i| i < index)
            && (!style.margin[1].is_zero_px() || !style.margin[3].is_zero_px())
        {
            return Err("table margin beside float".into());
        }
        // Only the table structure defines its internal grid.
        style.grid = GridStyle::default();
        style.grid_container = GridContainerStyle::default();
        style.align_items = AlignItems::Normal;
        style.align_content = AlignContent::Normal;
        style.justify_content = JustifyContent::Normal;
        style.gap = [LengthValue::Px(0.); 2];
        let columns = if element.name == "table" {
            self.native_rows(index, key, lines)?
        } else {
            self.anonymous_cell(index, key, style.writing)?
        };
        if columns > 0 {
            style.grid.columns = vec![GridTrackSize::Auto; columns];
            style.gap = self.styles[index].table.spacing.map(LengthValue::Px);
        } else if self.styles[index].positioned && self.styles[index].table.spacing[0] != 0. {
            // With no column, Chrome still includes both outer spacings
            // in the positioned table's intrinsic width.
            return Err("positioned table".into());
        } else if style.aspect_ratio.is_some()
            && style.size[0] == LengthValue::Auto
            && self.styles[index].table.spacing != [0.; 2]
        {
            // The browser discounts outer spacing from a transferred
            // intrinsic width even though there are no columns.
            return Err("table ratio".into());
        }
        self.tree.set_style(key, style);
        Ok(())
    }

    fn anonymous_cell(
        &mut self,
        index: usize,
        key: NodeKey,
        writing: Writing,
    ) -> Result<usize, String> {
        // Consecutive non-table children share one anonymous row and cell
        // (CSS Tables 3 §2.2.1). Floats interact inside that cell.
        let make_cell = |tree: &mut SimpleTree| {
            tree.insert(
                Some(key),
                BoxStyle {
                    display: Display::Block,
                    writing,
                    ..Default::default()
                },
            )
        };
        let mut cell = self.before_boxes[index].is_some().then(|| {
            let cell = make_cell(self.tree);
            self.insert_before_box(index, cell);
            cell
        });
        for child in &self.doc.elements[index].children {
            match child {
                Child::Text(text) if css_whitespace(text) => (),
                Child::Element(id) if self.styles[*id].hidden => {
                    self.node(*id, Some(key), false)?
                }
                Child::Element(id)
                    if !inline(self.styles[*id].display) && !self.styles[*id].positioned =>
                {
                    let parent = cell.get_or_insert_with(|| make_cell(self.tree));
                    self.node(*id, Some(*parent), false)?;
                }
                _ => return Err("table children".into()),
            }
        }
        Ok(usize::from(cell.is_some()))
    }

    fn parts(&self, index: usize, tags: &[&str]) -> Result<Vec<usize>, String> {
        let mut parts = Vec::new();
        for child in &self.doc.elements[index].children {
            match child {
                Child::Text(text) if css_whitespace(text) => (),
                Child::Element(id)
                    if tags.contains(&self.doc.elements[*id].name.as_str())
                        && self.before_boxes[*id].is_none() =>
                {
                    parts.push(*id)
                }
                _ => return Err("table structure".into()),
            }
        }
        if parts.len() > exact_layout_grid::MAX_GRID_TRACKS {
            return Err("table track limit".into());
        }
        Ok(parts)
    }

    pub(super) fn table_text_block(&self, index: usize) -> Option<usize> {
        let single = |node, name| {
            let [child] = self.parts(node, &[name]).ok()?[..] else {
                return None;
            };
            Some(child)
        };
        let group = single(index, "tbody")?;
        let row = single(group, "tr")?;
        let cell = single(row, "td")?;
        let block = single(cell, "div")?;
        (self.styles[cell].table.baseline
            && self.styles[block].unstyled
            && self.styles[block].writing == self.styles[index].writing)
            .then_some(block)
    }

    fn row_box(&mut self, table: NodeKey, id: usize, row: i32, span: usize) -> Result<(), String> {
        let mut style = self.computed[id].style.clone();
        if (!self.styles[id].unstyled
            && !self.styles[id].table.baseline
            && !style.size[1].is_stretch())
            || span == 0
        {
            return Err("table row".into());
        }
        style.grid_item.placement = full_row(row, span);
        self.nodes[id] = self.tree.insert(Some(table), style);
        Ok(())
    }

    fn caption(&mut self, table: NodeKey, id: usize, line: i32) -> Result<LayoutUnit, String> {
        let mut style = self.computed[id].style.clone();
        let stretched = style.size[1].is_stretch();
        let minimum = if stretched {
            if self.styles[id].table.spacing != [0.; 2] {
                return Err("table caption".into());
            }
            self.fixed_table_content(id).ok_or("table caption")?[0]
        } else {
            if style.size[0] != LengthValue::Auto
                || !style.size[1].is_nonneg_finite_px()
                || !style
                    .margin
                    .into_iter()
                    .all(LengthValue::is_nonneg_finite_px)
                || self.doc.elements[id]
                    .children
                    .iter()
                    .any(|c| matches!(c, Child::Element(_)))
            {
                return Err("table caption".into());
            }
            LayoutUnit::ZERO
        };
        self.node(id, Some(table), !stretched)?;
        style.grid_item.placement = full_row(line, 1);
        self.tree.set_style(self.nodes[id], style);
        Ok(minimum)
    }

    fn cell_style(&self, cell: usize, lines: CellLines) -> Result<BoxStyle, String> {
        let mut style = self.computed[cell].style.clone();
        let attrs = &self.styles[cell].table;
        if !style
            .padding
            .into_iter()
            .all(LengthValue::is_nonneg_finite_px)
            || (attrs.minimum && lines != CellLines::Atomic)
            || (attrs.baseline && lines == CellLines::Ordinary)
        {
            return Err("table cell".into());
        }
        if lines == CellLines::Atomic {
            let valid_content = if attrs.baseline {
                self.baseline_atoms(cell)
            } else {
                self.computed[cell].text.white_space == WhiteSpace::Normal
                    && self.doc.elements[cell]
                        .children
                        .iter()
                        .all(|c| matches!(c, Child::Text(t) if css_whitespace(t)))
            };
            if !valid_content
                || style
                    .min_size
                    .iter()
                    .any(|v| *v != LengthValue::Auto && !v.is_nonneg_finite_px())
            {
                return Err("table cell".into());
            }
            // A cell's minimum block size does not raise the row height.
            style.min_size[1] = LengthValue::Auto;
        }
        if attrs.baseline {
            style.align_self = AlignSelf::Baseline;
        } else {
            style.align_content = AlignContent::Center;
        }
        Ok(style)
    }

    fn row_span(&self, cell: usize, remaining: usize) -> Result<usize, String> {
        let Some(value) = self.doc.elements[cell].attrs.get("rowspan") else {
            return Ok(1);
        };
        let n = value.parse::<u16>().map_err(|_| "attribute td.rowspan")?;
        if n == u16::MAX || !value.bytes().all(|b| b.is_ascii_digit()) {
            return Err("attribute td.rowspan".into());
        }
        // HTML §4.9.12.1 ends even a downward-growing cell at its row group.
        Ok(if n == 0 {
            remaining
        } else {
            remaining.min(usize::from(n))
        })
    }

    fn group_cells(
        &mut self,
        table: NodeKey,
        lines: CellLines,
        first: i32,
        rows: &[usize],
        spacing: LayoutUnit,
        columns: &mut Vec<TableColumn>,
    ) -> Result<(), String> {
        let mut required = vec![LayoutSum::ZERO; rows.len()];
        let mut top = LayoutSum::ZERO;
        for (r, &row) in rows.iter().enumerate() {
            let cells = self.parts(row, &["td"])?;
            if cells.is_empty() {
                return Err("table columns".into());
            }
            if columns.is_empty() {
                columns.resize(cells.len(), TableColumn::default());
            }
            let line = first + r as i32;
            self.row_box(table, row, line, 1)?;
            let mut bottom = top;
            let mut free = columns
                .iter_mut()
                .enumerate()
                .filter(|(_, col)| col.next_row <= line);
            for cell in cells {
                let (column, slot) = free.next().ok_or("table columns")?;
                let span = self.row_span(cell, rows.len() - r)?;
                slot.next_row = line + span as i32;
                // Grid and table layout distribute a spanning cell's excess
                // differently. Single-row cells must establish enough height.
                if let Some([w, h]) = self.fixed_table_content(cell) {
                    slot.minimum = slot.minimum.max(w);
                    let end = top.add_unit(h);
                    if span == 1 {
                        bottom = bottom.max(end);
                    } else {
                        let need = &mut required[r + span - 1];
                        *need = (*need).max(end);
                    }
                }
                let mut style = self.cell_style(cell, lines)?;
                self.node(cell, Some(table), false)?;
                style.grid_item.placement = [
                    [GridLine::Line(column as i32 + 1), GridLine::Span(1)],
                    [GridLine::Line(line), GridLine::Span(span as u32)],
                ];
                self.tree.set_style(self.nodes[cell], style);
            }
            if free.next().is_some() {
                return Err("table columns".into());
            }
            if bottom < required[r] {
                return Err("table span height".into());
            }
            top = bottom.add_unit(spacing);
        }
        Ok(())
    }

    fn native_rows(
        &mut self,
        index: usize,
        table: NodeKey,
        lines: CellLines,
    ) -> Result<usize, String> {
        // Rows and groups cover the same tracks as their cells. Their DOM
        // nodes remain available to selectors and the geometry checker.
        let mut groups = Vec::new();
        let mut bottom = Vec::new();
        let mut caption_minimum = LayoutUnit::ZERO;
        let spacing = parity::unit(self.styles[index].table.spacing[1]);
        let mut columns = Vec::new();
        let mut line = 1;
        for part in self.parts(index, &["caption", "tbody"])? {
            if self.doc.elements[part].name == "tbody" {
                groups.push(part);
            } else if lines != CellLines::Atomic && !self.computed[part].style.size[1].is_stretch()
            {
                return Err("table caption".into());
            } else if self.styles[part].table.bottom_caption {
                bottom.push(part);
            } else {
                caption_minimum = caption_minimum.max(self.caption(table, part, line)?);
                line += 1;
            }
        }
        // The grid shares extra height among rows. A table divides it
        // among groups first, even if no row or cell requests stretch.
        if groups.len() > 1 {
            let style = &self.computed[index].style;
            let item = self.doc.elements[index].parent.is_some_and(|p| {
                let display = self.styles[p].display;
                flex(display) || grid(display)
            });
            if item
                || style.aspect_ratio.is_some()
                || [style.size[1], style.min_size[1]]
                    .into_iter()
                    .any(|v| v != LengthValue::Auto && !v.is_zero_px())
            {
                return Err("table group height".into());
            }
        }
        for group in groups {
            let rows = self.parts(group, &["tr"])?;
            if line as usize - 1 + rows.len() + bottom.len() > exact_layout_grid::MAX_GRID_TRACKS {
                return Err("table track limit".into());
            }
            self.row_box(table, group, line, rows.len())?;
            self.group_cells(table, lines, line, &rows, spacing, &mut columns)?;
            line += rows.len() as i32;
        }
        if columns.is_empty() && (line > 1 || !bottom.is_empty()) {
            return Err("table caption".into());
        }
        for id in bottom {
            self.caption(table, id, line)?;
            line += 1;
        }
        let minimum = columns
            .iter()
            .fold(LayoutUnit::ZERO, |sum, col| sum + col.minimum);
        if caption_minimum > minimum {
            return Err("table caption".into());
        }
        Ok(columns.len())
    }
}

fn full_row(row: i32, span: usize) -> [[GridLine; 2]; 2] {
    [
        [GridLine::Line(1), GridLine::Line(-1)],
        [GridLine::Line(row), GridLine::Span(span as u32)],
    ]
}
