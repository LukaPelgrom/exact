use super::*;

const ROUTE_SCROLL: &str = r#"
routes nav:
  home "/"
style Flush:
  padding-right=0
style Ordinary:
  background-color="white"
component App:
  state custom = false
  action toggle:
    custom = !custom
  view:
    main navigationKey=`${top(nav).id}` viewport-fit="cover" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` navigationScroll="photos" position="absolute" inset=0 testId="owner":
          scroll id="photos" testId="port" width="100%" height=300 class=(custom ? Flush : Ordinary):
            column padding-left=26 padding-right=26:
              view testId="cards" height=500
          scroll id="other" testId="other" height=80:
            view width=900 height=60
          button "Toggle" testId="toggle" press=toggle
"#;

#[test]
fn dynamic_fit_keeps_primary_and_grouped_documents_inside_the_same_safe_width() {
    let source = ROUTE_SCROLL
        .replace(
            r#"viewport-fit="cover""#,
            r#"viewport-fit=(custom ? "cover" : "auto")"#,
        )
        .replace("class=(custom ? Flush : Ordinary)", "padding-top=9");
    let grouped = source
        .replace(
            "scroll id=\"photos\"",
            "list listStyle=\"plain\" id=\"photos\"",
        )
        .replace("column padding-left=26 padding-right=26:", "section:")
        .replace("view testId=", "row testId=");
    for (source, column) in [
        (&source, Column::Web),
        (&source, Column::Ios),
        (&grouped, Column::Ios),
    ] {
        let plan = compile(source);
        let mut inputs = host(sample_at(412., 678.).viewport());
        inputs.column = column;
        let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let owner = mounted(&mut engine, &scene, "owner");
        let port = node_id(&mut engine, "port");
        for (index, cover) in [0, 1, 0, 1].into_iter().enumerate() {
            if index > 0 {
                press_toggle(&mut engine);
                sync_snapshot(&mut engine, &mut scene);
            }
            let mut sample = OwnerSample {
                width: 412.,
                height: 678.,
                cover,
                safe_area: SafeAreaInsets::default(),
            };
            sample.safe_area.left = 17.;
            sample.safe_area.right = 13.;
            assert!(matches!(
                engine.update_owner(owner, Some(sample)),
                Verdict::Accepted | Verdict::Idle
            ));
            sync_snapshot(&mut engine, &mut scene);
            let p = engine
                .scroll_clearance(scene.header.revision, port)
                .unwrap();
            let sides = if cover == 1 { [17., 13.] } else { [0., 0.] };
            assert_eq!([p.credit.left, p.credit.right], sides);
            assert_eq!([p.padding.left, p.padding.right], sides);
            assert_eq!(p.padding.top, 9.);
            assert_eq!(
                node_frame(&mut engine, &scene, "port").2 - sides[0] - sides[1],
                382.
            );
        }
    }
}

#[test]
fn named_route_scroll_pays_local_sides_without_widening_the_document() {
    let plan = compile(ROUTE_SCROLL);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(636., 440.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let port = node_id(&mut engine, "port");
    let other = node_id(&mut engine, "other");
    for (left, right, toggle, paid) in [
        (0., 62., false, 62.),
        (0., 62., true, 0.),
        (18., 42., false, 0.),
        (18., 42., true, 42.),
        (0., 0., false, 0.),
    ] {
        if toggle {
            press_toggle(&mut engine);
        } else {
            let sample = OwnerSample {
                width: 636.,
                height: 440.,
                cover: 1,
                safe_area: SafeAreaInsets {
                    left,
                    right,
                    top: 78.,
                    bottom: 21.,
                },
            };
            assert!(matches!(
                engine.update_owner(owner, Some(sample)),
                Verdict::Accepted | Verdict::Idle
            ));
        }
        sync_snapshot(&mut engine, &mut scene);
        let clearance = engine
            .scroll_clearance(scene.header.revision, port)
            .unwrap();
        assert_eq!(
            [clearance.credit.left, clearance.credit.right],
            [left, paid]
        );
        assert_eq!([clearance.padding.top, clearance.padding.bottom], [0., 0.]);
        assert_eq!(node_frame(&mut engine, &scene, "port").2, 636.);
        assert_eq!(
            node_frame(&mut engine, &scene, "cards").2,
            636. - 52. - left - paid
        );
        let secondary = engine
            .scroll_clearance(scene.header.revision, other)
            .unwrap();
        assert_eq!([secondary.padding.left, secondary.padding.right], [0., 0.]);
    }
}

#[test]
fn named_route_scroll_keeps_vertical_overflow_and_leaves_other_policies_to_the_app() {
    let plain = ROUTE_SCROLL.replace("class=(custom ? Flush : Ordinary)", "EXTRA");
    let scroll = |attrs: &str| plain.replace("EXTRA", attrs);
    for (source, expected) in [
        (scroll(""), [30., 62.]),
        (scroll("padding-top=7 padding-bottom=13"), [30., 62.]),
        (scroll("padding-left=5"), [5., 62.]),
        (scroll("padding-inline=9"), [9., 9.]),
        (scroll(r#"overflow-x="hidden""#), [30., 62.]),
        (scroll(r#"overflow-x="clip" overflow-y="auto""#), [30., 62.]),
        (scroll(r#"overflow="hidden auto""#), [30., 62.]),
        (scroll(r#"overflow-y="auto""#), [30., 62.]),
        (
            scroll("class=Ordinary")
                .replace(r#"background-color="white""#, r#"overflow-x="hidden""#),
            [30., 62.],
        ),
        (
            scroll(r#"class=Ordinary overflow-x="hidden""#)
                .replace(r#"background-color="white""#, r#"overflow="auto""#),
            [30., 62.],
        ),
        (
            ROUTE_SCROLL.replace(
                "class=(custom ? Flush : Ordinary)",
                r#"overflow-x="hidden" class=(custom ? Flush : Ordinary)"#,
            ),
            [30., 62.],
        ),
        (scroll(r#"overflow-x="scroll""#), [0., 0.]),
        (scroll(r#"overflow="auto""#), [0., 0.]),
        (
            scroll("class=Ordinary").replace(r#"background-color="white""#, r#"overflow-x="auto""#),
            [0., 0.],
        ),
        (scroll("").replace(r#"viewport-fit="cover""#, ""), [0., 0.]),
        (
            scroll("").replace(
                r#"navigationScroll="photos""#,
                r#"navigationScroll="other""#,
            ),
            [0., 0.],
        ),
    ] {
        let plan = compile(&source);
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(636., 440.).viewport())).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let owner = mounted(&mut engine, &scene, "owner");
        let sample = OwnerSample {
            width: 636.,
            height: 440.,
            cover: 1,
            safe_area: SafeAreaInsets {
                left: 30.,
                right: 62.,
                top: 78.,
                bottom: 21.,
            },
        };
        assert!(matches!(
            engine.update_owner(owner, Some(sample)),
            Verdict::Accepted | Verdict::Idle
        ));
        sync_snapshot(&mut engine, &mut scene);
        let port = node_id(&mut engine, "port");
        let p = engine
            .scroll_clearance(scene.header.revision, port)
            .unwrap()
            .padding;
        assert_eq!([p.left, p.right], expected, "{source}");
        if source.contains("padding-top=7") {
            assert_eq!([p.top, p.bottom], [7., 13.]);
            assert_eq!(node_frame(&mut engine, &scene, "port").3, 300.);
        }
    }
}
