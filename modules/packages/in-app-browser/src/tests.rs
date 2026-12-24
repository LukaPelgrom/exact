use super::*;

#[test]
fn one_foreground_press_owns_the_browser_until_cancellation() {
    check_reader(schema());
}

#[test]
#[should_panic(expected = "missing user activation")]
fn seeded_call_without_a_press_opens_a_tab() {
    let mut reader = schema();
    reader.operations[0].requires_user_activation = false;
    check_reader(reader);
}

#[test]
#[should_panic(expected = "missing foreground screen")]
fn seeded_hidden_screen_opens_a_tab() {
    let mut reader = schema();
    reader.operations[0].requires_foreground = false;
    check_reader(reader);
}

fn check_reader(reader: ModuleSchema) {
    use exact_module_door::{
        lease::HostCoordinatorRegistry, Binding, CallOrigin, DoorError, ModuleDoor, PermissionState,
    };
    use std::collections::BTreeMap;

    let mut door =
        ModuleDoor::new(1, 1, Target::Ios, vec![reader], Default::default(), false).unwrap();
    door.bind_package(
        PACKAGE_ID,
        "default",
        Binding::Double,
        [CORE.into()].into(),
        true,
        PermissionState::Granted,
    )
    .unwrap();
    let mut host = HostCoordinatorRegistry::default();
    let args = BTreeMap::from([("url".into(), "https://example.org/".into())]);
    let open = |door: &mut ModuleDoor, host: &mut HostCoordinatorRegistry, pressed, foreground| {
        door.admit_call(
            host,
            PACKAGE_ID,
            OPEN,
            &args,
            1,
            CallOrigin::UserGesture,
            pressed,
            foreground,
            false,
            None,
            None,
        )
    };
    assert!(
        matches!(
            open(&mut door, &mut host, false, true),
            Err(DoorError::UserActivationRequired { .. })
        ),
        "missing user activation"
    );
    assert!(
        matches!(
            open(&mut door, &mut host, true, false),
            Err(DoorError::ForegroundRequired { .. })
        ),
        "missing foreground screen"
    );
    let (call, _) = open(&mut door, &mut host, true, true).unwrap();
    assert!(matches!(
        open(&mut door, &mut host, true, true),
        Err(DoorError::Busy { .. })
    ));
    door.cancel_call(&mut host, call.request_id);
    assert!(door.pending_call(call.request_id).is_none());
    open(&mut door, &mut host, true, true).unwrap();
}
