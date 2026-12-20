//! Route `pages=` typechecking (`LLP 1048.000` D2, `LLP 1235` D1):
//! distinguishes legacy external `pages=source(lit...)` calls from pure
//! compile-time `pages=<expr>` expressions of type `string[]`.

use crate::{err, infer, record_source, ComponentTypes, Scope, Shapes, Ty, TypeError};
use contract_syntax::{Attr, Expr, File, RouteDecl, RouteParamKindAst};

/// Whether a route's `pages=` expression names an external data source
/// (`pages=source(lit...)`) rather than a pure compile-time Contract expression
/// (`LLP 1235` D1).
pub fn is_external_pages_call(expr: &Expr, shapes: &Shapes) -> bool {
    let Expr::Call(name, _, _) = expr else {
        return false;
    };
    !shapes.fns.contains_key(name)
        && !shapes.static_data.contains_key(name)
        && !shapes.map.contains_key(name)
        && !shapes.tagged_enums.contains_key(name)
        && exact_plan::Stdlib::from_name(name).is_none()
        && !contract_syntax::scope::STATUS_CALLS.contains(&name.as_str())
        && !matches!(name.as_str(), "path" | "t" | "formatId")
}

/// A route's `pages=` (LLP 1048.000 D2, LLP 1048.003 D5, LLP 1235 D1): either a
/// pure compile-time expression of type `string[]` (evaluated once at compile time)
/// or an external data-source call over literal arguments (`pages=source(...)`).
pub(crate) fn pages_source(
    row: &RouteDecl,
    field: &Attr,
    ct: &mut ComponentTypes,
    root_scope: &Scope,
    shapes: &Shapes,
) -> Result<(), TypeError> {
    let params = row
        .pattern
        .split('/')
        .filter(|s| s.starts_with(':'))
        .count();
    if params != 1 {
        return err(
            "type-route-pages",
            format!(
                "`pages=` lists the values of one parameter; route `{}` has {params}",
                row.name
            ),
            field.span,
        );
    }
    if is_external_pages_call(&field.value, shapes) {
        let Expr::Call(source, args, _) = &field.value else {
            unreachable!();
        };
        let mut param_tys = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            let ty = match arg {
                Expr::Number(..) => Ty::Number,
                Expr::Str(..) => Ty::String,
                Expr::Bool(..) => Ty::Bool,
                other => {
                    return err(
                        "type-route-pages",
                        format!(
                            "`pages=`'s arguments are values, asked once (route `{}`)",
                            row.name
                        ),
                        other.span(),
                    )
                }
            };
            let declared = crate::declared::argument(arg, i, source, &ty, root_scope, shapes);
            param_tys.push(declared.unwrap_or(ty));
        }
        crate::account::other(source, field.span)?;
        let list = Ty::List(Box::new(Ty::String));
        return record_source(ct, source, param_tys, list, field.span);
    }

    // Pure compile-time `pages=<expr>` (`LLP 1235` D1): check in empty top-level pure scope
    // (`data`, `fn`, `shape`, `enum`, stdlib — never component `state`, `derive`, `resource`,
    // `mutation`, or router `nav`).
    let pure_scope = Scope::default();
    let ty = match infer(&field.value, &pure_scope, shapes) {
        Ok(ty) => ty,
        Err(e) if e.id == "type-unknown-name" => {
            if let Some(impure_name) = first_impure_ident(&field.value, root_scope) {
                return err(
                    "type-route-pages-impure",
                    format!(
                        "`pages=` on route `{}` cannot read component member `{impure_name}`: `pages=` must be a pure compile-time expression over literals, `data`, `fn`, and stdlib",
                        row.name
                    ),
                    e.span,
                );
            }
            return Err(e);
        }
        Err(e) => return Err(e),
    };
    let expected = Ty::List(Box::new(Ty::String));
    let ok = match &ty {
        Ty::List(elem) | Ty::BoundedList(elem, _) => {
            matches!(**elem, Ty::String | Ty::Enum(_) | Ty::Unknown)
        }
        _ => false,
    };
    if !ok {
        return err(
            "type-route-pages",
            format!(
                "`pages=` on route `{}` must have type `{expected}`, given `{ty}`",
                row.name
            ),
            field.value.span(),
        );
    }
    Ok(())
}

fn first_impure_ident<'a>(expr: &'a Expr, root_scope: &Scope) -> Option<&'a str> {
    fn walk<'a>(e: &'a Expr, root_scope: &Scope, bound: &mut Vec<&'a str>) -> Option<&'a str> {
        if let Expr::Ident(name, _) = e {
            if !bound.contains(&name.as_str()) && root_scope.lookup(name).is_some() {
                return Some(name.as_str());
            }
        }
        for (child, binds) in e.scoped_operands() {
            let start = bound.len();
            bound.extend(binds.iter());
            if let Some(hit) = walk(child, root_scope, bound) {
                return Some(hit);
            }
            bound.truncate(start);
        }
        None
    }
    walk(expr, root_scope, &mut Vec::new())
}

/// Check a concrete page or example URL against its declared capture type.
pub fn validate_typed_param(
    raw: &str,
    kind: &RouteParamKindAst,
    file: &File,
) -> Result<(), String> {
    match kind {
        RouteParamKindAst::Text => Ok(()),
        RouteParamKindAst::SafeUint => {
            if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
                return Err("expected non-negative safe integer (`uint`)".into());
            }
            if raw.len() > 1 && raw.starts_with('0') {
                return Err("`uint` parameter cannot have leading zeroes".into());
            }
            let n: u64 = raw
                .parse()
                .map_err(|_| "expected non-negative safe integer (`uint`)".to_string())?;
            if n > 9_007_199_254_740_991 {
                return Err("exceeds JavaScript safe integer maximum (`2^53 - 1`)".into());
            }
            Ok(())
        }
        RouteParamKindAst::SafeInt => {
            let digits = raw.strip_prefix('-').unwrap_or(raw);
            if digits.is_empty()
                || !digits.bytes().all(|b| b.is_ascii_digit())
                || raw == "-0"
                || (digits.len() > 1 && digits.starts_with('0'))
            {
                return Err("expected canonical safe integer (`int`)".into());
            }
            let n: i64 = raw
                .parse()
                .map_err(|_| "expected canonical safe integer (`int`)".to_string())?;
            if !(-9_007_199_254_740_991..=9_007_199_254_740_991).contains(&n) {
                return Err(
                    "exceeds JavaScript safe integer range (`-(2^53-1)..=(2^53-1)`)".into(),
                );
            }
            Ok(())
        }
        RouteParamKindAst::Bool if matches!(raw, "true" | "false") => Ok(()),
        RouteParamKindAst::Bool => Err("expected `true` or `false` (`bool`)".into()),
        RouteParamKindAst::Enum(ename) => {
            let allowed: Vec<&str> = file
                .enums
                .iter()
                .find(|e| e.name == *ename)
                .map(|e| e.variants.iter().map(|v| v.name.as_str()).collect())
                .unwrap_or_default();
            if allowed.contains(&raw) {
                Ok(())
            } else {
                Err(format!(
                    "not a variant of enum `{ename}` (expected one of: {})",
                    allowed.join(", ")
                ))
            }
        }
    }
}
