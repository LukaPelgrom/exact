//! Compare a keyed retry with the same deadlines expressed as literal tasks.

use crate::exact_runner::{Event, Kernel, Runner, Value};
use exact_plan::Plan;

fn boot(source: &str) -> Runner {
    let plan = contract::compile(source).unwrap();
    Runner::boot(
        Plan::decode(&plan.encode()).unwrap(),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

const LADDER: &str = "component App
  state attempt = 0
  state log = \"\"
  action reconnect
    log = `${log}${attempt.toString()},`
    attempt = attempt + 1
  task sseRetry250 when attempt == 0 key=attempt
    after(250, reconnect)
  task sseRetry500 when attempt == 1 key=attempt
    after(500, reconnect)
  task sseRetry1000 when attempt == 2 key=attempt
    after(1000, reconnect)
  task sseRetry2000 when attempt == 3 key=attempt
    after(2000, reconnect)
  task sseRetry5000 when attempt == 4 key=attempt
    after(5000, reconnect)
  view
    text log testId=\"log\"
";

const COMPUTED: &str = include_str!("../../../../semantics/corpus/timers/reconnect.contract");

fn press(runner: &mut Runner, id: &str) -> Result<(), String> {
    let kernel = runner.kernel();
    let view = kernel
        .node_by_key(kernel.find_by_test_id(id)[0])
        .unwrap()
        .id;
    runner.dispatch(view, Event::Press).map(|_| ())
}

#[test]
fn closing_and_reopening_the_gate_restarts_the_delay() {
    let mut runner = boot(COMPUTED);
    runner.advance(100.0).unwrap();
    press(&mut runner, "pause").unwrap();
    assert_eq!(runner.timer_due_ms(), None);
    runner.advance(300.0).unwrap();
    press(&mut runner, "resume").unwrap();
    press(&mut runner, "edit").unwrap();
    assert_eq!(runner.timer_due_ms(), Some(550.0));
    runner.advance(550.0).unwrap();
    assert_eq!(runner.slot("log"), Some(&Value::str("0,")));
    assert_eq!(runner.timer_due_ms(), Some(1050.0));
}

#[test]
fn both_interval_endpoints_arm_and_fire() {
    let mut runner = boot(COMPUTED);
    let max = f64::from(u32::MAX);
    press(&mut runner, "maximum").unwrap();
    assert_eq!(runner.timer_due_ms(), Some(max));
    runner.advance(max).unwrap();
    press(&mut runner, "minimum").unwrap();
    assert_eq!(runner.timer_due_ms(), Some(max + 1.0));
    runner.advance(max + 1.0).unwrap();
    assert_eq!(runner.slot("log"), Some(&Value::str("1,3,")));
}

#[test]
fn invalid_delays_refuse_the_arm_and_keep_the_old_deadline() {
    let mut accepted = Vec::new();
    for id in [
        "zero", "negative", "fraction", "nan", "infinity", "overflow",
    ] {
        let mut runner = boot(COMPUTED);
        runner.advance(100.0).unwrap();
        if press(&mut runner, id).is_ok() {
            accepted.push(id);
            continue;
        }
        assert_eq!(runner.slot("attempt"), Some(&Value::Number(0.0)), "{id}");
        assert_eq!(runner.slot("delayMs"), Some(&Value::Number(250.0)), "{id}");
        assert_eq!(runner.slot("divisor"), Some(&Value::Number(1.0)), "{id}");
        assert_eq!(runner.timer_due_ms(), Some(250.0), "{id}");
    }
    assert!(accepted.is_empty(), "accepted {accepted:?}");
}

#[test]
fn known_invalid_delays_fail_even_behind_a_closed_gate() {
    let mut accepted = Vec::new();
    for delay in [
        "0",
        "-1",
        "1.5",
        "0 / 0",
        "1 / 0",
        "4294967295 + 1",
        "bad(3)",
        "floor(0.5)",
        "tooLong",
    ] {
        let app = format!(
            "fn bad(x: number) -> number = x - 4\n{}",
            COMPUTED
                .replace("state enabled = true", "state enabled = false")
                .replace(
                    "  action reconnect:",
                    "  derive tooLong = 4294967296\n  action reconnect:"
                )
                .replace("delayMs / divisor", delay)
        );
        match contract::compile(&app) {
            Ok(_) => accepted.push(delay),
            Err(e) => assert_eq!(e.id, "lower-timer-interval", "{delay}: {e:?}"),
        }
    }
    assert!(accepted.is_empty(), "accepted {accepted:?}");
}

#[test]
fn a_computed_delay_arms_at_the_deadlines_the_literal_ladder_does() {
    let mut ladder = boot(LADDER);
    let mut computed = boot(COMPUTED);
    for deadline in [250.0, 750.0, 1750.0, 3750.0, 8750.0] {
        assert_eq!(computed.timer_due_ms(), Some(deadline));
        assert_eq!(ladder.timer_due_ms(), Some(deadline));
        ladder.advance(deadline).unwrap();
        computed.advance(deadline).unwrap();
    }
    for runner in [ladder, computed] {
        assert_eq!(runner.timer_due_ms(), None);
        assert_eq!(runner.slot("log"), Some(&Value::str("0,1,2,3,4,")));
    }
}

#[test]
fn only_the_computed_task_uses_the_delay_table() {
    let plan = contract::compile(COMPUTED).unwrap();
    assert_eq!(plan.timers.len(), 1);
    assert_eq!(plan.timer_delays.len(), 1);
    assert_eq!(plan.timer_delays[0].timer.0, 0);
    assert_eq!(plan.timers[0].interval_ms, 0);
    assert!(plan.timers[0].once && plan.timers[0].keyed);
    let ladder = contract::compile(LADDER).unwrap();
    assert_eq!(ladder.timers.len(), 5);
    assert!(ladder.timer_delays.is_empty());
}

#[test]
fn a_computed_delay_that_reads_the_clock_is_refused() {
    for (input, via) in [
        ("performanceNow()", ""),
        ("later()", " through `fn later`"),
        ("delayMs", " through `delayMs`"),
    ] {
        let error = contract::compile(&format!(
            "fn later() -> number = performanceNow()
component App:
  state attempt = 0
  derive delayMs = later()
  action reconnect:
    attempt = attempt + 1
  task retry when attempt < 5 key=attempt:
    after({input}, reconnect)
  view:
    text attempt.toString()
",
        ))
        .unwrap_err();
        assert_eq!(error.id, "analyze-task-delay-clock");
        assert!(
            error
                .message
                .contains(&format!("reads `performanceNow()`{via}.")),
            "{}",
            error.message
        );
    }
}

#[test]
fn a_computed_delay_that_is_not_a_number_is_refused() {
    let error = contract::compile(
        "component App
  state delayMs = \"250\"
  state attempt = 0
  action reconnect
    attempt = attempt + 1
  task retry when attempt < 5 key=attempt
    after(delayMs, reconnect)
  view
    text attempt.toString()
",
    )
    .unwrap_err();
    assert_eq!(error.id, "type-timer");
    assert_eq!(error.message, "a task needs a number of milliseconds");
}

#[test]
fn computed_delay_requires_a_gated_or_keyed_one_shot_on_decode() {
    use exact_plan::{table_id, PlanError};
    let plan = contract::compile(COMPUTED).unwrap();
    assert!(matches!(
        Plan::decode_admitted::<{ table_id::BASE_MASK }>(&plan.encode()),
        Err(PlanError::UnadmittedTable {
            id: table_id::TIMER_DELAYS,
            ..
        })
    ));
    let reject = |change: fn(&mut Plan)| {
        let mut invalid = plan.clone();
        change(&mut invalid);
        assert_eq!(
            Plan::decode(&invalid.encode()),
            Err(PlanError::TimerDelay { timer: 0 })
        );
    };
    reject(|p| p.timers[0].once = false);
    reject(|p| {
        p.timers[0].gated = false;
        p.timers[0].keyed = false;
    });
    reject(|p| p.timers[0].interval_ms = 1);
    reject(|p| p.timer_delays.push(p.timer_delays[0].clone()));
}
