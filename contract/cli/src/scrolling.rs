//! Resolve overflow at target admission, after the complete layout is known.
use crate::SourceMap;
use exact_core_plan::{AdmissionHost, Links, StyleColumn};
use exact_kernel_style::NodeType;
use exact_plan::Plan;

/// The engine and presenter selected by a named target check.
pub fn target_links(host: &str, plan: &Plan) -> (Links, AdmissionHost) {
    let links = if host == "ios" {
        exact_core_link::ios_target()
    } else {
        exact_core_link::dynamic_images(StyleColumn::Web)
    };
    let links = links
        .with_wakelock(matches!(host, "ios" | "macos" | "android"))
        .with_orientationlock(host == "ios")
        .with_clipboard_writer(exact_core_plan::clipboard_writer_required(plan));
    match host {
        "macos" => (
            exact_core_link::split_readers(links, false),
            AdmissionHost::AppKit,
        ),
        "ios" => (
            exact_core_link::split_readers(links, false),
            AdmissionHost::UIKit,
        ),
        "android" => (
            exact_core_link::android_accounts(links, plan),
            AdmissionHost::AndroidHybrid,
        ),
        _ => (links, AdmissionHost::CURRENT),
    }
}

impl SourceMap {
    /// Try each box in plan order. When an inspector reports only counts,
    /// two substitutions can trade one refusal for another.
    pub fn select_scroll_views<E: Eq>(&self, plan: &mut Plan, inspect: impl Fn(&Plan) -> E) {
        let ids = &self.parts().0.scroll_boxes;
        if ids.is_empty() {
            return;
        }
        let original = inspect(plan);
        for id in ids {
            let index = id.0 as usize;
            plan.nodes.to_mut()[index].node_type = NodeType::ScrollView as u8;
            if inspect(plan) != original {
                plan.nodes.to_mut()[index].node_type = NodeType::View as u8;
            }
        }
    }

    /// Compare whole-plan findings and sites, including those on dependent lists
    /// and positioned children. Use `select_scroll_views` if a later substitution
    /// can hide an earlier presenter refusal.
    pub fn select_native_scroll_views<E: Eq>(
        &self,
        plan: &mut Plan,
        host: &str,
        presenter: impl Fn(&Plan, bool) -> E,
    ) {
        let ids = &self.parts().0.scroll_boxes;
        if ids.is_empty() {
            return;
        }
        let (links, target) = target_links(host, plan);
        let inspect = |p: &Plan| {
            let mut sites = Vec::new();
            let missing = links
                .admit_on(target, p, |id, key| sites.push((id, key.to_owned())))
                .map(|a| a.missing);
            let linked = missing.as_ref().is_ok_and(|gaps| gaps.is_empty());
            let android = (host == "android").then(|| {
                exact_core_link::android_presenter_refusals(p)
                    .map(|r| (r.key, r.message, r.sites))
                    .collect::<Vec<_>>()
            });
            (missing, sites, android, presenter(p, linked))
        };
        let original = inspect(plan);
        admit_scroll_batch(plan, ids, &original, &inspect);
    }
}

fn admit_scroll_batch<E: Eq>(
    plan: &mut Plan,
    ids: &[exact_plan::NodesId],
    original: &E,
    inspect: &impl Fn(&Plan) -> E,
) {
    set_node_types(plan, ids, NodeType::ScrollView);
    if inspect(plan) == *original {
        return;
    }
    set_node_types(plan, ids, NodeType::View);
    if ids.len() == 1 {
        return;
    }
    let (left, right) = ids.split_at(ids.len() / 2);
    admit_scroll_batch(plan, left, original, inspect);
    admit_scroll_batch(plan, right, original, inspect);
}

fn set_node_types(plan: &mut Plan, ids: &[exact_plan::NodesId], kind: NodeType) {
    let nodes = plan.nodes.to_mut();
    for id in ids {
        nodes[id.0 as usize].node_type = kind as u8;
    }
}
