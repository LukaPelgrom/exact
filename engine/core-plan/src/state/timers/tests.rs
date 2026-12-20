use super::*;
use crate::{boot_linked, Constraints, PlanRef, DYNAMIC};

#[test]
fn frame_timer_uses_frame_interval_across_init_gate_step_and_live_reschedule() {
    let compiled = contract::compile(
        r#"component App
  state ticks = 0
  state active = false
  action tick
    ticks = ticks + 1
  action enable
    active = true
  task pulse mount
    every(100, tick)
  task gated when active
    every(100, tick)
  view
    text `${ticks.toString()}`
"#,
    )
    .unwrap();
    let plan = Plan::decode(&compiled.encode()).unwrap();
    let start_ms = 1_000.0;
    let mut session = boot_linked::<true, { u32::MAX }>(
        &plan,
        1,
        Constraints::new(320, 240),
        "/",
        start_ms,
        DYNAMIC,
    )
    .unwrap();

    // Frame-timer plan admission is gated separately; rewrite the booted rows to `every(frame)`
    // (`frame = true`, `interval_ms = 0`) to exercise `init`, `gate_step`, `step`, and
    // `reschedule_live_due` directly.
    {
        let p = PlanRef::make_mut(&mut session.plan);
        for row in &mut p.timers {
            row.frame = true;
            row.interval_ms = 0;
        }
    }
    {
        let p = session.plan.clone();
        let state = session.state.as_mut().unwrap();
        let questions = BTreeMap::new();
        init::<true>(&p, exact_core_eval::lower, state, &questions).unwrap();
        assert!((state.timers[0].next_ms - (start_ms + FRAME_MS)).abs() < 1e-9);
        assert!(!state.timers[1].armed);
    }

    let enable = session
        .plan
        .actions
        .iter()
        .position(|a| session.plan.str(a.name) == "enable")
        .unwrap();
    session.advance(5.0).unwrap();
    session
        .invoke(
            exact_plan::ActionsId(enable as u32),
            &[],
            Context::default(),
            |_, _| Ok(()),
        )
        .unwrap();
    {
        let state = session.state.as_ref().unwrap();
        assert!(state.timers[1].armed);
        assert!((state.timers[1].next_ms - (start_ms + 5.0 + FRAME_MS)).abs() < 1e-9);
    }

    let nominal = session.state.as_ref().unwrap().timers[0].next_ms;
    session.advance(FRAME_MS).unwrap();
    step(&mut session, 0, true, nominal).unwrap();
    let after_step = session.state.as_ref().unwrap().timers[0].next_ms;
    assert!(
        (after_step - (nominal + FRAME_MS)).abs() < 1e-9,
        "after_step={after_step}, expected={}",
        nominal + FRAME_MS
    );

    let done = nominal + FRAME_MS * 1.5;
    session.reschedule_live_due(crate::Due::Timer(0), nominal, done, nominal);
    let state = session.state.as_ref().unwrap();
    let rescheduled = state.timers[0].next_ms;
    assert!(
        (rescheduled - (nominal + 2.0 * FRAME_MS)).abs() < 1e-9,
        "rescheduled={rescheduled}, expected={}",
        nominal + 2.0 * FRAME_MS
    );
    assert_eq!(
        due(&state.timers[..1], &session.plan, false),
        Some((rescheduled, 0))
    );
}

#[test]
fn virtual_frame_hits_exact_100ms_and_1000ms_boundaries_matching_lean() {
    // Lean `virtualFrame base k = base + k * 1000 / 60`: 6 virtual frames land at exact
    // `base + 100.0 ms` and 60 virtual frames land at exact `base + 1000.0 ms`, with zero
    // accumulated drift unlike repeated `+= 1000.0 / 60.0` (`LLP 1258.003` D3).
    assert_eq!(virtual_frame(0.0, 6), 100.0);
    assert_eq!(virtual_frame(0.0, 60), 1000.0);
    assert_eq!(virtual_frame(125.0, 6), 225.0);
    assert_eq!(virtual_frame(125.0, 60), 1125.0);
    assert!(virtual_frame(0.0, 1) > 16.666 && virtual_frame(0.0, 1) < 16.667);

    // `every(frame)` shares the exact `100.0 ms` boundary with `after(100, stop)`, ordered
    // by declaration order (`frame` at index 0 fires its 6th tick before `stop` at index 1
    // closes its gate; matching `semantics/corpus/timers/frame-and-after.contract`).
    let compiled = contract::compile(
        r#"component App:
  state running = true
  state frames = 0
  state log = ""
  action tick:
    frames = frames + 1
  action stop:
    running = false
    log = `${frames}`
  task f when running:
    every(frame, tick)
  task cutoff mount:
    after(100, stop)
  view:
    text `${frames}:${log}` testId="out"
"#,
    )
    .unwrap();
    let plan = Plan::decode(&compiled.encode()).unwrap();
    let mut session =
        boot_linked::<true, { u32::MAX }>(&plan, 1, Constraints::new(320, 240), "/", 0.0, DYNAMIC)
            .unwrap();
    let target = 250.0;
    while let Some((at, _)) = session.due().filter(|(at, _)| *at <= target) {
        let delta = (at - session.now()).max(0.0);
        if delta > 0.0 {
            session.advance(delta).unwrap();
        }
        session.run_due().unwrap();
    }
    let rem = (target - session.now()).max(0.0);
    if rem > 0.0 {
        session.advance(rem).unwrap();
    }
    assert_eq!(session.slot_by_name("frames"), Some(&Value::Number(6.0)));
    assert_eq!(session.slot_by_name("log"), Some(&Value::str("6")));
    assert_eq!(session.due(), None);
}

#[test]
fn reschedule_live_due_preserves_rekeyed_repeating_timer_phase() {
    let compiled = contract::compile(
        r#"component App
  state phase = 0
  action tick
    phase = phase + 1
  task pulse key=phase
    every(1000, tick)
  view
    text `${phase.toString()}`
"#,
    )
    .unwrap();
    let plan = Plan::decode(&compiled.encode()).unwrap();
    let mut session =
        boot_linked::<true, { u32::MAX }>(&plan, 1, Constraints::new(320, 240), "/", 0.0, DYNAMIC)
            .unwrap();
    assert_eq!(session.due(), Some((1000.0, crate::Due::Timer(0))));

    // Fire the initial 1000ms deadline late at 1950ms; `tick` increments `phase`,
    // re-keying `pulse` so its next beat must anchor at done + 1000 = 2950ms.
    session.advance(1950.0).unwrap();
    let _ = session.run_due_at(true, 1950.0).unwrap();
    assert_eq!(session.due(), Some((2950.0, crate::Due::Timer(0))));

    session.reschedule_live_due(crate::Due::Timer(0), 1000.0, 1950.0, 1950.0);
    assert_eq!(
            session.due(),
            Some((2950.0, crate::Due::Timer(0))),
            "re-keyed repeating timer must remain at done + interval (2950), not old phase beat_after (2000)"
        );
}

#[test]
fn computed_after_delay_is_read_at_arm_and_rearm_and_refuses_a_bad_value() {
    let compiled = contract::compile(
        r#"component App:
  state attempt = 0
  state delayMs = 0
  state scale = 1
  state fired = 0
  action tick:
    fired = attempt
    attempt = attempt + 1
  action schedule(ms: number, keyValue: number, divisor: number):
    scale = divisor
    delayMs = ms
    attempt = keyValue
  task retry when attempt > 0 key=attempt:
    after(delayMs / scale, tick)
  view:
    text fired.toString()
"#,
    )
    .unwrap();
    let plan = Plan::decode(&compiled.encode()).unwrap();
    let mut session = boot_linked::<true, { u32::MAX }>(
        &plan,
        1,
        Constraints::new(320, 240),
        "/",
        1000.0,
        DYNAMIC,
    )
    .unwrap();
    let id = plan
        .actions
        .iter()
        .position(|a| plan.str(a.name) == "schedule")
        .unwrap();
    let arm = |session: &mut Session<true, { u32::MAX }>, ms, key, divisor| {
        session.action(
            exact_plan::ActionsId(id as u32),
            &[
                Value::Number(ms),
                Value::Number(key),
                Value::Number(divisor),
            ],
        )
    };
    let schedule = |s: &mut Session<true, { u32::MAX }>, ms, key| arm(s, ms, key, 1.0);
    assert_eq!(session.due(), None);
    schedule(&mut session, 250.0, 1.0).unwrap();
    session.advance(100.0).unwrap();
    // Zero is harmless until the next arm. Changing the delay alone keeps the deadline.
    schedule(&mut session, 0.0, 1.0).unwrap();
    assert_eq!(session.due(), Some((1250.0, crate::Due::Timer(0))));
    schedule(&mut session, 800.0, 2.0).unwrap();
    for (ms, divisor) in [
        (0.0, 1.0),
        (-1.0, 1.0),
        (1.5, 1.0),
        (0.0, 0.0),
        (1.0, 0.0),
        (4294967296.0, 1.0),
    ] {
        assert!(matches!(
            arm(&mut session, ms, 3.0, divisor),
            Err(ActionError::TaskInterval)
        ));
        assert_eq!(session.slot_by_name("attempt"), Some(&Value::Number(2.0)));
        assert_eq!(session.slot_by_name("delayMs"), Some(&Value::Number(800.0)));
        assert_eq!(session.due(), Some((1900.0, crate::Due::Timer(0))));
    }
    session.advance(800.0).unwrap();
    session.run_due().unwrap();
    assert_eq!(session.slot_by_name("fired"), Some(&Value::Number(2.0)));
    assert_eq!(session.due(), Some((2700.0, crate::Due::Timer(0))));
    schedule(&mut session, 0.0, 0.0).unwrap();
    assert_eq!(session.due(), None);
    schedule(&mut session, 1.0, 3.0).unwrap();
    assert_eq!(session.due(), Some((1901.0, crate::Due::Timer(0))));
    schedule(&mut session, 4294967295.0, 4.0).unwrap();
    assert_eq!(
        session.due(),
        Some((1900.0 + 4294967295.0, crate::Due::Timer(0)))
    );
}

#[test]
fn timers_sharing_a_gate_reuse_its_read_set() {
    let allocations = |count| {
        let mut source = String::from(
            "component App\n  state active = false\n  action enable\n    active = true\n",
        );
        for i in 0..count {
            source.push_str(&format!(
                "  task pulse{i} when active\n    every(100, enable)\n"
            ));
        }
        source.push_str("  view\n    text \"Ready\"\n");
        let p = contract::compile(&source).unwrap();
        let s = crate::boot(&p, 1, Constraints::new(320, 240)).unwrap();
        let state = s.state.as_ref().unwrap();
        assert_eq!(state.timers.len(), count);
        crate::state::work_tests::allocations(|| {
            let updates = gate_step::<true>(&p, state, &BTreeMap::new(), None, 0.).unwrap();
            assert!(updates.is_empty());
        })
    };
    let one = allocations(1);
    let many = allocations(32);
    assert!(
        many < 32 * one,
        "{one} allocations for one gate, {many} for 32"
    );
}
