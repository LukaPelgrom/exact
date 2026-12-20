use super::*;
use crate::answer::{Mail, Mailbox};
use exact_engine_carrier::Answered;
use std::os::unix::fs::PermissionsExt;

#[test]
#[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
fn seeded_retired_query_worker_cannot_cancel_a_queued_reload() {
    let probe = Probe::default();
    let (close, mut rx) = futures_channel::mpsc::unbounded();
    probe.arm(close.clone());
    let (queries, thread) = Queries::observed("unused".into(), probe.clone()).unwrap();
    let mut ready = probe.when_ready();
    drop(queries);
    thread.join().unwrap();
    // The child can report EOF after the window has queued reload.
    probe.fail();
    probe.arm(close);
    assert!(rx.try_recv().is_err());
    assert!(ready.try_recv().is_err());
    assert!(!probe.healthy());
}

#[test]
#[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
fn seeded_signed_drawing_needs_a_frame_and_a_responding_worker() {
    for (answered, drawn, failed) in [
        (false, true, false),
        (true, false, false),
        (true, true, true),
        (true, true, false),
    ] {
        let probe = Probe::default();
        let (close, mut rx) = futures_channel::mpsc::unbounded();
        probe.arm(close);
        if answered {
            probe.answered();
        }
        if drawn {
            probe.drawn();
        }
        if failed {
            probe.fail();
        }
        assert_eq!(probe.healthy(), answered && drawn && !failed);
        assert_eq!(rx.try_recv().is_ok(), failed);
    }
}

#[test]
#[cfg(all(feature = "signed-network", feature = "vulkan-canvas"))]
fn seeded_entry_station_picker_can_present_the_map_after_the_health_interval() {
    let probe = Probe::default();
    probe.answered();
    let mut ready = probe.when_ready();
    assert_eq!(ready.try_recv(), Ok(None));
    probe.drawn();
    assert_eq!(ready.try_recv(), Ok(Some(())));
    assert!(probe.healthy());

    let map = Probe::default();
    map.drawn();
    let mut ready = map.when_ready();
    assert_eq!(ready.try_recv(), Ok(None));
    map.answered();
    assert_eq!(ready.try_recv(), Ok(Some(())));
    map.fail();
    assert!(!map.healthy());
}

#[test]
fn seeded_worker_rejects_a_duplicate_and_recovers_after_eof() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("serve");
    let line = |key| {
        let result = Answered {
            key,
            reply: Reply::Called(Ok(vec![key as u8])),
        };
        serde_json::to_string(&result).unwrap()
    };
    let script = format!(
        r#"#!/bin/sh
while read -r call; do
    case "$call" in
        *'"key":1,'*|*'"key":2,'*) echo 'exact-carrier {}' ;;
        *'"key":3,'*) exit 1 ;;
        *'"key":4,'*) echo 'exact-carrier {}' ;;
        *) exit 2 ;;
    esac
done
"#,
        line(1),
        line(4)
    );
    std::fs::write(&file, script).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
    let (mut worker, supervisor) = Queries::start(file).unwrap();
    let mailbox = Arc::new(Mailbox::default());
    let (send, hear) = mpsc::channel();
    mailbox.wake_with(Box::new(move || send.send(()).unwrap()));
    for key in 1..=4 {
        worker.call("test", &[], Answer::to(key, mailbox.clone()));
        hear.recv_timeout(Duration::from_secs(3)).expect("answer");
        let mail = mailbox.take();
        let [Mail::Called(returned, reply)] = mail.as_slice() else {
            panic!("expected a single reply");
        };
        assert_eq!(*returned, key);
        match key {
            2 => assert!(reply.as_ref().unwrap_err().message.contains("unexpected")),
            3 => assert!(reply.as_ref().unwrap_err().message.contains("closed")),
            _ => assert_eq!(reply.as_ref().unwrap(), &[key as u8]),
        }
    }
    drop(worker);
    supervisor.join().unwrap();
    assert!(mailbox.take().is_empty());
}
