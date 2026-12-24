use super::*;

#[test]
fn a_display_change_after_hover_reuses_clean_children() {
    let src = r#"component App:
  state visible = true
  state alternate = false
  action flip:
    visible = !visible
  action swap:
    alternate = !alternate
  view:
    column:
      for item in [1] key=item:
        if alternate:
          column:
            text "Alternative"
        else:
          column:
            Hover()
            column display=(visible ? "flex" : "none"):
              text "Panel"
            column:
              for n in range(12) key=n:
                text `Row ${n}`
      text "End"
component Hover:
  state hovered = false
  action toggle:
    hovered = !hovered
  view:
    button press=toggle testId="hover":
      text (hovered ? "inside" : "outside")
"#;
    for mixed in [false, true] {
        let input = if mixed {
            src.replace(
                "      for item",
                "      if alternate:\n        text \"Header\"\n      for item",
            )
        } else {
            src.to_string()
        };
        let p = contract::compile(&input).unwrap();
        let each = p
            .regions
            .iter()
            .find(|r| r.kind == exact_plan::RegionKind::Each)
            .unwrap();
        let when = p
            .regions
            .iter()
            .find(|r| r.arm == each.arms.iter().next() && r.parent.is_none())
            .unwrap();
        let branch = when.arms.iter().nth(1).unwrap();
        assert!(p.slots.iter().any(|s| s.owner == Some(branch)));
        let mut pair = pair(&p, crate::DYNAMIC);
        assert_eq!(
            pair[0]
                .state
                .as_ref()
                .unwrap()
                .region
                .as_ref()
                .unwrap()
                .rows
                .is_none(),
            mixed
        );
        for _ in 0..2 {
            for session in &mut pair {
                let t = session.target("hover").unwrap();
                session.dispatch(t, EventKind::Press, None).unwrap();
            }
            compare(&mut pair);
            let saved = action(&mut pair, 0);
            if mixed {
                assert!(saved >= 13, "saved {saved} nodes");
            } else {
                assert_eq!(saved, 0);
            }
            action(&mut pair, 1);
            action(&mut pair, 1);
        }
    }
}

#[test]
fn held_buttons_read_writes_and_remount_cleanly() {
    let p = contract::compile(
        r#"component App:
  state show = false
  state right = false
  state before = false
  action flip:
    show = !show
  action swap:
    right = !right
  action shift:
    before = !before
  view:
    column:
      if before:
        text "Start"
      for name in ["a", "b"] key=name:
        if right:
          column:
            text "Other"
        else:
          column:
            Counter(label=name)
            column display=(show ? "flex" : "none"):
              text "content"
      text "End"
component Counter(label: string):
  state count = 0
  state revealed = false
  action bump:
    count = count + 1
  action expose:
    revealed = !revealed
  view:
    column:
      button press=bump testId=label:
        text "add"
      button press=expose testId=`toggle-${label}`:
        text "show"
      if revealed:
        text `${count}` testId=`value-${label}`
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    fn hit(sessions: &mut [Session; 2], label: &str) {
        for s in &mut *sessions {
            let target = s.target(label).unwrap();
            s.dispatch(target, EventKind::Press, None).unwrap();
        }
        compare(sessions);
    }
    fn value(s: &Session, label: &str, expected: &str) {
        let node = s.target(label).unwrap();
        assert_eq!(s.reader().get(node).unwrap().text, expected);
    }
    hit(&mut sessions, "a");
    assert!(action(&mut sessions, 0) >= 8);
    hit(&mut sessions, "a");
    hit(&mut sessions, "toggle-a");
    value(&sessions[0], "value-a", "2");
    action(&mut sessions, 2);
    action(&mut sessions, 0);
    hit(&mut sessions, "b");
    hit(&mut sessions, "a");
    value(&sessions[0], "value-a", "3");
    for session in &mut sessions {
        let refused = session.action_with(ActionsId(0), &[], |_, _| Err(CoreFault::BudgetExceeded));
        assert!(matches!(refused, Err(ActionError::Core(_))));
    }
    compare(&mut sessions);
    hit(&mut sessions, "toggle-b");
    value(&sessions[0], "value-b", "1");
    action(&mut sessions, 1);
    assert!(sessions[0].target("a").is_none());
    action(&mut sessions, 1);
    hit(&mut sessions, "toggle-a");
    value(&sessions[0], "value-a", "0");
}

#[test]
fn a_keyed_choice_rebinds_actions_and_retries_after_a_refusal() {
    let p = contract::compile(
        r#"type Card = { key: string, source: string }
component App:
  state cards = [Card(key="a", source="l"), Card(key="b", source="r")]
  state branch = false
  state visible = true
  state extra = false
  state picked = ""
  state left = "equal"
  state right = "equal"
  action choose:
    branch = !branch
  action flip:
    visible = !visible
  action swap:
    cards = [Card(key="a", source="r"), Card(key="b", source="l")]
  action shift:
    extra = !extra
  action touch:
    right = "changed"
  action record(value: string):
    picked = value
  view:
    column:
      if extra:
        text "before"
      for card, idx in cards key=card.key:
        if branch:
          column:
            text (card.source == "l" ? left : right)
            button press=record(`first-${idx}-${card.source}`) testId=`btn-${card.key}`:
              text "hit"
            column display=(visible ? "flex" : "none"):
              text "inner"
        else:
          column:
            text (card.source == "l" ? left : right)
            button press=record(`second-${idx}-${card.source}`) testId=`btn-${card.key}`:
              text "hit"
            column display=(visible ? "flex" : "none"):
              text "inner"
      text picked
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    fn click(pair: &mut [Session; 2]) {
        for s in &mut *pair {
            let t = s.target("btn-b").unwrap();
            s.dispatch(t, EventKind::Press, None).unwrap();
        }
        compare(pair);
    }
    assert!(action(&mut sessions, 1) >= 6);
    click(&mut sessions);
    for op in [0, 2, 1, 4, 0, 3, 1, 0, 3, 0] {
        for s in &mut sessions {
            let result = s.action_with(ActionsId(op), &[], |_, _| Err(CoreFault::BudgetExceeded));
            assert!(matches!(result, Err(ActionError::Core(_))));
        }
        compare(&mut sessions);
        click(&mut sessions);
        action(&mut sessions, op);
        click(&mut sessions);
    }
}

#[test]
fn a_keyed_choice_retains_only_its_current_arm() {
    let p = contract::compile(
        r#"type Page = { id: string, title: string }
component App:
  state pages = [Page(id="a", title="A")]
  state visible = true
  state banner = false
  state alternate = false
  action flip:
    visible = !visible
  action rename:
    pages = [Page(id="a", title="Renamed")]
  action grow:
    pages = [Page(id="a", title="Renamed"), Page(id="b", title="B")]
  action reverse:
    pages = [Page(id="b", title="B"), Page(id="a", title="Renamed")]
  action empty:
    pages = []
  action before:
    banner = !banner
  action switchArm:
    alternate = !alternate
  view:
    column:
      if banner:
        text "Banner"
      for item, index in pages key=item.id:
        if alternate:
          column:
            text "Alternative"
            text index.toString()
            column display=(visible ? "flex" : "none"):
              text "Inspector"
            column:
              for n in range(13) key=n:
                text `result ${item.title} ${n}`
        else:
          column:
            text item.title testId=`name-${item.id}`
            text index.toString()
            column display=(visible ? "flex" : "none"):
              text "Panel"
            column:
              for n in range(12) key=n:
                text `${item.title} ${n}`
      text "End"
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    let saved = action(&mut sessions, 0);
    assert!(saved >= 15, "saved {saved} nodes");
    for id in [1, 0, 6, 0, 5, 0, 2, 0, 6, 0, 3, 6, 0, 5, 4, 0, 1, 0] {
        action(&mut sessions, id);
    }
}

#[test]
fn a_local_edit_skips_the_other_rows_but_rebinds_its_own_buttons() {
    let p = contract::compile(
        r#"component App:
  state pages = ["a", "b"]
  state picked = ""
  action swap:
    pages = ["b", "a"]
  action pick(label: string):
    picked = label
  view:
    column:
      for page, i in pages key=page:
        column:
          for n in [1, 2, 3] key=n:
            column:
              Counter(label=`${page}-${i}-${n}`, onPick=pick)
          text picked
      if picked == "":
        text "Waiting"
component Counter(label: string, onPick: action(string)):
  state count = 0
  action add:
    count = count + 1
  view:
    column:
      button press=add testId=`add-${label}`:
        text count.toString()
      button press=onPick(`${label}/${count}`) testId=label:
        text "pick"
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    let press = |sessions: &mut [Session; 2], name| {
        saved_nodes(sessions, |s| {
            let target = s.target(name).unwrap();
            s.dispatch(target, EventKind::Press, None).unwrap();
        })
    };
    let saved = press(&mut sessions, "add-a-0-1");
    // Five unchanged counters, each with two containers, two buttons and two labels.
    assert!(saved >= 5 * 6, "saved {saved} nodes");
    press(&mut sessions, "a-0-1");
    assert_eq!(
        sessions[0].slot_by_name("picked"),
        Some(&Value::str("a-0-1/1"))
    );
    action(&mut sessions, 0);
    press(&mut sessions, "a-1-1");
    assert_eq!(
        sessions[0].slot_by_name("picked"),
        Some(&Value::str("a-1-1/1"))
    );
}

#[test]
fn a_guarded_component_reuses_rows_until_the_enclosing_item_changes() {
    let p = contract::compile_at_tier(
        r#"component App:
  state name = "a"
  state visible = true
  state reply = ""
  action grow:
    reply = reply + "x"
  action rename:
    name = "b"
  action toggle:
    visible = !visible
  view:
    column:
      for label in [name] key=0:
        if visible:
          Page(label=label, reply=reply)
      if !visible:
        Page(label="other", reply=reply)
component Page(label: string, reply: string):
  view:
    column:
      for n in range(8) key=n:
        text `${label}-${n}` testId=`note-${n}`
      text reply
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    assert_eq!(p.component_uses.len(), 2);
    let mut sessions = pair(&p, FRAMES);
    for (id, label) in [(1, "b-0"), (2, "other-0"), (2, "b-0")] {
        assert!(action(&mut sessions, 0) >= 8);
        action(&mut sessions, id);
        let s = &sessions[0];
        assert_eq!(
            s.reader().get(s.target("note-0").unwrap()).unwrap().text,
            label
        );
    }
}

#[test]
fn an_empty_last_row_does_not_make_the_whole_page_empty() {
    let p = contract::compile(
        r#"component App:
  state visible = true
  action hide:
    visible = false
  view:
    column:
      for page in [1] key=page:
        column:
          if visible:
            column:
              for line in [0, 1] key=line:
                column:
                  if line == 0:
                    text "First" testId="first"
      if !visible:
        text "Hidden"
"#,
    )
    .unwrap();
    let mut sessions = pair(&p, crate::DYNAMIC);
    assert!(sessions[0].target("first").is_some());
    action(&mut sessions, 0);
    assert!(sessions[0].target("first").is_none());
}
