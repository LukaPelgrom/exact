use super::{
    css_whitespace, flow::only_child, inline_spacing::plain_block, metadata, parity, Child,
    Document, Resolved, DEFAULT_SERIF, VIEWPORT,
};
use exact_layout::*;
use std::collections::BTreeSet;

pub(super) fn prepare(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    independent_text: &mut BTreeSet<usize>,
) -> Result<(), String> {
    if !doc.quirks {
        return Ok(());
    }
    let body = doc
        .elements
        .iter()
        .position(|n| n.name == "body")
        .ok_or("quirks mode")?;
    if !plain_block(&styles[0]) || !plain_block(&styles[body]) {
        return Err("quirks mode".into());
    }
    if local_sizes(doc, styles, computed, body) {
        return Ok(());
    }
    independent_text.extend(wrapped_lines(doc, styles, computed, body).ok_or("quirks mode")?);
    Ok(())
}

/// The percentage height quirk skips automatic block containers, but a
/// flex container stops the search even when its own height is automatic
/// (Quirks Mode §3.5). The viewport can still change the root and body.
fn local_sizes(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    body: usize,
) -> bool {
    let flex = |i: usize| styles[i].display == Display::Flex;
    let item = |i: usize| doc.elements[i].parent.is_some_and(flex);
    if !crate::compare::only_subtree_geometry(doc, |i, _| flex(i) || item(i), |_| false) {
        return false;
    }
    let mut percentage = false;
    for (i, node) in doc.elements.iter().enumerate() {
        if node.attrs.get("id").is_some_and(|id| id == "log")
            && !(node.parent == Some(body)
                && node.name == "div"
                && node.attrs.len() == 1
                && node.children.is_empty()
                && styles[i].unstyled)
        {
            return false;
        }
        if metadata(&node.name) {
            continue;
        }
        let s = &computed[i].style;
        let label = node.name == "p"
            && node.parent == Some(body)
            && styles[i].unstyled
            && node
                .children
                .iter()
                .all(|child| matches!(child, Child::Text(_)));
        let replaced = item(i) && matches!(node.name.as_str(), "img" | "canvas");
        if styles[i].hidden
            || s.writing != Writing::default()
            || s.position != Position::Static
            || s.float != FloatSide::None
            || !matches!(s.display, Display::Block | Display::Flex)
            || s.flex_item_keywords != FlexItemKeywords::default()
            || (i > body && node.name != "div" && !label && !replaced)
            || (item(i)
                && (flex(i)
                    || !node
                        .children
                        .iter()
                        .all(|child| matches!(child, Child::Text(text) if css_whitespace(text)))))
        {
            return false;
        }
        for value in [s.size[1], s.min_size[1], s.max_size[1], s.flex_basis] {
            if value.is_percentage() && item(i) {
                percentage = true;
            } else if !matches!(value, LengthValue::Auto | LengthValue::Px(_)) {
                return false;
            }
        }
    }
    percentage
}

// Only the top-aligned atoms' heights are observable. A single stretched
// item has the entire row available, so the spaces can change its width
// without choosing a line. The browser keeps the spaces and body labels.
fn wrapped_lines(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    body: usize,
) -> Option<BTreeSet<usize>> {
    if !doc.stable_when_logging()
        || !crate::compare::only_subtree_geometry(
            doc,
            |i, axis| axis == 1 && styles[i].display == Display::InlineBlock,
            |_| false,
        )
    {
        return None;
    }
    let mut rows = Vec::new();
    for (i, cascade) in doc.cascades().enumerate().skip(body + 1) {
        let node = &doc.elements[i];
        if metadata(&node.name) {
            continue;
        }
        let s = &styles[i];
        if node.name != "div"
            || s.hidden
            || s.writing != Writing::default()
            || node
                .children
                .iter()
                .any(|c| matches!(c, Child::Text(t) if !css_whitespace(t)))
        {
            return None;
        }
        let parent = node.parent?;
        let properties = cascade.ok()?.physical(s.writing);
        let allowed = match s.display {
            Display::Block if parent == body => {
                styles[only_child(doc, i)?].display == Display::Flex
                    && properties.keys().all(|key| key == "height")
                    && computed[i].style.size[1].is_nonneg_finite_px()
            }
            Display::Flex => {
                rows.push(i);
                (parent == body
                    || styles[parent].display == Display::Block
                        && doc.elements[parent].parent == Some(body))
                    && properties
                        .keys()
                        .all(|key| key == "display" || key.starts_with("border-"))
            }
            Display::Block => s.unstyled,
            Display::InlineBlock => {
                parent > body
                    && styles[parent].display == Display::Block
                    && node.children.is_empty()
                    && s.vertical_align == VerticalAlign::Top
                    && properties.keys().all(|key| {
                        matches!(
                            key.as_str(),
                            "display"
                                | "width"
                                | "height"
                                | "min-height"
                                | "vertical-align"
                                | "background"
                                | "background-color"
                                | "color"
                        )
                    })
            }
            _ => false,
        };
        if !allowed {
            return None;
        }
    }
    let [_, LengthValue::Px(right), _, LengthValue::Px(left)] = computed[body].style.margin else {
        return None;
    };
    let width = parity::unit(VIEWPORT[0] - left - right);
    let mut labels = BTreeSet::from([body]);
    for row in rows {
        let border = computed[row].style.border;
        let mut holder = only_child(doc, row)?;
        while let Some(child) = only_child(doc, holder) {
            if styles[child].display != Display::Block {
                break;
            }
            holder = child;
        }
        if styles[holder].display != Display::Block
            || !one_line(doc, computed, holder, width - border.left - border.right)
        {
            return None;
        }
        labels.insert(holder);
    }
    (labels.len() > 1).then_some(labels)
}

fn one_line(
    doc: &Document<'_>,
    computed: &[parity::Computed],
    holder: usize,
    width: LayoutUnit,
) -> bool {
    let metrics = crate::ahem::line_metrics(DEFAULT_SERIF);
    let strut = metrics.ascent + metrics.descent + metrics.line_gap;
    let em = parity::unit(computed[holder].text.font.size);
    let mut room = width;
    let mut covers_strut = false;
    let mut percentage = false;
    for child in &doc.elements[holder].children {
        let Child::Element(i) = *child else { continue };
        let s = &computed[i].style;
        let [LengthValue::Px(w), height] = s.size else {
            return false;
        };
        if s.display != Display::InlineBlock
            || !matches!(s.min_size[1], LengthValue::Auto | LengthValue::Px(_))
        {
            return false;
        }
        // One em bounds a collapsed space in the default face. Count
        // every gap, even if the author wrote the boxes back to back.
        room = room - parity::unit(w);
        if room < LayoutUnit::ZERO {
            return false;
        }
        room = room - em;
        if let LengthValue::Px(h) = height {
            covers_strut |= h >= strut;
        } else if height.is_percentage() {
            percentage = true;
        } else {
            return false;
        }
    }
    percentage && covers_strut
}
