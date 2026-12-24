//! Menu row positions and the `lower-menu-row-popover` note.
//! The note describes a row of a menu (`role="menu"`) whose `popovertarget`
//! names a popover that is no menu. exact3's menu rule opens it as if by the menu's own
//! invoker, so the menu closing as its row is chosen doesn't take it along: the note says
//! where it opens, and blames nothing. Only rows the source settles: literal ids, roles,
//! targets and actions (`commandfor` as well as `popovertarget`); a confirmation is the
//! platform's own.

use crate::LowerError;
use contract_syntax::{Attr, Expr, Node, Span};
use std::collections::{BTreeMap, BTreeSet};

fn has(attrs: &[Attr], name: &str) -> bool {
    attrs.iter().any(|a| a.name == name)
}

/// An attribute's value when it is a string literal (the last one written).
fn literal<'a>(attrs: &'a [Attr], name: &str) -> Option<&'a str> {
    match attrs
        .iter()
        .rev()
        .find(|a| a.name == name)
        .map(|a| &a.value)
    {
        Some(Expr::Str(s, _)) => Some(s.as_str()),
        _ => None,
    }
}

/// A popover and its immediate sections can each supply native menu rows (LLP 1021 D3).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Parent {
    Popover,
    Section,
}

impl Parent {
    /// Menu container state for this element's children, and the button context
    /// restriction (if any) inherited by its children.
    pub(crate) fn step(
        parent: Option<Self>,
        tag: &str,
        control: Option<&str>,
        button: bool,
        attrs: &[Attr],
    ) -> (Option<Self>, Option<&'static str>) {
        let next = if has(attrs, "popover") {
            Some(Self::Popover)
        } else if parent == Some(Self::Popover)
            && !button
            && literal(attrs, "role") == Some("group")
        {
            Some(Self::Section)
        } else {
            None
        };
        // A nested popover or section supplies its own rows; it is no row of its parent's.
        let menu_row = parent.is_some() && next.is_none();
        (
            next,
            crate::controls::button_context(tag, control, menu_row),
        )
    }
}

/// What a popover is, as far as its source says.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A literal `role="menu"`, or a confirmation (`alertdialog`, a `dialog`): the platform's own.
    Menu,
    /// No role, or a literal one of another kind: the rule's.
    Other,
    /// A role the source doesn't settle: no note.
    Unknown,
}

/// Each popover's literal id, and what it is.
fn popovers<'a>(nodes: &'a [Node], out: &mut BTreeMap<&'a str, Kind>) {
    for n in Node::walk(nodes) {
        let Node::Element { tag, attrs, .. } = n else {
            continue;
        };
        if let (true, Some(id)) = (
            has(attrs, "popover") || tag == "dialog",
            literal(attrs, "id"),
        ) {
            let kind = match (tag.as_str(), has(attrs, "role"), literal(attrs, "role")) {
                ("dialog", ..) | (_, _, Some("menu" | "alertdialog")) => Kind::Menu,
                (_, false, _) | (_, true, Some(_)) => Kind::Other,
                (_, true, None) => Kind::Unknown,
            };
            // Two arms that say different things leave it unsettled.
            let settled = *out.entry(id).or_insert(kind);
            if settled != kind {
                out.insert(id, Kind::Unknown);
            }
        }
    }
}

/// The literal id a button opens, as HTML resolves its invocation:
/// `commandfor` with a showing `command` before `popovertarget` without
/// `hide`; none for a hide, a value the source doesn't settle, or neither.
fn opens(attrs: &[Attr]) -> Option<&str> {
    // An empty `commandfor` names nothing, and HTML falls back to `popovertarget`.
    if has(attrs, "commandfor") && literal(attrs, "commandfor") != Some("") {
        let command = literal(attrs, "command")?.to_ascii_lowercase();
        return matches!(command.as_str(), "show-popover" | "toggle-popover")
            .then(|| literal(attrs, "commandfor"))
            .flatten();
    }
    if has(attrs, "popovertargetaction")
        && literal(attrs, "popovertargetaction")?.eq_ignore_ascii_case("hide")
    {
        return None;
    }
    literal(attrs, "popovertarget")
}

/// The notes for `nodes`, the root's view.
pub(crate) fn notes(nodes: &[Node], out: &mut Vec<LowerError>) {
    let mut ids = BTreeMap::new();
    popovers(nodes, &mut ids);
    walk(nodes, false, &ids, out);
}

fn walk(nodes: &[Node], in_menu: bool, ids: &BTreeMap<&str, Kind>, out: &mut Vec<LowerError>) {
    for n in nodes {
        match n {
            Node::Element {
                tag,
                attrs,
                children,
                ..
            } => {
                if let (true, "button", Some(target)) = (in_menu, tag.as_str(), opens(attrs)) {
                    if ids.get(target) == Some(&Kind::Other) {
                        out.push(LowerError {
                            id: "lower-menu-row-popover",
                            message: format!("note: this menu row's `{target}` opens from the menu's own invoker (the button that opened the menu, or the node its context menu opened on), not nested in the menu, so it stays open as the menu closes on choose, unless it is written inside the menu: exact3's menu rule (docs/contract-for-agents.md)"),
                            span: n.span(),
                        });
                    }
                }
                let menu =
                    in_menu || has(attrs, "popover") && literal(attrs, "role") == Some("menu");
                walk(children, menu, ids, out);
            }
            node => {
                for list in node.child_lists() {
                    walk(list, in_menu, ids, out);
                }
            }
        }
    }
}

// Inlining erases the component boundary. Qualify colliding hint ids and their
// local references together before either host sees the flattened plan.
#[derive(Default)]
pub(crate) struct HintIds {
    declared: BTreeMap<String, bool>,
    local: BTreeMap<Span, BTreeSet<String>>,
}

impl HintIds {
    pub(crate) fn scoped(
        &self,
        attr: &Attr,
        instance: u32,
        arm: Option<exact_plan::ArmsId>,
    ) -> Option<Attr> {
        let names = self.local.get(&attr.span)?;
        let Expr::Str(value, span) = &attr.value else {
            return None;
        };
        let mut words = Vec::new();
        for word in value.split_ascii_whitespace() {
            let mut id = word.to_owned();
            if names.contains(word) {
                id = format!("{word}@{instance}.{}", arm.map_or(0, |a| a.0 + 1));
                while self.declared.contains_key(&id) {
                    id.push('_');
                }
            }
            words.push(id);
        }
        Some(Attr {
            value: Expr::Str(words.join(" "), *span),
            ..attr.clone()
        })
    }
}

/// An interest target must exist whenever its invoker does. Each arm and
/// keyed row has its own set of ids, even in a shared component body.
pub(crate) fn interest(view: &[Node], ids: &mut HintIds) -> Result<Option<Span>, LowerError> {
    if !Node::walk(view)
        .any(|n| matches!(n, Node::Element { attrs, .. } if has(attrs, "interestfor")))
    {
        return Ok(None);
    }
    for node in Node::walk(view) {
        if let Node::Element { attrs, .. } = node {
            if let Some(id) = literal(attrs, "id") {
                ids.declared
                    .entry(id.into())
                    .and_modify(|duplicate| *duplicate = true)
                    .or_insert(false);
            }
        }
    }
    let mut scopes = vec![view];
    let mut first = None;
    while let Some(scope) = scopes.pop() {
        let mut pending: Vec<_> = scope.iter().collect();
        let mut targets = BTreeMap::new();
        let mut invokers = Vec::new();
        let mut references = Vec::new();
        while let Some(node) = pending.pop() {
            if matches!(
                node,
                Node::Each { .. } | Node::When { .. } | Node::Match { .. } | Node::MatchArms { .. }
            ) {
                scopes.extend(node.child_lists());
                continue;
            }
            pending.extend(node.child_lists().flatten());
            let Node::Element {
                tag,
                attrs,
                instance,
                ..
            } = node
            else {
                continue;
            };
            if let Some(id) = literal(attrs, "id") {
                let hint = match literal(attrs, "popover") {
                    Some("hint") => true,
                    Some("manual") => literal(attrs, "role") == Some("tooltip"),
                    _ => false,
                };
                targets
                    .entry((instance, id))
                    .and_modify(|unique| *unique = false)
                    .or_insert(hint);
            }
            for attr in attrs {
                if matches!(
                    attr.name.as_str(),
                    "interestfor"
                        | "id"
                        | "aria-describedby"
                        | "aria-labelledby"
                        | "aria-controls"
                        | "aria-activedescendant"
                        | "popovertarget"
                        | "commandfor"
                ) {
                    if let Expr::Str(value, _) = &attr.value {
                        references.extend(
                            value
                                .split_ascii_whitespace()
                                .map(|name| ((instance, name), attr.span)),
                        );
                    }
                }
            }
            if let Some(attr) = attrs.iter().find(|a| a.name == "interestfor") {
                invokers.push((instance, tag, attr));
            }
        }
        let mut hints = BTreeSet::new();
        for (instance, tag, attr) in invokers {
            let name = match &attr.value {
                Expr::Str(id, _) if !id.is_empty() && !id.contains(char::is_whitespace) => {
                    Some(id.as_str())
                }
                _ => None,
            };
            if !matches!(tag.as_str(), "button" | "link")
                || name.and_then(|id| targets.get(&(instance, id))) != Some(&true)
            {
                let name = name.unwrap_or("tip");
                return crate::err(
                    "lower-attr-value",
                    format!(
                        r#"Write `interestfor="{name}"` on a button or link and give one popover in the same component, branch and row `id="{name}" popover="hint"`. Use matching literal ids."#
                    ),
                    attr.span,
                );
            }
            first.get_or_insert(attr.span);
            if let Some(name) = name.filter(|id| ids.declared.get(*id) == Some(&true)) {
                hints.insert((instance, name));
            }
        }
        for (key, span) in references {
            if hints.contains(&key) {
                ids.local.entry(span).or_default().insert(key.1.to_owned());
            }
        }
    }
    Ok(first)
}
