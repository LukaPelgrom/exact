//! A flex item's main size can come from its line's block size (CSS Flexbox §9.2).
use super::{
    css_whitespace, flex, is_log, metadata, metrics, parity, regular_serif, run_length, Child,
    Document, DomNode, Formatted, LineHeight, LineStyle, Resolved, VIEWPORT,
};
use crate::mutations::{ElementRef, ScriptAction};
use exact_layout::*;

fn plain(style: &BoxStyle) -> bool {
    style.position == Position::Static
        && style.float == FloatSide::None
        && style.writing.direction == Direction::Ltr
        && style.aspect_ratio.is_none()
        && style.block.is_none()
        && style.margin.iter().all(|v| v.is_zero_px())
        && style.padding.iter().all(|v| v.is_zero_px())
        && style.min_size[0] == LengthValue::Auto
        && style.max_size[0] == LengthValue::Auto
        && style.flex_item_keywords == FlexItemKeywords::default()
}

fn single_column(column: &BoxStyle) -> bool {
    matches!(
        column.flex_direction,
        FlexDirection::Column | FlexDirection::ColumnReverse
    ) && column.flex_wrap == FlexWrap::Nowrap
}

fn body_width(body: &BoxStyle) -> Option<LayoutUnit> {
    let [_, LengthValue::Px(right), _, LengthValue::Px(left)] = body.margin else {
        return None;
    };
    Some(parity::unit(VIEWPORT[0] - left - right))
}

// A stretched item has the column's full content width even when its
// main size shrinks. A block that requests alignment can shrink to fit.
fn column_width(column: &BoxStyle, body: &BoxStyle) -> Option<LayoutUnit> {
    if !single_column(column)
        || exact_layout_block::requests_alignment(column, body)
        || !column
            .overflow
            .iter()
            .all(|o| matches!(o, Overflow::Visible | Overflow::Hidden))
    {
        return None;
    }
    match column.size[0] {
        LengthValue::Px(px) if column.box_sizing == BoxSizing::ContentBox => Some(parity::unit(px)),
        LengthValue::Auto => Some(body_width(body)? - column.border.left - column.border.right),
        _ => None,
    }
}

// With no height constraint, the orthogonal item's fallback inline size
// comes from the initial containing block (CSS Writing Modes 4 §7.3).
fn orthogonal_row(row: &BoxStyle, item: &BoxStyle) -> bool {
    row.flex_direction == FlexDirection::Row
        && row.flex_wrap == FlexWrap::Nowrap
        && row.size == [LengthValue::Auto; 2]
        && row.overflow == [Overflow::Visible; 2]
        && item.writing.mode.is_vertical()
        && item.text_orientation == TextOrientation::Mixed
        && item.flex_basis == LengthValue::Auto
        && item.flex_grow == 0.
        && item.flex_shrink == 1.
        && [row, item].into_iter().all(|s| {
            s.min_size[1] == LengthValue::Auto
                && s.max_size[1] == LengthValue::Auto
                && s.border == LayoutSides::default()
        })
}

fn element_children(node: &DomNode) -> Option<Vec<usize>> {
    let mut children = Vec::new();
    for child in &node.children {
        match child {
            Child::Element(i) => children.push(*i),
            Child::Text(t) if css_whitespace(t) => (),
            Child::Text(_) => return None,
        }
    }
    Some(children)
}

fn text_line(node: &DomNode, style: &Resolved, space: LayoutUnit) -> Option<LeafMetrics> {
    let [Child::Text(text)] = node.children.as_slice() else {
        return None;
    };
    if !regular_serif(style)
        || run_length(text)? > (space.to_f64() / f64::from(style.font.size)) as usize
    {
        return None;
    }
    metrics(style, LineStyle::default()).ok()
}

fn stretched_item(child: &BoxStyle, parent: &BoxStyle) -> bool {
    parent.display == Display::Flex
        && child.cross_alignment(parent, 0).1
        && match child.display {
            Display::Flex => single_column(child),
            Display::Block => child.overflow[1] == Overflow::Hidden,
            _ => false,
        }
}

pub(super) fn list_lines(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
) -> Option<Formatted> {
    let body = ElementRef::Body.resolve(doc)?;
    let height_action = |action: &ScriptAction| match action {
        ScriptAction::ForceLayout | ScriptAction::Check { .. } => true,
        ScriptAction::SetStyle {
            target: ElementRef::Body,
            prop,
            value,
        } => {
            prop == "height"
                && matches!(crate::values::dimension(value), Some((n, "px")) if n >= 0.)
        }
        _ => false,
    };
    if doc.quirks
        || doc.calls != 1
        || doc.harness_log().is_some()
        || !doc.actions.iter().all(height_action)
    {
        return None;
    }
    let width = body_width(&computed[body].style)?;
    let mut result = Formatted::default();
    for (i, cascade) in doc.cascades().enumerate() {
        let node = &doc.elements[i];
        if metadata(&node.name) {
            continue;
        }
        let style = &styles[i];
        if style.writing != Writing::default() || style.hidden {
            return None;
        }
        let cascade = cascade.ok()?;
        let s = &computed[i].style;
        let parent = |p: usize| &computed[p].style;
        let supported = match (node.name.as_str(), node.parent) {
            ("html" | "body", _) => {
                cascade.get("block-size").is_none()
                    && cascade
                        .physical(style.writing)
                        .keys()
                        .all(|k| k == "height")
            }
            ("div", Some(p)) => {
                // Only the outer column fills the body by block layout.
                // Each item below it must stretch to that same width.
                let fills = if p == body {
                    s.display == Display::Flex && column_width(s, parent(p)).is_some()
                } else {
                    stretched_item(s, parent(p))
                };
                fills
                    && plain(s)
                    && s.border == LayoutSides::default()
                    && s.size[0] == LengthValue::Auto
                    && style.margin_trim.is_none()
                    && style.size_containment.is_none()
            }
            ("ul", Some(p)) => {
                doc.elements[p].name == "div"
                    && parent(p).display == Display::Block
                    && !exact_layout_block::requests_alignment(s, parent(p))
                    && cascade.physical(style.writing).is_empty()
            }
            ("li", Some(p))
                if style.unstyled
                    && matches!(style.font.line_height, LineHeight::Normal)
                    && computed[i].text.white_space == WhiteSpace::Normal =>
            {
                // An outside marker takes no space from the line after the list's padding.
                let LengthValue::Px(indent) = parent(p).padding[3] else {
                    return None;
                };
                result
                    .lines
                    .insert(i, text_line(node, style, width - parity::unit(indent))?);
                continue;
            }
            _ => false,
        };
        if !supported
            || node
                .children
                .iter()
                .any(|c| matches!(c, Child::Text(t) if !css_whitespace(t)))
        {
            return None;
        }
    }
    let heights = crate::compare::box_size_attributes(doc, |i, axis| {
        axis == 1 && doc.elements[i].name == "div"
    });
    (!result.lines.is_empty() && heights).then_some(result)
}

// A paragraph can move the container without changing the measured sizes.
// Check every inline before leaving the paragraph's lines unmeasured.
fn paragraph(
    doc: &Document<'_>,
    styles: &[Resolved],
    i: usize,
    result: &mut Formatted,
) -> Option<()> {
    if !styles[i].unstyled {
        return None;
    }
    result.labels.insert(i);
    for child in &doc.elements[i].children {
        if let Child::Element(id) = *child {
            let code = &doc.elements[id];
            if code.name != "code"
                || !styles[id].unstyled
                || !code.children.iter().all(|c| matches!(c, Child::Text(_)))
            {
                return None;
            }
            result.labels.insert(id);
        }
    }
    Some(())
}

// A single character cannot wrap inside its item, but whole columns can
// wrap in the body. Use the width bound only to exclude that line break.
fn nested_column(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    outer: usize,
    result: &mut Formatted,
) -> Option<LayoutUnit> {
    let inner = crate::model::flow::only_child(doc, outer)?;
    let automatic = |i: usize| {
        let s = &computed[i].style;
        doc.elements[i].name == "div"
            && styles[i].size_containment.is_none()
            && plain(s)
            && s.writing == Writing::default()
            && s.size == [LengthValue::Auto; 2]
            && s.max_size[1] == LengthValue::Auto
            && s.min_size[1].is_non_basis()
            && s.flex_basis.is_non_basis()
            && s.overflow == [Overflow::Visible; 2]
            && computed[i].text.white_space == WhiteSpace::Normal
    };
    if computed[outer].style.display != Display::InlineFlex
        || computed[inner].style.display != Display::Flex
    {
        return None;
    }
    for i in [outer, inner] {
        let column = &computed[i].style;
        if !automatic(i)
            || !single_column(column)
            || !column.gap.iter().all(|gap| gap.is_non_basis())
        {
            return None;
        }
    }
    let borders = |i: usize| {
        let b = computed[i].style.border;
        b.left + b.right
    };
    let font = crate::ahem::line_metrics(super::DEFAULT_SERIF);
    let mut width = LayoutUnit::ZERO;
    for i in element_children(&doc.elements[inner])? {
        let [Child::Text(text)] = doc.elements[i].children.as_slice() else {
            return None;
        };
        if !automatic(i)
            || computed[i].style.display != Display::Block
            || !regular_serif(&styles[i])
        {
            return None;
        }
        let bound = match text.as_bytes() {
            [b'0'..=b'9'] => 8.,
            [ch] if ch.is_ascii_alphabetic() => 16.,
            _ => return None,
        };
        width = width.max(borders(i) + parity::unit(bound));
        // The column exports the text baseline even if the item shrinks
        // below its line height. Chrome rounds half-leading down.
        let mut line = metrics(&styles[i], LineStyle::default()).ok()?;
        let leading = line.size[1].to_f64() as f32 - font.ascent - font.descent;
        line.baseline = Some(parity::unit(font.ascent + (leading * 0.5).floor()));
        result.lines.insert(i, line);
    }
    (width > LayoutUnit::ZERO).then(|| width + borders(inner) + borders(outer))
}

fn column_lines(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    body: usize,
) -> Option<Formatted> {
    let available = body_width(&computed[body].style)?;
    let mut result = Formatted::default();
    let mut used = LayoutUnit::ZERO;
    let mut gap = LayoutUnit::ZERO;
    for child in &doc.elements[body].children {
        let i = match child {
            Child::Element(i) => *i,
            Child::Text(t) if css_whitespace(t) => {
                if used > LayoutUnit::ZERO {
                    gap = parity::unit(4.);
                }
                continue;
            }
            Child::Text(_) => return None,
        };
        let node = &doc.elements[i];
        if metadata(&node.name) || (is_log(node) && result.lines.is_empty()) {
            continue;
        }
        if node.name == "br" && styles[i].unstyled && node.attrs.is_empty() {
            // The block separator omits the line box of a standalone break.
            if used == LayoutUnit::ZERO {
                return None;
            }
            used = LayoutUnit::ZERO;
        } else {
            used = used + gap + nested_column(doc, styles, computed, i, &mut result)?;
            if used > available {
                return None;
            }
        }
        gap = LayoutUnit::ZERO;
    }
    crate::compare::only_box_sizes(doc, |i, axis| axis == 1 && doc.elements[i].name == "div")
        .then_some(result)
}

pub(super) fn prepare(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    body: usize,
) -> Option<Formatted> {
    if !doc.single_static_check() || !styles.iter().any(|s| flex(s.display)) {
        return None;
    }
    if computed
        .iter()
        .any(|c| c.style.display == Display::InlineFlex && single_column(&c.style))
    {
        return column_lines(doc, styles, computed, body);
    }
    let mut result = Formatted::default();
    let mut axes = vec![None; styles.len()];
    for i in element_children(&doc.elements[body])? {
        let node = &doc.elements[i];
        if is_log(node) || metadata(&node.name) {
            continue;
        }
        if node.name == "p" {
            paragraph(doc, styles, i, &mut result)?;
            continue;
        }
        let parent = &computed[i].style;
        if node.name != "div"
            || !plain(parent)
            || parent.writing != Writing::default()
            || computed[i].text.white_space != WhiteSpace::Normal
        {
            return None;
        }
        let items = element_children(node)?;
        let (axis, available) = match parent.display {
            Display::InlineFlex if items.len() == 1 => (0, parity::unit(VIEWPORT[1])),
            Display::Flex => (1, column_width(parent, &computed[body].style)?),
            _ => return None,
        };
        axes[i] = Some(axis);
        for id in items {
            let child = &doc.elements[id];
            let item = &computed[id].style;
            if !matches!(child.name.as_str(), "div" | "span")
                || !plain(item)
                || item.display != Display::Block
                || item.overflow != [Overflow::Visible; 2]
                || computed[id].text.white_space != WhiteSpace::Normal
            {
                return None;
            }
            axes[id] = axes[i];
            if parent.display == Display::InlineFlex {
                if !orthogonal_row(parent, item) {
                    return None;
                }
                if child.children.is_empty() && item.size.iter().all(|v| v.is_nonneg_finite_px()) {
                    continue;
                }
                if item.size != [LengthValue::Auto; 2]
                    || !matches!(styles[id].font.line_height, LineHeight::Px(_))
                {
                    return None;
                }
            } else if item.writing.mode.is_vertical() || !item.cross_alignment(parent, 0).1 {
                return None;
            }
            let space = available - item.border.left - item.border.right;
            result
                .lines
                .insert(id, text_line(child, &styles[id], space)?);
        }
    }
    if result.lines.is_empty() {
        return None;
    }
    crate::compare::only_box_sizes(doc, |i, axis| axes[i] == Some(axis)).then_some(result)
}
