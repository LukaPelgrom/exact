//! The route rows a press loader matches a destination against.
use crate::plan::Plan;
use std::collections::BTreeMap;

pub(super) struct PressRows {
    pub(super) manifest: String,
    pub(super) sources: BTreeMap<String, usize>,
    pub(super) aliases: bool,
    pub(super) single: bool,
}

pub(super) fn press_rows(
    plan: &Plan,
    templates: &BTreeMap<String, String>,
    redirects: bool,
) -> PressRows {
    let mut rows = Vec::new();
    let mut sources = BTreeMap::new();
    let mut addresses = BTreeMap::new();
    let routes = plan.routes.iter();
    let matching = routes.clone().filter(|route| !route.notfound);
    let fallback = routes.filter(|route| route.notfound).take(1);
    // Matching retains the declared order. Aliases share the first row for their address.
    for route in matching.chain(fallback) {
        let name = plan.str(route.name);
        let path = &templates[name];
        let parts = if route.notfound {
            serde_json::Value::Null
        } else {
            serde_json::json!(crate::routes::codec::pattern_literals(
                plan.str(route.pattern)
            ))
        };
        let index = *addresses.entry(path).or_insert(rows.len());
        let address = if index == rows.len() {
            serde_json::json!(path)
        } else {
            serde_json::json!(index)
        };
        sources.insert(name.to_string(), index);
        rows.push([parts, address]);
    }
    let aliases = rows.len() > addresses.len();
    let rows = crate::sanitize::escape_inline_script(&serde_json::to_string(&rows).unwrap());
    PressRows {
        manifest: format!("{} rows={rows};", if redirects { "let" } else { "const" }),
        sources,
        aliases,
        single: addresses.len() == 1,
    }
}
