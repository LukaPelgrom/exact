use crate::PresenterRefusal;
use exact_core_plan::{vocab::NodeType, AdmissionSite};
use exact_plan::{BindingsRow, EventKind, Plan};
use std::collections::BTreeSet;

pub fn appkit_workspace_refusal(
    plan: &Plan,
    table: &exact_core_plan::native_tables::WorkspaceTable,
) -> Option<PresenterRefusal> {
    if let Some(id) = table.unsupported_type_select(plan, true) {
        return Some(PresenterRefusal {
            sites: [AdmissionSite::Node(id)].into(),
            key: "prop.typeSelect".into(),
            message: "`-exact-type-select` needs the selection button in the workspace table."
                .into(),
            repair: "Use a row selection button with `press` and without `href`, or remove `-exact-type-select` and use visible search text.".into(),
        });
    }
    if table.columns.is_empty() {
        return None;
    }
    let id = table.unsupported_double_click(plan, true)?;
    Some(PresenterRefusal {
        sites: [AdmissionSite::Node(id)].into(),
        key: "handlers.event.dblclick".into(),
        message: "On macOS, `dblclick` needs the selection button in the workspace table.".into(),
        repair: "Use a row selection button with `press` and without `href`, or add an Open button outside the table."
            .into(),
    })
}

pub fn appkit_scale_keyframes(plan: &Plan) -> bool {
    crate::animation_bindings(plan)
        .any(|id| !all_stops(plan, &plan.binding(id), |s| s.scale.is_none()))
}

fn all_stops(
    plan: &Plan,
    binding: &BindingsRow,
    accepts: impl Fn(&exact_core_plan::paint::AnimStop) -> bool,
) -> bool {
    use exact_core_plan::Declaration;
    let supported = |d: &Declaration| match d {
        Declaration::EmptyAnim(_) => true,
        Declaration::KeyframeAnims(list) => (list.entries().iter())
            .flat_map(|entry| entry.stops.iter())
            .all(&accepts),
        _ => false,
    };
    let parse = crate::parse_style;
    if let Some(value) = exact_core_plan::literal_value(plan, binding) {
        return parse(plan, binding, &value).as_ref().is_some_and(supported);
    }
    exact_core_plan::guarded_forms::<{ exact_core_plan::GUARD_CALLS }>(plan, binding, parse)
        .is_some_and(|forms| forms.iter().all(|(_, d)| supported(d)))
}

/// Password, search and address-list inputs have editors of their own.
fn pastes(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    use exact_core_plan::{vocab::PropId, BindingKey};
    node.node_type == NodeType::TextInput as u8
        && exact_core_plan::node_bindings(plan, node).all(|b| {
            let single = exact_plan::Value::Bool(false);
            let mut plain = !b.is_prop(PropId::Multiple)
                || exact_core_plan::literal_value(plan, &b) == Some(single);
            let closed = !b.is_prop(PropId::Type)
                || exact_core_plan::closed_string_words(plan, &b, |word| {
                    plain &= !["password", "search"]
                        .iter()
                        .any(|own| word.eq_ignore_ascii_case(own));
                });
            closed && plain
        })
}

/// Check AppKit presenters against the plan. A refused motion still needs native
/// hints during link inspection so the same binding gets only one diagnostic.
pub fn appkit_presenter_refusals(plan: &Plan, is_origin: bool) -> (Vec<PresenterRefusal>, bool) {
    let mut out = Vec::new();
    let mut report = |sites: BTreeSet<_>, key: &str, message: &str, repair: &str| {
        if sites.is_empty() {
            return false;
        }
        out.push(PresenterRefusal {
            key: key.into(),
            message: message.into(),
            repair: repair.into(),
            sites,
        });
        true
    };
    report(
        exact_core_plan::native_tables::listeners(plan, EventKind::Selectionchange)
            .filter_map(|(id, node)| {
                (node.node_type != NodeType::TextInput as u8
                    && !exact_core_plan::selectable_text::<{ u32::MAX }>(plan, id))
                .then_some(AdmissionSite::Node(id))
            })
            .collect(),
        "handlers.event.selectionchange",
        "selectionchange needs a text field or a selectable paragraph on macOS",
        "Set user-select to text on a passive paragraph.",
    );
    let pasted = exact_core_plan::native_tables::listeners(plan, EventKind::Paste);
    let (message, guidance) = if is_origin {
        (
            "a macOS Origin app cannot hand pasted files to its server",
            "Use `input` or `change` to read the updated field value, including pasted text.",
        )
    } else {
        (
            "`paste=` needs a `textarea` or a one-line text `input` on macOS",
            "Move `paste=` to the `textarea` or `input` that takes the keyboard. Password, search and `multiple` inputs keep AppKit's paste.",
        )
    };
    report(
        pasted
            .filter(|(_, node)| is_origin || !pastes(plan, node))
            .map(|(id, _)| AdmissionSite::Node(id))
            .collect(),
        "handlers.event.paste",
        message,
        guidance,
    );
    if is_origin {
        report(
            crate::video_control_sites(plan).collect(),
            "host.macos.video-controls",
            "macOS Origin products do not yet present native video playback controls (`controls`)",
            "set `controls=false` or remove `controls` in a macOS Origin app",
        );
    }
    let mut wheels = BTreeSet::new();
    let mut submits = BTreeSet::new();
    for (index, node) in (0..).zip(plan.nodes.iter()) {
        for id in node.handlers.iter() {
            let handler = plan.handler(id);
            let site = AdmissionSite::Handler(exact_plan::NodesId(index), id);
            if handler.event == EventKind::Wheel
                && exact_core_plan::wheel_consumption(plan, handler.action).is_none()
            {
                wheels.insert(site);
            } else if is_origin
                && handler.event == EventKind::Submit
                && node.node_type == NodeType::TextInput as u8
            {
                submits.insert(site);
            }
        }
    }
    report(
        submits,
        "host.macos.field-submit",
        "A macOS Origin app cannot run a field's `submit` handler.",
        "Move the action to a button with `press=`.",
    );
    report(
        wheels,
        "handlers.event.wheel",
        "AppKit must decide whether to scroll before the wheel handler runs",
        "move preventDefault() before any branch or leave the wheel passive",
    );
    report(
        crate::progressive_blur_bindings(plan)
            .map(AdmissionSite::Binding)
            .collect(),
        "host.macos.progressive-blur",
        "AppKit's materials are uniform and cannot fade like `progressive-blur`",
        "On macOS, choose a uniform material such as `thin`, or `none`.",
    );
    let presses = report(
        crate::press_feedback_bindings(plan).map(AdmissionSite::Binding).collect(),
        "host.macos.press-feedback",
        "macOS native host does not yet present tactile press feedback (`Table::PressFeedback`)",
        "remove press-feedback styles (`-exact-press-opacity` / `:active` scale/opacity/background) or target iOS",
    );
    let animations = report(
        crate::animation_bindings(plan)
            .filter(|id| !all_stops(plan, &plan.binding(*id), |s| s.background.is_none()))
            .map(AdmissionSite::Binding)
            .collect(),
        "host.macos.keyframe-animations",
        "macOS native host supports only opacity, scale, translate and planar rotate tracks in CSS keyframe animations (`Table::KeyframeAnim`)",
        "use opacity, scale, translate or rotate keyframes with fixed timing choices or target iOS",
    );
    if !is_origin {
        let styles = crate::APPKIT_LITERAL_COLOURS.styles.unwrap();
        out.extend(crate::native::length_refusals(plan, styles.parse));
    }
    (out, presses || animations)
}
