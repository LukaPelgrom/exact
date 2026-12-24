use super::*;

/// A leaf on a page of its own, which a table keyed by scene key indexes sparsely.
fn fragment(arena: &FragmentArena, index: u32, children: &[FragmentId]) -> FragmentId {
    arena.insert(Fragment {
        node: NodeKey {
            index: index * 256,
            generation: 1,
        },
        children: children
            .iter()
            .map(|&fragment| PlacedChild {
                fragment,
                offset: LayoutPoint::default(),
            })
            .collect(),
        ..Default::default()
    })
}

#[test]
fn a_one_row_shift_leaves_only_two_pending_edges() {
    let arena = FragmentArena::default();
    let mut ids: Vec<_> = (1..=1024).map(|i| fragment(&arena, i, &[])).collect();
    let old = fragment(&arena, 0, &ids);
    ids.rotate_left(1);
    let new = fragment(&arena, 0, &ids);
    let mut job = ReceiptDiffJob::new(&arena, Some(old), new);
    assert!(job.step(&mut Budget::new(1)).is_none());
    assert_eq!(job.unmatched.len(), 2);
    assert_eq!(job.unmatched.by_id.capacity(), 0);
    let receipt = job.step(&mut Budget::new(32)).unwrap();
    let mut scene = fresh_walk(&arena, old);
    apply_receipt(&mut scene, &receipt).unwrap();
    assert_eq!(scene, fresh_walk(&arena, new));
}

#[test]
fn a_rotated_window_matches_sparse_keys_across_the_page_threshold() {
    for count in [32, 34] {
        let arena = FragmentArena::default();
        let mut ids: Vec<_> = (1..=count).map(|i| fragment(&arena, i, &[])).collect();
        let half = ids.len() / 2;
        let old = fragment(&arena, 0, &ids);
        ids.rotate_left(half);
        let new = fragment(&arena, 0, &ids);
        let mut job = ReceiptDiffJob::new(&arena, Some(old), new);
        {
            let store = arena.store.borrow();
            for _ in 0..half {
                job.step_diff_batch(&store, &mut None, false, 1);
            }
        }
        assert_eq!(job.unmatched.len(), ids.len());
        assert_eq!(job.unmatched.directory_chunks() == 0, count == 32);
        let receipt = loop {
            if let Some(receipt) = job.step(&mut Budget::new(1)) {
                break receipt;
            }
        };
        assert_eq!(receipt.ops.len(), ids.len());
        let mut scene = fresh_walk(&arena, old);
        apply_receipt(&mut scene, &receipt).unwrap();
        assert_eq!(scene, fresh_walk(&arena, new));
    }
}

#[test]
fn neighboring_edges_share_one_page_at_the_first_growth() {
    let arena = FragmentArena::default();
    let mut table = Unmatched::default();
    for index in 0..5 {
        let id = arena.insert(Fragment {
            node: NodeKey {
                index,
                generation: 1,
            },
            ..Default::default()
        });
        let visit = Visit {
            id,
            place: Placement::default(),
        };
        table.insert(arena.with(id, key), Edge { visit, old: true });
    }
    assert_eq!(table.take_page_changes(), 1);
    table.retire(&arena);
}

#[test]
fn matching_requires_the_full_key_and_ignores_stale_heap_entries() {
    let arena = FragmentArena::default();
    let id = fragment(&arena, 1, &[]);
    let stale = fragment(&arena, 2, &[]);
    let visit = Visit {
        id,
        place: Placement::default(),
    };
    let node = NodeKey {
        index: 7,
        generation: 1,
    };
    let other = NodeKey {
        generation: 2,
        ..node
    };
    let mut table = Unmatched::default();
    for i in 0..=Unmatched::LIMIT as u32 {
        table.insert((node, i), Edge { visit, old: true });
        assert!(table.take((other, i), None).is_none());
        assert!(table.take((node, i + 1), None).is_none());
        assert!(table.take((node, i), Some(stale)).is_none());
    }
    for i in 0..=Unmatched::LIMIT as u32 {
        let pair = table.take((node, i), Some(id)).unwrap();
        assert_eq!(pair.old.unwrap().id, id);
        assert!(pair.new.is_none());
    }
    table.retire(&arena);
}

#[test]
fn a_diff_yields_while_indexing_many_sparse_edges() {
    let arena = FragmentArena::default();
    let ids: Vec<_> = (1..=256).map(|i| fragment(&arena, i, &[])).collect();
    let old = fragment(&arena, 0, &ids[..128]);
    let new = fragment(&arena, 0, &ids[128..]);
    let mut job = ReceiptDiffJob::new(&arena, Some(old), new);
    assert!(job.step(&mut Budget::new(1)).is_none());
    assert_eq!(job.unmatched.len(), 2 * 256usize.div_ceil(7));
    let mut scene = fresh_walk(&arena, old);
    loop {
        if let Some(receipt) = job.step(&mut Budget::new(1)) {
            apply_receipt(&mut scene, &receipt).unwrap();
            break;
        }
    }
    assert_eq!(scene, fresh_walk(&arena, new));
}

#[test]
fn a_stationary_parent_still_compares_live_descendants() {
    let arena = FragmentArena::default();
    let leaf = fragment(&arena, 3, &[]);
    let group = fragment(&arena, 2, &[leaf]);
    let root = fragment(&arena, 1, &[group]);
    let node = arena.with(leaf, |f| f.node);
    let replacement = arena.insert(Fragment {
        node,
        size: LayoutSize {
            width: LayoutUnit::from_raw(17),
            ..Default::default()
        },
        ..Default::default()
    });
    let mut live = PatchedLive::default();
    live.insert(node, (replacement, Vec::new()));
    let mut above = Pages::default();
    for id in [root, group] {
        above.insert(arena.with(id, |f| f.node), 1);
    }
    let mut consumed = Vec::new();
    let mut diff = ReceiptDiffJob::new(&arena, Some(root), root);
    let mut patches = Some(DiffOverrides {
        live: &live,
        above: &above,
        consumed: &mut consumed,
    });
    let receipt = diff
        .step_patched(&mut Budget::new(1), &mut patches)
        .unwrap();
    assert_eq!(consumed, [node]);
    let mut scene = fresh_walk(&arena, root);
    scene.records.get_mut(&(node, 0)).unwrap().geometry =
        arena.with(replacement, |f| Geometry::from(f));
    apply_receipt(&mut scene, &receipt).unwrap();
    assert_eq!(scene, fresh_walk(&arena, root));
}

#[test]
fn a_finished_diff_hands_its_unmatched_directory_to_the_arena() {
    for leaves in [2_048, 16_384] {
        let arena = FragmentArena::default();
        let ids: Vec<_> = (2..2 + leaves).map(|i| fragment(&arena, i, &[])).collect();
        let old = fragment(&arena, 0, &[fragment(&arena, leaves + 2, &ids)]);
        let new = fragment(&arena, 0, &[fragment(&arena, leaves + 3, &ids)]);

        let mut job = ReceiptDiffJob::new(&arena, Some(old), new);
        let mut most = 0;
        let receipt = loop {
            let receipt = job.step(&mut Budget::new(1));
            most = most.max(job.unmatched.len());
            if let Some(receipt) = receipt {
                break receipt;
            }
        };
        assert_eq!(receipt.ops.len(), 2 + leaves as usize);
        assert!(most > 1_024, "{most} unmatched entries at once");
        assert_eq!(job.unmatched.directory_chunks(), 0);
        let mut queue = arena.release_queue();
        while !queue.is_empty() {
            assert_eq!(queue.drain(1), 1);
        }
        drop(job);
        assert!(queue.is_empty());

        let mut aborted = ReceiptDiffJob::new(&arena, Some(old), new);
        while aborted.unmatched.len() < most {
            assert!(aborted.step(&mut Budget::new(1)).is_none());
        }
        let live = aborted.unmatched.len();
        let chunks = (2 * live - 1).div_ceil(256);
        drop(aborted);
        let mut steps = 0;
        while !queue.is_empty() {
            assert_eq!(queue.drain(1), 1);
            steps += 1;
        }
        assert!(steps >= chunks, "{steps} release steps for {chunks} chunks");
        println!("{leaves} leaves: {live} live at drop, {steps} release steps");
    }
}

/// The first charge finds what the job it saves would, and leaves the rest to one, whatever
/// a charge admits: lists longer than one, chains deeper, and boxes without a partner.
#[test]
fn the_first_charge_compares_as_a_job_does() {
    let arena = FragmentArena::default();
    let placed = |index: u32, width: i32, children: &[(FragmentId, i32)]| {
        arena.insert(Fragment {
            node: NodeKey {
                index,
                generation: 1,
            },
            size: LayoutSize {
                width: LayoutUnit::from_raw(width),
                ..Default::default()
            },
            children: children
                .iter()
                .map(|&(fragment, x)| PlacedChild {
                    fragment,
                    offset: LayoutPoint {
                        x: LayoutUnit::from_raw(x),
                        ..Default::default()
                    },
                })
                .collect(),
            ..Default::default()
        })
    };
    let leaves: Vec<_> = (0..600).map(|i| placed(1000 + i, 1, &[])).collect();
    let list = |range: core::ops::Range<usize>, x| -> Vec<_> {
        leaves[range].iter().map(|&leaf| (leaf, x)).collect()
    };
    let row = |children: &[_]| placed(0, 9, &[(placed(1, 9, children), 0), (leaves[599], 0)]);
    let chain = |width| {
        (1..400)
            .rev()
            .fold(placed(0, width, &[]), |f, i| placed(i, 9, &[(f, 0)]))
    };
    let mut swapped = list(0..40, 0);
    swapped.swap(3, 30);
    for (old, new) in [
        (row(&list(0..200, 0)), row(&list(0..200, 1))),
        (row(&list(0..500, 0)), row(&list(0..500, 1))),
        (row(&list(0..40, 0)), row(&swapped)),
        (row(&list(0..40, 0)), row(&list(1..40, 0))),
        (row(&list(0..40, 0)), row(&list(0..590, 0))),
        (row(&list(0..590, 0)), row(&[])),
        (chain(1), chain(2)),
    ] {
        for units in [1, 64, u32::MAX] {
            let finish = |mut job: ReceiptDiffJob| loop {
                if let Some(receipt) = job.step(&mut Budget::new(units)) {
                    break receipt;
                }
            };
            let whole = finish(ReceiptDiffJob::new(&arena, Some(old), new));
            let budget = &mut Budget::new(units);
            let begun = ReceiptDiffJob::begin(&arena, Some(old), new, false, &mut None, budget);
            assert_eq!(budget.spent, 1);
            assert_eq!(begun.unwrap_or_else(|job| finish(*job)), whole);
            let mut scene = fresh_walk(&arena, old);
            apply_receipt(&mut scene, &whole).unwrap();
            assert_eq!(scene, fresh_walk(&arena, new));
        }
    }
}

/// A charge ends after 256 boxes in short lists too, where the last box it admits has more
/// below it. Every box differs, so that each one visited writes an operation.
#[test]
fn a_charge_ends_at_its_limit_inside_short_lists() {
    let arena = FragmentArena::default();
    let tree = |kids: usize, count: usize, width: i32| {
        let mut ids: Vec<Option<FragmentId>> = vec![None; count];
        for i in (0..count).rev() {
            let below = kids * i + 1..(kids * i + 1 + kids).min(count);
            let place = |id: &Option<FragmentId>| PlacedChild {
                fragment: id.unwrap(),
                offset: LayoutPoint::default(),
            };
            let children = ids.get(below).unwrap_or(&[]).iter().map(place).collect();
            ids[i] = Some(arena.insert(Fragment {
                node: NodeKey {
                    index: i as u32,
                    generation: 1,
                },
                size: LayoutSize {
                    width: LayoutUnit::from_raw(width),
                    ..Default::default()
                },
                children,
                ..Default::default()
            }));
        }
        ids[0].unwrap()
    };
    for (kids, count) in [(1, 1000), (2, 1000), (3, 1000), (4, 1365)] {
        let (old, new) = (tree(kids, count, 1), tree(kids, count, 2));
        let budget = &mut Budget::new(1);
        let begun = ReceiptDiffJob::begin(&arena, Some(old), new, false, &mut None, budget);
        let mut job = begun
            .err()
            .expect("the first charge compared the whole tree");
        let written = |job: &ReceiptDiffJob| {
            let ops = &job.ops;
            let held: usize = ops.chunks.iter().map(Vec::len).sum();
            held + ops.tail.len() + ops.collected.len()
        };
        let mut before = written(&job);
        assert_eq!(before, 257, "the root and 256 below it, {kids} in a list");
        let receipt = loop {
            if let Some(receipt) = job.step(&mut Budget::new(1)) {
                break receipt;
            }
            let now = written(&job);
            assert!(now - before <= 256, "{} visits", now - before);
            before = now;
        };
        assert_eq!((before, receipt.ops.len()), (count, count));
    }
}
