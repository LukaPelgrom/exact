use crate::{Available, ConstraintSpace, LayoutUnit, SpaceInterner, SubtreeDeps};

#[test]
fn space_interner_shrinks_after_post_burst_release() {
    let mut interner = SpaceInterner::default();
    let ids: Vec<_> = (0..256)
        .map(|i| {
            let space = ConstraintSpace {
                available: [
                    Available::Definite(LayoutUnit::from_raw(i * 64)),
                    Available::MaxContent,
                ],
                ..Default::default()
            };
            interner.intern(&space, &SubtreeDeps::default())
        })
        .collect();
    let peak = interner.by_value.capacity();
    assert!(peak >= 256);
    for id in ids {
        assert!(interner.release(id));
    }
    assert_eq!(
        interner.by_value.capacity(),
        0,
        "retained {} slots when empty",
        interner.by_value.capacity()
    );
    let space = ConstraintSpace {
        available: [
            Available::Definite(LayoutUnit::from_raw(640)),
            Available::MaxContent,
        ],
        ..Default::default()
    };
    let reused = interner.intern(&space, &SubtreeDeps::default());
    assert_eq!(reused.0, 0, "empty interner rewinds space id allocator");
    assert_eq!(interner.get(reused), Some(&space));
    assert!(interner.release(reused));
    assert_eq!(interner.by_value.capacity(), 0);
}

#[test]
fn space_interner_shrinks_after_burst_above_256_persistent_entries() {
    let mut interner = SpaceInterner::default();
    let make = |i: i32| ConstraintSpace {
        available: [
            Available::Definite(LayoutUnit::from_raw(i * 64)),
            Available::MaxContent,
        ],
        ..Default::default()
    };
    let persistent: Vec<_> = (0..400)
        .map(|i| interner.intern(&make(i), &SubtreeDeps::default()))
        .collect();
    let burst: Vec<_> = (400..4_400)
        .map(|i| interner.intern(&make(i), &SubtreeDeps::default()))
        .collect();
    let peak = interner.by_value.capacity();
    assert!(peak >= 4_400);
    for id in burst {
        assert!(interner.release(id));
    }
    assert!(
        interner.by_value.capacity() * 2 < peak,
        "expected capacity to shrink well below peak {peak}, kept {}",
        interner.by_value.capacity()
    );
    for (i, id) in persistent.into_iter().enumerate() {
        assert_eq!(interner.get(id), Some(&make(i as i32)));
        assert!(interner.release(id));
    }
}

#[test]
fn tail_reuse_waits_for_the_last_reference_and_forgets_the_old_lookup() {
    let mut spaces = SpaceInterner::default();
    let base = ConstraintSpace::default();
    let first = spaces.intern_hashed(base, 7);
    let mut changed = base;
    changed.available[0] = Available::Definite(LayoutUnit::from_raw(32));
    let tail = spaces.intern_hashed(changed, 7);
    spaces.retain(tail);
    assert!(!spaces.release(tail));
    assert_eq!(spaces.lookup_hashed(&changed, 7), Some(tail));
    spaces.release_edges(tail);
    changed.available[0] = Available::Definite(LayoutUnit::from_raw(64));
    assert_eq!(spaces.intern_hashed(changed, 7), tail);
    assert_eq!(spaces.lookup_hashed(&base, 7), Some(first));
    assert_eq!(spaces.get(tail), Some(&changed));
}
