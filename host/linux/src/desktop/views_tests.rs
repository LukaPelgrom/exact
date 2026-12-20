use super::*;

#[test]
fn seeded_old_widget_cannot_answer_after_remount() {
    let (tx, rx) = std::sync::mpsc::channel();
    let target = Target {
        node: 5,
        visit: 1,
        generation: 3,
    };
    let retired = Arc::default();
    let old = Events::new(
        tx.clone(),
        target,
        Arc::clone(&retired),
        "owned".into(),
        #[cfg(feature = "camera")]
        Default::default(),
    );
    for _ in 0..33 {
        old.emit("entered", Some("old".into()));
    }
    let queued = rx.try_iter().collect::<Vec<_>>();
    assert_eq!(queued.len(), 32);
    old.route.lease.revoke();
    old.emit("entered", None);
    assert!(rx.try_recv().is_err());
    let new = Events::new(
        tx,
        target,
        retired.clone(),
        "owned".into(),
        #[cfg(feature = "camera")]
        Default::default(),
    );
    #[cfg(feature = "camera")]
    {
        let source = Arc::new(AtomicBool::new(true));
        let old_feed = new.clone().source(source.clone());
        old_feed.emit("scanned", Some("stale".into()));
        source.store(false, Ordering::Release);
        let Action::Child(_, stale) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert!(!stale.active());
        assert!(new.active());
    }
    new.emit("entered", Some("new".into()));
    let Action::Child(_, current) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(current.value, r#"{"args":["new"],"exact:event":"entered"}"#);
    assert!(current.active());
    for action in queued {
        assert!(matches!(action, Action::Child(_, message) if !message.active()));
    }
    retired.store(true, Ordering::Release);
    assert!(!current.active());
}
