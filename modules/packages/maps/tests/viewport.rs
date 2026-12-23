use exact_module_door::{Binding, ModuleDoor, PermissionState};
use exact_module_doubles::{L1SessionHost, ReducerInput};
use exact_module_schema::Target;
use exact_pkg_maps::{double::MapReducer, schema, EVENT, PACKAGE_ID, PROVIDER};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn seeded_map_viewport_rejects_a_bad_coordinate_and_a_refused_host() {
    for target in Target::ALL {
        let mut door =
            ModuleDoor::new(1, 1, target, vec![schema()], Default::default(), false).unwrap();
        door.bind_package(
            PACKAGE_ID,
            PROVIDER,
            Binding::Double,
            BTreeSet::from(["core".into()]),
            true,
            PermissionState::Granted,
        )
        .unwrap();
        let supported = matches!(target, Target::Ios | Target::Macos);
        assert_eq!(
            door.availability(PACKAGE_ID, "core", &BTreeMap::new())
                .is_callable(),
            supported
        );
        let mut host = L1SessionHost::new(PACKAGE_ID, PROVIDER, Binding::Double, MapReducer);
        let region = json!({
            "center": {"latitude": 12.5, "longitude": 179.5}, "zoom": 5.5,
            "bounds": {"north": 14, "south": 11, "west": 178, "east": -179}
        });
        let mut invalid = region.clone();
        invalid["center"]["latitude"] = json!(91);
        let mut coordinators = Default::default();
        for payload in [invalid, region.clone(), region.clone()] {
            host.apply_input(
                &mut door,
                &mut coordinators,
                ReducerInput::Stimulus {
                    kind: EVENT.into(),
                    payload,
                },
            )
            .unwrap();
        }
        if supported {
            assert_eq!(host.emitted_stream_items[EVENT], [region]);
        } else {
            assert!(host.emitted_stream_items.is_empty());
        }
    }
}
