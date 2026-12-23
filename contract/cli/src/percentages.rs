//! Repairs for fixed percentages refused by native style admission (LLP 1264.001 D2).

use crate::SourceMap;
use exact_core_link::parse_style;
use exact_core_plan::{binding_closed_values, AdmissionSite, Declaration, StyleValue};
use exact_diag::Range;
use exact_kernel_style::{StyleCodec, StyleId};
use exact_plan::{BindingKind, BindingsRow, Plan, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The precision requirement shared by check and build diagnostics.
pub const HINT: &str = "Use exact hundredths of a percent.";

/// Admission keys that can reject a fixed percentage.
pub fn applies(key: &str) -> bool {
    key == "style-binding.computed" || key.starts_with("value.style.")
}

#[derive(Default)]
struct Property {
    range: Option<Range>,
    edits: BTreeSet<String>,
}

/// A shorthand can produce several refused bindings at the same authored location.
#[derive(Default)]
pub struct Repair {
    /// Only bindings whose refused alternatives all have a repair.
    pub covered: BTreeSet<AdmissionSite>,
    properties: BTreeMap<Option<(String, usize)>, Property>,
}

impl Repair {
    /// Report each edit once, with all affected ranges relative to the app root.
    pub fn advice(self) -> (String, Vec<Range>) {
        let mut edits = BTreeSet::new();
        let mut ranges = Vec::new();
        for property in self.properties.into_values() {
            ranges.extend(property.range);
            edits.extend(property.edits);
        }
        (hint(edits), ranges)
    }

    /// Build blockers have one path and no related ranges, so locate each edit inline.
    pub fn append_to(self, detail: &mut String) -> Option<String> {
        use std::fmt::Write;
        let mut path = None;
        for property in self.properties.into_values() {
            detail.push('\n');
            if let Some(r) = property.range {
                write!(detail, "{}:{}:{}: ", r.file, r.line, r.column).unwrap();
                path.get_or_insert(r.file);
            }
            detail.push_str(&hint(property.edits));
        }
        path
    }
}

fn hint(edits: BTreeSet<String>) -> String {
    let examples = edits.into_iter().collect::<Vec<_>>().join(" ");
    format!("{HINT} {examples}")
}

fn replacement(plan: &Plan, binding: &BindingsRow, value: &Value) -> Option<String> {
    let raw = value.as_str()?.trim().strip_suffix('%')?;
    let example = format!("{:.2}%", exact_num::css_f64(raw)?);
    let Declaration::Set(StyleValue::Percent(_)) =
        parse_style(plan, binding, &Value::str(&example))?
    else {
        return None;
    };
    Some(format!("try `{example}` in place of `{raw}%`."))
}

/// A binding with an inexact percentage and another invalid choice also needs
/// its original refusal. Only the suggested replacement may round.
pub fn repair(plan: &Plan, map: &SourceMap, sites: &BTreeSet<AdmissionSite>) -> Option<Repair> {
    let mut result = Repair::default();
    let mut suggestions = BTreeMap::new();
    for &site in sites {
        let AdmissionSite::Binding(id) = site else {
            continue;
        };
        let binding = plan.binding(id);
        let Some(style) = StyleId::from_bit(binding.id.into()) else {
            continue;
        };
        if binding.kind != BindingKind::Style
            || style.codec() != StyleCodec::Dimension
            || style.refuses_percent()
        {
            continue;
        }
        let mut edits = Vec::new();
        let mut other = false;
        let closed = binding_closed_values(plan, &binding, |value| {
            if parse_style(plan, &binding, &value).is_none() {
                match replacement(plan, &binding, &value) {
                    Some(edit) => edits.push(edit),
                    None => other = true,
                }
            }
            Some(())
        });
        if closed.is_some() && !edits.is_empty() {
            if !other {
                result.covered.insert(site);
            }
            suggestions.insert(id, (style, edits));
        }
    }
    if suggestions.is_empty() {
        return None;
    }
    for (node, row) in plan.nodes.iter().enumerate() {
        for id in row.bindings.iter() {
            let Some((style, edits)) = suggestions.get(&id) else {
                continue;
            };
            let location = map.binding_location(node, &plan.binding(id));
            let key = location.as_ref().map(|(_, r)| (r.file.clone(), r.start));
            let property = result.properties.entry(key).or_default();
            let name = if let Some((name, range)) = location {
                property.range = Some(range);
                name.to_owned()
            } else {
                style.name().replace('_', "-")
            };
            for edit in edits {
                property.edits.insert(format!("For `{name}`, {edit}"));
            }
        }
    }
    (!result.properties.is_empty()).then_some(result)
}
