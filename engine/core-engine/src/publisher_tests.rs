use super::*;
use exact_scene::Acknowledgement;

#[test]
fn a_parent_change_resends_the_unchanged_child_in_preorder() {
    let root = item(1, 1, &[2, 3]);
    let child = item(4, 1, &[]);
    let old = Tables {
        roots: vec![1],
        items: vec![
            root.clone(),
            item(2, 1, &[]),
            item(3, 1, &[4]),
            child.clone(),
        ],
        ..Tables::default()
    };
    let new = Tables {
        roots: vec![1],
        items: vec![root, item(2, 1, &[4]), child, item(3, 1, &[])],
        ..Tables::default()
    };
    let change = Revision::compared(Header::default(), &old, &new)
        .unwrap()
        .unwrap();
    let nodes: Vec<_> = change.nodes.iter().map(|n| n.node).collect();
    assert_eq!(nodes, [2, 4, 3]);
    assert_eq!(change.children, [1, 4]);
    assert!(change.removals.is_empty());
}

fn item(node: u32, generation: u32, children: &[u32]) -> Item {
    let node = Node::new(node, generation, 0, 0, 0., 0., 10., 10.);
    Item {
        node,
        children: children.to_vec(),
    }
}
fn entry(visit: u64) -> (u64, (Entry, String)) {
    (
        visit,
        (Entry::new(visit, 0, 0, 0, 0, 1, 0, 0), format!("/{visit}")),
    )
}
struct Host(Publisher);
impl Host {
    /// A whole revision of a root, one child and one entry, acknowledged.
    fn new() -> Self {
        let mut p = Publisher::new(1, 1).unwrap().fold_behind();
        let mut sides = Sides::default();
        sides.entries.extend([entry(7)]);
        let tables = Tables {
            roots: vec![1],
            items: vec![item(1, 1, &[2]), item(2, 1, &[])],
            sides,
        };
        p.make(None, &tables).unwrap().expect("a whole revision");
        let mut host = Host(p);
        host.acknowledge();
        host
    }
    fn acknowledge(&mut self) {
        let ack = Acknowledgement::new(1, self.0.revision, 1);
        self.0.acknowledge(&ack).unwrap();
    }
    /// One acknowledged delta of these records, entries and removals.
    fn delta(&mut self, items: &[Item], entries: &[u64], gone: &[(u64, Table)]) {
        let mut rows = Sides::default();
        rows.entries.extend(entries.iter().map(|&v| entry(v)));
        if items.is_empty() && entries.is_empty() && gone.is_empty() {
            // A side row no shown part carries: the revision is nothing to acceptance.
            rows.labels.insert(2, (Default::default(), "a name".into()));
        }
        let change = Change {
            items: items.iter().collect(),
            rows,
            removals: gone
                .iter()
                .map(|&(k, t)| Removal::new(k, t as u32))
                .collect(),
        };
        self.0.change(&[1], change).unwrap().expect("a revision");
        self.acknowledge();
    }
    /// The nodes and entries the shown snapshot holds, read once.
    fn shown(&self) -> (Vec<(u32, u32)>, Vec<u64>) {
        let s = self.0.snapshot();
        let tables = s.tables();
        let nodes = tables
            .items
            .iter()
            .map(|i| (i.node.node, i.node.generation));
        (
            nodes.collect(),
            s.entries().iter().map(|(e, _)| e.visit).collect(),
        )
    }
}
const NODE: Table = Table::Node;

/// Deltas folded into one change leave the shown snapshot as they leave it applied one
/// by one, which a development build asserts at each read: a node and an entry made
/// and removed again are not named, a node updated and then removed is removed, and a
/// node replaced at another generation and then updated replaces the one held.
#[test]
fn deltas_behind_fold_into_the_change_they_make() {
    let mut host = Host::new();
    // A press, its reply and Back: the detail made, nothing shown, the detail removed.
    host.delta(&[item(1, 1, &[2, 3]), item(3, 1, &[])], &[8], &[]);
    host.delta(&[], &[], &[]);
    host.delta(
        &[item(1, 1, &[2])],
        &[],
        &[(3 | 1 << 32, NODE), (8, Table::Entry)],
    );
    assert_eq!(host.shown(), (vec![(1, 1), (2, 1)], vec![7]));
    // An update, then the removal of the node updated.
    host.delta(&[item(2, 1, &[])], &[], &[]);
    host.delta(&[item(1, 1, &[])], &[], &[(2 | 1 << 32, NODE)]);
    assert_eq!(host.shown(), (vec![(1, 1)], vec![7]));
    // A node made, replaced at another generation, then updated; an entry replaced.
    host.delta(&[item(1, 1, &[4]), item(4, 1, &[])], &[], &[]);
    assert_eq!(host.shown().0, vec![(1, 1), (4, 1)]);
    host.delta(
        &[item(4, 2, &[])],
        &[9],
        &[(4 | 1 << 32, NODE), (7, Table::Entry)],
    );
    host.delta(&[item(4, 2, &[])], &[], &[]);
    assert_eq!(host.shown(), (vec![(1, 1), (4, 2)], vec![9]));
}

/// Seed: a folded change that leaves out the removal of the node it replaces at another
/// generation is refused by the snapshot.
#[test]
#[should_panic(expected = "a published revision applies to the shown snapshot")]
fn a_fold_that_forgets_a_replaced_generation_is_refused() {
    let mut host = Host::new();
    host.0.shown.borrow_mut().1.forgets = true;
    host.delta(&[item(2, 2, &[])], &[], &[(2 | 1 << 32, NODE)]);
    host.delta(&[item(2, 2, &[])], &[], &[]);
    host.shown();
}

#[test]
fn shown_part_compacts_utf8_to_entry_strings_and_each_reclaims_burst_capacity() {
    let mut p = Publisher::new(1, 1).unwrap();
    let mut sides = Sides::default();
    sides.entries.extend([entry(7)]);
    sides
        .texts
        .insert(2, (exact_scene::Text::new(2), "a".repeat(8192)));
    let tables = Tables {
        roots: vec![1],
        items: vec![item(1, 1, &[2]), item(2, 1, &[])],
        sides,
    };
    let whole = p.make(None, &tables).unwrap().expect("whole revision");
    assert!(whole.utf8.len() >= 8192);
    p.acknowledge(&Acknowledgement::new(1, whole.header.revision, 1))
        .unwrap();

    // Queue 24 deltas each carrying 8 KiB of Text plus a short navigation Entry URL.
    for step in 0..24u64 {
        let mut rows = Sides::default();
        rows.texts.insert(
            2,
            (
                exact_scene::Text::new(2),
                format!("{step}:{}", "z".repeat(8192)),
            ),
        );
        rows.entries.extend([entry(100 + step)]);
        let rev = p
            .change(
                &[1],
                Change {
                    items: Vec::new(),
                    rows,
                    removals: Vec::new(),
                },
            )
            .unwrap()
            .expect("delta revision");
        let num = rev.header.revision;
        p.acknowledge(&Acknowledgement::new(1, num, 1)).unwrap();
    }
    {
        let shown = p.shown.borrow();
        assert_eq!(shown.1.parts.len(), 24);
        for (visit, part) in (100..).zip(&shown.1.parts) {
            assert_eq!(part.utf8, format!("/{visit}").as_bytes());
            assert_eq!(part.entries[0].text(), (0, 4));
        }
    }
    {
        let snap = p.snapshot();
        assert_eq!(snap.entries().len(), 25);
        assert_eq!(snap.rows::<Entry>()[&123].1, "/123");
    }
    assert_eq!(p.shown.borrow().1.parts.capacity(), 0);
}

#[test]
fn compare_matches_between_dense_and_sparse_node_ids() {
    let build = |id_base: u32| {
        let (r, a, b, c) = (id_base, id_base + 1, id_base + 2, id_base + 3);
        let mut old_sides = Sides::default();
        old_sides
            .texts
            .insert(u64::from(c), (exact_scene::Text::new(c), "old".into()));
        let old = Tables {
            roots: vec![r],
            items: vec![
                item(r, 1, &[a, b]),
                item(a, 1, &[]),
                item(b, 1, &[c]),
                item(c, 1, &[]),
            ],
            sides: old_sides,
        };
        let mut new_sides = Sides::default();
        new_sides
            .texts
            .insert(u64::from(c), (exact_scene::Text::new(c), "new".into()));
        let new = Tables {
            roots: vec![r],
            items: vec![
                item(r, 1, &[a, b]),
                item(a, 1, &[c]),
                item(c, 2, &[]),
                item(b, 1, &[]),
            ],
            sides: new_sides,
        };
        (old, new, c)
    };
    for id_base in [1u32, 1_000_000u32] {
        let (old, new, c) = build(id_base);
        let rev = Revision::compared(Header::default(), &old, &new)
            .unwrap()
            .expect("diff revision");
        assert_eq!(rev.removals.len(), 1);
        assert_eq!(rev.removals[0].key, u64::from(c) | (1u64 << 32));
        assert_eq!(rev.nodes.len(), 3);
        assert_eq!(rev.texts.len(), 1);
        assert_eq!(core::str::from_utf8(&rev.utf8).unwrap(), "new");
    }
}

#[test]
fn whole_publication_matches_scene_text_offsets() {
    let mut tables = Tables {
        roots: vec![1],
        items: vec![item(1, 1, &[])],
        ..Tables::default()
    };
    // Even an unreferenced string contributes to later offsets in the arena.
    tables.sides.slops.insert(
        1,
        (exact_scene::Slop::new(1, 0., 0., 0., 0.), "extra".into()),
    );
    tables.sides.entries.extend([entry(7), entry(8)]);
    let expected = exact_scene::Producer::new(1, 1)
        .unwrap()
        .next(tables.clone())
        .unwrap()
        .unwrap();
    let whole = Publisher::new(1, 1)
        .unwrap()
        .make(None, &tables)
        .unwrap()
        .unwrap();
    assert_eq!(whole.utf8, expected.utf8);
    assert_eq!(whole.entries, expected.entries);
}

#[test]
fn a_bad_entry_range_is_refused_without_reserving_its_claimed_length() {
    let mut revision = Revision::default();
    revision.utf8 = b"text/url".to_vec();
    let (_, (mut first, _)) = entry(1);
    let (_, (mut second, _)) = entry(2);
    first.set_text((4, 4));
    second.set_text((8, 1 << 20));
    revision.entries = vec![first, second];
    let part = shown_part(&revision);
    assert_eq!(part.entries, revision.entries);
    assert_eq!(part.utf8, revision.utf8);
    assert!(Folded::default().fold(&part).is_err());
    assert!(
        part.utf8.capacity() < 1 << 20,
        "reserved {} bytes",
        part.utf8.capacity()
    );
}

#[test]
fn bulk_removal_settles_the_shown_tree_before_an_input_reads_it() {
    for count in [63, 64] {
        let mut host = Host::new();
        let children: Vec<_> = (2..=2 + count).collect();
        let mut items = vec![item(1, 1, &children)];
        items.extend(children[1..].iter().map(|&id| item(id, 1, &[])));
        host.delta(&items, &[], &[]);
        assert_eq!(host.0.shown.borrow().1.parts.len(), 1);
        let gone: Vec<_> = children[1..]
            .iter()
            .map(|&id| (u64::from(id) | 1 << 32, NODE))
            .collect();
        host.delta(&[item(1, 1, &[2])], &[], &gone);
        let queued = host.0.shown.borrow().1.parts.len();
        assert_eq!(queued, if count == 64 { 0 } else { 2 });
        assert_eq!(host.shown(), (vec![(1, 1), (2, 1)], vec![7]));
    }
}
