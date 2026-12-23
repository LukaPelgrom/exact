use exact_scene::{Entry, Header, Node, Presentation, Removal, Revision, Snapshot, Table, SCHEMA};

const NODES: u32 = 50;

fn revision(number: u64) -> Revision {
    let mut r = Revision::default();
    r.header = Header {
        schema: SCHEMA,
        session: 1,
        revision: number,
        base: number - 1,
        generation: 1,
        roots: 1,
        tables: Header::table_bit(Table::Entry as u32),
        ..Header::default()
    };
    r.children.push(1);
    r
}

fn whole(entries: &[Entry]) -> Snapshot {
    let mut r = revision(1);
    r.header.whole = 1;
    r.header.tables |= Header::table_bit(Table::Node as u32);
    r.nodes.push(Node {
        node: 1,
        children_offset: 1,
        children_count: NODES - 1,
        ..Node::default()
    });
    for node in 2..=NODES {
        r.children.push(node);
        r.nodes.push(Node { node, children_offset: NODES, ..Node::default() });
    }
    r.entries.extend_from_slice(entries);
    let mut scene = Snapshot::default();
    scene.apply(&r).unwrap();
    scene
}

fn check(scene: &mut Snapshot, delta: Revision, entries: &[Entry]) {
    scene.apply(&delta).unwrap();
    let fresh = whole(entries);
    for id in 1..=NODES {
        assert_eq!(
            scene.inert(id),
            fresh.inert(id),
            "revision {}, node {id}",
            delta.header.revision
        );
    }
}

#[test]
fn only_an_unplaced_top_on_the_selected_tab_blocks_input() {
    let mut shown = Entry::new(1, 2, 1, 0, Presentation::Push as u32, 1, 0, 0);
    shown.presented_stack = 1;
    let mut waiting = Entry::new(2, 0, 0, 1, Presentation::Push as u32, 2, 0, 0);
    let mut scene = whole(&[shown, waiting]);
    assert!(!scene.inert(2));
    for (number, selected) in [(2, true), (3, false)] {
        waiting.presented_stack = u32::from(selected);
        let mut delta = revision(number);
        delta.entries.push(waiting);
        check(&mut scene, delta, &[shown, waiting]);
        assert_eq!(scene.inert(2), selected);
        assert_eq!(Snapshot::covered_entry_roots([shown, waiting]).contains(&2), selected);
    }
}

#[test]
fn incremental_coverage_matches_a_fresh_scene_across_outlets_and_modals() {
    let mut entries: Vec<_> = (2u32..=25)
        .map(|id| {
            let outlet = match id {
                2..=10 => 1,
                11..=18 => 2,
                _ => 3,
            };
            Entry::new(id.into(), id, outlet, id - 2, Presentation::Push as u32, 1, 0, id % 3)
        })
        .collect();
    let mut scene = whole(&entries);

    // Twenty-five distinct visits exceed the inline buffer in one update.
    let mut push = revision(2);
    for id in 26..=NODES {
        push.entries.push(Entry::new(
            id.into(),
            id,
            1,
            40 + id,
            Presentation::Push as u32,
            1,
            0,
            0,
        ));
    }
    entries.extend_from_slice(&push.entries);
    check(&mut scene, push, &entries);

    let mut sheet = revision(3);
    let modal = Entry::new(200, NODES, 1, 200, Presentation::Sheet as u32, 1, 5, 0);
    entries.push(modal);
    sheet.entries.push(modal);
    check(&mut scene, sheet, &entries);
    assert!(scene.inert(25));

    // The order changes while the sheet keeps this entry covered.
    let mut edit = revision(4);
    entries[0].order = 99;
    edit.entries.push(entries[0]);
    check(&mut scene, edit, &entries);

    let mut dismiss = revision(5);
    for key in [200, 34, 33] {
        entries.retain(|e| e.visit != key);
        dismiss.removals.push(Removal { table: Table::Entry as u32, key });
    }
    check(&mut scene, dismiss, &entries);
    assert!(!scene.inert(25));

    // Cross both size thresholds, then restore the same visits.
    let mut pop = revision(6);
    let mut restore = revision(7);
    restore.entries.extend(entries.drain(2..));
    for entry in &restore.entries {
        pop.removals.push(Removal::new(entry.visit, Table::Entry as u32));
    }
    check(&mut scene, pop, &entries);
    entries.extend_from_slice(&restore.entries);
    check(&mut scene, restore, &entries);
}
