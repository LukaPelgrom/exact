use super::{host, Engine, Verdict, VIEWPORT};

#[test]
fn date_and_time_edits_supply_the_input_event() {
    use super::super::find;
    use exact_engine_api::{Answered, Event, Question};

    let plan = contract::compile(
        r#"component App:
  state day = "2026-12-06"
  state meal = "12:30"
  action pickDay(value: string, e: InputEvent):
    let unselected = e.selectionStart == 0 && e.selectionEnd == 0 && e.selectionDirection == "none"
    if e.value == value && !e.checked && unselected && e.data == none:
      day = value
  action pickMeal(value: string, e: InputEvent):
    if e.value == value:
      meal = value
  view:
    column:
      input type="date" value=day input=pickDay aria-label="Day" testId="day"
      input type="time" value=meal change=pickMeal aria-label="Meal" testId="meal"
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    for (id, text) in [("day", "2026-12-07"), ("meal", "13:45")] {
        let node = find(&mut engine, id).unwrap();
        let edit = Event::Text {
            node,
            text: text.into(),
        };
        assert_eq!(engine.post(edit), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted, "{id}");
        assert_eq!(
            engine.sync(Question::Text { node }),
            Ok(Answered::Texts(vec![text.into()])),
            "{id}"
        );
    }
}

#[test]
fn date_and_time_controls_report_values_and_deliver_hostless_text() {
    use super::super::find;
    use exact_engine_api::{Answered, Event, Question};
    use exact_plan::Value;

    let plan = contract::compile(
        r#"component App:
  state changeDay = "2026-12-06"
  state inputDay = "2026-12-06"
  state bothDay = "2026-12-06"
  state log = ""
  state meal = "12:30"
  state overnight = "23:30"
  state mealLog = ""
  action pickChange(v: string):
    changeDay = v
  action pickInput(v: string):
    inputDay = v
  action onDateInput(v: string):
    bothDay = v
    log = "input " + v
  action onDateChange(v: string):
    log = log + " change " + v
  action onTimeInput(v: string):
    meal = v
    mealLog = "input " + v
  action onTimeChange(v: string):
    mealLog = mealLog + " change " + v
  action pickOvernight(v: string):
    overnight = v
  view:
    column:
      input type="date" value=changeDay min="2024-01-01" max="2026-12-31" change=pickChange aria-label="Change day" testId="change-day"
      input type="date" value=inputDay input=pickInput aria-label="Input day" testId="input-day"
      input type="date" value=bothDay input=onDateInput change=onDateChange aria-label="Both day" testId="both-day"
      input type="date" value=changeDay disabled=true change=pickChange aria-label="Disabled day" testId="disabled-day"
      input type="date" value=changeDay readonly=true change=pickChange aria-label="Readonly day" testId="readonly-day"
      input type="time" value=meal min="09:00" max="17:00" input=onTimeInput change=onTimeChange aria-label="Meal time" testId="meal"
      input type="time" value=overnight min="23:00" max="02:00" change=pickOvernight aria-label="Overnight" testId="overnight"
      input type="time" value=meal disabled=true change=onTimeChange aria-label="Disabled time" testId="disabled-time"
      input type="time" value=meal readonly=true change=onTimeChange aria-label="Readonly time" testId="readonly-time"
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();

    let read_text = |engine: &mut exact_core_engine::CoreEngine, id: &str| {
        let node = find(engine, id).unwrap();
        let Ok(Answered::Texts(parts)) = engine.sync(Question::Text { node }) else {
            panic!("text query failed for {id}");
        };
        parts
    };
    let send_text = |engine: &mut exact_core_engine::CoreEngine, id: &str, text: &str| {
        let node = find(engine, id).unwrap();
        assert_eq!(
            engine.post(Event::Text {
                node,
                text: text.into(),
            }),
            Verdict::Queued
        );
        engine.run()
    };

    // Initial bound ISO date and clock time values read back through Question::Text.
    assert_eq!(read_text(&mut engine, "change-day"), vec!["2026-12-06"]);
    assert_eq!(read_text(&mut engine, "meal"), vec!["12:30"]);

    // Valid ISO dates update change-only, input-only, and input+change handlers.
    assert_eq!(
        send_text(&mut engine, "change-day", "2026-12-07"),
        Verdict::Accepted
    );
    assert_eq!(
        engine.slot_by_name("changeDay"),
        Some(&Value::str("2026-12-07"))
    );
    assert_eq!(read_text(&mut engine, "change-day"), vec!["2026-12-07"]);

    // Leap day within bounds is accepted; non-leap Feb 29, malformed dates, and out-of-range
    // dates are refused without mutating state.
    assert_eq!(
        send_text(&mut engine, "change-day", "2024-02-29"),
        Verdict::Accepted
    );
    assert_eq!(read_text(&mut engine, "change-day"), vec!["2024-02-29"]);
    for bad in [
        "2026-02-29",
        "tomorrow",
        "0000-01-01",
        "2023-12-31",
        "2027-01-01",
    ] {
        assert_eq!(
            send_text(&mut engine, "change-day", bad),
            Verdict::CommitRefused,
            "date {bad:?} must be refused"
        );
    }
    assert_eq!(
        engine.slot_by_name("changeDay"),
        Some(&Value::str("2024-02-29"))
    );

    // Clearing the field delivers the empty string even with min/max bounds.
    assert_eq!(send_text(&mut engine, "change-day", ""), Verdict::Accepted);
    assert_eq!(engine.slot_by_name("changeDay"), Some(&Value::str("")));
    assert_eq!(read_text(&mut engine, "change-day"), vec![""]);

    // Input-only and input+change handlers match UIKit's input-then-change order.
    assert_eq!(
        send_text(&mut engine, "input-day", "2026-12-08"),
        Verdict::Accepted
    );
    assert_eq!(
        engine.slot_by_name("inputDay"),
        Some(&Value::str("2026-12-08"))
    );
    assert_eq!(
        send_text(&mut engine, "both-day", "2026-12-09"),
        Verdict::Accepted
    );
    assert_eq!(
        engine.slot_by_name("bothDay"),
        Some(&Value::str("2026-12-09"))
    );
    assert_eq!(
        engine.slot_by_name("log"),
        Some(&Value::str("input 2026-12-09 change 2026-12-09"))
    );

    // Disabled and readonly date controls drop typed values cleanly.
    assert_eq!(
        send_text(&mut engine, "disabled-day", "2026-12-10"),
        Verdict::Dropped
    );
    assert_eq!(
        send_text(&mut engine, "readonly-day", "2026-12-10"),
        Verdict::Dropped
    );
    assert_eq!(engine.slot_by_name("changeDay"), Some(&Value::str("")));

    // Time controls enforce canonical HH:mm syntax, min/max bounds (including overnight wrap),
    // clearing, input-then-change ordering, and disabled/readonly guards.
    assert_eq!(send_text(&mut engine, "meal", "09:00"), Verdict::Accepted);
    assert_eq!(read_text(&mut engine, "meal"), vec!["09:00"]);
    assert_eq!(
        engine.slot_by_name("mealLog"),
        Some(&Value::str("input 09:00 change 09:00"))
    );
    for bad in ["08:59", "17:01", "24:00", "9:00", "noon"] {
        assert_eq!(
            send_text(&mut engine, "meal", bad),
            Verdict::CommitRefused,
            "time {bad:?} must be refused"
        );
    }
    assert_eq!(send_text(&mut engine, "meal", ""), Verdict::Accepted);
    assert_eq!(read_text(&mut engine, "meal"), vec![""]);
    assert_eq!(
        send_text(&mut engine, "overnight", "01:30"),
        Verdict::Accepted
    );
    assert_eq!(
        send_text(&mut engine, "overnight", "12:00"),
        Verdict::CommitRefused
    );
    assert_eq!(
        send_text(&mut engine, "disabled-time", "10:00"),
        Verdict::Dropped
    );
    assert_eq!(
        send_text(&mut engine, "readonly-time", "10:00"),
        Verdict::Dropped
    );

    // Host typing helper also recognizes date and time controls.
    assert_eq!(
        engine.type_from_host("change-day", "2026-12-15".into()),
        Ok(Some(false))
    );
    assert_eq!(read_text(&mut engine, "change-day"), vec!["2026-12-15"]);
}

#[test]
fn date_input_keeps_accepted_verdict_when_change_is_refused_or_skipped() {
    use super::super::find;
    use exact_engine_api::Event;
    use exact_plan::Value;

    let plan = contract::compile(
        r#"component App:
  state day = "2026-12-06"
  state n = 1
  state log = ""
  state shown = true
  state locked = false
  state ro = false
  action editAndBreakChange(v: string):
    day = v
    n = 0.5
  action commitBroken(parts: string, v: string):
    log = "change " + parts + v
  action editAndHide(v: string):
    day = v
    shown = false
    log = "hid " + v
  action editAndDisable(v: string):
    day = v
    locked = true
    log = "disabled " + v
  action editAndReadonly(v: string):
    day = v
    ro = true
    log = "readonly " + v
  action recordChange(v: string):
    log = log + " change " + v
  view:
    column:
      input type="date" value=day input=editAndBreakChange change=commitBroken(range(n).join(",")) aria-label="Broken change" testId="broken"
      if shown:
        input type="date" value=day input=editAndHide change=recordChange aria-label="Hide on input" testId="hide"
      input type="date" value=day disabled=locked input=editAndDisable change=recordChange aria-label="Disable on input" testId="disable"
      input type="date" value=day readonly=ro input=editAndReadonly change=recordChange aria-label="Readonly on input" testId="readonly"
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();

    let send = |engine: &mut exact_core_engine::CoreEngine, id: &str, text: &str| {
        let node = find(engine, id).unwrap();
        assert_eq!(
            engine.post(Event::Text {
                node,
                text: text.into(),
            }),
            Verdict::Queued
        );
        engine.run()
    };

    // `input` commits `day` and `n = 0.5`; `change` traps on `range(0.5)`.
    // The turn must stay `Accepted` with the two committed writes and no refusal on the turn.
    assert_eq!(send(&mut engine, "broken", "2026-12-07"), Verdict::Accepted);
    assert_eq!(engine.slot_by_name("day"), Some(&Value::str("2026-12-07")));
    assert_eq!(engine.slot_by_name("n"), Some(&Value::Number(0.5)));
    assert_eq!(engine.slot_by_name("log"), Some(&Value::str("")));
    let last_turn = engine.turns(0).into_iter().last().unwrap();
    assert_eq!(last_turn.verdict, Verdict::Accepted);
    assert_eq!(last_turn.writes.len(), 2);
    assert!(engine.action_refusal(last_turn.index).is_none());

    // `input` unmounting, disabling, or making readonly skips `change` cleanly.
    assert_eq!(send(&mut engine, "hide", "2026-12-08"), Verdict::Accepted);
    assert_eq!(
        engine.slot_by_name("log"),
        Some(&Value::str("hid 2026-12-08"))
    );
    assert!(find(&mut engine, "hide").is_none());

    assert_eq!(
        send(&mut engine, "disable", "2026-12-09"),
        Verdict::Accepted
    );
    assert_eq!(
        engine.slot_by_name("log"),
        Some(&Value::str("disabled 2026-12-09"))
    );

    assert_eq!(
        send(&mut engine, "readonly", "2026-12-10"),
        Verdict::Accepted
    );
    assert_eq!(
        engine.slot_by_name("log"),
        Some(&Value::str("readonly 2026-12-10"))
    );
}
