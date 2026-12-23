//! The parser wraps each chain in `some` before it knows the field types.
//! Keep an optional field as it is and unwrap it for the next step (LLP 1218.000 D2).

use super::{err, err_for_type, held, infer, Scope, Shapes, Ty, TypeError};
use contract_syntax::{Expr, Span};
use std::collections::BTreeMap;

/// Whether each field is optional. Copies of a fragment share the field's
/// span, so Plan and Lean need one answer across all its uses.
pub(crate) type OptionalReads = BTreeMap<Span, bool>;

impl Shapes {
    /// Replace the parser's `some(v.a.b…)` when a field is optional. Each
    /// optional receiver opens a match whose arm reads all subsequent required
    /// fields. A final optional field is already the result.
    pub fn expand_optional_chain(&self, value: &Expr) -> Option<Box<Expr>> {
        if !value.in_optional_chain() {
            return None;
        }
        let reads = self.optional_reads.lock().ok()?;
        let mut fields = Vec::new();
        let mut base = value;
        while let Expr::Member(obj, name, span) = base {
            fields.push((name, *span, *reads.get(span)?));
            base = obj;
        }
        if !fields.iter().any(|(_, _, optional)| *optional) {
            return None;
        }

        let mut subjects = Vec::new();
        let mut read = Box::new(base.clone());
        while let Some((name, span, optional)) = fields.pop() {
            read = Box::new(Expr::Member(read, name.clone(), span));
            if optional && !fields.is_empty() {
                subjects.push(read);
                read = Box::new(Expr::Ident(Expr::OPT_BINDER.into(), span));
            } else if !optional && fields.is_empty() {
                read = Box::new(Expr::Some(read, span));
            }
        }
        for subject in subjects.into_iter().rev() {
            let span = subject.span();
            read = Box::new(Expr::Match {
                subject,
                var: Expr::OPT_BINDER.into(),
                some: read,
                none: Box::new(Expr::None(span)),
                span,
            });
        }
        Some(read)
    }
}

/// Only a generated `some` can pass an option through unchanged.
pub(crate) fn some(value: &Expr, scope: &Scope, shapes: &Shapes) -> Result<Ty, TypeError> {
    let t = infer(value, scope, shapes)?;
    if matches!(t, Ty::Option(_)) && value.in_optional_chain() {
        return Ok(t);
    }
    held::value(&t, value, "`some(…)`")?;
    Ok(Ty::Option(Box::new(t)))
}

/// Whether `value` is an option that `?.` read, which `some(value)` keeps.
pub(crate) fn is_option(value: &Expr, scope: &Scope, shapes: &Shapes) -> bool {
    value.in_optional_chain() && matches!(infer(value, scope, shapes), Ok(Ty::Option(_)))
}

/// The type of `field`, which `?.` reads at `span` from a value of type `of`.
pub(crate) fn field(of: &Ty, field: &str, span: Span, shapes: &Shapes) -> Result<Ty, TypeError> {
    let (held, optional) = match of {
        Ty::Option(held) => (&**held, true),
        held => (held, false),
    };
    let Ty::Record(shape) = held else {
        return err_for_type(
            held,
            "type-not-a-record",
            format!(
                "`?.` reads a record's field, and `{held}` has none{}",
                contract_syntax::idioms::optional_call_fix(field)
            ),
            span,
        );
    };
    let Some((_, ty)) = shapes.field(shape, field) else {
        return Err(shapes.unknown_field(shape, field, span));
    };
    let declared = matches!(ty, Ty::Option(_));
    if let Ok(mut reads) = shapes.optional_reads.lock() {
        if *reads.entry(span).or_insert(declared) != declared {
            return err(
                "type-argument",
                format!("`?.{field}` reads an optional field in one use and a required field in another. Pass the field to the fragment as an option."),
                span,
            );
        }
    }
    Ok(match optional && !declared {
        true => Ty::Option(Box::new(ty.clone())),
        false => ty.clone(),
    })
}
