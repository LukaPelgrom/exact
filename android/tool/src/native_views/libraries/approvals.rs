use super::{Requests, ANDROID};
use exact_module_schema::BundleContribution::{
    self, AndroidActivity, AndroidFeature, AndroidMetadata, AndroidPermission, AndroidQueryAction,
    AndroidQueryPackage,
};
use roxmltree::Node;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const APP: &str = "android/AndroidManifest.xml";
const TOOLS: &str = "http://schemas.android.com/tools";

// A declaration is identified by its archive digest and position, even across providers.
type Matches = BTreeSet<(String, usize)>;

#[derive(Default)]
pub(super) struct Approvals {
    allowed: BTreeMap<String, BundleContribution>,
    removals: BTreeMap<(String, Option<String>), Matches>,
    packages: BTreeSet<String>,
    pub(super) selected: BTreeSet<BundleContribution>,
    pub(super) pending_sdk: bool,
}

impl Approvals {
    pub(super) fn check(&self, errors: &mut Vec<String>) {
        for ((key, selector), matches) in &self.removals {
            let count = matches.len();
            if count != 1 && !(count == 0 && self.pending_sdk) {
                let from = selector
                    .as_ref()
                    .map_or(String::new(), |s| format!(" from {s}"));
                let packages = self.packages.iter().cloned().collect::<Vec<_>>().join(", ");
                errors.push(format!("{APP}: removal of {key}{from} matched {count} declarations. Use tools:selector to name one declaring package or delete the marker. Selected packages [{packages}]."));
            }
        }
    }

    pub(super) fn element(
        &mut self,
        source: &str,
        archive: Option<&str>,
        parent: &str,
        mut node: Node,
        requests: &mut Requests,
    ) -> Result<(), String> {
        let app = source == APP;
        let package = node
            .document()
            .root_element()
            .attribute("package")
            .unwrap_or("");
        if archive.is_some() && !package.is_empty() {
            self.packages.insert(package.into());
        }
        if parent == "queries/" && node.tag_name() != "package".into() {
            if node.tag_name() != "intent".into() {
                return Err("Use an intent with one action or a package in queries.".into());
            }
            let action = node
                .first_element_child()
                .ok_or("Expected a query action.")?;
            if action.tag_name() != "action".into()
                || node.attributes().len() != 0
                || action.next_sibling_element().is_some()
            {
                return Err("Use one literal action per library query intent.".into());
            }
            node = action;
        }
        let tag = node.tag_name();
        let name = node.attribute((ANDROID, "name")).unwrap_or("");
        let key = format!("{parent}{tag:?} {name}").trim_end().to_owned();
        let unsupported = || {
            format!("unsupported Android contribution {key}. Remove this element or use a library without it (LLP 1172.008.003 D2–D3).")
        };
        if tag.namespace().is_some()
            || node.first_element_child().is_some()
            || name.len() < 2
            || !name.split('.').all(|part| {
                part.as_bytes()
                    .first()
                    .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
                    && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
        {
            return Err(unsupported());
        }
        let kind = (parent, tag.name());
        if app && node.attribute((TOOLS, "node")) == Some("remove") {
            let selector = node.attribute((TOOLS, "selector"));
            if node.attributes().len() != 2 + usize::from(selector.is_some())
                || selector == Some("")
                || !matches!(
                    kind,
                    ("", "uses-permission" | "uses-feature")
                        | ("application/", "activity" | "meta-data")
                        | ("queries/", "action" | "package")
                )
            {
                return Err(unsupported());
            }
            if self
                .removals
                .insert((key.clone(), selector.map(str::to_owned)), Matches::new())
                .is_some()
            {
                return Err(format!("Duplicate removal for {key}. Keep one marker."));
            }
            return Ok(());
        }
        let contribution = parse(node, kind).ok_or_else(unsupported)?;
        if app {
            if let AndroidPermission { name } = &contribution {
                requests.insert((name.clone(), source.into()));
            }
            if self.allowed.insert(key.clone(), contribution).is_some() {
                return Err(format!(
                    "Duplicate approval for {key}. Keep one declaration."
                ));
            }
            return Ok(());
        }
        let mut remove = false;
        if let Some(digest) = archive {
            for ((label, selector), matches) in &mut self.removals {
                if label != &key || selector.as_deref().is_some_and(|s| s != package) {
                    continue;
                }
                if remove || matches!(contribution, AndroidFeature { required: true, .. }) {
                    return Err(format!("Cannot remove {key}. Keep required features and use at most one matching marker."));
                }
                matches.insert((digest.into(), node.range().start));
                remove = true;
            }
        }
        if !remove {
            if let AndroidPermission { name } = contribution {
                requests.insert((name, source.into()));
            } else if self.allowed.get(&key) == Some(&contribution) {
                self.selected.insert(contribution);
            } else {
                return Err(format!("Approve {key} with matching attributes in the app's {APP}. Use a library without it if it is unwanted."));
            }
        }
        Ok(())
    }
}

fn parse(node: Node, kind: (&str, &str)) -> Option<BundleContribution> {
    let mut attrs = BTreeMap::new();
    for attr in node.attributes() {
        if attr.namespace() != Some(ANDROID)
            || matches!(attr.value(), "EXACT_PACKAGE" | "EXACT_APP_NAME")
            || !attr
                .value()
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._@:/-|".contains(&c))
        {
            return None;
        }
        attrs.insert(attr.name(), attr.value().to_owned());
    }
    let name = attrs.remove("name")?;
    let contribution = match kind {
        ("", "uses-permission") => AndroidPermission { name },
        ("", "uses-feature") => AndroidFeature {
            name,
            required: attrs
                .remove("required")
                .map_or(Some(true), |v| v.parse().ok())?,
        },
        ("queries/", "action") => AndroidQueryAction { name },
        ("queries/", "package") => AndroidQueryPackage { name },
        ("application/", "meta-data") => AndroidMetadata {
            name,
            value: attrs.remove("value")?,
        },
        ("application/", "activity")
            if attrs.remove("exported").as_deref() == Some("false")
                && name.contains('.')
                && name != "exact.android.ExactActivity" =>
        {
            AndroidActivity {
                name,
                config_changes: attrs.remove("configChanges"),
                launch_mode: attrs.remove("launchMode"),
                theme: attrs.remove("theme"),
            }
        }
        _ => return None,
    };
    attrs.is_empty().then_some(contribution)
}
