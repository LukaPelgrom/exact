use super::*;

#[test]
fn growing_the_visited_set_preserves_earlier_arms() {
    for count in [0, 130] {
        let mut seen = Vec::new();
        let arms = [1, 64, 129, 63];
        for id in arms {
            assert!(mark_visited(&mut seen, count, id));
        }
        for id in arms {
            assert!(!mark_visited(&mut seen, count, id));
        }
    }
}

#[test]
fn equal_orders_keep_table_then_row_order_inside_the_interval() {
    let root = Place {
        arm: None,
        parent: None,
        order: 0,
    };
    let child = Place {
        parent: Some(0),
        order: 2,
        ..root
    };
    let sibling = Place { order: 3, ..child };
    let span = Interval::new(core::iter::once((child.parent, child.order))).unwrap();
    let tree = Topology::with_uses(
        span,
        &[root, child, sibling, child],
        &[child, child],
        &[sibling, child],
        &[child],
        &[true, false],
    )
    .unwrap();
    let unpacked: Vec<Site> = tree
        .children(tree.root)
        .iter()
        .map(|s| s.unpack())
        .collect();
    assert!(matches!(
        unpacked.as_slice(),
        [
            Site::Branch(1),
            Site::Use(1),
            Site::Slot(0),
            Site::Node(1),
            Site::Node(3)
        ]
    ));
    assert!(tree.children(Group::Node(1)).is_empty());
}
