use super::Directory;
use alloc::{collections::BTreeMap, vec::Vec};

#[test]
fn lazy_insert_preserves_siblings_and_snapshots_on_refusal() {
    let mut dir = Directory::default();
    for k in [0xf0, 0xf3, 0x01] {
        *dir.get_or_insert_with(k, || Ok::<_, ()>(0)).unwrap() = k;
    }
    let held = dir.clone();
    *dir.get_or_insert_with(0xf0, || Err(())).unwrap() += 1;
    assert_eq!(dir.get_or_insert_with(0xf2, || Err(())), Err(()));
    assert_eq!(dir.get(0xf2), None);
    assert_eq!(dir.get(0xf3), Some(&0xf3));
    assert_eq!(dir.get(0x01), Some(&0x01));
    assert_eq!(dir.get(0xf0), Some(&0xf1));
    assert_eq!(held.get(0xf0), Some(&0xf0));
}

#[test]
fn overlay_matches_replacement_across_sparse_and_dense_prefixes() {
    let mut dir = Directory::default();
    let mut model = BTreeMap::new();
    for shift in [0, 60, 4, 32, 0, 56, 8, 60] {
        let prior = dir.clone();
        let mut incoming = Directory::default();
        for i in 0..57u64 {
            incoming.put(i << shift, i + shift as u64);
        }
        assert!(prior.iter().eq(model.iter().map(|(&k, v)| (k, v))));
        dir.overlay(incoming.clone());
        model.extend(incoming.iter().map(|(k, &v)| (k, v)));
        assert!(dir.iter().eq(model.iter().map(|(&k, v)| (k, v))));
        for (key, value) in incoming.iter() {
            assert!(core::ptr::eq(dir.get(key).unwrap(), value));
        }
    }
}

#[test]
fn ordered_persistent_and_sparse() {
    let mut dir = Directory::default();
    let mut model = BTreeMap::new();
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    for i in 0..2_000u64 {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let k = if i % 3 == 0 { i } else { x };
        dir.put(k, i);
        model.insert(k, i);
    }
    let snapshot = dir.clone();
    let keys: Vec<_> = model.keys().copied().collect();
    for (idx, k) in keys.iter().copied().enumerate() {
        assert_eq!(dir.get(k), Some(&model[&k]));
        if idx % 2 == 0 {
            *dir.get_mut(k).unwrap() += 10_000;
        } else {
            dir.remove(k);
        }
    }
    dir.remove(u64::MAX);
    assert_eq!(dir.get_mut(u64::MAX), None);
    let snap_items: Vec<_> = snapshot.iter().map(|(k, &v)| (k, v)).collect();
    let model_items: Vec<_> = model.iter().map(|(&k, &v)| (k, v)).collect();
    assert_eq!(snap_items, model_items);
    let after: Vec<_> = dir.iter().map(|(k, &v)| (k, v)).collect();
    let expected: Vec<_> = keys
        .iter()
        .enumerate()
        .filter(|(idx, _)| idx % 2 == 0)
        .map(|(_, k)| (*k, model[k] + 10_000))
        .collect();
    assert_eq!(after, expected);
}

#[test]
fn zst_bits_preserves_order_persistence_extremes_and_overlay() {
    let mut dir = Directory::<()>::default();
    let mut model = alloc::collections::BTreeSet::new();
    let extremes = [
        0u64,
        1,
        63,
        64,
        65,
        127,
        128,
        (1u64 << 58) - 1,
        1u64 << 58,
        1u64 << 61,
        1u64 << 62,
        1u64 << 63,
        u64::MAX - 64,
        u64::MAX - 1,
        u64::MAX,
    ];
    for k in (0..512u64).chain(extremes) {
        dir.put(k, ());
        model.insert(k);
    }
    let snap = dir.clone();
    assert!(dir.iter().map(|(k, _)| k).eq(model.iter().copied()));
    for k in (0..512u64).step_by(2).chain([63, 64, u64::MAX]) {
        dir.remove(k);
        model.remove(&k);
    }
    // Removing absent keys must not perturb live keys or the snapshot.
    for absent in [63, 513, 1u64 << 60, u64::MAX] {
        dir.remove(absent);
    }
    assert!(dir.iter().map(|(k, _)| k).eq(model.iter().copied()));
    assert_eq!(snap.iter().count(), 512 + extremes.len() - 7);
    assert_eq!(dir.get(u64::MAX), None);
    assert_eq!(snap.get(u64::MAX), Some(&()));

    let mut extra = Directory::<()>::default();
    for k in [0u64, 2, 63, 64, 1024, u64::MAX] {
        extra.put(k, ());
        model.insert(k);
    }
    dir.overlay(extra);
    assert!(dir.iter().map(|(k, _)| k).eq(model.iter().copied()));
    for k in model.iter().copied() {
        assert_eq!(dir.get(k), Some(&()));
        assert!(dir.get_mut(k).is_some());
    }
    for k in model {
        dir.remove(k);
    }
    assert!(dir.is_empty());
    assert_eq!(dir.iter().next(), None);
}

#[test]
fn leaf_and_large_value_paths_match_model_across_persistence_and_refusals() {
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Wide([u64; 6]);

    let mut small = Directory::<u32>::default();
    let mut wide = Directory::<Wide>::default();
    let mut model = BTreeMap::new();
    for k in (0..128u64).chain([1024, 1025, 1039, 1040, u64::MAX - 1, u64::MAX]) {
        small.put(k, k as u32);
        wide.put(k, Wide([k; 6]));
        model.insert(k, k as u32);
    }
    let small_snap = small.clone();
    let wide_snap = wide.clone();
    assert_eq!(small.get_or_insert_with(1026, || Err(())), Err(()));
    assert_eq!(small.get(1026), None);
    assert_eq!(small.get_or_insert_with(1025, || Err(())), Ok(&mut 1025));
    for k in (0..128u64).filter(|k| k % 3 != 0).chain([1024, 1039]) {
        small.remove(k);
        wide.remove(k);
        model.remove(&k);
    }
    assert!(small
        .iter()
        .map(|(k, &v)| (k, v))
        .eq(model.iter().map(|(&k, &v)| (k, v))));
    assert!(wide
        .iter()
        .map(|(k, v)| (k, v.0[0] as u32))
        .eq(model.iter().map(|(&k, &v)| (k, v))));
    assert_eq!(small_snap.get(1024), Some(&1024));
    assert_eq!(wide_snap.get(1024), Some(&Wide([1024; 6])));
}

#[test]
fn heap_owning_values_preserve_stationary_sibling_pointer_identity_on_cow() {
    let mut dir = Directory::<Vec<u32>>::default();
    dir.put(1, alloc::vec![10, 20]);
    dir.put(2, alloc::vec![30, 40]);
    let snap = dir.clone();
    let ptr1 = snap.get(1).unwrap().as_ptr();
    dir.put(2, alloc::vec![50, 60]);
    assert_eq!(dir.get(1).unwrap().as_ptr(), ptr1);
    assert_eq!(dir.get(2).unwrap().as_slice(), &[50, 60]);
    assert_eq!(snap.get(2).unwrap().as_slice(), &[30, 40]);
}

#[test]
fn a_vector_entry_fits_in_the_space_of_a_branch() {
    use core::mem::size_of;
    assert_eq!(
        size_of::<super::Node<Vec<u8>>>(),
        size_of::<super::Node<()>>()
    );
}
