use super::{literal_string, native};
use exact_plan::{BindingKind, BindingsRow, EventKind, NodesRow, Plan};
use exact_schema::{NodeType, PropId};

/// Whether this Apple product needs date or time input.
pub fn date_picker(plan: &Plan, canvas: bool, all_controls: bool) -> bool {
    DatePickers::select(plan, canvas, all_controls).any()
}

#[derive(Clone, Copy, Default)]
pub(crate) struct DatePickers {
    pub day: bool,
    pub time: bool,
}

impl DatePickers {
    pub fn select(plan: &Plan, canvas: bool, all: bool) -> Self {
        Self {
            day: !canvas && (all || native(plan, "Date")),
            time: !canvas && (all || native(plan, "Time")),
        }
    }
    pub fn any(self) -> bool {
        self.day || self.time
    }
}

pub(crate) fn field_insets(plan: &Plan) -> bool {
    content_insets(plan, NodeType::TextInput)
}

pub(super) fn content_insets(plan: &Plan, kind: NodeType) -> bool {
    use exact_schema::StyleId::*;
    let padding = [PaddingTop, PaddingRight, PaddingBottom, PaddingLeft];
    bindings_for(plan, kind).any(|b| {
        super::border_width(&b)
            || (b.kind == BindingKind::Style && padding.iter().any(|edge| *edge as u16 == b.id))
    })
}

fn bindings_for(plan: &Plan, kind: NodeType) -> impl Iterator<Item = BindingsRow> + '_ {
    plan.nodes
        .iter()
        .filter(move |node| node.node_type == kind as u8)
        .flat_map(|node| node.bindings.iter())
        .map(|id| plan.binding(id))
}

fn field_property(plan: &Plan, prop: PropId, matches: impl Fn(&BindingsRow) -> bool) -> bool {
    bindings_for(plan, NodeType::TextInput)
        .any(|b| b.kind == BindingKind::Prop && b.id == prop as u16 && matches(&b))
}

pub fn textarea(plan: &Plan) -> bool {
    field_property(plan, PropId::SemanticTag, |b| {
        literal_string(plan, b.expr).is_none_or(|tag| tag.eq_ignore_ascii_case("textarea"))
    })
}

pub fn search_field(plan: &Plan) -> bool {
    field_property(plan, PropId::Type, |b| {
        let mut search = false;
        let closed = exact_core_plan::closed_words(plan, b, |ty| {
            search |= ty.eq_ignore_ascii_case("search");
        });
        search || !closed
    })
}

fn markdown_fields(plan: &Plan) -> impl Iterator<Item = exact_plan::NodesRow> + '_ {
    plan.nodes.iter().filter(|node| {
        node.node_type == NodeType::TextInput as u8
            && crate::admit::last_prop(plan, node, PropId::Markup)
                .is_some_and(|b| literal_string(plan, b.expr) != Some("none"))
    })
}

/// AppKit also styles read-only previews.
pub fn markdown_editor(plan: &Plan) -> bool {
    markdown_fields(plan).next().is_some()
}

pub(crate) fn markdown_menu(plan: &Plan) -> bool {
    use exact_plan::{EventKind, Opcode as Op, Value};
    markdown_fields(plan).any(|node| {
        let prop = |id| crate::admit::last_prop(plan, &node, id);
        let literal = |b| exact_core_plan::literal_value(plan, &b);
        let blocked = |id| prop(id).and_then(literal) == Some(Value::Bool(true));
        if blocked(PropId::Disabled) || blocked(PropId::Inert) {
            return false;
        }
        if let Some(b) = prop(PropId::Editable) {
            // Contract lowers readonly to editable = !readonly.
            let readonly = [Op::Bool as u8, 1, Op::Not as u8, Op::Return as u8];
            return literal(b) != Some(Value::Bool(false)) && plan.code_at(b.expr) != readonly;
        }
        node.handlers
            .iter()
            .any(|id| matches!(plan.handler(id).event, EventKind::Input | EventKind::Change))
    })
}

pub fn growing_textarea(plan: &Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == BindingKind::Style
            && b.id == exact_schema::StyleId::FieldSizing as u16
            && literal_string(plan, b.expr) == Some("content")
    })
}

pub(super) fn inputs(plan: &Plan) -> impl Iterator<Item = NodesRow> + '_ {
    plan.nodes
        .iter()
        .filter(|node| node.node_type == NodeType::TextInput as u8)
}

pub(crate) fn handles(plan: &Plan, node: &NodesRow, event: EventKind) -> bool {
    node.handlers
        .iter()
        .any(|id| plan.handler(id).event == event)
}

/// A field with a value and only an input handler already uses the ordinary editor.
pub(crate) fn field_policy(plan: &Plan) -> bool {
    let observes_focus =
        focus_listener(plan, EventKind::Focus) || focus_listener(plan, EventKind::Blur);
    inputs(plan).any(|node| {
        if observes_focus || node.handlers.len != 1 || !handles(plan, &node, EventKind::Input) {
            return true;
        }
        let mut has_value = false;
        for b in node.bindings.iter().map(|id| plan.binding(id)) {
            if b.kind != BindingKind::Prop {
                continue;
            }
            match PropId::from_wire(b.id) {
                Some(PropId::Value) => has_value = true,
                Some(PropId::Editable) => return true,
                Some(PropId::Type) if field_type_may_be_secure(plan, b.expr) => return true,
                _ => {}
            }
        }
        !has_value
    })
}

fn field_type_may_be_secure(plan: &Plan, expr: exact_plan::Code) -> bool {
    literal_string(plan, expr).is_none_or(|value| value.eq_ignore_ascii_case("password"))
}

pub(crate) fn secure_field_text(plan: &Plan) -> bool {
    field_property(plan, PropId::Type, |b| {
        field_type_may_be_secure(plan, b.expr)
    })
}

fn focus_listener(plan: &Plan, event: EventKind) -> bool {
    use exact_plan::EventKind::{Blur, Focus, Focusin, Focusout};
    let observer = match event {
        Focus => Focusin,
        Blur => Focusout,
        _ => return false,
    };
    super::listens(plan, observer)
}

/// The scene selects individual fields once the containing groups are mounted.
pub(crate) fn field_handles(plan: &Plan, event: EventKind) -> bool {
    let observed = focus_listener(plan, event);
    inputs(plan).any(|node| observed || handles(plan, &node, event))
}

pub(crate) fn field_submit(plan: &Plan) -> bool {
    field_handles(plan, EventKind::Submit)
}

pub(crate) fn field_completion(plan: &Plan) -> bool {
    use EventKind::{Change, Input};
    inputs(plan).any(|node| handles(plan, &node, Input) && handles(plan, &node, Change))
}
