use super::{viewport, wire::Mirror};
use exact_android::{FixedMeasure, Session};
use exact_engine_api::SafeAreaInsets;
use std::path::PathBuf;

#[test]
fn android_account_refreshes_after_sign_in_and_sign_out() {
    use exact_plan::Value;
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/account/app.contract");
    let plan = contract::compile_path(&source).unwrap();
    let mut session = Session::boot(
        &plan.encode(),
        71,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    let mut tick = 0;
    for (press, operation, subject) in [
        ("", "", ""),
        ("login", "exactSignIn", "reader"),
        ("logout", "exactSignOut", ""),
    ] {
        let mut answer = |session: &mut Session, operation: &str, subject: &str| {
            let (ticket, activation) = super::wire::local_call(
                &session.take_local_calls(),
                "exact/account",
                operation,
                Value::list(vec![]),
            );
            assert_eq!(activation != 0, operation != "exactAccount");
            let row = plan
                .sources
                .iter()
                .find(|r| plan.str(r.name) == operation)
                .unwrap();
            let value = Value::record(
                plan.type_(row.ty)
                    .fields
                    .iter()
                    .map(|field| match plan.str(plan.field(field).name) {
                        "state" => Value::str(if subject.is_empty() {
                            "signed-out"
                        } else {
                            "signed-in"
                        }),
                        "subject" => Value::str(subject),
                        "ok" => Value::Bool(true),
                        "code" => Value::str("ok"),
                        _ => panic!(),
                    })
                    .collect(),
            );
            tick += 10;
            assert!(session.complete_local_call(ticket, Some(value.to_bytes()), tick));
            assert!(!session.complete_local_call(ticket, None, tick));
        };
        if !press.is_empty() {
            let node = mirror.by_test_id(press).unwrap();
            assert!(session.press(
                mirror.revision,
                node,
                mirror.nodes[&node].generation,
                if press == "login" { 12 } else { 32 }
            ));
            answer(&mut session, operation, "");
        }
        answer(&mut session, "exactAccount", subject);
        mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        let state = mirror.by_test_id("state").unwrap();
        assert_eq!(
            mirror.nodes[&state].text,
            if subject.is_empty() {
                "signed-out"
            } else {
                "signed-in"
            }
        );
    }
}

#[cfg(feature = "app-modules")]
#[test]
fn local_stream_preserves_one_lease_until_resource_stop_and_rejects_stale_samples() {
    use exact_plan::Value;
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/native-calls-demo/app.contract");
    let plan = contract::compile_path(&source).unwrap();
    let mut session = Session::boot(
        &plan.encode(),
        73,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    let toggle = mirror.by_test_id("stream").unwrap();
    assert!(session.press(
        mirror.revision,
        toggle,
        mirror.nodes[&toggle].generation,
        10
    ));
    let frame = session.take_local_calls();
    let ticket = u64::from_le_bytes(frame[4..12].try_into().unwrap());
    assert_eq!(
        u64::from_le_bytes(frame[12..20].try_into().unwrap()),
        0,
        "a resource remains unactivated when a press reveals it"
    );
    let first = Value::from("First").to_bytes();
    assert!(!session.publish_local_sample(ticket, 1, &Value::Bool(true).to_bytes(), 11));
    assert!(!session.publish_local_sample(ticket, 2, &first, 12));
    assert!(session.publish_local_sample(ticket, 1, &first, 13));
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    let node = mirror.by_test_id("sample").unwrap();
    assert_eq!(mirror.nodes[&node].text, "First");
    assert!(!session.publish_local_sample(ticket, 1, &first, 14));
    assert!(session.publish_local_sample(ticket, 2, &Value::from("Second").to_bytes(), 15));
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_eq!(mirror.nodes[&node].text, "Second");
    assert!(session.press(
        mirror.revision,
        toggle,
        mirror.nodes[&toggle].generation,
        20
    ));
    let revoke = session.take_local_calls();
    assert_eq!(
        i64::from_le_bytes(revoke[4..12].try_into().unwrap()),
        -(ticket as i64)
    );
    assert!(!session.publish_local_sample(ticket, 3, &first, 21));
    assert!(!session.complete_local_call(ticket, Some(first), 30));
}

#[test]
fn local_presentation_activation_belongs_to_one_accepted_input() {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/native-calls-demo/app.contract");
    let plan = contract::compile_path(&source).unwrap();
    let mut session = Session::boot(
        &plan.encode(),
        75,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    let open = mirror.by_test_id("open").unwrap();
    let generation = mirror.nodes[&open].generation;
    assert!(!session.press(mirror.revision, open, generation + 1, 15));
    assert!(session.take_local_calls().is_empty());
    assert!(session.press(mirror.revision, open, generation, 20));
    let frame = session.take_local_calls();
    assert_ne!(u64::from_le_bytes(frame[12..20].try_into().unwrap()), 0);
    let ticket = u64::from_le_bytes(frame[4..12].try_into().unwrap());
    assert!(session.complete_local_call(
        ticket,
        Some(exact_plan::Value::from("done").to_bytes()),
        30
    ));
    assert!(!session.complete_local_call(ticket, None, 38));
}
