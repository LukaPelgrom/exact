use super::*;

pub(super) fn check(row: &contract_syntax::RouteDecl) -> Result<(), TypeError> {
    for field in &row.fields {
        let name = field.name.as_str();
        let boolean = matches!(
            name,
            "edgeAttached" | "scrollExpands" | "widthFollowsPreferredContentSize"
        );
        if boolean || name == "undimmed" {
            let valid = match &field.value {
                Expr::Bool(_, _) => boolean,
                Expr::Str(stop, _) if !boolean && !stop.is_empty() =>
                    row.fields.iter().any(|f| f.name == "detents" && matches!(&f.value, Expr::Str(raw, _)
                        if raw.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|w| *w == stop).count() == 1)),
                _ => false,
            };
            if !valid
                || row.notfound
                || row.split
                || !matches!(
                    row.presentation.as_deref(),
                    Some("modal" | "modal-on-compact")
                )
            {
                let value = if boolean {
                    "a boolean"
                } else {
                    "a unique declared detent"
                };
                return err(
                    "route-sheet-options",
                    format!("use {value} for `{name}` on a modal or modal-on-compact route (route `{}`)", row.name),
                    field.span,
                );
            }
        }
        if field.name == "sizing" {
            if row.notfound
                || row.split
                || !matches!(
                    row.presentation.as_deref(),
                    Some("modal" | "modal-on-compact")
                )
                || !matches!(&field.value, Expr::Str(s, _) if matches!(s.as_str(), "form" | "page"))
            {
                return err(
                        "route-sizing",
                        format!("use one `sizing=\"form\"` or `sizing=\"page\"` on a modal or modal-on-compact route (route `{}`)", row.name),
                        field.span,
                    );
            }
        }
        if field.name == "detents" {
            let is_modal = matches!(
                row.presentation.as_deref(),
                Some("modal" | "modal-on-compact" | "inspector")
            );
            if row.notfound || row.split || !is_modal {
                return err(
                        "route-detents",
                        format!(
                            "`detents=` belongs only on a `modal` or `modal-on-compact` route (route `{}`)",
                            row.name
                        ),
                        field.span,
                    );
            }
            let Expr::Str(raw, _) = &field.value else {
                return err(
                    "route-detents",
                    format!(
                        "`detents=` on route `{}` must be a string literal (e.g. \"medium,large\")",
                        row.name
                    ),
                    field.span,
                );
            };
            let words: Vec<&str> = raw
                .split(|c: char| c == ',' || c.is_ascii_whitespace())
                .filter(|w| !w.is_empty())
                .collect();
            let valid_detent = |w: &str| {
                matches!(w, "large" | "medium" | "fit-content")
                    || w.parse::<f64>().is_ok_and(|h| h.is_finite() && h > 0.0)
                    || w.strip_suffix('%').is_some_and(|p| {
                        p.parse::<f64>()
                            .is_ok_and(|p| p.is_finite() && p > 0.0 && p <= 100.0)
                    })
            };
            if words.is_empty() || !words.iter().all(|w| valid_detent(w)) {
                return err(
                        "route-detents",
                        format!(
                            "invalid `detents=\"{raw}\"` on route `{}`: use `medium`, `large`, `fit-content`, a positive height, or a percentage (1%..=100%)",
                            row.name
                        ),
                        field.span,
                    );
            }
        }
    }
    Ok(())
}
