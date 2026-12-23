use super::{
    css_whitespace, metrics, parity, regular_serif, Child, Document, Formatted, LineStyle, Resolved,
};
use crate::model::{flow, grid_labels, metadata, values};
use exact_layout::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::model) enum NestedGridBox {
    Outer,
    Wrapper,
    Baseline,
    Item,
}

impl NestedGridBox {
    pub(in crate::model) fn from_rules(
        name: &str,
        rules: &BTreeMap<String, String>,
    ) -> Option<Self> {
        let get = |key: &str| rules.get(key).map(String::as_str);
        let pixels = |s: &str| matches!(values::dimension(s), Some((n, "px")) if n.fract() == 0.);
        if name == "div" && get("display") == Some("grid") {
            if rules.len() == 1 {
                return Some(Self::Outer);
            }
            return (get("align-items") == Some("baseline")
                && rules.iter().all(|(k, v)| match k.as_str() {
                    "display" | "align-items" => true,
                    "grid-template-columns" => v == "auto",
                    _ => false,
                }))
            .then_some(Self::Baseline);
        }
        if name == "div" && rules.len() == 1 && get("width").is_some_and(pixels) {
            return Some(Self::Wrapper);
        }
        let minimum = match get("min-width") {
            None | Some("auto") => name == "input",
            Some(value) => values::dimension(value) == Some((0., "px")),
        };
        (matches!(name, "div" | "input")
            && minimum
            && rules.iter().all(|(key, value)| match key.as_str() {
                "min-width" => true,
                "padding-left" | "padding-right" => pixels(value),
                "height" => name == "div" && pixels(value),
                _ => false,
            }))
        .then_some(Self::Item)
    }
}

// A sole baseline participant needs no shim. A zero minimum lets the
// track shrink to the item's edges, while an automatic minimum can use
// the field's native width (CSS Grid 2 §§6.6, 12.5).
pub(super) fn nested(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    body: usize,
) -> Option<Formatted> {
    if doc.quirks
        || !doc.single_static_check()
        || !styles
            .iter()
            .any(|s| s.nested_grid_box == Some(NestedGridBox::Baseline))
        || !doc.stable_when_logging()
        || !crate::compare::only_subtree_geometry(
            doc,
            |i, axis| {
                axis == 0
                    && matches!(
                        styles[i].nested_grid_box,
                        Some(NestedGridBox::Baseline | NestedGridBox::Item)
                    )
            },
            |_| false,
        )
    {
        return None;
    }
    let mut result = Formatted::default();
    for child in &doc.elements[body].children {
        let outer = match child {
            Child::Element(i) if metadata(&doc.elements[*i].name) => continue,
            Child::Element(i) => *i,
            Child::Text(t) if css_whitespace(t) => continue,
            Child::Text(_) => return None,
        };
        let wrapper = flow::only_child(doc, outer)?;
        let grid = flow::only_child(doc, wrapper)?;
        let item = flow::only_child(doc, grid)?;
        for (i, kind) in [
            (outer, NestedGridBox::Outer),
            (wrapper, NestedGridBox::Wrapper),
            (grid, NestedGridBox::Baseline),
            (item, NestedGridBox::Item),
        ] {
            if styles[i].nested_grid_box != Some(kind) || styles[i].writing != Writing::default() {
                return None;
            }
        }
        let node = &doc.elements[item];
        match (node.name.as_str(), node.children.as_slice()) {
            ("input", []) => {
                result.grid_fields.insert(item);
            }
            ("div", []) => (),
            ("div", [Child::Text(text)]) => {
                let LengthValue::Px(width) = computed[wrapper].style.size[0] else {
                    return None;
                };
                let [_, LengthValue::Px(right), _, LengthValue::Px(left)] =
                    computed[item].style.padding
                else {
                    return None;
                };
                if css_whitespace(text)
                    || !regular_serif(&styles[item])
                    || !fits(
                        text,
                        parity::unit(width) - parity::unit(left) - parity::unit(right),
                    )
                {
                    return None;
                }
                result
                    .lines
                    .insert(item, metrics(&styles[item], LineStyle::default()).ok()?);
            }
            _ => return None,
        }
    }
    Some(result)
}

// Bounds for the pinned regular 16 px serif face. Only the line height
// enters the solver, so the bounds never stand in for glyph advances.
fn fits(text: &str, width: LayoutUnit) -> bool {
    let mut room = width;
    for byte in text.bytes() {
        let bound = match byte {
            b'A'..=b'Z' | b'm' | b'w' => 16.,
            b'a'..=b'z' | b'0'..=b'9' => 12.,
            b' ' => 8.,
            _ => return false,
        };
        room = room - parity::unit(bound);
        if room < LayoutUnit::ZERO {
            return false;
        }
    }
    true
}

// A float can grow past its minimum to fit the labels. If the repeated
// columns tile the minimum and every label fits one, even their combined
// max-content contribution cannot enlarge it (CSS Grid 2 §§7.2.3.2, 12).
fn column(grid: &BoxStyle, basis: LengthValue, calc: &CalcTable) -> Option<LayoutUnit> {
    let repeat = grid.grid_container.auto_repeat[0].as_ref()?;
    let [GridTrackSize::Length(track)] = repeat.tracks.as_slice() else {
        return None;
    };
    if grid.display != Display::Grid
        || grid.float == FloatSide::None
        || !matches!(grid.position, Position::Static | Position::Relative)
        || !grid.grid.columns.is_empty()
        || !grid_labels::fixed(&grid.grid_container.auto_tracks[1])
        || repeat.fit
        || !track.is_percentage()
        || !basis.is_nonneg_finite_px()
    {
        return None;
    }
    let basis = resolve_length(basis, None, calc).ok()?;
    let minimum = resolve_length(grid.min_size[0], basis, calc).ok()??;
    let width = resolve_length(*track, Some(minimum), calc).ok()??;
    let space = ConstraintSpace {
        percent_basis: [basis, None],
        ..Default::default()
    };
    let count =
        exact_layout_grid::auto_repeat_count(grid, 0, &QuestionKind::Layout(space), calc).ok()?;
    (width > LayoutUnit::ZERO && width.raw().checked_mul(count.try_into().ok()?)? == minimum.raw())
        .then_some(width)
}

pub(super) fn prepare(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    body: usize,
    calc: &CalcTable,
) -> Option<Formatted> {
    let grid = computed
        .iter()
        .position(|c| c.style.grid_container.auto_repeat[0].is_some())?;
    let nodes = &doc.elements;
    let parent = nodes[grid].parent?;
    let item = |i: usize| nodes[i].parent == Some(grid);
    if doc.quirks
        || doc.calls != 1
        || nodes[parent].parent != Some(body)
        || flow::only_child(doc, parent) != Some(grid)
        || !crate::compare::only_box_sizes(doc, |i, _| i == grid || item(i))
    {
        return None;
    }
    let width = column(&computed[grid].style, computed[parent].style.size[0], calc)?;
    let mut result = Formatted::default();
    for (i, cascade) in doc.cascades().enumerate() {
        if i != parent && i != grid && !item(i) {
            continue;
        }
        let node = &nodes[i];
        let style = &styles[i];
        if node.name != "div" || style.writing != Writing::default() {
            return None;
        }
        let rules = cascade.ok()?.physical(style.writing);
        if !rules.keys().all(|key| match key.as_str() {
            "background" | "background-color" | "color" => true,
            "width" => i == parent,
            "display"
            | "float"
            | "position"
            | "min-width"
            | "grid-template-columns"
            | "grid-auto-rows" => i == grid,
            _ => false,
        }) {
            return None;
        }
        if item(i) {
            let [Child::Text(text)] = node.children.as_slice() else {
                return None;
            };
            if css_whitespace(text) || !regular_serif(style) || !fits(text, width) {
                return None;
            }
            result
                .lines
                .insert(i, metrics(style, LineStyle::default()).ok()?);
        } else if node
            .children
            .iter()
            .any(|c| matches!(c, Child::Text(t) if !css_whitespace(t)))
        {
            return None;
        }
    }
    (!result.lines.is_empty()).then_some(result)
}
