//! W1 seeded runtime bounds tests for vector records (`LLP 1210.000` D6.2, S0.3).
#[path = "../../layout/api/tests/support/allocations.rs"]
mod allocations;

use exact_vector::record::{
    check_dash_budget, encode, validate_runtime_wire, Align, Cap, Geometry, Join, Node, Paint, Record, Seg, Shape,
    RUNTIME_MAX_NODES,
};

fn base_shape(geometry: Geometry) -> Shape {
    Shape {
        fill: Paint::Color { light: 0x0000_00ff, dark: 0x0000_00ff },
        fill_opacity: 1.0,
        stroke: Paint::Color { light: 0xff00_00ff, dark: 0xff00_00ff },
        stroke_opacity: 1.0,
        width: 2.0,
        cap: Cap::Butt,
        join: Join::Miter,
        miter: 4.0,
        dashes: Vec::new(),
        dash_offset: 0.0,
        even_odd: false,
        geometry,
    }
}

fn single_node_record(shape: Shape) -> Record {
    Record {
        view_box: Some([0.0, 0.0, 100.0, 100.0]),
        align: Align::None,
        slice: false,
        label: None,
        nodes: vec![Node { parent: None, transform: None, opacity: 1.0, shape: Some(shape) }],
        rows: Vec::new(),
    }
}

#[test]
fn seeded_dash_expansion_bomb_1e7_refused() {
    let mut bomb = base_shape(Geometry::Path(vec![Seg::Move(0.0, 0.0), Seg::Line(1000.0, 0.0)]));
    bomb.dashes = vec![0.0001, 0.0001];
    assert!(check_dash_budget(&bomb.geometry, &bomb.dashes).is_err());
    let wire = encode(&single_node_record(bomb));
    assert!(validate_runtime_wire(&wire).is_err());

    // Even with period >= 0.25, > 1,000 computed dashes on a long path must fail.
    let mut many_dashes = base_shape(Geometry::Path(vec![Seg::Move(0.0, 0.0), Seg::Line(500.0, 0.0)]));
    many_dashes.dashes = vec![0.25, 0.25];
    assert!(check_dash_budget(&many_dashes.geometry, &many_dashes.dashes).is_err());
    let wire2 = encode(&single_node_record(many_dashes));
    assert!(validate_runtime_wire(&wire2).is_err());

    // Valid bounded dash array passes both compile-time and runtime validation.
    let mut ok = base_shape(Geometry::Path(vec![Seg::Move(0.0, 0.0), Seg::Line(100.0, 0.0)]));
    ok.dashes = vec![4.0, 4.0];
    assert!(check_dash_budget(&ok.geometry, &ok.dashes).is_ok());
    let ok_wire = encode(&single_node_record(ok));
    assert!(validate_runtime_wire(&ok_wire).is_ok());
}

#[test]
fn seeded_non_finite_and_invalid_parent_refused() {
    // Non-finite coordinate (NaN).
    let nan_shape = base_shape(Geometry::Rect { x: f32::NAN, y: 0.0, w: 10.0, h: 10.0, rx: 0.0, ry: 0.0 });
    assert!(validate_runtime_wire(&encode(&single_node_record(nan_shape))).is_err());

    // Non-finite stroke width (Infinity).
    let mut inf_shape = base_shape(Geometry::Rect { x: 0.0, y: 0.0, w: 10.0, h: 10.0, rx: 0.0, ry: 0.0 });
    inf_shape.width = f32::INFINITY;
    assert!(validate_runtime_wire(&encode(&single_node_record(inf_shape))).is_err());

    // Forward/cyclic parent index (parent >= index).
    let cyclic = Record {
        view_box: Some([0.0, 0.0, 100.0, 100.0]),
        align: Align::None,
        slice: false,
        label: None,
        nodes: vec![
            Node { parent: Some(1), transform: None, opacity: 1.0, shape: None },
            Node { parent: Some(0), transform: None, opacity: 1.0, shape: None },
        ],
        rows: Vec::new(),
    };
    assert!(validate_runtime_wire(&encode(&cyclic)).is_err());
}

#[test]
fn seeded_invalid_row_and_node_limit_refused() {
    // Dynamic paint row index out of bounds (rows is empty, paint references row 0).
    let mut oob_row = base_shape(Geometry::Rect { x: 0.0, y: 0.0, w: 10.0, h: 10.0, rx: 0.0, ry: 0.0 });
    oob_row.fill = Paint::Row(0);
    assert!(validate_runtime_wire(&encode(&single_node_record(oob_row))).is_err());

    // Oversized node count (> RUNTIME_MAX_NODES).
    let too_many = Record {
        view_box: None,
        align: Align::None,
        slice: false,
        label: None,
        nodes: (0..=RUNTIME_MAX_NODES)
            .map(|_| Node { parent: None, transform: None, opacity: 1.0, shape: None })
            .collect(),
        rows: Vec::new(),
    };
    assert!(validate_runtime_wire(&encode(&too_many)).is_err());
}

#[test]
fn seeded_apple_vector_record_decoder_enforces_runtime_guards() {
    let swift_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apple/vectors/swift/VectorRecord.swift");
    let src = std::fs::read_to_string(&swift_path).expect("read VectorRecord.swift");
    for needle in ["nonFinite", "invalidParent", "invalidRow", "budgetExceeded", "minDashPeriod", "maxComputedDashes"] {
        assert!(src.contains(needle), "VectorRecord.swift missing runtime safety guard `{needle}`");
    }
}

#[test]
fn seeded_dash_period_overflow_and_decode_runtime_header_tree_row_guards() {
    let g = Geometry::Path(vec![Seg::Move(0.0, 0.0), Seg::Line(100.0, 0.0)]);
    assert!(check_dash_budget(&g, &[f32::MAX, f32::MAX]).is_err());

    let mut overflow_dash = base_shape(g);
    overflow_dash.dashes = vec![f32::MAX, f32::MAX];
    assert!(validate_runtime_wire(&encode(&single_node_record(overflow_dash))).is_err());

    // Valid empty record baseline: flags=0, align=0, count=0, row_count=0.
    let valid_empty = encode(&Record {
        view_box: None,
        align: Align::None,
        slice: false,
        label: None,
        nodes: Vec::new(),
        rows: Vec::new(),
    });
    assert!(validate_runtime_wire(&valid_empty).is_ok());

    // Out-of-range align_byte (> 9).
    let mut bad_align = valid_empty.clone();
    bad_align[1] = 10;
    assert!(validate_runtime_wire(&bad_align).is_err());
    bad_align[1] = 250;
    assert!(validate_runtime_wire(&bad_align).is_err());

    // Non-group (shape) node referenced as parent.
    let shape_parent = Record {
        view_box: None,
        align: Align::None,
        slice: false,
        label: None,
        nodes: vec![
            Node {
                parent: None,
                transform: None,
                opacity: 1.0,
                shape: Some(base_shape(Geometry::Rect { x: 0.0, y: 0.0, w: 10.0, h: 10.0, rx: 0.0, ry: 0.0 })),
            },
            Node { parent: Some(0), transform: None, opacity: 1.0, shape: None },
        ],
        rows: Vec::new(),
    };
    assert!(validate_runtime_wire(&encode(&shape_parent)).is_err());

    // Short payload claiming row_count = u16::MAX must fail before allocating.
    let bad_rows = [0u8, 0, 0, 0, 0xFF, 0xFF];
    assert!(validate_runtime_wire(&bad_rows).is_err());

    // Trailing bytes after a valid record must be refused.
    let mut with_trailing = valid_empty;
    with_trailing.push(0);
    assert!(validate_runtime_wire(&with_trailing).is_err());
}

#[test]
fn path_wire_matches_full_encode_and_runtime_validator_matches_decoder() {
    use exact_vector::{
        lower::{path_wire, template},
        record::{decode_runtime, try_encode, Dynamic, Row},
    };

    for (d, expect_ok) in [
        ("M 0 0 L 12.5 24.25 C 1 2 3 4 5 6 Z", true),
        ("M10,10 h20 v-5 a4,4 0 1,0 8,0 z", true),
        ("M0 0 L10", false),
        ("M0 0 L200000 0", false),
    ] {
        let fast = path_wire(d);
        assert_eq!(fast.is_some(), expect_ok, "path_wire({d:?})");
        if let Some(wire) = fast {
            let expected = template("0 0 1 1", d, false).and_then(|r| try_encode(&r)).unwrap();
            assert_eq!(wire, expected, "path_wire byte mismatch for {d:?}");
            assert!(validate_runtime_wire(&wire).is_ok());
            assert_eq!(try_encode(&decode_runtime(&wire).unwrap()).unwrap(), wire);
        }
    }

    // Roundtrip a complex valid record (nested groups up to depth 8, dashes, ellipse, rect, label, dynamic rows).
    let mut nodes: Vec<Node> = (0..8)
        .map(|i| Node {
            parent: (i > 0).then_some((i - 1) as u16),
            transform: (i == 0).then_some([1.0, 0.0, 0.0, 1.0, 2.0, -3.0]),
            opacity: if i == 1 { 0.5 } else { 1.0 },
            shape: None,
        })
        .collect();
    let mut dashed = base_shape(Geometry::Path(vec![
        Seg::Move(0.0, 0.0),
        Seg::Line(12.0, 0.0),
        Seg::Cubic(14.0, 1.0, 15.0, 3.0, 16.0, 6.0),
        Seg::Close,
    ]));
    dashed.fill = Paint::Row(0);
    dashed.fill_opacity = 0.75;
    dashed.stroke = Paint::Color { light: 0x1122_33ff, dark: 0x4455_66ff };
    dashed.stroke_opacity = 0.8;
    dashed.cap = Cap::Round;
    dashed.join = Join::Bevel;
    dashed.dashes = vec![3.0, 2.0];
    dashed.dash_offset = 1.5;
    dashed.even_odd = true;
    nodes.push(Node { parent: Some(7), transform: None, opacity: 1.0, shape: Some(dashed) });
    nodes.push(Node {
        parent: None,
        transform: None,
        opacity: 1.0,
        shape: Some(base_shape(Geometry::Ellipse { cx: 10.0, cy: 10.0, rx: 4.0, ry: 6.0 })),
    });
    nodes.push(Node {
        parent: None,
        transform: None,
        opacity: 1.0,
        shape: Some(base_shape(Geometry::Rect { x: 1.0, y: 2.0, w: 8.0, h: 9.0, rx: 1.5, ry: 2.0 })),
    });
    let rich = Record {
        view_box: Some([0.0, 0.0, 32.0, 32.0]),
        align: Align::Fit(2, 0),
        slice: true,
        label: Some("chart-icon".into()),
        nodes,
        rows: vec![Row { site: 7, what: Dynamic::Fill }],
    };
    let (wire, writes, _, _) = allocations::measure(|| try_encode(&rich).unwrap());
    let (valid, reads, _, _) = allocations::measure(|| validate_runtime_wire(&wire));
    valid.unwrap();
    assert_eq!((writes, reads), (1, 0));
    assert_eq!(decode_runtime(&wire).unwrap(), rich);

    // Depth 9 must fail identically in validator and decoder.
    let deep = Record {
        nodes: (0..10)
            .map(|i| Node { parent: (i > 0).then_some((i - 1) as u16), transform: None, opacity: 1.0, shape: None })
            .collect(),
        ..Record::default()
    };
    let deep_wire = try_encode(&deep).unwrap();
    assert_eq!(validate_runtime_wire(&deep_wire).err(), decode_runtime(&deep_wire).err());
    assert!(validate_runtime_wire(&deep_wire).is_err());

    // Coordinate out of [-1e5, 1e5], negative dash, and invalid UTF-8 label must return identical errors.
    let oob_coord =
        try_encode(&single_node_record(base_shape(Geometry::Ellipse { cx: 100_001.0, cy: 0.0, rx: 1.0, ry: 1.0 })))
            .unwrap();
    assert_eq!(validate_runtime_wire(&oob_coord).err(), decode_runtime(&oob_coord).err());
    assert_eq!(validate_runtime_wire(&oob_coord), Err("coordinate out of [-1e5, 1e5] range"));

    let mut neg_dash = base_shape(Geometry::Path(vec![Seg::Move(0.0, 0.0), Seg::Line(10.0, 0.0)]));
    neg_dash.dashes = vec![2.0, -1.0];
    let neg_wire = try_encode(&single_node_record(neg_dash)).unwrap();
    assert_eq!(validate_runtime_wire(&neg_wire).err(), decode_runtime(&neg_wire).err());
    assert!(validate_runtime_wire(&neg_wire).is_err());

    let bad_utf8 = [4u8, 0, 0, 0, 0, 0, 2, 0, 0xff, 0xfe];
    assert_eq!(validate_runtime_wire(&bad_utf8), Err("invalid utf8 label"));
    assert_eq!(decode_runtime(&bad_utf8), Err("invalid utf8 label"));
}

#[test]
fn baking_repeated_icons_reuses_binding_and_encoding_storage() {
    let mut source = String::from("component App:\n  view:\n    column:\n");
    for _ in 0..64 {
        source.push_str("      svg width=24 height=24:\n        rect width=10 height=10 fill=\"red\"\n");
    }
    let plan = contract::compile(&source).unwrap();
    let (bytes, count, allocated, ns) = allocations::measure(|| exact_vector::bake(&plan).unwrap());
    eprintln!("64 repeated icons used {count} allocations, {allocated} bytes and {ns} ns");
    assert_eq!(u32::from_le_bytes(bytes[..4].try_into().unwrap()), 64);
    // One node buffer per icon plus shared indexes, scratch and output.
    assert!(count <= 64 + 32, "{count} allocations for 64 identical rectangles");
}
