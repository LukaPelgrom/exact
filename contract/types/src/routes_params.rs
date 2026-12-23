//! Check the props and query defaults of a route (LLP 1212 D2).

use super::validate_typed_param;
use crate::{Sink, Ty, TypeError, Types};
use contract_syntax::{File, IdCarrier, RouteDecl, RouteParam, RouteParamKindAst, Span};
use std::collections::HashMap;

pub(crate) const MISTYPED: &str = "route-param-type";

pub(crate) fn check_params(
    file: &File,
    types: &Types,
    index: &HashMap<&str, usize>,
    sink: &mut Sink,
) {
    for row in file.routes.iter().flat_map(|r| &r.rows) {
        let target = row.component.as_deref().and_then(|name| index.get(name));
        let props = || {
            target.into_iter().flat_map(|&i| {
                file.components[i]
                    .props
                    .iter()
                    .zip(&types.components[i].props)
            })
        };
        // The sink keeps one diagnostic per span. Path parameters share a
        // span, as do a query parameter and its default.
        let mut refused: Vec<(Span, String)> = Vec::new();
        let mut refuse =
            |span, message: String| match refused.iter_mut().find(|(at, _)| *at == span) {
                Some((_, said)) => {
                    said.push_str(". ");
                    said.push_str(&message);
                }
                None => refused.push((span, message)),
            };
        for (prop, ty) in props() {
            if let Some(param) = row.param(&prop.name) {
                if !receives(param.kind, ty) {
                    refuse(param.span, mismatch(row, param, &prop.name, ty));
                }
            } else if let Some(message) = supplied(row, &prop.name, ty) {
                refuse(row.span, message);
            }
        }
        for query in &row.query_params {
            let Some(default) = &query.default_value else {
                continue;
            };
            // A same-named path capture can supply the prop instead.
            if default.is_empty()
                && props().any(|(p, ty)| p.name == query.name && holds_text(ty))
                && row
                    .param(&query.name)
                    .is_some_and(|p| p.is_query && p.span == query.span)
            {
                continue;
            }
            if let Err(why) = validate_typed_param(default, &query.kind, file) {
                let message = format!(
                    "`{}` on route `{}` cannot default to {default:?}: {why}",
                    query.name, row.name
                );
                refuse(query.span, message);
            }
        }
        for (span, message) in refused {
            sink.push(TypeError::new(MISTYPED, message, span));
        }
    }
}

/// The outlet decodes even a query parameter at the row's span. A type
/// error there can follow from a mismatch reported at the query's span.
pub(crate) fn mistyped_rows(file: &File, errors: &[TypeError]) -> Vec<Span> {
    let refused = |at: Span| errors.iter().any(|e| e.id == MISTYPED && e.span == at);
    (file.routes.iter().flat_map(|r| &r.rows))
        .filter(|row| refused(row.span) || row.query_params.iter().any(|q| refused(q.span)))
        .map(|row| row.span)
        .collect()
}

fn receives(kind: &RouteParamKindAst, ty: &Ty) -> bool {
    match ty {
        _ if holds_text(ty) => true,
        _ if is_number(ty) => numeric(kind),
        Ty::Bool => *kind == RouteParamKindAst::Bool,
        _ => false,
    }
}

fn holds_text(ty: &Ty) -> bool {
    matches!(ty, Ty::String | Ty::Id(_, IdCarrier::String) | Ty::Unknown)
}

fn is_number(ty: &Ty) -> bool {
    matches!(ty, Ty::Number | Ty::Id(_, IdCarrier::Number))
}

/// The outlet supplies these props when no parameter claims their name.
fn supplied(row: &RouteDecl, prop: &str, ty: &Ty) -> Option<String> {
    let (passed, fits) = match prop {
        "url" | "visitId" => ("string", holds_text(ty)),
        "entry" => {
            let entry = matches!(ty, Ty::Record(name) if name == "Entry");
            ("Entry", entry || *ty == Ty::Unknown)
        }
        _ => return None,
    };
    (!fits).then(|| {
        format!(
            "`{}` takes `{prop}: {ty}`, but route `{}` passes `{prop}` as `{passed}`: declare `{prop}: {passed}`",
            row.component.as_deref().unwrap_or_default(),
            row.name
        )
    })
}

fn numeric(kind: &RouteParamKindAst) -> bool {
    matches!(
        kind,
        RouteParamKindAst::SafeUint | RouteParamKindAst::SafeInt
    )
}

fn mismatch(row: &RouteDecl, param: RouteParam, prop: &str, ty: &Ty) -> String {
    let (kind, value) = match param.kind {
        RouteParamKindAst::Text => ("string", "string"),
        RouteParamKindAst::SafeUint => ("uint", "number"),
        RouteParamKindAst::SafeInt => ("int", "number"),
        RouteParamKindAst::Bool => ("bool", "bool"),
        RouteParamKindAst::Enum(name) => (name.as_str(), "string"),
    };
    let name = format!("{}{prop}", if param.is_query { "" } else { ":" });
    let held = match ty {
        Ty::Option(held) => &**held,
        _ => ty,
    };
    let wanted = match held {
        _ if is_number(held) && !numeric(param.kind) => Some("uint"),
        Ty::Bool if *param.kind != RouteParamKindAst::Bool => Some("bool"),
        _ => None,
    };
    let optional = matches!(ty, Ty::Option(_));
    let fix = match (wanted, held) {
        (Some(wanted), Ty::Id(entity, _)) if optional => format!(
            "write `{name}: {wanted}` and declare `{prop}: {held}`, or declare `{prop}: Id<{entity}>`"
        ),
        (Some(wanted), Ty::Id(entity, _)) => {
            format!("write `{name}: {wanted}`, or declare `{prop}: Id<{entity}>`")
        }
        (Some(wanted), _) if optional => {
            format!("write `{name}: {wanted}`, and declare `{prop}: {held}`")
        }
        (Some(wanted), _) => format!("write `{name}: {wanted}`, or declare `{prop}: {value}`"),
        (None, Ty::Id(entity, IdCarrier::String)) => format!("declare `{prop}: Id<{entity}>`"),
        (None, _) if receives(param.kind, held) => format!("declare `{prop}: {held}`"),
        (None, _) => format!("declare `{prop}: {value}`"),
    };
    let why = match (ty, param.kind) {
        (Ty::Option(_), _) => "a route always passes a value; ",
        (_, RouteParamKindAst::Enum(_)) if wanted.is_none() => {
            "a route passes an enum parameter as text; "
        }
        _ => "",
    };
    format!(
        "`{}` takes `{prop}: {ty}`, but `{name}` on route `{}` is a `{kind}`: {why}{fix}",
        row.component.as_deref().unwrap_or_default(),
        row.name
    )
}
