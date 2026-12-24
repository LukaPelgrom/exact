//! Manifest opt-ins for the native document workspace (LLP 1115.002).
use crate::{admit::keyed, MacosAdmissionRefusal, MacosAppConfig};
use exact_apple_tool::reject_if;
use exact_diag::Range;
use exact_plan::Plan;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceConfig {
    pub panes: Vec<String>,
    pub dividers: Vec<String>,
    pub rows: String,
    pub unsaved_indicator: Option<String>,
    pub document_field: String,
    pub document_title: String,
}

impl WorkspaceConfig {
    fn identifiers(&self) -> impl Iterator<Item = &String> {
        self.panes
            .iter()
            .chain(&self.dividers)
            .chain([&self.rows, &self.document_field, &self.document_title])
            .chain(&self.unsaved_indicator)
    }

    pub(crate) fn validate(&self) -> Result<BTreeSet<&str>, String> {
        reject_if!(self.panes.len() < 2 || self.dividers.len() + 1 != self.panes.len() =>
            "host.macos.workspace needs two or more panes with one divider between adjacent panes");
        let mut names = BTreeSet::new();
        for id in self.identifiers() {
            reject_if!(id.trim().is_empty() || id.contains(char::is_control) || !names.insert(id.as_str()) =>
                "host.macos.workspace must reference distinct, nonempty testId values");
        }
        Ok(names)
    }
}

impl MacosAppConfig {
    pub fn validate_workspace(&self, plan: &Plan) -> Result<(), String> {
        self.workspace_columns(plan)
            .map(drop)
            .map_err(|r| r.message)
    }

    pub(crate) fn workspace_columns(
        &self,
        plan: &Plan,
    ) -> Result<Vec<String>, MacosAdmissionRefusal> {
        let table = self.workspace_table(plan)?;
        if let Some(r) = exact_core_link::appkit_workspace_refusal(plan, &table) {
            return Err(MacosAdmissionRefusal {
                sites: r.sites,
                guidance: Some(r.repair),
                ..keyed(r.key, r.message)
            });
        }
        Ok(table.columns)
    }

    fn workspace_table(
        &self,
        plan: &Plan,
    ) -> Result<exact_core_plan::native_tables::WorkspaceTable, MacosAdmissionRefusal> {
        use exact_core_plan::{native_tables::workspace_table, node_bindings, BindingKey};
        use exact_schema::{NodeType, PropId};
        use NodeType::{Control, TextInput, View};
        let Some(w) = &self.workspace else {
            return Ok(Default::default());
        };
        let mut missing = w.validate().map_err(|e| keyed("host.macos.workspace", e))?;
        let at = |node, message| MacosAdmissionRefusal {
            sites: [exact_core_plan::AdmissionSite::Node(node)].into(),
            ..keyed("host.macos.workspace", message)
        };
        let mut table = Default::default();
        for (index, node) in plan.nodes.iter().enumerate() {
            let property = |prop| {
                node_bindings(plan, &node)
                    .find(|b| b.is_prop(prop))
                    .and_then(|b| b.direct_text(plan))
            };
            let Some(id) = property(PropId::TestId) else {
                continue;
            };
            let site = exact_plan::NodesId(index as u32);
            if !missing.remove(id) {
                reject_if!(w.identifiers().any(|name| name == id) =>
                    at(site, format!("host.macos.workspace testId {id:?} occurs more than once")));
                continue;
            }
            let kind = NodeType::from_wire(node.node_type);
            let ty = property(PropId::Type);
            let (valid, description) = if w.rows == id {
                table = workspace_table(plan, site).map_err(|(node, e)| {
                    at(node, format!("host.macos.workspace.rows {id:?}: {e}"))
                })?;
                continue;
            } else if w.panes.iter().any(|s| s == id) {
                (kind == Some(View), "pane")
            } else if w.dividers.iter().any(|s| s == id) {
                (kind == Some(Control) && ty == Some("range"), "range input")
            } else if w.unsaved_indicator.as_deref() == Some(id) {
                continue;
            } else {
                (
                    kind == Some(TextInput) && ty != Some("password"),
                    "text field",
                )
            };
            reject_if!(!valid =>
                at(site, format!("host.macos.workspace testId {id:?} requires a {description}, found {kind:?} {ty:?}")));
        }
        if let Some(id) = missing.first() {
            let key = if id == &w.rows {
                "host.macos.workspace.rows"
            } else {
                "host.macos.workspace"
            };
            return Err(keyed(
                key,
                format!("host.macos.workspace references missing literal testId {id:?}"),
            ));
        }
        Ok(table)
    }
}

/// Resolve a missing reference or a malformed workspace against the manifest itself.
pub(crate) fn workspace_range(file: &str, text: &str, key: &str) -> Option<Range> {
    use serde_json::value::RawValue;
    use std::collections::BTreeMap;
    let mut value = text;
    let rows = (key == "host.macos.workspace.rows").then_some("rows");
    for part in ["host", "macos", "workspace"].into_iter().chain(rows) {
        let obj: BTreeMap<String, &RawValue> = serde_json::from_str(value).ok()?;
        value = obj.get(part)?.get();
    }
    if key == "host.macos.manifest" {
        match serde_json::from_str::<WorkspaceConfig>(value) {
            Ok(config) if config.validate().is_ok() => return None,
            Ok(_) => {}
            Err(error) => value = invalid_field(value, error).unwrap_or(value),
        }
    }
    let range = text.substr_range(value)?;
    Some(Range::in_text(file, text, range.start, range.end))
}

fn invalid_field(value: &str, error: serde_json::Error) -> Option<&str> {
    // Serde stops at the end of an unknown key or inside a mistyped value.
    let offset = value
        .split_inclusive('\n')
        .take(error.line().saturating_sub(1))
        .map(str::len)
        .sum::<usize>()
        + error.column();
    let fields: std::collections::BTreeMap<&str, &serde_json::value::RawValue> =
        serde_json::from_str(value).ok()?;
    for (name, field) in fields {
        let key = value.substr_range(name)?;
        if key.end + 1 == offset {
            return value.get(key.start - 1..offset);
        }
        let span = value.substr_range(field.get())?;
        if (span.start..=span.end).contains(&offset) {
            return Some(field.get());
        }
    }
    None
}
