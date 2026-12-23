//! Post-unmount memory reclamation, rollback safety, and held-projection isolation for `CoreSession`.

use exact_core::{
    layout_seam::{Constraints, LayoutKind},
    scene_delta::StringProperty,
    CoreFault, CoreSession, CoreVerdict, RefusalCause, SlotId,
};
#[path = "support/live_alloc.rs"]
mod live_alloc;
use live_alloc::live_stats;

fn publish_and_release(session: &mut CoreSession) {
    if let Some(rev) = session.take_revision() {
        let epoch = rev.epoch;
        drop(rev);
        session.release_records();
        session.acknowledge(epoch).unwrap();
    }
}

fn new_session() -> (CoreSession, SlotId, Vec<SlotId>) {
    let mut session = CoreSession::new(1);
    session.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let (root, chrome) = session
        .turn(|turn| {
            let root = turn.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(1280, 800),
                Default::default(),
            )?;
            let mut chrome = Vec::new();
            for i in 0..8 {
                let node = turn.layout_node(
                    &format!("chrome-{i}"),
                    Some(root),
                    LayoutKind::Text,
                    Constraints::default(),
                    Default::default(),
                )?;
                turn.set_string_property(node, StringProperty::Label, &format!("label-{i}"))?;
                chrome.push(node);
            }
            Ok((root, chrome))
        })
        .unwrap();
    publish_and_release(&mut session);
    (session, root, chrome)
}

fn mount_burst(session: &mut CoreSession, root: SlotId, count: usize, cycle: usize) -> Vec<SlotId> {
    let nodes = mount_rows(session, root, count, cycle);
    publish_and_release(session);
    nodes
}

fn mount_rows(session: &mut CoreSession, root: SlotId, count: usize, cycle: usize) -> Vec<SlotId> {
    session
        .turn(|turn| {
            let container = turn.layout_node(
                "",
                Some(root),
                LayoutKind::Container,
                Constraints::default(),
                Default::default(),
            )?;
            let mut ids = Vec::with_capacity(count + 1);
            ids.push(container);
            for i in 0..count {
                let id = turn.layout_node(
                    &format!("burst-row-{cycle}-{i}-payload-text-for-heap-reclamation"),
                    Some(container),
                    LayoutKind::Text,
                    Constraints::default(),
                    Default::default(),
                )?;
                turn.set_string_property(
                    id,
                    StringProperty::Label,
                    &format!("burst-label-{cycle}-{i}"),
                )?;
                ids.push(id);
            }
            Ok(ids)
        })
        .unwrap()
}

fn unmount_burst(session: &mut CoreSession, ids: Vec<SlotId>) {
    remove_rows(session, ids);
    publish_and_release(session);
}

fn remove_rows(session: &mut CoreSession, ids: Vec<SlotId>) {
    session
        .turn(|turn| {
            for id in ids.into_iter().rev() {
                turn.remove(id)?;
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn bulk_unmount_reclaims_session_pages_and_pools_across_cycles() {
    let (mut session, root, chrome) = new_session();
    let (cold_bytes, cold_allocs) = live_stats();

    let mut cycle_retained = Vec::new();
    for cycle in 0..3 {
        let burst = mount_burst(&mut session, root, 1_500, cycle);
        let (peak_bytes, peak_allocs) = live_stats();
        let peak_byte_growth = peak_bytes - cold_bytes;
        let peak_alloc_growth = peak_allocs - cold_allocs;
        assert!(
            peak_byte_growth > 400_000,
            "cycle {cycle}: expected substantial peak burst growth, got {peak_byte_growth} B"
        );

        unmount_burst(&mut session, burst);
        let (post_bytes, post_allocs) = live_stats();
        let retained_bytes = post_bytes - cold_bytes;
        let retained_allocs = post_allocs - cold_allocs;

        assert!(
            retained_bytes * 4 < peak_byte_growth,
            "cycle {cycle}: retained {retained_bytes} B above cold idle (peak growth {peak_byte_growth} B)"
        );
        assert!(
            retained_allocs * 6 < peak_alloc_growth,
            "cycle {cycle}: retained {retained_allocs} allocs above cold idle (peak growth {peak_alloc_growth} allocs)"
        );
        cycle_retained.push((retained_bytes, retained_allocs));

        let reader = session.reader();
        assert_eq!(reader.len(), (1 + chrome.len()) as u32);
        for (i, &id) in chrome.iter().enumerate() {
            assert_eq!(
                reader.get(id).unwrap().text.try_string().unwrap(),
                format!("chrome-{i}")
            );
        }
    }

    eprintln!("Session bytes and allocations above cold idle per cycle {cycle_retained:?}");
    // The second and third cycles both reuse slots.
    assert!(
        (cycle_retained[2].0 - cycle_retained[1].0).abs() <= 4_096,
        "retained bytes drifted across cycles: {cycle_retained:?}"
    );
    assert!(
        (cycle_retained[2].1 - cycle_retained[1].1).abs() <= 4,
        "retained allocs drifted across cycles: {cycle_retained:?}"
    );
}

#[test]
fn rollback_after_page_reclamation_restores_reclaimed_pages_and_remounts_cleanly() {
    let (mut session, root, chrome) = new_session();
    let burst = mount_burst(&mut session, root, 1_000, 0);
    unmount_burst(&mut session, burst);

    let before_len = session.reader().len();

    // Allocate back into reclaimed node/layout/pool pages and then refuse the turn.
    let fault = session.turn(|turn| {
        for i in 0..256 {
            let id = turn.layout_node(
                &format!("rolled-back-{i}"),
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                Default::default(),
            )?;
            turn.set_string_property(id, StringProperty::Label, &format!("rollback-label-{i}"))?;
        }
        Err::<(), _>(CoreFault::DivByZero)
    });
    assert_eq!(
        fault,
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::DivByZero
        )))
    );

    let reader = session.reader();
    assert_eq!(reader.len(), before_len);
    let after_children: Vec<SlotId> = (0..reader.child_order(root).len())
        .map(|i| reader.child_order(root).get(i).unwrap())
        .collect();
    assert_eq!(after_children, chrome);
    for (i, &id) in chrome.iter().enumerate() {
        assert_eq!(
            reader.get(id).unwrap().text.try_string().unwrap(),
            format!("chrome-{i}")
        );
    }

    let remounted = mount_burst(&mut session, root, 256, 1);
    let reader = session.reader();
    assert_eq!(reader.len(), before_len + remounted.len() as u32);
    for (i, &id) in remounted[1..].iter().enumerate() {
        assert_eq!(
            reader.get(id).unwrap().text.try_string().unwrap(),
            format!("burst-row-1-{i}-payload-text-for-heap-reclamation")
        );
    }
}

#[test]
fn held_reader_projection_stays_intact_across_unmount_reclamation() {
    let (mut session, root, _chrome) = new_session();
    let burst = mount_burst(&mut session, root, 1_000, 0);
    let held = session.reader();
    let samples = [0, 499, 999].map(|i| (i, burst[i + 1]));

    unmount_burst(&mut session, burst);
    let (bytes_while_held, _) = live_stats();

    for (expected_row, id) in samples {
        assert_eq!(
            held.get(id).unwrap().text.try_string().unwrap(),
            format!("burst-row-0-{expected_row}-payload-text-for-heap-reclamation")
        );
    }

    // The next bulk release can now reclaim the reader pages.
    drop(held);
    let second = mount_burst(&mut session, root, 256, 1);
    unmount_burst(&mut session, second);
    let (bytes_after_drop, _) = live_stats();
    assert!(
        bytes_after_drop + 100_000 < bytes_while_held,
        "expected reader pool pages to reclaim after dropping held projection: while_held={bytes_while_held}, after_drop={bytes_after_drop}"
    );
}

#[test]
fn small_post_burst_scroll_reuses_low_slots_and_bounds_retention() {
    let (mut session, root, _chrome) = new_session();
    let burst = mount_burst(&mut session, root, 1_000, 0);
    unmount_burst(&mut session, burst);

    // Each window fits below the 16 KiB threshold for bulk edits.
    let mut active = Vec::new();
    let mut max_slot = 0u32;
    // The heap rises and falls as buffers double and are trimmed, about every 20
    // windows, so a window's high-water mark is compared with a later one's.
    let (mut after_warmup, mut end_bytes) = (0isize, 0isize);
    for step in 0..80usize {
        let added = session
            .turn(|turn| {
                for id in active.drain(..) {
                    turn.remove(id)?;
                }
                let mut next = Vec::with_capacity(12);
                for i in 0..12 {
                    let id = turn.layout_node(
                        &format!("window-row-{step}-{i}-sliding-payload"),
                        Some(root),
                        LayoutKind::Text,
                        Constraints::default(),
                        Default::default(),
                    )?;
                    turn.set_string_property(
                        id,
                        StringProperty::Label,
                        &format!("lbl-{step}-{i}"),
                    )?;
                    next.push(id);
                }
                Ok(next)
            })
            .unwrap();
        publish_and_release(&mut session);
        for &id in &added {
            max_slot = max_slot.max(id.slot);
        }
        active = added;
        let bytes = live_stats().0;
        if (20..40).contains(&step) {
            after_warmup = after_warmup.max(bytes);
        } else if step >= 60 {
            end_bytes = end_bytes.max(bytes);
        }
    }
    eprintln!(
        "Window max slot {max_slot}, live byte change after warmup {}",
        end_bytes - after_warmup
    );
    assert!(
        max_slot < 64,
        "sliding window swept high slots after burst unmount: max_slot={max_slot}"
    );
    assert!(
        end_bytes - after_warmup <= 32_768,
        "sliding window heap drifted across steps: warmup={after_warmup}, end={end_bytes}"
    );
    let reader = session.reader();
    for (i, &id) in active.iter().enumerate() {
        assert_eq!(
            reader.get(id).unwrap().text.try_string().unwrap(),
            format!("window-row-79-{i}-sliding-payload")
        );
    }
}

#[test]
fn ack_before_release_records_reclaims_empty_node_and_layout_pages() {
    let (mut session, root, _chrome) = new_session();
    let (cold_bytes, cold_allocs) = live_stats();
    let acknowledge_first = |session: &mut CoreSession| {
        let epoch = session.take_revision().unwrap().epoch;
        session.acknowledge(epoch).unwrap();
        session.release_records();
    };
    let burst = mount_rows(&mut session, root, 1_500, 0);
    acknowledge_first(&mut session);
    let (peak_bytes, _) = live_stats();
    remove_rows(&mut session, burst);
    acknowledge_first(&mut session);
    let (post_bytes, post_allocs) = live_stats();
    let peak_growth = peak_bytes - cold_bytes;
    let retained_bytes = post_bytes - cold_bytes;
    let retained_allocs = post_allocs - cold_allocs;
    eprintln!("After acknowledgement, {retained_bytes} B in {retained_allocs} allocations above idle, peak {peak_growth} B");
    assert!(
        retained_bytes * 4 < peak_growth,
        "ack-before-release retained {retained_bytes} B above cold idle (peak {peak_growth} B)"
    );
    assert!(
        retained_allocs <= 32,
        "ack-before-release leaked {retained_allocs} allocations above cold idle"
    );
}

#[test]
fn counted_order_tree_demotes_and_releases_storage_when_emptied() {
    use exact_core::order_tree::CountedOrderTree;
    let mut trees: Vec<CountedOrderTree> = (0..64).map(|_| CountedOrderTree::default()).collect();
    let (before_bytes, before_allocs) = live_stats();
    for tree in &mut trees {
        for i in 0..24u32 {
            tree.insert_at(i, SlotId::initial(i), 1).unwrap();
        }
        assert_eq!(tree.len(), 24);
        for i in 0..24u32 {
            tree.remove(SlotId::initial(i)).unwrap();
        }
        assert!(tree.is_empty());
    }
    let (after_bytes, after_allocs) = live_stats();
    assert_eq!(after_bytes - before_bytes, 0);
    assert_eq!(after_allocs - before_allocs, 0);
    for tree in &mut trees {
        tree.insert_at(0, SlotId::initial(7), 1).unwrap();
        assert_eq!(tree.select_logical(0).unwrap(), SlotId::initial(7));
    }
}
