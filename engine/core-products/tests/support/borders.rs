#[path = "border_cases.rs"]
mod border_cases;

use super::*;

#[test]
fn android_list_borders() {
    let mut counts = [0; 3];
    for (name, expected, src) in border_cases::matrix() {
        let plan = match contract::compile(&src) {
            Ok(p) => p,
            Err(e) => {
                assert_eq!(expected, "invalid", "{name}: {e}");
                assert_eq!(e.id, "lower-attr-value", "{name}");
                counts[0] += 1;
                continue;
            }
        };
        let refusal = exact_core_link::android_presenter_refusals(&plan).next();
        let reason = refusal.as_ref().map(|r| r.key.as_str());
        assert_eq!(
            reason,
            (expected == "refuse").then_some("host.android.border-pattern"),
            "{name}\n{src}"
        );
        assert_eq!(
            exact_core_link::plan_uses_border_patterns(&plan),
            refusal.is_some(),
            "{name}"
        );
        if expected == "refuse" {
            counts[1] += 1;
        } else {
            counts[2] += 1;
            if name == "clearcolor0" {
                assert!(!exact_core_link::plan_uses_colour_roles(&plan));
            }
            if matches!(expected, "guard" | "canvas") {
                assert!(exact_core_link::plan_uses_colour_roles(&plan));
                if cfg!(exact_no_scene_colours) {
                    continue;
                }
            }
            product(name, expected, plan);
        }
    }
    assert_eq!(counts, [26, 132, 20]);
}

fn product(name: &str, expected: &str, plan: Plan) {
    macro_rules! products {
        ($($case:literal),*) => {
            match name {
                $($case => {
                    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/", $case, ".links.rs"));
                    let engine = CoreEngine::<
                        { LINKS.data.is_some() },
                        { edits(&LINKS) },
                        { routes(&LINKS) },
                        { LINKS.selection() },
                    >::product(plan, 7, measured(), LINKS).unwrap();
                    check(engine, expected);
                })*
                _ => panic!("no product for {name}"),
            }
        }
    }
    products!(
        "example",
        "length",
        "mixed",
        "minb1",
        "propguard0",
        "propguard1",
        "solid",
        "off",
        "same",
        "flip",
        "boundary",
        "reverse",
        "constant",
        "membership",
        "isolated0",
        "isolated1",
        "clearcolor0",
        "clearcolor1",
        "derivedink",
        "deriveguard"
    );
}

fn check(mut engine: impl Engine, expected: &str) {
    engine
        .open("/")
        .unwrap_or_else(|err| panic!("{expected}: {err:?}"));
    let mut scene = Snapshot::default();
    let steps: &[&str] = match expected {
        "pick" | "long" | "hide" => &["start", "B", "A"],
        "repeat" => &["start", "clear"],
        _ => &["start", "both", "other", "clear", "reset"],
    };
    for &step in steps {
        if step != "start" {
            let node = match step {
                "A" => 2,
                "B" => 3,
                "clear" if expected == "repeat" => 1,
                id => find(&mut engine, id),
            };
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted, "{expected} {step}");
        }
        drain_scene(&mut engine, &mut scene);
        let edge = |node, width, ink| {
            assert!(scene.item(node).is_some());
            assert!(scene.row::<exact_scene::BorderPattern>(node).is_none());
            let row = scene.row::<exact_scene::Paint>(node).map(|r| r.0);
            let actual = row.map_or([0.; 4], |p| [p.top, p.right, p.bottom, p.left]);
            assert_eq!(actual, [width; 4], "{expected} {step} {node}");
            if width != 0. {
                let p = row.unwrap();
                assert_eq!(
                    [p.top_light, p.right_light, p.bottom_light, p.left_light],
                    [ink; 4],
                    "{expected} {step} {node}"
                );
                assert_eq!(
                    [p.top_dark, p.right_dark, p.bottom_dark, p.left_dark],
                    [ink; 4],
                    "{expected} {step} {node}"
                );
            }
        };
        let picked_a = matches!(step, "start" | "both" | "reset" | "A");
        let picked_b = matches!(step, "B" | "both" | "other");
        let pink = 0xd81b60ff;
        let grey = 0x90a4aeff;
        let blue = 0x123456ff;
        match expected {
            "pick" | "long" | "hide" => {
                for (node, picked) in [(2, picked_a), (3, picked_b)] {
                    if picked && expected != "long" {
                        edge(node, 2., pink);
                    } else {
                        edge(node, if expected == "hide" { 0. } else { 1. }, grey);
                    }
                }
            }
            "membership" => {
                for (id, picked) in [("A", picked_a), ("B", picked_b)] {
                    edge(find(&mut engine, id), if picked { 2. } else { 0. }, pink);
                }
            }
            "repeat" => edge(1, if picked_a { 2. } else { 1. }, blue),
            _ => {
                let (width, ink) = match expected {
                    "present" if picked_a => (3., blue),
                    "absent" if !picked_a => (3., blue),
                    "empty" if step == "clear" => (3., blue),
                    "reverse" if step == "clear" => (1., grey),
                    "present" | "absent" | "empty" | "reverse" | "off" => (0., 0),
                    "same" => (3., blue),
                    "ink" => (3., if picked_b { 0x112233ff } else { 0xaacceeff }),
                    "canvas" => (3., 0),
                    "guard" => (if picked_a { 2. } else { 1. }, 0),
                    "flip" if picked_a => (2., pink),
                    "boundary" if step == "both" => (2., pink),
                    "flip" | "boundary" => (1., grey),
                    _ => panic!("{expected}"),
                };
                let node = find(&mut engine, "probe");
                edge(node, width, ink);
                #[cfg(not(exact_no_scene_colours))]
                if matches!(expected, "guard" | "canvas") {
                    let (roles, _) = scene.row::<exact_scene::ColourRoles>(node).unwrap();
                    assert_eq!(
                        [roles.top, roles.right, roles.bottom, roles.left],
                        [exact_scene::ColourRole::CanvasText; 4],
                        "{expected} {step}"
                    );
                }
            }
        }
    }
}
