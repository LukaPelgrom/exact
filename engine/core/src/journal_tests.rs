use super::*;

/// A turn that journals 65 layout preimages leaves the capacity for the next such
/// turn, which then grows nothing; a bulk turn's capacity is given back to 64 KiB.
#[test]
fn an_emptied_scratch_list_keeps_a_recurring_turns_capacity() {
    let mut rows: Vec<[u8; 816]> = Vec::new();
    for _ in 0..2 {
        let before = rows.capacity();
        rows.extend((0..65).map(|_| [0; 816]));
        rows.clear();
        trim_to(&mut rows, RETAINED);
        assert!(rows.capacity() >= 65, "kept {}", rows.capacity());
        if before > 0 {
            assert_eq!(rows.capacity(), before, "the second turn grows nothing");
        }
    }
    rows.extend((0..10_000).map(|_| [0; 816]));
    rows.clear();
    trim_to(&mut rows, RETAINED);
    assert!(
        rows.capacity() * 816 <= RETAINED,
        "kept {}",
        rows.capacity()
    );
}

#[test]
fn release_idle_shrinks_paged_directory_and_scratch_buffers() {
    let mut scratch = TurnScratch::default();
    let pages = &mut scratch.journal.layout_preimages;
    pages.reserve_one().unwrap();
    pages.pages.as_mut().unwrap()[0].reserve(128);
    scratch.touched.reserve(4096);
    scratch.timers.reserve(4096);
    scratch.release_idle();
    assert!(scratch.journal.layout_preimages.pages.unwrap()[0].capacity() <= 8);
    assert!(scratch.touched.capacity() * size_of::<SlotId>() <= IDLE_RETAINED);
    assert!(scratch.timers.capacity() * size_of::<CapabilityRecord>() <= IDLE_RETAINED);
}

#[test]
fn publication_keeps_rows_stable_and_reuses_its_small_pages_after_rollback() {
    type Rows = Paged<[u64; 64]>;
    let mut rows = Rows::default();
    let fill = |rows: &mut Rows, n| {
        for i in rows.len()..n {
            rows.reserve_one().unwrap();
            rows.push([i as u64; 64]);
        }
    };
    assert_eq!(size_of::<Rows>(), size_of::<usize>());
    fill(&mut rows, 1);
    let first = rows.pages()[0].as_ptr();
    assert_eq!(rows.pages()[0].capacity(), 4);
    fill(&mut rows, 1024);
    assert_eq!((rows.len(), rows.pages().len()), (1024, 65));
    assert_eq!(first, rows.pages()[0].as_ptr());
    for _ in 0..10 {
        rows.pop().unwrap();
    }
    assert_eq!(rows.len(), 1014);
    rows.truncate(23);
    assert_eq!((rows.len(), rows.pages().len()), (23, 3));
    // A page reserved and not written leaves the length and the next pop as they were.
    for _ in 0..3 {
        assert_eq!(rows.pop().unwrap()[0], rows.len() as u64);
    }
    rows.reserve_one().unwrap();
    assert_eq!(rows.len(), 20);
    let last: Vec<_> = (0..3).map(|_| rows.pop().unwrap()[0]).collect();
    assert_eq!(last, [19, 18, 17]);
    rows.truncate(0);
    assert_eq!((rows.len(), rows.pages().len()), (0, 1));
    assert!(rows.pop().is_none());
    fill(&mut rows, 16);
    assert_eq!(first, rows.pages()[0].as_ptr());
}

#[test]
fn failed_first_touch_and_replay_can_record_again_in_the_same_turn() {
    let mut s = crate::CoreSession::new(1);
    let id = s.turn(|t| t.create_text("original")).unwrap();
    let intermediate = (s.text("intermediate").unwrap(), Default::default());
    let new = (s.text("new").unwrap(), Default::default());
    let mut j = core::mem::take(&mut s.scratch.journal);
    j.begin(DedupStamp(99));
    let other = SlotId {
        slot: 100,
        generation: 0,
    };
    s.nodes.rows.refuse_page = true;
    assert_eq!(
        j.before_node(other.slot, &mut s.nodes),
        Err(CoreFault::AllocationRefused)
    );
    j.before_heads(s.arena.heads).unwrap();
    assert!(j.before_node(id.slot, &mut s.nodes).unwrap());
    s.nodes.insert(id, intermediate.clone()).unwrap();
    s.scratch.journal = j;
    let watermark = s.scratch.mark();
    let start = watermark.records;
    let mut j = core::mem::take(&mut s.scratch.journal);
    for _ in 0..2 {
        assert!(j.before_node(other.slot, &mut s.nodes).unwrap());
        s.nodes.insert(other, new.clone()).unwrap();
        assert!(j.before_node(id.slot, &mut s.nodes).unwrap());
        s.nodes.insert(id, new.clone()).unwrap();
        j.replay(start, &mut s).unwrap();
        assert_eq!(s.nodes.get(id).unwrap(), &intermediate);
        assert!(s.nodes.rows.get(other.slot).is_none());
        assert_eq!(j.records.len(), start);
    }
    s.scratch.journal = j;
    s.scratch.reset(watermark);
    let mut j = core::mem::take(&mut s.scratch.journal);
    assert!(!j.before_node(id.slot, &mut s.nodes).unwrap());
    j.replay(0, &mut s).unwrap();
    assert_eq!(s.nodes.get(id).unwrap().0.try_string().unwrap(), "original");
}

#[test]
fn missing_preimages_and_missing_reserved_record_return_faults() {
    let mut s = crate::CoreSession::new(1);
    let mut j = TxnJournal::default();
    assert_eq!(j.replay(1, &mut s), Err(CoreFault::OutOfBounds));
    j.record(Undo::Layout(0, TouchStamp::default()));
    assert_eq!(j.replay(0, &mut s), Err(CoreFault::InvalidPlan));
    j.record(Undo::MetaPage(0));
    assert_eq!(j.replay(0, &mut s), Err(CoreFault::OutOfBounds));
    assert_eq!(
        s.protocol.finish(None, None, || panic!("no reservation")),
        Err(CoreVerdict::ResourceExhausted)
    );
}

/// Forgetting settled records keeps the refusal it is told to keep, at the front, and
/// gives back the room a backlog grew.
#[test]
fn forgetting_records_keeps_the_last_refusal() {
    let mut protocol = PreAdmissionReserve::default();
    let refusal = Some(RefusalCause::Fault(CoreFault::DivByZero));
    for n in 0..1_000 {
        protocol.reserve(Limits::default()).unwrap();
        let cause = if n == 500 { refusal } else { None };
        protocol.finish(None, cause, || Ok(())).unwrap();
    }
    assert_eq!(protocol.forget(1_000, Some(500)), 999);
    assert_eq!(protocol.records().len(), 1);
    assert_eq!(protocol.records()[0].refusal, refusal);
    assert!(protocol.records.capacity() <= 4);
    assert_eq!(protocol.forget(1, None), 1);
    assert!(protocol.records().is_empty());
}

#[test]
fn phase_revisions_must_fit_both_the_clock_and_the_reservation() {
    let mut protocol = PreAdmissionReserve::default();
    protocol.reserve(Limits::default()).unwrap();
    assert_eq!(
        protocol.next_revision(Revision(3)),
        Err(CoreFault::ResourceExhausted)
    );
    protocol.reserved_end = Revision(u64::MAX);
    assert_eq!(
        protocol.next_revision(Revision(u64::MAX)),
        Err(CoreFault::ResourceExhausted)
    );
}

#[test]
fn refusal_finishes_in_the_reserved_record_and_clocks_never_wrap() {
    let mut protocol = PreAdmissionReserve::default();
    protocol.reserve(Limits::default()).unwrap();
    let address = protocol.records.as_ptr();
    let capacity = protocol.records.capacity();
    assert_eq!(protocol.records.len(), 1);
    assert!(protocol.records().is_empty());
    protocol
        .finish(
            None,
            Some(RefusalCause::Fault(CoreFault::DivByZero)),
            || Ok(()),
        )
        .unwrap();
    assert_eq!(protocol.records().as_ptr(), address);
    assert_eq!(protocol.records.capacity(), capacity);
    assert_eq!(protocol.records().len(), 1);
    for (revision, stamp) in [(u64::MAX - 2, 0), (0, u64::MAX)] {
        protocol.revision = Revision(revision);
        protocol.stamp = DedupStamp(stamp);
        assert_eq!(
            protocol.reserve(Limits::default()),
            Err(CoreVerdict::ResourceExhausted)
        );
        assert_eq!(protocol.clocks(), (Revision(revision), DedupStamp(stamp)));
        assert_eq!(protocol.records.len(), 1);
    }
}

#[test]
fn idle_release_keeps_a_sparse_mark_but_drops_bulk_marks() {
    let mut scratch = TurnScratch::default();
    let last = crate::slot::SLOT_LIMIT - 1;
    scratch.journal.node_marks.ensure(last).unwrap();
    scratch.release_idle();
    assert!(scratch.journal.node_marks.get(last).is_some());
    for slot in [0, last / 2] {
        scratch.journal.node_marks.ensure(slot).unwrap();
    }
    scratch.release_idle();
    assert!(scratch.journal.node_marks.pages.is_empty());
}
