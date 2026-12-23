use super::*;
use exact_engine_api::{Touch, TouchPhase};

/// Return an observed refusal for replay. A session error leaves the test unconfirmed.
pub(super) fn run(
    client: &Client,
    step: &Step,
    node: u32,
    mount: u32,
) -> Result<Option<String>, String> {
    let Step::Drag {
        target,
        dx,
        dy,
        from,
        press,
        over,
        hold,
        ..
    } = step
    else {
        unreachable!()
    };
    let measures = ["left", "top", "width", "height"].map(|key| (target.clone(), key.into()));
    let Answer::Layout(frame) = call(client, Op::Layout(measures.into()))? else {
        return Err("could not read the drag frame".into());
    };
    let [left, top, width, height]: [f64; 4] =
        frame?.try_into().map_err(|_| "missing drag frame")?;
    let (x, y) = from.unwrap_or((width / 2., height / 2.));
    for &ms in [press, over, hold].into_iter().flatten() {
        if ms < 0. || !ms.is_finite() {
            return Err("drag durations must be finite and nonnegative".into());
        }
    }
    let end = (x + dx, y + dy);
    for (phase, (x, y), delays) in [
        (TouchPhase::Down, (x, y), [None, None]),
        (TouchPhase::Move, end, [*press, *over]),
        (TouchPhase::Up, end, [*hold, None]),
    ] {
        for ms in delays.into_iter().flatten() {
            advance(client, TestClock::Advance(ms))?;
            settle(client)?;
        }
        let event = Event::Touch(Touch {
            node,
            mount,
            phase,
            offset: [x, y],
            client: [x + left, y + top],
        });
        match call(client, Op::Input(event))? {
            Answer::Verdict(Verdict::Accepted) => settle(client)?,
            Answer::Verdict(Verdict::Dropped | Verdict::CommitRefused) => {
                return Ok(Some(format!("touch {phase:?} refused on {target:?}")));
            }
            _ => return Err(format!("could not deliver touch {phase:?} to {target:?}")),
        }
    }
    Ok(None)
}
