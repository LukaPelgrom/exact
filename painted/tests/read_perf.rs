//! Parity, allocation, and wall-time benchmarks for `exact-painted`.
use exact_painted::{read, Read};
use exact_scene::{Header, Item, Kind, Node, Revision, Snapshot, Table, Text, SCHEMA};

#[path = "../../layout/api/tests/support/allocations.rs"]
mod allocations;
use allocations::measure;

fn build_scene(rows: u32) -> Snapshot {
    let mut items: Vec<Item> = Vec::new();
    let mut texts: Vec<(u32, String)> = Vec::new();
    let mut next_id = 2u32;
    let mut root_children = Vec::with_capacity(rows as usize);

    for r in 0..rows {
        // Build a nested row: Box -> Box -> Box -> (Text, Button -> Text)
        let row_id = next_id;
        next_id += 1;
        let wrap1 = next_id;
        next_id += 1;
        let wrap2 = next_id;
        next_id += 1;
        let txt = next_id;
        next_id += 1;
        let btn = next_id;
        next_id += 1;
        let btn_lbl = next_id;
        next_id += 1;
        let y = (r as f32) * 32.0;

        root_children.push(row_id);
        items.push(Item {
            node: Node::new(row_id, 1, Kind::Box as u32, 0, 0.0, y, 360.0, 32.0),
            children: vec![wrap1],
        });
        items.push(Item {
            node: Node::new(wrap1, 1, Kind::Box as u32, 0, 4.0, 2.0, 352.0, 28.0),
            children: vec![wrap2],
        });
        items.push(Item {
            node: Node::new(wrap2, 1, Kind::Box as u32, 0, 4.0, 2.0, 344.0, 24.0),
            children: vec![txt, btn],
        });
        items.push(Item {
            node: Node::new(txt, 1, Kind::Text as u32, 0, 0.0, 0.0, 220.0, 20.0),
            children: vec![],
        });
        texts.push((txt, format!("Row {r}: layout and paint projection item")));
        items.push(Item {
            node: Node::new(btn, 1, Kind::Button as u32, 0, 230.0, 0.0, 96.0, 24.0),
            children: vec![btn_lbl],
        });
        items.push(Item {
            node: Node::new(btn_lbl, 1, Kind::Text as u32, 0, 4.0, 2.0, 88.0, 20.0),
            children: vec![],
        });
        texts.push((btn_lbl, format!("Action {r}")));
    }

    let mut all_items = Vec::with_capacity(items.len() + 1);
    all_items.push(Item {
        node: Node::new(
            1,
            1,
            Kind::Box as u32,
            0,
            0.0,
            0.0,
            390.0,
            (rows as f32) * 32.0,
        ),
        children: root_children,
    });
    all_items.extend(items);
    snapshot(all_items, texts)
}

fn snapshot(all_items: Vec<Item>, texts: Vec<(u32, String)>) -> Snapshot {
    let mut children = vec![1u32];
    let mut nodes = Vec::with_capacity(all_items.len());
    for item in &all_items {
        let offset = children.len() as u32;
        children.extend_from_slice(&item.children);
        nodes.push(Node {
            children_offset: offset,
            children_count: item.children.len() as u32,
            ..item.node
        });
    }
    let mut utf8 = Vec::new();
    let mut text_rows = Vec::with_capacity(texts.len());
    for (node, content) in &texts {
        let offset = utf8.len() as u32;
        utf8.extend_from_slice(content.as_bytes());
        text_rows.push(Text {
            node: *node,
            text_offset: offset,
            text_count: content.len() as u32,
            ..Text::default()
        });
    }
    let header = Header {
        schema: SCHEMA,
        session: 1,
        generation: 1,
        revision: 1,
        base: 0,
        whole: 1,
        roots: 1,
        tables: Header::table_bit(Table::Text as u32),
        ..Header::default()
    };
    let rev = Revision {
        header,
        nodes,
        children,
        texts: text_rows,
        utf8,
        ..Revision::default()
    };
    let mut snap = Snapshot::default();
    snap.apply(&rev).unwrap();
    snap
}

#[test]
fn read_and_text_projections_match_expected_structure() {
    let snap = build_scene(12);
    let out: Read = read(&snap).unwrap();
    assert_eq!(out.owned.len(), 12);
    assert_eq!(out.display.len(), 1 + 12 * 5);
    assert!(out
        .display
        .iter()
        .any(|d| d.text.as_deref() == Some("Action 5")));
    let acc = out.accessibility_text();
    let disp = out.display_text();
    assert!(acc.contains("Action 0"));
    assert!(disp.contains("owned=["));
}

#[test]
fn outer_control_owns_nested_labels_in_order_across_the_inline_limit() {
    let item = |id, kind: Kind, children| Item {
        node: Node::new(id, 1, kind as u32, 0, 0., 0., 100., 20.),
        children,
    };
    let mut items = vec![
        item(1, Kind::Button, vec![2]),
        item(2, Kind::Button, (3..=21).collect()),
    ];
    items.extend((3..=21).map(|id| item(id, Kind::Text, vec![])));
    let texts = (3..=21).map(|id| (id, id.to_string())).collect();
    let out = read(&snapshot(items, texts)).unwrap();
    assert_eq!(out.display.len(), 1);
    assert_eq!(
        out.display[0].text.as_deref(),
        Some("3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21")
    );
    assert_eq!(out.owned, (2..=21).map(|id| (id, 1)).collect::<Vec<_>>());
}

#[test]
#[ignore = "release measurement"]
fn bench_painted_read_and_text_formatting() {
    let snap = build_scene(150); // 901 nodes
    let warm = read(&snap).unwrap();
    let _ = warm.accessibility_text();
    let _ = warm.display_text();

    let iters = 50usize;
    let (_, r_allocs, r_bytes, r_ns) = measure(|| {
        let mut total = 0usize;
        for _ in 0..iters {
            let out = read(&snap).unwrap();
            total += out.display.len();
        }
        total
    });
    println!(
        "BENCH painted_read_901nodes: iters={iters} us/iter={:.1} allocs/iter={:.1} bytes/iter={:.1}",
        r_ns as f64 / iters as f64 / 1000.0,
        r_allocs as f64 / iters as f64,
        r_bytes as f64 / iters as f64,
    );

    let (_, t_allocs, t_bytes, t_ns) = measure(|| {
        let mut total = 0usize;
        for _ in 0..iters {
            total += warm.accessibility_text().len();
            total += warm.display_text().len();
        }
        total
    });
    println!(
        "BENCH painted_text_901nodes: iters={iters} us/iter={:.1} allocs/iter={:.1} bytes/iter={:.1}",
        t_ns as f64 / iters as f64 / 1000.0,
        t_allocs as f64 / iters as f64,
        t_bytes as f64 / iters as f64,
    );
    assert!(
        r_allocs <= 1_500 * iters,
        "{r_allocs} allocations for projection"
    );
    assert!(t_allocs <= 6 * iters, "{t_allocs} allocations for text");
}

#[test]
fn snapshot_frames_clips_and_control_text_agree_across_paint_orders() {
    use exact_scene::{ClipRect, PaintOrder, Producer, Side, Sides, Tables};
    let item = |id, kind: Kind, x, y, children| Item {
        node: Node::new(id, 1, kind as u32, 0, x, y, 30., 20.),
        children,
    };
    let items = vec![
        item(1, Kind::Box, 1., 0., vec![2]),
        item(2, Kind::Box, -1., 0., vec![3]),
        item(3, Kind::Box, 0.1, 0., vec![4]),
        item(4, Kind::Button, 0., 0., vec![5, 6]),
        item(5, Kind::Text, 0., 0., vec![]),
        item(6, Kind::Text, 0., 0., vec![]),
    ];
    let mut sides = Sides::default();
    sides.texts.insert(5, (Text::new(5), String::new()));
    sides.texts.insert(6, (Text::new(6), "go".into()));
    sides
        .clips
        .insert(3, (ClipRect::new(3, 0., 0., 30., 20.), String::new()));
    let tables = Tables {
        roots: vec![1],
        items,
        sides,
    };
    let project = |ranked: bool| {
        let mut tables = tables.clone();
        if ranked {
            PaintOrder::of_mut(&mut tables.sides)
                .insert(4, (PaintOrder::new(4, 2, 0, 0), String::new()));
        }
        let mut producer = Producer::new(1, 1).unwrap();
        let mut snap = Snapshot::default();
        snap.apply(&producer.walked(tables).unwrap().unwrap())
            .unwrap();
        let out = read(&snap).unwrap();
        (snap, out)
    };
    let (snap, plain) = project(false);
    let (_, ordered) = project(true);
    let face = &plain.display[3];
    assert_eq!(plain.display[2].rectangle, snap.window_frame(3).unwrap());
    assert_eq!(ordered.display[3].text.as_deref(), Some(" go"));
    assert_eq!(
        face.clip,
        exact_painted::Clip::Rectangle(snap.scroll_clip(4).unwrap())
    );
    assert_eq!(
        plain.accessibility,
        exact_painted::read_accessibility(&snap).unwrap()
    );
    assert_eq!(plain, ordered);
}

#[test]
fn ordinary_projection_and_text_stay_within_their_allocation_budgets() {
    let snap = build_scene(150);
    let (out, _, bytes, _) = measure(|| read(&snap).unwrap());
    assert!(bytes <= 300_000, "{bytes} projection bytes");
    let (_, allocs, _, _) = measure(|| (out.accessibility_text(), out.display_text()));
    assert_eq!(allocs, 2);
}
