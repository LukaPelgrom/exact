//! Compile-time evaluation and validation of pure route `pages=<expr>` clauses (`LLP 1235` D1/D2).
//!
//! Compiles each pure `pages=<expr>` through `contract_lower::compile_route_pages_plan`,
//! evaluates it once through canonical `exact-core-eval` (`PureAssertScope`), and enforces:
//! - Valid non-empty URL path segments (`route-pages-invalid-segment`)
//! - Typed `:param` conformance (`route-pages-param-type`)
//! - Duplicate detection after canonical encoding and NFD case-folding (`route-pages-duplicate`)
//! - Output path collision detection (`route-pages-collision`)
//! - Per-route (`4_096`) and per-app (`16_384`) static page caps (`route-pages-limit`)

use crate::vnext::PureAssertScope;
use crate::CompileError;
use contract_syntax::Span;
use contract_types::Checked;
use exact_plan::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Maximum statically enumerated pages for a single route (`LLP 1235` D1).
pub(crate) const MAX_STATIC_PAGES_PER_ROUTE: usize = 4_096;
/// Maximum total statically enumerated pages across an entire app (`LLP 1235` D1).
pub(crate) const MAX_STATIC_PAGES_TOTAL: usize = 16_384;

/// Evaluate and validate every pure `pages=<expr>` route in `checked`, returning
/// `Ok(None)` when no route declares a pure `pages=` expression or `Ok(Some(map))`
/// mapping `route_name -> validated slugs`.
pub(crate) fn eval_route_pages(
    checked: &Checked<'_>,
) -> Result<Option<BTreeMap<String, Vec<String>>>, Vec<CompileError>> {
    let Some((plan, items)) = contract_lower::compile_route_pages_plan(checked)
        .map_err(|errs| errs.into_iter().map(CompileError::from).collect::<Vec<_>>())?
    else {
        return Ok(None);
    };

    let file = checked.file;
    let Some(routes) = &file.routes else {
        return Ok(None);
    };

    // Collect canonical NFD-folded literal route output paths AND literal redirect
    // patterns for collision checks (`LLP 1235` D1/D2: a retired-slug redirect must
    // remain disjoint from every active enumerated slug!).
    let mut literal_paths: BTreeMap<String, String> = BTreeMap::new();
    for row in &routes.rows {
        if row.notfound || row.pattern.split('/').any(|s| s.starts_with(':')) {
            continue;
        }
        let canon = exact_route::canonical(&row.pattern);
        literal_paths.insert(folded(&canon), row.name.clone());
    }
    let mut literal_redirects: BTreeSet<String> = BTreeSet::new();
    for rd in &routes.redirects {
        if rd.from_pattern.split('/').any(|s| s.starts_with(':')) {
            continue;
        }
        let canon = exact_route::canonical(&rd.from_pattern);
        literal_redirects.insert(folded(&canon));
    }

    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut errors: Vec<CompileError> = Vec::new();
    let mut total_pages: usize = 0;

    let mut page_owners = BTreeMap::new();
    for item in &items {
        let steps = match exact_core_eval::lower(plan.code(item.code)) {
            Ok(s) => s,
            Err(err) => {
                errors.push(pages_err(
                    "route-pages-eval",
                    format!(
                        "failed to decode `pages=` bytecode on route `{}`: {err}",
                        item.route_name
                    ),
                    item.span,
                ));
                continue;
            }
        };
        let mut scope = PureAssertScope::new(&plan);
        let value = match exact_core_eval::run(&steps, &plan, &mut scope) {
            Ok(v) => v,
            Err(trap) => {
                errors.push(pages_err(
                    "route-pages-eval",
                    format!(
                        "`pages=` on route `{}` trapped during compile-time evaluation: {trap:?}",
                        item.route_name
                    ),
                    item.span,
                ));
                continue;
            }
        };
        let Value::List(list) = value else {
            errors.push(pages_err(
                "type-route-pages",
                format!(
                    "`pages=` on route `{}` must evaluate to a list of strings",
                    item.route_name
                ),
                item.span,
            ));
            continue;
        };
        if list.len() > MAX_STATIC_PAGES_PER_ROUTE {
            errors.push(pages_err(
                "route-pages-limit",
                format!(
                    "`pages=` on route `{}` produced {} pages, exceeding the per-route limit of {MAX_STATIC_PAGES_PER_ROUTE}",
                    item.route_name,
                    list.len()
                ),
                item.span,
            ));
            continue;
        }
        total_pages = total_pages.saturating_add(list.len());
        if total_pages > MAX_STATIC_PAGES_TOTAL {
            errors.push(pages_err(
                "route-pages-limit",
                format!(
                    "static `pages=` routes exceed the app total limit of {MAX_STATIC_PAGES_TOTAL} pages (reached at route `{}`)",
                    item.route_name
                ),
                item.span,
            ));
            continue;
        }

        let row = routes.rows.iter().find(|r| r.name == item.route_name);
        let param_kind = row.and_then(|r| r.path_params.first().map(|p| &p.kind));
        let mut slugs: Vec<String> = Vec::with_capacity(list.len());

        for (idx, elem) in list.iter().enumerate() {
            let Some(raw) = elem.as_str() else {
                errors.push(pages_err(
                    "type-route-pages",
                    format!(
                        "`pages=` on route `{}` produced a non-string value at index {idx}",
                        item.route_name
                    ),
                    item.span,
                ));
                continue;
            };
            if let Err(msg) = validate_segment(raw) {
                errors.push(pages_err(
                    "route-pages-invalid-segment",
                    format!(
                        "`pages=` on route `{}` item {idx} ({raw:?}): {msg}",
                        item.route_name
                    ),
                    item.span,
                ));
                continue;
            }
            if let Some(kind) = param_kind {
                if let Err(msg) = contract_types::routes::validate_typed_param(raw, kind, file) {
                    errors.push(pages_err(
                        "route-pages-param-type",
                        format!(
                            "`pages=` on route `{}` item {idx} ({raw:?}): {msg}",
                            item.route_name
                        ),
                        item.span,
                    ));
                    continue;
                }
            }
            let Ok(encoded) = exact_route::encode_route_segment(raw) else {
                errors.push(pages_err(
                    "route-pages-invalid-segment",
                    format!(
                        "`pages=` on route `{}` item {idx} ({raw:?}) is not a valid URL segment",
                        item.route_name
                    ),
                    item.span,
                ));
                continue;
            };
            let concrete_url = substitute_single_param(&item.pattern, &encoded);
            let canon_url = exact_route::canonical(&concrete_url);
            let folded_url = folded(&canon_url);
            if let Some(other_route) = literal_paths.get(&folded_url) {
                errors.push(pages_err(
                    "route-pages-collision",
                    format!(
                        "`pages=` on route `{}` produces `{canon_url}`, which collides with literal route `{other_route}`",
                        item.route_name
                    ),
                    item.span,
                ));
                continue;
            }
            if literal_redirects.contains(&folded_url) {
                errors.push(pages_err(
                    "route-pages-collision",
                    format!(
                        "`pages=` on route `{}` produces `{canon_url}`, which collides with a declared `redirect`",
                        item.route_name
                    ),
                    item.span,
                ));
                continue;
            }
            if let Some(owner) = page_owners.get(&folded_url) {
                let (id, message) = if *owner == item.route_name.as_str() {
                    ("route-pages-duplicate", format!(
                        "`pages=` on route `{owner}` contains duplicate or case-colliding segment {raw:?} (`{canon_url}`)"
                    ))
                } else {
                    ("route-pages-collision", format!(
                        "`pages=` on route `{}` produces `{canon_url}`, which collides with a page of route `{owner}`",
                        item.route_name
                    ))
                };
                errors.push(pages_err(id, message, item.span));
                continue;
            }
            page_owners.insert(folded_url, item.route_name.as_str());
            slugs.push(raw.to_owned());
        }
        out.insert(item.route_name.clone(), slugs);
    }

    if errors.is_empty() {
        let mut table = contract_types::routes::table(routes);
        for route in &mut table.routes {
            route.allowed_values = out.get(&route.name).cloned();
        }
        contract_types::routes::check_table(file, &table)
            .map_err(|e| vec![CompileError::from(e)])?;
        Ok(Some(out))
    } else {
        Err(errors)
    }
}

/// Apply validated static `pages=` slugs to `plan` directly (or via a cloned `File`
/// during lowering) — helper for `validate_segment`.
fn validate_segment(raw: &str) -> Result<(), &'static str> {
    if raw.is_empty() {
        return Err("path segment cannot be empty");
    }
    if matches!(raw, "." | "..") {
        return Err("path segment cannot be `.` or `..`");
    }
    if raw.contains(['/', '\\', '?', '#', '\0']) {
        return Err("path segment cannot contain `/`, `\\`, `?`, `#`, or NUL");
    }
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err("path segment cannot contain ASCII control characters");
    }
    // Also reject percent-encoded dot-segments that WHATWG URL normalization collapses.
    if matches!(
        raw.to_ascii_lowercase().as_str(),
        "%2e" | ".%2e" | "%2e." | "%2e%2e"
    ) {
        return Err("path segment cannot be a dot segment");
    }
    Ok(())
}

fn substitute_single_param(pattern: &str, encoded: &str) -> String {
    pattern
        .split('/')
        .map(|seg| if seg.starts_with(':') { encoded } else { seg })
        .collect::<Vec<_>>()
        .join("/")
}

/// Canonical caseless key matching `web/src/output.rs::folded`: `NFD(casefold(NFD(s)))`.
fn folded(name: &str) -> String {
    let nfd = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    let fold = icu_casemap::CaseMapper::new();
    nfd.normalize(&fold.fold_string(&nfd.normalize(name)))
        .into_owned()
}

fn pages_err(id: &str, message: String, span: Span) -> CompileError {
    CompileError {
        pass: "routes",
        id: id.into(),
        message,
        span,
        file: None,
        related: Box::new([]),
    }
}
