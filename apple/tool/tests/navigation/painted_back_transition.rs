use super::super::checkpoint::walk_publications;
use super::{
    build, fixture, json, last, painted_backing::appearance, prepare_native, walk, Options, Result,
    Simulator, Value,
};

#[test]
#[ignore = "reads the entering controller's backing at the start of a native Back transition"]
fn back_starts_with_an_opaque_entering_controller() -> Result<()> {
    prepare_native()?;
    let source = fixture(
        "painted-back-transition",
        include_str!("painted_back_transition.contract"),
    );
    let mut device = Simulator::create()?;
    let steps = [json!({"press":"Show detail"}), json!({"back":"true"})];
    let mut mismatches = Vec::new();
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "painted-back-transition",
            &source,
        )?;
        for style in ["light", "dark"] {
            appearance(&device, style)?;
            let record = walk(&mut device, &product, "/", &steps, "")?;
            let states = record["walk"].as_array().unwrap();
            assert_eq!(states.len(), 3, "{record}");
            assert_eq!(
                states[1]["stack"]["entryBackings"]
                    .as_array()
                    .unwrap()
                    .len(),
                2
            );
            assert_eq!(last(&record)["refusal"], "");
            assert_eq!(
                last(&record)["stack"]["entryBackings"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
            eprintln!(
                "Back dev={development} {style}: initial {}, pushed {}, entering={}, last {}",
                states[0]["stack"]["entryBackings"],
                states[1]["stack"]["entryBackings"],
                states[1]["enteringBacking"],
                last(&record)["stack"]["entryBackings"]
            );
            if states[1]["enteringBacking"] != 1 {
                mismatches.push(format!("development={development} {style}: Back starts with {} backing, expected system backing", states[1]["enteringBacking"]));
            }
            if development && style == "light" {
                let seeded = walk(&mut device, &product, "/", &steps, "keeps-covered-backing")?;
                assert_eq!(last(&seeded)["refusal"], "");
                assert_eq!(seeded["walk"][1]["enteringBacking"], 0);
                assert_eq!(seeded["walk"][1]["stack"]["backing"], 1);
                eprintln!("keeps-covered-backing: refused at the start of Back");
            }
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    device.delete()
}

fn visits(record: &Value) -> Vec<(&str, usize)> {
    let detail = &record["walk"][1];
    let content_top = detail["stack"]["contentFrame"][1].as_f64().unwrap();
    assert!(
        detail["labels"].as_array().unwrap().iter().any(|label| {
            label["text"] == "Detail screen"
                && label["shown"] == true
                && label["frame"][1].as_f64().unwrap() >= content_top
                && label["ink"].as_u64().unwrap() > 0
        }),
        "Detail screen must paint below the navigation bar: {detail}"
    );
    record["walk"]
        .as_array()
        .expect("history checkpoints")
        .iter()
        .map(|state| {
            let url = state["url"].as_str().expect("session URL");
            let stack = state["stack"]["entryBackings"]
                .as_array()
                .expect("UIKit stack");
            (url, stack.len())
        })
        .collect()
}

fn history_errors(states: &[(&str, usize)]) -> Vec<String> {
    let expected = [
        ("launch", "/", 1),
        ("Show detail", "/detail", 2),
        ("Back", "/", 1),
    ];
    assert_eq!(states.len(), expected.len());
    let mut errors = Vec::new();
    for ((step, url, depth), &(actual, count)) in expected.into_iter().zip(states) {
        if (actual, count) != (url, depth) {
            errors.push(format!(
                "after {step} expected {url} at depth {depth}, saw {actual} at depth {count}"
            ));
        }
    }
    errors
}

#[test]
#[ignore = "reads the session URL and UIKit stack on an owned simulator"]
fn one_push_and_back_visit_exactly_two_screens() -> Result<()> {
    let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert_eq!(
        exact_apple_tool::root(),
        checkout.canonicalize().expect("workspace exists"),
        "unset EXACT_TOOLCHAIN_ROOT to check the simulator host from this checkout"
    );
    prepare_native()?;
    // Pushing the top URL again coalesces. A detour adds a visit without changing the destination.
    let contract = include_str!("native_history.contract");
    let push = r#"nav = push(nav, "/detail")"#;
    assert_eq!(contract.matches(push).count(), 1);
    let extra = contract.replace(push, r#"nav = push(push(nav, "/detour"), "/detail")"#);
    let build = |name: &str, development, source: &str| {
        build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            name,
            &fixture(name, source),
        )
    };
    let release = build("native-history", false, contract)?;
    let development = build("native-history", true, contract)?;
    let detour = build("native-history-detour", true, &extra)?;
    let steps = [json!({"press":"Show detail"}), json!({"back":"true"})];
    let records = walk_publications(
        "history",
        &steps,
        &release,
        &development,
        (&detour, ""),
        None,
        |index| index == 1,
    )?;
    for (mode, record) in ["release", "development"].into_iter().zip(&records) {
        let states = visits(record);
        eprintln!("history {mode} {states:?}");
        let errors = history_errors(&states);
        assert!(
            errors.is_empty(),
            "{mode} history diverged {}",
            errors.join(", ")
        );
    }
    let states = visits(&records[2]);
    eprintln!("history detour {states:?}");
    let errors = history_errors(&states);
    assert_eq!(
        errors,
        [
            "after Show detail expected /detail at depth 2, saw /detail at depth 3",
            "after Back expected / at depth 1, saw /detour at depth 2",
        ]
    );
    eprintln!("seed refused: ios-extra-native-visit :: {}", errors[0]);
    Ok(())
}
