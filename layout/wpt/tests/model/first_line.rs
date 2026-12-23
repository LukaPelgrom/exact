//! Single-line block sizes in flex and grid formatting contexts (CSS Pseudo 4 §2).
use super::{
    atomic, css_whitespace, flex, metadata, parity, values, Child, Display, Document, Family,
    LineHeight, Resolved, Writing, DEFAULT_SERIF, VIEWPORT,
};
use crate::{css::Subject, document::DomNode, reading::LineStyle};
use exact_layout::{CalcTable, LayoutUnit, LeafMetrics, LengthValue};
use std::collections::{BTreeMap, BTreeSet};

mod flex_items;
mod grid_items;
pub(super) use grid_items::NestedGridBox;

#[derive(Default)]
pub(super) struct Formatted {
    pub rules: BTreeMap<usize, LineStyle>,
    pub lines: BTreeMap<usize, LeafMetrics>,
    pub labels: BTreeSet<usize>,
    pub grid_fields: BTreeSet<usize>,
}

const CONTEXT: &str = "first line context";

fn line_height(value: &str) -> Result<LayoutUnit, String> {
    match values::dimension(value) {
        Some((height, "px")) if height > 0. && height.fract() == 0. => Ok(parity::unit(height)),
        _ => Err("first line height".into()),
    }
}

fn line_rules(doc: &Document<'_>, body: usize) -> Result<BTreeMap<usize, LineStyle>, String> {
    let mut rules = BTreeMap::<usize, LineStyle>::new();
    for subject in [Subject::FirstLine, Subject::FirstLetter] {
        for (i, cascade) in doc.sheet_cascades(subject).enumerate() {
            let Some(cascade) = cascade? else {
                continue;
            };
            if i <= body || doc.elements[i].name != "div" {
                return Err(CONTEXT.into());
            }
            for (key, value) in cascade.physical(Writing::default()) {
                match key.as_str() {
                    "color" => (),
                    "line-height" => {
                        let target = rules.entry(i).or_default();
                        let height = Some(line_height(&value)?);
                        if subject == Subject::FirstLine {
                            target.line = height;
                        } else {
                            target.letter = height;
                        }
                    }
                    _ => return Err("first line declaration".into()),
                }
            }
        }
    }
    Ok(rules)
}

fn regular_serif(style: &Resolved) -> bool {
    style.font.family == Family::Serif && style.font.weight == 400 && style.font.size == 16.
}

fn is_log(node: &DomNode) -> bool {
    node.attrs.get("id").is_some_and(|id| id == "log")
}

fn empty_log(node: &DomNode, style: &Resolved, body: usize) -> bool {
    node.parent == Some(body)
        && node.name == "div"
        && node.attrs.len() == 1
        && node.children.is_empty()
        && style.unstyled
}

fn metrics(style: &Resolved, pseudo: LineStyle) -> Result<LeafMetrics, String> {
    let height = match style.font.line_height {
        LineHeight::Normal => {
            let m = crate::ahem::line_metrics(DEFAULT_SERIF);
            parity::unit(m.ascent + m.descent + m.line_gap)
        }
        LineHeight::Px(h) if h > 0. && h.fract() == 0. => parity::unit(h),
        _ => return Err("first line height".into()),
    };
    // An anonymous item gets the container's font but none of its
    // pseudo-elements. A letter shares the line's face and baseline,
    // so the taller line height covers both ascent and descent.
    let height = if atomic(style.display) {
        height
    } else {
        pseudo
            .line
            .unwrap_or(height)
            .max(pseudo.letter.unwrap_or_default())
    };
    Ok(LeafMetrics::fixed([LayoutUnit::ZERO, height]))
}

// In the pinned regular serif face one em bounds each accepted character.
// Use it only to rule out wrapping, never as an advance.
fn run_length(text: &str) -> Option<usize> {
    let text = text.trim_matches([' ', '\n', '\r', '\t']);
    (text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b' ' | b'.')))
    .then_some(text.len())
}

// Every ancestor is an automatic-width block until the innermost
// flex or grid container. Its items must be text-only blocks.
fn label_length(
    node: &DomNode,
    styles: &[Resolved],
    display: Display,
    item: bool,
    pseudo: LineStyle,
) -> Result<Option<usize>, String> {
    if let [Child::Text(text)] = node.children.as_slice() {
        if node.name == "body" || (item && atomic(display)) {
            return Err(CONTEXT.into());
        }
        return Ok(Some(run_length(text).ok_or(CONTEXT)?));
    }
    let mut children = node
        .children
        .iter()
        .filter(|c| !matches!(c, Child::Text(t) if css_whitespace(t)));
    let Some(Child::Element(first)) = children.next() else {
        return Err(CONTEXT.into());
    };
    if item || children.any(|c| matches!(c, Child::Text(_))) {
        return Err(CONTEXT.into());
    }
    // A wrapper's first line can enlarge the strut around an inline
    // container. A first letter cannot reach through the container.
    if !atomic(display)
        && (pseudo.line.is_some() || pseudo.letter.is_some() && !atomic(styles[*first].display))
    {
        return Err(CONTEXT.into());
    }
    Ok(None)
}

pub(super) fn prepare(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    generated: bool,
    calc: &CalcTable,
) -> Result<Formatted, String> {
    let pseudo = doc.rules.iter().any(|r| r.styles_first_line());
    let stable = !generated
        && !doc
            .rules
            .iter()
            .any(|r| r.reads_later_siblings() || r.reads_attributes());
    // Only a stretched flex item proves the line width after the marker indent.
    if doc.elements.iter().any(|e| e.name == "ul") {
        let lines = (stable && !pseudo).then(|| flex_items::list_lines(doc, styles, computed));
        return lines.flatten().ok_or_else(|| "list context".into());
    }
    if !stable || !styles[0].unstyled || !doc.actions.is_empty() {
        return if pseudo {
            Err(CONTEXT.into())
        } else {
            Ok(Formatted::default())
        };
    }
    let body = doc
        .elements
        .iter()
        .position(|n| n.name == "body")
        .ok_or(CONTEXT)?;
    if !pseudo {
        // The harness replaces the log's contents before measuring the boxes.
        if !styles[body].unstyled
            || doc
                .elements
                .iter()
                .zip(styles)
                .any(|(node, style)| is_log(node) && !empty_log(node, style, body))
        {
            return Ok(Formatted::default());
        }
        return Ok(flex_items::prepare(doc, styles, computed, body)
            .or_else(|| grid_items::nested(doc, styles, computed, body))
            .or_else(|| grid_items::prepare(doc, styles, computed, body, calc))
            .unwrap_or_default());
    }
    let rules = line_rules(doc, body)?;
    if rules.is_empty() {
        return Ok(Formatted::default());
    }
    let mut lines = BTreeMap::new();
    let mut counts = vec![0; styles.len()];
    let [_, LengthValue::Px(right), _, LengthValue::Px(left)] = computed[body].style.margin else {
        return Err(CONTEXT.into());
    };
    let capacity = ((VIEWPORT[0] - left - right) / styles[body].font.size) as usize;
    for (i, cascade) in doc.cascades().enumerate() {
        let node = &doc.elements[i];
        let style = &styles[i];
        if is_log(node) {
            if !empty_log(node, style, body) || rules.contains_key(&i) {
                return Err(CONTEXT.into());
            }
            continue;
        }
        if i < body || metadata(&node.name) {
            continue;
        }
        if (i != body && node.name != "div")
            || style.writing != Writing::default()
            || !regular_serif(style)
            || !(style.display == Display::Block || atomic(style.display))
            || !cascade?.physical(style.writing).keys().all(|k| {
                matches!(
                    k.as_str(),
                    "line-height" | "color" | "background" | "background-color"
                ) || i != body && k == "display"
            })
        {
            return Err(CONTEXT.into());
        }
        let pseudo = rules.get(&i).copied().unwrap_or_default();
        let parent = node.parent.ok_or(CONTEXT)?;
        let item = atomic(styles[parent].display);
        if let Some(length) = label_length(node, styles, style.display, item, pseudo)? {
            // A flex row shares the width. Each implicit grid row gets it all.
            let group = if flex(styles[parent].display) {
                parent
            } else {
                i
            };
            counts[group] += length;
            if counts[group] > capacity {
                return Err("first line wrapping".into());
            }
            lines.insert(i, metrics(style, pseudo)?);
        }
    }
    if !crate::compare::only_subtree_geometry(
        doc,
        |i, axis| axis == 1 && (lines.contains_key(&i) || atomic(styles[i].display)),
        |_| false,
    ) {
        return Err("first line geometry".into());
    }
    Ok(Formatted {
        rules,
        lines,
        ..Formatted::default()
    })
}
