use super::*;

fn members(size: usize) -> Live {
    Live {
        stale: size,
        order: Rc::new((0..size).collect()),
        positions: Rc::new((0..size).map(Positions::One).collect()),
        by_id: (0..size)
            .map(|_| {
                Some(Rc::new(Member {
                    asked: Asked::default(),
                    value: Value::Number(0.),
                    failure: None,
                }))
            })
            .collect(),
        ..Live::default()
    }
}

#[test]
fn only_pending_calls_in_large_families_retain_blocks() {
    let mut writes = Writes::<1>::default();
    let mut out = String::new();
    let answer = |writes: &mut Writes<1>, live: &mut Live, id, value, pending| {
        let mut reply = Land::new(live);
        reply.add(live, id, value, 0);
        reply.pending = pending;
        writes.install(1, live, Box::new(reply));
    };
    let success = || Ok(Value::Number(1.));
    for (size, pending) in [(1, 0), (16, 15), (17, 0)] {
        let mut live = members(size);
        answer(&mut writes, &mut live, 0, success(), pending);
        assert!(writes.call_write(1, &live, &mut out));
        assert!(writes.0[0].is_empty());
        assert_eq!(out, format!("[1{}]", ",0".repeat(size - 1)));
    }

    let mut live = members(17);
    answer(&mut writes, &mut live, 0, success(), 16);
    assert!(writes.call_write(1, &live, &mut out));
    assert_eq!(writes.0[0][&1].len(), 2);
    let edit = Edit {
        live: members(17),
        issue: vec![],
        cancel: vec![],
    };
    writes.install(1, &mut live, Box::new(edit));
    assert!(writes.0[0].is_empty(), "edit");

    answer(&mut writes, &mut live, 0, success(), 16);
    assert!(writes.call_write(1, &live, &mut out));
    assert_eq!(writes.0[0][&1].len(), 2);
    answer(&mut writes, &mut live, 1, Err(Failure::unspecified()), 15);
    assert!(writes.0[0].is_empty(), "failure");
    assert!(!writes.call_write(1, &live, &mut out));

    for id in 1..17 {
        answer(&mut writes, &mut live, id, success(), 16 - id);
        assert!(writes.call_write(1, &live, &mut out));
        assert_eq!(writes.0[0].is_empty(), id == 16, "reply {id}");
    }
    assert_eq!(out, "[1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1]");
}

#[test]
fn one_member_delivery_touches_only_its_record() {
    for size in [8, 10_000] {
        for fail in [false, true] {
            for eager in [false, true] {
                let mut live = members(size);
                let mut reply = Land::new(&live);
                let value = if fail {
                    Err(Failure::unspecified())
                } else {
                    Ok(Value::Number(42.))
                };
                reply.add(&live, size / 2, value, 0);
                if eager {
                    let _ = reply.aggregate(&live);
                }
                Writes::<0>::default().install(0, &mut live, Box::new(reply));
                let touched = live.visited.borrow().len();
                assert_eq!(
                    (touched, live.writes.get()),
                    (if eager { size } else { 1 }, 1)
                );
                assert_eq!(live.failed(), fail);
                println!(
                    "{size} members, failure={fail}, eager={eager}, {touched} records touched, {} updated",
                    live.writes.get()
                );
            }
        }
    }
}
