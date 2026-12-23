use exact_game_core::authoring::{describe, Node};
use exact_game_core::*;
use exact_game_scene_text::{check, Desc};

#[derive(Clone, Copy, Default, Data)]
struct Daylight {
    #[hint(0.0..=8.0, step = 0.1, group = "sun")]
    #[data(default)]
    sun: f32,
    #[hint(colour)]
    colour: [f32; 3],
    #[hint(angle)]
    angle: f32,
}
authored! { Listed { params: [], tables: [], looks: [Daylight] } }
struct Picture;
impl Game for Picture {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn hints(desc: &Desc) {
    let fields: Vec<_> = desc
        .description
        .nodes
        .iter()
        .filter_map(|node| {
            if let Node::Hint {
                extent,
                step,
                group,
                kind,
                ..
            } = node
            {
                Some((extent, step, group.as_str(), kind.as_str()))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        fields,
        [
            (&Some([0.0, 8.0]), &Some(0.1), "sun", ""),
            (&None, &None, "", "colour"),
            (&None, &None, "", "angle")
        ]
    );
}

#[test]
fn fields_carry_each_hint_once_without_constraining_their_values() {
    let d = describe::<Picture, Listed>().unwrap();
    let desc = Desc::read(&d.export()).unwrap();
    hints(&desc);
    let verdict = check(
        &desc,
        &[(
            "light.scene".into(),
            "looks of Daylight\n  clear { sun: 12.0, colour: [1.0, 0.5, 0.2], angle: 0.5 }\n"
                .into(),
        )],
    );
    assert!(verdict.diagnostics.is_empty(), "{:?}", verdict.diagnostics);
}

#[test]
#[cfg(debug_assertions)]
fn seeded_dropped_and_duplicated_hints_are_refused() {
    for duplicate in [false, true] {
        let mut d = describe::<Picture, Listed>().unwrap();
        let at = d
            .nodes
            .iter()
            .position(|n| matches!(n, Node::Hint { .. }))
            .unwrap();
        if duplicate {
            d.nodes.push(d.nodes[at].clone());
        } else if let Node::Hint { group, .. } = &mut d.nodes[at] {
            group.clear();
        }
        let desc = Desc::read(&d.export()).unwrap();
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hints(&desc))).is_err());
    }
}

/// A component whose fields carry hints, or none.
mod gauged {
    use exact_game_core::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    pub struct Gauge {
        #[hint(0..=10)]
        pub level: i8,
        pub plain: i8,
        #[hint(0.0..=1.0, step = 0.1)]
        pub share: f32,
        pub ratio: f32,
        pub rgb: [f32; 3],
    }
    components! { saved: [Gauge] }
}

/// Prefab parameters whose fields carry other hints, or none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Levels {
    #[hint(0..=5)]
    hinted: i8,
    plain: i8,
    #[hint(0.0..=8.0, step = 0.5)]
    share: f32,
    #[hint(colour)]
    tint: [f32; 3],
}
authored! { WithLevels { params: [Levels::default], tables: [], looks: [] } }
struct Gauges;
impl Game for Gauges {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(gauged::list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// LLP 1183.012 V3: a hint is not a constraint, so a parameter fills a place
/// of its own type whichever of them carries a hint.
#[test]
fn a_hint_on_either_side_leaves_a_parameter_filling_its_type() {
    let d = describe::<Gauges, WithLevels>().unwrap();
    let desc = Desc::read(&d.export()).unwrap();
    let prefab = |fields: &str| {
        let text = format!("prefab p(Levels)\n  entity\n    Gauge {{ {fields} }}\n");
        check(&desc, &[("p.scene".into(), text)])
    };
    let fits = prefab("level: $hinted, plain: $hinted, share: $share, ratio: $share, rgb: $tint");
    assert!(fits.diagnostics.is_empty(), "{:?}", fits.diagnostics);
    let fits = prefab("level: $plain, plain: $plain, share: 0.5, ratio: 0.5, rgb: [0.0, 0.0, 0.0]");
    assert!(fits.diagnostics.is_empty(), "{:?}", fits.diagnostics);
    // A hint does not let a parameter fill another type.
    let refused = prefab("level: $plain, plain: $plain, share: $hinted, ratio: 0.5, rgb: $tint");
    let ids: Vec<_> = refused.diagnostics.iter().map(|d| d.fault.id).collect();
    assert_eq!(ids, ["K-param"], "{:?}", refused.diagnostics);
}
