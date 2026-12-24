//! Call resolution during module scoping and after all declarations are merged.

use super::{walk, Kind, Rewriter, Scope, R, STATUS_CALLS};
use crate::{CollectionOp, Expr, FieldDefault, File, Span};
use std::collections::{BTreeMap, BTreeSet};

/// A call spelling a shape name builds it unless a file function takes that
/// name or an empty argument list refers to a binding in the current scope.
/// Named fields disambiguate a constructor even beside a local of that name.
pub fn record_call(args: &[Expr], file_fn: bool, bound: impl FnOnce() -> bool) -> bool {
    !file_fn && (!args.is_empty() || !bound())
}

#[derive(Default)]
pub(super) struct Defaults {
    fields: BTreeMap<String, Vec<(String, FieldDefault)>>,
    functions: BTreeSet<String>,
    generated_keys: BTreeMap<Span, String>,
}

pub(crate) fn fill_shape_field_defaults(file: &mut File) {
    let Some(vn) = file.vnext().filter(|v| !v.field_defaults.is_empty()) else {
        return;
    };
    let mut defaults = Defaults::default();
    for ((shape, field), value) in &vn.field_defaults {
        defaults
            .fields
            .entry(shape.clone())
            .or_default()
            .push((field.clone(), value.clone()));
    }
    defaults
        .functions
        .extend(file.fns.iter().map(|f| f.name.clone()));
    if let Some(collections) = &file.names.collections {
        for (span, write) in &collections.writes {
            if write.op == CollectionOp::Add {
                if let Some(decl) = collections
                    .declarations
                    .iter()
                    .find(|c| c.name == write.target)
                {
                    defaults.generated_keys.insert(*span, decl.key.clone());
                }
            }
        }
    }
    let scope = Scope::default();
    let mut rewriter = Rewriter::new(&scope, None);
    rewriter.defaults = Some(&defaults);
    walk(file, rewriter).expect("an empty scope refuses nothing");
}

impl Rewriter<'_> {
    pub(super) fn call(
        &mut self,
        name: &mut String,
        args: &mut Vec<Expr>,
        span: Span,
        command: Option<Span>,
    ) -> R {
        if let Some(defaults) = self.defaults {
            self.exprs(args)?;
            if let Some(fields) = defaults.fields.get(name) {
                if record_call(args, defaults.functions.contains(name), || self.local(name)) {
                    let key = command.and_then(|s| defaults.generated_keys.get(&s));
                    fill(args, span, fields, key);
                }
            }
            return Ok(());
        }
        if let Some(seen) = self.seen.as_deref_mut() {
            seen.called.insert(name.clone());
        }
        // Resolve an empty call before replacing a shape alias with its
        // program-wide name. A local handler keeps its own spelling.
        let target = self.scope.get(Kind::Call, name);
        if target.is_some_and(|to| self.scope.shapes.contains(to))
            && !record_call(args, false, || self.local(name))
        {
            return Ok(());
        }
        let declared = target.is_some();
        let roster = self.scope.roster.is_some_and(|f| f(name));
        // `pending` and `failed` are read before any `fn`, and `t`
        // before any but an action or prop of its name.
        let routing = name == "path" && target.is_none_or(|to| self.scope.shapes.contains(to));
        // `t` is the strings intrinsic unless a `fn t` is in the
        // program (this file's, renamed with it) or an action, prop or
        // inject of the name is the innermost binding.
        let intrinsic = routing
            || name == "formatId"
            || STATUS_CALLS.contains(&name.as_str())
            || (name == "t" && !declared && !self.callable_t());
        if !intrinsic && (declared || !(self.local(name) || roster)) {
            self.scope.rename(Kind::Call, name, span)?;
        }
        self.exprs(args)
    }
}

fn fill(
    args: &mut Vec<Expr>,
    span: Span,
    fields: &[(String, FieldDefault)],
    generated_key: Option<&String>,
) {
    // An add supplies its own key. An explicitly written key still reaches the type checker.
    let mut present = BTreeSet::new();
    present.extend(generated_key);
    for arg in args.iter() {
        let Expr::NamedArg(field, ..) = arg else {
            return;
        };
        present.insert(field);
    }
    let missing: Vec<_> = fields
        .iter()
        .filter(|(name, _)| !present.contains(name))
        .map(|(name, value)| Expr::NamedArg(name.clone(), Box::new(value.expression()), span))
        .collect();
    args.extend(missing);
}
