use super::set_bundle_version;
use core_foundation::{base::TCFType, dictionary::CFDictionary, string::CFString};
use exact_core_plan::host_facts::{project, HostFacts};
use exact_plan::Value;

#[test]
fn installed_bundle_fields_survive_a_change_of_delivery_state() {
    let plan = contract::compile(
        r#"type Delivery = { buildNumber: string, version: string }
component App:
  resource d = exactDelivery() as shape Delivery
  view:
    text d.version + d.buildNumber
"#,
    )
    .unwrap();
    let info = CFDictionary::from_CFType_pairs(&[
        (
            CFString::new("CFBundleVersion"),
            CFString::new("427").as_CFType(),
        ),
        (
            CFString::new("CFBundleShortVersionString"),
            CFString::new("2.7.1").as_CFType(),
        ),
    ]);
    let mut facts = HostFacts::default();
    set_bundle_version(&mut facts.delivery, &info);
    facts.delivery.staged = true;
    assert_eq!(
        project(&plan, &plan.resources[0], &facts),
        Some(Value::record(vec![Value::str("427"), Value::str("2.7.1")]))
    );
}
