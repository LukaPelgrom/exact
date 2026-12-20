use super::*;

#[test]
fn bound_svg_path_changes_on_a_retained_node_and_clears_bad_data() {
    use base64::Engine as _;
    let plan = contract::compile(
        r#"component App:
  state d = "M0 0 L3 4"
  state r = 4
  action update():
    r = r + 1
    d = (d == "M0 0 L3 4" ? "M0 0 L7 8" : "M0 0 L3 4 Q")
  view:
    column:
      svg width=40 height=40 viewBox="0 0 100 100":
        path d=d fill="gray" testId="line"
        polygon points=`0 1 ${r} 3 4 5` fill="red" testId="polygon"
        polyline points=`0 1 ${r} 3 4 5` stroke="green" testId="polyline"
        line x1=2 y1=r x2=(r+2) y2=9 stroke="blue" testId="segment"
        circle cx=(r - 7) cy=8 r=r fill="green" testId="moving"
        ellipse cx=4 cy=r rx=2 ry=(6 - r) fill="red" testId="oval"
        rect width=9 height=r testId="height"
        rect x=(r - 8) y=3 rx=r width=(r + 4) height=6 fill="red" testId="box"
        circle cx=20 cy=20 r=r stroke="gray" stroke-width=(r + 2) stroke-opacity=(r == 4 ? 0.4 : 1) testId="point"
      button "Change" press=update testId="bump"
"#,
    )
    .unwrap();
    let host = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(FixedMeasure),
        column: StyleColumn::Web,
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    let mut snapshot = Snapshot::default();
    engine.open("/").unwrap();

    apply_next(&mut engine, &mut snapshot);
    let Ok(Answered::Node(Some(line))) = engine.sync(Question::Find {
        test_id: "line".into(),
    }) else {
        panic!("no line")
    };
    let Ok(Answered::Node(Some(button))) = engine.sync(Question::Find {
        test_id: "bump".into(),
    }) else {
        panic!("no button")
    };
    let Ok(Answered::Node(Some(point))) = engine.sync(Question::Find {
        test_id: "point".into(),
    }) else {
        panic!("no point")
    };
    for (i, d) in ["M0 0 L3 4", "M0 0 L7 8", ""].iter().enumerate() {
        if i != 0 {
            assert_eq!(engine.post(Event::Press { node: button }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            apply_next(&mut engine, &mut snapshot);
        }
        let (_, payload) = snapshot
            .row::<exact_scene::VectorPaint>(line)
            .expect("path");
        let (circle, _) = snapshot
            .row::<exact_scene::VectorPaint>(point)
            .expect("point");
        let r = 4 + i;
        for (name, path) in [
            ("polygon", format!("M0 1 L{r} 3 L4 5 Z")),
            ("polyline", format!("M0 1 L{r} 3 L4 5")),
            ("segment", format!("M2 {r} L{} 9", r + 2)),
        ] {
            let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
                test_id: name.into(),
            }) else {
                panic!("{name}")
            };
            let (_, wire) = snapshot.row::<exact_scene::VectorPaint>(node).unwrap();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(wire)
                .unwrap();
            assert_eq!(
                bytes,
                exact_vector::lower::path_wire(&path).unwrap(),
                "{name} at step {i}"
            );
        }
        let size = r as f32;
        for (name, tag, values) in [
            ("moving", 2, vec![size - 7., 8., size, size]),
            ("oval", 2, vec![4., size, 2., 6. - size]),
            ("height", 3, vec![0., 0., 9., size, 0., 0.]),
            (
                "box",
                3,
                vec![size - 8., 3., size + 4., 6., (size + 4.) / 2., 3.],
            ),
        ] {
            let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
                test_id: name.into(),
            }) else {
                panic!("{name}")
            };
            let (_, wire) = snapshot.row::<exact_scene::VectorPaint>(node).unwrap();
            if name == "oval" && size == 6. {
                assert!(wire.is_empty(), "a zero radius clears the path");
                continue;
            }
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(wire)
                .unwrap();
            assert_eq!(bytes.get(24), Some(&tag), "{name} at step {i}");
            let coordinates = bytes[27..]
                .chunks_exact(4)
                .map(|v| f32::from_le_bytes(v.try_into().unwrap()))
                .collect::<Vec<_>>();
            assert_eq!(coordinates, values, "{name} at step {i}");
        }
        assert_eq!(circle.radius, 4. + i as f32);
        assert_eq!(circle.stroke_width, 6. + i as f32);
        assert_eq!(circle.stroke_opacity, if i == 0 { 0.4 } else { 1. });
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(payload)
            .unwrap();
        assert_eq!(
            bytes,
            exact_vector::lower::path_wire(d).unwrap_or_default(),
            "{i}"
        );
    }
}
