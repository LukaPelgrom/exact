use crate::root;
use exact_core_plan::{node_bindings, BindingKey};
use exact_plan::{NodesId, Plan};
use exact_schema::{NodeType, PropId};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

pub(crate) use exact_core_plan::needs_button_metrics as sized;

/// Capture the sizes and styles each metrics-eligible button can select.
fn configurations_for(plan: &Plan, node: &exact_plan::NodesRow) -> Vec<(u32, u32)> {
    let mut sizes = BTreeSet::new();
    let mut styles = Vec::new();
    for binding in node_bindings(plan, node) {
        if exact_core_plan::button_size_binding(&binding)
            && !exact_core_plan::button_sizes(plan, &binding, |size| {
                sizes.insert(size);
            })
        {
            return Vec::new();
        }
        if binding.is_prop(PropId::ButtonStyle) {
            exact_core_plan::closed_string_words(plan, &binding, |word| {
                if let Some(style) = exact_core_plan::measured_button_style(word) {
                    styles.push(style);
                }
            });
        }
    }
    if styles.is_empty() {
        styles.push(1);
    }
    styles
        .into_iter()
        .flat_map(|style| sizes.iter().map(move |&size| (style, size)))
        .collect()
}

#[derive(Default)]
pub(super) struct Content {
    glass: Option<NodesId>,
    symbols: BTreeSet<(String, String)>,
    pub(super) titles: BTreeMap<(u32, u32), BTreeSet<String>>,
}

/// Collect pre-capture faces, titles, and symbols for buttons that qualify for `ButtonMetrics`
/// (`LLP 1258.004`). Buttons with custom face overrides or runtime text fall back to `CoreLeaf`.
pub(super) fn content(plan: &Plan) -> Content {
    let mut content = Content::default();
    let mut cache = Default::default();
    let mounts = exact_core_plan::Mounts::new(plan, &mut cache);
    let eligible = mounts.button_metrics_eligible_nodes();
    return_if!(!eligible.contains(&true) => content);
    let mut by_node = vec![Vec::new(); eligible.len()];
    for index in (0..eligible.len()).filter(|&i| eligible[i]) {
        let id = NodesId(index as u32);
        let faces = configurations_for(plan, &plan.node(id));
        for &face in &faces {
            // All four glass configurations use a different factory before iOS 26.
            if (9..=12).contains(&face.0) {
                content.glass.get_or_insert(id);
            }
            content.titles.entry(face).or_default();
        }
        by_node[index] = faces;
    }
    for node in plan.nodes.iter() {
        let prop = match NodeType::from_wire(node.node_type) {
            Some(NodeType::Text) => PropId::Text,
            Some(NodeType::Image) => PropId::ImageSource,
            _ => continue,
        };
        let faces: Vec<_> = mounts
            .ancestors(&node)
            .into_iter()
            .flat_map(|id| &by_node[id.0 as usize])
            .collect();
        if faces.is_empty() {
            continue;
        }
        for binding in node_bindings(plan, &node).filter(|b| b.is_prop(prop)) {
            exact_core_plan::closed_string_words(plan, &binding, |word| {
                if prop == PropId::Text {
                    // Core Text metrics alone do not identify UIKit's caption insets.
                    let words = word.trim().split(' ').filter(|s| !s.is_empty());
                    for &face in &faces {
                        let parts = content.titles.get_mut(face).unwrap();
                        parts.extend(words.clone().map(str::to_owned));
                    }
                } else if let Some((role, key)) = exact_core_plan::button_symbol(word) {
                    content.symbols.insert((role.to_owned(), key.to_owned()));
                }
            });
        }
    }
    content
}

pub(crate) fn target_error(
    plan: &Plan,
    manifest: &contract::Manifest,
) -> Option<(NodesId, &'static str)> {
    return_if!(!sized(plan) => None);
    if let Some(owner) = content(plan).glass {
        let Ok(version) = exact_apple_stamp::plist::minimum_os(manifest, Some("16.0")) else {
            return Some((owner, "Set host.ios.minimumOS to a valid version of 26.0 or later for sized glass buttons."));
        };
        if version
            .split('.')
            .next()
            .and_then(|v| v.parse::<u32>().ok())
            .is_none_or(|major| major < 26)
        {
            return Some((owner, "A sized glass button needs host.ios.minimumOS of 26.0 or later. Use bordered on earlier systems."));
        }
    }
    None
}

pub(super) fn emit(
    plan: &Plan,
    worker: bool,
    sources: &mut Vec<PathBuf>,
    header: &mut String,
    registry: &mut String,
) {
    sources.push(root().join("apple/glass/ButtonMetrics.swift"));
    sources.push(root().join("apple/glass/ButtonEnvironment.swift"));
    let prefix = if worker {
        "exact_worker"
    } else {
        "exact_session"
    };
    *header += &format!(
        "typedef void (*ExactButtonMeasure)(void *, uint32_t, uint32_t, const uint8_t *, size_t, int32_t, int32_t, int32_t, ExactSceneMetrics *);\n\
         typedef void (*ExactButtonSymbol)(void *, const uint8_t *, size_t, ExactSceneMetrics *);\n\
         bool {prefix}_button_metrics(void *, uint64_t, void *, ExactButtonMeasure, ExactButtonSymbol, void (*)(void *));\n"
    );
    let content = content(plan);
    let faces = content
        .titles
        .into_iter()
        .map(|((style, size), titles)| {
            let titles: Vec<_> = titles.into_iter().collect();
            format!("ButtonFace(style: {style}, size: {size}): {titles:?}")
        })
        .collect::<Vec<_>>()
        .join(", ");
    let symbols = content
        .symbols
        .into_iter()
        .map(|(role, key)| format!("({role:?}, {key:?})"))
        .collect::<Vec<_>>()
        .join(", ");
    *registry += &format!(
        "let publishButtonMetrics = {prefix}_button_metrics\n\
         let admittedButtonSymbols: [(String, String)] = [{symbols}]\n\
         let admittedButtons: [ButtonFace: [String]] = [{faces}]\n\
         @MainActor func buttonOpening(_ view: SessionView, _ open: Bool) -> Bool {{ false }}\n\
         @MainActor func prepareButtonMetrics(_ view: SessionView, _ raw: UnsafeMutableRawPointer, _ open: Bool) throws {{ try ButtonEnvironment.install(view, raw, open) }}\n\
         @MainActor func refreshButtonMetrics(_ view: SessionView) {{ ButtonEnvironment.refresh(view) }}\n"
    );
}
