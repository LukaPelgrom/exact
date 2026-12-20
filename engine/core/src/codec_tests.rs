use super::*;

#[test]
fn aligned_slabs_release_empty_pages_and_reuse_their_slots() {
    let desc = TableDesc {
        tag: 1,
        key_size: 1,
        row_size: 17,
        row_align: 16,
    };
    let mut table = ByteTable::new(desc, 7).unwrap();
    for i in 0..129 {
        table.insert(&[i], &[i; 17]).unwrap();
    }
    for i in 64..128 {
        table.erase(&[i]).unwrap();
    }
    assert!(table.slabs[1].is_none());
    for i in 64..128 {
        table.insert(&[i], &[i; 17]).unwrap();
    }
    for i in (0..129).rev() {
        let row = table.lookup(&[i]).unwrap();
        assert_eq!(row.as_ptr().align_offset(16), 0);
        assert_eq!(row, [i; 17]);
        table.erase(&[i]).unwrap();
    }
    assert_eq!(table.erase(&[0]), Err(MalformedRecord));
    assert_eq!((table.slabs.capacity(), table.free.capacity()), (0, 0));
    assert!(table.index.buckets.is_empty());
}

fn distinguishes_collisions(lookup: impl Fn(&KeyedIndex, &[u8]) -> Option<usize>) -> bool {
    let a = b"abca";
    let b = b"abcb";
    let mut index = KeyedIndex::new(89);
    let hash = index.hash(a);
    assert_ne!(hash, KeyedIndex::new(90).hash(a));
    index.forced_hash = Some(hash);
    for (first, second) in [((a, 19), (b, 21)), ((b, 21), (a, 19))] {
        index.insert(a, 19).unwrap();
        index.insert(b, 21).unwrap();
        if lookup(&index, first.0) != Some(first.1)
            || lookup(&index, second.0) != Some(second.1)
            || lookup(&index, b"abcc").is_some()
            || index.erase(first.0) != Some(first.1)
            || lookup(&index, first.0).is_some()
            || lookup(&index, second.0) != Some(second.1)
            || index.erase(second.0) != Some(second.1)
            || lookup(&index, second.0).is_some()
        {
            return false;
        }
    }
    true
}

#[test]
fn equal_hash_still_compares_every_key_byte() {
    assert!(distinguishes_collisions(KeyedIndex::lookup));
    assert!(!distinguishes_collisions(|index, key| {
        index
            .buckets
            .get(index.hash(key))?
            .entries()
            .first()
            .map(|e| e.value)
    }));
}
