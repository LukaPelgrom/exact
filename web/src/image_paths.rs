//! Resolve local image requests that the asset map did not rewrite.
use super::{local_asset, Plan};
use crate::{census::Census, diagnostic, routes::codec::pattern_literals};
use exact_route::canonical;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn unmapped(plan: &Plan, source: Option<&str>) -> Option<String> {
    let source = source?;
    let (name, _) = local_asset(source)?;
    if plan.facts.asset_urls.contains_key(name) {
        return None;
    }
    Some(canonical(source))
}

// Use the emitted rows, including concrete pages, head entries and generated
// aliases. Their priority is the static host's (web/serve/static-publication.mjs).
#[derive(Default)]
struct Routes<'a> {
    literal: BTreeMap<String, String>,
    documents: BTreeSet<String>,
    // Of the concrete pages, only an enumerated one can share a redirect's path, and it
    // answers no query. The publisher refuses entries and links there and under `/assets/`.
    pages: BTreeSet<String>,
    patterns: Vec<Pattern<'a>>,
}

struct Pattern<'a> {
    shape: Vec<Option<String>>,
    source: &'a str,
    target: Option<&'a str>,
    mapping: &'a str,
}

impl<'a> Routes<'a> {
    fn read(rows: &'a [serde_json::Value]) -> Self {
        let mut rules = Self::default();
        for row in rows {
            if let Some(url) = row["url"].as_str() {
                rules.pages.insert(exact_location::decode_url(url, false));
                continue;
            }
            let Some(source) = row["pattern"].as_str() else {
                continue;
            };
            let target = row["redirect"].as_str();
            let path = canonical(source);
            if path.contains("/:") {
                rules.patterns.push(Pattern {
                    shape: pattern_literals(&path),
                    source,
                    target,
                    mapping: row["param_map"].as_str().unwrap_or_default(),
                });
            } else if let Some(target) = target {
                let target = canonical(target);
                if path != target {
                    rules.literal.insert(path, target);
                }
            } else {
                rules
                    .documents
                    .insert(exact_location::decode_url(&path, false));
            }
        }
        rules
    }

    fn reaches_asset(&self, plan: &Plan, url: &str, file: impl Fn(&str) -> Option<bool>) -> bool {
        let (path, search) = url.split_at(url.find('?').unwrap_or(url.len()));
        let mut path = path.to_owned();
        // Fetch follows at most 20 redirects, including aliases made by URL normalization.
        for _ in 0..=20 {
            if path.starts_with("//") {
                return false;
            }
            if let Some(target) = self.literal.get(&path) {
                path.clone_from(target);
                continue;
            }
            if crate::routes::external(plan, &path) {
                return true;
            }
            // Empty literal segments are significant in redirect sources.
            for part in path.split('/').filter(|part| part.contains('%')) {
                if exact_location::url::web_path_key(&format!("/{part}"), false).is_none() {
                    return false;
                }
            }
            let decoded = exact_location::decode_url(&path, false);
            if self.documents.contains(&decoded)
                || search.is_empty() && self.pages.contains(&decoded)
            {
                return false;
            }
            if let Some(asset) = file(&decoded[1..]) {
                // webRequestURL checks the whole request target before serving a file.
                return asset && !search.contains('\\') && !search.contains("%00");
            }
            if self.patterns.is_empty() || path.ends_with('/') {
                return false;
            }
            let parts: Vec<_> = decoded.split('/').collect();
            let Some(rule) = self.patterns.iter().find(|r| r.matches(&parts)) else {
                return false;
            };
            let Some(target) = rule.destination(&parts) else {
                return false;
            };
            path = target;
        }
        false
    }
}

impl Pattern<'_> {
    fn matches(&self, parts: &[&str]) -> bool {
        self.shape.len() == parts.len()
            && self
                .shape
                .iter()
                .zip(parts)
                .all(|(literal, part)| literal.as_deref().map_or(!part.is_empty(), |s| s == *part))
    }

    // The host matches the canonical shape but maps names by their positions
    // in the declared pattern (web/serve/static-publication.mjs).
    fn destination(&self, parts: &[&str]) -> Option<String> {
        use std::fmt::Write;
        let mut path = String::new();
        for part in exact_location::parts(self.target?) {
            path.push('/');
            let Some(name) = part.strip_prefix(':') else {
                path.push_str(part);
                continue;
            };
            let (_, from) = self
                .mapping
                .split(',')
                .filter_map(|pair| pair.split_once('='))
                .find(|(to, _)| *to == name)?;
            let index = self
                .source
                .split('/')
                .position(|s| s.strip_prefix(':') == Some(from))?;
            for b in parts.get(index)?.bytes() {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    path.push(b as char);
                } else {
                    write!(path, "%{b:02X}").unwrap();
                }
            }
        }
        Some(canonical(&path))
    }
}

pub(crate) fn check(
    plan: &Plan,
    routed: bool,
    files: &BTreeMap<String, Vec<u8>>,
    census: &mut Census,
) {
    // Snapshots contain a document map and no redirect rows.
    let rows: Vec<serde_json::Value> = if routed {
        serde_json::from_slice(&files["routes.json"]).expect("publisher wrote the route rows")
    } else {
        Vec::new()
    };
    let routes = Routes::read(&rows);
    let assets: BTreeSet<_> = plan.facts.asset_urls.values().map(String::as_str).collect();
    let file = |name: &str| {
        // Routed HTML is only served through a document row. A capture
        // redirect can still answer the same spelling.
        if files.contains_key("routes.json")
            && name.rsplit_once('.').is_some_and(|(_, ext)| {
                ext.eq_ignore_ascii_case("htm") || ext.eq_ignore_ascii_case("html")
            })
        {
            return None;
        }
        if assets.contains(name) {
            return Some(true);
        }
        // Modules and game bundles can publish their own image files.
        // Generated documents and sidecars shadow captures but supply no image.
        files
            .contains_key(name)
            .then(|| name.starts_with("exact-app-modules/") || name.starts_with("worlds/"))
    };
    for (url, site) in std::mem::take(&mut census.unmapped_images) {
        if !routes.reaches_asset(plan, &url, file) {
            let path = url.split('?').next().unwrap();
            let finding = diagnostic::refusal(
                diagnostic::INPUT,
                format!("This image requests {path}, which does not resolve to a published asset"),
                "Use a complete literal path for each local image. Choose among those paths with a conditional or a list.",
            );
            census.record_refusal(format!("node:{site}"), finding);
        }
    }
}
