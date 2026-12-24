//! Find the literal producers of a style value before expansion (LLP 1153 D6).
//! Only result positions carry CSS. A condition, comparison or displayed string
//! still reads the original spelling, even when it shares a binding with a row.

use super::{mentions, refusal, tags, value, Mode, Rewritten, Tokens};
use contract_syntax::{Attr, BinOp, Component, Expr, File, Node, Stmt};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Name {
    Local(usize, String),
    Function(String),
}

#[derive(Default)]
struct Reads {
    dependencies: BTreeMap<Name, BTreeSet<Name>>,
    users: BTreeMap<Name, Vec<Name>>,
    plain: BTreeSet<Name>,
    style: BTreeMap<Name, Attr>,
    variables: BTreeSet<Name>,
}

impl Reads {
    fn record(&mut self, source: Name, binding: Option<&Name>, style: Option<&Attr>) {
        if let Some(binding) = binding {
            self.dependencies
                .entry(binding.clone())
                .or_default()
                .insert(source);
        } else if let Some(a) = style {
            self.style.entry(source).or_insert_with(|| a.clone());
        } else {
            self.plain.insert(source);
        }
    }

    fn propagate(&mut self) {
        // A binding is used exclusively for style if every consumer ultimately paints it.
        let mut pending: Vec<_> = self.plain.iter().cloned().collect();
        while let Some(key) = pending.pop() {
            for dep in self.dependencies.get(&key).into_iter().flatten() {
                if self.plain.insert(dep.clone()) {
                    pending.push(dep.clone());
                }
            }
        }
        let mut pending: Vec<_> = self.style.keys().cloned().collect();
        while let Some(key) = pending.pop() {
            for dep in self.dependencies.get(&key).into_iter().flatten() {
                if !self.style.contains_key(dep) {
                    self.style.insert(dep.clone(), self.style[&key].clone());
                    pending.push(dep.clone());
                }
            }
        }
        for (name, deps) in &self.dependencies {
            for dep in deps {
                self.users
                    .entry(dep.clone())
                    .or_default()
                    .push(name.clone());
            }
        }
        let mut pending: Vec<_> = self.variables.iter().cloned().collect();
        while let Some(key) = pending.pop() {
            for user in self.users.get(&key).into_iter().flatten() {
                if self.variables.insert(user.clone()) {
                    pending.push(user.clone());
                }
            }
        }
        self.style.retain(|k, _| self.variables.contains(k));
    }
}

fn result_operand(parent: &Expr, index: usize) -> bool {
    match parent {
        Expr::Typed(..) | Expr::Template(..) | Expr::Binary(BinOp::Add, ..) => true,
        Expr::Ternary(..) | Expr::Match { .. } | Expr::Let { .. } => index > 0,
        _ => false,
    }
}

fn references(
    expr: &Expr,
    component: usize,
    bound: &mut Vec<String>,
    result: bool,
    f: &mut impl FnMut(Name, bool),
) {
    match expr {
        Expr::Ident(n, _) if !bound.contains(n) => f(Name::Local(component, n.clone()), result),
        Expr::Call(n, ..) => f(Name::Function(n.clone()), result),
        _ => {}
    }
    for (i, (operand, names)) in expr.scoped_operands().enumerate() {
        let depth = bound.len();
        bound.extend(names.iter().map(str::to_owned));
        references(
            operand,
            component,
            bound,
            result && result_operand(expr, i),
            f,
        );
        bound.truncate(depth);
    }
}

fn view(nodes: &[Node], component: usize, bound: &mut Vec<String>, reads: &mut Reads) {
    for node in nodes {
        let mut note = |expr: &Expr, style: Option<&Attr>| {
            references(
                expr,
                component,
                bound,
                style.is_some(),
                &mut |key, result| {
                    reads.record(key, None, style.filter(|_| result));
                },
            );
        };
        match node {
            Node::Element { attrs, .. } | Node::WithStyle { attrs, .. } => {
                if let Node::Element { positional, .. } = node {
                    for e in positional {
                        note(e, None);
                    }
                }
                for a in attrs {
                    note(&a.value, tags::style(&a.name).then_some(a));
                }
            }
            _ => {
                for e in node.exprs() {
                    note(e, None);
                }
            }
        }
        for (children, names) in node.scoped_child_lists() {
            let depth = bound.len();
            bound.extend(names.iter().map(str::to_owned));
            view(children, component, bound, reads);
            bound.truncate(depth);
        }
    }
}

// Include every write to a state, including those in a branch.
fn statements(items: &mut [Stmt], f: &mut impl FnMut(Option<&str>, &mut Expr)) {
    for stmt in items {
        match stmt {
            Stmt::Assign { target, expr, .. } => f(Some(target), expr),
            Stmt::Let { expr, .. } => f(None, expr),
            Stmt::Command { args, .. } | Stmt::Send { args, .. } => {
                for e in args {
                    f(None, e);
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                f(None, cond);
                statements(then, f);
                statements(otherwise, f);
            }
            Stmt::Match {
                subject,
                some,
                none,
                ..
            } => {
                f(None, subject);
                statements(&mut some.1, f);
                statements(none, f);
            }
            Stmt::MatchArms { subject, arms, .. } => {
                f(None, subject);
                for arm in arms {
                    statements(&mut arm.body, f);
                }
            }
            Stmt::Call { body, .. } => statements(body, f),
            Stmt::Refresh { .. } | Stmt::More { .. } | Stmt::Retry { .. } => {}
        }
    }
}

fn bindings(file: &mut File, mut visit: impl FnMut(usize, Option<Name>, &mut Expr)) {
    for f in &mut file.fns {
        visit(
            usize::MAX,
            Some(Name::Function(f.name.clone())),
            &mut f.body,
        );
    }
    for (id, c) in file
        .components
        .iter_mut()
        .chain(file.members.as_mut())
        .enumerate()
    {
        let mut local =
            |n: Option<&str>, e: &mut Expr| visit(id, n.map(|s| Name::Local(id, s.to_owned())), e);
        for b in c.states.iter_mut().chain(&mut c.derives) {
            local(Some(&b.name), &mut b.expr);
        }
        for a in &mut c.actions {
            statements(&mut a.body, &mut local);
        }
    }
}

fn extra_reads(c: &Component, id: usize, reads: &mut Reads) {
    for e in c.provider_bindings().map(|b| &b.expr).chain(
        c.resources
            .iter()
            .flat_map(|r| r.args.iter().chain(&r.gate)),
    ) {
        references(e, id, &mut Vec::new(), false, &mut |n, _| {
            reads.record(n, None, None)
        });
    }
    for p in &c.states {
        if c.persists(&p.name) {
            reads.plain.insert(Name::Local(id, p.name.clone()));
        }
    }
}

// A shared literal binding must keep its value for non-style readers. Project
// the known alternatives only at a style use, evaluating its source once.
type Replacements = BTreeMap<Name, BTreeMap<String, String>>;

fn specialize(e: &mut Expr, id: usize, bound: &mut Vec<String>, changes: &Replacements) {
    let key = match e {
        Expr::Ident(n, _) if !bound.contains(n) => Some(Name::Local(id, n.clone())),
        Expr::Call(n, ..) => Some(Name::Function(n.clone())),
        _ => None,
    };
    if let Some(values) = key.and_then(|k| changes.get(&k)) {
        let span = e.span();
        let name = "$css".to_owned();
        let read = || Expr::Ident(name.clone(), span);
        let mut body = read();
        for (raw, css) in values {
            let test = Expr::Binary(
                BinOp::Eq,
                Box::new(read()),
                Box::new(Expr::Str(raw.clone(), span)),
                span,
            );
            body = Expr::Ternary(
                Box::new(test),
                Box::new(Expr::Str(css.clone(), span)),
                Box::new(body),
                span,
            );
        }
        *e = Expr::Let {
            name,
            value: Box::new(std::mem::replace(e, Expr::None(span))),
            body: Box::new(body),
            span,
        };
        return;
    }
    let results: Vec<_> = e
        .operands()
        .enumerate()
        .map(|(i, _)| result_operand(e, i))
        .collect();
    for ((child, names), result) in e.scoped_operands_mut().zip(results) {
        if !result {
            continue;
        }
        let depth = bound.len();
        bound.extend(names.iter().map(str::to_owned));
        specialize(child, id, bound, changes);
        bound.truncate(depth);
    }
}

fn specialize_view(nodes: &mut [Node], id: usize, bound: &mut Vec<String>, changes: &Replacements) {
    for n in nodes {
        if let Node::Element { attrs, .. } | Node::WithStyle { attrs, .. } = n {
            for a in attrs.iter_mut().filter(|a| tags::style(&a.name)) {
                specialize(&mut a.value, id, bound, changes);
            }
        }
        for (children, names) in n.scoped_child_lists_mut() {
            let depth = bound.len();
            bound.extend(names.iter().map(str::to_owned));
            specialize_view(children, id, bound, changes);
            bound.truncate(depth);
        }
    }
}

pub(super) fn rewrite(file: &mut File, tokens: &Tokens, out: &mut Rewritten) {
    let mut reads = Reads::default();
    bindings(file, |_, k, e| {
        if let Some(k) = k.filter(|_| mentions(e, &|_| true)) {
            reads.variables.insert(k);
        }
    });
    if reads.variables.is_empty() {
        return;
    }
    bindings(file, |id, key, e| {
        references(e, id, &mut Vec::new(), true, &mut |source, result| {
            reads.record(source, key.as_ref().filter(|_| result), None);
        });
    });
    for (id, c) in file
        .components
        .iter()
        .chain(file.members.as_ref())
        .enumerate()
    {
        view(&c.view, id, &mut Vec::new(), &mut reads);
        extra_reads(c, id, &mut reads);
    }
    reads.propagate();
    let mut changes = Replacements::new();
    bindings(file, |_, key, e| {
        let Some(k) = key else {
            return;
        };
        let Some(attr) = reads.style.get(&k) else {
            return;
        };
        if !mentions(e, &|_| true) {
            return;
        }
        let mut next = e.clone();
        let mut failed = None;
        value(&mut next, tokens, Mode::Row, out, &mut failed);
        if let Some((why, literal, span)) = failed {
            out.refused.push(refusal(attr, why, &literal, span, tokens));
        } else if !reads.plain.contains(&k) {
            *e = next;
        } else {
            for (raw, css) in e.walk().zip(next.walk()) {
                if let (Expr::Str(a, _), Expr::Str(b, _)) = (raw, css) {
                    if a != b {
                        changes
                            .entry(k.clone())
                            .or_default()
                            .insert(a.clone(), b.clone());
                    }
                }
            }
        }
    });
    if changes.is_empty() {
        return;
    }
    let mut queue: Vec<_> = changes.keys().cloned().collect();
    while let Some(key) = queue.pop() {
        for user in reads.users.get(&key).into_iter().flatten() {
            if reads.plain.contains(user) && reads.style.contains_key(user) {
                let incoming = changes[&key].clone();
                let values = changes.entry(user.clone()).or_default();
                let count = values.len();
                values.extend(incoming);
                if values.len() != count {
                    queue.push(user.clone());
                }
            }
        }
    }
    bindings(file, |id, key, e| {
        if key.is_some_and(|k| reads.style.contains_key(&k) && !reads.plain.contains(&k)) {
            specialize(e, id, &mut Vec::new(), &changes);
        }
    });
    for (id, c) in file
        .components
        .iter_mut()
        .chain(file.members.as_mut())
        .enumerate()
    {
        specialize_view(&mut c.view, id, &mut Vec::new(), &changes);
    }
}
