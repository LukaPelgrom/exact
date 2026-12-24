use super::{run, run_any, Copy};

/// The walk holds an enum in the engine's stored form, which the property
/// checker cannot compare with a written variant: a property over an enum
/// is unknown, never held while the app reaches a state that breaks it, nor
/// false with a counterexample where it holds. A property over two stored
/// values still compares them.
#[test]
fn a_property_over_an_enum_is_unknown_not_a_wrong_verdict() {
    let app = Copy::of("tests/apps/unnamed", "enum-property");
    let source = "enum Mode = Light | Dark\nenum Pick = Nothing | One(id: number)\n\ncomponent App:\n  state mode = Mode.Light\n  state pick = Pick.Nothing\n  derive dark = mode == Mode.Dark\n  action toggle:\n    mode = mode == Mode.Light ? Mode.Dark : Mode.Light\n  action choose:\n    pick = Pick.One(1)\n  view:\n    column:\n      text dark ? \"dark\" : \"light\" testId=\"msg\"\n      button \"Toggle\" press=toggle testId=\"toggle\"\n      button \"Choose\" press=choose testId=\"choose\"\n";
    let properties = "always \"never dark\":\n  expect mode != Mode.Dark\n\nalways \"always light\":\n  expect mode == Mode.Light\n\nalways \"the derive is never true\":\n  expect !dark\n\nalways \"light or dark\":\n  expect mode == Mode.Light || mode == Mode.Dark\n\nalways \"nothing or not\":\n  expect pick == Pick.Nothing || pick != Pick.Nothing\n\nafter \"toggle\" \"toggle changes the mode\":\n  expect mode != old(mode)\n";
    std::fs::write(app.0.join("app.contract"), source).unwrap();
    std::fs::write(app.0.join("app.test.contract"), properties).unwrap();
    assert_eq!(run_any(&app.0, &["check"])["exit_code"], 0);
    let receipt = run(&app.0, &["verify", "--depth", "3"]);
    let properties =
        receipt["result"]["properties"].as_array().unwrap_or_else(|| panic!("{receipt}"));
    let property = |name: &str| {
        let found = properties.iter().find(|p| p["fact"] == name);
        found.unwrap_or_else(|| panic!("no {name} property: {receipt}")).clone()
    };
    for name in [
        "never dark",
        "always light",
        "the derive is never true",
        "light or dark",
        "nothing or not",
    ] {
        let claim = property(name);
        assert_eq!(claim["verdict"], "unknown", "{name}: {claim}");
        let why = claim["obligation"].as_str().unwrap_or_default();
        assert!(why.contains("an enum value"), "{name}: {claim}");
    }
    let stored = property("toggle changes the mode");
    assert_eq!(stored["verdict"], "held", "{stored}");
}
