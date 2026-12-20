use super::*;

/// One label switches its guard to a source `n` other labels already read.
fn guard_switch(n: usize, copy_seed: bool) -> (usize, Vec<Vec<usize>>) {
    let mut graph = Bindings::<u32, (), ()>::new(2);
    for _ in 0..n {
        graph.subscribe(Binding {
            body: (),
            target: (),
            reads: BTreeSet::from([1]),
        });
    }
    let switching = graph.bindings.len();
    graph.subscribe(Binding {
        body: (),
        target: (),
        reads: BTreeSet::from([0]),
    });
    let mut candidate = Candidate::<u32>::default();
    candidate.copy_seed = copy_seed;
    candidate.subscribe(&graph, switching, BTreeSet::from([1]));
    let staged = candidate.staged();
    candidate.install(&mut graph);
    (
        staged,
        graph.readers.iter().map(|r| r.iter().collect()).collect(),
    )
}

#[test]
fn a_guard_switch_stages_its_own_edges_only() {
    for n in [8, 64] {
        let (staged, readers) = guard_switch(n, false);
        assert_eq!(staged, 2, "one edge leaves source 0 and one joins source 1");
        assert!(readers[0].is_empty());
        assert_eq!(readers[1].len(), n + 1);
        let (seeded, seeded_readers) = guard_switch(n, true);
        assert_eq!(
            seeded_readers, readers,
            "the seed's subscriptions are the same"
        );
        assert_eq!(seeded, 2 + 1 + n, "copying the reader sets is refused");
        assert_ne!(seeded, staged);
    }
}

#[test]
fn unchanged_subscribe_stages_nothing_and_double_subscribe_reverts_cleanly() {
    let mut graph = Bindings::<u32, (), ()>::new(3);
    graph.subscribe(Binding {
        body: (),
        target: (),
        reads: BTreeSet::from([0, 2]),
    });
    let mut candidate = Candidate::<u32>::default();
    // Unchanged reads take the fast no-op path.
    candidate.subscribe(&graph, 0, BTreeSet::from([0, 2]));
    assert_eq!(candidate.staged(), 0);
    assert!(candidate.dependencies.is_empty());

    // Changing reads and then changing back within the same candidate must update the staged entry.
    candidate.subscribe(&graph, 0, BTreeSet::from([1]));
    assert_eq!(candidate.staged(), 3);
    candidate.subscribe(&graph, 0, BTreeSet::from([0, 2]));
    candidate.install(&mut graph);
    let readers: Vec<Vec<usize>> = graph.readers.iter().map(|r| r.iter().collect()).collect();
    assert_eq!(readers, vec![vec![0], vec![], vec![0], vec![]]);
    assert_eq!(graph.bindings[0].reads, BTreeSet::from([0, 2]));
}
