use super::*;

#[test]
fn seeded_a_queued_call_reuses_the_vm_and_an_idle_call_can_resume() {
    let (send, recv) = mpsc::sync_channel(1);
    send.send(1).unwrap();
    let limit = Duration::ZERO;
    assert_eq!(
        after_turn(&recv, limit, || panic!("released during a burst")),
        Some(1)
    );
    assert_eq!(after_turn(&recv, limit, || send.send(2).unwrap()), Some(2));
    drop(send);
    assert_eq!(
        after_turn(&recv, limit, || panic!("released during teardown")),
        None
    );
}
