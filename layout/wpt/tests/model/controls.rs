//! Form controls whose checked sizes are independent of native text metrics.
use super::{
    css_whitespace, grid_labels, parity, values, BTreeMap, BTreeSet, Child, Display, Document,
    FloatSide, LengthValue, Position, Resolved, VerticalAlign, WhiteSpace, Writing,
};
use crate::{document::form_control, mutations::ScriptAction};
use exact_layout::{LayoutRefusal, NodeKey, Question, SolverFactory, SolverFrame};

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
    rules: &BTreeMap<String, String>,
) -> Result<(), String> {
    let display = rules.get("display").map(String::as_str);
    let contained = name == "button" && rules.get("contain").is_some_and(|v| v == "size");
    let button = name == "button" && matches!(display, Some("flex" | "grid"));
    if button || item || contained {
        if !rules.iter().all(|(key, value)| match key.as_str() {
            "display" => button || (contained && display == Some("inline-block")),
            "contain" | "contain-intrinsic-width" | "contain-intrinsic-height" => contained,
            "min-width" | "min-height" | "max-width" | "max-height" => contained && pixel(value),
            "flex-direction" => display == Some("flex"),
            "grid-template-columns" => {
                display == Some("grid") && value.split_ascii_whitespace().all(pixel)
            }
            "row-gap" | "column-gap" => button && pixel(value),
            "width" if button && value == "fit-content" => true,
            "width" | "height" => value == "auto" || pixel(value),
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
    generated: bool,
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
        || doc.actions.iter().any(|action| match action {
            ScriptAction::Check { .. } => false,
            ScriptAction::SetStyle { prop, .. } => prop != "box-sizing",
            _ => true,
        })
    {
        return Err("form control".into());
    }
    for (id, control) in controls {
        let parent = control.parent.ok_or("form control")?;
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
        let isolated = elements[parent].children.iter().all(|child| match child {
            Child::Element(child) => *child == id,
            Child::Text(text) => css_whitespace(text),
        });
        if !isolated
            || !control.children.is_empty()
            || styles[id].hidden
            || styles[id].writing != Writing::default()
            || elements[parent].parent != Some(body)
            || container.display != Display::InlineBlock
            || container.position != Position::Static
            || container.writing != Writing::default()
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
