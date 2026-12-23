//! Regression, parity, and counting-allocator checks for compact scene tables and indexes.
use exact_scene::*;
use std::borrow::Cow;

#[path = "../../plan/tests/support/heap.rs"]
mod heap;
use heap::measure;

fn make_item(id: u32, generation: u32, kind: Kind, flags: u32, children: Vec<u32>) -> Item {
    Item {
        node: Node {
            node: id,
            generation,
            kind: kind as u32,
            flags,
            width: 120.0,
            height: 24.0,
            ..Node::default()
        },
        children,
    }
}

fn build_large_tables(rows: u32, visits: u32) -> Tables {
    let mut tables = Tables { roots: vec![1], ..Tables::default() };
    let mut root_kids = Vec::with_capacity((rows + visits + 1) as usize);
    for i in 0..visits {
        root_kids.push(2 + i);
    }
    let modal_node = 2 + visits;
    root_kids.push(modal_node);
    let first_row = modal_node + 1;
    for i in 0..rows {
        root_kids.push(first_row + i * 2);
    }
    tables.items.push(make_item(1, 1, Kind::Box, 0, root_kids));
    for i in 0..visits {
        let id = 2 + i;
        tables.items.push(make_item(id, 1, Kind::Box, 0, vec![]));
        let entry = Entry::new(u64::from(id), id, 1, i, Presentation::Push as u32, 1, 0, i % 3);
        tables.sides.entries.insert(entry.visit, (entry, format!("/route/{i}")));
    }
    tables.items.push(make_item(modal_node, 1, Kind::Box, 0, vec![]));
    for i in 0..rows {
        let box_id = first_row + i * 2;
        let text_id = box_id + 1;
        tables.items.push(make_item(box_id, 1, Kind::Box, flag::PRESSABLE, vec![text_id]));
        tables.items.push(make_item(text_id, 1, Kind::Text, 0, vec![]));
        tables.sides.paints.insert(
            u64::from(box_id),
            (
                Paint { node: box_id, background_light: 0xfff8f8f8, ..Paint::default() },
                String::new(),
            ),
        );
        tables.sides.texts.insert(
            u64::from(text_id),
            (Text { node: text_id, ..Text::default() }, format!("Row item {i}")),
        );
        tables
            .sides
            .fonts
            .insert(u64::from(text_id), (Font { node: text_id, size: 14.0 }, String::new()));
        tables.sides.colours.insert(
            u64::from(text_id),
            (TextColour { node: text_id, light: 0xff111111, dark: 0xffeeeeee }, String::new()),
        );
        if i % 4 == 0 {
            tables.sides.roles.insert(
                u64::from(box_id),
                (
                    Authored { node: box_id, role: Role::Listitem as u32, ..Authored::default() },
                    String::new(),
                ),
            );
        }
    }
    tables
}

#[test]
fn decode_apply_and_entry_index_round_trip_across_flat_and_tree_thresholds() {
    for visits in [8u32, 32, 96] {
        let base = build_large_tables(140, visits);
        let mut prod = Producer::new(1, 1).unwrap();
        let whole = prod.walk_projection(None, Cow::Borrowed(&base)).unwrap().unwrap();
        let decoded = Tables::of(&whole).unwrap();
        assert_eq!(decoded, base);

        let mut snap = Snapshot::default();
        snap.apply(&whole).unwrap();
        assert_eq!(snap.tables(), base);
        assert_eq!(snap.entries().len(), visits as usize);

        // Push a modal sheet overlay, verify inertness, then dismiss it.
        let modal_id = 2 + visits;
        let mut sheet = Revision::default();
        sheet.header = Header {
            schema: SCHEMA,
            session: 1,
            revision: 2,
            base: 1,
            generation: 1,
            roots: 1,
            tables: Header::table_bit(Table::Entry as u32),
            ..Header::default()
        };
        sheet.children.push(1);
        sheet.entries.push(Entry::new(
            999_001,
            modal_id,
            1,
            visits + 10,
            Presentation::Sheet as u32,
            1,
            7,
            0,
        ));
        snap.apply(&sheet).unwrap();
        assert!(snap.inert(2));
        assert!(!snap.inert(modal_id));

        let mut dismiss = Revision::default();
        dismiss.header = Header {
            schema: SCHEMA,
            session: 1,
            revision: 3,
            base: 2,
            generation: 1,
            roots: 1,
            tables: Header::table_bit(Table::Entry as u32),
            ..Header::default()
        };
        dismiss.children.push(1);
        dismiss.removals.push(Removal { table: Table::Entry as u32, key: 999_001 });
        snap.apply(&dismiss).unwrap();
        assert_eq!(snap.tables(), base);
    }
}

#[test]
fn side_decode_checks_only_referenced_text_and_reports_the_last_error() {
    let mut revision = Revision::default();
    revision.header.whole = 1;
    revision.utf8 = vec![b'a', 0xff];
    let mut good = Text { node: 1, ..Text::default() };
    good.set_text((0, 1));
    revision.texts.push(good);
    assert_eq!(Tables::of(&revision).unwrap().sides.texts[&1].1, "a");
    let mut invalid = Text { node: 2, ..Text::default() };
    invalid.set_text((1, 1));
    revision.texts.extend([good, invalid]);
    assert_eq!(Tables::of(&revision).unwrap_err(), "a string is not UTF-8");
    revision.texts.reverse();
    let duplicate = format!("{} 1 has two rows", Table::Text.name());
    assert_eq!(Tables::of(&revision).unwrap_err(), duplicate);
}

#[cfg(exact_chunked_rows)]
#[test]
fn repainting_the_same_keys_reuses_the_held_blocks() {
    let mut tables = build_large_tables(130, 0);
    let mut producer = Producer::new(1, 1).unwrap();
    let mut scene = Snapshot::default();
    scene.apply(&producer.next(tables.clone()).unwrap().unwrap()).unwrap();
    producer.acknowledge(&Acknowledgement::new(1, 1, 1)).unwrap();
    for (key, (paint, _)) in &mut tables.sides.paints {
        paint.background_light ^= *key as u32;
    }
    let delta = producer.next(tables.clone()).unwrap().unwrap();
    assert_eq!(delta.paints.len(), 130);
    let ((), work) = measure(|| scene.apply(&delta).unwrap());
    assert_eq!(scene.tables(), tables);
    assert_eq!(work.total_allocs, 0, "{work:?}");
}

#[cfg(exact_chunked_rows)]
#[test]
fn sorted_paints_allocate_one_block_per_chunk() {
    let mut revision = Revision::default();
    revision.header.whole = 1;
    revision.paints = (1..=1024).map(|node| Paint { node, ..Paint::default() }).collect();
    let (tables, stats) = measure(|| Tables::of(&revision).unwrap());
    assert_eq!(tables.sides.paints.len(), 1024);
    // Sixteen 64-row blocks, the directory and its owner, plus bounded scratch.
    assert!(stats.retained_allocs <= 18 && stats.total_allocs <= 20, "{stats:?}");
}

#[test]
fn bench_scene_tables_and_entry_index() {
    let bench = std::env::var_os("EXACT_HEAP_BENCH").is_some();
    let (rows, visits, reps) = if bench { (12_000, 32, 9) } else { (150, 12, 1) };

    let base = build_large_tables(rows, visits);
    let mut prod = Producer::new(1, 1).unwrap();
    let whole = prod.walk_projection(None, Cow::Borrowed(&base)).unwrap().unwrap();

    // 1. Tables::of (sides::decode) on 24k-node scene
    let mut decode_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (tables, st) = measure(|| Tables::of(&whole).unwrap());
        assert_eq!(tables.items.len(), base.items.len());
        decode_samples.push(st);
        drop(tables);
    }

    // 2. Snapshot::apply whole 24k-node scene
    let mut apply_samples = Vec::with_capacity(reps);
    let mut base_snap = None;
    for _ in 0..reps {
        let (snap, st) = measure(|| {
            let mut s = Snapshot::default();
            s.apply(&whole).unwrap();
            s
        });
        assert_eq!(snap.roots(), &[1]);
        apply_samples.push(st);
        base_snap = Some(snap);
    }
    let base_snap = base_snap.unwrap();

    // 3. Overlay modal toggle + dismiss on EntryIndex (32 visits)
    let modal_id = 2 + visits;
    let mut push_rev = Revision::default();
    push_rev.header = Header {
        schema: SCHEMA,
        session: 1,
        revision: 2,
        base: 1,
        generation: 1,
        roots: 1,
        tables: Header::table_bit(Table::Entry as u32),
        ..Header::default()
    };
    push_rev.children.push(1);
    push_rev.entries.push(Entry::new(
        999_001,
        modal_id,
        1,
        visits + 10,
        Presentation::Sheet as u32,
        1,
        7,
        0,
    ));
    let mut pop_rev = Revision::default();
    pop_rev.header = Header {
        schema: SCHEMA,
        session: 1,
        revision: 3,
        base: 2,
        generation: 1,
        roots: 1,
        tables: Header::table_bit(Table::Entry as u32),
        ..Header::default()
    };
    pop_rev.children.push(1);
    pop_rev.removals.push(Removal { table: Table::Entry as u32, key: 999_001 });

    let mut overlay_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let mut s = base_snap.clone();
        let (_, st) = measure(|| {
            s.apply(&push_rev).unwrap();
            s.apply(&pop_rev).unwrap();
        });
        overlay_samples.push(st);
    }

    // 4. Snapshot::entries() over visits
    let mut entries_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (count, st) = measure(|| {
            let mut total = 0usize;
            for _ in 0..(if bench { 1000 } else { 8 }) {
                total += base_snap.entries().len();
            }
            total
        });
        assert!(count > 0);
        entries_samples.push(st);
    }

    // 5. Diff + sparse update on 24k-node scene
    let mut edited = base.clone();
    let first_text = 2 + visits + 2;
    for i in 0..20u32 {
        let key = u64::from(first_text + i * 2);
        edited.sides.texts.get_mut(&key).unwrap().1 = format!("Edited item {i}");
    }
    let mut diff_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (rev, st) = measure(|| Revision::compared(Header::default(), &base, &edited).unwrap());
        assert!(rev.is_some());
        diff_samples.push(st);
        drop(rev);
    }

    if bench {
        for (name, samples) in [
            ("scene_tables_of_24k", decode_samples),
            ("scene_snapshot_apply_whole_24k", apply_samples),
            ("scene_overlay_toggle_32visits", overlay_samples),
            ("scene_snapshot_entries_1k", entries_samples),
            ("scene_diff_sparse_24k", diff_samples),
        ] {
            heap::report(name, samples);
        }
    }
}

#[test]
fn same_order_frames_reuse_the_tree_and_reject_duplicate_updates() {
    for (count, rows) in [(128, 64), (4097, 2049), (33, 4096)] {
        let mut tables = build_large_tables(rows, 0);
        let mut producer = Producer::new(1, 1).unwrap();
        let mut scene = Snapshot::default();
        scene.apply(&producer.next(tables.clone()).unwrap().unwrap()).unwrap();
        producer.acknowledge(&Acknowledgement::new(1, 1, 1)).unwrap();
        for item in &mut tables.items[..count] {
            item.node.y += 1.;
        }
        let next = tables.clone();
        let (mut delta, diff) = measure(|| producer.next(next).unwrap().unwrap());
        assert_eq!(delta.nodes.len(), count);
        let mut other = scene.clone();
        let ((), ordered) = measure(|| scene.apply(&delta).unwrap());
        assert_eq!(scene.tables(), tables);
        delta.nodes.reverse();
        let last = delta.nodes[count - 1];
        delta.nodes[count - 1] = delta.nodes[0];
        assert!(other.apply(&delta).unwrap_err().contains("two records"));
        assert_eq!(other.header.revision, 1);
        delta.nodes[count - 1] = last;
        let ((), reversed) = measure(|| other.apply(&delta).unwrap());
        assert_eq!(other.tables(), tables);
        println!(
            "{count} nodes used {diff:?} for diff, {ordered:?} ordered and {reversed:?} reversed"
        );
        assert_eq!(ordered.total_allocs, 0);
        if count == 128 {
            assert!(diff.total_allocs <= 3);
            assert_eq!(reversed.total_allocs, 0);
        } else {
            assert!(diff.total_allocs <= 10);
            assert!(reversed.total_allocs <= 1);
            assert!(reversed.peak_bytes <= (count * size_of::<u32>()) as isize);
        }
    }
}
