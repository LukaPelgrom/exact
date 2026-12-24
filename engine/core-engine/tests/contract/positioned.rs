use super::{host, received, Engine, Event, Snapshot, Verdict, Viewport, VIEWPORT};

#[test]
fn relative_percent_offset_tracks_the_parent_height_and_the_inset() {
    for (insets, sign) in [
        (r#"top=(far ? "50%" : "25%")"#, 1.),
        (r#"bottom=(far ? "50%" : "25%")"#, -1.),
        (
            r#"bottom=(tall ? "8px" : "40px") top=(far ? "50%" : "25%")"#,
            1.,
        ),
    ] {
        let source = format!(
            r#"component App:
  state tall = false
  state far = false
  action grow:
    tall = !tall
  action moveMark:
    far = !far
  view:
    view height=(tall ? "80px" : "40px"):
      view position="relative" {insets} height=8
      button "Grow" press=grow
      button "Move" press=moveMark
"#
        );
        let plan = contract::compile(&source).unwrap();
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        for (height, offset, next) in [
            (40., 10., 1),
            (80., 20., 2),
            (80., 40., 1),
            (40., 20., 2),
            (40., 10., 0),
        ] {
            super::present(&mut engine, &mut scene);
            #[cfg(feature = "development")]
            if next == 2 {
                super::replace_layout(&mut engine, &mut scene, &plan.encode());
            }
            let root = scene.item(scene.tables().roots[0]).unwrap();
            assert_eq!(root.node.height, height);
            let mark = &scene.item(root.children[0]).unwrap().node;
            assert_eq!(mark.y, sign * offset, "{insets} at {height}");
            if next != 0 {
                let node = root.children[next];
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            }
        }
    }
}

#[test]
fn relative_percent_offset_uses_the_padded_content_height() {
    let source = r#"component App:
  state tall = false
  state h = 96
  derive inset = tall ? "75%" : "25%"
  action grow:
    h = 160
    tall = true
  view:
    view height=h padding=12 box-sizing="border-box":
      view position="relative" top=inset bottom=(tall ? "8px" : "16px") height=8
      button "Grow" press=grow
"#;
    let plan = contract::compile(source).unwrap();
    let mut web = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    web.open("/").unwrap();
    let terminal = source
        .replace("state h = 96", "derive h = tall ? 160 : 96")
        .replace("    h = 160\n", "");
    let plan = contract::compile(&terminal).unwrap();
    let mut terminal = exact_core_engine::CoreEngine::open_terminal(
        plan.clone(),
        1,
        host(VIEWPORT).platform,
        VIEWPORT,
        exact_core_link::terminal(),
    )
    .unwrap();
    let initial = terminal
        .open_terminal_with_surface("/", Default::default())
        .unwrap();
    let frame = |engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot| {
        let ack = received(engine, scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        let y = scene.item(root.children[0]).unwrap().node.y;
        ([root.node.height, y], root.children[1])
    };
    // The terminal snaps each vertical padding to a 16 px row.
    for (engine, padding) in [(&mut web, 12.), (&mut terminal, 16.)] {
        let mut scene = Snapshot::default();
        for (height, fraction) in [(96., 0.25), (160., 0.75)] {
            let (actual, node) = frame(engine, &mut scene);
            assert_eq!(
                actual,
                [height, padding + fraction * (height - 2. * padding)]
            );
            if height == 96. {
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            }
        }
    }
    let (mut reloaded, _, report) = terminal
        .reload_terminal_plan(plan, 2, &initial, Default::default())
        .unwrap();
    assert_eq!(report.carried_slots, ["tall"]);
    assert_eq!(
        frame(&mut reloaded, &mut Snapshot::default()).0,
        [160., 112.]
    );
}

#[test]
fn viewport_zero_minima_distinguish_a_theme_entry_from_a_literal() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("app.forma"),
        "forma viewport\n\ntheme\n  box.zero: length = 0px\n",
    )
    .unwrap();
    let source = r#"component App:
  view:
    view width="100%" height="100%" min-width="box.zero":
      view position="absolute" right=0 bottom=0 width=20 height=20
"#;
    let build = |src: &str| {
        let plan = contract::compile_path_source(&dir.path().join("app.contract"), src).unwrap();
        exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT))
    };
    build(&source.replace("box.zero", "0px")).unwrap();
    let refusal = build(source).err().unwrap();
    assert!(
        refusal.contains("layout.positioned-viewport-geometry"),
        "{refusal}"
    );
}

#[test]
fn viewport_zero_minima_refuse_a_margin_that_can_move_the_root() {
    let source = r#"component App:
  view:
    view width="100%" height="100%" min-width=0 min-height=0:
      view height=10 margin-top=8
      view position="absolute" right=0 bottom=0 width=20 height=20
"#;
    let plan = contract::compile(source).unwrap();
    let refusal = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT))
        .err()
        .unwrap();
    assert!(
        refusal.contains("layout.positioned-viewport-geometry"),
        "{refusal}"
    );
}

#[test]
fn viewport_zero_minima_keep_an_absolute_child_at_the_resized_corner() {
    let source = r#"component App:
  view:
    view width="100%" height="100%" min-width=0 min-height=0:
      view position="absolute" right=0 bottom=0 width=20 height=20
      text "Box"
"#;
    let plan = contract::compile(source).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let resized = Viewport {
        width: 481.5,
        height: 240.25,
        ..VIEWPORT
    };
    for (step, size) in [VIEWPORT, resized, VIEWPORT].into_iter().enumerate() {
        if step != 0 {
            assert_eq!(engine.resize(size), Verdict::Accepted);
        }
        let (width, height) = (size.width, size.height);
        super::present(&mut engine, &mut scene);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        assert_eq!((root.node.x, root.node.y), (0., 0.));
        assert_eq!((root.node.width, root.node.height), (width, height));
        let child = &scene.item(root.children[0]).unwrap().node;
        assert_eq!((child.x, child.y), (width - 20., height - 20.));
        assert_eq!((child.width, child.height), (20., 20.));
    }
}

#[test]
fn computed_position_reorders_the_later_panel_on_both_toggles() {
    let plan = contract::compile(
        r##"component App:
  state raised = false
  action toggle:
    raised = !raised
  view:
    view position="relative":
      view height=110:
        view position=(raised ? "absolute" : "static") top=150 left=60 width=140 height=90 background-color="#ff0000"
      view width=300 height=180 background-color="#0000ff"
      button "Toggle" press=toggle
"##,
    ).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for step in 0..3 {
        super::present(&mut engine, &mut scene);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        let badge = scene.item(root.children[0]).unwrap().children[0];
        let rank = |id| {
            scene
                .row::<exact_scene::PaintOrder>(id)
                .map_or(0, |(row, _)| row.rank)
        };
        // A positioned descendant makes the later panel paint in the same phase.
        let expected = if step == 1 { (1, 1) } else { (0, 0) };
        assert_eq!((rank(badge), rank(root.children[1])), expected);
        if step < 2 {
            let node = root.children[2];
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
    }
}

fn position_frames(source: &str) -> [exact_scene::Tables; 3] {
    let plan = contract::compile(source).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT))
        .unwrap_or_else(|e| panic!("{source}\n{e}"));
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    std::array::from_fn(|step| {
        super::present(&mut engine, &mut scene);
        let tables = scene.tables();
        if step < 2 {
            let root = scene.item(tables.roots[0]).unwrap();
            let node = *root.children.last().unwrap();
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        tables
    })
}

#[test]
fn computed_position_closed_expressions_paint_like_their_literal_arms() {
    let source = |expr: &str, write: &str, initial: &str| {
        format!(
            r##"fn pick(x: string) -> string = x
component App:
  state up = false
  state mode = "{initial}"
  action toggle:
    mode = {write}
    up = !up
  view:
    view width=140 height=190 background-color="#ffffff":
      view testId="badge" position={expr} top=8 left=8 width=40 height=20 background-color="#ff0000"
      view width=70 height=20 background-color=(up ? "#00ff00" : "#0000ff")
      button "Next" press=toggle testId="advance"
"##
        )
    };
    let frames = |expr: &str| position_frames(&source(expr, r#""static""#, "static"));
    let inactive = frames(r#""static""#);
    let active = frames(r#""relative""#);
    assert_ne!(inactive[1], active[1]);
    for (off, on, expected) in [
        (
            "static",
            "relative",
            [&inactive[0], &active[1], &inactive[2]],
        ),
        (
            "static",
            "static",
            [&inactive[0], &inactive[1], &inactive[2]],
        ),
        ("relative", "relative", [&active[0], &active[1], &active[2]]),
    ] {
        let choice = format!(
            r#"(match (up ? some(1) : none) {{ case some(n) => "{on}", case none => "{off}" }})"#
        );
        let write = format!(r#"up ? "{off}" : "{on}""#);
        assert_eq!(frames(&choice).each_ref(), expected, "{choice}");
        assert_eq!(
            position_frames(&source("mode", &write, off)).each_ref(),
            expected,
            "{write}"
        );
        if off == on {
            assert_eq!(frames(&format!(r#"pick("{on}")"#)).each_ref(), expected);
        }
    }
}

#[test]
fn computed_position_shared_guard_paints_only_the_reachable_pairs() {
    let source = |parent: &str, child: &str| {
        format!(
            r##"component App:
  state up = false
  action toggle:
    up = !up
  view:
    view width=200 height=180 max-height=200:
      view position={parent} width=90 height=60 background-color="#ffffff":
        view testId="badge" position={child} top=8 left=8 width=40 height=20 background-color="#ff0000"
      view width=70 height=20 background-color=(up ? "#00ff00" : "#0000ff")
      button "Next" press=toggle testId="advance"
"##
        )
    };
    let parent = r#"(up ? "relative" : "static")"#;
    let child = r#"(up ? "absolute" : "static")"#;
    let raised = position_frames(&source(r#""relative""#, r#""absolute""#));
    let lowered = position_frames(&source(r#""static""#, r#""static""#));
    assert_eq!(
        position_frames(&source(parent, child)).each_ref(),
        [&lowered[0], &raised[1], &lowered[2]]
    );
    for bad in [
        source(parent, r#"(up ? "static" : "absolute")"#),
        source(parent, child)
            .replace("state up", "state other = true\n  state up")
            .replace("up ? \"absolute\"", "other ? \"absolute\""),
    ] {
        let plan = contract::compile(&bad).unwrap();
        let refusal = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT))
            .err()
            .unwrap();
        assert!(
            refusal.contains("layout.positioned-viewport-geometry"),
            "{refusal}"
        );
    }
}

/// A block aligns an absolute child on both axes, and with `justify-items` its other children
/// too, whether the plan states it or a press makes it so. The places are Chromium's.
#[test]
fn a_block_aligns_its_children() {
    let written = ["\"center\"", "\"center\""];
    let bound = [
        r#"(on ? "center" : "auto")"#,
        r#"(on ? "center" : "stretch")"#,
    ];
    for ([own, items], presses) in [(written, 0), (bound, 1)] {
        let source = format!(
            r#"component App:
  state on = false
  action flip:
    on = !on
  view:
    view width="100%" height="100%":
      view position="relative" width=200 height=100 justify-items={items}:
        view width=20 height=20
        view position="absolute" top=10 bottom=0 width=20 height=40 align-self={own}
      button "Flip" press=flip
"#
        );
        let plan = contract::compile(&source).unwrap();
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        super::present(&mut engine, &mut scene);
        for _ in 0..presses {
            let node = scene.item(scene.tables().roots[0]).unwrap().children[1];
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            super::present(&mut engine, &mut scene);
        }
        let root = scene.item(scene.tables().roots[0]).unwrap();
        let block = scene.item(root.children[0]).unwrap();
        let place = |i: usize| {
            let child = &scene.item(block.children[i]).unwrap().node;
            (child.x, child.y)
        };
        assert_eq!([place(0), place(1)], [(90., 0.), (90., 35.)]);
    }
}
