use exact_core_link::DYNAMIC;
use exact_core_plan::AdmissionHost::{AndroidCanvas, AppKit, Gtk, UIKit};
use exact_plan::Plan;

const FIXED_ONLY: bool =
    cfg!(any(exact_core_product, target_os = "ios")) && !cfg!(exact_live_options);

fn compile(source: &str) -> Plan {
    Plan::decode(&contract::compile(source).unwrap().encode()).unwrap()
}

#[test]
fn select_checks_the_child_in_an_inactive_arm() {
    use exact_core_plan::{vocab::NodeType, AdmissionSite};
    use exact_plan::NodesId;
    let mut plan = compile(
        r#"component App:
  state shown = false
  view:
    column:
      select aria-label="Plan":
        if shown:
          option "Team" value="team"
      if shown:
        text "Outside"
"#,
    );
    let select = plan.regions[0].parent.unwrap();
    let outside = plan
        .nodes
        .iter()
        .position(|n| {
            n.arm
                .is_some_and(|a| plan.region(plan.arm(a).region).parent != Some(select))
                && n.node_type == NodeType::Text as u8
        })
        .unwrap();
    for host in [AppKit, AndroidCanvas, Gtk] {
        let result = DYNAMIC.admit_on(host, &plan, |_, _| {}).unwrap();
        assert_eq!(
            result.missing.get("select.options"),
            Some(&1),
            "{:?}",
            result.missing
        );
    }
    let report = DYNAMIC.admit_on(UIKit, &plan, |_, _| {}).unwrap();
    if FIXED_ONLY {
        assert_eq!(report.missing.get("select.options"), Some(&1));
        return;
    }
    assert!(report.missing.is_empty(), "{:?}", report.missing);
    plan.regions[1].parent = Some(select);
    let mut sites = Vec::new();
    let admission = DYNAMIC
        .admit_on(UIKit, &plan, |at, key| {
            if key == "select.child" {
                sites.push(at);
            }
        })
        .unwrap();
    assert_eq!(admission.missing.get("select.child"), Some(&1));
    assert_eq!(sites, [AdmissionSite::Node(NodesId(outside as u32))]);
}

#[test]
fn select_checks_shared_component_roots_and_each_slot_fill() {
    use exact_core_plan::vocab::NodeType;
    let plan = compile(
        r#"component App:
  view:
    column:
      select aria-label="Plan":
        option "Team" value="team"
      column:
        Label()
        Label()
      Panel():
        text "Free"
      Panel():
        text "Pro"
component Label:
  view:
    text "Business"
component Panel:
  slot
  view:
    column:
      children
"#,
    );
    let call = plan.component_uses[0].parent.unwrap();
    let outlet = plan.component_slots[0].parent.unwrap();
    let text = NodeType::Text as u8;
    let control = NodeType::Control as u8;
    let bindings = |kind| {
        plan.nodes
            .iter()
            .find(|n| n.node_type == kind && n.arm.is_none())
            .unwrap()
            .bindings
    };
    let select = bindings(control);
    let option = bindings(text);
    for parent in [call, outlet] {
        let mut probe = plan.clone();
        let n = &mut probe.nodes.to_mut()[parent.0 as usize];
        n.node_type = control;
        n.bindings = select;
        let result = DYNAMIC.admit_on(UIKit, &probe, |_, _| {}).unwrap();
        if FIXED_ONLY {
            assert_eq!(result.missing.get("select.options"), Some(&1));
            continue;
        }
        assert!(result.missing.contains_key("select.child"));
        for n in probe
            .nodes
            .to_mut()
            .iter_mut()
            .filter(|n| n.node_type == text)
        {
            n.bindings = option;
        }
        let result = DYNAMIC.admit_on(UIKit, &probe, |_, _| {}).unwrap();
        assert!(result.missing.is_empty(), "{:?}", result.missing);
    }
}
