use super::*;
use crate::journal::DedupStamp;

#[test]
fn maximum_generation_is_permanent_retirement() {
    let mut arena = SlotAllocator::default();
    let mut journal = TxnJournal::default();
    journal.begin(DedupStamp(1));
    let first = arena.allocate(&mut journal).unwrap();
    let last = SlotId {
        generation: u32::MAX,
        ..first
    };
    arena.rows.get_mut(first.slot).unwrap().generation = u32::MAX;
    arena.quarantine_slot(last, 7, &mut journal).unwrap();
    arena.advance_ack(7);
    let next = arena.allocate(&mut journal).unwrap();
    assert_ne!(next.slot, last.slot);
    assert!(!arena.contains(last));
}

#[test]
fn removed_pages_are_visited_once_across_word_boundaries() {
    assert_eq!(core::mem::size_of::<Meta>(), 20);
    let mut arena = SlotAllocator::default();
    let mut journal = TxnJournal::default();
    journal.begin(DedupStamp(1));
    for page in [0, 63, 64, PAGE_COUNT - 1] {
        for low in [0, PAGE_SIZE - 1] {
            arena.heads.next = (page * PAGE_SIZE + low) as u32;
            let id = arena.allocate(&mut journal).unwrap();
            arena.quarantine_slot(id, 1, &mut journal).unwrap();
        }
    }
    let mut pages = Vec::new();
    arena.drain_removed_pages(|p| pages.push(p));
    assert_eq!(pages, [0, 63, 64, PAGE_COUNT - 1]);
    arena.drain_removed_pages(|_| panic!("already reclaimed"));
}
