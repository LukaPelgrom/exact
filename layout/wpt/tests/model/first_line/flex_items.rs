//! A flex item's main size can come from its line's block size (CSS Flexbox §9.2).
use super::{
    css_whitespace, empty_log, flex, metadata, metrics, parity, regular_serif, run_length, Child,
    Document, DomNode, Formatted, LineHeight, LineStyle, Resolved, VIEWPORT,
};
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

// A stretched item has the column's full content width even when its
// main size shrinks. A block that requests alignment can shrink to fit.
fn column_width(column: &BoxStyle, body: &BoxStyle) -> Option<LayoutUnit> {
    if !matches!(
        column.flex_direction,
        FlexDirection::Column | FlexDirection::ColumnReverse
    ) || column.flex_wrap != FlexWrap::Nowrap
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
        LengthValue::Auto => {
            let [_, LengthValue::Px(right), _, LengthValue::Px(left)] = body.margin else {
                return None;
            };
            Some(
                parity::unit(VIEWPORT[0] - left - right) - column.border.left - column.border.right,
            )
        }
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

pub(super) fn prepare(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    body: usize,
) -> Option<Formatted> {
    if !styles[body].unstyled || !styles.iter().any(|s| flex(s.display)) {
        return None;
    }
    let is_log = |n: &DomNode| n.attrs.get("id").is_some_and(|id| id == "log");
    if doc
        .elements
        .iter()
        .enumerate()
        .any(|(i, n)| is_log(n) && !empty_log(n, &styles[i], body))
    {
        return None;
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
            let [Child::Text(text)] = child.children.as_slice() else {
                return None;
            };
            let space = available - item.border.left - item.border.right;
            if !regular_serif(&styles[id])
                || run_length(text)? > (space.to_f64() / f64::from(styles[id].font.size)) as usize
            {
                return None;
            }
            result
                .lines
                .insert(id, metrics(&styles[id], LineStyle::default()).ok()?);
        }
    }
    if result.lines.is_empty() {
        return None;
    }
    crate::compare::only_box_sizes(doc, |i, axis| axes[i] == Some(axis)).then_some(result)
}
