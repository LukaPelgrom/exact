use exact_scene::{
    flag, ClipRect, Entry, Item, Kind, Label, Node, PaintOrder, Presentation, Producer, Side,
    Sides, Slop, Snapshot, Tables, Text,
};

fn reference_ordered_children(snap: &Snapshot, node: u32) -> Vec<u32> {
    let mut children = snap.item(node).unwrap().children.clone();
    children.sort_by_key(|&c| snap.row::<PaintOrder>(c).map_or(0, |(r, _)| r.rank));
    children
}

fn reference_paint_order(snap: &Snapshot) -> Vec<u32> {
    let mut out = Vec::new();
    let mut stack: Vec<u32> = snap.roots().iter().rev().copied().collect();
    while let Some(n) = stack.pop() {
        out.push(n);
        stack.extend(reference_ordered_children(snap, n).into_iter().rev());
    }
    out
}

fn reference_hit_in(
    snap: &Snapshot,
    id: u32,
    origin: (f32, f32),
    at: (f32, f32),
    offset: &dyn Fn(u32) -> (f32, f32),
) -> Option<u32> {
    let item = snap.item(id)?;
    if snap.navigation_covered(id) {
        return None;
    }
    let n = &item.node;
    let ox = origin.0 + n.x;
    let oy = origin.1 + n.y;
    let within =
        |x: f32, y: f32, w: f32, h: f32| at.0 >= x && at.0 < x + w && at.1 >= y && at.1 < y + h;
    let clip_ok =
        snap.row::<ClipRect>(id).is_none_or(|(c, _)| within(ox + c.x, oy + c.y, c.width, c.height));
    if clip_ok {
        let (sx, sy) = if n.flags & flag::SCROLLS != 0 { offset(id) } else { (0., 0.) };
        for c in reference_ordered_children(snap, id).into_iter().rev() {
            if let Some(hit) = reference_hit_in(snap, c, (ox - sx, oy - sy), at, offset) {
                return Some(hit);
            }
        }
    }
    let s = snap.row::<Slop>(id).map_or(Slop::default(), |(s, _)| *s);
    let takes = n.flags & (flag::PRESSABLE | flag::EDITABLE) != 0 && n.flags & flag::DISABLED == 0;
    let (w, h) = (n.width + s.left + s.right, n.height + s.top + s.bottom);
    (takes && within(ox - s.left, oy - s.top, w, h) && !snap.inert(id)).then_some(id)
}

fn reference_hit(
    snap: &Snapshot,
    x: f32,
    y: f32,
    offset: &dyn Fn(u32) -> (f32, f32),
) -> Option<u32> {
    snap.roots().iter().rev().find_map(|&r| reference_hit_in(snap, r, (0., 0.), (x, y), offset))
}

fn build_snapshot(tables: Tables) -> Snapshot {
    let mut producer = Producer::new(1, 1).unwrap();
    let rev = producer.walked(tables).unwrap().unwrap();
    let mut snap = Snapshot::default();
    snap.apply(&rev).unwrap();
    snap
}

#[test]
fn paint_order_and_hit_match_reference_with_plain_sorted_tied_and_unsorted_ranks() {
    let mut sides = Sides::default();
    // Root 1 -> [2 (scroll container), 3 (overlay root)]
    // 2 -> [10, 11, 12, 13] with out-of-order & tied PaintOrder ranks:
    //   10: rank 5, 11: rank -2, 12: rank 5 (tie with 10 -> must stay after 10), 13: default 0
    //   Expected paint order among 2's children: [11 (-2), 13 (0), 10 (5), 12 (5)]
    //   Expected hit priority (topmost first): 12, 10, 13, 11
    // 3 -> [20, 21] already sorted ranks (0, 2)
    // An inert second root covers the same area.
    let items = vec![
        Item {
            node: Node::new(1, 1, Kind::Box as u32, 0, 0., 0., 200., 200.),
            children: vec![2, 3],
        },
        Item {
            node: Node::new(2, 1, Kind::Box as u32, flag::SCROLLS, 10., 10., 120., 120.),
            children: vec![10, 11, 12, 13],
        },
        Item {
            node: Node::new(10, 1, Kind::Button as u32, flag::PRESSABLE, 10., 10., 50., 50.),
            children: vec![],
        },
        Item {
            node: Node::new(11, 1, Kind::Button as u32, flag::PRESSABLE, 10., 10., 80., 80.),
            children: vec![],
        },
        Item {
            node: Node::new(12, 1, Kind::Button as u32, flag::PRESSABLE, 20., 20., 40., 40.),
            children: vec![],
        },
        Item {
            node: Node::new(13, 1, Kind::Button as u32, flag::PRESSABLE, 10., 10., 65., 65.),
            children: vec![],
        },
        Item {
            node: Node::new(3, 1, Kind::Box as u32, 0, 100., 0., 100., 100.),
            children: vec![20, 21],
        },
        Item {
            node: Node::new(20, 1, Kind::Button as u32, flag::PRESSABLE, 0., 0., 60., 60.),
            children: vec![],
        },
        Item {
            node: Node::new(
                21,
                1,
                Kind::Button as u32,
                flag::PRESSABLE | flag::SCROLLS,
                30.,
                30.,
                40.,
                40.,
            ),
            children: vec![],
        },
        Item {
            node: Node::new(4, 1, Kind::Box as u32, flag::AUTHOREDINERT, 0., 0., 200., 200.),
            children: vec![30],
        },
        Item {
            node: Node::new(30, 1, Kind::Button as u32, flag::PRESSABLE, 0., 0., 200., 200.),
            children: vec![],
        },
    ];
    <PaintOrder as Side>::of_mut(&mut sides)
        .insert(10, (PaintOrder::new(10, 5, 0, 0), String::new()));
    <PaintOrder as Side>::of_mut(&mut sides)
        .insert(11, (PaintOrder::new(11, -2, 0, 0), String::new()));
    <PaintOrder as Side>::of_mut(&mut sides)
        .insert(12, (PaintOrder::new(12, 5, 0, 0), String::new()));
    <PaintOrder as Side>::of_mut(&mut sides)
        .insert(21, (PaintOrder::new(21, 2, 0, 0), String::new()));
    sides.slops.insert(10, (Slop::new(10, 6., 6., 6., 6.), String::new()));
    sides.clips.insert(2, (ClipRect::new(2, 0., 0., 110., 110.), String::new()));
    sides.texts.insert(10, (Text::new(10), "A".into()));
    sides.labels.insert(12, (Label::new(12), "Top".into()));

    let tables = Tables { roots: vec![1, 4], items: items.clone(), sides };
    let snap = build_snapshot(tables.clone());

    assert_eq!(snap.paint_order(), reference_paint_order(&snap));
    assert_eq!(snap.paint_order(), vec![1, 2, 11, 13, 10, 12, 3, 20, 21, 4, 30]);
    assert_eq!(snap.tables(), tables);
    assert_eq!(snap.all_reading_order(), vec![1, 2, 10, 11, 12, 13, 3, 20, 21, 4, 30]);
    assert_eq!(snap.reading_order(), vec![1, 2, 10, 11, 12, 13, 3, 20, 21]);

    let offsets = |id: u32| if id == 2 { (5.0, 5.0) } else { (0.0, 0.0) };
    for y in (0..200).step_by(5) {
        for x in (0..200).step_by(5) {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            assert_eq!(
                snap.hit(fx, fy, &offsets),
                reference_hit(&snap, fx, fy, &offsets),
                "hit mismatch at ({fx}, {fy})"
            );
        }
    }

    // The sheet covers the first subtree even without paint ranks.
    let mut plain_sides = Sides::default();
    plain_sides.entries.insert(1, (Entry::new(1, 2, 1, 0, 0, 1, 0, 0), "/".into()));
    plain_sides
        .entries
        .insert(2, (Entry::new(2, 3, 1, 1, Presentation::Sheet as u32, 1, 0, 0), "/sheet".into()));
    let plain_tables = Tables { roots: vec![1], items: items[..9].to_vec(), sides: plain_sides };
    let plain_snap = build_snapshot(plain_tables.clone());
    assert_eq!(plain_snap.paint_order(), reference_paint_order(&plain_snap));
    assert_eq!(plain_snap.tables(), plain_tables);
    assert_eq!(plain_snap.reading_order(), vec![1, 3, 20, 21]);
    let mut visits = 0usize;
    let visited = plain_snap.reading_order_visiting(|| visits += 1);
    assert_eq!(visited, vec![1, 3, 20, 21]);
    assert_eq!(visits, 5);
    assert_eq!(plain_snap.hit(140., 40., &|_| panic!("a leaf has no content to offset")), Some(21));
    let zero_offset = |_: u32| (0., 0.);
    for y in (0..200).step_by(10) {
        for x in (0..200).step_by(10) {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            assert_eq!(
                plain_snap.hit(fx, fy, &zero_offset),
                reference_hit(&plain_snap, fx, fy, &zero_offset),
                "plain hit mismatch at ({fx}, {fy})"
            );
        }
    }
}
