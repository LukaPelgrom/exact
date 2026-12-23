//! The document owns metadata; embedded mounts never write it (LLP 1172.011 E14).
use crate::control_emission::pick;
use crate::plan::Plan;
use crate::projection::props;
use exact_kernel_style::PropId;
use std::collections::BTreeSet;

// Cold HTML and the live updater share the field, element, selector and value attribute.
const TAGS: [(PropId, [&str; 5]); 4] = [
    (
        PropId::HeadDescription,
        ["description", "meta", "name", "description", "content"],
    ),
    (
        PropId::HeadImage,
        ["image", "meta", "property", "og:image", "content"],
    ),
    (
        PropId::HeadCanonical,
        ["canonical", "link", "rel", "canonical", "href"],
    ),
    (
        PropId::HeadRobots,
        ["robots", "meta", "name", "robots", "content"],
    ),
];

pub(crate) fn field(id: PropId) -> Option<&'static str> {
    match id {
        PropId::HeadTitle => Some("title"),
        PropId::HeadStatus => Some("status"),
        _ => TAGS
            .iter()
            .find(|(prop, _)| *prop == id)
            .map(|(_, row)| row[0]),
    }
}

pub(crate) fn validate(id: PropId, value: Option<&str>) -> Result<(), String> {
    match (id, value) {
        (PropId::HeadCanonical, Some(url)) => props::href_url(url),
        (PropId::HeadImage, Some(url)) => props::image_url(url),
        _ if field(id).is_some() => Ok(()),
        _ => Err(format!(
            "head property {} needs its document projection",
            id.name()
        )),
    }
}

pub(crate) fn expression(plan: &Plan, id: PropId, value: String) -> Result<String, String> {
    if !matches!(id, PropId::HeadCanonical | PropId::HeadImage) {
        return Ok(value);
    }
    if let Ok(url) = serde_json::from_str::<String>(&value) {
        validate(id, Some(&url))?;
        Ok(value)
    } else {
        let mut rows = plan.facts.live_rows.borrow_mut();
        Ok(if id == PropId::HeadImage {
            rows.image(&value)
        } else {
            rows.href(&value)
        })
    }
}

pub(crate) fn tags(head: &exact_plan_kernel_helpers::head::Head) -> String {
    use std::fmt::Write;
    let mut tags = String::new();
    for (field, value) in head.fields() {
        let Some(value) = value else { continue };
        let Some((_, [_, tag, key, name, attr])) = TAGS.iter().find(|(_, row)| row[0] == field)
        else {
            continue;
        };
        let value = crate::projection::escape(value);
        write!(tags, r#"<{tag} {key}="{name}" {attr}="{value}">"#).unwrap();
    }
    tags
}

pub(crate) fn enabled(plan: &Plan) -> bool {
    plan.nodes
        .iter()
        .any(|n| n.node_type == exact_kernel_style::NodeType::Head as u8)
}
pub(crate) fn helper(plan: &Plan, census: &crate::census::Census) -> String {
    if patch_end(plan, census).is_empty() {
        return String::new();
    }
    let fields = plan
        .view_nodes()
        .filter(|(_, node)| node.node_type == exact_kernel_style::NodeType::Head as u8)
        .flat_map(|(_, node)| crate::plan::bindings(plan, &node))
        .filter(|b| b.kind == exact_plan::BindingKind::Prop)
        .map(|b| b.id)
        .collect::<BTreeSet<_>>();
    let tags = TAGS
        .into_iter()
        .filter(|(id, _)| fields.contains(&(*id as u16)))
        .map(|(_, row)| row)
        .collect::<Vec<_>>();
    let extended = tags.iter().any(|row| row[0] != "description");
    let template = crate::routes::select_template(
        include_str!("head.js"),
        "split-top",
        crate::routes::split::selected(plan),
    );
    // document.title collapses whitespace. Compare the title element's raw text.
    let template = crate::routes::select_template(&template, "head-tags", extended)
        .replace("/*head.default*/", &crate::resource::quote(&census.title));
    if extended {
        let rows = serde_json::to_string(&tags).unwrap();
        format!("const headTags={rows},headKeys=['title',...headTags.map(t=>t[0])];{template}")
    } else {
        template
    }
}

pub(crate) fn patch_end(plan: &Plan, census: &crate::census::Census) -> &'static str {
    pick(
        census.fragment.is_none() && census.embed.is_none() && enabled(plan),
        "if(parent===r)documentHead();",
    )
}

pub(crate) fn simple_patch(
    plan: &Plan,
    template: &str,
    census: &crate::census::Census,
) -> Result<String, String> {
    use crate::events::{replace_once, Template};
    let mut patch = replace_once(template, "/*head.patch-end*/", patch_end(plan, census))?;
    if census.sdui_document {
        let guard = "if(node.getAttribute(name)!==String(value))";
        patch.before(guard, crate::sdui::publish::STYLE_WRITE)?;
    }
    Ok(patch)
}
fn query_independent(plan: &Plan) -> bool {
    if !plan.resources.is_empty() || !plan.mutations.is_empty() {
        return false;
    }
    for node in plan
        .nodes
        .iter()
        .filter(|n| n.node_type == exact_kernel_style::NodeType::Head as u8)
    {
        let guards = plan.arm_path(node.arm).flat_map(|(_, id)| {
            let region = plan.region(id);
            [region.subject, region.key]
        });
        if crate::plan::bindings(plan, &node)
            .map(|b| b.expr)
            .chain(guards)
            .any(|code| crate::url_inputs::reads(plan, code, false).is_some())
        {
            return false;
        }
    }
    true
}

pub(crate) const DEFAULT_LIMIT: usize = 512;
pub(crate) const MAX_LIMIT: usize = 4096;

pub(crate) fn populate_cold_urls(
    plan: &Plan,
    manifest: &serde_json::Value,
    routes: &mut Vec<(String, String)>,
    shells: &BTreeSet<String>,
    table: &mut Vec<u8>,
) -> Result<(), (exact_diag::Id, String, &'static str)> {
    let limit = parse_closure_limit(manifest.get("web_closure_limit")).map_err(|why| {
        (
            crate::diagnostic::INPUT,
            why,
            "Set web_closure_limit to an integer between 1 and 4096",
        )
    })?;
    let mut known = KnownUrls::with_limit(plan, routes, shells, limit);
    cold_documents(plan, routes, table, &mut known).map_err(|why| {
        (
            crate::diagnostic::STATIC,
            why,
            "Provide a finite cold URL closure",
        )
    })?;
    entry_documents(plan, manifest.get("web_entries"), routes, table, &mut known).map_err(|why| {
        (
            crate::diagnostic::INPUT,
            why,
            "Declare canonical web_entries within the cold URL ceiling",
        )
    })
}

pub(crate) fn parse_closure_limit(value: Option<&serde_json::Value>) -> Result<usize, String> {
    let Some(value) = value else {
        return Ok(DEFAULT_LIMIT);
    };
    let n = value
        .as_u64()
        .ok_or_else(|| "web_closure_limit needs a positive integer".to_owned())?;
    let limit = usize::try_from(n).unwrap_or(usize::MAX);
    if (1..=MAX_LIMIT).contains(&limit) {
        Ok(limit)
    } else {
        Err(format!(
            "web_closure_limit must be between 1 and {MAX_LIMIT}"
        ))
    }
}

pub(crate) struct KnownUrls {
    seen: BTreeSet<String>,
    concrete: usize,
    limit: usize,
}

impl KnownUrls {
    #[cfg(test)]
    pub(crate) fn new(
        plan: &Plan,
        documents: &[(String, String)],
        shells: &BTreeSet<String>,
    ) -> Self {
        Self::with_limit(plan, documents, shells, DEFAULT_LIMIT)
    }

    pub(crate) fn with_limit(
        plan: &Plan,
        documents: &[(String, String)],
        shells: &BTreeSet<String>,
        limit: usize,
    ) -> Self {
        let static_enumerated = crate::static_pages::enumerated_urls(plan)
            .unwrap_or_default()
            .into_iter()
            .collect::<BTreeSet<_>>();
        let literal_count = documents
            .iter()
            .filter(|(url, file)| {
                file != "404.html" && !shells.contains(file) && !static_enumerated.contains(url)
            })
            .count();
        Self {
            seen: documents.iter().map(|(url, _)| url.clone()).collect(),
            concrete: literal_count,
            limit,
        }
    }

    fn check(&self, count: usize) -> Result<(), String> {
        let limit = self.limit;
        (count <= limit).then_some(()).ok_or_else(|| {
            format!("Cold document URL closure exceeds {limit} URLs; reduce its build-time closure")
        })
    }

    fn insert(&mut self, url: &str) -> Result<bool, String> {
        if self.seen.contains(url) {
            return Ok(false);
        }
        self.check(self.concrete + 1)?;
        self.concrete += 1;
        self.seen.insert(url.into());
        Ok(true)
    }
}

/// Explicit cold entries complement URLs discovered from visible links.
pub(crate) fn entry_documents(
    plan: &Plan,
    entries: Option<&serde_json::Value>,
    documents: &mut Vec<(String, String)>,
    table: &mut Vec<u8>,
    known: &mut KnownUrls,
) -> Result<(), String> {
    let Some(entries) = entries else {
        return Ok(());
    };
    let entries = entries
        .as_array()
        .ok_or("web_entries needs an array of URLs")?;
    let mut rows: Vec<serde_json::Value> =
        serde_json::from_slice(table).map_err(|e| e.to_string())?;
    for value in entries {
        let url = value.as_str().ok_or("web_entries needs URL strings")?;
        // The notfound route can preserve escapes that the host rejects in a concrete row.
        let path = url.split(['?', '#']).next().unwrap();
        for (at, _) in path.match_indices('%') {
            if let Some(escape @ ("%00" | "%2F" | "%2f" | "%5C" | "%5c")) = path.get(at..at + 3) {
                return Err(format!(
                    "Remove {escape} from the path of {url} in web_entries. A path segment cannot contain a separator or NUL"
                ));
            }
        }
        if crate::routes::address(plan, url)? != url {
            return Err(format!("Noncanonical web entry {url}"));
        }
        if !known.insert(url)? {
            continue;
        }
        let file = format!("head/{}.html", documents.len());
        rows.insert(
            0,
            serde_json::json!({"url":url,"document":file,"head_path":false}),
        );
        documents.push((url.into(), file));
    }
    *table = serde_json::to_vec(&rows).unwrap();
    Ok(())
}

/// Known links are cold entries too; a parameter shell cannot supply their head.
pub(crate) fn cold_documents(
    plan: &Plan,
    documents: &mut Vec<(String, String)>,
    table: &mut Vec<u8>,
    known: &mut KnownUrls,
) -> Result<(), String> {
    if !enabled(plan) {
        return Ok(());
    }
    known.check(known.concrete)?;
    let mut rows: Vec<serde_json::Value> = serde_json::from_slice(table)
        .map_err(|e| format!("Read the route table before publishing heads: {e}"))?;
    let path_heads = query_independent(plan);
    let mut at = 0;
    while at < documents.len() {
        let runner = plan.boot(&documents[at].0).map_err(|d| d.message)?;
        let mut targets = std::collections::BTreeSet::new();
        for id in runner.visible_views(|_, _| false) {
            let node = runner
                .view_node(id)
                .ok_or("A cold document lost its node")?;
            if let Some(target) = crate::routes::local_target(plan, node.props.str(PropId::Href)) {
                targets.insert(crate::routes::href(plan, target)?);
            }
        }
        drop(runner);
        for url in targets {
            if known.insert(&url)? {
                let file = format!("head/{}.html", documents.len());
                rows.insert(0, serde_json::json!({"url":url,"document":file,"head_path":path_heads&&!url.contains('?')}));
                documents.push((url, file));
            }
        }
        at += 1;
    }
    *table = serde_json::to_vec(&rows)
        .map_err(|e| format!("Write the cold document route table: {e}"))?;
    Ok(())
}

/// Apply authored document HTTP statuses onto `routes.json` (or return standalone statuses).
pub(crate) fn apply_statuses(
    files: &mut std::collections::BTreeMap<String, Vec<u8>>,
    mut statuses: std::collections::BTreeMap<String, u16>,
) -> Result<std::collections::BTreeMap<String, u16>, String> {
    if !files.contains_key("routes.json") {
        return Ok(statuses);
    }
    if !statuses.is_empty() {
        if let Some(bytes) = files.get_mut("routes.json") {
            let mut rows: serde_json::Value =
                serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
            if let Some(rows) = rows.as_array_mut() {
                if let Some(status) = statuses.get("404.html") {
                    rows.push(
                        serde_json::json!({"notfound":true,"document":"404.html","status":status}),
                    );
                }
                for row in rows {
                    if row.get("redirect").is_none() {
                        if let Some(status) = row["document"].as_str().and_then(|f| statuses.get(f))
                        {
                            row["status"] = serde_json::json!(status);
                        }
                    }
                }
            }
            *bytes = serde_json::to_vec(&rows).unwrap();
        }
        statuses.clear();
    }
    Ok(statuses)
}

#[cfg(test)]
#[path = "head_tests.rs"]
mod tests;
