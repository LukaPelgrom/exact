//! Size-contained boxes whose checks are independent of line placement.
use super::{
    css_whitespace, metadata, parity, values, AlignContent, BTreeMap, BTreeSet, BoxStyle,
    CalcTable, Child, Display, Document, FloatSide, LayoutUnit, LengthValue, Overflow, Position,
    Resolved, SizeContainment, WhiteSpace, Writing,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Contents {
    LaidOut,
    Skipped,
}

/// These client-size checks use the default display. An explicit inline
/// block can also use columns and box limits with two max-content sizes.
pub(super) fn intrinsic_box(
    node: &crate::document::DomNode,
    rules: &BTreeMap<String, String>,
) -> Result<Option<Contents>, String> {
    let name = node.name.as_str();
    let get = |key: &str| rules.get(key).map(String::as_str);
    let intrinsic = get("display").is_none()
        && get("width") == Some("max-content")
        && get("height") == Some("max-content");
    let contents = match (get("content-visibility"), get("contain")) {
        (Some("hidden"), None) if intrinsic => Contents::Skipped,
        (None, Some("size")) if intrinsic => Contents::LaidOut,
        (None, _) if name == "iframe" => return Err("element iframe".into()),
        (None, _) => return Ok(None),
        _ => return Err("content visibility".into()),
    };
    // HTML dimension hints can still supply an aspect ratio under
    // containment. For example, an 11 px wide 2:1 canvas stays 5.5 px tall.
    let replaced = crate::replaced::is_replaced_tag(name)
        && !["width", "height", "alt"]
            .iter()
            .any(|key| node.attrs.contains_key(*key))
        && (name != "img" || node.attrs.get("src").is_some_and(|s| !s.is_empty()));
    if !(matches!(name, "div" | "button" | "fieldset" | "select") || replaced)
        || !rules.iter().all(|(key, value)| match key.as_str() {
            "width"
            | "height"
            | "contain"
            | "content-visibility"
            | "contain-intrinsic-width"
            | "contain-intrinsic-height" => true,
            key if key.starts_with("padding-") => {
                matches!(values::dimension(value), Some((_, "px")))
            }
            key => key.starts_with("border-") && key != "border-spacing",
        })
    {
        return Err("contained element or style".into());
    }
    Ok(Some(contents))
}

pub(super) fn resolve(
    rules: &BTreeMap<String, String>,
    display: Display,
    flex_item: bool,
    intrinsic_box: Option<Contents>,
) -> Result<Option<SizeContainment>, String> {
    let get = |name: &str| rules.get(name).map(String::as_str);
    match (get("column-width"), get("column-count")) {
        (None, None) => (),
        (Some(_), Some(_)) if get("contain") == Some("size") => {
            if let Some(gap) = get("column-gap") {
                if gap != "normal" && !matches!(values::dimension(gap), Some((_, "px"))) {
                    return Err("column sizing".into());
                }
            }
        }
        _ => return Err("column sizing".into()),
    }
    match get("contain") {
        _ if intrinsic_box.is_some() => (),
        None | Some("none") => return Ok(None),
        Some("size") if display == Display::InlineBlock => (),
        Some("strict") if flex_item && display == Display::Block => (),
        _ => return Err("size containment".into()),
    }
    let length = |name: &str| match get(name) {
        None | Some("none") => Ok(None),
        Some(value) => match values::dimension(value) {
            Some((n, "px")) if n >= 0. => Ok(Some(parity::unit(n))),
            _ => Err("size containment"),
        },
    };
    Ok(Some(SizeContainment {
        inline: length("contain-intrinsic-width")?,
        block: length("contain-intrinsic-height")?,
    }))
}

pub(super) fn intrinsic_boxes(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &mut [parity::Computed],
    before: &[Option<(parity::Computed, String)>],
) -> Result<BTreeSet<usize>, String> {
    let body = doc
        .elements
        .iter()
        .position(|e| e.name == "body")
        .ok_or("missing body")?;
    let contained = |i: usize| styles[i].intrinsic_box.is_some();
    if doc.quirks
        || !doc.single_static_check()
        || doc
            .rules
            .iter()
            .any(|r| r.reads_later_siblings() || r.styles_first_line())
        || !crate::compare::only_client_sizes(doc, contained)
    {
        return Err("contained size checks".into());
    }
    let mut labels = BTreeSet::new();
    for (i, node) in doc.elements.iter().enumerate() {
        let name = node.name.as_str();
        if metadata(name) {
            continue;
        }
        if name == "option" {
            // Native option text stays in the browser. The select's own
            // metrics below are independent of the option's line geometry.
            labels.insert(i);
            continue;
        }
        if node.attrs.get("id").is_some_and(|id| id == "log")
            && !(name == "div"
                && node.parent == Some(body)
                && styles[i].unstyled
                && node.children.is_empty()
                && doc.unique_id("log") == Some(i))
        {
            return Err("harness log".into());
        }
        if styles[i].writing != Writing::default()
            || node
                .children
                .iter()
                .any(|c| matches!(c, Child::Text(t) if !css_whitespace(t)))
        {
            return Err("contained text or writing mode".into());
        }
        if !contained(i) {
            if !styles[i].unstyled
                || before[i].is_some()
                || !(i == 0 || i == body || name == "div" && node.parent == Some(body))
            {
                return Err("contained wrapper".into());
            }
            labels.insert(i);
            continue;
        }
        if !node.parent.is_some_and(|p| {
            p == body
                || (doc.elements[p].name == "div"
                    && doc.elements[p].parent == Some(body)
                    && styles[p].unstyled)
        }) || node.children.iter().any(|c| {
            matches!(c, Child::Element(id)
                if name != "select" || doc.elements[*id].name != "option")
        }) {
            return Err("contained element tree".into());
        }
        if name == "select" {
            super::controls::contained_select(node, &mut computed[i].style)?;
            labels.insert(i);
        }
    }
    Ok(labels)
}

impl Resolved {
    pub(super) fn compute_with_columns(
        &self,
        parent: Option<&parity::Computed>,
        calc: &mut CalcTable,
    ) -> Result<parity::Computed, String> {
        let mut computed = parity::compute_for_node_with_columns(
            &self.css,
            parent,
            calc,
            [Overflow::Visible; 2],
            self.size_containment.is_some(),
            None,
        )
        .map_err(|reason| format!("style adapter {reason}"))?;
        if let Some(size) = self.size_containment {
            *computed.style.size_containment_mut() = size;
        }
        Ok(computed)
    }
}

fn fixed_scroll_content(style: &BoxStyle, before: Option<&BoxStyle>) -> bool {
    let Some(child) = before else { return false };
    style.display == Display::InlineBlock
        && style.overflow[0] == style.overflow[1]
        && style.align_content == AlignContent::Normal
        && style
            .padding
            .into_iter()
            .all(LengthValue::is_nonneg_finite_px)
        && child
            .size
            .into_iter()
            .all(|v| matches!(v, LengthValue::Px(n) if parity::unit(n) > LayoutUnit::ZERO))
        && child.margin.into_iter().all(LengthValue::is_zero_px)
        && child.padding.into_iter().all(LengthValue::is_zero_px)
        && child.min_size == [LengthValue::Auto; 2]
        && child.max_size == [LengthValue::Auto; 2]
        && child.aspect_ratio.is_none()
}

pub(super) fn labels(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    before: &[Option<(parity::Computed, String)>],
) -> Result<BTreeSet<usize>, String> {
    let contained = |i: usize| styles[i].size_containment.is_some();
    if !(0..styles.len()).any(contained) {
        return Ok(BTreeSet::new());
    }
    let body = doc
        .elements
        .iter()
        .position(|e| e.name == "body")
        .ok_or("size containment")?;
    let direct = |i: usize| doc.elements[i].parent == Some(body);
    let flex = |i: usize| direct(i) && styles[i].display == Display::InlineFlex;
    if !doc.actions.is_empty()
        || doc.rules.iter().any(crate::css::Rule::reads_later_siblings)
        || !styles[0].unstyled
        || !styles[body].unstyled
        || !crate::compare::only_contained_sizes(doc, computed)
    {
        return Err("size containment".into());
    }
    // Whitespace between atoms and text in sibling paragraphs can move
    // a line. Both browser documents still check viewport overflow.
    let mut labels = BTreeSet::new();
    for (i, node) in doc.elements.iter().enumerate() {
        if node.attrs.get("id").is_some_and(|id| id == "log")
            && !(direct(i)
                && node.name == "div"
                && styles[i].unstyled
                && node.children.is_empty()
                && doc.unique_id("log") == Some(i))
        {
            return Err("size containment".into());
        }
        if metadata(&node.name) {
            continue;
        }
        let s = &computed[i].style;
        if s.establishes_columns() && before[i].is_some() {
            return Err("column sizing".into());
        }
        if s.writing != Writing::default()
            || s.position != Position::Static
            || s.float != FloatSide::None
            || s.aspect_ratio.is_some()
            || computed[i].text.white_space != WhiteSpace::Normal
            || (before[i].is_some() && !contained(i))
            || (s.is_scroll_container()
                && !fixed_scroll_content(s, before[i].as_ref().map(|(b, _)| &b.style)))
        {
            return Err("size containment".into());
        }
        let text_only = node.children.iter().all(|c| matches!(c, Child::Text(_)));
        let no_text = node
            .children
            .iter()
            .all(|c| !matches!(c, Child::Text(t) if !css_whitespace(t)));
        if contained(i) {
            if !text_only || !matches!(node.name.as_str(), "div" | "span" | "button") {
                return Err("size containment".into());
            }
            if node.parent.is_some_and(flex) && before[i].is_none() && node.name != "button" {
                // Strict containment clips the label and the sole item has
                // no sibling whose alignment can depend on its baseline.
                labels.insert(i);
            } else if !(direct(i) && s.display == Display::InlineBlock && no_text) {
                return Err("size containment".into());
            }
        } else if flex(i) && no_text {
            let mut items = node.children.iter().filter_map(|c| match c {
                Child::Element(id) => Some(*id),
                Child::Text(_) => None,
            });
            if !items.next().is_some_and(contained) || items.next().is_some() {
                return Err("size containment".into());
            }
        } else if (i == body && no_text)
            || (direct(i)
                && styles[i].unstyled
                && text_only
                && matches!(node.name.as_str(), "div" | "p"))
        {
            labels.insert(i);
        } else if i != 0 {
            return Err("size containment".into());
        }
    }
    Ok(labels)
}
