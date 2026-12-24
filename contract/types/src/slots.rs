//! Validate named slots on the authored views. Expansion alone cannot report
//! a misspelled fill because it only visits content a placeholder requests.

use super::{Sink, TypeError};
use contract_syntax::{ast::vnext::NamedSlot, Component, File, Node, Span};
use std::collections::{BTreeSet, HashMap};

/// Check every view, including components and previews that expansion skips.
pub(super) fn check(file: &File, index: &HashMap<&str, usize>, sink: &mut Sink) {
    let renderers = if file.vnext().is_some_and(|v| !v.named_slots.is_empty()) {
        file.child_renderers()
    } else {
        let views = file
            .components
            .iter()
            .map(|c| &c.view)
            .chain(file.previews().iter().map(|p| &p.body));
        if !views
            .flat_map(|nodes| Node::walk(nodes))
            .any(|n| matches!(n, Node::Section { .. } | Node::Slot { .. }))
        {
            return;
        }
        BTreeSet::new()
    };
    for c in &file.components {
        check_nodes(&c.view, Some(c), file, index, &renderers, sink);
    }
    for p in file.previews() {
        check_nodes(&p.body, None, file, index, &renderers, sink);
    }
    check_routes(file, index, sink);
}

fn check_nodes(
    nodes: &[Node],
    owner: Option<&Component>,
    file: &File,
    index: &HashMap<&str, usize>,
    renderers: &BTreeSet<&str>,
    sink: &mut Sink,
) {
    let slots = owner.map_or(&[][..], |c| file.named_slots(&c.name));
    let mut undeclared = Vec::new();
    let mut drawn = Vec::new();
    let mut hole = false;
    // Carry the first use that discards this branch. Even a deeply nested
    // placeholder belongs to the component that wrote it.
    let mut pending: Vec<(&Node, Option<&Node>, Option<&str>)> =
        nodes.iter().rev().map(|n| (n, None, None)).collect();
    while let Some((node, parent, hidden)) = pending.pop() {
        let mut hides_children = None;
        match node {
            Node::Use {
                name,
                children,
                span,
                ..
            } => {
                if let Some(&at) = index.get(name.as_str()) {
                    let callee = &file.components[at];
                    let draws_children = renderers.contains(name.as_str());
                    check_use(
                        callee,
                        children,
                        *span,
                        file.named_slots(name),
                        draws_children,
                        sink,
                    );
                    if callee.slot && !draws_children && !slots.is_empty() {
                        hides_children = Some(callee.declared_name());
                    }
                }
            }
            Node::Slot {
                name: Some(name),
                span,
            } => {
                if !slots.iter().any(|s| s.name == *name) {
                    undeclared.push((name.as_str(), *span));
                    continue;
                }
                drawn.push(name.as_str());
                if let Some(component) = hidden {
                    sink.push(TypeError::new(
                        "type-misplaced-slot",
                        format!("`{component}` does not draw `children`. Move `@{name}` outside this use or into a named fill."),
                        *span,
                    ));
                }
            }
            Node::Hole(_) => hole = true,
            Node::Section {
                name,
                attrs,
                when,
                body,
                span,
            } => {
                match parent {
                    Some(Node::Use { .. }) => {}
                    // List sections have already been lowered except in previews.
                    Some(Node::Element { tag, .. }) if tag == "list" => {}
                    _ if body.is_empty() && when.is_none() => {
                        let message = if attrs.is_empty() && slots.iter().any(|s| s.name == *name) {
                            format!("Remove the colon after `@{name}` to draw this component's own slot")
                        } else {
                            format!("Indent content under `@{name}:` directly inside the component use or `list` it fills")
                        };
                        sink.push(TypeError::new("type-misplaced-slot", message, *span));
                        drawn.push(name.as_str());
                    }
                    _ => {
                        let conditional = matches!(parent, Some(Node::When { .. }));
                        check_misplaced(name, *span, body.is_empty(), conditional, sink);
                        if body.is_empty() {
                            drawn.push(name.as_str());
                        }
                    }
                }
            }
            _ => {}
        }
        for child in node.child_lists().flatten().rev() {
            let hidden = if matches!(child, Node::Section { .. }) {
                hidden
            } else {
                hidden.or(hides_children)
            };
            pending.push((child, Some(node), hidden));
        }
    }
    for (name, span) in undeclared {
        if sink
            .errors
            .iter()
            .any(|e| e.id == "type-misplaced-slot" && e.span == span)
        {
            continue;
        }
        let message = match owner {
            None => format!("A preview has no `@{name}` to draw. Indent content under `@{name}:` at a component use."),
            Some(c) => {
                let mut message = format!("`@{name}` belongs in a component that declares `slot {name}`");
                if c.slot {
                    message.push_str("; ");
                    message.push_str(&choices(c.declared_name(), name, slots, &mut drawn));
                }
                message
            }
        };
        sink.push(TypeError::new(
            "syntax-children-without-slot",
            message,
            span,
        ));
    }
    // A typed hole stands for a view still to be written.
    if let Some(c) = owner.filter(|_| !hole) {
        let undrawn = slots
            .iter()
            .filter(|s| !drawn.contains(&s.name.as_str()))
            .map(|s| format!("`@{}`", s.name))
            .collect::<Vec<_>>();
        if !undrawn.is_empty() {
            sink.push(TypeError::new(
                "type-undrawn-slot",
                format!(
                    "`{}` declares {} but never draws {} in its view",
                    c.declared_name(),
                    undrawn.join(", "),
                    if undrawn.len() == 1 { "it" } else { "them" }
                ),
                c.span,
            ));
        }
    }
}

/// A section anywhere but directly under a use or a `list` has no slot.
fn check_misplaced(name: &str, span: Span, empty: bool, conditional: bool, sink: &mut Sink) {
    let fix = if empty {
        format!(
            "; to draw this component's own slot on a condition, put `@{name}` alone in an `if`"
        )
    } else if conditional {
        format!("; its condition goes on it there, as in `@{name} when shown:`")
    } else {
        String::new()
    };
    sink.push(TypeError::new(
        "type-misplaced-slot",
        format!("`@{name}` must stand directly under the component's use or `list` it fills{fix}"),
        span,
    ));
}

/// The fills under one use, and the slots it must fill.
fn check_use(
    callee: &Component,
    children: &[Node],
    span: Span,
    slots: &[NamedSlot],
    draws_children: bool,
    sink: &mut Sink,
) {
    if !callee.slot {
        if Node::walk(children).any(|n| matches!(n, Node::Section { .. } | Node::Slot { .. })) {
            sink.push(TypeError::new(
                "syntax-no-slot",
                callee.no_slot_message(),
                children[0].span(),
            ));
        }
        return;
    }
    let component = callee.declared_name();
    let mut filled: Vec<&str> = children
        .iter()
        .filter_map(|n| match n {
            Node::Section { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    for node in children {
        let Node::Section {
            name, body, span, ..
        } = node
        else {
            continue;
        };
        if !slots.iter().any(|s| s.name == *name) {
            sink.push(TypeError::new(
                "type-unknown-slot",
                format!(
                    "`{component}` has no slot `@{name}`; {}",
                    choices(component, name, slots, &mut filled)
                ),
                *span,
            ));
        } else if body.iter().all(|n| matches!(n, Node::Empty(_))) {
            sink.push(TypeError::new(
                "type-misplaced-slot",
                format!("Indent content under `@{name}` to fill the slot of `{component}`"),
                *span,
            ));
        }
    }
    // A bare placeholder joins the unnamed children, even under a condition.
    for child in children {
        if let Node::Slot {
            name: Some(name),
            span,
        } = child
        {
            if !filled.contains(&name.as_str())
                && slots
                    .iter()
                    .any(|s| s.name == *name && (s.required || !draws_children))
            {
                sink.push(TypeError::new(
                    "type-misplaced-slot",
                    format!(
                        "`@{name}` fills the slot of `{component}` only with content indented under \
                         `@{name}:`; to pass this component's own slot on, that content is `@{name}`"
                    ),
                    *span,
                ));
                filled.push(name);
            }
        }
    }
    let missing = slots
        .iter()
        .filter(|s| s.required && !filled.contains(&s.name.as_str()))
        .map(|s| format!("`@{}`", s.name))
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        sink.push(TypeError::new(
            "type-missing-slot",
            format!("`{component}` needs {}", missing.join(", ")),
            span,
        ));
    }
}

/// A route draws its components with nothing indented under them but the
/// shell's screen, so none of their named slots is ever filled.
fn check_routes(file: &File, index: &HashMap<&str, usize>, sink: &mut Sink) {
    let Some(routes) = &file.routes else { return };
    for (component, span) in routes.components() {
        let (names, fixes): (Vec<_>, Vec<_>) = file
            .named_slots(component)
            .iter()
            .filter(|s| s.required)
            .map(|s| (format!("`@{}`", s.name), format!("`@{}?: view`", s.name)))
            .unzip();
        if !names.is_empty() {
            let Some(&at) = index.get(component) else {
                continue;
            };
            sink.push(TypeError::new(
                "type-missing-slot",
                format!(
                    "`{}` needs {}. Routes cannot fill named slots. Declare {}",
                    file.components[at].declared_name(),
                    names.join(", "),
                    fixes.join(", ")
                ),
                span,
            ));
        }
    }
}

/// Suggest an open slot only once. The spelling error explains why it is missing.
fn choices<'a>(
    component: &str,
    name: &str,
    slots: &'a [NamedSlot],
    filled: &mut Vec<&'a str>,
) -> String {
    if slots.is_empty() {
        return format!("`{component}` declares no named slots");
    }
    let names = slots
        .iter()
        .map(|s| format!("`@{}`", s.name))
        .collect::<Vec<_>>()
        .join(", ");
    let open = slots
        .iter()
        .map(|s| s.name.as_str())
        .filter(|s| !filled.contains(s));
    let mut message = format!("available slots: {names}");
    if let Some(n) = contract_syntax::suggestion(name, open) {
        filled.push(n);
        message.push_str(&format!("; did you mean `@{n}`?"));
    }
    message
}
