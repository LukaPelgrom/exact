use super::*;

#[test]
fn a_burst_releases_idle_shaping_but_keeps_pending_tickets() {
    let mut state = JobState::default();
    let mut tables = ShapeTables::default();
    tables.pending.insert(1, PendingShapes::default());
    state.shaping = Some(Box::new(tables));
    let mut work = Box::<Work>::default();
    work.stack.reserve(64);
    work.cold_obs.records.reserve(160);
    work.cold_obs.bookmarks.reserve(160);
    state.caches_peak = 160;
    state.recycle_work(work);
    let work = state.spare_work.as_ref().unwrap();
    assert!(work.stack.capacity() <= 16);
    assert!(work.cold_obs.records.capacity() <= 64);
    assert!(work.cold_obs.bookmarks.capacity() <= 32);
    let store = state.shaping.as_mut().unwrap();
    assert!(store.tables_mut().pending.remove(&1).is_some());
    state.caches_peak = 160;
    state.txn.active = true;
    state.recycle_work(Box::default());
    assert!(state.shaping.is_some());
    state.txn.active = false;
    state.recycle_work(Box::default());
    assert!(state.shaping.is_none());
}

#[test]
fn a_large_memo_table_is_released_in_steps() {
    let mut state = JobState::default();
    for index in (0..4096).step_by(256) {
        state.leaf_memos.insert(
            NodeKey {
                index,
                generation: 0,
            },
            LeafMemo::empty(Epoch(1), EnvRevision(1)),
        );
    }
    state.caches_peak = 512;
    state.recycle_work(Box::default());
    assert!(state.leaf_memos.is_empty());
    assert_eq!(state.drain_releases(1), 1);
    assert!(state.drain_releases(32) > 0);
}

#[test]
fn a_width_memo_counts_only_in_its_run_and_many_give_back_their_room() {
    let arena = FragmentArena::default();
    let key = |index| NodeKey {
        index,
        generation: 0,
    };
    let mut memos = cold::WidthMemos::default();
    let sizes = MinMaxSizes::default();
    memos.insert(key(3), true, sizes);
    assert_eq!(memos.get(&key(3)), Some((true, sizes)));
    // As many runs as there are numbers, less one.
    memos.run = u32::MAX;
    memos.insert(key(4), true, sizes);
    assert_eq!(memos.get(&key(3)), None);
    memos.forget(&arena);
    assert_eq!([3, 4].map(|n| memos.get(&key(n))), [None; 2]);
    for (count, kept) in [(1024, 1024), (1025, 0)] {
        (0..count).for_each(|n| memos.insert(key(n), true, sizes));
        memos.forget(&arena);
        assert_eq!(memos.get(&key(3)), None);
        assert_eq!(memos.pages.len(), kept);
    }
}

#[test]
fn a_transactional_burst_trims_idle_work_after_commit_or_rollback() {
    for rollback in [false, true] {
        let mut job = LayoutReleases::default().into_job(
            1,
            1,
            SimpleTree::default(),
            SolverRegistry::new(|_, _| unreachable!()),
        );
        job.begin_txn();
        let arena = job.state.arena.clone();
        let mut keys = Vec::new();
        for _ in 0..160 {
            let key = job.txn_insert(None, BoxStyle::default());
            job.state.caches.cache_for(&arena, key);
            keys.push(key);
        }
        let mut work = job.state.work();
        work.stack.reserve(128);
        work.cold_obs.records.reserve(128);
        work.cold_obs.bookmarks.reserve(128);
        job.state.shaping = Some(Box::new(ShapeTables::default()));
        job.state.recycle_work(work);
        let spare = job.state.spare_work.as_ref().unwrap();
        assert!(spare.stack.capacity() <= 32);
        assert!(spare.cold_obs.records.capacity() <= 64);
        assert!(spare.cold_obs.bookmarks.capacity() <= 32);
        assert!(job.state.shaping.is_some());
        if rollback {
            while job.rollback_txn(&mut Budget::new(1)).is_none() {}
        } else {
            while !job.commit_txn(&mut Budget::new(1)) {}
            assert!(job.state.shaping.is_some());
            job.begin_txn();
            for key in keys {
                job.txn_remove_begin(key);
                while !job.txn_remove_step() {}
            }
            while !job.commit_txn(&mut Budget::new(1)) {}
        }
        assert!(job.state.shaping.is_none(), "rollback={rollback}");
        assert!(job.state.spare_work.as_ref().unwrap().stack.capacity() <= 16);
    }
}

#[test]
fn moderate_burst_collapse_above_persistent_baseline_still_trims() {
    let mut state = JobState::default();
    let arena = state.arena.clone();
    for i in 0..600u32 {
        state.caches.cache_for(
            &arena,
            NodeKey {
                index: i,
                generation: 0,
            },
        );
    }
    state.caches_peak = 900;
    state.shaping = Some(Box::new(ShapeTables::default()));
    let mut work = Box::<Work>::default();
    work.stack.reserve(128);
    state.recycle_work(work);
    assert!(state.shaping.is_none());
    assert!(state.spare_work.as_ref().unwrap().stack.capacity() <= 16);
    assert_eq!(state.caches_peak, 600);
}
