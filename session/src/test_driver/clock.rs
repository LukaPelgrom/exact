use super::{advance, call, wait, Answer, Client, Op, TestClock, Until};
use std::collections::BTreeMap;

pub(super) fn settle(client: &Client) -> Result<BTreeMap<String, usize>, String> {
    let mut rounds = 0;
    loop {
        super::settle(client)?;
        let Answer::TestDeadline(schedule) = call(client, Op::TestDeadline)? else {
            return Err("the session did not return its next deadline".into());
        };
        let schedule = schedule?;
        let Some(next) = schedule.next.filter(|d| d.at_ms <= d.now_ms + 1.) else {
            return Ok(schedule.held_sends);
        };
        if rounds == 16 {
            return Err(format!(
                "After {rounds} rounds of `clock settle`, work is still due within 1 ms. Use `clock +N` to advance explicitly."
            ));
        }
        let by_ms = (next.at_ms - next.now_ms).max(0.);
        advance(client, TestClock::Advance(by_ms))?;
        rounds += 1;
    }
}

/// The parser writes the scalar as JSON. It can itself contain ` == ` or ` within `.
pub(super) fn until(client: &Client, arg: &str) -> Result<(), String> {
    use crate::api::TestValue;

    let (path, rest) = arg
        .strip_prefix("until state ")
        .and_then(|s| s.split_once(" == "))
        .ok_or("`clock until` takes `state <path> == <literal> within <ms>`")?;
    let (literal, bound) = rest
        .rsplit_once(" within ")
        .ok_or("missing `within <ms>`")?;
    let within_ms = bound
        .parse::<u64>()
        .ok()
        .filter(|ms| (1..=3_600_000).contains(ms))
        .ok_or("`within` takes positive whole milliseconds up to an hour")?;
    let expected = match serde_json::from_str(literal) {
        Ok(serde_json::Value::Null) => TestValue::None,
        Ok(serde_json::Value::Bool(b)) => TestValue::Bool(b),
        Ok(serde_json::Value::String(s)) => TestValue::Text(s),
        Ok(serde_json::Value::Number(n)) => {
            TestValue::Number(n.as_f64().ok_or("expected a finite number")?)
        }
        _ => return Err("`clock until state` needs a scalar literal".into()),
    };

    // The session checks on admission, on committed turns and at the wall-clock bound.
    // Posting a clock event here would fire app timers while the test waits.
    let until = Until::TestState {
        path: path.into(),
        expected,
    };
    wait(client, until, within_ms).map_err(|why| format!("clock {arg}: {why}"))
}
