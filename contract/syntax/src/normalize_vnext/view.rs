//! View-tree normalization for Contract vNext (`LLP 1218.000`, `LLP 1223.001` D2/D3):
//! - Drop `Node::Empty`.
//! - Validate `Node::WithStyle` allowed inherited/contextual properties (`syntax-with-style-non-inherited`)
//!   while leaving `Node::WithStyle` intact for post-inlining lowering in `contract/lower`.
//! - Expand `style=[...]` preserving leading static `class=` prefixes (`Origin::Class`),
//!   folding runner-evaluated states, and refusing differing conditional host looks (`lower-style-conditional-look`).
//! - Lower honest `list` `@section`s (`@header`, `@sticky`, `@grid`, `@rows`, `@empty`,
//!   `@loading`, `@error`, `@footer`), refusing invalid `virtualized=true` combinations loudly.

use super::merge_attrs;
use crate::ast::vnext::STYLE_LIST_ATTR;
use crate::ast::{Attr, BinOp, Expr, Node, StyleDecl, TemplatePart};
use crate::parser::SyntaxError;
use crate::spans::VisitSpans;
use crate::state::state_of;
use crate::Span;
use std::collections::{BTreeMap, BTreeSet};

/// Closed set of CSS-inherited / contextual properties admitted by `with style(...)` (`LLP 1223.001` D2).
pub const WITH_STYLE_ALLOWED: &[&str] = &[
    "color",
    "font-size",
    "font-weight",
    "font-family",
    "font-style",
    "line-height",
    "letter-spacing",
    "text-align",
    "color-scheme",
    "direction",
    "accent-color",
];

/// Attributes that write several rows, and CSS shorthands that write one.
pub const STYLE_SHORTHANDS: &[&str] = &[
    "-exact-hit-slop",
    "-exact-safe-area-padding",
    "-exact-scroll-edge-effect",
    "-webkit-text-stroke",
    "animation",
    "border",
    "border-bottom",
    "border-color",
    "border-left",
    "border-radius",
    "border-right",
    "border-style",
    "border-top",
    "border-width",
    "column-rule",
    "columns",
    "flex",
    "font",
    "gap",
    "inset",
    "margin",
    "margin-block",
    "margin-inline",
    "marker",
    "outline",
    "overflow",
    "overscroll-behavior",
    "padding",
    "padding-block",
    "padding-inline",
    "rotate",
    "scroll-margin",
    "scroll-padding",
    "scroll-timeline",
    "text-box",
    "text-decoration",
    "text-wrap",
    "translate",
    "vertical-align",
    "view-timeline",
];

/// Whether a class's `row` holds in the arm of a conditional style that omits it: a literal of a
/// property that no other attribute writes, in a form that every element takes in a condition.
fn outlives_condition(row: &Attr) -> bool {
    match row.name.as_str() {
        "background-color" | "box-sizing" | "color" => matches!(row.value, Expr::Str(..)),
        "height" | "max-height" | "max-width" | "min-height" | "min-width" | "opacity"
        | "width" => matches!(row.value, Expr::Number(..)),
        _ => false,
    }
}

/// The class rows that can hold where a conditional style omits a property. There are none unless
/// the class is one style without states or shorthands, and none on a module tag, whose
/// attributes can be props of its view.
fn rows_to_keep<'s>(
    tag: &str,
    attrs: &[Attr],
    styles: &'s BTreeMap<String, StyleDecl>,
) -> &'s [Attr] {
    let class = attrs.iter().find(|a| a.name == "class");
    let Some(Expr::Ident(name, _)) = class.map(|a| &a.value) else {
        return &[];
    };
    let plain = |a: &Attr| !a.name.starts_with(':') && !STYLE_SHORTHANDS.contains(&a.name.as_str());
    match styles.get(name) {
        Some(style)
            if style.params.is_empty() && !tag.contains('-') && style.attrs.iter().all(plain) =>
        {
            &style.attrs
        }
        _ => &[],
    }
}

fn is_host_look(attr_name: &str) -> bool {
    matches!(state_of(attr_name), Some(("hover" | "focus-visible", _)))
}

/// Normalize view nodes: drop `Node::Empty`, validate `Node::WithStyle`,
/// expand `style=[...]`, and lower `list` `@section`s.
pub(super) fn normalize_view_nodes(
    nodes: &[Node],
    styles: &BTreeMap<String, StyleDecl>,
) -> Result<Vec<Node>, SyntaxError> {
    let mut out = nodes.to_vec();
    normalize(&mut out, styles)?;
    Ok(out)
}

// Keep one copy of the view until normalization succeeds. Walk its children
// in place so each recursive call only needs references to the active node.
fn normalize(
    nodes: &mut Vec<Node>,
    styles: &BTreeMap<String, StyleDecl>,
) -> Result<(), SyntaxError> {
    nodes.retain(|node| !matches!(node, Node::Empty(_)));
    for node in nodes {
        match node {
            Node::WithStyle { attrs, body, .. } => {
                for a in attrs {
                    if !WITH_STYLE_ALLOWED.contains(&a.name.as_str()) {
                        return Err(SyntaxError {
                            id: "syntax-with-style-non-inherited",
                            message: format!(
                                "`with style(...)` only admits inherited/contextual properties ({}); `{}` is a box property and must be set directly on an element or `style`",
                                WITH_STYLE_ALLOWED.join(", "),
                                a.name
                            ),
                            span: a.span,
                        });
                    }
                }
                normalize(body, styles)?;
            }
            Node::Element {
                tag,
                attrs,
                children,
                span,
                instance,
                ..
            } => {
                let expanded = expand_style_list_attrs(tag, std::mem::take(attrs), styles)?;
                if tag == "list" && children.iter().any(|ch| matches!(ch, Node::Section { .. })) {
                    let children = std::mem::take(children);
                    *node = lower_list_sections(expanded, children, *span, *instance, styles)?;
                } else {
                    *attrs = expanded;
                    normalize(children, styles)?;
                }
            }
            Node::Use { children: body, .. }
            | Node::Each { body, .. }
            | Node::Let { body, .. }
            | Node::Section { body, .. } => normalize(body, styles)?,
            Node::When {
                then, otherwise, ..
            }
            | Node::Match {
                some: (_, then),
                none: otherwise,
                ..
            } => {
                normalize(then, styles)?;
                normalize(otherwise, styles)?;
            }
            Node::MatchArms { arms, .. } => {
                for arm in arms {
                    normalize(&mut arm.body, styles)?;
                }
            }
            Node::Children { .. } | Node::Hole(_) | Node::Slot { .. } | Node::Empty(_) => {}
        }
    }
    Ok(())
}

/// Expand `style=[base, cond ? active : none, chip(active)]` into merged node attributes,
/// preserving leading static `class=Base` (`Origin::Class`), folding runner-evaluated states,
/// and refusing differing conditional host-look rows (`lower-style-conditional-look`).
fn expand_style_list_attrs(
    tag: &str,
    mut attrs: Vec<Attr>,
    styles: &BTreeMap<String, StyleDecl>,
) -> Result<Vec<Attr>, SyntaxError> {
    let Some(pos) = attrs.iter().position(|a| a.name == STYLE_LIST_ATTR) else {
        return Ok(attrs);
    };
    let style_attr = attrs.remove(pos);
    let items: Vec<&Expr> = match &style_attr.value {
        Expr::List(xs, _) => xs.iter().collect(),
        other => vec![other],
    };

    let explicit = attrs;
    let has_explicit_class = explicit.iter().any(|a| a.name == "class");
    let kept = rows_to_keep(tag, &explicit, styles);

    // Preserve a leading static style as `class=Base` (`Origin::Class`, `P19`).
    let mut static_class: Option<Attr> = None;
    let mut prior: Vec<Attr> = Vec::new();
    let mut start_idx = 0usize;
    if !has_explicit_class {
        if let Some(Expr::Ident(name, sp)) = items.first() {
            if let Some(decl) = styles.get(name.as_str()) {
                if decl.params.is_empty() {
                    static_class = Some(Attr {
                        name: "class".into(),
                        value: Expr::Ident(name.clone(), *sp),
                        span: style_attr.span,
                        written: true,
                    });
                    prior = decl.attrs.clone();
                    start_idx = 1;
                }
            }
        }
    }

    // Fast path: single static `style=[Card]` -> `class=Card` only.
    if static_class.is_some() && start_idx == items.len() {
        let mut out = Vec::with_capacity(explicit.len() + 1);
        out.push(static_class.unwrap());
        out.extend(explicit);
        return Ok(out);
    }

    let mut overrides: Vec<Attr> = Vec::new();
    for item in &items[start_idx..] {
        let rows = resolve_style_item(item, &prior, kept, styles)?;
        // Track only rows that actually differ from `prior` when a `static_class` prefix carries `prior`.
        if static_class.is_some() {
            for r in &rows {
                let unchanged_from_base = prior
                    .iter()
                    .rfind(|p| p.name == r.name)
                    .is_some_and(|p| p.value == r.value);
                if !unchanged_from_base {
                    overrides = merge_attrs(&overrides, std::slice::from_ref(r));
                }
            }
            prior = merge_attrs(&prior, &rows);
        } else {
            prior = merge_attrs(&prior, &rows);
            overrides = prior.clone();
        }
    }

    let mut out = Vec::new();
    if let Some(cls) = static_class {
        out.push(cls);
    }
    let merged = merge_attrs(&overrides, &explicit);
    out.extend(merged);
    Ok(out)
}

/// The host looks `extra` leaves over `base`, without spans: two looks match by what they
/// write, wherever each is written.
fn effective_host_looks(base: &[Attr], extra: &[Attr]) -> BTreeMap<String, Expr> {
    let merged = merge_attrs(base, extra);
    let mut out = BTreeMap::new();
    for mut a in merged {
        if is_host_look(&a.name) {
            a.value.visit_spans(&mut |span| *span = Span::default());
            out.insert(a.name, a.value);
        }
    }
    out
}

fn resolve_style_item(
    expr: &Expr,
    prior: &[Attr],
    kept: &[Attr],
    styles: &BTreeMap<String, StyleDecl>,
) -> Result<Vec<Attr>, SyntaxError> {
    match expr {
        Expr::None(_) => Ok(Vec::new()),
        Expr::Ident(name, span) => {
            let Some(decl) = styles.get(name.as_str()) else {
                return Err(SyntaxError {
                    id: "syntax-unknown-style",
                    message: format!("unknown style `{name}`"),
                    span: *span,
                });
            };
            if !decl.params.is_empty() {
                return Err(SyntaxError {
                    id: "syntax-style-args",
                    message: format!(
                        "parameterized style `{name}` requires arguments: `{name}(...)`"
                    ),
                    span: *span,
                });
            }
            Ok(decl.attrs.clone())
        }
        Expr::Call(name, args, span) => {
            let Some(decl) = styles.get(name.as_str()) else {
                return Err(SyntaxError {
                    id: "syntax-unknown-style",
                    message: format!("unknown parameterized style `{name}`"),
                    span: *span,
                });
            };
            if decl.params.is_empty() {
                return Err(SyntaxError {
                    id: "syntax-style-args",
                    message: format!(
                        "style `{name}` takes no parameters: write `{name}` without `()`"
                    ),
                    span: *span,
                });
            }
            if args.len() != decl.params.len() {
                return Err(SyntaxError {
                    id: "syntax-style-args",
                    message: format!(
                        "style `{name}` expects {} argument(s), found {}",
                        decl.params.len(),
                        args.len()
                    ),
                    span: *span,
                });
            }
            // Parameter bindings nest. Rename only in the style body so a later
            // argument still reads the caller's value under the original name.
            let mut names = BTreeMap::new();
            for (i, p) in decl.params.iter().enumerate() {
                if args[i + 1..]
                    .iter()
                    .any(|arg| expr_mentions_free(arg, &p.name))
                {
                    names.insert(p.name.clone(), format!("@arg:{}", p.name));
                }
            }
            let mut rows = crate::inline::renamed_values(&decl.attrs, &names);
            for (p, arg) in decl.params.iter().zip(args).rev() {
                let name = names.get(&p.name).unwrap_or(&p.name);
                let bound = match &p.ty {
                    Some(ty) => Expr::Typed(Box::new(arg.clone()), ty.clone(), *span),
                    None => arg.clone(),
                };
                for r in &mut rows {
                    wrap_let_in_expr(&mut r.value, name, &bound, p.span);
                }
            }
            Ok(rows)
        }
        Expr::Ternary(cond, yes, no, span) => {
            let yes_rows = resolve_style_item(yes, prior, kept, styles)?;
            let no_rows = resolve_style_item(no, prior, kept, styles)?;

            // Compare effective merged host-look rows (`:hover`, `:focus-visible`) including
            // any leading static prefix styles (`LLP 1223.001` D2).
            let yes_looks = effective_host_looks(prior, &yes_rows);
            let no_looks = effective_host_looks(prior, &no_rows);
            if yes_looks != no_looks {
                let diff_key = yes_looks
                    .keys()
                    .chain(no_looks.keys())
                    .find(|k| yes_looks.get(*k) != no_looks.get(*k))
                    .cloned()
                    .unwrap_or_else(|| ":hover".into());
                return Err(SyntaxError {
                    id: "lower-style-conditional-look",
                    message: format!(
                        "conditional `style=[...]` branches differ on host-literal look `{diff_key}`: `:hover` and `:focus-visible` rows must match across both branches"
                    ),
                    span: *span,
                });
            }

            let mut names = BTreeSet::new();
            for r in yes_rows.iter().chain(&no_rows) {
                names.insert(r.name.clone());
            }
            let mut merged = Vec::new();
            for name in names {
                let a = yes_rows.iter().rfind(|r| r.name == name);
                let b = no_rows.iter().rfind(|r| r.name == name);
                let prev = prior.iter().rfind(|r| r.name == name);
                let fallback = || {
                    let class = || kept.iter().rfind(|r| r.name == name && outlives_condition(r));
                    let value = prev.or_else(class).map(|r| r.value.clone());
                    Box::new(value.unwrap_or_else(|| Expr::None(*span)))
                };
                if is_host_look(&name) {
                    // Already proved identical in effective merged looks above; keep static value.
                    if let Some(r) = a.or(b) {
                        merged.push(r.clone());
                    }
                    continue;
                }
                let (val, sp) = match (a, b) {
                    (Some(ra), Some(rb)) => {
                        if ra.value == rb.value {
                            (ra.value.clone(), ra.span)
                        } else {
                            (
                                Expr::Ternary(
                                    cond.clone(),
                                    Box::new(ra.value.clone()),
                                    Box::new(rb.value.clone()),
                                    *span,
                                ),
                                *span,
                            )
                        }
                    }
                    (Some(ra), None) => {
                        if prev.is_some_and(|p| p.value == ra.value) {
                            (ra.value.clone(), ra.span)
                        } else {
                            (
                                Expr::Ternary(
                                    cond.clone(),
                                    Box::new(ra.value.clone()),
                                    fallback(),
                                    *span,
                                ),
                                ra.span,
                            )
                        }
                    }
                    (None, Some(rb)) => {
                        if prev.is_some_and(|p| p.value == rb.value) {
                            (rb.value.clone(), rb.span)
                        } else {
                            (
                                Expr::Ternary(
                                    cond.clone(),
                                    fallback(),
                                    Box::new(rb.value.clone()),
                                    *span,
                                ),
                                rb.span,
                            )
                        }
                    }
                    (None, None) => continue,
                };
                merged.push(Attr {
                    name,
                    value: val,
                    span: sp,
                    written: true,
                });
            }
            Ok(merged)
        }
        other => Err(SyntaxError {
            id: "syntax-style-item",
            message: "expected a style name, `style(args...)`, `cond ? a : b`, or `none` inside `style=[...]`".into(),
            span: other.span(),
        }),
    }
}

fn wrap_let_in_expr(expr: &mut Expr, name: &str, val: &Expr, span: Span) {
    if !expr_mentions_free(expr, name) {
        return;
    }
    let body = std::mem::replace(expr, Expr::None(span));
    *expr = Expr::Let {
        name: name.to_string(),
        value: Box::new(val.clone()),
        body: Box::new(body),
        span,
    };
}

fn expr_mentions_free(expr: &Expr, target: &str) -> bool {
    match expr {
        Expr::Ident(n, _) => n == target,
        Expr::Member(obj, _, _) => expr_mentions_free(obj, target),
        Expr::Call(_, args, _) | Expr::List(args, _) | Expr::EnumVariant { args, .. } => {
            args.iter().any(|a| expr_mentions_free(a, target))
        }
        Expr::RecordUpdate { base, fields, .. } => {
            expr_mentions_free(base, target) || fields.iter().any(|a| expr_mentions_free(a, target))
        }
        Expr::Template(parts, _) => parts.iter().any(|p| match p {
            TemplatePart::Expr(e) => expr_mentions_free(e, target),
            TemplatePart::Text(_) => false,
        }),
        Expr::Some(inner, _)
        | Expr::Unary(_, inner, _)
        | Expr::NamedArg(_, inner, _)
        | Expr::OutcomeIs { subject: inner, .. }
        | Expr::ParseId { expr: inner, .. }
        | Expr::Typed(inner, _, _) => expr_mentions_free(inner, target),
        Expr::Binary(_, a, b, _) => expr_mentions_free(a, target) || expr_mentions_free(b, target),
        Expr::Ternary(c, a, b, _) => {
            expr_mentions_free(c, target)
                || expr_mentions_free(a, target)
                || expr_mentions_free(b, target)
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => {
            expr_mentions_free(subject, target)
                || (var != target && expr_mentions_free(some, target))
                || expr_mentions_free(none, target)
        }
        Expr::EnumMatch {
            subject,
            outcome,
            arms,
            ..
        } => {
            expr_mentions_free(subject, target)
                || outcome
                    .as_ref()
                    .and_then(|o| o.gate.as_ref())
                    .is_some_and(|g| expr_mentions_free(g, target))
                || arms.iter().any(|arm| {
                    !arm.pattern.bindings().iter().any(|b| b == target)
                        && expr_mentions_free(&arm.body, target)
                })
        }
        Expr::Arrow { params, body, .. } => {
            !params.iter().any(|p| p == target) && expr_mentions_free(body, target)
        }
        Expr::Let {
            name, value, body, ..
        } => {
            expr_mentions_free(value, target)
                || (name != target && expr_mentions_free(body, target))
        }
        Expr::Number(..) | Expr::Str(..) | Expr::Bool(..) | Expr::None(_) | Expr::Hole(_) => false,
    }
}

/// The `@empty` condition runs outside the rows. Keep the bindings the first loop's list reads.
fn find_each_list(nodes: &[Node]) -> Option<Expr> {
    for n in nodes {
        match n {
            Node::Each { list, .. } => return Some(list.clone()),
            Node::Let {
                name,
                value,
                body,
                span,
            } => {
                if let Some(mut list) = find_each_list(body) {
                    wrap_let_in_expr(&mut list, name, value, *span);
                    return Some(list);
                }
            }
            Node::WithStyle { body, .. } => {
                if let Some(l) = find_each_list(body) {
                    return Some(l);
                }
            }
            Node::When {
                then, otherwise, ..
            } => {
                if let Some(l) = find_each_list(then).or_else(|| find_each_list(otherwise)) {
                    return Some(l);
                }
            }
            _ => {}
        }
    }
    None
}

// Section bodies of one `list`, indexed in the order they are normalized and
// their refusals reported. `MAIN` holds the `@grid` body when there is one and
// the rows otherwise.
const MAIN: usize = 0;
const EMPTY: usize = 1;
const HEADER: usize = 2;
const STICKY: usize = 3;
const LOADING: usize = 4;
const ERROR: usize = 5;
const FOOTER: usize = 6;

struct ListSections {
    attrs: Vec<Attr>,
    virtualized: bool,
    bodies: [Vec<Node>; 7],
    /// The grid box's attributes, the `@grid` condition and its span.
    grid: Option<(Vec<Attr>, Option<Expr>, Span)>,
    /// The span of the first `@sticky` section with a body.
    sticky: Option<Span>,
    /// The collection `@empty` tests, or the refusal when no loop names one.
    empty_list: Option<Result<Expr, SyntaxError>>,
}

/// Honest `list` `@section` lowering (`LLP 1223.001` D3).
///
/// The bodies are normalized from this frame, which holds only the sections.
/// Splitting returns before the descent and joining starts after it, so their
/// temporaries do not occupy the stack once per nested list.
fn lower_list_sections(
    list_attrs: Vec<Attr>,
    children: Vec<Node>,
    span: Span,
    instance: u32,
    styles: &BTreeMap<String, StyleDecl>,
) -> Result<Node, SyntaxError> {
    let mut sections = split_list_sections(list_attrs, children, span)?;
    let [main, rest @ ..] = &mut sections.bodies;
    normalize(main, styles)?;
    let empty_list = sections.empty_list.take().transpose()?;
    for body in rest {
        normalize(body, styles)?;
    }
    Ok(join_list_sections(sections, empty_list, span, instance))
}

#[inline(never)]
fn split_list_sections(
    list_attrs: Vec<Attr>,
    children: Vec<Node>,
    span: Span,
) -> Result<ListSections, SyntaxError> {
    let mut bodies: [Vec<Node>; 7] = Default::default();
    // The section that gave each group its first node; for `@empty`, the last section.
    let mut spans = [span; 7];
    let mut grid_section: Option<(Vec<Attr>, Option<Expr>, Vec<Node>, Span)> = None;

    for ch in children {
        let Node::Section {
            name,
            attrs,
            when,
            mut body,
            span: sec_span,
        } = ch
        else {
            bodies[MAIN].push(ch);
            continue;
        };
        let group = match name.as_str() {
            "grid" => {
                grid_section = Some((attrs, when, body, sec_span));
                continue;
            }
            "header" => HEADER,
            "sticky" => STICKY,
            "loading" | "loading-more" => LOADING,
            "error" | "error-more" => ERROR,
            "footer" => FOOTER,
            "empty" => EMPTY,
            _ => MAIN,
        };
        if let Some(cond) = when {
            body = vec![Node::When {
                tag: 0,
                cond,
                then: body,
                otherwise: Vec::new(),
                span: sec_span,
            }];
        }
        if group == EMPTY || bodies[group].is_empty() {
            spans[group] = sec_span;
        }
        bodies[group].append(&mut body);
    }

    let virtualized = list_attrs
        .iter()
        .any(|a| a.name == "virtualized" && matches!(a.value, Expr::Bool(true, _)));

    if virtualized {
        if let Some((_, _, _, gspan)) = &grid_section {
            return Err(SyntaxError {
                id: "lower-grid-virtualized",
                message: "`@grid` cannot be combined with `virtualized=true`: remove `virtualized=true` for a CSS grid scroller".into(),
                span: *gspan,
            });
        }
        let non_row = [HEADER, STICKY, FOOTER, LOADING, ERROR]
            .into_iter()
            .find(|&group| !bodies[group].is_empty());
        if let Some(group) = non_row {
            return Err(SyntaxError {
                id: "lower-virtualized-list-slot",
                message: "`virtualized=true` `list` only accepts `@rows` and `@empty`; place headers, sticky bars, or footers outside the virtualized `list` or omit `virtualized=true`".into(),
                span: spans[group],
            });
        }
    }

    // Non-virtualized `@grid`: a CSS grid box replaces the rows.
    let grid = if let Some((grid_attrs, grid_when, grid_children, grid_span)) = grid_section {
        if let Some(bad) = list_attrs
            .iter()
            .find(|a| matches!(a.name.as_str(), "reachend" | "reach-margin"))
        {
            return Err(SyntaxError {
                id: "lower-grid-reachend",
                message: format!(
                    "`{}` is not supported on a non-virtualized `@grid` list; use a virtualized `@rows` list or an explicit load-more button",
                    bad.name
                ),
                span: bad.span.line.eq(&0).then_some(grid_span).unwrap_or(bad.span),
            });
        }
        const MAX_GRID_COLUMNS: usize = 64;
        let cols = if let Some(col_attr) = grid_attrs.iter().find(|a| a.name == "columns") {
            let err_span = col_attr
                .span
                .line
                .eq(&0)
                .then_some(grid_span)
                .unwrap_or(col_attr.span);
            match col_attr.value {
                Expr::Number(n, _)
                    if n.is_finite()
                        && n.fract() == 0.0
                        && (1.0..=(MAX_GRID_COLUMNS as f64)).contains(&n) =>
                {
                    n as usize
                }
                _ => {
                    return Err(SyntaxError {
                            id: "lower-grid-columns",
                            message: format!(
                                "`@grid(columns=...)` requires an integer literal from 1 to {MAX_GRID_COLUMNS}"
                            ),
                            span: err_span,
                        });
                }
            }
        } else {
            2
        };
        let template = vec!["minmax(0, 1fr)"; cols].join(" ");
        let mut view_attrs = vec![
            Attr {
                name: "display".into(),
                value: Expr::Str("grid".into(), grid_span),
                span: grid_span,
                written: false,
            },
            Attr {
                name: "grid-template-columns".into(),
                value: Expr::Str(template, grid_span),
                span: grid_span,
                written: false,
            },
        ];
        for a in grid_attrs {
            if a.name != "columns" {
                view_attrs.push(a);
            }
        }
        bodies[MAIN] = grid_children;
        Some((view_attrs, grid_when, grid_span))
    } else {
        None
    };

    // The `@empty` test reads the loop as written, before the rows are lowered.
    let empty_list = (!bodies[EMPTY].is_empty()).then(|| {
        find_each_list(&bodies[MAIN]).ok_or_else(|| SyntaxError {
            id: "syntax-list-empty-no-loop",
            message: "`@empty` requires a `for` loop in `@rows` or `@grid` to check emptiness"
                .into(),
            span: spans[EMPTY],
        })
    });
    Ok(ListSections {
        attrs: list_attrs,
        virtualized,
        sticky: (!bodies[STICKY].is_empty()).then_some(spans[STICKY]),
        bodies,
        grid,
        empty_list,
    })
}

#[inline(never)]
fn join_list_sections(
    sections: ListSections,
    empty_list: Option<Expr>,
    span: Span,
    instance: u32,
) -> Node {
    let [main, empty, header, sticky, loading, error, footer] = sections.bodies;
    let when_empty = |iter_list: Expr, otherwise: Vec<Node>| Node::When {
        tag: 0,
        cond: Expr::Binary(
            BinOp::Eq,
            Box::new(Expr::Call("length".into(), vec![iter_list], span)),
            Box::new(Expr::Number(0.0, span)),
            span,
        ),
        then: empty,
        otherwise,
        span,
    };

    if sections.virtualized {
        let list_node = Node::Element {
            tag: "list".into(),
            positional: Vec::new(),
            attrs: sections.attrs,
            children: main,
            span,
            instance,
        };
        return match empty_list {
            Some(iter_list) => when_empty(iter_list, vec![list_node]),
            None => list_node,
        };
    }

    // Non-virtualized `list`: lower all sections inside ONE `<scroll><column>...</column></scroll>`.
    let main_section = if let Some((view_attrs, grid_when, grid_span)) = sections.grid {
        let grid_box = Node::Element {
            tag: "view".into(),
            positional: Vec::new(),
            attrs: view_attrs,
            children: main,
            span: grid_span,
            instance,
        };
        let grid_or_empty = match empty_list {
            Some(iter_list) => when_empty(iter_list, vec![grid_box]),
            None => grid_box,
        };
        if let Some(cond) = grid_when {
            vec![Node::When {
                tag: 0,
                cond,
                then: vec![grid_or_empty],
                otherwise: Vec::new(),
                span: grid_span,
            }]
        } else {
            vec![grid_or_empty]
        }
    } else {
        match empty_list {
            Some(iter_list) => vec![when_empty(iter_list, main)],
            None => main,
        }
    };

    let mut scroll_children = header;
    if let Some(sspan) = sections.sticky {
        scroll_children.push(Node::Element {
            tag: "column".into(),
            positional: Vec::new(),
            attrs: vec![
                Attr {
                    name: "position".into(),
                    value: Expr::Str("sticky".into(), sspan),
                    span: sspan,
                    written: false,
                },
                Attr {
                    name: "top".into(),
                    value: Expr::Number(0.0, sspan),
                    span: sspan,
                    written: false,
                },
                Attr {
                    name: "z-index".into(),
                    value: Expr::Number(1.0, sspan),
                    span: sspan,
                    written: false,
                },
            ],
            children: sticky,
            span: sspan,
            instance,
        });
    }
    scroll_children.extend(main_section);
    for group in [loading, error, footer] {
        scroll_children.extend(group);
    }

    let scroll_attrs: Vec<Attr> = sections
        .attrs
        .into_iter()
        .filter(|a| {
            !matches!(
                a.name.as_str(),
                "virtualized" | "listStyle" | "estimated-item-height"
            )
        })
        .collect();
    Node::Element {
        tag: "scroll".into(),
        positional: Vec::new(),
        attrs: scroll_attrs,
        children: vec![Node::Element {
            tag: "column".into(),
            positional: Vec::new(),
            attrs: Vec::new(),
            children: scroll_children,
            span,
            instance,
        }],
        span,
        instance,
    }
}
