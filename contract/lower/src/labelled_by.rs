//! Bind row titles when compiling a scene. HTML resolves the original ID list in the browser.
use crate::a11y_merge::{as_string_expr, join_two};
use contract_syntax::{Attr, BinOp, Expr, Node, Span};
use std::borrow::Cow;
use std::collections::BTreeMap;

impl crate::Lowerer<'_> {
    pub(super) fn scene_view<'n>(&self, nodes: &'n [Node]) -> Cow<'n, [Node]> {
        let has_reference = |node: &Node| match node {
            Node::Element { attrs, .. } => {
                matches!(attr(attrs, "aria-labelledby"), Some(Expr::Str(..)))
            }
            _ => false,
        };
        if self.cx.scene_names && Node::walk(nodes).any(has_reference) {
            let mut view = nodes.to_vec();
            bind(&mut view);
            Cow::Owned(view)
        } else {
            Cow::Borrowed(nodes)
        }
    }
}

fn attr<'a>(attrs: &'a [Attr], name: &str) -> Option<&'a Expr> {
    attrs
        .iter()
        .rev()
        .find(|a| a.name == name)
        .map(|a| &a.value)
}

// A branch or repeated row has its own locals and copies of the IDs. Collect
// before binding so forward references work and a chain never follows a second ID.
fn bind(nodes: &mut [Node]) {
    fn collect<'a>(
        nodes: &'a mut [Node],
        titles: &mut BTreeMap<String, Option<Expr>>,
        controls: &mut Vec<&'a mut Vec<Attr>>,
    ) {
        for node in nodes {
            let Node::Element {
                tag,
                attrs,
                positional,
                children,
                ..
            } = node
            else {
                for body in node.child_lists_mut() {
                    bind(body);
                }
                continue;
            };
            let kind = crate::warnings::names::kind(tag, attrs);
            if let Some(Expr::Str(id, _)) = attr(attrs, "id") {
                let text = if kind.is_none()
                    && children.is_empty()
                    && crate::tags::tag(tag).and_then(|t| t.positional)
                        == Some(exact_kernel_style::PropId::Text)
                {
                    positional.first().map(|e| {
                        let content = flat(e);
                        match attr(attrs, "aria-label") {
                            Some(label) => fallback(flat(label), content),
                            None => content,
                        }
                    })
                } else {
                    None
                };
                titles
                    .entry(id.clone())
                    .and_modify(|t| *t = None)
                    .or_insert(text);
            }
            if kind.is_some() && matches!(attr(attrs, "aria-labelledby"), Some(Expr::Str(..))) {
                controls.push(attrs);
            }
            collect(children, titles, controls);
        }
    }
    let mut titles = BTreeMap::new();
    let mut controls = Vec::new();
    collect(nodes, &mut titles, &mut controls);
    for attrs in controls {
        let Some(Expr::Str(ids, span)) = attr(attrs, "aria-labelledby") else {
            continue;
        };
        let span = *span;
        let Some(parts) = ids
            .split_ascii_whitespace()
            .map(|id| titles.get(id)?.clone())
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let Some(value) = parts.into_iter().reduce(|a, b| join_two(a, b, " ", span)) else {
            continue;
        };
        if matches!(&value, Expr::Str(s, _) if s.is_empty()) {
            continue;
        }
        // An absent string clears the scene label. The scene can then read
        // the current caption, including nested runs and conditional children.
        if let Some(label) = attrs.iter_mut().rev().find(|a| a.name == "aria-label") {
            label.value = fallback(value, label.value.clone());
        } else {
            attrs.push(Attr {
                name: "aria-label".into(),
                value: fallback(value, Expr::None(span)),
                span,
                written: false,
            });
        }
    }
}

fn fallback(value: Expr, other: Expr) -> Expr {
    if let Expr::Str(ref s, _) = value {
        return if s.is_empty() { other } else { value };
    }
    let span = value.span();
    let name = "$title".to_string();
    let title = Expr::Ident(name.clone(), span);
    let empty = Expr::Binary(
        BinOp::Eq,
        Box::new(title.clone()),
        Box::new(Expr::Str(String::new(), span)),
        span,
    );
    Expr::Let {
        name,
        value: Box::new(value),
        body: Box::new(Expr::Ternary(
            Box::new(empty),
            Box::new(other),
            Box::new(title),
            span,
        )),
        span,
    }
}

fn flat(e: &Expr) -> Expr {
    let span = e.span();
    match e {
        Expr::Str(s, _) => Expr::Str(
            s.split_ascii_whitespace().collect::<Vec<_>>().join(" "),
            span,
        ),
        Expr::Ternary(test, a, b, _) => {
            Expr::Ternary(test.clone(), Box::new(flat(a)), Box::new(flat(b)), span)
        }
        _ => words(as_string_expr(e, span), span),
    }
}

fn words(mut text: Expr, span: Span) -> Expr {
    let string = |s: &str| Expr::Str(s.to_owned(), span);
    for space in ["\t", "\r", "\n", "\x0c"] {
        text = Expr::Call(
            "replaceAll".into(),
            vec![text, string(space), string(" ")],
            span,
        );
    }
    let list = Expr::Call("split".into(), vec![text, string(" ")], span);
    let word = "$word".to_string();
    let nonempty = Expr::Arrow {
        params: vec![word.clone()],
        body: Box::new(Expr::Binary(
            BinOp::Ne,
            Box::new(Expr::Ident(word, span)),
            Box::new(string("")),
            span,
        )),
        span,
    };
    let filtered = Expr::Call("filter".into(), vec![list, nonempty], span);
    Expr::Call("join".into(), vec![filtered, string(" ")], span)
}
