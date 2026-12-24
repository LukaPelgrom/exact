#![cfg(test)]
use super::*;

#[test]
fn insertion_owns_the_fields_of_both_recycled_and_appended_boxes() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, BoxStyle::default());
    let old = tree.insert(Some(root), BoxStyle::default());
    let mut job = LayoutReleases::default().into_job(
        1,
        1,
        tree,
        SolverRegistry::new(|_, _| unreachable!("rollback needs no solver")),
    );
    let original = job.state_text();
    job.begin_txn();
    job.txn_remove_begin(old);
    while !job.txn_remove_step() {}
    let reused = job.txn_insert(Some(root), BoxStyle::default());
    let fresh = job.txn_insert(Some(root), BoxStyle::default());
    assert_eq!(reused.index, old.index);
    assert_ne!(reused, old);
    let before = job.state.txn.undo.len();
    for key in [reused, fresh] {
        let mut style = BoxStyle::default();
        style.size[0] = LengthValue::Percent(0.5);
        job.txn_set_style(key, style);
        let mut ts = job.tree().text_style(key).clone();
        ts.font.size = 24.;
        job.txn_set_text_style(key, ts);
        job.txn_set_paragraph_limit(key, core::num::NonZeroU32::new(2));
        job.txn_set_text(key, "new".into());
        job.txn_set_leaf(
            key,
            Some(alloc::rc::Rc::new(LeafMetrics::fixed(
                [Default::default(); 2],
            ))),
        );
    }
    let extra = job.state.txn.undo.len() - before;
    job.txn_set_text(root, "changed".into());
    assert_eq!(job.state.txn.undo.len(), before + extra + 1);
    // Undo must detach the replacement with its final dependencies, then
    // restore the original generation, even after another reuse in this turn.
    job.txn_remove_begin(reused);
    while !job.txn_remove_step() {}
    let replacement = job.txn_insert(Some(root), BoxStyle::default());
    assert_eq!(replacement.index, old.index);
    assert_ne!(replacement, reused);
    job.txn_set_text(replacement, "last".into());
    while job.rollback_txn(&mut Budget::new(1)).is_none() {}
    assert_eq!(job.state_text(), original);
    assert_eq!(extra, 0, "field records for the two insertions");
}

#[test]
fn rollback_restoring_wide_parents_renumbers_only_one_per_charge() {
    for size in [128, 1_024] {
        let mut tree = SimpleTree::default();
        let parents = [(); 2].map(|()| tree.insert(None, BoxStyle::default()));
        let children = parents.map(|parent| {
            (0..size)
                .map(|_| tree.insert(Some(parent), BoxStyle::default()))
                .collect::<Vec<_>>()
        });
        let mut job = LayoutReleases::default().into_job(
            1,
            1,
            tree,
            SolverRegistry::new(|_, _| unreachable!("rollback needs no solver")),
        );
        job.begin_txn();
        for group in &children {
            job.txn_remove_begin(group[0]);
            assert!(job.txn_remove_step());
        }
        let start = std::time::Instant::now();
        let mut restored = 0;
        let mut most = 0;
        loop {
            let before = job.tree.ordinal_writes;
            let result = job.rollback_txn(&mut Budget::new(1));
            let complete = parents
                .iter()
                .filter(|&&parent| job.tree.children(parent).len() == size)
                .count();
            let writes = job.tree.ordinal_writes - before;
            most = most.max(writes);
            assert!(
                complete - restored <= 1,
                "restored {complete} groups in one charge"
            );
            assert!(
                writes <= 128 + size / 64,
                "{writes} ordinal writes in one charge"
            );
            restored = complete;
            if result.is_some() {
                break;
            }
        }
        assert_eq!(restored, parents.len());
        for (parent, group) in parents.into_iter().zip(children) {
            assert_eq!(job.tree.children(parent), group);
            for (i, child) in group.into_iter().enumerate() {
                assert_eq!(job.tree.child_index(child), Some(i));
            }
        }
        println!(
            "{size} children: at most {most} ordinal writes in one charge in {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn wide_undo_waits_after_finishing_an_ancestor_walk() {
    let mut tree = SimpleTree::default();
    let parent = tree.insert(None, BoxStyle::default());
    let child = tree.insert(Some(parent), BoxStyle::default());
    for _ in 1..65_536 {
        tree.insert(Some(parent), BoxStyle::default());
    }
    let mut tip = tree.insert(None, BoxStyle::default());
    for _ in 1..=64 {
        tip = tree.insert(Some(tip), BoxStyle::default());
    }
    let leaf = tree.insert(Some(tip), BoxStyle::default());
    let mut job = LayoutReleases::default().into_job(
        1,
        1,
        tree,
        SolverRegistry::new(|_, _| unreachable!("rollback needs no solver")),
    );
    job.begin_txn();
    job.txn_reparent(child, parent, 65_535);
    job.txn_set_style(
        leaf,
        BoxStyle {
            writing: Writing {
                mode: WritingMode::SidewaysRl,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let mut separated = false;
    while {
        let before = job.tree.vertical_visits;
        let result = job.rollback_txn(&mut Budget::new(1));
        if job.tree.vertical_visits != before {
            assert_eq!(job.tree.children(parent)[65_535], child);
            separated = true;
        }
        result.is_none()
    } {}
    assert!(separated, "the refusal repair did not visit its ancestor");
    assert_eq!(job.tree.children(parent)[0], child);
}

#[test]
fn narrow_rollback_budgets_refusal_dependency_and_keyword_ancestors() {
    for depth in [125, 1_000] {
        let mut tree = SimpleTree::default();
        let mut roots = [NodeKey::default(); 2];
        let tips = roots.each_mut().map(|root| {
            *root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Flex,
                    ..Default::default()
                },
            );
            let mut tip = *root;
            for _ in 0..depth {
                tip = tree.insert(
                    Some(tip),
                    BoxStyle {
                        display: Display::Contents,
                        ..Default::default()
                    },
                );
            }
            tip
        });
        let mut style = BoxStyle::default();
        style.writing.mode = WritingMode::SidewaysRl;
        style.size[0] = LengthValue::Percent(0.5);
        style
            .flex_item_keywords
            .set_preferred(1, Some(IntrinsicSizeKeyword::MinContent));
        let leaf = tree.insert(Some(tips[0]), style);
        let mut job = LayoutReleases::default().into_job(
            1,
            1,
            tree,
            SolverRegistry::new(|_, _| unreachable!("rollback needs no solver")),
        );
        let original = job.state_text();
        assert!(job.state.txn.ancestor_undo.is_none());
        job.begin_txn();
        for i in 0..32 {
            job.txn_reparent(leaf, tips[1 - i % 2], 0);
        }
        let start = std::time::Instant::now();
        let visits = |job: &LayoutJob| {
            job.tree.vertical_visits + job.tree.dependency_visits + job.tree.keyword_visits
        };
        let refusal_before = job.tree.vertical_visits;
        let deps_before = job.tree.dependency_visits;
        let keywords_before = job.tree.keyword_visits;
        let mut polls = 0;
        loop {
            let before = visits(&job);
            let result = job.rollback_txn(&mut Budget::new(1));
            let visits = visits(&job) - before;
            assert!(
                visits <= 64,
                "one rollback charge updates {visits} ancestor summaries"
            );
            polls += 1;
            if polls == 1 {
                assert!(job.state.txn.ancestor_undo.is_some());
            }
            if result.is_some() {
                break;
            }
            assert!(polls <= 32 * (4 * depth + 1), "rollback did not advance");
        }
        let per_summary: usize = 32 * 2 * (depth + 1);
        assert!(job.state.txn.ancestor_undo.is_none());
        assert!(
            polls >= (3 * per_summary).div_ceil(64),
            "the rollback did not charge for all three summaries"
        );
        assert_eq!(job.tree.vertical_visits - refusal_before, per_summary);
        assert_eq!(job.tree.dependency_visits - deps_before, per_summary);
        assert_eq!(job.tree.keyword_visits - keywords_before, per_summary);
        assert_eq!(job.state_text(), original);
        assert_eq!(job.tree.deps(roots[0]).percentage[0], 1);
        assert_eq!(job.tree.deps(roots[1]).percentage[0], 0);
        assert_eq!(job.tree.parent(leaf), Some(tips[0]));
        assert_eq!(
            job.tree.subtree_refusal(roots[0]),
            Some(LayoutRefusal::UnsupportedWritingMode)
        );
        assert_eq!(job.tree.subtree_refusal(roots[1]), None);
        println!(
            "{depth} levels, {per_summary} visits per summary, {polls} rollback polls, {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn txn_text_style_and_paragraph_limit_preserve_ancestor_epochs_and_rollback_cleanly() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, BoxStyle::default());
    let parent = tree.insert(Some(root), BoxStyle::default());
    let child = tree.insert(Some(parent), BoxStyle::default());
    let mut job = LayoutReleases::default().into_job(
        1,
        1,
        tree,
        SolverRegistry::new(|_, _| unreachable!("rollback needs no solver")),
    );
    let original = job.state_text();
    let root_ep = job.tree().epoch(root);
    let parent_ep = job.tree().epoch(parent);

    let check_inline = |job: &mut LayoutJob| {
        assert!(matches!(
            job.state.txn.undo.last_mut(),
            Some(TxnUndo::TextField { .. })
        ));
    };
    job.begin_txn();
    let mut ts = job.tree().text_style(child).clone();
    ts.font.size = 24.;
    let mut props = TextProperties::default();
    props.indent.amount = LengthValue::Percent(0.25);
    ts.properties = Some(SharedTextProperties::from(props));
    job.txn_set_text_style(child, ts);
    check_inline(&mut job);
    assert_eq!(job.tree().epoch(root), root_ep);
    assert_eq!(job.tree().epoch(parent), parent_ep);
    assert_eq!(job.tree().deps(root).percentage[0], 1);
    while job.rollback_txn(&mut Budget::new(64)).is_none() {}
    assert_eq!(job.state_text(), original);
    assert_eq!(job.tree().epoch(root), root_ep);
    assert_eq!(job.tree().epoch(parent), parent_ep);
    assert_eq!(job.tree().deps(root).percentage[0], 0);

    job.begin_txn();
    job.txn_set_paragraph_limit(child, core::num::NonZeroU32::new(2));
    check_inline(&mut job);
    job.txn_set_text(child, "wrapped text".into());
    check_inline(&mut job);
    assert_eq!(job.tree().epoch(root), root_ep);
    assert_eq!(job.tree().epoch(parent), parent_ep);
    while job.rollback_txn(&mut Budget::new(64)).is_none() {}
    assert_eq!(job.state_text(), original);
    assert_eq!(job.tree().epoch(root), root_ep);
    assert_eq!(job.tree().epoch(parent), parent_ep);
}

#[test]
fn replacing_a_posted_leaf_saves_no_style_snapshot() {
    use alloc::rc::Rc;
    struct Final;
    impl MeasureLeaf for Final {
        fn natural_block_is_final(&self) -> bool {
            true
        }
        fn measure(&self, _: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
            unreachable!()
        }
    }
    let mut tree = SimpleTree::default();
    let parent = tree.insert(None, BoxStyle::default());
    let key = tree.insert(Some(parent), BoxStyle::default());
    let posted = || Rc::new(LeafMetrics::fixed([Default::default(); 2])) as Rc<dyn MeasureLeaf>;
    let original = posted();
    tree.set_measured_leaf(key, tree.epoch(key), Some(original.clone()))
        .unwrap();
    let mut job =
        LayoutReleases::default().into_job(1, 1, tree, SolverRegistry::new(|_, _| unreachable!()));
    let state = job.state_text();
    // Changing the font invalidates the posted measurement. Undo must restore both.
    job.begin_txn();
    let mut style = job.tree().text_style(key).clone();
    style.font.size = 24.;
    job.txn_set_text_style(key, style);
    assert!(job.tree().measured_leaf(key).is_none());
    while job.rollback_txn(&mut Budget::new(1)).is_none() {}
    assert_eq!(job.state_text(), state);

    job.begin_txn();
    for _ in 0..64 {
        job.txn_set_leaf(key, Some(posted()));
        assert!(!matches!(
            job.state.txn.undo.last_mut(),
            Some(TxnUndo::Fields { .. })
        ));
    }
    job.txn_set_leaf(key, Some(Rc::new(Final)));
    job.txn_set_leaf(key, Some(Rc::new(Final)));
    job.txn_set_leaf(key, None);
    job.txn_set_leaf(key, Some(posted()));
    job.txn_remove_begin(key);
    while !job.txn_remove_step() {}
    while job.rollback_txn(&mut Budget::new(1)).is_none() {}
    assert!(Rc::ptr_eq(
        job.tree().measured_leaf(key).unwrap(),
        &original
    ));
    assert_eq!(job.state_text(), state);

    let next = posted();
    job.begin_txn();
    job.txn_set_leaf(key, Some(next.clone()));
    while !job.commit_txn(&mut Budget::new(1)) {}
    assert!(Rc::ptr_eq(job.tree().measured_leaf(key).unwrap(), &next));
    assert_eq!(Rc::strong_count(&original), 1);
}

#[test]
fn posted_measurements_evict_stale_offers_on_commit() {
    check_posted_offers(true);
}

#[test]
fn posted_measurements_evict_stale_offers_on_rollback() {
    check_posted_offers(false);
}

fn check_posted_offers(commit: bool) {
    let mut tree = SimpleTree::default();
    let key = tree.insert(None, BoxStyle::default());
    let before = tree.epoch(key);
    let source = || alloc::rc::Rc::new(LeafMetrics::fixed([Default::default(); 2]));
    tree.set_measured_leaf(key, before, Some(source())).unwrap();
    let mut job =
        LayoutReleases::default().into_job(1, 1, tree, SolverRegistry::new(|_, _| unreachable!()));
    let before = job.tree().epoch(key);
    job.begin_txn();
    job.txn_set_leaf(key, Some(source()));
    check_turn_offers(&mut job, [(key, before)], commit);
}

fn check_turn_offers<const N: usize>(
    job: &mut LayoutJob,
    edited: [(NodeKey, Epoch); N],
    commit: bool,
) {
    let offer = |epoch| IntrinsicInput {
        epoch,
        ..Default::default()
    };
    let arena = job.state.arena.clone();
    let epochs = edited.map(|(key, before)| (key, before, job.tree().epoch(key)));
    for &(key, before, after) in &epochs {
        assert_ne!(before, after);
        let cache = job.state.caches.cache_for(&arena, key);
        for epoch in [before, after] {
            cache.store_intrinsic(Solver::Block, offer(epoch), MinMaxSizes::default());
        }
    }
    if commit {
        while !job.commit_txn(&mut Budget::new(1)) {}
    } else {
        while job.rollback_txn(&mut Budget::new(1)).is_none() {}
    }
    for (key, before, after) in epochs {
        let cache = job.state.caches.get_mut(&key).unwrap();
        assert_eq!(
            cache.intrinsic(Solver::Block, offer(before)).is_some(),
            !commit
        );
        assert_eq!(
            cache.intrinsic(Solver::Block, offer(after)).is_some(),
            commit
        );
    }
}

#[test]
fn child_edits_retire_parent_offers_and_discarded_inline_nodes() {
    #[derive(Default)]
    struct TrackingInlineCache(Vec<NodeKey>);
    impl InlineCacheTable for TrackingInlineCache {
        fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
            self
        }
        fn evict_node(&mut self, node: NodeKey, _arena: &FragmentArena) {
            self.0.push(node);
        }
        fn close(self: alloc::boxed::Box<Self>, _arena: &FragmentArena) {}
    }

    let mut tree = SimpleTree::default();
    let [a, b] = [(); 2].map(|_| tree.insert(None, BoxStyle::default()));
    let mut job =
        LayoutReleases::default().into_job(1, 1, tree, SolverRegistry::new(|_, _| unreachable!()));
    job.state
        .inline_cache
        .with_or_init(TrackingInlineCache::default, |_| {});
    let before = |job: &LayoutJob, key| (key, job.tree().epoch(key));
    let arena = job.state.arena.clone();
    let mut insert = |commit| {
        let parent = before(&job, a);
        job.begin_txn();
        let child = job.txn_insert(Some(a), BoxStyle::default());
        let anon = child.anonymous_text();
        job.state.caches.cache_for(&arena, anon);
        check_turn_offers(&mut job, [parent], commit);
        assert_eq!(job.state.caches.get(&anon).is_some(), commit);
        child
    };
    let discarded = insert(false);
    let child = insert(true);
    for commit in [false, true] {
        let parents = [a, b].map(|key| before(&job, key));
        job.begin_txn();
        job.txn_reparent(child, b, 0);
        check_turn_offers(&mut job, parents, commit);
    }
    for commit in [false, true] {
        let parent = before(&job, b);
        job.begin_txn();
        job.txn_remove_begin(child);
        while !job.txn_remove_step() {}
        check_turn_offers(&mut job, [parent], commit);
    }
    assert!(job.state.caches.get(&child.anonymous_text()).is_none());
    assert_eq!(
        job.write(move |tree| tree.remove(a)),
        WriteDisposition::Applied
    );
    job.state
        .inline_cache
        .with_if_present(|cache: &mut TrackingInlineCache| {
            assert_eq!(
                cache.0,
                [
                    discarded,
                    discarded.anonymous_text(),
                    child,
                    child.anonymous_text(),
                    a,
                    a.anonymous_text(),
                ]
            );
        })
        .unwrap();
}

#[test]
fn a_replacement_can_use_the_removed_slots_cache_and_leaf_memo_positions() {
    let mut tree = SimpleTree::default();
    let first = tree.insert(None, BoxStyle::default());
    let mut job =
        LayoutReleases::default().into_job(1, 1, tree, SolverRegistry::new(|_, _| unreachable!()));
    let arena = job.state.arena.clone();
    let install = |job: &mut LayoutJob, key: NodeKey| {
        let epoch = job.tree.epoch(key);
        let input = IntrinsicInput {
            epoch,
            ..Default::default()
        };
        job.state.caches.cache_for(&arena, key).store_intrinsic(
            Solver::Block,
            input,
            MinMaxSizes::default(),
        );
        job.state
            .leaf_memos
            .insert(key, LeafMemo::empty(epoch, EnvRevision::default()));
        input
    };
    let mut old = first;
    let mut offer = install(&mut job, old);
    for rollback in [false, true] {
        let before = job.state_text();
        job.begin_txn();
        job.txn_remove_begin(old);
        assert!(job.txn_remove_step());
        assert!(job.state.caches.get(&old).is_some());
        assert!(job.state.leaf_memos.get(&old).is_some());
        let next = job.txn_insert(None, BoxStyle::default());
        assert_eq!(old.index, next.index);
        assert_ne!(old.generation, next.generation);
        let next_offer = install(&mut job, next);
        assert!(job.state.caches.get(&old).is_none());
        assert!(job.state.leaf_memos.get(&old).is_none());
        if rollback {
            while job.rollback_txn(&mut Budget::new(1)).is_none() {}
            assert_eq!(job.state_text(), before);
            assert!(job.state.caches.get(&next).is_none());
            assert!(job.state.leaf_memos.get(&next).is_none());
        } else {
            while !job.commit_txn(&mut Budget::new(1)) {}
            old = next;
            offer = next_offer;
        }
        assert!(job
            .state
            .caches
            .get(&old)
            .unwrap()
            .intrinsic(Solver::Block, offer)
            .is_some());
        assert_eq!(job.state.leaf_memos.get(&old).unwrap().epoch, offer.epoch);
    }
}

#[test]
fn bulk_removal_releases_empty_buffers_on_commit_and_rollback() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, BoxStyle::default());
    let keep = tree.insert(Some(root), BoxStyle::default());
    let mut job = LayoutReleases::default().into_job(
        1,
        1,
        tree,
        SolverRegistry::new(|_, _| unreachable!("no solver needed")),
    );
    job.begin_txn();
    let burst: Vec<_> = (0..8_192)
        .map(|_| job.txn_insert(Some(root), BoxStyle::default()))
        .collect();
    while !job.commit_txn(&mut Budget::new(32)) {}

    for rollback in [false, true] {
        let before = job.state_text();
        job.begin_txn();
        for &key in &burst {
            let node = if rollback {
                job.txn_insert(Some(root), BoxStyle::default())
            } else {
                key
            };
            job.txn_remove_begin(node);
            while !job.txn_remove_step() {}
        }
        assert_eq!(job.tree.removed.as_ref().unwrap().len(), burst.len());
        // Model the spare capacity left after the last retirement walk.
        job.writes.reserve(128);
        job.state.txn.retiring.reserve(128);
        job.state.txn.retired.reserve(128);
        if rollback {
            while job.rollback_txn(&mut Budget::new(32)).is_none() {}
            assert_eq!(job.state_text(), before);
        } else {
            while !job.commit_txn(&mut Budget::new(32)) {}
        }
        assert_eq!(job.tree.children(root), [keep]);
        let capacities = [
            job.writes.capacity(),
            job.tree.removed.as_ref().unwrap().capacity(),
            job.state.txn.retired.capacity(),
            job.state.txn.retiring.capacity(),
        ];
        assert!(capacities.iter().all(|&n| n <= 64), "{capacities:?}");
    }
}

#[test]
fn trim_post_burst_shrinks_trailing_slots_and_preserves_generation_uniqueness() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, BoxStyle::default());
    let keep = tree.insert(Some(root), BoxStyle::default());
    let mut job = LayoutReleases::default().into_job(
        1,
        1,
        tree,
        SolverRegistry::new(|_, _| unreachable!("no solver needed")),
    );
    let arena = job.state.arena.clone();
    job.begin_txn();
    let burst: Vec<_> = (0..512)
        .map(|_| {
            let k = job.txn_insert(Some(root), BoxStyle::default());
            job.state.caches.cache_for(&arena, k);
            k
        })
        .collect();
    while !job.commit_txn(&mut Budget::new(32)) {}
    assert!(job.tree.slot_count() >= 514);

    job.begin_txn();
    for &key in &burst {
        job.txn_remove_begin(key);
        while !job.txn_remove_step() {}
    }
    let mut previous = job.tree.slot_count();
    loop {
        let done = job.commit_txn(&mut Budget::new(1));
        let remaining = job.tree.slot_count();
        assert!(
            previous - remaining <= 256,
            "trimmed {} slots in one charge",
            previous - remaining
        );
        previous = remaining;
        if done {
            break;
        }
    }
    assert_eq!(job.tree.slot_count(), 2);

    // Re-inserting at previously trimmed indices must not collide with removed NodeKeys,
    // and rollback after trimming must remain exact.
    let before = job.state_text();
    job.begin_txn();
    let fresh = job.txn_insert(Some(root), BoxStyle::default());
    assert_eq!(fresh.index, burst[0].index);
    assert!(fresh.generation > burst[0].generation);
    assert!(!job.tree.contains(burst[0]));
    while job.rollback_txn(&mut Budget::new(32)).is_none() {}
    assert_eq!(job.state_text(), before);
    assert_eq!(job.tree.children(root), [keep]);
}

#[test]
fn refused_burst_keeps_the_committed_free_list() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, BoxStyle::default());
    let old = tree.insert(Some(root), BoxStyle::default());
    let mut job = LayoutReleases::default().into_job(
        1,
        1,
        tree,
        SolverRegistry::new(|_, _| unreachable!("no solver needed")),
    );
    job.begin_txn();
    job.txn_remove_begin(old);
    while !job.txn_remove_step() {}
    while !job.commit_txn(&mut Budget::new(1)) {}
    let before = job.state_text();
    let arena = job.state.arena.clone();
    job.begin_txn();
    for _ in 0..128 {
        let key = job.txn_insert(Some(root), BoxStyle::default());
        job.state.caches.cache_for(&arena, key);
    }
    while job.rollback_txn(&mut Budget::new(1)).is_none() {}
    assert_eq!(job.state_text(), before);
}

/// The kept yes answers follow a box through every change of its style, its leaf and its place,
/// and through the undoing of a turn.
#[test]
fn kept_style_answers_follow_every_change_and_its_undoing() {
    let plain = BoxStyle {
        display: Display::Flex,
        position: Position::Relative,
        ..Default::default()
    };
    let edit = |f: fn(&mut BoxStyle)| {
        let mut style = plain.clone();
        f(&mut style);
        style
    };
    let stretch = LengthValue::Keyword(SizeKeyword::Stretch);
    let content = LengthValue::Keyword(SizeKeyword::MinContent);
    let mut styles = vec![
        edit(|s| s.display = Display::Block),
        edit(|s| s.position = Position::Absolute),
        edit(|s| s.inset[0] = LengthValue::Px(3.)),
        edit(|s| s.order = 1),
        edit(|s| s.float = FloatSide::Left),
        edit(|s| s.writing.direction = Direction::Rtl),
        edit(|s| s.writing.mode = WritingMode::VerticalRl),
        edit(|s| s.flex_wrap = FlexWrap::WrapReverse),
        edit(|s| s.block = Some(Box::default())),
        edit(|s| s.flex_basis = LengthValue::Keyword(SizeKeyword::Content)),
        edit(|s| {
            s.overflow = [Overflow::Scroll; 2];
            s.scrollbar_gutter.right = LayoutUnit::from_raw(960);
        }),
        edit(|s| {
            s.overflow = [Overflow::Scroll; 2];
            s.align_items = AlignItems::Baseline;
        }),
    ];
    for axis in 0..2 {
        for value in [stretch, content] {
            for field in 0..3 {
                let mut style = plain.clone();
                let sizes = [&mut style.size, &mut style.min_size, &mut style.max_size];
                sizes.into_iter().nth(field).unwrap()[axis] = value;
                styles.push(style);
            }
        }
    }
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, plain.clone());
    let boxes: Vec<_> = (styles.iter())
        .map(|_| tree.insert(Some(root), plain.clone()))
        .collect();
    let mut job = LayoutReleases::default().into_job(
        1,
        1,
        tree,
        SolverRegistry::new(|_, _| unreachable!("no box is laid out")),
    );
    let both = SubtreeHints::NODE_SIMPLE_FLEX | SubtreeHints::NODE_PLAIN_ITEM;
    let check = |job: &LayoutSession, k: NodeKey, step: &str| {
        let info = job.tree().node_info(k);
        let style = info.style;
        let kept = info.hints.node_flags & both;
        let measured = [both, SubtreeHints::NODE_PLAIN_ITEM][usize::from(info.has_leaf)];
        assert_eq!(kept, style.cold_flex_flags() & measured, "{step}");
        // Reading the answers compares each kept one with the style.
        assert_eq!(info.is_simple_flex(), style.is_simple_flex(), "{step}");
        assert_eq!(info.is_plain_item(), style.is_plain_item(), "{step}");
        kept
    };
    let leaf = || -> Option<alloc::rc::Rc<dyn MeasureLeaf>> {
        let metrics = LeafMetrics::fixed([Default::default(); 2]);
        Some(alloc::rc::Rc::new(metrics))
    };
    for (&k, style) in boxes.iter().zip(&styles) {
        assert_eq!(check(&job, k, "inserted"), both);
        job.begin_txn();
        job.txn_set_style(k, style.clone());
        let kept = check(&job, k, "restyled");
        assert!(kept != both || style.inset != plain.inset);
        job.txn_set_leaf(k, leaf());
        check(&job, k, "measured");
        job.txn_set_style(k, plain.clone());
        check(&job, k, "restyled while measured");
        job.txn_set_style(k, style.clone());
        job.txn_set_leaf(k, None);
        check(&job, k, "no longer measured");
        job.txn_reparent(k, boxes[usize::from(k == boxes[0])], 0);
        check(&job, k, "moved");
        let inserted = job.txn_insert(Some(root), style.clone());
        check(&job, inserted, "inserted with the style");
        while job.rollback_txn(&mut Budget::new(1)).is_none() {}
        assert_eq!(check(&job, k, "undone"), both);
    }
}

/// What a tree sums up of its boxes is the same after a size changes as in a tree made with the
/// new size, whether or not only pixels changed, and is back once the change is undone.
#[test]
fn a_changed_size_leaves_the_summary_of_a_fresh_tree() {
    let calculated = |calc: &mut CalcTable| {
        [(10., "0"), (8., "10"), (-8., "20")].map(|(px, percent)| {
            LengthValue::Calc(calc.insert(CalcExpression {
                px,
                percent: percent.parse().unwrap(),
                ..Default::default()
            }))
        })
    };
    let [pixels, sum, difference] = calculated(&mut CalcTable::default());
    let keyword = |k| LengthValue::Keyword(k);
    let values = [
        pixels,
        sum,
        difference,
        LengthValue::Auto,
        LengthValue::Px(0.),
        LengthValue::Px(10.),
        LengthValue::Px(20.),
        LengthValue::Px(-1.),
        LengthValue::Px(f32::NAN),
        LengthValue::Percent(0.5),
        LengthValue::Percent(1.),
        keyword(SizeKeyword::MinContent),
        keyword(SizeKeyword::Stretch),
    ];
    let boxes: [fn(&mut BoxStyle); 8] = [
        |_| {},
        |s| s.display = Display::Block,
        |s| s.position = Position::Absolute,
        |s| s.aspect_ratio = Some(AspectRatio::new(2., 1.)),
        |s| s.overflow = [Overflow::Scroll; 2],
        |s| s.leaf_sizing = LeafSizing::Button,
        |s| s.flex_basis = LengthValue::Px(5.),
        |s| s.writing.mode = WritingMode::VerticalRl,
    ];
    let sizes = |s: &mut BoxStyle, field: usize, axis: usize, value| {
        [&mut s.size, &mut s.min_size, &mut s.max_size][field][axis] = value;
    };
    let column = BoxStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        ..Default::default()
    };
    let job = |style: &BoxStyle| {
        let mut tree = SimpleTree::default();
        calculated(&mut tree.calc);
        let root = tree.insert(None, column.clone());
        let k = tree.insert(Some(root), style.clone());
        tree.insert(Some(k), column.clone());
        let solvers = SolverRegistry::new(|_, _| unreachable!("no box is laid out"));
        (
            LayoutReleases::default().into_job(1, 1, tree, solvers),
            [root, k],
        )
    };
    let summary = |(job, keys): &(LayoutSession, [NodeKey; 2])| {
        keys.map(|key| {
            let info = job.tree().node_info(key);
            (*info.deps, info.hints, job.tree().check_subtree(key))
        })
    };
    for (kind, edit) in boxes.into_iter().enumerate() {
        for field in 0..3 {
            for (from, to, axis) in values.iter().enumerate().flat_map(|(i, &from)| {
                (values.iter().skip(i + 1)).flat_map(move |&to| [(from, to, 0), (to, from, 1)])
            }) {
                let [old, new] = [from, to].map(|value| {
                    let mut style = column.clone();
                    edit(&mut style);
                    sizes(&mut style, field, axis, value);
                    style
                });
                let mut edited = job(&old);
                let before = summary(&edited);
                edited.0.begin_txn();
                edited.0.txn_set_style(edited.1[1], new.clone());
                let step = format!("box {kind}, field {field}, axis {axis}, {from:?} to {to:?}");
                assert_eq!(summary(&edited), summary(&job(&new)), "{step}");
                while edited.0.rollback_txn(&mut Budget::new(1)).is_none() {}
                assert_eq!(summary(&edited), before, "{step}, undone");
            }
        }
    }
}

/// Allocators keep freed blocks of up to about a kilobyte at hand. A larger future costs each
/// turn, a text edit's too, a search of the heap and a merge back into it.
#[cfg(target_pointer_width = "64")]
#[test]
fn the_future_of_a_turn_stays_within_a_small_block() {
    let mut job = LayoutReleases::default().into_job(
        1,
        1,
        SimpleTree::default(),
        SolverRegistry::new(|_, _| unreachable!("the future is not polled")),
    );
    let slices = LayoutCheckpoints::default();
    let task = job.txn_revalidate_roots(&[], &slices);
    let size = core::mem::size_of_val(&*task);
    assert!(size <= 1032, "{size} bytes");
}
