use super::*;

fn work(rows: u32, seed: bool) -> (usize, usize) {
    use std::cell::Cell;

    let mut scene = Snapshot::default();
    scene.roots.push(1);
    let button = flag::PRESSABLE;
    let mut insert = |id, flags, y, children| {
        scene.put_item(Item {
            node: Node { node: id, flags, y, width: 100., height: 100., ..Node::default() },
            children,
        });
    };
    insert(1, 0, 0., vec![3, 2]);
    insert(2, 0, 100., (5..5 + rows).collect());
    insert(3, 0, 0., vec![4]);
    insert(4, button, 0., vec![]);
    for id in 5..5 + rows {
        insert(id, button, 0., vec![]);
    }
    scene.sides.entries.extend([
        (1, (Entry::new(1, 2, 1, 0, 0, 0, 0, 0), "/".into())),
        (2, (Entry::new(2, 3, 1, 1, Presentation::Sheet as u32, 0, 0, 0), "/sheet".into())),
    ]);
    scene.cover();
    if seed {
        scene.covered.clear();
    }

    let visits = Cell::new(0);
    let start = std::time::Instant::now();
    assert_eq!(
        scene.hit_in(1, (0., 0.), (50., 50.), &|_| (0., 0.), false, &|| visits
            .update(|count| count + 1)),
        Some(4),
    );
    let hit_time = start.elapsed();
    let hit = visits.replace(0);
    let start = std::time::Instant::now();
    scene.preorder_visiting(1, true, &mut || visits.update(|count| count + 1));
    let preorder = visits.get();
    eprintln!(
        "{rows} rows, bypass coverage {seed}: hit {hit} {hit_time:?}, preorder {preorder} {:?}",
        start.elapsed()
    );
    (hit, preorder)
}

#[test]
fn covered_page_cost_follows_the_open_sheet() {
    for rows in [10, 10_000] {
        let actual = work(rows, false);
        assert_eq!(actual, (4, 4));
        let seed = work(rows, true);
        assert_eq!(seed, (4 + rows as usize, 4 + rows as usize));
        assert!(seed.0 > 4 && seed.1 > 4, "the route-pruning law must refuse the seed");
    }
}

#[test]
fn a_single_caption_needs_no_pending_siblings() {
    let mut scene = Snapshot::default();
    for (id, children) in [
        (1, vec![2]),
        (2, vec![3]),
        (3, vec![]),
        (4, vec![1, 5, 6]),
        (5, vec![7]),
        (6, vec![]),
        (7, vec![]),
    ] {
        let node = Node { node: id, ..Node::default() };
        for &child in &children {
            scene.parents.insert(child, id);
        }
        scene.put_item(Item { node, children });
    }
    for flags in [0, flag::AUTHOREDINERT] {
        let node = Node { node: 8, flags, ..Node::default() };
        scene.put_item(Item { node, children: vec![] });
        for live in [true, false] {
            let walk = |root| {
                let mut ids = Vec::new();
                let mut slots = 0;
                scene.walk_preorder(root, live, &mut |n| slots = slots.max(n), &mut |item| {
                    ids.push(item.node.node);
                    item.node.node != 5
                });
                (ids, slots)
            };
            assert_eq!(walk(1), (vec![1, 2, 3], 0));
            assert_eq!(walk(4), (vec![4, 1, 2, 3, 5, 6], 0));
        }
    }
}

#[test]
fn scroll_clip_matches_nested_and_deep_window_frames() {
    let mut scene = Snapshot::default();
    scene.roots.push(1);
    let depth = 50u32;
    for id in 1..=depth {
        let children = if id < depth { vec![id + 1] } else { vec![] };
        scene.put_item(Item {
            node: Node { node: id, x: 2., y: 3., width: 500., height: 500., ..Node::default() },
            children,
        });
        if id > 1 {
            scene.parents.insert(id, id - 1);
        }
        if id % 10 == 0 && id < depth {
            scene.sides.clips.insert(
                id.into(),
                (ClipRect { node: id, x: 5., y: 4., width: 200., height: 150. }, String::new()),
            );
        }
    }
    // The innermost clip at 40 sets the origin. The outermost at 10
    // sets the right and bottom edges at 225 and 184.
    assert_eq!(scene.scroll_clip(depth), Some((85., 124., 140., 60.)));
    assert_eq!(scene.scroll_clip(1), None);
    // Missing intermediate item invalidates clip resolution just like window_frame.
    scene.items.remove(&5);
    assert_eq!(scene.scroll_clip(depth), None);
}

#[test]
fn paint_order_and_hit_handle_inline_and_spill_sibling_counts() {
    for count in [6u32, 16, 17, 24] {
        let mut scene = Snapshot::default();
        scene.roots.push(1);
        let children: Vec<u32> = (2..2 + count).collect();
        scene.put_item(Item {
            node: Node { node: 1, width: 100., height: 100., ..Node::default() },
            children: children.clone(),
        });
        for &id in &children {
            scene.parents.insert(id, 1);
            scene.put_item(Item {
                node: Node {
                    node: id,
                    flags: flag::PRESSABLE,
                    width: 100.,
                    height: 100.,
                    ..Node::default()
                },
                children: vec![],
            });
            let rank = if id == 3 { 10 } else { -(id as i64) };
            scene
                .sides
                .stacking
                .insert(id.into(), (PaintOrder::new(id, rank, 0, 0), String::new()));
        }
        assert_eq!(scene.hit(10., 10., &|_| (0., 0.)), Some(3));
        let order = scene.paint_order();
        assert_eq!(order.first().copied(), Some(1));
        assert_eq!(order.last().copied(), Some(3));
        assert_eq!(order.len(), (count + 1) as usize);
    }
}

#[test]
fn name_and_walk_handle_wide_fanout_and_single_or_multi_text() {
    let mut scene = Snapshot::default();
    scene.roots.push(1);
    let children: Vec<u32> = (2..=22).collect();
    scene.put_item(Item {
        node: Node { node: 1, kind: Kind::Button as u32, ..Node::default() },
        children: children.clone(),
    });
    for &id in &children {
        scene.parents.insert(id, 1);
        scene.put_item(Item {
            node: Node { node: id, kind: Kind::Text as u32, ..Node::default() },
            children: vec![],
        });
    }
    scene.sides.texts.insert(2, (Text::new(2), "Only".into()));
    assert_eq!(scene.name(1).as_deref(), Some("Only"));
    scene.sides.texts.insert(22, (Text::new(22), "Tail".into()));
    assert_eq!(scene.name(1).as_deref(), Some("Only Tail"));
    assert_eq!(scene.reading_order(), (1..=22).collect::<Vec<_>>());
}
