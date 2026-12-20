use super::*;

#[test]
fn seeded_focus_and_window_intents_never_cross_sessions_or_replay() {
    use super::super::backend::Backend;
    use crate::Host;

    let plan = contract::compile(include_str!("../../tests/desktop/windows.contract")).unwrap();
    let open = |port: &Port| {
        let mut host: Host = Host::start_measured(
            plan.clone(),
            start(Some(port), false, "/", &mpsc::channel().0),
            (),
            (),
            (540, 480),
            api::desktop_links(),
            Box::new(crate::font::Measurer),
        )
        .unwrap();
        host.settle().unwrap();
        host.frame().unwrap();
        host
    };
    let (updates, mut events) = unbounded();
    let mut port = Port {
        files: Arc::default(),
        ticket: Ticket::default(),
        reported: 0,
        id: 1,
        url: "/".into(),
        page: true,
        workspace: None,
        updates,
    };
    let mut home = open(&port);
    home.input(Action::Active(true)).unwrap();
    home.frame().unwrap();
    assert_eq!(home.text("focus").as_deref(), Some("Active"));
    home.press(home.find("new").unwrap()).unwrap();
    home.report(&mut port);
    let Event::Update(1, 0, origin, intents) = events.try_recv().unwrap() else {
        panic!("lost window owner");
    };
    assert_eq!(origin, "/");
    let [WindowIntent::Open {
        url, reuse: false, ..
    }] = intents.as_slice()
    else {
        panic!("expected a fresh window");
    };
    assert_eq!(url, "/note");
    let mut note = open(&Port {
        files: Arc::default(),
        ticket: Ticket::default(),
        reported: 0,
        id: 2,
        url: url.to_owned(),
        page: true,
        workspace: None,
        updates: port.updates.clone(),
    });
    assert_eq!(note.text("focus").as_deref(), Some("Inactive"));
    assert!(!note.navigation.back);
    note.input(Action::Active(true)).unwrap();
    home.input(Action::Active(false)).unwrap();
    note.frame().unwrap();
    home.frame().unwrap();
    assert_eq!(home.text("focus").as_deref(), Some("Inactive"));
    assert_eq!(note.text("focus").as_deref(), Some("Active"));
    home.report(&mut port);
    assert!(events.try_recv().is_err());
    home.press(home.find("reuse").unwrap()).unwrap();
    home.report(&mut port);
    let Event::Update(1, 0, _, intents) = events.try_recv().unwrap() else {
        panic!("lost reuse request");
    };
    let [WindowIntent::Open {
        target_id: Some(id),
        reuse: true,
        ..
    }] = intents.as_slice()
    else {
        panic!("expected reuse by identity");
    };
    let (routes, _) = (exact_core_plan::ROUTES.launch)(&plan, "/").unwrap();
    assert_eq!(
        routes
            .entity_key(&note.url(), Some(true), None)
            .unwrap()
            .as_ref(),
        Some(id)
    );
    drop(home);
    note.press(note.find("edit").unwrap()).unwrap();
    note.frame().unwrap();
    assert_eq!(note.text("count").as_deref(), Some("Edits 1"));
}

#[test]
fn seeded_two_requests_from_one_commit_reuse_only_the_matched_destination() {
    let mut launch = vec![(0, "/other".to_string()), (0, "/note/1".to_string())];
    let open = |reuse| WindowIntent::Open {
        url: "/note/2".into(),
        target_id: Some("notes".into()),
        reuse,
        issued_epoch: 0,
    };
    let owns = |url: &str, target: &str| target == "notes" && url.starts_with("/note/");
    let live = BTreeMap::new();
    request(open(true), 1, &live, &mut launch, owns);
    assert_eq!(launch, [(0, "/other".into()), (0, "/note/2".into())]);
    request(open(false), 1, &live, &mut launch, owns);
    assert_eq!(
        launch,
        [
            (0, "/other".into()),
            (0, "/note/2".into()),
            (0, "/note/2".into())
        ]
    );
}

#[test]
fn seeded_guarded_windows_drop_opens_from_the_sign_out_turn() {
    for held in [false, true] {
        use super::super::backend::Backend;
        let plan = contract::compile(include_str!("../../tests/desktop/guarded.contract")).unwrap();
        let (updates, mut events) = unbounded();
        let group = Group::new(&plan);
        let ticket = group.ticket(2, 0, updates.clone());
        let opener = group.ticket(1, 0, updates.clone());
        let unopened = group.ticket(3, 0, updates.clone());
        let mut port = Port {
            files: Arc::default(),
            ticket: ticket.clone(),
            reported: 0,
            id: 2,
            url: "/note".into(),
            page: false,
            workspace: None,
            updates,
        };
        let mut host: crate::Host = crate::Host::start_measured(
            plan,
            start(Some(&port), true, "/", &mpsc::channel().0),
            (),
            (),
            (540, 480),
            api::desktop_links(),
            Box::new(crate::font::Measurer),
        )
        .unwrap();
        host.settle().unwrap();
        host.frame().unwrap();
        assert_eq!(host.text("page").as_deref(), Some("Private note"));
        host.press(host.find("fresh").unwrap()).unwrap();
        host.report(&mut port);
        let Event::Update(_, issued, _, open) = events.try_recv().unwrap() else {
            panic!("missing new window request")
        };
        assert!(matches!(
            open.as_slice(),
            [WindowIntent::Open {
                issued_epoch: 0,
                ..
            }]
        ));
        host.frame().unwrap();
        host.press(host.find("edit").unwrap()).unwrap();
        if held {
            host.hold_presentation();
        }
        let turn = ticket.enter().unwrap().unwrap();
        host.press(host.find("leave").unwrap()).unwrap();
        drop(turn);
        assert!(matches!(events.try_recv(), Ok(Event::Reset(2, 1))));
        assert!(!ticket.accepts(issued));
        assert!(opener.enter().unwrap().is_none());
        assert!(unopened.enter().unwrap().is_none());
        assert!(ticket.accepts(1));
        host.revoke().unwrap();
        assert_eq!(host.text("page").as_deref(), Some("Signed out"));
        host.frame().unwrap();
        assert_eq!(host.text("page").as_deref(), Some("Signed out"));
        assert_eq!(host.text("count").as_deref(), Some("Edits 1"));
        assert_eq!(host.text("status").as_deref(), Some("Locked"));
        assert_eq!(host.engine.seen_auth_epoch(), 1);
        host.report(&mut port);
        let Event::Update(2, 1, url, intents) = events.try_recv().unwrap() else {
            panic!("expected the issuer's new URL");
        };
        assert_eq!(url, "/login");
        assert!(intents.is_empty(), "{intents:?}");
    }
}

#[test]
fn seeded_guarded_windows_only_one_old_turn_can_commit_a_reset() {
    let plan = contract::compile(include_str!("../../tests/desktop/guarded.contract")).unwrap();
    let group = Group::new(&plan);
    let (updates, mut events) = unbounded();
    let tickets = [1, 2].map(|id| group.ticket(id, 0, updates.clone()));
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for (i, ticket) in tickets.iter().enumerate() {
            let group = &group;
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                if let Some(_turn) = ticket.enter().unwrap() {
                    group.app.broadcast_fence(i as u64 + 1, "/login".into());
                }
            });
        }
    });
    let Event::Reset(id, 1) = events.try_recv().unwrap() else {
        panic!("no reset registered")
    };
    assert!(events.try_recv().is_err());
    assert_eq!(group.app.auth_epoch(), 1);
    assert!(tickets[id as usize - 1].accepts(1));
    assert!(tickets[2 - id as usize].retired());
}
