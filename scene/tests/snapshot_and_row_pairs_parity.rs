//! Bit-exact parity and refusal regression tests for scene snapshot fast paths,
//! producer diff indexing, and virtualized row-pair matching.
use exact_scene::row_pairs::collect_from_revision;
use exact_scene::{
    flag, Acknowledgement, Authored, Header, Item, Kind, Node, Producer, Removal, Replace,
    Revision, Role, Sides, Snapshot, Table, Tables, Text, SCHEMA,
};

fn header(revision: u64, whole: u32) -> Header {
    Header {
        schema: SCHEMA,
        session: 1,
        generation: 1,
        revision,
        base: revision.saturating_sub(1),
        whole,
        ..Header::default()
    }
}

fn node_item(id: u32, gen: u32, kind: Kind, flags: u32, y: f32, children: Vec<u32>) -> Item {
    Item { node: Node::new(id, gen, kind as u32, flags, 0.0, y, 100.0, 24.0), children }
}

fn make_revision(
    mut h: Header,
    roots: &[u32],
    items: &[Item],
    texts: &[(u32, &str)],
    removals: Vec<Removal>,
) -> Revision {
    let mut children = roots.to_vec();
    h.roots = roots.len() as u32;
    let mut nodes = Vec::with_capacity(items.len());
    for item in items {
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
    for &(node, content) in texts {
        let offset = utf8.len() as u32;
        utf8.extend_from_slice(content.as_bytes());
        text_rows.push(Text {
            node,
            text_offset: offset,
            text_count: content.len() as u32,
            ..Text::default()
        });
    }
    if !text_rows.is_empty() {
        h.tables |= Header::table_bit(Table::Text as u32);
    }
    for r in &removals {
        h.tables |= Header::table_bit(r.table);
    }
    Revision { header: h, nodes, children, removals, texts: text_rows, utf8, ..Revision::default() }
}

#[test]
fn whole_snapshot_fast_path_preserves_structure_and_exact_refusals() {
    let items = vec![
        node_item(1, 1, Kind::Box, 0, 0.0, vec![2, 3]),
        node_item(2, 1, Kind::Box, flag::AUTHOREDINERT, 10.0, vec![4]),
        node_item(3, 1, Kind::Text, 0, 20.0, vec![]),
        node_item(4, 1, Kind::Text, 0, 30.0, vec![]),
    ];
    let rev = make_revision(header(1, 1), &[1], &items, &[(3, "hello"), (4, "world")], vec![]);
    let mut snap = Snapshot::default();
    snap.apply(&rev).unwrap();
    assert_eq!(snap.parent(1), None);
    assert_eq!(snap.parent(2), Some(1));
    assert_eq!(snap.parent(3), Some(1));
    assert_eq!(snap.parent(4), Some(2));
    assert!(snap.has_authored_inert());
    assert!(snap.inert(2));
    assert!(snap.inert(4));
    assert!(!snap.inert(3));
    assert_eq!(snap.row::<Text>(3).map(|(_, s)| s.as_str()), Some("hello"));

    // Duplicate node id refusal.
    let dup = vec![
        node_item(1, 1, Kind::Box, 0, 0.0, vec![]),
        node_item(1, 1, Kind::Box, 0, 0.0, vec![]),
    ];
    let dup_rev = make_revision(header(1, 1), &[1], &dup, &[], vec![]);
    let err = Snapshot::default().apply(&dup_rev).unwrap_err();
    assert_eq!(err, "node 1 has two records in one revision");

    // Cycle refusal picks the smallest offending ancestor node.
    let cyc = vec![
        node_item(1, 1, Kind::Box, 0, 0.0, vec![]),
        node_item(5, 1, Kind::Box, 0, 0.0, vec![2]),
        node_item(2, 1, Kind::Box, 0, 0.0, vec![5]),
    ];
    let cyc_rev = make_revision(header(1, 1), &[1], &cyc, &[], vec![]);
    let err = Snapshot::default().apply(&cyc_rev).unwrap_err();
    assert_eq!(err, "node 2 is its own ancestor; publish one tree");

    // Duplicate listing and orphan node refusals report smallest offending node id.
    let multi = vec![
        node_item(1, 1, Kind::Box, 0, 0.0, vec![2, 2]),
        node_item(2, 1, Kind::Text, 0, 0.0, vec![]),
        node_item(9, 1, Kind::Text, 0, 0.0, vec![]),
    ];
    let multi_rev = make_revision(header(1, 1), &[1], &multi, &[], vec![]);
    let err = Snapshot::default().apply(&multi_rev).unwrap_err();
    assert!(err.starts_with("node 2 is listed more than once"), "{err}");

    // Missing child refusal.
    let missing = vec![node_item(1, 1, Kind::Box, 0, 0.0, vec![7])];
    let missing_rev = make_revision(header(1, 1), &[1], &missing, &[], vec![]);
    let err = Snapshot::default().apply(&missing_rev).unwrap_err();
    assert!(err.starts_with("node 7 is listed but has no record"), "{err}");
}

#[test]
fn frame_changes_keep_child_buffers_and_check_side_rows_before_commit() {
    let mut items: Vec<_> =
        (1..=32).map(|id| node_item(id, 1, Kind::Box, 0, 0.0, vec![id + 1])).collect();
    items.push(node_item(33, 1, Kind::Text, 0, 0.0, vec![]));
    let mut snap = Snapshot::default();
    snap.apply(&make_revision(header(1, 1), &[1], &items, &[], vec![])).unwrap();
    let children = |s: &Snapshot, id| s.item(id).unwrap().children.as_ptr();
    let buffers: Vec<_> = (1..=32).map(|id| children(&snap, id)).collect();

    items.pop();
    for item in &mut items {
        item.node.y = 10.0;
    }
    let mut delta = make_revision(header(2, 0), &[1], &items, &[(34, "absent")], vec![]);
    assert!(snap.apply(&delta).is_err());
    assert_eq!(snap.header.revision, 1);
    assert_eq!(snap.item(1).unwrap().node.y, 0.0);

    delta.texts[0].node = 33;
    snap.apply(&delta).unwrap();
    for (id, buffer) in (1..=32).zip(buffers) {
        assert_eq!(snap.item(id).unwrap().node.y, 10.0);
        assert_eq!(children(&snap, id), buffer, "copied children of node {id}");
    }
}

#[test]
fn in_place_multi_node_delta_updates_inert_sides_and_preserves_refusals() {
    let mut items = vec![node_item(1, 1, Kind::Box, 0, 0.0, (2..=40).collect())];
    let mut text_owned = Vec::new();
    for id in 2..=40u32 {
        items.push(node_item(id, 1, Kind::Text, 0, id as f32, vec![]));
        text_owned.push((id, format!("t{id}")));
    }
    let text_refs: Vec<(u32, &str)> = text_owned.iter().map(|(id, s)| (*id, s.as_str())).collect();
    let whole = make_revision(header(1, 1), &[1], &items, &text_refs, vec![]);
    let mut snap = Snapshot::default();
    snap.apply(&whole).unwrap();
    assert!(!snap.has_authored_inert());

    // Update 16 nodes in place (within IN_PLACE_LIMIT) with inert toggle + text side update.
    let updated_16: Vec<Item> = (2..=17u32)
        .map(|id| {
            let flags = if id % 2 == 0 { flag::AUTHOREDINERT } else { 0 };
            node_item(id, 1, Kind::Text, flags, (id as f32) + 5.0, vec![])
        })
        .collect();
    let rev2 = make_revision(header(2, 0), &[1], &updated_16, &[(2, "updated-2")], vec![]);
    snap.apply(&rev2).unwrap();
    assert!(snap.has_authored_inert());
    assert!(snap.inert(2) && !snap.inert(3));
    assert_eq!(snap.item(17).unwrap().node.y, 22.0);
    assert_eq!(snap.row::<Text>(2).map(|(_, s)| s.as_str()), Some("updated-2"));

    // Clear all inert flags in place + remove one side row (no Table::Node removal).
    let cleared: Vec<Item> =
        (2..=17u32).map(|id| node_item(id, 1, Kind::Text, 0, id as f32, vec![])).collect();
    let rev3 =
        make_revision(header(3, 0), &[1], &cleared, &[], vec![Removal::new(3, Table::Text as u32)]);
    snap.apply(&rev3).unwrap();
    assert!(!snap.has_authored_inert());
    assert_eq!(snap.row::<Text>(3), None);

    // Duplicate node id in an otherwise in-place delta must still be refused without mutating.
    let dup_a = node_item(4, 1, Kind::Text, flag::AUTHOREDINERT, 99.0, vec![]);
    let dup_rev = make_revision(header(4, 0), &[1], &[dup_a.clone(), dup_a], &[], vec![]);
    let err = snap.apply(&dup_rev).unwrap_err();
    assert_eq!(err, "node 4 has two records in one revision");
    assert_eq!(snap.header.revision, 3);
    assert!(!snap.has_authored_inert());

    // Generation bump without removal must still be refused cleanly.
    let bumped = node_item(4, 2, Kind::Text, 0, 99.0, vec![]);
    let bump_rev = make_revision(header(4, 0), &[1], &[bumped], &[], vec![]);
    assert!(snap.apply(&bump_rev).unwrap_err().contains("replaces the held 1 without removing it"));
    assert_eq!(snap.header.revision, 3);
}

#[test]
fn producer_diff_and_row_pairs_preserve_reparenting_and_pass2_matching() {
    // Reparenting a retained node from parent 2 to parent 3 must upsert the moved child.
    let a = Tables {
        roots: vec![1],
        items: vec![
            node_item(1, 1, Kind::Box, 0, 0.0, vec![2, 3]),
            node_item(2, 1, Kind::Box, 0, 0.0, vec![4, 5]),
            node_item(3, 1, Kind::Box, 0, 0.0, vec![6]),
            node_item(4, 1, Kind::Text, 0, 0.0, vec![]),
            node_item(5, 1, Kind::Text, 0, 0.0, vec![]),
            node_item(6, 1, Kind::Text, 0, 0.0, vec![]),
        ],
        sides: Sides::default(),
    };
    let b = Tables {
        roots: vec![1],
        items: vec![
            node_item(1, 1, Kind::Box, 0, 0.0, vec![2, 3]),
            node_item(2, 1, Kind::Box, 0, 0.0, vec![4]),
            node_item(3, 1, Kind::Box, 0, 0.0, vec![6, 5, 7]),
            node_item(4, 1, Kind::Text, 0, 0.0, vec![]),
            node_item(5, 1, Kind::Text, 0, 0.0, vec![]),
            node_item(6, 1, Kind::Text, 0, 0.0, vec![]),
            node_item(7, 1, Kind::Text, 0, 0.0, vec![]),
        ],
        sides: Sides::default(),
    };
    let mut prod = Producer::new(1, 1).unwrap();
    let w = prod.walked(a).unwrap().unwrap();
    prod.acknowledge(&Acknowledgement::new(1, w.header.revision, 1)).unwrap();
    let d = prod.walked(b).unwrap().unwrap();
    let mut snap = Snapshot::default();
    snap.apply(&w).unwrap();
    snap.apply(&d).unwrap();
    assert_eq!(snap.parent(5), Some(3));
    assert_eq!(snap.parent(7), Some(3));
    assert_eq!(snap.parent(4), Some(2));

    // The first match comes from the middle of a bucket. The two earlier and later
    // candidates must stay available in order. A two-leaf difference cannot pair.
    let build_row = |items: &mut Vec<Item>, sides: &mut Sides, base: u32, extra_leaves: u32| {
        sides.roles.insert(
            u64::from(base),
            (Authored::new(base, Role::Listitem as u32, 0, 0), String::new()),
        );
        sides.roles.insert(
            u64::from(base + 1),
            (Authored::new(base + 1, Role::Button as u32, 0, 0), String::new()),
        );
        let kids = base + 2..=base + 2 + extra_leaves;
        items.push(node_item(base, 1, Kind::Box, 0, 0.0, vec![base + 1]));
        items.push(node_item(base + 1, 1, Kind::Box, flag::PRESSABLE, 0.0, kids.clone().collect()));
        items.extend(kids.map(|id| node_item(id, 1, Kind::Text, 0, 0.0, vec![])));
    };
    let window = |rows: &[(u32, u32)]| {
        let roots = rows.iter().map(|&(id, _)| id).collect();
        let mut items = vec![node_item(1, 1, Kind::Box, flag::SCROLLS, 0.0, roots)];
        let mut sides = Sides::default();
        for &(id, extra) in rows {
            build_row(&mut items, &mut sides, id, extra);
        }
        Tables { roots: vec![1], items, sides }
    };
    let ta = window(&[(100, 0), (120, 3), (140, 0), (160, 0)]);
    let tb = window(&[(200, 2), (220, 1), (240, 1), (260, 2)]);
    let mut p2 = Producer::new(2, 1).unwrap();
    let w2 = p2.walked(ta).unwrap().unwrap();
    p2.acknowledge(&Acknowledgement::new(2, w2.header.revision, 1)).unwrap();
    let d2 = p2.walked(tb).unwrap().unwrap();
    let held = p2.acknowledged_tables().unwrap();
    let pairs = collect_from_revision(held, &d2, &[1], None);
    assert_eq!(pairs, vec![Replace::new(200, 120), Replace::new(220, 100), Replace::new(240, 140)]);
}
