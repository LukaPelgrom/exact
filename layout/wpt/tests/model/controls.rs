//! Native control metrics and the layout contexts that can use them.
use super::{
    css_whitespace, first_line::NestedGridBox, grid_labels, parity, values, BTreeMap, BTreeSet,
    Child, Display, Document, FloatSide, LengthValue, Position, Resolved, VerticalAlign,
    WhiteSpace, Writing,
};
use crate::{
    document::{form_control, DomNode},
    mutations::ScriptAction,
};
use exact_layout::{
    AlignItems, FlexDirection, FlexWrap, LayoutRefusal, LayoutUnit, LeafMetrics, MeasureLeaf,
    NodeKey, Question, SolverFactory, SolverFrame,
};
use std::rc::Rc;

fn pixel(value: &str) -> bool {
    matches!(values::dimension(value), Some((_, "px")))
}

fn box_declaration(name: &str, value: &str) -> bool {
    match name {
        "box-sizing" | "background" | "background-color" | "color" => true,
        key if key.starts_with("border-") => true,
        key if key.starts_with("margin-") || key.starts_with("padding-") => pixel(value),
        _ => false,
    }
}

pub(super) fn declarations(
    name: &str,
    item: bool,
    parent: Option<&Resolved>,
    rules: &BTreeMap<String, String>,
    nested_grid_box: Option<NestedGridBox>,
) -> Result<(), String> {
    let display = rules.get("display").map(String::as_str);
    let select = name == "select";
    let contained = name == "button" && rules.get("contain").is_some_and(|v| v == "size");
    let button = name == "button" && matches!(display, Some("flex" | "grid"));
    let field =
        matches!(name, "input" | "textarea") && parent.is_some_and(|p| p.display == Display::Flex);
    if name == "input"
        && nested_grid_box == Some(NestedGridBox::Item)
        && parent.is_some_and(|p| p.nested_grid_box == Some(NestedGridBox::Baseline))
    {
        return Ok(());
    }
    if button || item || contained || field || select {
        if !rules.iter().all(|(key, value)| match key.as_str() {
            "display" => button || (contained && display == Some("inline-block")),
            "contain" | "contain-intrinsic-width" | "contain-intrinsic-height" => {
                contained || select
            }
            "min-width" | "min-height" | "max-width" | "max-height" => {
                (contained || field) && pixel(value)
            }
            "flex-grow" | "flex-shrink" => field,
            "position" => field && matches!(value.as_str(), "static" | "relative"),
            "flex-basis" => field && (matches!(value.as_str(), "auto" | "0%") || pixel(value)),
            "flex-direction" => display == Some("flex"),
            "grid-template-columns" => {
                display == Some("grid") && value.split_ascii_whitespace().all(pixel)
            }
            "row-gap" | "column-gap" => button && pixel(value),
            "width" if button && value == "fit-content" => true,
            "width" | "height" => !select && (value == "auto" || pixel(value)),
            "border-spacing" => false,
            _ => box_declaration(key, value),
        }) {
            return Err("form control".into());
        }
        return Ok(());
    }
    let edges = ["top", "right", "bottom", "left"].into_iter().all(|side| {
        rules.contains_key(&format!("padding-{side}"))
            && rules.contains_key(&format!("border-{side}-width"))
            && rules.contains_key(&format!("border-{side}-style"))
    });
    if edges
        && rules.contains_key("width")
        && rules.contains_key("height")
        && rules.iter().all(|(name, value)| match name.as_str() {
            "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height" => {
                value == "stretch" || pixel(value)
            }
            _ => box_declaration(name, value),
        })
    {
        Ok(())
    } else {
        Err("form control".into())
    }
}

// The pinned browser's empty menu reserves an arrow. An empty list
// box has no option width and uses four rows by default (HTML §15.5).
pub(crate) fn select_size(multiple: bool, size: u16) -> Result<[LayoutUnit; 2], String> {
    let rows = match (multiple, size) {
        (false, 0 | 1) => return Ok([16., 17.].map(parity::unit)),
        (true, 0) => 4,
        // A one-row multiple menu reserves space for a localized label.
        (true, 1) => return Err("select size".into()),
        (_, n) => n,
    };
    Ok([LayoutUnit::ZERO, parity::unit(16. * f32::from(rows))])
}

fn native_select(node: &DomNode) -> Result<[LayoutUnit; 2], String> {
    let size = node.size_or_cols().ok_or("select size")?;
    select_size(node.attrs.contains_key("multiple"), size)
}

pub(super) fn contained_select(node: &DomNode, style: &mut super::BoxStyle) -> Result<(), String> {
    let native = native_select(node)?;
    let axes = style.size_containment_mut();
    axes.inline.get_or_insert(native[0]);
    axes.block.get_or_insert(native[1]);
    Ok(())
}

pub(super) fn selects(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &mut [parity::Computed],
    leaves: &mut [Option<Rc<dyn MeasureLeaf>>],
    generated: bool,
) -> Result<BTreeSet<usize>, String> {
    match doc.actions.as_slice() {
        [] => (),
        [ScriptAction::SelectMeasurements { probe, .. }, ScriptAction::Check { .. }]
            if styles[*probe].size_containment.is_none() =>
        {
            ()
        }
        _ => return Err("select script".into()),
    }
    let body = doc
        .elements
        .iter()
        .position(|e| e.name == "body")
        .ok_or("select")?;
    if generated
        || doc.quirks
        || !doc.stable_when_logging()
        || !styles[0].unstyled
        || !styles[body].unstyled
        || !crate::compare::box_size_attributes(doc, |i, _| doc.elements[i].name == "select")
        || doc.elements[body]
            .children
            .iter()
            .any(|c| matches!(c, Child::Text(t) if !css_whitespace(t)))
    {
        return Err("select context".into());
    }
    for (i, node) in doc.elements.iter().enumerate().skip(1) {
        if i == body || super::metadata(&node.name) {
            continue;
        }
        if node.name != "select"
            || node.parent != Some(body)
            || !node.children.is_empty()
            || styles[i].writing != Writing::default()
            || styles[i].hidden
        {
            return Err("select context".into());
        }
        if styles[i].size_containment.is_some() {
            contained_select(node, &mut computed[i].style)?;
        } else {
            leaves[i] = Some(Rc::new(LeafMetrics::fixed(native_select(node)?)));
        }
    }
    Ok(BTreeSet::from([body]))
}

pub(crate) fn field_metrics(node: &DomNode) -> Result<LeafMetrics, String> {
    let input = node.name == "input";
    let count = node.size_or_cols().ok_or("field size")?;
    let columns = f32::from(if count == 0 { 20 } else { count });
    // The pinned input reserves 5 px beyond its average character widths.
    // The textarea rounds the whole run up before reserving its scrollbar.
    let size = if input {
        [7. * columns + 5., 15.]
    } else {
        const ADVANCE: f32 = 13.33 * 1233. / 2048.;
        [(columns * ADVANCE).ceil() + 16., 30.]
    };
    Ok(LeafMetrics::fixed(size.map(parity::unit)))
}

fn button_items(
    doc: &Document<'_>,
    computed: &[parity::Computed],
    button: usize,
    labels: &mut BTreeSet<usize>,
) -> Result<(), String> {
    let style = &computed[button].style;
    // With row auto-placement and no explicit placements or spans, every
    // item stays in a fixed column even if its label needs another line.
    let fixed_columns = style.display == Display::Grid && grid_labels::fixed(&style.grid.columns);
    for child in &doc.elements[button].children {
        let id = match child {
            Child::Text(t) if css_whitespace(t) => continue,
            Child::Text(_) => return Err("form control".into()),
            Child::Element(id) => *id,
        };
        let item = &doc.elements[id];
        if !matches!(item.name.as_str(), "div" | "span")
            || computed[id].style.writing != Writing::default()
            || item.children.iter().any(|c| matches!(c, Child::Element(_)))
        {
            return Err("form control".into());
        }
        if item
            .children
            .iter()
            .any(|c| matches!(c, Child::Text(t) if !css_whitespace(t)))
        {
            if !fixed_columns {
                return Err("form control".into());
            }
            labels.insert(id);
        }
    }
    Ok(())
}

/// Return the text-only items whose native font cannot affect a checked width.
pub(super) fn prepare(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &mut [parity::Computed],
    leaves: &mut [Option<Rc<dyn MeasureLeaf>>],
    generated: bool,
    grid_fields: &BTreeSet<usize>,
) -> Result<BTreeSet<usize>, String> {
    let mut labels = BTreeSet::new();
    let elements = &doc.elements;
    let mut controls = elements
        .iter()
        .enumerate()
        .filter(|(id, e)| form_control(&e.name) && styles[*id].size_containment.is_none())
        .peekable();
    if controls.peek().is_none() {
        return Ok(labels);
    }
    let body = elements
        .iter()
        .position(|e| e.name == "body")
        .ok_or("form control")?;
    let local = crate::compare::only_local_geometry(doc, |id| id > body, |_| false);
    if generated
        || !local
        || !doc.stable_when_logging()
        || !styles[0].unstyled
        || !styles[body].unstyled
    {
        return Err("form control".into());
    }
    let box_sizing_only = doc.actions.iter().all(|action| match action {
        ScriptAction::Check { .. } => true,
        ScriptAction::SetStyle { prop, .. } => prop == "box-sizing",
        _ => false,
    });
    for (id, control) in controls {
        let parent = control.parent.ok_or("form control")?;
        if grid_fields.contains(&id) {
            leaves[id] = Some(Rc::new(field_metrics(control)?));
            continue;
        }
        if control.name == "button" && matches!(styles[id].display, Display::Flex | Display::Grid) {
            if parent != body || !doc.actions.is_empty() || styles[id].writing != Writing::default()
            {
                return Err("form control".into());
            }
            button_items(doc, computed, id, &mut labels)?;
            exact_layout_block::configure_button_content(&mut computed[id].style)?;
            continue;
        }
        let container = &computed[parent].style;
        if !control.children.is_empty()
            || styles[id].hidden
            || styles[id].writing != Writing::default()
            || elements[parent].parent != Some(body)
            || container.writing != Writing::default()
            || container.position != Position::Static
        {
            return Err("form control".into());
        }
        if matches!(control.name.as_str(), "input" | "textarea")
            && container.display == Display::Flex
        {
            match doc.actions.as_slice() {
                [] => (),
                [ScriptAction::ForceLayout, ScriptAction::SetInputValue(i), ScriptAction::Check { .. }]
                    if *i == id =>
                {
                    ()
                }
                _ => return Err("form control".into()),
            }
            if doc.quirks
                || !container.size[0].is_nonneg_finite_px()
                || !matches!(
                    container.flex_direction,
                    FlexDirection::Row | FlexDirection::RowReverse
                )
                || container.flex_wrap != FlexWrap::Nowrap
                || matches!(
                    container.align_items,
                    AlignItems::Baseline | AlignItems::LastBaseline
                )
            {
                return Err("form control".into());
            }
            leaves[id] = Some(Rc::new(field_metrics(control)?));
            continue;
        }
        let isolated = elements[parent].children.iter().all(|child| match child {
            Child::Element(child) => *child == id,
            Child::Text(text) => css_whitespace(text),
        });
        if !isolated
            || !box_sizing_only
            || control.attrs.contains_key("size")
            || control.attrs.contains_key("cols")
            || container.display != Display::InlineBlock
            || container.float != FloatSide::None
            || container.is_scroll_container()
            || computed[parent].text.white_space != WhiteSpace::Normal
            || styles[parent].vertical_align != VerticalAlign::Top
            || !container
                .size
                .into_iter()
                .all(LengthValue::is_nonneg_finite_px)
            || container.min_size != [LengthValue::Auto; 2]
            || container.max_size != [LengthValue::Auto; 2]
        {
            return Err("form control".into());
        }
    }
    let grid_button = |i: usize| elements[i].name == "button" && styles[i].display == Display::Grid;
    if !labels.is_empty()
        && !crate::compare::only_subtree_geometry(
            doc,
            |i, axis| axis == 0 && (grid_button(i) || elements[i].parent.is_some_and(grid_button)),
            |_| false,
        )
    {
        return Err("form control".into());
    }
    Ok(labels)
}

pub(super) fn validate_box_sizing_edits(
    doc: &Document<'_>,
    styles: &[Resolved],
) -> Result<(), String> {
    // The harness appends an in-flow log during the first check. It can
    // grow the body and any box that uses the body as its containing block.
    if doc
        .actions
        .iter()
        .any(|action| matches!(action, ScriptAction::SetStyle { prop, .. } if prop == "box-sizing"))
    {
        let body = doc
            .elements
            .iter()
            .position(|e| e.name == "body")
            .ok_or("script")?;
        if !styles[0].unstyled
            || !styles[body].unstyled
            || !crate::compare::only_subtree_geometry(doc, |i, _| i > body, |_| false)
        {
            return Err("script".into());
        }
    }
    Ok(())
}

pub(super) fn frame(
    buttons: &BTreeMap<NodeKey, bool>,
    question: &Question,
    factory: SolverFactory,
) -> Option<Result<Box<dyn SolverFrame>, LayoutRefusal>> {
    let node = question.node;
    let fits = *buttons.get(&node)?;
    Some(Ok(Box::new(exact_layout_block::ButtonFrame::new(
        &question.kind,
        fits,
        move |kind| factory(node, kind),
    ))))
}
