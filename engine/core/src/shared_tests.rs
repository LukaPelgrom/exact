use super::*;
use crate::slot::SLOT_LIMIT;

#[test]
fn shared_pages_start_small_and_keep_the_full_slot_range() {
    let pool = Pool::default();
    let first = pool.put(0u32).unwrap();
    let mut held = alloc::vec::Vec::new();
    pool.refuse_page();
    loop {
        match pool.put(pool.allocated_slots()) {
            Err(CoreFault::AllocationRefused) => break,
            result => held.push(result.unwrap()),
        }
    }
    let boundary = pool.allocated_slots();
    assert!(boundary <= 16, "first shared page has {boundary} entries");
    assert_eq!(first.read(|&v| v), 0);
    for n in boundary..SLOT_LIMIT {
        held.push(pool.put(n).unwrap());
    }
    assert_eq!(held.len(), (SLOT_LIMIT - 1) as usize);
    assert_eq!(pool.put(0).err(), Some(CoreFault::AllocationRefused));
    assert_eq!(first.read(|&v| v), 0);
    for (n, handle) in (1..SLOT_LIMIT).zip(&held) {
        assert_eq!(handle.read(|&v| v), n);
    }
    assert_eq!(first.clone().take_sole(), None);
    assert_eq!(first.take_sole(), Some(0));
    let reused = pool.put(7).unwrap();
    assert_eq!(reused.slot, 0);
    assert_eq!(pool.put(8).err(), Some(CoreFault::AllocationRefused));
    assert_eq!(reused.take_sole(), Some(7));
}

#[test]
fn give_back_reclaims_empty_pages_with_live_entries_and_reuses_holes_atomically() {
    let pool = Pool::default();
    let mut handles = alloc::vec::Vec::new();
    for i in 0..2048u32 {
        handles.push(pool.put([u64::from(i); 16]).unwrap());
    }
    // Pages 0 and 100 divide the free pages into a gap and a tail.
    let keep_low = handles[0].clone();
    let keep_high = handles[100 * 16 + 3].clone();
    handles.clear();

    assert!(pool.give_back());
    {
        let s = pool.0.borrow();
        assert_eq!(s.pages.pages.len(), 101);
        assert_eq!(s.pages.pages.iter().flatten().count(), 2);
        assert_eq!(s.next, 16);
        assert_eq!(s.live, 2);
    }
    assert_eq!(keep_low.read(|v| v[0]), 0);
    assert_eq!(keep_high.read(|v| v[0]), 100 * 16 + 3);

    // Exhaust the two resident pages before requesting another one.
    let mut refilled = alloc::vec::Vec::new();
    for i in 0..30u32 {
        refilled.push(pool.put([u64::from(10_000 + i); 16]).unwrap());
    }
    for (idx, h) in refilled[..15].iter().enumerate() {
        assert_eq!(h.slot, (idx + 1) as u32);
    }
    pool.refuse_page();
    assert_eq!(pool.put([99; 16]).err(), Some(CoreFault::AllocationRefused));
    let in_hole = pool.put([42; 16]).unwrap();
    assert_eq!(in_hole.slot, 16);
    assert_eq!(in_hole.read(|v| v[0]), 42);
    assert_eq!(keep_low.read(|v| v[0]), 0);
    assert_eq!(keep_high.read(|v| v[0]), 100 * 16 + 3);

    // Cross the intact high page, whose free slots were issued before the first gap.
    for slot in (17..100 * 16).chain(101 * 16..102 * 16) {
        let handle = pool.put([u64::from(slot); 16]).unwrap();
        assert_eq!(handle.slot, slot);
        refilled.push(handle);
    }
    assert_eq!(keep_high.read(|v| v[0]), 100 * 16 + 3);
    assert_eq!(in_hole.read(|v| v[0]), 42);

    drop(refilled);
    drop(in_hole);
    drop(keep_low);
    drop(keep_high);
    assert!(pool.give_back());
    assert_eq!(pool.allocated_slots(), 0);
    assert!(pool.0.borrow().pages.pages.is_empty());
}

#[test]
fn lowest_page_allocation_prevents_high_slab_pinning() {
    let pool = Pool::default();
    let mut burst: alloc::vec::Vec<_> = (0..512u32)
        .map(|i| pool.put([u64::from(i); 16]).unwrap())
        .collect();
    let keep_low = burst[0].clone();
    // Free the low slot first so a stack would reuse a high slot.
    burst.remove(1);
    burst.truncate(255);
    let persistent = pool.put([999; 16]).unwrap();
    assert_eq!(persistent.slot, 1);
    burst.clear();
    assert!(pool.give_back());
    {
        let s = pool.0.borrow();
        assert_eq!(s.pages.pages.len(), 1);
        assert_eq!(s.pages.pages.iter().flatten().count(), 1);
        assert_eq!(s.live, 2);
    }
    assert_eq!(keep_low.read(|v| v[0]), 0);
    assert_eq!(persistent.read(|v| v[0]), 999);
}

#[test]
fn an_idle_pool_keeps_at_most_one_small_page() {
    let pool = Pool::default();
    drop(pool.put(0u32).unwrap());
    assert!(!pool.give_back());
    let handles: Vec<_> = (0..=WIDTH).map(|_| pool.put(0).unwrap()).collect();
    drop(handles);
    assert!(pool.give_back());
    assert_eq!(pool.allocated_slots(), 0);
}
