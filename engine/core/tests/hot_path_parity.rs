use std::collections::{BTreeMap, BTreeSet};

#[path = "../../../layout/api/tests/support/allocations.rs"]
mod allocations;

use exact_core::{
    keyed::{
        schedule::{schedule, Interval},
        tree::{Siblings, Subscriptions},
    },
    layout_seam::{Constraints, LayoutKind},
    scene_delta::StringProperty,
    scene_names::{navigation::Navigation, Names, NodeNumbers},
    window2d::{CellCoord, CellId, Window2D, Window2DDelta},
    CoreFault, CoreSession,
};

struct RefWindow2D {
    total_rows: u32,
    total_cols: u32,
    sticky_rows: u32,
    sticky_cols: u32,
    visible_rows: core::ops::Range<u32>,
    visible_cols: core::ops::Range<u32>,
    version: u64,
    next_id: u64,
    realized: BTreeMap<CellCoord, CellId>,
}

impl RefWindow2D {
    fn new(total_rows: u32, total_cols: u32, sticky_rows: u32, sticky_cols: u32) -> Self {
        Self {
            total_rows,
            total_cols,
            sticky_rows,
            sticky_cols,
            visible_rows: 0..0,
            visible_cols: 0..0,
            version: 0,
            next_id: 1,
            realized: BTreeMap::new(),
        }
    }

    fn scroll_step(
        &mut self,
        next_rows: core::ops::Range<u32>,
        next_cols: core::ops::Range<u32>,
    ) -> Result<Window2DDelta, CoreFault> {
        if next_rows.start > next_rows.end
            || next_rows.end > self.total_rows
            || next_cols.start > next_cols.end
            || next_cols.end > self.total_cols
        {
            return Err(CoreFault::OutOfBounds);
        }
        if next_rows == self.visible_rows && next_cols == self.visible_cols {
            return Ok(Window2DDelta {
                woke_engine: false,
                entered: Vec::new(),
                left: Vec::new(),
            });
        }
        let mut left = Vec::new();
        for (&coord, &id) in &self.realized {
            let row_active = coord.row < self.sticky_rows || next_rows.contains(&coord.row);
            let col_active = coord.col < self.sticky_cols || next_cols.contains(&coord.col);
            if !(row_active && col_active) {
                left.push((coord, id));
            }
        }
        for &(coord, _) in &left {
            self.realized.remove(&coord);
        }
        let mut entered = Vec::new();
        for row in (0..self.sticky_rows).chain(next_rows.start.max(self.sticky_rows)..next_rows.end)
        {
            for col in
                (0..self.sticky_cols).chain(next_cols.start.max(self.sticky_cols)..next_cols.end)
            {
                let coord = CellCoord { row, col };
                if !self.realized.contains_key(&coord) {
                    let id = CellId(self.next_id);
                    self.next_id += 1;
                    self.realized.insert(coord, id);
                    entered.push((coord, id));
                }
            }
        }
        self.visible_rows = next_rows;
        self.visible_cols = next_cols;
        self.version += 1;
        Ok(Window2DDelta {
            woke_engine: !entered.is_empty() || !left.is_empty(),
            entered,
            left,
        })
    }
}

#[test]
fn window2d_matches_btreemap_reference_across_bursts_shrinks_and_sticky_edges() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next_u32 = |bound: u32| -> u32 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((seed >> 33) as u32) % bound.max(1)
    };

    for (sr, sc) in [(0, 0), (1, 0), (0, 2), (2, 2), (3, 1)] {
        let mut actual = Window2D::new(120, 80, sr, sc).unwrap();
        let mut expected = RefWindow2D::new(120, 80, sr, sc);

        let scripted = [
            (0..0, 0..0),
            (0..1, 0..0),
            (0..sr.min(2), 0..sc.min(2)),
            (10..55, 5..40),
            (10..55, 5..40),
            (11..56, 5..40),
            (11..56, 6..41),
            (12..57, 7..42),
            (15..20, 10..14),
            (0..0, 0..0),
            (50..54, 30..34),
            (0..100, 0..70),
            (40..42, 20..22),
        ];

        for (r, c) in scripted {
            let da = actual.scroll_step(r.clone(), c.clone()).unwrap();
            let de = expected.scroll_step(r, c).unwrap();
            assert_eq!(da, de);
            assert_eq!(actual.realized_count(), expected.realized.len());
            assert_eq!(actual.version(), expected.version);
            assert_eq!(actual.visible_rows(), expected.visible_rows);
            assert_eq!(actual.visible_cols(), expected.visible_cols);
        }

        for _ in 0..160 {
            let r0 = next_u32(105);
            let rh = next_u32(16);
            let c0 = next_u32(65);
            let cw = next_u32(16);
            let r = r0..r0 + rh;
            let c = c0..c0 + cw;
            let da = actual.scroll_step(r.clone(), c.clone()).unwrap();
            let de = expected.scroll_step(r, c).unwrap();
            assert_eq!(da, de);
            assert_eq!(actual.realized_count(), expected.realized.len());
            for row in 0..120u32 {
                if row < sr + 2 || actual.visible_rows().contains(&row) || row == 119 {
                    for col in [0, 1, 2, c0, c0.saturating_sub(1), c0 + cw] {
                        if col < 80 {
                            let coord = CellCoord { row, col };
                            assert_eq!(
                                actual.cell_id(coord),
                                expected.realized.get(&coord).copied()
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn keyed_siblings_write_prefix_search_matches_linear_semantics() {
    let paths: Vec<String> = [
        "root/a", "root/a-b", "root/ab", "root/b", "root/c", "root/d",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let items: Vec<u32> = (0..paths.len() as u32).collect();

    let mut sib = Box::new(Siblings::<u32>::default());
    sib.occurrences(&paths, &items, |a, b| a == b);
    let mut reads = BTreeSet::new();
    for (i, path) in paths.iter().enumerate() {
        assert!(sib
            .begin(i, path, &mut reads, (i, i * 8, 0), 10_000, false, |_| true)
            .is_none());
        if i == 3 {
            reads.insert(9);
        }
        sib.finish(i, &mut reads, (i + 1, (i + 1) * 8, 0), i == 3);
    }
    let subs = Subscriptions::new(reads, Some(sib));

    // Neighbors sort before each delimiter and after the last possible match.
    let mut writes: BTreeMap<String, BTreeMap<u32, u32>> = BTreeMap::new();
    for key in [
        "root/a-b",
        "root/a/child",
        "root/c000",
        "root/c:local",
        "root/d-extra",
        "root/d0",
        "root/dz",
    ] {
        writes.insert(key.into(), BTreeMap::from([(0, 1)]));
    }
    let changed = BTreeSet::from([9usize]);
    let mut cand = subs.candidate(&changed, &writes);
    cand.occurrences(&paths, &items, |a, b| a == b);
    assert!(cand.guard_reads(3).is_some());
    assert!(cand.guard_reads(0).is_none());

    let mut r = BTreeSet::new();
    let mut reused = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        let hit = cand
            .begin(i, path, &mut r, (i, i * 8, 0), 10_000, false, |_| true)
            .is_some();
        reused.push(hit);
        if !hit {
            cand.finish(i, &mut r, (i + 1, (i + 1) * 8, 0), false);
        }
    }
    assert_eq!(reused, vec![false, false, true, false, false, true]);
}

#[test]
fn keyed_schedule_matches_btreemap_reference_across_wide_and_nested_trees() {
    fn ref_schedule<I: Copy + Ord>(
        nodes: impl Iterator<Item = (I, Option<I>, u32)>,
        span: Option<Interval<I>>,
    ) -> (Vec<I>, Option<(I, usize)>) {
        let mut children = BTreeMap::<Option<I>, Vec<(u32, Option<I>)>>::new();
        for (id, parent, order) in nodes {
            if !span.is_some_and(|s| s.contains(parent, order)) {
                children.entry(parent).or_default().push((order, Some(id)));
            }
        }
        if let Some(s) = span {
            children
                .entry(Some(s.parent))
                .or_default()
                .push((s.first, None));
        }
        for siblings in children.values_mut() {
            siblings.sort_by(|a, b| b.cmp(a));
        }
        let mut pending = children.remove(&None).unwrap_or_default();
        let mut order = Vec::new();
        let mut marker = None;
        while let Some((_, site)) = pending.pop() {
            if let Some(id) = site {
                order.push(id);
                pending.extend(children.remove(&Some(id)).into_iter().flatten());
            } else {
                marker = span.map(|s| (s.parent, order.len()));
            }
        }
        (order, marker)
    }

    let mut nodes: Vec<(u32, Option<u32>, u32)> = vec![(0, None, 0)];
    // Wide parent (> 16 children) with duplicate orders + nested subtrees.
    for i in 0..40u32 {
        let id = 1 + i;
        nodes.push((id, Some(0), (i * 11) % 7));
        for j in 0..3u32 {
            nodes.push((100 + i * 3 + j, Some(id), 2 - j));
        }
    }
    for span in [
        None,
        Interval::new([(Some(0), 2), (Some(0), 4)].into_iter()),
        Interval::new(core::iter::once((Some(5), 1))),
    ] {
        assert_eq!(
            schedule(nodes.iter().copied(), span),
            ref_schedule(nodes.iter().copied(), span)
        );
    }
    assert_eq!(
        schedule(core::iter::empty::<(u32, Option<u32>, u32)>(), None),
        (Vec::new(), None)
    );
}

#[test]
fn a_missing_slot_leaves_the_directory_shared() {
    let mut dir = exact_core::Directory::default();
    dir.put(1, 1);
    dir.put(256, 2);
    let copy = dir.clone();
    let (missing, count, _, _) = allocations::measure(|| dir.get_mut(2));
    assert!(missing.is_none());
    assert_eq!(count, 0);
    assert!(dir.shares_leaf(&copy, 1));
}

#[test]
fn staging_again_reuses_the_local_address() {
    use exact_core::keyed::instances::{Context, Instances, LocalWrites};
    let mut instances = Instances::default();
    let mut writes = LocalWrites::new();
    let context = instances
        .enter(
            &Instances::default(),
            &writes,
            &Context::default(),
            "/item".into(),
            None,
            0,
            || Ok::<_, ()>(BTreeMap::from([(4, 1), (6, 2)])),
        )
        .unwrap();
    context.stage(&mut writes, 4, 2, i32::eq).unwrap();
    let (result, count, _, _) = allocations::measure(|| context.stage(&mut writes, 4, 3, i32::eq));
    result.unwrap();
    assert_eq!(count, 0);
    writes.get_mut("/item").unwrap().extend([(1, 5), (7, 8)]);
    let next = Instances::default()
        .enter(
            &instances,
            &writes,
            &Context::default(),
            "/item".into(),
            None,
            0,
            || Err("reinitialized a retained frame"),
        )
        .unwrap();
    for (id, value) in [(1, 5), (4, 3), (6, 2), (7, 8)] {
        assert_eq!(*next.render_slot(id).unwrap(), value);
    }
    assert_eq!(*context.render_slot(4).unwrap(), 1);
}

#[test]
fn scene_names_walk_rename_and_navigation_preserve_exact_semantics() {
    let mut session = CoreSession::new(7);
    session.set_layout_driver(Some(exact_core_layout::driver_block_without_inline()));
    let space = Constraints::new(320 * 64, 640 * 64);
    let (root, routes) = session
        .turn(|t| {
            let root = t.layout_node("", None, LayoutKind::Container, space, Default::default())?;
            t.set_string_property(root, StringProperty::NavigationBack, "back")?;
            let mut routes = Vec::new();
            for i in 0..20u32 {
                let page = t.layout_node(
                    "",
                    Some(root),
                    LayoutKind::Container,
                    space,
                    Default::default(),
                )?;
                t.set_string_property(page, StringProperty::NavigationKey, &format!("{}", i + 10))?;
                t.set_string_property(page, StringProperty::NavigationBar, "transparent")?;
                t.set_string_property(page, StringProperty::NavigationScroll, &format!("sc-{i}"))?;
                let scroller = t.layout_node(
                    "body",
                    Some(page),
                    LayoutKind::Text,
                    space,
                    Default::default(),
                )?;
                t.set_string_property(scroller, StringProperty::Id, &format!("sc-{i}"))?;
                routes.push((page, scroller));
            }
            Ok((root, routes))
        })
        .unwrap();

    let reader = session.reader();
    let mut numbers = NodeNumbers::default();
    let mut nav = Navigation::default();
    let mut rows = Vec::new();
    for row in numbers.walk(&reader, &[root], true) {
        let host = row.unwrap();
        let scrolls = host.row.properties.string(StringProperty::Id).is_some();
        nav.visit(&host, 1, scrolls).unwrap();
        if rows.len() == 32 {
            nav.resolve_incremental().unwrap();
            assert_eq!(nav.routes().last().unwrap().scroll, host.node);
        }
        rows.push(host);
    }
    let root_num = rows[0].node;
    let reads = session.counters().reader_row_reads;
    let target = numbers.target(&reader, rows[2].node, rows[2].generation);
    assert_eq!(target, Some(routes[0].1));
    if cfg!(debug_assertions) {
        assert_eq!(session.counters().reader_row_reads - reads, 1);
    }
    for host in &rows[1..] {
        assert_eq!(host.outlet, Some(root_num));
    }
    nav.resolve_incremental().unwrap();
    let inc_scrolls: Vec<(u32, Option<u64>, u32, u32)> = nav
        .routes()
        .map(|r| (r.node, r.key, r.mode, r.scroll))
        .collect();
    assert_eq!(inc_scrolls.len(), 20);
    for (i, &(_, key, mode, scroll)) in inc_scrolls.iter().enumerate() {
        assert_eq!(key, Some(i as u64 + 10));
        assert_eq!(mode, 2);
        assert_eq!(scroll, rows[2 * i + 2].node);
    }

    // Re-upsert a row and verify resolve_incremental still finds its target.
    nav.upsert(&rows[1], 1, false).unwrap();
    nav.resolve_incremental().unwrap();
    let route = nav
        .routes()
        .find(|route| route.node == rows[1].node)
        .unwrap();
    assert_eq!(route.scroll, rows[2].node);

    // Duplicate names share storage and keep mount order in Names::find.
    let mut names = Names::default();
    for &(page, _) in &routes {
        names.show(page, true).unwrap();
        names.rename(page, Some("shared".into())).unwrap();
    }
    let first = names.role(routes[0].0).unwrap().1.unwrap();
    let second = names.role(routes[1].0).unwrap().1.unwrap();
    assert!(std::ptr::eq(first, second));
    assert_eq!(names.find("shared"), Some(routes[0].0));
    names.rename(routes[0].0, None).unwrap();
    assert_eq!(names.find("shared"), Some(routes[1].0));
}
