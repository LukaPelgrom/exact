use super::{
    css_whitespace, grid_labels, inline, inline_spacing, parity, replaced_flow, Child, Display,
    Document, FloatSide, LengthValue, Overflow, Position, Resolved, Writing,
};
use crate::mutations::{flex::Edit, ElementRef, ScriptAction};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn default_margins(
    name: &str,
    quirks: bool,
    size: f32,
    rules: &BTreeMap<String, String>,
    emit: &mut impl FnMut(&str, &str),
) {
    let heading = super::heading(name);
    // Quirks mode discards a leading paragraph's default top margin
    // at the body edge. An explicit author margin would move the body.
    if matches!(name, "body" | "figure" | "pre") || name == "p" && !quirks || heading.is_some() {
        for (index, side) in ["top", "right", "bottom", "left"].into_iter().enumerate() {
            let key = format!("margin-{side}");
            if !rules.contains_key(&key) {
                let value = match name {
                    "body" => "8px".into(),
                    "figure" if index % 2 == 1 => "40px".into(),
                    _ if index % 2 == 0 => {
                        format!("{}px", size * heading.map_or(1., |(_, margin)| margin))
                    }
                    _ => "0px".into(),
                };
                emit(&key, &value);
            }
        }
    }
}

pub(super) fn margin(key: &str) -> bool {
    matches!(
        key,
        "margin-left" | "margin-right" | "margin-top" | "margin-bottom"
    )
}

// Propagated overflow affects the viewport, leaving the source box in
// normal flow. An inner scroll container can change the formatting context.
pub(super) fn normal_path(name: &str, viewport: bool, rules: &BTreeMap<String, String>) -> bool {
    rules.iter().all(|(key, value)| match key.as_str() {
        "overflow-x" | "overflow-y" => {
            viewport && matches!(value.as_str(), "visible" | "scroll" | "auto")
        }
        "scrollbar-width" | "scrollbar-gutter" => viewport,
        "padding-left" | "padding-right" | "padding-top" | "padding-bottom" => {
            matches!(name, "html" | "body") && matches!(value.as_str(), "0" | "0px")
        }
        _ if name == "html" && margin(key) => matches!(value.as_str(), "0" | "0px"),
        _ => name != "html" && (key == "width" || margin(key)),
    })
}

pub(super) fn only_child(doc: &Document<'_>, i: usize) -> Option<usize> {
    let mut contents = doc.elements[i]
        .children
        .iter()
        .filter(|c| !matches!(c, Child::Text(t) if css_whitespace(t)));
    let (Some(Child::Element(id)), None) = (contents.next(), contents.next()) else {
        return None;
    };
    Some(*id)
}

fn text_only(children: &[Child]) -> bool {
    children.iter().all(|c| matches!(c, Child::Text(_)))
        && children
            .iter()
            .any(|c| matches!(c, Child::Text(t) if !css_whitespace(t)))
}

pub(super) fn labels(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    has_generated_boxes: bool,
) -> Result<BTreeSet<usize>, String> {
    if let Some(ScriptAction::SetMeasuredSizes { probe, targets, .. }) = doc.actions.first() {
        return measured_flex_sizes(doc, styles, computed, has_generated_boxes, *probe, targets)
            .ok_or_else(|| "script".into());
    }
    if let Some(resize) = &doc.grid_resize {
        return grid_labels::labels(doc, styles, computed, resize, has_generated_boxes)
            .ok_or_else(|| "grid resize context".into());
    }
    if let [ScriptAction::ForceLayout, ScriptAction::Flex(edit), ScriptAction::Check { selectors, .. }] =
        doc.actions.as_slice()
    {
        return flex_labels(
            doc,
            styles,
            computed,
            has_generated_boxes,
            edit,
            &doc.select_indices(selectors),
        )
        .ok_or_else(|| "flex relayout context".into());
    }
    Ok(independent_text(doc, styles, computed, has_generated_boxes).unwrap_or_default())
}

fn empty_log(doc: &Document<'_>, styles: &[Resolved], body: usize, i: usize) -> bool {
    let log = &doc.elements[i];
    log.parent == Some(body)
        && log.name == "div"
        && inline_spacing::plain_block(&styles[i])
        && log.children.is_empty()
        && doc.unique_id("log") == Some(i)
}

fn independent_width(style: &Resolved, computed: &parity::Computed) -> bool {
    let width = computed.style.size[0];
    style.normal_flow_path
        && (matches!(width, LengthValue::Auto | LengthValue::Px(_)) || width.is_percentage())
        && style.writing == Writing::default()
        && style.display == Display::Block
}

// A paragraph can change the row's vertical position. Its inline size
// still comes from its containing block, even when an inner height edit
// changes the width of a flex item through a preferred aspect ratio.
pub(super) fn scroll_labels(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    generated: bool,
) -> Option<BTreeSet<usize>> {
    let [ScriptAction::ForceLayout, ScriptAction::SetStyle {
        target: ElementRef::Id(id),
        prop,
        ..
    }, ScriptAction::Check { selectors, .. }] = doc.actions.as_slice()
    else {
        return None;
    };
    if generated
        || doc.quirks
        || !doc.inline_call
        || prop != "height"
        || selectors.reads_attributes()
        || doc
            .rules
            .iter()
            .any(|rule| rule.reads_style() || rule.reads_later_siblings())
    {
        return None;
    }
    let body = doc.elements.iter().position(|node| node.name == "body")?;
    let port = doc.elements[doc.unique_id(id)?].parent?;
    let [row] = *doc.select_indices(selectors).as_slice() else {
        return None;
    };
    if doc.elements[row].parent != Some(body)
        || styles[row].display != Display::Flex
        || computed[port].style.overflow != [Overflow::Auto; 2]
        || !doc.ancestors(port).any(|p| p == row)
        || ![0, body]
            .into_iter()
            .all(|i| independent_width(&styles[i], &computed[i]))
    {
        return None;
    }
    let mut labels = BTreeSet::new();
    for (i, node) in doc.elements.iter().enumerate() {
        if super::metadata(&node.name) {
            continue;
        }
        let s = &computed[i].style;
        if s.writing != Writing::default()
            || s.position != Position::Static
            || s.float != FloatSide::None
            || node.attrs.keys().any(|name| {
                name.starts_with("data-") && !(name == "data-offset-x" && node.parent == Some(row))
            })
        {
            return None;
        }
        if node.attrs.get("id").is_some_and(|id| id == "log") {
            if !empty_log(doc, styles, body, i) {
                return None;
            }
        } else if node.name == "p" && node.parent == Some(body) && i < row && styles[i].unstyled {
            labels.insert(i);
        } else if node.name == "em" {
            if !node.parent.is_some_and(|p| labels.contains(&p))
                || !styles[i].unstyled
                || !text_only(&node.children)
            {
                return None;
            }
            labels.insert(i);
        } else if i != 0
            && i != body
            && i != row
            && (s.display != Display::Block || !doc.ancestors(i).any(|p| p == row))
        {
            return None;
        }
    }
    (!labels.is_empty()).then_some(labels)
}

// Spaces can wrap the inline flex boxes and the probe onto new lines.
// Only their own sizes are read. The browser still checks the full viewport.
fn measured_flex_sizes(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    generated: bool,
    probe: usize,
    targets: &[crate::mutations::MeasuredSize],
) -> Option<BTreeSet<usize>> {
    let body = doc.elements.iter().position(|e| e.name == "body")?;
    let direct = |i: usize| doc.elements[i].parent == Some(body);
    if generated
        || !doc.elements[body].attrs.contains_key("onload")
        || !inline_spacing::plain_block(&styles[0])
        || !inline_spacing::plain_block(&styles[body])
        || !direct(probe)
        || doc.elements[probe].name != "div"
        || !computed[probe]
            .style
            .size
            .into_iter()
            .all(LengthValue::is_nonneg_finite_px)
        || !targets.iter().all(|t| {
            direct(t.index)
                && matches!(styles[t.index].display, Display::Flex | Display::InlineFlex)
        })
    {
        return None;
    }
    for (i, node) in doc.elements.iter().enumerate().skip(body) {
        if super::metadata(&node.name) {
            continue;
        }
        let s = &computed[i].style;
        if s.float != FloatSide::None
            || !matches!(s.position, Position::Static | Position::Relative)
            || node
                .children
                .iter()
                .any(|c| matches!(c, Child::Text(t) if !css_whitespace(t)))
        {
            return None;
        }
        if node.attrs.get("id").is_some_and(|id| id == "log") {
            if !empty_log(doc, styles, body, i) {
                return None;
            }
        } else if direct(i) && i != probe && targets.binary_search_by_key(&i, |t| t.index).is_err()
        {
            return None;
        }
    }
    Some(BTreeSet::from([body]))
}

// Sibling labels and the harness log can move the flex container between
// the first layout and the check without contributing to its block size.
fn flex_labels(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    generated: bool,
    edit: &Edit,
    roots: &[usize],
) -> Option<BTreeSet<usize>> {
    let body = doc.elements.iter().position(|e| e.name == "body")?;
    let direct = |i: usize| doc.elements[i].parent == Some(body);
    if generated || !styles[0].unstyled || !styles[body].unstyled {
        return None;
    }
    let mut labels = BTreeSet::new();
    for (i, node) in doc.elements.iter().enumerate() {
        if node.attrs.get("id").is_some_and(|id| id == "log") {
            if !empty_log(doc, styles, body, i) {
                return None;
            }
            labels.insert(i);
            continue;
        }
        if i < body || super::metadata(&node.name) {
            continue;
        }
        if direct(i)
            && matches!(node.name.as_str(), "p" | "pre")
            && styles[i].unstyled
            && text_only(&node.children)
        {
            labels.insert(i);
            continue;
        }
        let s = &computed[i].style;
        if (i != body && node.name != "div")
            || !matches!(s.display, Display::Flex | Display::Block)
            || (direct(i) && s.writing != Writing::default())
            || s.position != Position::Static
            || s.float != FloatSide::None
            || styles[i].margin_trim.is_some()
            || computed[i].text.white_space != exact_layout::WhiteSpace::Normal
            || node
                .children
                .iter()
                .any(|c| matches!(c, Child::Text(t) if !css_whitespace(t)))
        {
            return None;
        }
    }
    let local =
        |i: usize| i > body && !labels.contains(&i) && !super::metadata(&doc.elements[i].name);
    if !crate::compare::only_local_geometry(doc, local, |_| false) {
        return None;
    }
    match edit {
        Edit::AutoHeight { .. } => {
            for &root in roots {
                let child = &computed[only_child(doc, root)?].style;
                let height = usize::from(!child.writing.mode.is_vertical());
                if !direct(root)
                    || computed[root].style.display != Display::Block
                    || child.display != Display::Flex
                    || !child.size[height].is_percentage()
                {
                    return None;
                }
            }
        }
        Edit::Remove(items) => {
            if roots.len() != items.len() {
                return None;
            }
            // Removing a final leaf preserves every earlier sibling's index.
            // The parser excludes selectors that look at later siblings.
            for (&root, &item) in roots.iter().zip(items) {
                let leaf = &doc.elements[item];
                let last = doc.elements[root]
                    .children
                    .iter()
                    .rev()
                    .find_map(|child| match child {
                        Child::Element(id) => Some(*id),
                        Child::Text(_) => None,
                    });
                if !direct(root)
                    || computed[root].style.display != Display::Flex
                    || last != Some(item)
                    || leaf.name != "div"
                    || !leaf.children.is_empty()
                    || leaf.attrs.keys().any(|key| key.starts_with("data-"))
                {
                    return None;
                }
            }
        }
        Edit::Padding { item, .. } => {
            let &[root] = roots else { return None };
            if !direct(root)
                || computed[root].style.display != Display::Flex
                || doc.elements[*item].name != "div"
                || doc.elements[*item].parent != Some(root)
            {
                return None;
            }
        }
    }
    Some(labels)
}

/// In normal block flow the lines in one block can move a sibling without
/// changing its available width or indefinite height basis (CSS 2 §9.4.1,
/// §10.3.3, §10.5). Both browser documents still lay out every line.
fn independent_text(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    has_generated_boxes: bool,
) -> Option<BTreeSet<usize>> {
    let body = doc.elements.iter().position(|node| node.name == "body")?;
    let plain_block = |i: usize| independent_width(&styles[i], &computed[i]);
    if has_generated_boxes || !plain_block(0) || !plain_block(body) {
        return None;
    }
    if let Some(grids) = grid_labels::scroll_widths(doc, computed, body) {
        return Some(grids);
    }
    if let [ScriptAction::SetViewportSize {
        target: ElementRef::Id(target),
        deduction: Some((probe, _)),
        ..
    }, ScriptAction::Check { .. }] = doc.actions.as_slice()
    {
        return probe_text(
            doc,
            computed,
            body,
            doc.unique_id(target)?,
            doc.unique_id(probe)?,
        );
    }
    if doc.actions.iter().any(|action| match action {
        ScriptAction::SetViewportSize { .. } => true,
        ScriptAction::SetStyle { target, prop, .. } => match prop.as_str() {
            "width" | "height" => false,
            "grid-auto-flow" | "order" => !matches!(target, ElementRef::Index(_)),
            _ => true,
        },
        _ => false,
    }) {
        return None;
    }
    if let Some(text) = super::definite::text(doc, styles, computed, body) {
        return Some(text);
    }
    // The DOM is in preorder. Descend only through blocks whose width
    // comes from their containing block or an explicit length.
    let mut groups = vec![false; styles.len()];
    let mut labels = BTreeSet::new();
    for (i, node) in doc.elements.iter().enumerate().skip(body) {
        if i != body && (!node.parent.is_some_and(|p| groups[p]) || !plain_block(i)) {
            continue;
        }
        if i != body && text_only(&node.children) {
            if styles[i].font.monospace()
                && !(node.name == "pre" && node.parent == Some(body) && styles[i].unstyled)
            {
                continue;
            }
            labels.insert(i);
            continue;
        }
        groups[i] = node.children.iter().all(|child| match *child {
            Child::Text(ref text) => css_whitespace(text),
            Child::Element(id) => {
                styles[id].hidden
                    || matches!(
                        styles[id].display,
                        Display::Block | Display::FlowRoot | Display::Flex | Display::Grid
                    )
                    || (i == body
                        && doc.elements[id].name == "br"
                        && doc.elements[id].attrs.is_empty())
                    || (i == body && replaced_flow::single_replaced_atom(doc, computed, id))
            }
        });
    }
    let &first = labels.first()?;
    if labels.iter().any(|&i| styles[i].font.monospace()) {
        return local_to_positioned_siblings(doc, computed, body).then_some(labels);
    }
    if !independent_positions(doc, styles, computed, body) {
        return (labels.len() == 1 && leading_float_group(doc, styles, computed, body, first))
            .then_some(labels);
    }
    // A label can change the height of every block around it. An offset
    // parent in an unaffected subtree moves together with its descendants.
    let containers: BTreeSet<_> = labels.iter().flat_map(|&i| doc.ancestors(i)).collect();
    let local = |i| i > body && !labels.contains(&i) && !containers.contains(&i);
    if doc.stable_when_logging()
        && crate::compare::only_scroll_heights(doc, |i| {
            local(i) && doc.elements[i].parent == Some(body)
        })
    {
        return Some(labels);
    }
    // A sibling label can move a flex container, but the browser rounds
    // each item's padding-box size independently of its origin.
    if doc.stable_when_logging()
        && crate::compare::only_item_client_sizes(doc, |p| {
            local(p) && doc.elements[p].parent == Some(body) && styles[p].display == Display::Flex
        })
    {
        return Some(labels);
    }
    // The line strut beside an inline image can enlarge its
    // container's height even when its intrinsic width is known.
    let size = |i: usize, axis| {
        local(i)
            && (axis == 0 || doc.elements[i].parent != Some(body) || !inline(styles[i].display))
    };
    crate::compare::only_subtree_geometry(doc, size, |i| {
        local(i) && computed[i].style.position == Position::Relative
    })
    .then_some(labels)
}

// A preformatted line can move an entire sibling. Its size and origin
// stay outside the checks when a sibling supplies the offset parent.
fn local_to_positioned_siblings(
    doc: &Document<'_>,
    computed: &[parity::Computed],
    body: usize,
) -> bool {
    let sibling = |i: usize| {
        let s = &computed[i].style;
        doc.elements[i].parent == Some(body)
            && s.position == Position::Relative
            && matches!(
                s.display,
                Display::Block | Display::FlowRoot | Display::Flex | Display::Grid
            )
    };
    doc.actions.is_empty()
        && doc.stable_when_logging()
        && computed.iter().all(|c| {
            matches!(c.style.position, Position::Static | Position::Relative)
                && c.style.float == FloatSide::None
        })
        && crate::compare::only_subtree_geometry(doc, |i, _| doc.ancestors(i).any(sibling), sibling)
}

// Text can change the probe's height and move its siblings. The script
// reads only the probe's widths and the target's own border-box sizes.
fn probe_text(
    doc: &Document<'_>,
    computed: &[parity::Computed],
    body: usize,
    target: usize,
    probe: usize,
) -> Option<BTreeSet<usize>> {
    let block = |i: usize| {
        let s = &computed[i].style;
        s.display == Display::Block && s.writing == Writing::default()
    };
    let scroll = &computed[probe].style;
    if target == probe
        || ![target, probe]
            .into_iter()
            .all(|i| doc.elements[i].parent == Some(body) && block(i))
        || scroll.overflow != [Overflow::Scroll; 2]
        || !matches!(scroll.size[0], LengthValue::Px(_))
        || scroll.min_size[0] != LengthValue::Auto
        || scroll.max_size[0] != LengthValue::Auto
        || scroll.aspect_ratio.is_some()
        || computed
            .iter()
            .any(|c| c.style.position != Position::Static || c.style.float != FloatSide::None)
        || !crate::compare::only_subtree_geometry(doc, |i, _| i == target, |_| false)
    {
        return None;
    }
    let mut labels = BTreeSet::new();
    for child in &doc.elements[probe].children {
        match *child {
            Child::Text(ref text) if css_whitespace(text) => {}
            Child::Element(i)
                if block(i)
                    && computed[i].style.overflow == [Overflow::Visible; 2]
                    && text_only(&doc.elements[i].children) =>
            {
                labels.insert(i);
            }
            _ => return None,
        }
    }
    Some(labels)
}

// Floats can share the outer formatting context only in a single group
// after the text, with no later sibling whose layout they could change.
fn leading_float_group(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    body: usize,
    label: usize,
) -> bool {
    let plain = |i| inline_spacing::plain_block(&styles[i]);
    let mut children = doc.elements[body].children.iter().filter_map(|c| match *c {
        Child::Element(id) if !styles[id].hidden => Some(id),
        _ => None,
    });
    plain(body)
        && plain(label)
        && !computed.iter().any(|c| {
            matches!(
                c.style.position,
                Position::Absolute | Position::Fixed | Position::Sticky
            )
        })
        && children.find(|&i| !plain(i) || !doc.elements[i].children.is_empty()) == Some(label)
        && children.next().is_some_and(|i| {
            local_floats(doc, computed, i) || replaced_flow::height_sized_float(doc, computed, i)
        })
        && children.next().is_none()
        && crate::compare::only_subtree_geometry(doc, |i, _| i > label, |_| false)
}

fn independent_positions(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    body: usize,
) -> bool {
    let isolates_floats = |i: usize| {
        i > body
            && styles[i].display != Display::Inline
            && exact_layout_block::isolates_floats(&computed[i].style)
    };
    computed
        .iter()
        .enumerate()
        .all(|(i, item)| match item.style.position {
            Position::Static | Position::Relative => {
                item.style.float == FloatSide::None || doc.ancestors(i).any(isolates_floats)
            }
            Position::Absolute => {
                doc.elements[i].parent == Some(body) && grid_labels::fixed_empty_grid(doc, i, item)
            }
            Position::Sticky | Position::Fixed => false,
        })
}

// A fixed-width block moves as a unit when its children establish independent
// formatting contexts and no block margins can collapse through it.
fn local_floats(doc: &Document<'_>, computed: &[parity::Computed], group: usize) -> bool {
    let wrapper = &computed[group].style;
    doc.actions.is_empty()
        && wrapper.display == Display::Block
        && wrapper.float == FloatSide::None
        && wrapper.writing == Writing::default()
        && matches!(wrapper.size[0], LengthValue::Px(_))
        && doc.elements[group]
            .children
            .iter()
            .all(|child| match child {
                Child::Text(text) => css_whitespace(text),
                Child::Element(id) => {
                    let s = &computed[*id].style;
                    s.margin[0].is_zero_px()
                        && s.margin[2].is_zero_px()
                        && (s.float != FloatSide::None
                            || matches!(
                                s.display,
                                Display::FlowRoot | Display::Flex | Display::Grid | Display::Table
                            ))
                }
            })
}
