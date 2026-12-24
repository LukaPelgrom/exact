//! Declarative `routes` outlet expansion and visit-owned route resource helpers
//! (LLP 1209 D2, LLP 1212 D2).

use crate::ast::{
    Attr, BinOp, Expr, File, IdCarrier, Node, Placeholder, RouteDecl, RoutesDecl, TemplatePart,
    TypeExpr, UnOp,
};
use crate::Span;
use std::collections::BTreeSet;

/// Internal route entry loop variable synthesized by declarative `outlet` expansion.
pub const ROUTE_ENTRY_VAR: &str = "@e";
/// Internal tab loop variable synthesized by declarative `outlet` expansion.
pub const ROUTE_TAB_VAR: &str = "@t";
/// Internal root bool slot synthesized when any route guard depends on a root resource
/// (`LLP 1212.001` D2).
pub const ROUTE_HOLD_SLOT: &str = "@route_hold";

/// Routes for which lowering supplies the root and visit navigation keys.
pub fn declared_router(file: &File) -> Option<&RoutesDecl> {
    let routes = file.routes.as_ref()?;
    let declared = routes
        .fields
        .iter()
        .any(|f| f.name == "shell" || (f.name == "back" && matches!(f.value, Expr::Str(..))))
        || routes.rows.iter().any(|row| {
            row.component.is_some()
                || row.presentation.is_some()
                || row.fields.iter().any(|f| f.name == "scroll")
        });
    declared.then_some(routes)
}

/// A stack walk over the router or one of its tabs.
pub fn is_stack_list(list: &Expr, slot: &str) -> bool {
    match list {
        Expr::Call(f, args, _) => {
            f == "stack" && matches!(args.as_slice(), [Expr::Ident(name, _)] if name == slot)
        }
        Expr::Member(_, field, _) => field == "stack",
        _ => false,
    }
}

/// Collect every identifier referenced by `expr` (excluding shadowed arrow/match/let bindings).
pub fn collect_expr_idents(expr: &Expr, bound: &mut BTreeSet<String>, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Ident(name, _) => {
            if !bound.contains(name) {
                out.insert(name.clone());
            }
        }
        Expr::Number(..) | Expr::Str(..) | Expr::Bool(..) | Expr::None(_) | Expr::Hole(_) => {}
        Expr::Template(parts, _) => {
            for p in parts {
                if let TemplatePart::Expr(e) = p {
                    collect_expr_idents(e, bound, out);
                }
            }
        }
        Expr::List(items, _) => {
            for item in items {
                collect_expr_idents(item, bound, out);
            }
        }
        Expr::Typed(inner, _, _)
        | Expr::Some(inner, _)
        | Expr::Unary(_, inner, _)
        | Expr::Member(inner, _, _)
        | Expr::NamedArg(_, inner, _)
        | Expr::OutcomeIs { subject: inner, .. }
        | Expr::ParseId { expr: inner, .. } => {
            collect_expr_idents(inner, bound, out);
        }
        Expr::Binary(_, l, r, _) => {
            collect_expr_idents(l, bound, out);
            collect_expr_idents(r, bound, out);
        }
        Expr::Ternary(c, t, e, _) => {
            collect_expr_idents(c, bound, out);
            collect_expr_idents(t, bound, out);
            collect_expr_idents(e, bound, out);
        }
        Expr::Call(_, args, _) | Expr::EnumVariant { args, .. } => {
            for a in args {
                collect_expr_idents(a, bound, out);
            }
        }
        Expr::RecordUpdate { base, fields, .. } => {
            collect_expr_idents(base, bound, out);
            for a in fields {
                collect_expr_idents(a, bound, out);
            }
        }
        Expr::Let {
            name, value, body, ..
        } => {
            collect_expr_idents(value, bound, out);
            let inserted = bound.insert(name.clone());
            collect_expr_idents(body, bound, out);
            if inserted {
                bound.remove(name);
            }
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => {
            collect_expr_idents(subject, bound, out);
            let inserted = bound.insert(var.clone());
            collect_expr_idents(some, bound, out);
            if inserted {
                bound.remove(var);
            }
            collect_expr_idents(none, bound, out);
        }
        Expr::EnumMatch {
            subject,
            outcome,
            arms,
            ..
        } => {
            collect_expr_idents(subject, bound, out);
            if let Some(o) = outcome {
                if let Some(g) = &o.gate {
                    collect_expr_idents(g, bound, out);
                }
            }
            for arm in arms {
                let mut added = Vec::new();
                for b in arm.pattern.bindings() {
                    if bound.insert(b.clone()) {
                        added.push(b.clone());
                    }
                }
                collect_expr_idents(&arm.body, bound, out);
                for b in added {
                    bound.remove(&b);
                }
            }
        }
        Expr::Arrow { params, body, .. } => {
            let mut added = Vec::new();
            for p in params {
                if bound.insert(p.clone()) {
                    added.push(p.clone());
                }
            }
            collect_expr_idents(body, bound, out);
            for p in added {
                bound.remove(&p);
            }
        }
    }
}

/// Transitive root resource names (`file.components[0].resources`) referenced by
/// a route guard expression `cond` directly or through root `derive`s (`LLP 1212.001` D2).
pub fn guard_root_resources(file: &File, cond: &Expr) -> Vec<String> {
    let Some(root) = file.components.first() else {
        return Vec::new();
    };
    if root.resources.is_empty() {
        return Vec::new();
    }
    let resource_names: BTreeSet<&str> = root.resources.iter().map(|r| r.name.as_str()).collect();
    let mut visited_derives: BTreeSet<String> = BTreeSet::new();
    let mut found: BTreeSet<String> = BTreeSet::new();
    let mut work: Vec<String> = {
        let mut bound = BTreeSet::new();
        let mut idents = BTreeSet::new();
        collect_expr_idents(cond, &mut bound, &mut idents);
        idents.into_iter().collect()
    };
    while let Some(ident) = work.pop() {
        if resource_names.contains(ident.as_str()) {
            found.insert(ident);
            continue;
        }
        if visited_derives.insert(ident.clone()) {
            if let Some(d) = root.derives.iter().find(|d| d.name == ident) {
                let mut bound = BTreeSet::new();
                let mut idents = BTreeSet::new();
                collect_expr_idents(&d.expr, &mut bound, &mut idents);
                work.extend(idents);
            }
        }
    }
    found.into_iter().collect()
}

/// Whether `file` declares any resource-backed route guard (`R(guard) != empty`, `LLP 1212.001` D2).
pub fn has_settled_route_guards(file: &File) -> bool {
    let Some(routes) = &file.routes else {
        return false;
    };
    routes.rows.iter().any(|row| {
        row.guard
            .as_ref()
            .is_some_and(|g| !guard_root_resources(file, &g.condition).is_empty())
    })
}

fn not_route_hold(span: Span) -> Expr {
    Expr::Unary(
        UnOp::Not,
        Box::new(Expr::Ident(ROUTE_HOLD_SLOT.into(), span)),
        span,
    )
}

/// Expand every `outlet` node in `view` using `file.routes`, returning `Some(view)`
/// when at least one `outlet` was expanded.
pub fn expand_outlets(file: &File, view: &[Node]) -> Option<Vec<Node>> {
    let routes = file.routes.as_ref()?;
    if !has_outlet(view) {
        return None;
    }
    let mut out = view.to_vec();
    rewrite_nodes(&mut out, file, routes).then_some(out)
}

fn has_outlet(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| match n {
        Node::Element { tag, children, .. } => tag == "outlet" || has_outlet(children),
        node => node.child_lists().into_iter().any(has_outlet),
    })
}

fn rewrite_nodes(nodes: &mut Vec<Node>, file: &File, routes: &RoutesDecl) -> bool {
    let mut changed = false;
    let mut i = 0;
    while i < nodes.len() {
        if let Node::Element { tag, span, .. } = &nodes[i] {
            if tag == "outlet" {
                let replacement = build_outlet(file, routes, *span);
                let len = replacement.len();
                nodes.splice(i..=i, replacement);
                i += len;
                changed = true;
                continue;
            }
        }
        match &mut nodes[i] {
            Node::Element { children, .. } | Node::Use { children, .. } => {
                changed |= rewrite_nodes(children, file, routes);
            }
            Node::When {
                then, otherwise, ..
            } => {
                changed |= rewrite_nodes(then, file, routes);
                changed |= rewrite_nodes(otherwise, file, routes);
            }
            Node::Each { body, .. } => {
                changed |= rewrite_nodes(body, file, routes);
            }
            Node::Match {
                some: (_, some_body),
                none,
                ..
            } => {
                changed |= rewrite_nodes(some_body, file, routes);
                changed |= rewrite_nodes(none, file, routes);
            }
            Node::MatchArms { arms, .. } => {
                for arm in arms {
                    changed |= rewrite_nodes(&mut arm.body, file, routes);
                }
            }
            Node::Let { body, .. } | Node::WithStyle { body, .. } | Node::Section { body, .. } => {
                changed |= rewrite_nodes(body, file, routes);
            }
            Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {}
        }
        i += 1;
    }
    changed
}

fn stack_key_expr(_file: &File, _routes: &RoutesDecl, span: Span) -> Expr {
    // @ref LLP 1209 D1/D2 — `replace` natively mints a fresh `VisitId` (`@e.id`)
    // when route, path parameter, or identity query changes, so `@e.id` alone is
    // the single screen-owner key with zero param-concatenation workaround.
    Expr::Member(
        Box::new(Expr::Ident(ROUTE_ENTRY_VAR.into(), span)),
        "id".into(),
        span,
    )
}

fn build_outlet(file: &File, routes: &RoutesDecl, span: Span) -> Vec<Node> {
    let inner = build_outlet_inner(file, routes, span);
    if let Some(shell) = routes.fields.iter().find(|f| f.name == "shell") {
        if let Expr::Ident(shell_name, _) = &shell.value {
            return vec![Node::Use {
                name: shell_name.clone(),
                args: Vec::new(),
                children: inner,
                span,
            }];
        }
    }
    inner
}

fn build_split_empty_nodes(
    routes: &RoutesDecl,
    tabbed: bool,
    settled_guards: bool,
    span: Span,
) -> Vec<Node> {
    let mut out = Vec::new();
    for row in &routes.rows {
        if !row.split {
            continue;
        }
        let Some(comp_name) = row.fields.iter().find_map(|f| {
            (f.name == "empty")
                .then(|| match &f.value {
                    Expr::Ident(name, _) => Some(name.clone()),
                    _ => None,
                })
                .flatten()
        }) else {
            continue;
        };
        let top_is_row = Expr::Binary(
            BinOp::Eq,
            Box::new(Expr::Member(
                Box::new(Expr::Call(
                    "top".into(),
                    vec![Expr::Ident(routes.slot.clone(), span)],
                    span,
                )),
                "name".into(),
                span,
            )),
            Box::new(Expr::Str(row.name.clone(), span)),
            span,
        );
        let cond = if tabbed {
            Expr::Binary(
                BinOp::And,
                Box::new(compare_tab(BinOp::Eq, routes, span)),
                Box::new(top_is_row),
                span,
            )
        } else {
            top_is_row
        };
        let cond = if settled_guards {
            Expr::Binary(
                BinOp::And,
                Box::new(cond),
                Box::new(not_route_hold(span)),
                span,
            )
        } else {
            cond
        };
        let placeholder = Node::Element {
            tag: "column".into(),
            positional: Vec::new(),
            attrs: vec![
                Attr {
                    name: "navigationSplit".into(),
                    value: Expr::Str("placeholder".into(), span),
                    span,
                    written: false,
                },
                Attr {
                    name: "position".into(),
                    value: Expr::Str("absolute".into(), span),
                    span,
                    written: false,
                },
                Attr {
                    name: "inset".into(),
                    value: Expr::Number(0.0, span),
                    span,
                    written: false,
                },
                Attr {
                    name: "display".into(),
                    value: Expr::Str("none".into(), span),
                    span,
                    written: false,
                },
            ],
            children: vec![Node::Use {
                name: comp_name,
                args: Vec::new(),
                children: Vec::new(),
                span,
            }],
            span,
            instance: 0,
        };
        out.push(Node::When {
            tag: 0,
            cond,
            then: vec![placeholder],
            otherwise: Vec::new(),
            span,
        });
    }
    out
}

fn pending_component_name(fields: &[Attr]) -> Option<String> {
    fields.iter().find_map(|f| {
        (f.name == "pending")
            .then(|| match &f.value {
                Expr::Ident(name, _) => Some(name.clone()),
                _ => None,
            })
            .flatten()
    })
}

fn build_pending_outlet_node(routes: &RoutesDecl, span: Span) -> Node {
    let default_comp = pending_component_name(&routes.fields);
    let route_overrides: Vec<(&str, String)> = routes
        .rows
        .iter()
        .filter_map(|r| pending_component_name(&r.fields).map(|c| (r.name.as_str(), c)))
        .collect();
    let wrap = |comp: Option<String>| -> Vec<Node> {
        let children = match comp {
            Some(name) => vec![Node::Use {
                name,
                args: Vec::new(),
                children: Vec::new(),
                span,
            }],
            None => Vec::new(),
        };
        vec![Node::Element {
            tag: "column".into(),
            positional: Vec::new(),
            attrs: vec![
                Attr {
                    name: "position".into(),
                    value: Expr::Str("absolute".into(), span),
                    span,
                    written: false,
                },
                Attr {
                    name: "inset".into(),
                    value: Expr::Number(0.0, span),
                    span,
                    written: false,
                },
            ],
            children,
            span,
            instance: 0,
        }]
    };
    let then_body = if route_overrides.is_empty() {
        wrap(default_comp)
    } else {
        let mut fallback = wrap(default_comp);
        for (rname, comp) in route_overrides.into_iter().rev() {
            let cond = Expr::Binary(
                BinOp::Eq,
                Box::new(Expr::Member(
                    Box::new(Expr::Call(
                        "top".into(),
                        vec![Expr::Ident(routes.slot.clone(), span)],
                        span,
                    )),
                    "name".into(),
                    span,
                )),
                Box::new(Expr::Str(rname.into(), span)),
                span,
            );
            fallback = vec![Node::When {
                tag: 0,
                cond,
                then: wrap(Some(comp)),
                otherwise: fallback,
                span,
            }];
        }
        fallback
    };
    Node::When {
        tag: 0,
        cond: Expr::Ident(ROUTE_HOLD_SLOT.into(), span),
        then: then_body,
        otherwise: Vec::new(),
        span,
    }
}

/// Compare a panel's tab with the selected one.
fn compare_tab(op: BinOp, routes: &RoutesDecl, span: Span) -> Expr {
    let member = |of: &str, name: &str| {
        Box::new(Expr::Member(
            Box::new(Expr::Ident(of.into(), span)),
            name.into(),
            span,
        ))
    };
    let tab = member(ROUTE_TAB_VAR, "name");
    Expr::Binary(op, tab, member(&routes.slot, "tab"), span)
}

fn build_outlet_inner(file: &File, routes: &RoutesDecl, span: Span) -> Vec<Node> {
    let tabbed = routes.rows.iter().any(|r| r.tab);
    let settled_guards = has_settled_route_guards(file);
    let arms = build_route_arms(file, routes, settled_guards);
    let key = stack_key_expr(file, routes, span);
    let empty_nodes = build_split_empty_nodes(routes, tabbed, settled_guards, span);
    let mut result = if tabbed {
        let panel_id = Expr::Template(
            vec![
                TemplatePart::Text("panel-".into()),
                TemplatePart::Expr(Expr::Member(
                    Box::new(Expr::Ident(ROUTE_TAB_VAR.into(), span)),
                    "name".into(),
                    span,
                )),
            ],
            span,
        );
        let stack_each = Node::Each {
            tag: 0,
            var: ROUTE_ENTRY_VAR.into(),
            index: None,
            list: Expr::Member(
                Box::new(Expr::Ident(ROUTE_TAB_VAR.into(), span)),
                "stack".into(),
                span,
            ),
            key,
            body: arms,
            span,
        };
        let mut attrs = vec![
            Attr {
                name: "role".into(),
                value: Expr::Str("tabpanel".into(), span),
                span,
                written: false,
            },
            Attr {
                name: "id".into(),
                value: panel_id,
                span,
                written: false,
            },
            Attr {
                name: "position".into(),
                value: Expr::Str("absolute".into(), span),
                span,
                written: false,
            },
            Attr {
                name: "inset".into(),
                value: Expr::Number(0.0, span),
                span,
                written: false,
            },
        ];
        if !empty_nodes.is_empty() {
            // An empty detail is no visit, so the panel cannot take its
            // inertness from its visits.
            attrs.push(Attr {
                name: "inert".into(),
                value: compare_tab(BinOp::Ne, routes, span),
                span,
                written: false,
            });
        }
        let mut panel_children = Vec::with_capacity(1 + empty_nodes.len());
        panel_children.push(stack_each);
        panel_children.extend(empty_nodes);
        let panel = Node::Element {
            tag: "column".into(),
            positional: Vec::new(),
            attrs,
            children: panel_children,
            span,
            instance: 0,
        };
        vec![Node::Each {
            tag: 0,
            var: ROUTE_TAB_VAR.into(),
            index: None,
            list: Expr::Member(
                Box::new(Expr::Ident(routes.slot.clone(), span)),
                "tabs".into(),
                span,
            ),
            key: Expr::Member(
                Box::new(Expr::Ident(ROUTE_TAB_VAR.into(), span)),
                "name".into(),
                span,
            ),
            body: vec![panel],
            span,
        }]
    } else {
        let mut nodes = Vec::with_capacity(1 + empty_nodes.len());
        nodes.push(Node::Each {
            tag: 0,
            var: ROUTE_ENTRY_VAR.into(),
            index: None,
            list: Expr::Call(
                "stack".into(),
                vec![Expr::Ident(routes.slot.clone(), span)],
                span,
            ),
            key,
            body: arms,
            span,
        });
        nodes.extend(empty_nodes);
        nodes
    };
    if settled_guards {
        result.push(build_pending_outlet_node(routes, span));
    }
    result
}

fn build_route_arms(file: &File, routes: &RoutesDecl, settled_guards: bool) -> Vec<Node> {
    let mut arms = Vec::new();
    for row in &routes.rows {
        let Some(comp_name) = &row.component else {
            continue;
        };
        let span = row.span;
        let args = route_component_args(file, row, comp_name);
        let base_cond = Expr::Binary(
            BinOp::Eq,
            Box::new(Expr::Member(
                Box::new(Expr::Ident(ROUTE_ENTRY_VAR.into(), span)),
                "name".into(),
                span,
            )),
            Box::new(Expr::Str(row.name.clone(), span)),
            span,
        );
        let cond = if settled_guards {
            Expr::Binary(
                BinOp::And,
                Box::new(base_cond),
                Box::new(not_route_hold(span)),
                span,
            )
        } else {
            base_cond
        };
        arms.push(Node::When {
            tag: 0,
            cond,
            then: vec![Node::Use {
                name: comp_name.clone(),
                args,
                children: Vec::new(),
                span,
            }],
            otherwise: Vec::new(),
            span,
        });
    }
    arms
}

fn decode_typed_route_value(
    raw: Expr,
    param: crate::RouteParam<'_>,
    prop_ty: Option<&TypeExpr>,
    span: Span,
) -> Expr {
    use crate::RouteParamKindAst;
    let carrier = match prop_ty {
        Some(TypeExpr::Named(name, _)) => name.as_str(),
        Some(TypeExpr::Id(_, IdCarrier::Number, _)) => "number",
        Some(TypeExpr::Id(_, IdCarrier::String, _)) => "string",
        _ => return raw,
    };
    let default_value = param.default_value;
    match (param.kind, carrier) {
        (RouteParamKindAst::SafeUint | RouteParamKindAst::SafeInt, "number") => {
            let fallback: f64 = default_value
                .and_then(|d| d.parse::<f64>().ok())
                .unwrap_or(0.0);
            let parsed = Expr::Call("parseNumber".into(), vec![raw], span);
            Expr::Match {
                subject: Box::new(parsed),
                var: "@n".into(),
                some: Box::new(Expr::Ident("@n".into(), span)),
                none: Box::new(Expr::Number(fallback, span)),
                span,
            }
        }
        (RouteParamKindAst::Bool, "bool") => {
            if default_value == Some("true") {
                Expr::Binary(
                    BinOp::Ne,
                    Box::new(raw),
                    Box::new(Expr::Str("false".into(), span)),
                    span,
                )
            } else {
                Expr::Binary(
                    BinOp::Eq,
                    Box::new(raw),
                    Box::new(Expr::Str("true".into(), span)),
                    span,
                )
            }
        }
        (_, "string") => {
            if let Some(def) = default_value.filter(|s| !s.is_empty()) {
                let is_empty = Expr::Call("isEmpty".into(), vec![raw.clone()], span);
                return Expr::Ternary(
                    Box::new(is_empty),
                    Box::new(Expr::Str(def.to_owned(), span)),
                    Box::new(raw),
                    span,
                );
            }
            raw
        }
        _ => raw,
    }
}

fn route_component_args(file: &File, row: &RouteDecl, comp_name: &str) -> Vec<Attr> {
    let span = row.span;
    let Some(comp) = file.components.iter().find(|c| c.name == comp_name) else {
        return Vec::new();
    };
    let entry = || Expr::Ident(ROUTE_ENTRY_VAR.into(), span);
    let field = |name: &str| Expr::Member(Box::new(entry()), name.into(), span);
    let mut args = Vec::new();
    for prop in &comp.props {
        let value = if let Some(param) = row.param(&prop.name) {
            let raw = if param.is_query {
                Expr::Call(
                    "searchParam".into(),
                    vec![entry(), Expr::Str(prop.name.clone(), span)],
                    span,
                )
            } else {
                Expr::Member(Box::new(field("params")), prop.name.clone(), span)
            };
            decode_typed_route_value(raw, param, prop.ty.as_ref(), span)
        } else {
            match prop.name.as_str() {
                "url" => field("url"),
                "entry" => entry(),
                "visitId" => Expr::Template(vec![TemplatePart::Expr(field("id"))], span),
                _ => continue,
            }
        };
        // Apply the ID type only after decoding the carrier and its default.
        let value = match &prop.ty {
            Some(TypeExpr::Id(entity, carrier, _)) => Expr::ParseId {
                entity: entity.clone(),
                carrier: *carrier,
                expr: Box::new(value),
                span,
            },
            _ => value,
        };
        args.push(Attr {
            name: prop.name.clone(),
            value,
            span,
            written: false,
        });
    }
    args
}

/// A keyed pane can request a split, sheet or inspector (LLP 1263.002 D1, LLP 1263.001 D1).
/// Resolve it before checking route depth, child presentations and width bounds.
pub(crate) fn normalize_stack_splits(file: &mut File) {
    let (Some(routes), Some(root)) = (&mut file.routes, file.components.first_mut()) else {
        return;
    };
    let [Node::Element {
        tag,
        attrs,
        children,
        ..
    }] = root.view.as_mut_slice()
    else {
        return;
    };
    if !attrs.iter().any(|a| a.name == "navigationKey") {
        return;
    }
    let allow_split = tag == "main" && attrs.iter().any(|a| a.name == "navigationBack");
    normalize_stacks(routes, children, None, allow_split);
    if routes.rows.iter().any(|r| r.tab) {
        normalize_tab_panels(routes, children, None);
    }
}

// Only a tab from this router can supply a panel's stack. Stop at a
// keyed screen so its local tabs cannot declare a route presentation.
fn normalize_tab_panels(routes: &mut RoutesDecl, nodes: &mut [Node], tab: Option<&str>) {
    for node in nodes {
        match node {
            Node::Each {
                var, list, body, ..
            } if member_of(list, &routes.slot, "tabs") => {
                normalize_tab_panels(routes, body, Some(var));
            }
            Node::Element { attrs, .. } if attrs.iter().any(|a| a.name == "navigationKey") => {}
            Node::Element {
                attrs, children, ..
            } if tab.is_some()
                && attrs.iter().any(|a| {
                    a.name == "role" && matches!(&a.value, Expr::Str(s, _) if s == "tabpanel")
                }) =>
            {
                normalize_stacks(routes, children, tab, false)
            }
            Node::Use { .. } => {}
            _ => {
                for (children, binds) in node.scoped_child_lists_mut() {
                    if !binds.contains(&routes.slot) && !tab.is_some_and(|t| binds.contains(t)) {
                        normalize_tab_panels(routes, children, tab);
                    }
                }
            }
        }
    }
}

fn normalize_stacks(
    routes: &mut RoutesDecl,
    nodes: &mut [Node],
    tab: Option<&str>,
    allow_split: bool,
) {
    for node in nodes {
        let Node::Each {
            var,
            list,
            key,
            body,
            ..
        } = node
        else {
            continue;
        };
        let stack = match tab {
            Some(tab) => member_of(list, tab, "stack"),
            None => matches!(list, Expr::Call(..)) && is_stack_list(list, &routes.slot),
        };
        if stack && member_of(key, var, "id") {
            normalize_arms(routes, var, body, allow_split);
        }
    }
}

fn normalize_arms(routes: &mut RoutesDecl, var: &str, body: &mut [Node], allow_split: bool) {
    for arm in body {
        let mut branch = Some(arm);
        while let Some(Node::When {
            cond,
            then,
            otherwise,
            ..
        }) = branch
        {
            // Each `elif` is the sole node of the preceding else arm.
            branch = match otherwise.as_mut_slice() {
                [next] => Some(next),
                _ => None,
            };
            let Some((name, entry)) = entry_route(cond) else {
                continue;
            };
            if entry != var {
                continue;
            }
            let Some(route) = routes.rows.iter_mut().find(|r| r.name == name) else {
                continue;
            };
            if route.parent.is_none() {
                if !allow_split {
                    continue;
                }
                if let [Node::Element { attrs, .. }] = then.as_mut_slice() {
                    if let Some(index) = keyed_split(attrs, var) {
                        route.split = true;
                        attrs.remove(index);
                    }
                }
                continue;
            }
            // An item lookup can wrap the pane in a keyed loop. It may not
            // shadow the entry that supplies the pane's navigation key.
            let pane = match then.as_mut_slice() {
                [Node::Each {
                    var: local,
                    index,
                    body,
                    ..
                }] if local != var && index.as_deref() != Some(var) => body.as_mut_slice(),
                nodes => nodes,
            };
            let [Node::Element { attrs, .. }] = pane else {
                continue;
            };
            if !matches!(route.presentation.as_deref(), None | Some("modal"))
                || !attrs.iter().any(|a| {
                    a.name == "navigationPresentation"
                        && matches!(&a.value, Expr::Str(v, _) if v == "modal")
                })
                || !keyed_pane(attrs, var)
            {
                continue;
            }
            if let Some(index) = attrs.iter().position(|a| a.name == "navigationInspector") {
                if matches!(attrs[index].value, Expr::Bool(true, _)) {
                    route.presentation = Some("inspector".into());
                    attrs.remove(index);
                }
            } else if route.presentation.is_none() {
                route.presentation = Some("modal".into());
            }
        }
    }
}

fn member_of(expr: &Expr, object: &str, name: &str) -> bool {
    matches!(expr, Expr::Member(base, field, _) if field == name
        && matches!(base.as_ref(), Expr::Ident(var, _) if var == object))
}

fn keyed_split(attrs: &[Attr], entry: &str) -> Option<usize> {
    let mut splits = attrs
        .iter()
        .enumerate()
        .filter(|(_, a)| a.name == "navigationSplit");
    let (index, attr) = splits.next()?;
    if !matches!(&attr.value, Expr::Str(s, _) if s == "split") || splits.next().is_some() {
        return None;
    }
    keyed_pane(attrs, entry).then_some(index)
}

fn keyed_pane(attrs: &[Attr], entry: &str) -> bool {
    attrs
        .iter()
        .find(|a| a.name == "navigationKey")
        .is_some_and(|a| {
            matches!(&a.value, Expr::Template(parts, _)
            if matches!(parts.as_slice(), [TemplatePart::Expr(e)] if member_of(e, entry, "id")))
        })
}

/// If `cond` is `<var>.name == "<route>"` (optionally gated by `and not @route_hold`)
/// for a synthesized outlet entry variable (`@e` or `@e#N`), return `Some((route, var))`.
pub(super) fn route_arm_match(cond: &Expr) -> Option<(String, String)> {
    let inner = match cond {
        Expr::Binary(BinOp::And, l, r, _)
            if matches!(
                r.as_ref(),
                Expr::Unary(UnOp::Not, id, _) if matches!(id.as_ref(), Expr::Ident(n, _) if n == ROUTE_HOLD_SLOT)
            ) =>
        {
            l.as_ref()
        }
        other => other,
    };
    entry_route(inner).filter(|(_, var)| {
        var == ROUTE_ENTRY_VAR || var.starts_with(&format!("{ROUTE_ENTRY_VAR}#"))
    })
}

fn entry_route(inner: &Expr) -> Option<(String, String)> {
    let check = |base: &Expr, field: &str, name: &str| {
        if field == "name" {
            if let Expr::Ident(var, _) = base {
                return Some((name.to_owned(), var.clone()));
            }
        }
        None
    };
    match inner {
        Expr::Binary(BinOp::Eq, l, r, _) => {
            if let (Expr::Member(base, field, _), Expr::Str(name, _)) = (&**l, &**r) {
                return check(base, field, name);
            }
            if let (Expr::Str(name, _), Expr::Member(base, field, _)) = (&**l, &**r) {
                return check(base, field, name);
            }
            None
        }
        _ => None,
    }
}

/// A fixed subsection and its screen share one arm per visit. Walk substituted
/// expressions so a prop or a chain of derives cannot hide a different owner.
pub(super) fn visit_inputs(
    root: &super::Component,
    owners: &[super::Owner],
    visits: &std::collections::BTreeMap<String, (super::Owner, String)>,
    errors: &mut Vec<super::SyntaxError>,
) -> Vec<(usize, usize, bool)> {
    use super::Owner;
    use std::collections::BTreeMap;
    if visits.is_empty() {
        return Vec::new();
    }
    let slots: BTreeMap<_, _> = root
        .states
        .iter()
        .enumerate()
        .map(|(i, s)| (s.name.as_str(), i))
        .collect();
    let settled: BTreeSet<_> = root
        .resources
        .iter()
        .map(|r| r.name.as_str())
        .chain(root.mutations.iter().map(|m| m.name.as_str()))
        .chain(root.derives.iter().map(|d| d.name.as_str()))
        .collect();
    let mut inputs = Vec::new();
    'request: for (resource, r) in root.resources.iter().enumerate() {
        let Some((owner, entry)) = visits.get(&r.name) else {
            continue;
        };
        let reads = r.request_reads();
        let mut pending: Vec<_> = reads.iter().map(|id| (id.clone(), None)).collect();
        let mut required = BTreeSet::new();
        while let Some((name, before)) = pending.pop() {
            let refuse = |why: &str| {
                let resource = r.name.split('#').next().unwrap();
                let input = name.split('#').next().unwrap();
                super::SyntaxError {
                    id: "syntax-child-request-state",
                    message: format!(
                        "Route resource `{resource}` cannot read `{input}` {why}. \
                         Pass a route parameter or move the source to the root."
                    ),
                    span: r.span,
                }
            };
            let Some(&slot) = slots.get(name.as_str()) else {
                if visits.contains_key(&name)
                    || (before.is_some() && settled.contains(name.as_str()))
                {
                    errors.push(refuse("before its input state initializes"));
                    continue 'request;
                }
                if name.contains('#') && name != *entry && !settled.contains(name.as_str()) {
                    errors.push(refuse("outside its visit"));
                    continue 'request;
                }
                continue;
            };
            if owners[slot] == Owner::Root {
                continue;
            }
            if owners[slot] != *owner || !matches!(owner, Owner::Arm { .. }) {
                errors.push(refuse("from another owner"));
                continue 'request;
            }
            if before.is_some_and(|i| slot >= i) {
                errors.push(refuse("before it initializes"));
                continue 'request;
            }
            if required.insert(slot) {
                let mut init = BTreeSet::new();
                collect_expr_idents(&root.states[slot].expr, &mut BTreeSet::new(), &mut init);
                pending.extend(init.into_iter().map(|id| (id, Some(slot))));
            }
        }
        inputs.extend(
            required
                .into_iter()
                .map(|slot| (resource, slot, !reads.contains(&root.states[slot].name))),
        );
    }
    inputs
}

/// List of all active `Entry` visits currently on route `route_name`.
/// When `file` declares settled route guards, returns `[]` while `@route_hold` is true
/// so lifted visit-owned `resources.each` fire 0 protected requests during `Hold`
/// (`LLP 1212.001` D2).
pub(super) fn route_visits_expr(
    file: &File,
    routes: &RoutesDecl,
    route_name: &str,
    span: Span,
) -> Expr {
    let tabbed = routes.rows.iter().any(|r| r.tab);
    let settled_guards = has_settled_route_guards(file);
    let all_entries = if tabbed {
        let tabs = Expr::Member(
            Box::new(Expr::Ident(routes.slot.clone(), span)),
            "tabs".into(),
            span,
        );
        let map_stacks = Expr::Call(
            "map".into(),
            vec![
                tabs,
                Expr::Arrow {
                    params: vec!["@rt".into()],
                    body: Box::new(Expr::Member(
                        Box::new(Expr::Ident("@rt".into(), span)),
                        "stack".into(),
                        span,
                    )),
                    span,
                },
            ],
            span,
        );
        Expr::Call("flat".into(), vec![map_stacks], span)
    } else {
        Expr::Call(
            "stack".into(),
            vec![Expr::Ident(routes.slot.clone(), span)],
            span,
        )
    };
    let name_eq = Expr::Binary(
        BinOp::Eq,
        Box::new(Expr::Member(
            Box::new(Expr::Ident("@re".into(), span)),
            "name".into(),
            span,
        )),
        Box::new(Expr::Str(route_name.into(), span)),
        span,
    );
    let pred = if settled_guards {
        Expr::Binary(
            BinOp::And,
            Box::new(not_route_hold(span)),
            Box::new(name_eq),
            span,
        )
    } else {
        name_eq
    };
    Expr::Call(
        "filter".into(),
        vec![
            all_entries,
            Expr::Arrow {
                params: vec!["@re".into()],
                body: Box::new(pred),
                span,
            },
        ],
        span,
    )
}

/// Lookup expression selecting the single visit-owned member from lifted
/// `each` resource `lifted_name` whose visit id matches `visit_id_expr`.
pub(super) fn route_resource_lookup_expr(
    visits: &Expr,
    lifted_name: &str,
    visit_id_expr: Expr,
    fallback: Expr,
    span: Span,
) -> Expr {
    let at_item = Expr::Call(
        "at".into(),
        vec![
            Expr::Ident(lifted_name.into(), span),
            Expr::Ident("@ri".into(), span),
        ],
        span,
    );
    let some_list = Expr::Match {
        subject: Box::new(at_item),
        var: "@val".into(),
        some: Box::new(Expr::List(vec![Expr::Ident("@val".into(), span)], span)),
        none: Box::new(Expr::List(Vec::new(), span)),
        span,
    };
    let eq_id = Expr::Binary(
        BinOp::Eq,
        Box::new(Expr::Member(
            Box::new(Expr::Ident("@rv".into(), span)),
            "id".into(),
            span,
        )),
        Box::new(visit_id_expr),
        span,
    );
    let mapped = Expr::Call(
        "map".into(),
        vec![
            visits.clone(),
            Expr::Arrow {
                params: vec!["@rv".into(), "@ri".into()],
                body: Box::new(Expr::Ternary(
                    Box::new(eq_id),
                    Box::new(some_list),
                    Box::new(Expr::List(Vec::new(), span)),
                    span,
                )),
                span,
            },
        ],
        span,
    );
    let flat = Expr::Call("flat".into(), vec![mapped], span);
    let first = Expr::Call("first".into(), vec![flat], span);
    Expr::Match {
        subject: Box::new(first),
        var: "@hit".into(),
        some: Box::new(Expr::Ident("@hit".into(), span)),
        none: Box::new(fallback),
        span,
    }
}

/// Construct the zero (or `else empty(...)` overridden) value expression for a
/// route-component resource shape.
pub(super) fn zero_expr_for_type(
    ty: &TypeExpr,
    placeholder: Option<&Placeholder>,
    file: &File,
    span: Span,
) -> Expr {
    let mut visiting = BTreeSet::new();
    let overrides: Vec<&Expr> = placeholder
        .filter(|p| p.source == "empty")
        .map(|p| p.args.iter().collect())
        .unwrap_or_default();
    build_zero_expr(ty, &overrides, file, span, &mut visiting)
}

fn build_zero_expr(
    ty: &TypeExpr,
    overrides: &[&Expr],
    file: &File,
    span: Span,
    visiting: &mut BTreeSet<String>,
) -> Expr {
    match ty {
        TypeExpr::Named(name, _) => match name.as_str() {
            "number" => Expr::Number(0.0, span),
            "string" => Expr::Str(String::new(), span),
            "bool" => Expr::Bool(false, span),
            other => {
                if let Some(shape) = file.shapes.iter().find(|s| s.name == other) {
                    if !visiting.insert(other.to_owned()) {
                        return Expr::Ident("?".into(), span);
                    }
                    let mut args = Vec::with_capacity(shape.fields.len());
                    for field in &shape.fields {
                        let override_val = overrides.iter().find_map(|a| match a {
                            Expr::NamedArg(n, v, _) if n == &field.name => Some((**v).clone()),
                            _ => None,
                        });
                        let val = override_val.unwrap_or_else(|| {
                            build_zero_expr(&field.ty, &[], file, span, visiting)
                        });
                        args.push(Expr::NamedArg(field.name.clone(), Box::new(val), span));
                    }
                    visiting.remove(other);
                    Expr::Call(shape.name.clone(), args, span)
                } else if let Some(en) = file.enums.iter().find(|e| e.name == other) {
                    if let Some(first) = en.variants.first() {
                        let vargs = first
                            .fields
                            .iter()
                            .map(|f| build_zero_expr(&f.ty, &[], file, span, visiting))
                            .collect();
                        Expr::EnumVariant {
                            enum_name: en.name.clone(),
                            variant: first.name.clone(),
                            args: vargs,
                            span,
                        }
                    } else {
                        Expr::Str(String::new(), span)
                    }
                } else {
                    Expr::Str(String::new(), span)
                }
            }
        },
        TypeExpr::Enum(values, _) => Expr::Typed(
            Box::new(Expr::Str(values.first().cloned().unwrap_or_default(), span)),
            ty.clone(),
            span,
        ),
        TypeExpr::Id(entity, carrier, _) => Expr::ParseId {
            entity: entity.clone(),
            carrier: *carrier,
            expr: Box::new(match carrier {
                IdCarrier::Number => Expr::Number(0.0, span),
                IdCarrier::String => Expr::Str(String::new(), span),
            }),
            span,
        },
        TypeExpr::Option(_, _) => Expr::Typed(Box::new(Expr::None(span)), ty.clone(), span),
        TypeExpr::List(_, _) | TypeExpr::BoundedList(_, _, _) => {
            Expr::Typed(Box::new(Expr::List(Vec::new(), span)), ty.clone(), span)
        }
        TypeExpr::Action(_, _) | TypeExpr::Infer(_) => Expr::None(span),
    }
}
