#![allow(unexpected_cfgs)]
#![cfg(any(debug_assertions, exact_game_development))]
use exact_game_core::*;

#[derive(Clone, Copy, Data)]
struct Hour(u8);

#[development_commands]
#[derive(Clone, Copy, Data)]
enum Commands {
    Hour {
        #[hint(0..=23, step = 1, group = "clock")]
        hour: Hour,
    },
    Grow,
    DevFill(#[hint(0..=65536)] u32),
}
struct Empty;
impl Game for Empty {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn finalize_description(d: &mut authoring::Description) {
        d.commands::<Commands>();
    }
}
fn ask(op: &str, path: &str, value: &str) -> String {
    ask_of::<Empty>(op, path, value)
}
fn ask_of<G: Game<Args = ()>>(op: &str, path: &str, value: &str) -> String {
    let d = authoring::describe::<G, ()>().unwrap();
    let hex: String = d.export().iter().map(|b| format!("{b:02x}")).collect();
    let description = format!("bytes:{hex}");
    let input = format!(
        "{op} {} {} {}\n{description}{path}{value}\n.\n",
        description.len(),
        path.len(),
        value.len()
    );
    let mut output = vec![];
    assert_eq!(
        exact_game_scene_text::resident(input.as_bytes(), &mut output),
        0
    );
    String::from_utf8(output).unwrap()
}

#[test]
fn declaration_generates_controls_and_checker_encodes_or_refuses_fields() {
    let description = ask("describe", "", "");
    assert!(description.contains("\"commands\":["), "{description}");
    assert!(description.contains("\"extent\":[0,23]"), "{description}");
    assert!(description.contains("\"name\":\"Grow\""), "{description}");
    assert!(
        description
            .contains("\"name\":\"DevFill\",\"form\":\"positional\",\"fields\":[{\"name\":\"0\""),
        "{description}"
    );
    let fill = format!("{}/DevFill", <Commands as data::DevelopmentCommands>::NAME);
    let accepted = ask("command", &fill, "4");
    assert!(
        accepted.contains("\"payload\":\"0200000004000000\""),
        "{accepted}"
    );
    let path = format!("{}/Hour", <Commands as data::DevelopmentCommands>::NAME);
    let accepted = ask("command", &path, "{ hour: 18 }");
    assert!(
        accepted.contains("\"payload\":\"0000000012\""),
        "{accepted}"
    );
    for fields in ["{ hour: 24 }", "{ hour: -1 }", "{ hour: 1.5 }", "{}"] {
        let refused = ask("command", &path, fields);
        assert!(refused.contains("\"ok\":false"), "{fields}: {refused}");
    }
}

#[development_commands]
#[derive(Clone, Copy, Data)]
enum Unsupported {
    Toggle {
        #[hint(0..=1)]
        value: bool,
    },
}
#[test]
fn an_extent_on_an_incomparable_command_field_refuses_the_description() {
    struct Invalid;
    impl Game for Invalid {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn finalize_description(d: &mut authoring::Description) {
            d.commands::<Unsupported>();
        }
    }
    let refused = authoring::describe::<Invalid, ()>().unwrap_err();
    assert!(
        refused.contains("extent") && refused.contains("number"),
        "{refused}"
    );
}

#[test]
fn a_numeric_wrapper_keeps_its_command_extent() {
    let path = format!("{}/Hour", <Commands as data::DevelopmentCommands>::NAME);
    let refused = ask("command", &path, "{ hour: 24 }");
    assert!(refused.contains("\"ok\":false"), "{refused}");
}

#[derive(Clone, Copy, Data)]
struct Tenth(f32);
impl Default for Tenth {
    fn default() -> Self {
        Self(0.1)
    }
}
#[development_commands]
#[derive(Clone, Copy, Data)]
enum Reals {
    Push {
        #[hint(0.0..=0.1)]
        amount: f32,
    },
    Dim {
        #[hint(0.7..=1.0)]
        level: f32,
    },
    Wide {
        #[hint(0.0..=0.1)]
        amount: f64,
    },
    Fade {
        #[data(default)]
        #[hint(0.0..=0.1)]
        rate: Tenth,
    },
}

/// An `f32` field holds its extent's ends as `f32`s: the ends the panel
/// offers, and a default at an end, are inside, as for an `f64` field.
#[test]
fn an_f32_field_takes_both_ends_of_its_extent() {
    struct Real;
    impl Game for Real {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn finalize_description(d: &mut authoring::Description) {
            d.commands::<Reals>();
        }
    }
    let name = <Reals as data::DevelopmentCommands>::NAME;
    for (command, value, inside) in [
        ("Push", "{ amount: 0.0 }", true),
        ("Push", "{ amount: 0.1 }", true),
        ("Push", "{ amount: 0.2 }", false),
        ("Dim", "{ level: 0.7 }", true),
        ("Dim", "{ level: 1.0 }", true),
        ("Dim", "{ level: 0.69 }", false),
        ("Wide", "{ amount: 0.1 }", true),
        ("Fade", "{ rate: 0.1 }", true),
        ("Fade", "{}", true),
        ("Fade", "{ rate: 0.11 }", false),
    ] {
        let answer = ask_of::<Real>("command", &format!("{name}/{command}"), value);
        assert_eq!(
            answer.contains("\"ok\":true"),
            inside,
            "{command} {value}: {answer}"
        );
    }
    let refused = ask_of::<Real>("command", &format!("{name}/Push"), "{ amount: 0.2 }");
    assert!(
        refused.contains("0.2 is outside extent 0..=0.1"),
        "{refused}"
    );
}
