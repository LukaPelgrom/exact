use super::*;

fn check(mut engine: impl Engine) {
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    drain_scene(&mut engine, &mut scene);
    for on in [true, false] {
        let width = |engine: &mut _, id| scene.item(find(engine, id)).unwrap().node.width;
        assert_eq!(width(&mut engine, "share"), 150.);
        assert_eq!(
            width(&mut engine, "share-choice"),
            if on { 150. } else { 100. }
        );
        assert_eq!(
            width(&mut engine, "share-open"),
            if on { 160. } else { 100. }
        );
        let weight = find(&mut engine, "weight");
        let (style, _) = scene.row::<exact_scene::TextStyle>(weight).unwrap();
        assert_eq!(style.weight, if on { 700 } else { 500 });
        #[cfg(exact_native)]
        check_effects(&mut engine, &scene, on);

        let node = find(&mut engine, "flip");
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        drain_scene(&mut engine, &mut scene);
    }
}

// Only a native engine publishes opacity and press feedback.
#[cfg(exact_native)]
fn check_effects(engine: &mut impl Engine, scene: &Snapshot, on: bool) {
    use exact_scene::{motion::press_flag, Effect, PressFeedback};
    let (dim, faint) = (0.6, 0.25);
    let choice = if on { dim } else { faint };
    let mixed = if on { dim } else { 0.5 };
    let rows = ["row-a", "row-b"].into_iter().take(if on { 1 } else { 2 });
    for (id, expected) in [
        ("fixed", dim),
        ("choice", choice),
        ("mixed", mixed),
        ("open", if on { 0.2 } else { 0.8 }),
    ]
    .into_iter()
    .chain(rows.map(|id| (id, choice)))
    {
        let (effect, _) = scene.row::<Effect>(find(engine, id)).unwrap();
        assert_eq!(effect.opacity, expected, "{id}");
    }
    let (relative, _) = scene.row::<PressFeedback>(find(engine, "flip")).unwrap();
    assert_eq!(
        (relative.flags, relative.opacity),
        (press_flag::HAS_OPACITY, faint)
    );
    let (press, _) = scene.row::<PressFeedback>(find(engine, "press")).unwrap();
    assert_ne!(press.flags & press_flag::OPACITY_ABSOLUTE, 0);
    assert_eq!((press.opacity, press.scale), (dim, 0.9));
}

fn plan() -> Plan {
    Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/number-tokens.plan"
    )))
    .unwrap()
}

#[test]
fn number_tokens_reach_the_scene_in_the_full_engine() {
    check(CoreEngine::new(&plan(), 7, measured()).unwrap());
}

macro_rules! generated {
    ($name:ident, $links:literal, $column:expr) => {
        #[test]
        fn $name() {
            const LINKS: Links = include!(concat!(env!("OUT_DIR"), $links));
            let inputs = HostInputs {
                column: $column,
                ..measured()
            };
            check(
                CoreEngine::<
                    { LINKS.data.is_some() },
                    { edits(&LINKS) },
                    { routes(&LINKS) },
                    { LINKS.selection() },
                >::product(&plan(), 7, inputs, LINKS)
                .unwrap(),
            );
        }
    };
}

generated!(
    number_tokens_reach_the_scene_with_generated_ios_links,
    "/number-tokens.links.rs",
    StyleColumn::Ios
);
generated!(
    number_tokens_reach_the_scene_with_generated_android_links,
    "/number-tokens.android.rs",
    StyleColumn::Web
);
