use super::*;

#[test]
fn seeded_transfer_withdraws_pending_authority_before_a_late_worker() {
    let expired = Permission {
        deadline: std::time::Instant::now(),
        ..Default::default()
    };
    assert!(!expired.claim());
    let before = Permission::default();
    assert!(before.cancel());
    assert!(!before.claim());
    assert!(before.cancel());
    let after = Permission::default();
    assert!(after.claim());
    assert!(!after.cancel());
    assert!(!after.claim());
}

#[test]
fn seeded_transfer_rejects_a_proposal_after_the_frame_or_visit_changes() {
    let target = Target {
        node: 1,
        generation: 1,
        visit: 3,
    };
    let proposal = Event::Preview {
        id: 1,
        frame: 4,
        target,
        path: vec![],
    };
    assert!(proposal.current(4, |t| t == target));
    assert!(!proposal.current(5, |_| true));
    assert!(!proposal.current(4, |t| t.visit == 4));
}
