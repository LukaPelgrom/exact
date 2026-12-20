use contract_types::routes::under_prefix;
use serde_json::Value;

/// Keep the route restrictions identical for checking and publication.
pub fn reserved_literals_refusal(plan: &exact_plan::Plan) -> Option<&'static str> {
    if !plan.route_params.is_empty() || !plan.redirects.is_empty() {
        return Some(
            "web_routes.reserved_literals requires routes without typed parameters or redirects",
        );
    }
    let rows = plan.routes.iter().filter(|r| !r.notfound);
    let static_pages = rows
        .clone()
        .any(|r| plan.str(r.pages) == exact_plan::STATIC_PAGES);
    (static_pages && exact_route::loc::overlapping_captures(rows.map(|r| plan.str(r.pattern))))
        .then_some(
            "With static pages, web_routes.reserved_literals requires disjoint capture patterns",
        )
}

/// Read the prefixes shared by Contract checking and publication.
pub fn external_paths(manifest: &Value) -> Result<Vec<String>, String> {
    let Some(entries) = manifest["web_routes"].get("external_paths") else {
        return Ok(Vec::new());
    };
    let invalid = "Use root-relative paths with unreserved segments in web_routes.external_paths";
    let paths: Vec<String> = serde::Deserialize::deserialize(entries).map_err(|_| invalid)?;
    for (index, path) in paths.iter().enumerate() {
        let tail = path.strip_prefix('/').ok_or(invalid)?;
        let root = tail.split('/').next().unwrap();
        if tail.split('/').any(|s| !exact_route::loc::plain_literal(s))
            || root.starts_with("__exact")
            || matches!(
                root,
                ".exact"
                    | "_exact"
                    | ".well-known"
                    | "assets"
                    | "regions"
                    | "routes"
                    | "worlds"
                    | "drawers"
                    | "exact-pkg"
                    | "exact-app-modules"
                    | "head"
                    | "snapshots"
                    | "index.html"
                    | "404.html"
                    | "routes.json"
            )
        {
            return Err(format!(
                "Remove reserved or invalid web_routes.external_paths entry {path:?}"
            ));
        }
        if paths[..index]
            .iter()
            .any(|p| under_prefix(p, path) || under_prefix(path, p))
        {
            return Err(format!(
                "Remove overlapping web_routes.external_paths entry {path:?}"
            ));
        }
    }
    for url in [&manifest["web_entries"], &manifest["web"]["url_states"]]
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_str)
    {
        let path = url.split(['?', '#']).next().unwrap();
        if paths.iter().any(|prefix| under_prefix(path, prefix)) {
            return Err(format!(
                "Remove {url} from static publication or web_routes.external_paths"
            ));
        }
    }
    Ok(paths)
}

pub(crate) fn admit_external_paths(
    file: &mut contract_syntax::File,
    manifest: &Value,
) -> Result<(), String> {
    let paths = external_paths(manifest)?;
    if paths.is_empty() {
        return Ok(());
    }
    if let Some(routes) = &file.routes {
        let patterns = routes
            .rows
            .iter()
            .filter(|r| !r.notfound)
            .map(|r| {
                let document = manifest["web_routes"]["client_shell"] != true
                    && (!r.pattern.split('/').any(|p| p.starts_with(':'))
                        || r.fields.iter().any(|f| f.name == "pages"));
                (&r.pattern, document)
            })
            .chain(routes.redirects.iter().map(|r| (&r.from_pattern, false)));
        for (pattern, document) in patterns {
            if paths.iter().any(|prefix| {
                let mut parts = pattern
                    .split('/')
                    .skip(1)
                    .chain(document.then_some("index.html"));
                prefix.split('/').skip(1).all(|s| {
                    parts.next().is_some_and(|p| {
                        p.starts_with(':') || exact_route::loc::fragment_id(p).as_deref() == Some(s)
                    })
                })
            }) {
                return Err(format!(
                    "Remove the web_routes.external_paths prefix that overlaps {pattern}"
                ));
            }
        }
    }
    file.names.vnext_mut().external_paths = paths;
    Ok(())
}
