use super::*;
use crate::CoreSession;

#[test]
fn node_numbers_retire_and_walk_prunes_unmounted_reused_slots() {
    let mut session = CoreSession::new(1);
    let ids: Vec<SlotId> = session
        .turn(|t| (0..400).map(|_| t.create_text("a")).collect())
        .unwrap();
    if let Some(rev) = session.take_revision() {
        session.acknowledge(rev.epoch).unwrap();
    }
    session
        .turn(|t| {
            for &id in &ids {
                t.remove(id)?;
            }
            Ok(())
        })
        .unwrap();
    if let Some(rev) = session.take_revision() {
        session.acknowledge(rev.epoch).unwrap();
    }

    // Reused slots carry generation > 0 and host numbers > SLOT_LIMIT.
    let reused: Vec<SlotId> = session
        .turn(|t| (0..400).map(|_| t.create_text("b")).collect())
        .unwrap();
    assert!(reused.iter().all(|id| id.generation > 0));
    let reader = session.reader();
    let mut numbers = NodeNumbers::default();
    let host_nums: Vec<u32> = reused
        .iter()
        .map(|&id| numbers.number(&reader, id).unwrap())
        .collect();
    numbers.remember_offset(reused[0], 42.0);
    assert!(numbers.reused.is_some());
    assert_eq!(numbers.scroll_offset(reused[0]), 42.0);

    // Direct retirement removes single entries and drops the reused table once empty.
    let mut direct = numbers.clone();
    for (&id, &num) in reused.iter().zip(&host_nums) {
        assert_eq!(direct.id(num), Some(id));
        assert_eq!(direct.retire(num), Ok(id));
        assert_eq!(direct.retire(num), Err(crate::CoreFault::StaleSlot));
        assert_eq!(direct.id(num), None);
        assert_eq!(direct.held(id), None);
    }
    assert!(direct.reused.is_none());
    assert!(direct.scroll_offsets.is_none());

    // A full walk keeps the last 100 slots and their original host numbers.
    drop(reader);
    session
        .turn(|t| {
            for &id in &reused[..300] {
                t.remove(id)?;
            }
            Ok(())
        })
        .unwrap();
    let reader = session.reader();
    let walked: Vec<_> = numbers
        .walk(&reader, &reused[300..], false)
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(walked.len(), 100);
    assert!(numbers.scroll_offsets.is_none());
    for (&id, &num) in reused[..300].iter().zip(&host_nums[..300]) {
        assert_eq!(numbers.id(num), None);
        assert_eq!(numbers.held(id), None);
    }
    for (&id, &num) in reused[300..].iter().zip(&host_nums[300..]) {
        assert_eq!(numbers.id(num), Some(id));
        assert_eq!(numbers.held(id), Some(num));
    }
}

#[test]
fn published_rows_remove_trims_trailing_empty_pages() {
    let mut rows = PublishedRows::default();
    for slot in 0..2_048u32 {
        rows.insert(SlotId::initial(slot), slot as usize);
    }
    let peak_cap = rows.initial.capacity();
    assert!(peak_cap >= 32);
    for slot in 64..2_048u32 {
        rows.remove(SlotId::initial(slot));
    }
    assert_eq!(rows.initial.len(), 1);
    assert!(
        rows.initial.capacity() < peak_cap,
        "expected initial page vec to shrink from {peak_cap}, got {}",
        rows.initial.capacity()
    );
    for slot in 0..64u32 {
        assert_eq!(rows.index(SlotId::initial(slot)), Some(slot as usize));
    }
}

#[test]
fn published_positions_distinguish_overlapping_generations_after_recycling() {
    let first = SlotId::initial(3);
    let old = SlotId {
        generation: 1,
        ..first
    };
    let next = SlotId {
        generation: 2,
        ..first
    };
    let mut rows = PublishedRows::default();
    rows.insert(first, 0);
    rows.insert(old, 1);
    rows.insert(next, 2);
    let held = rows.clone();

    assert!(rows.place(old, 8));
    assert_eq!(rows.index(next), Some(2));
    rows.remove(old);
    assert!(!rows.place(old, 9));
    assert_eq!(rows.index(old), None);
    assert_eq!(rows.index(first), Some(0));
    rows.remove(first);
    rows.insert(next, 0);
    assert!(!rows.place(next, 0));
    assert!(!rows.place(first, 1));
    rows.remove(old);
    assert_eq!(rows.image(), [(next.bits(), 0)]);

    assert_eq!(held.index(first), Some(0));
    assert_eq!(held.index(old), Some(1));
    assert_eq!(held.index(next), Some(2));
    assert_eq!(
        held.image(),
        [(first.bits(), 0), (old.bits(), 1), (next.bits(), 2)]
    );
}
