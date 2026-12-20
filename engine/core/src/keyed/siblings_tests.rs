use super::*;
use crate::keyed::{instances::LocalWrites, tree::Subscriptions};
use alloc::{format, string::String};

#[test]
fn repeated_sibling_rows_share_read_sets_and_preserve_merged_parent_reads() {
    let paths: Vec<String> = (0..16).map(|i| format!("/0:4:r{i:02}")).collect();
    let items: Vec<u32> = (0..16).collect();
    let writes = LocalWrites::<u32>::default();
    let mut subs = Subscriptions::<u32>::new(BTreeSet::new(), None);
    let mut sib = subs.candidate(&BTreeSet::new(), &writes);
    sib.occurrences(&paths, &items, |a, b| a == b);

    let mut reads = BTreeSet::new();
    for (i, path) in paths.iter().enumerate() {
        assert!(sib
            .begin(i, path, &mut reads, (i, i * 8, 0), 10_000, false, |_| true)
            .is_none());
        reads.insert(2);
        reads.insert(7);
        if i == 8 {
            reads.insert(99);
        }
        sib.finish(i, &mut reads, (i + 1, (i + 1) * 8, 0), false);
    }
    assert_eq!(reads, BTreeSet::from([2, 7, 99]));
    // Identical consecutive siblings share the same Rc<BTreeSet<usize>> allocation.
    let first = sib.parts[0].reads.as_ref().expect("row 0 reads");
    for i in 1..8 {
        let cur = sib.parts[i].reads.as_ref().expect("row reads");
        assert!(Rc::ptr_eq(first, cur), "row {i} should share Rc with row 0");
    }
    assert!(!Rc::ptr_eq(first, sib.parts[8].reads.as_ref().unwrap()));

    // Reuse turn must still reconstruct the exact union of all rows' reads.
    subs = Subscriptions::new(reads, Some(sib));
    let mut sib2 = subs.candidate(&BTreeSet::from([123]), &writes);
    sib2.occurrences(&paths, &items, |a, b| a == b);
    let mut reused_reads = BTreeSet::new();
    for (i, path) in paths.iter().enumerate() {
        if i == 1 {
            // A caller can collect the next group of reads separately.
            reused_reads = BTreeSet::from([17]);
        }
        assert!(sib2
            .begin(
                i,
                path,
                &mut reused_reads,
                (i, i * 8, 0),
                10_000,
                false,
                |_| true,
            )
            .is_some());
        if i == 1 {
            assert_eq!(reused_reads, BTreeSet::from([2, 7, 17]));
        }
    }
    assert_eq!(reused_reads, BTreeSet::from([2, 7, 17, 99]));
}
