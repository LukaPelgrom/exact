use super::*;
use exact_scene::{ClipRect, Paint, Slop};

pub fn programs() -> Vec<Value> {
    let mut overflow = super::schema::base();
    overflow
        .items
        .iter_mut()
        .find(|i| i.node.node == 2)
        .unwrap()
        .node
        .y = 180.;
    let mut scrolling = app("overflowing-label-can-scroll", vec![overflow]);
    scrolling["personScroll"] = json!(true);
    scrolling["scrollTarget"] = json!(2);
    let mut slop = super::schema::base();
    let parent = &mut slop
        .items
        .iter_mut()
        .find(|i| i.node.node == 70)
        .unwrap()
        .node;
    parent.flags = flag::FOCUSABLE;
    parent.width = 5.;
    slop.sides.slops.insert(
        1,
        (
            Slop {
                node: 1,
                left: 20.,
                ..Default::default()
            },
            String::new(),
        ),
    );
    let mut slop = app("slop-past-a-view-parent", vec![slop]);
    slop["personScroll"] = json!(true);
    slop["hitSlop"] = json!(1);
    slop["press"] = json!(1);
    let mut paint = Tables {
        roots: vec![1, 3],
        items: vec![
            node(1, Kind::Pressable, vec![]),
            node(3, Kind::Pressable, vec![]),
        ],
        ..Default::default()
    };
    for i in &mut paint.items {
        i.node.height = 100.;
    }
    paint.items[1].node.x = 180.;
    let p = Paint {
        node: 1,
        background_light: 0x334455ff,
        background_dark: 0x334455ff,
        top: 10.,
        right: 20.,
        bottom: 30.,
        left: 40.,
        top_light: 0xff0000ff,
        top_dark: 0xff0000ff,
        right_light: 0x00ff00ff,
        right_dark: 0x00ff00ff,
        bottom_light: 0x0000ffff,
        bottom_dark: 0x0000ffff,
        left_light: 0xffff00ff,
        left_dark: 0xffff00ff,
        top_left_x: 24.,
        top_left_y: 24.,
        top_right_x: 12.,
        top_right_y: 12.,
        bottom_right_x: 20.,
        bottom_right_y: 20.,
        bottom_left_x: 8.,
        bottom_left_y: 8.,
    };
    paint.sides.paints.insert(1, (p, String::new()));
    paint.sides.paints.insert(
        3,
        (
            Paint {
                node: 3,
                top_left_x: 0.,
                top_left_y: 0.,
                top_right_x: 0.,
                top_right_y: 0.,
                bottom_right_x: 0.,
                bottom_right_y: 0.,
                bottom_left_x: 0.,
                bottom_left_y: 0.,
                ..p
            },
            String::new(),
        ),
    );
    let mut painted = app("web-border-corners-and-joins", vec![paint]);
    // Chrome, at scale one: solid interiors and points on either side of each diagonal join.
    painted["webPixels"] = json!([
        [1, 0, 0, [0, 0, 0, 0]],
        [1, 24, 1, [255, 0, 0, 255]],
        [1, 80, 50, [51, 68, 85, 255]],
        [3, 1, 1, [255, 255, 0, 255]],
        [3, 20, 1, [255, 0, 0, 255]],
        [3, 20, 8, [255, 255, 0, 255]],
        [3, 159, 1, [0, 255, 0, 255]]
    ]);
    let mut clipped = super::schema::base();
    clipped.sides.clips.insert(
        50,
        (
            ClipRect {
                node: 50,
                x: 5.,
                y: 5.,
                width: 140.,
                height: 85.,
            },
            String::new(),
        ),
    );
    let mut clipped = app("scroll-clip-stays-in-own-box", vec![clipped]);
    clipped["personScroll"] = json!(true);
    clipped["fixedClip"] = json!(50);
    let mut pages = list();
    pages.items[0].node.width = 400.;
    for (visit, id) in [(1, 1), (2, 3)] {
        pages.sides.entries.insert(
            visit,
            (
                Entry {
                    visit,
                    node: id,
                    outlet: 100,
                    order: visit as u32,
                    ..Default::default()
                },
                format!("/{visit}"),
            ),
        );
    }
    let mut back = app("back-follows-previous-title", vec![pages]);
    back["pop"] = json!(100);
    back["previousTitle"] = json!("Previous page");
    let mut boxed = Tables {
        roots: vec![1],
        items: vec![node(1, Kind::Box, vec![])],
        ..Default::default()
    };
    boxed.sides.paints.insert(
        1,
        (
            Paint {
                node: 1,
                background_light: 0xff0000ff,
                background_dark: 0xff0000ff,
                ..Default::default()
            },
            String::new(),
        ),
    );
    // Whole, then a Paint-only removal and a Paint-only upsert: each retiers the box on UIKit.
    let mut plain = boxed.clone();
    plain.sides.paints.clear();
    let mut boxed = app(
        "paint-row-requires-uikit-view",
        vec![boxed.clone(), plain, boxed],
    );
    boxed["paintRequiresView"] = json!(1);
    let disabled = super::schema::named("Node.flags.disabled", "set", "disabled-platform-trait");
    let mut reading = list();
    reading
        .items
        .iter_mut()
        .find(|i| i.node.node == 3)
        .unwrap()
        .node
        .y = 200.;
    reading.sides.entries.insert(
        1,
        (
            Entry {
                visit: 1,
                node: 1,
                outlet: 100,
                ..Default::default()
            },
            "/1".into(),
        ),
    );
    reading.sides.entries.insert(
        2,
        (
            Entry {
                visit: 2,
                order: 1,
                ..Default::default()
            },
            "/2".into(),
        ),
    );
    let mut reading = app("back-reads-before-outside", vec![reading]);
    reading["backBeforeOutside"] = json!(3);
    let mut cases = vec![
        scrolling, slop, painted, clipped, back, boxed, disabled, reading,
    ];
    cases.extend(outlet_overlap());
    cases.extend(border_rings());
    cases.extend(removal_orders());
    cases.extend(overlapping_boxes());
    cases.push(clipped_input());
    cases.extend(first_revision_fills());
    cases
}
/// Two outlets with frames of their own, each holding one entry. The first in the scene's
/// order has the greater id: the viewport is its, and not that of the least id.
fn viewport_follows_the_first_outlet() -> Value {
    let mut t = Tables {
        roots: vec![200, 100],
        items: vec![
            node(200, Kind::Box, vec![3]),
            node(3, Kind::Pressable, vec![4]),
            node(4, Kind::Text, vec![]),
            node(100, Kind::Box, vec![1]),
            node(1, Kind::Pressable, vec![2]),
            node(2, Kind::Text, vec![]),
        ],
        ..Default::default()
    };
    for (outlet, y) in [(200, 0.), (100, 300.)] {
        let frame = &mut t.items.iter_mut().find(|i| i.node.node == outlet).unwrap();
        (frame.node.y, frame.node.width, frame.node.height) = (y, 300., 240.);
    }
    for (id, text) in [(2, "First"), (4, "Second")] {
        let row = exact_scene::Text {
            node: id,
            ..Default::default()
        };
        t.sides.texts.insert(u64::from(id), (row, text.into()));
    }
    for (visit, node, outlet) in [(1, 3, 200), (2, 1, 100)] {
        let entry = Entry {
            visit,
            node,
            outlet,
            ..Default::default()
        };
        t.sides.entries.insert(visit, (entry, format!("/{visit}")));
    }
    let mut c = app("viewport-follows-the-first-outlet", vec![t]);
    c["viewportOutlet"] = json!(200);
    c
}
// Outlet overlap and view ancestry vary independently; every probe is inside the stack.
fn outlet_overlap() -> Vec<Value> {
    let mut cases = vec![];
    for wrapped in [false, true] {
        for y in [100., 120.] {
            let mut t = list();
            t.items[0].node.height = 200.;
            t.items
                .iter_mut()
                .find(|i| i.node.node == 3)
                .unwrap()
                .node
                .y = y;
            t.sides.entries.insert(
                1,
                (
                    Entry {
                        visit: 1,
                        node: 1,
                        outlet: 100,
                        ..Default::default()
                    },
                    "/1".into(),
                ),
            );
            t.sides.paints.insert(
                3,
                (
                    Paint {
                        node: 3,
                        background_light: 0x00ff00ff,
                        background_dark: 0x00ff00ff,
                        ..Default::default()
                    },
                    String::new(),
                ),
            );
            if wrapped {
                t.roots = vec![90];
                let mut wrapper = node(90, Kind::Box, vec![100]);
                wrapper.node.flags = flag::FOCUSABLE;
                wrapper.node.height = 200.;
                t.items.push(wrapper);
            }
            let name = format!(
                "outlet-loose-child-{}-{y}",
                if wrapped { "wrapped" } else { "direct" }
            );
            let mut c = app(&name, vec![t]);
            c["press"] = json!(3);
            c["surfacePixels"] = json!([[3, 120, 30, [0, 255, 0, 255]]]);
            cases.push(c);
        }
    }
    cases
}
fn border_rings() -> Vec<Value> {
    let mut cases = vec![];
    for (name, widths, colours) in [
        ("equal-border-ring", [10., 10., 10., 10.], [0xff0000ff; 4]),
        (
            "split-border-ring",
            [10., 10., 10., 10.],
            [0xff0000ff, 0x00ff00ff, 0x0000ffff, 0xffff00ff],
        ),
        (
            "unequal-border-ring",
            [10., 20., 15., 5.],
            [0xff0000ff, 0x00ff00ff, 0x0000ffff, 0xffff00ff],
        ),
    ] {
        let mut t = Tables {
            roots: vec![1],
            items: vec![node(1, Kind::Box, vec![])],
            ..Default::default()
        };
        t.items[0].node.width = 100.;
        t.items[0].node.height = 100.;
        let p = Paint {
            node: 1,
            background_light: 0x334455ff,
            background_dark: 0x334455ff,
            top: widths[0],
            right: widths[1],
            bottom: widths[2],
            left: widths[3],
            top_light: colours[0],
            top_dark: colours[0],
            right_light: colours[1],
            right_dark: colours[1],
            bottom_light: colours[2],
            bottom_dark: colours[2],
            left_light: colours[3],
            left_dark: colours[3],
            top_left_x: 40.,
            top_left_y: 40.,
            top_right_x: 40.,
            top_right_y: 40.,
            bottom_right_x: 40.,
            bottom_right_y: 40.,
            bottom_left_x: 40.,
            bottom_left_y: 40.,
        };
        t.sides.paints.insert(1, (p, String::new()));
        let mut c = app(name, vec![t]);
        // Chrome reference: paint-web.html, scale one, away from antialiased joins.
        let positions = [
            (13, 17),
            (17, 13),
            (83, 13),
            (87, 17),
            (80, 89),
            (87, 83),
            (13, 83),
            (17, 87),
        ];
        let edges = if name == "unequal-border-ring" {
            [0, 0, 1, 1, 2, 1, 2, 2]
        } else {
            [3, 0, 0, 1, 2, 1, 3, 2]
        };
        let mut pixels: Vec<Value> = positions
            .into_iter()
            .zip(edges)
            .map(|((x, y), side)| {
                let n = colours[side];
                json!([
                    1,
                    x,
                    y,
                    [(n >> 24) & 255, (n >> 16) & 255, (n >> 8) & 255, n & 255]
                ])
            })
            .collect();
        pixels.push(json!([1, 50, 50, [51, 68, 85, 255]]));
        c["webPixels"] = json!(pixels);
        cases.push(c);
    }
    cases
}
fn removal_orders() -> Vec<Value> {
    let mut cases = vec![];
    for depth in [1, 2] {
        for order in [[2, 4], [4, 2]] {
            let mut t = Tables {
                roots: vec![50],
                items: vec![
                    node(50, Kind::Scroll, vec![70]),
                    node(70, Kind::Box, vec![2, 4]),
                    node(2, Kind::Text, vec![]),
                    node(4, Kind::Text, vec![]),
                ],
                ..Default::default()
            };
            t.items[0].node.flags = flag::SCROLLS;
            t.items[0].node.height = 100.;
            t.items[1].node.flags = flag::FOCUSABLE;
            t.items[2].node.y = 180.;
            t.items[3].node.y = 220.;
            for id in [2, 4] {
                t.sides.texts.insert(
                    id,
                    (
                        Text {
                            node: id as u32,
                            ..Default::default()
                        },
                        "Overflow".into(),
                    ),
                );
            }
            if depth == 2 {
                t.items[1].children = vec![80];
                let mut box_ = node(80, Kind::Box, vec![2, 4]);
                box_.node.flags = flag::FOCUSABLE;
                t.items.push(box_);
            }
            let mut states = vec![t.clone()];
            for id in order {
                t.items.retain(|i| i.node.node != id);
                for i in &mut t.items {
                    i.children.retain(|c| *c != id);
                }
                t.sides.texts.remove(&(id as u64));
                states.push(t.clone());
            }
            cases.push(app(
                &format!("overflow-removal-{depth}-{}-{}", order[0], order[1]),
                states,
            ));
        }
    }
    cases
}
fn overlapping_boxes() -> Vec<Value> {
    let mut cases = vec![];
    for painted in [false, true] {
        for x in [0., 20.] {
            for children in [false, true] {
                let mut t = Tables {
                    roots: vec![1, 5],
                    items: vec![
                        node(1, Kind::Pressable, vec![2]),
                        node(2, Kind::Text, vec![]),
                        node(5, Kind::Box, vec![]),
                    ],
                    ..Default::default()
                };
                t.items[0].node.y = 120.;
                t.items[2].node.y = 120.;
                t.items[2].node.x = x;
                t.items[2].node.flags = flag::FOCUSABLE;
                t.sides.texts.insert(
                    2,
                    (
                        Text {
                            node: 2,
                            ..Default::default()
                        },
                        "Under".into(),
                    ),
                );
                if painted {
                    t.sides.paints.insert(
                        5,
                        (
                            Paint {
                                node: 5,
                                background_light: 0xff0000ff,
                                background_dark: 0xff0000ff,
                                ..Default::default()
                            },
                            String::new(),
                        ),
                    );
                }
                if children {
                    t.items[2].children = vec![6];
                    let mut child = node(6, Kind::Pressable, vec![]);
                    child.node.x = 120.;
                    child.node.width = 40.;
                    t.items.push(child);
                }
                let mut c = app(&format!("noninput-box-{painted}-{x}-{children}"), vec![t]);
                c["press"] = json!(1);
                if painted {
                    c["pressRefusal"] = json!("press node 1 has no visible centre");
                }
                cases.push(c);
            }
        }
    }
    cases
}
fn clipped_input() -> Value {
    let mut t = super::schema::base();
    t.sides.clips.insert(
        50,
        (
            ClipRect {
                node: 50,
                x: 5.,
                y: 5.,
                width: 70.,
                height: 30.,
            },
            String::new(),
        ),
    );
    t.sides.paints.insert(
        1,
        (
            Paint {
                node: 1,
                background_light: 0x00ff00ff,
                background_dark: 0x00ff00ff,
                ..Default::default()
            },
            String::new(),
        ),
    );
    let mut c = app("clip-hidden-control-takes-input", vec![t]);
    c["personScroll"] = json!(true);
    c["clippedHit"] = json!([1, 25, 135]);
    c["surfacePixels"] = json!([[1, 5, 5, [0, 0, 0, 0]]]);
    c
}
fn first_revision_fills() -> Vec<Value> {
    let mut cases = vec![];
    for first in [true, false] {
        for x in [0., 24.] {
            for rounded in [false, true] {
                let mut t = Tables {
                    roots: vec![1],
                    items: vec![node(1, Kind::Box, vec![])],
                    ..Default::default()
                };
                let n = &mut t.items[0].node;
                n.x = x;
                n.y = 120.;
                n.width = 100.;
                n.height = 100.;
                n.flags = flag::FOCUSABLE;
                let plain = t.clone();
                let mut paint = Paint {
                    node: 1,
                    background_light: 0x334455ff,
                    background_dark: 0x334455ff,
                    ..Default::default()
                };
                if rounded {
                    paint.top = 10.;
                    paint.right = 10.;
                    paint.bottom = 10.;
                    paint.left = 10.;
                    paint.top_light = 0xff0000ff;
                    paint.top_dark = 0xff0000ff;
                    paint.right_light = 0xff0000ff;
                    paint.right_dark = 0xff0000ff;
                    paint.bottom_light = 0xff0000ff;
                    paint.bottom_dark = 0xff0000ff;
                    paint.left_light = 0xff0000ff;
                    paint.left_dark = 0xff0000ff;
                    paint.top_left_x = 20.;
                    paint.top_left_y = 20.;
                    paint.top_right_x = 20.;
                    paint.top_right_y = 20.;
                    paint.bottom_right_x = 20.;
                    paint.bottom_right_y = 20.;
                    paint.bottom_left_x = 20.;
                    paint.bottom_left_y = 20.;
                }
                t.sides.paints.insert(1, (paint, String::new()));
                let mut c = app(
                    &format!("first-fill-{first}-{x}-{rounded}"),
                    if first { vec![t] } else { vec![plain, t] },
                );
                let pixels = json!([
                    [1, 20, 20, [51, 68, 85, 255]],
                    [1, 50, 50, [51, 68, 85, 255]]
                ]);
                c["surfacePixels"] = pixels.clone();
                c["webPixels"] = pixels;
                cases.push(c);
            }
        }
    }
    cases
}
#[test]
#[ignore = "creates and deletes its own simulator for the settled platform rules"]
fn applier_rulings() -> Result<()> {
    build::prebuild(true)?;
    let product = crate::notes_product()?;
    let mut device = Simulator::create()?;
    let mut cases = programs();
    let mut slop = super::schema::named("Slop.top", "set", "changed-slop-row");
    slop["personScroll"] = json!(true);
    cases.push(slop);
    cases.push(viewport_follows_the_first_outlet());
    for action in [
        "push", "pop", "replace", "same-url", "pending", "realise", "inherit", "outlet", "order",
    ] {
        cases.push(super::schema::named(
            "Entry",
            action,
            &format!("changed-entry-{action}"),
        ));
    }
    super::products::install_cases(&mut device, &product, &cases)?;
    let (record, pid) = device.launch(
        &product,
        "rulings.json",
        &["--notes-suite", "--applier-fixtures"],
    )?;
    device.stop(pid)?;
    let rows = record["fixtures"]
        .as_array()
        .ok_or("rulings returned no cases")?;
    fs::write(
        root().join("target/native-applier-rulings.json"),
        serde_json::to_vec_pretty(rows).unwrap(),
    )
    .unwrap();
    let failures = super::products::qualify(&cases, rows);
    for row in rows {
        eprintln!("{}: {}", row["name"], row["failures"]);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
#[test]
#[ignore = "creates and deletes its own simulator; outlet, border, removal, input and first-paint mutations"]
fn applier_fix_seeds() -> Result<()> {
    build::prebuild(true)?;
    let product = crate::notes_product()?;
    let mut device = Simulator::create()?;
    let cases = [
        outlet_overlap(),
        border_rings(),
        removal_orders(),
        overlapping_boxes(),
        first_revision_fills(),
    ]
    .concat();
    for (seed, diagnostic) in [
        ("", ""),
        (
            "lifts-stack-outside-wrapper",
            "press node 3 has no visible centre",
        ),
        ("leaves-loose-paint-behind", "surface pixel node 3"),
        ("cuts-curved-border", "web paint"),
        ("misses-removed-scroll-ancestor", "fresh mount differs"),
        ("box-swallows-press", "hit:"),
        ("zero-first-paint", "surface pixel"),
    ] {
        let cases = match seed {
            "lifts-stack-outside-wrapper" | "leaves-loose-paint-behind" => outlet_overlap(),
            "cuts-curved-border" => border_rings(),
            "misses-removed-scroll-ancestor" => removal_orders(),
            "box-swallows-press" => overlapping_boxes(),
            "zero-first-paint" => first_revision_fills(),
            _ => cases.clone(),
        };
        super::products::install_cases(&mut device, &product, &cases)?;
        let (record, pid) = device.launch(
            &product,
            &format!("fix-{seed}.json"),
            &[
                "--notes-suite",
                "--applier-fixtures",
                "--applier-seed",
                seed,
            ],
        )?;
        device.stop(pid)?;
        let failures = super::products::qualify(
            &cases,
            record["fixtures"]
                .as_array()
                .ok_or("outlet seed returned no cases")?,
        );
        if seed.is_empty() {
            assert!(failures.is_empty(), "{}", failures.join("\n"));
        } else if seed == "leaves-loose-paint-behind" {
            for case in &cases {
                let name = case["name"].as_str().unwrap();
                assert!(
                    failures
                        .iter()
                        .any(|e| e.starts_with(name) && e.contains(diagnostic)),
                    "{seed} escaped {name}: {failures:?}"
                );
            }
        } else {
            assert!(
                failures.iter().any(|e| e.contains(diagnostic)),
                "seed {seed} escaped: {failures:?}"
            );
        }
        eprintln!("fix seed {seed:?}: {} refused observations", failures.len());
    }
    Ok(())
}
