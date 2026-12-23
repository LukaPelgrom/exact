//! Derive inference and diagnostics over their free value dependencies.

use super::first_free;
use crate::{infer, ComponentTypes, Ref, Scope, Shapes, Sink, Ty, TypeError, Types};
use contract_syntax::{Component, Expr, Span, TemplatePart};

pub(super) struct Dependencies {
    reads: Vec<Vec<usize>>,
    order: Vec<usize>,
    cyclic: Vec<bool>,
}

impl Dependencies {
    pub(super) fn new(c: &Component) -> Self {
        let graph = contract_syntax::BindingDependencies::new(&c.derives);
        Self {
            cyclic: graph.cyclic(),
            reads: graph.reads,
            order: graph.order,
        }
    }

    /// Derives to a fixpoint, so order does not matter and `?` fills. Each is
    /// inferred after the derives it reads, and its type enters the scope at
    /// once, so a set without a cycle settles in one round (and one to confirm)
    /// rather than one round per link of a chain.
    pub(super) fn settle(&self, c: &Component, ct: &mut ComponentTypes, types: &Types) {
        if c.derives.is_empty() {
            return;
        }
        let first_derive = c.props.len() + c.injects.len() + c.states.len();
        let mut scope = types.component_scope(c, ct);
        for _round in 0..(c.derives.len() + 2) {
            let mut changed = false;
            for &i in &self.order {
                // An expression over a derive not yet typed (`current.ok` while
                // `current` is still `?`) waits for a later round; the strict
                // pass reports what never types.
                if let Ok(t) = infer(&c.derives[i].expr, &scope, &types.shapes) {
                    if t != ct.derives[i] {
                        scope.retype(first_derive + i, t.clone());
                        ct.derives[i] = t;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    pub(super) fn check(
        &self,
        c: &Component,
        ct: &mut ComponentTypes,
        scope: &mut Scope,
        types: &Types,
        sink: &mut Sink,
    ) {
        if c.derives.is_empty() {
            return;
        }
        let first_derive = c.props.len() + c.injects.len() + c.states.len();
        let mut results: Vec<_> = c
            .derives
            .iter()
            .map(|d| infer(&d.expr, scope, &types.shapes))
            .collect();
        let mut refused: Vec<_> = results
            .iter()
            .enumerate()
            .map(|(i, r)| r.is_err() || (self.cyclic[i] && matches!(r, Ok(t) if !t.is_complete())))
            .collect();
        for &i in &self.order {
            if !matches!(&results[i], Ok(t) if !t.is_complete()) || self.cyclic[i] {
                continue;
            }
            let untyped_state = first_free(&c.derives[i].expr, &|_, _| false, &mut |name| {
                matches!(scope.lookup(name), Some((Ref::Slot(_), t)) if !t.is_complete())
            }).is_some();
            if untyped_state || self.reads[i].iter().any(|&d| refused[d]) {
                refused[i] = true;
                continue;
            }
            let d = &c.derives[i];
            let (message, span) = match untyped_literal_in(&d.expr, scope, &types.shapes) {
                Some((literal, context, span)) => (format!(
                    "cannot infer what `{literal}` holds in `{}`: pair it with a typed arm (`match`/`?:`) or write it where {context} is declared",
                    d.name
                ), span),
                None => (format!("cannot infer the type of `{}`: its expression needs a typed value", d.name), d.span),
            };
            results[i] = Err(TypeError::new("type-cannot-infer", message, span));
            refused[i] = true;
        }
        // Report dependencies first so the sink drops consequential errors.
        for &i in &self.order {
            let d = &c.derives[i];
            match &results[i] {
                Err(e) => sink.push(e.clone()),
                Ok(t) if !t.is_complete() && self.cyclic[i] => sink.push(TypeError::new(
                    "type-derive-cycle",
                    format!(
                        "cannot infer the type of `{}`: it depends on itself through other derives",
                        d.name
                    ),
                    d.span,
                )),
                Ok(t) if !t.is_complete() && refused[i] => {}
                Ok(t) => {
                    if ct.derives[i] != *t {
                        scope.retype(first_derive + i, t.clone());
                        ct.derives[i] = t.clone();
                    }
                }
            }
        }
    }
}

fn untyped_literal_in(
    e: &Expr,
    scope: &Scope,
    shapes: &Shapes,
) -> Option<(&'static str, &'static str, Span)> {
    if infer(e, scope, shapes).is_ok_and(|t| t.is_complete()) {
        return None;
    }
    let part = |x: &Expr| untyped_literal_in(x, scope, shapes);
    match e {
        Expr::None(span) => Some(("none", "an `option<T>`", *span)),
        Expr::List(items, span) if items.is_empty() => Some(("[]", "a `T[]`", *span)),
        Expr::List(items, _) => items.iter().find_map(part),
        Expr::Some(x, _)
        | Expr::Member(x, _, _)
        | Expr::NamedArg(_, x, _)
        | Expr::Typed(x, _, _)
        | Expr::Unary(_, x, _)
        | Expr::ParseId { expr: x, .. } => part(x),
        Expr::EnumVariant { args, .. } => args.iter().find_map(part),
        Expr::RecordUpdate { base, fields, .. } => {
            part(base).or_else(|| fields.iter().find_map(part))
        }
        Expr::EnumMatch {
            subject,
            outcome,
            arms,
            ..
        } => {
            if let Some(found) = part(subject) {
                return Some(found);
            }
            let kind =
                crate::match_arms::classify(subject, outcome.as_deref(), scope, shapes).ok()?;
            for arm in arms {
                let mut inner = scope.clone();
                let locals: Vec<(String, Ref, Ty)> =
                    crate::match_arms::arm_bindings_lenient(&kind, &arm.pattern, shapes)
                        .into_iter()
                        .map(|(b, t)| (b, Ref::Local(0), t))
                        .collect();
                if !locals.is_empty() {
                    inner.push(locals);
                }
                if let Some(found) = untyped_literal_in(&arm.body, &inner, shapes) {
                    return Some(found);
                }
            }
            None
        }
        // A condition cannot supply the result's missing type.
        Expr::Ternary(_, a, b, _) => part(a).or_else(|| part(b)),
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => {
            let Ty::Option(item) = infer(subject, scope, shapes).ok()? else {
                return None;
            };
            let mut inner = scope.clone();
            inner.push(vec![(var.clone(), Ref::Local(0), *item)]);
            part(subject)
                .or_else(|| untyped_literal_in(some, &inner, shapes))
                .or_else(|| part(none))
        }
        Expr::Let {
            name, value, body, ..
        } => {
            let ty = infer(value, scope, shapes).ok()?;
            let mut inner = scope.clone();
            inner.push(vec![(name.clone(), Ref::Local(0), ty)]);
            part(value).or_else(|| untyped_literal_in(body, &inner, shapes))
        }
        Expr::Call(name, args, _) => {
            for arg in args {
                let found = if matches!(arg, Expr::Arrow { .. }) {
                    let (Ty::List(item) | Ty::BoundedList(item, _)) =
                        infer(args.first()?, scope, shapes).ok()?
                    else {
                        return None;
                    };
                    let (body, inner) = crate::lists::callback(name, arg, *item, scope).ok()?;
                    untyped_literal_in(body, &inner, shapes)
                } else {
                    part(arg)
                };
                if found.is_some() {
                    return found;
                }
            }
            None
        }
        Expr::Binary(_, a, b, _) => part(a).or_else(|| part(b)),
        Expr::Template(parts, _) => parts.iter().find_map(|p| match p {
            TemplatePart::Expr(x) => part(x),
            _ => None,
        }),
        Expr::OutcomeIs { subject, .. } => part(subject),
        Expr::Arrow { .. }
        | Expr::Ident(..)
        | Expr::Number(..)
        | Expr::Str(..)
        | Expr::Bool(..)
        | Expr::Hole(_) => None,
    }
}
