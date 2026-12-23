use super::*;

#[test]
fn screen_reader_moves_only_offer_and_commit_known_gaps() {
    fn payload(event: GestureProgramEvent) -> String {
        let GestureProgramEvent::Commit(commit) = event else {
            panic!("expected a reorder commit");
        };
        commit.format_payload()
    }

    use ReorderStepAction::{MoveDown, MoveToList, MoveUp};
    let mut engine = Engine::new();
    let mut rt = GestureRuntime::new();
    let reorder = rt.reorder_mut();
    let (source, handles) = make_list(
        10,
        "tasks",
        Some("work"),
        0.,
        0.,
        320.,
        200.,
        0.,
        4,
        0..4,
        50.,
        100,
        200,
        &["a", "b", "c", "d"],
    );
    let (dest, _) = make_list(
        11,
        "done",
        Some("work"),
        320.,
        0.,
        320.,
        200.,
        0.,
        3,
        0..3,
        50.,
        300,
        400,
        &["e", "f", "g"],
    );
    for (count, window, expected) in [
        (3, 0..3, Some(r#"["b",null,"tasks","done"]"#)),
        (3, 0..0, None),
        (3, 1..2, Some(r#"["b","f","tasks","done"]"#)),
        (0, 0..0, Some(r#"["b",null,"tasks","done"]"#)),
    ] {
        let mut target = dest.clone();
        target.total_count = count;
        target.slots = dest.slots[window].to_vec();
        reorder.sync_lists(
            vec![source.clone(), target],
            handles.clone(),
            &mut engine,
            0.,
        );
        let offered = reorder.available_actions(201).target_lists;
        let event = reorder.step_action(201, MoveToList(11), 0., &mut engine);
        let actual = event.map(payload);
        assert_eq!(
            actual.as_deref(),
            expected,
            "unmounted destination became an append"
        );
        assert_eq!(
            offered.iter().map(|(id, _)| *id).next(),
            expected.map(|_| 11)
        );
    }
    for (mounted, up, down) in [
        (&[0, 1, 2, 3][..], true, true),
        (&[1, 2][..], false, false),
        (&[0, 1, 3][..], true, false),
        (&[1, 2, 3][..], false, true),
    ] {
        let mut list = source.clone();
        list.slots.retain(|s| mounted.contains(&s.logical_index));
        reorder.sync_lists(vec![list.clone()], handles.clone(), &mut engine, 0.);
        let actions = reorder.available_actions(201);
        assert_eq!(
            (actions.can_move_up, actions.can_move_down),
            (up, down),
            "mounted {mounted:?}"
        );
        for (action, expected) in [
            (MoveUp, up.then_some(r#"["b","a","tasks","tasks"]"#)),
            (MoveDown, down.then_some(r#"["b","d","tasks","tasks"]"#)),
        ] {
            let direct = action.in_list(&list.list_id, list.total_count, &list.slots, 101);
            assert_eq!(
                direct.map(|kind| kind.format_payload()).as_deref(),
                expected
            );
            let event = reorder.step_action(201, action, 0., &mut engine);
            assert_eq!(
                event.map(payload).as_deref(),
                expected,
                "{action:?} with {mounted:?}"
            );
        }
    }
    let mut slots = source.slots;
    assert!(MoveToList(11).in_list("tasks", 4, &slots, 101).is_none());
    assert!(MoveDown.in_list("tasks", 4, &slots, 103).is_none());
    assert!(MoveUp.in_list("tasks", 4, &slots, 100).is_none());
    assert!(MoveUp.in_list("tasks", 4, &slots, 104).is_none());
    assert_eq!(
        MoveDown
            .in_list("tasks", 4, &slots, 102)
            .unwrap()
            .format_payload(),
        r#"["c",null,"tasks","tasks"]"#
    );
    slots[3].key = slots[0].key.clone();
    assert!(MoveUp.in_list("tasks", 4, &slots, 101).is_none());
}
