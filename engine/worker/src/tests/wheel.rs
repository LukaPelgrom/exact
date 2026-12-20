use super::*;

fn wheel(target: Target, run: u64, value: &str) -> Event {
    native(target, NativeEvent::Wheel, run, value)
}

#[test]
fn wheel_burst_sums_every_delta_and_keeps_the_last_accepted_arrival() {
    check_burst("0,5,changed,1");
    check_burst("1,5,none,0");
}

fn check_burst(fields: &str) {
    let times = (1..=256).map(f64::from).chain([f64::NAN]);
    let (worker, release, log) = held_clock_worker(2, times);
    let tick = |n| {
        wheel(
            Target::new(n, 7, 1),
            0,
            &format!("{n},2,-0.125,0.75,{fields}"),
        )
    };
    let (first, replaced) = worker.post_pointer_coalesced(tick(1)).unwrap();
    assert!(!replaced);
    for i in 2..=256 {
        assert_eq!(worker.post_pointer_coalesced(tick(i)), Ok((first, true)));
    }
    assert_eq!(
        worker.post_pointer_coalesced(tick(257)),
        Err(Verdict::AppRefused)
    );
    assert_eq!(worker.acknowledge(ack(1)), Ok(first + 1));
    release.send(()).unwrap();
    barrier(&worker);
    let total = wheel(
        Target::new(256, 7, 1),
        0,
        &format!("256.0,2.0,-32.0,192.0,{fields}"),
    );
    assert_eq!(
        log.try_iter().collect::<Vec<_>>(),
        [format!("256 {total:?}"), "ack 1".into()]
    );
}

#[test]
fn wheel_runs_stop_at_phase_target_and_input_boundaries() {
    let h = harness(64, true, Seed::None);
    let mut sequence = h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let t = Target::new(4, 7, 1);
    let tick = "1,2,-3,4,0,0,changed,0";
    let changed = wheel(t, 0, tick);
    let mut inputs = vec![];
    for phase in ["began", "ended", "cancelled", "mayBegin"] {
        let edge = wheel(t, 0, &format!("1,2,0,0,0,0,{phase},0"));
        inputs.extend([edge.clone(), edge, changed.clone()]);
    }
    for boundary in [
        wheel(Target::new(4, 7, 2), 0, tick),
        wheel(t, 1, tick),
        wheel(t, 0, "1,2,-3,4,0,0,changed,1"),
        wheel(t, 0, "1,2,-3,4,1,0,changed,0"),
        wheel(t, 0, "1,2,-3,4,0,1,changed,0"),
        wheel(t, 0, "1,2,NaN,4,0,0,changed,0"),
        native(t, NativeEvent::Key, 1, "a"),
        Event::Press { node: 7 },
    ] {
        inputs.extend([boundary, changed.clone()]);
    }
    inputs.push(wheel(Target::new(3, 7, 1), 0, tick));
    let mouse = "1,2,-3,4,1,0,none,0";
    let discrete = wheel(t, 0, mouse);
    inputs.push(discrete.clone());
    for boundary in [
        wheel(Target::new(4, 7, 2), 0, mouse),
        wheel(t, 1, mouse),
        wheel(t, 0, "1,2,-3,4,1,0,changed,0"),
        native(t, NativeEvent::Key, 1, "a"),
    ] {
        inputs.extend([boundary, discrete.clone()]);
    }
    for fields in ["0,0,none,0", "1,0,none,1"] {
        let edge = wheel(t, 0, &format!("1,2,-3,4,{fields}"));
        inputs.extend([edge.clone(), edge, discrete.clone()]);
    }
    inputs.push(wheel(Target::new(3, 7, 1), 0, mouse));
    for event in &inputs {
        sequence += 1;
        assert_eq!(
            h.worker.post_pointer_coalesced(event.clone()),
            Ok((sequence, false)),
            "{event:?}"
        );
    }
    h.release.send(()).unwrap();
    barrier(&h.worker);
    let expected = std::iter::once(Event::Back)
        .chain(inputs)
        .map(|event| format!("{event:?}"));
    assert!(h.log.try_iter().eq(expected));
}

#[test]
fn scroll_coalesce_interleaved_wheel_burst() {
    check_triplets("1,0,none,0");
    check_triplets("0,0,changed,0");
}

fn check_triplets(fields: &str) {
    let (worker, release, log) = held_clock_worker(64, (1..).map(f64::from));
    let tick = |node, value: &str| wheel(Target::new(4, node, 1), 3, value);
    for i in 0..256 {
        for (node, sequence) in [(7, 1), (8, 2)] {
            let event = tick(node, &format!("{i},2,0,-3,{fields}"));
            assert_eq!(worker.post_pointer_coalesced(event), Ok((sequence, i > 0)));
        }
        assert_eq!(worker.post_scroll_or_wake(motion(1, 4, i.into())), Ok(3));
        assert_eq!(worker.mailbox.shared.state.lock().unwrap().queue.len(), 3);
    }
    release.send(()).unwrap();
    barrier(&worker);
    let summed = |node| tick(node, &format!("255.0,2.0,0.0,-768.0,{fields}"));
    assert_eq!(
        log.try_iter().collect::<Vec<_>>(),
        [
            format!("766 {:?}", summed(7)),
            format!("767 {:?}", summed(8)),
            format!("768 {:?}", motion(1, 4, 255.)),
        ]
    );
}

#[test]
fn interleaved_motion_stops_at_a_press_or_scroll_completion() {
    let (worker, release, _log) = held_clock_worker(64, (1..).map(f64::from));
    let target = Target::new(4, 7, 1);
    let (record, value) = scroll_observation(1, 1, target, 90., 900., true);
    let tick = || wheel(target, 3, "1,2,0,-3,0,0,changed,0");
    for edge in [Event::Press { node: 7 }, Event::Observed { record, value }] {
        let (first, _) = worker.post_pointer_coalesced(moved(7, 1)).unwrap();
        worker.post_pointer_coalesced(tick()).unwrap();
        worker.post_scroll_coalesced(motion(1, 4, 2.)).unwrap();
        assert_eq!(
            worker.post_pointer_coalesced(moved(7, 3)),
            Ok((first, true))
        );
        let boundary = match edge {
            Event::Press { .. } => worker.post(edge),
            _ => worker.post_scroll_coalesced(edge),
        }
        .unwrap();
        assert_eq!(
            worker.post_pointer_coalesced(tick()),
            Ok((boundary + 1, false))
        );
        assert_eq!(
            worker.post_pointer_coalesced(moved(7, 4)),
            Ok((boundary + 2, false))
        );
        assert_eq!(
            worker.post_scroll_coalesced(motion(1, 4, 5.)),
            Ok(boundary + 3)
        );
    }
    release.send(()).unwrap();
    barrier(&worker);
}

#[test]
fn wheel_boundaries_on_another_listener_end_the_motion_tail() {
    let (worker, release, _log) = held_clock_worker(64, (1..).map(f64::from));
    let a = Target::new(4, 7, 1);
    let b = Target::new(4, 8, 1);
    let changed = "1,2,0,-3,0,0,changed,0";
    for edge in [
        wheel(b, 4, changed),
        wheel(b, 3, "1,2,0,0,0,0,ended,0"),
        wheel(b, 3, "1,2,0,-3,0,1,changed,0"),
        native(b, NativeEvent::HistorySwipe, 3, "1,2,0.5,changed,back"),
    ] {
        worker.post_pointer_coalesced(wheel(a, 3, changed)).unwrap();
        let (boundary, _) = worker.post_pointer_coalesced(edge).unwrap();
        worker.post_scroll_or_wake(motion(1, 4, 10.)).unwrap();
        assert_eq!(
            worker.post_pointer_coalesced(wheel(a, 3, changed)),
            Ok((boundary + 2, false))
        );
        worker.post(Event::Back).unwrap();
    }
    release.send(()).unwrap();
    barrier(&worker);
}

const TICK: &str = "1,2,0,-3,0,0,changed,0";

fn listener(node: u32) -> Event {
    wheel(Target::new(4, node, 1), 3, TICK)
}

fn stepped_worker() -> (
    Worker<Probe>,
    mpsc::Sender<()>,
    Receiver<String>,
    mpsc::Sender<Revision>,
) {
    let (log_tx, log) = channel();
    let (release, wait) = channel();
    let (frames, revisions) = channel();
    let worker = Worker::start_with_clock(
        64,
        move || Probe {
            log: log_tx,
            _log_rx: None,
            entered: channel().0,
            release: wait,
            slow: false,
            retry_due: false,
            queued: None,
            revisions,
            _local: std::rc::Rc::new(()),
        },
        || {},
        || 1.,
        |probe, event, _| {
            probe.record(format!("{event:?}"));
            probe.release.recv_timeout(Duration::from_secs(5)).unwrap();
            Verdict::Accepted
        },
    )
    .unwrap();
    (worker, release, log, frames)
}

#[test]
fn scroll_coalesce_publishes_each_refill_before_the_next_wheel_pair() {
    let (worker, release, log, frames) = stepped_worker();
    let entered = |event: Event| {
        assert_eq!(
            log.recv_timeout(Duration::from_secs(5)).unwrap(),
            format!("{event:?}")
        );
    };
    let scroll = |i: u8| motion(1, 4, f64::from(i));
    assert_eq!(worker.post_scroll_or_wake(scroll(0)), Ok(1));
    entered(scroll(0));
    for i in 0..96u8 {
        let active = 1 + 3 * u64::from(i);
        for repeat in [false, true] {
            for node in [7, 8] {
                let sequence = active + u64::from(node - 6);
                assert_eq!(
                    worker.post_pointer_coalesced(listener(node)),
                    Ok((sequence, repeat))
                );
            }
        }
        let post_next = || assert_eq!(worker.post_scroll_or_wake(scroll(i + 1)), Ok(active + 3));
        if i % 2 == 0 {
            post_next();
        }
        frames
            .send(Revision {
                utf8: vec![i],
                ..Revision::default()
            })
            .unwrap();
        release.send(()).unwrap();
        for node in [7, 8] {
            entered(wheel(
                Target::new(4, node, 1),
                3,
                "1.0,2.0,0.0,-6.0,0,0,changed,0",
            ));
            if node == 7 {
                let frame = worker.drain();
                assert_eq!(frame.revision_through, active);
                assert_eq!(frame.revision.unwrap().unwrap().utf8, [i]);
                if i % 2 != 0 {
                    post_next();
                }
            }
            release.send(()).unwrap();
        }
        entered(scroll(i + 1));
    }
    frames.send(Revision::default()).unwrap();
    release.send(()).unwrap();
    barrier(&worker);
    let last = worker.drain();
    assert_eq!(last.revision_through, 289);
    assert!(last.revision.unwrap().is_some());
    assert!(log.try_recv().is_err());
}

#[test]
fn scroll_coalesce_checks_the_entire_tail_before_publication() {
    let target = Target::new(4, 7, 1);
    let (record, value) = scroll_observation(1, 1, target, 20., 900., true);
    let mut stale = moved(8, 20);
    if let Event::Shown { revision, .. } = &mut stale {
        *revision -= 1;
    }
    for edge in [
        stale,
        Event::Press { node: 7 },
        Event::Observed { record, value },
        wheel(target, 4, TICK),
        wheel(target, 3, "1,2,0,0,0,0,ended,0"),
        wheel(Target::new(4, 7, 2), 3, TICK),
        wheel(Target::new(4, 8, 2), 3, TICK),
        native(target, NativeEvent::Key, 1, "a"),
        wheel(target, 3, "1,2,0,-3,0,0,changed,1"),
        wheel(Target::new(3, 7, 1), 3, TICK),
        motion(2, 4, 20.),
    ] {
        let (worker, release, log, frames) = stepped_worker();
        worker.post_scroll_or_wake(motion(1, 4, 10.)).unwrap();
        log.recv_timeout(Duration::from_secs(2)).unwrap();
        worker.post_pointer_coalesced(listener(8)).unwrap();
        worker.post_pointer_coalesced(edge).unwrap();
        worker.post_pointer_coalesced(moved(8, 42)).unwrap();
        frames.send(Revision::default()).unwrap();
        release.send(()).unwrap();
        log.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(worker.drain().revision.unwrap().is_none());
        for _ in 0..3 {
            release.send(()).unwrap();
        }
        barrier(&worker);
        assert!(worker.drain().revision.unwrap().is_some());
    }
}

#[test]
fn live_resize_leaves_room_for_motion_and_clicks_without_crossing_them() {
    let h = harness(64, true, Seed::None);
    h.worker.post(Event::Back).unwrap();
    h.entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let resize = |width| {
        h.worker
            .resize_with_insets(viewport(width), SafeAreaInsets::default())
    };
    for width in 1..=62 {
        resize(width).unwrap();
    }
    let (wheel, _) = h.worker.post_pointer_coalesced(listener(7)).unwrap();
    assert_eq!(wheel, 3);
    let press = Event::Press { node: 7 };
    assert_eq!(
        h.worker.post_pointer_coalesced(press.clone()),
        Ok((wheel + 1, false))
    );
    assert_eq!(resize(63), Ok(wheel + 2));
    h.release.send(()).unwrap();
    barrier(&h.worker);
    assert_eq!(
        h.log.try_iter().collect::<Vec<_>>(),
        [
            "Back".to_owned(),
            "insets 62 0".to_owned(),
            format!("{:?}", listener(7)),
            format!("{press:?}"),
            "insets 63 0".to_owned(),
        ]
    );
}

#[test]
fn scroll_coalesce_unread_refill_survives_interleaved_moves_and_wheels() {
    let (worker, release, log, frames) = stepped_worker();
    let entered = || log.recv_timeout(Duration::from_secs(2)).unwrap();
    let frame = |id| Revision {
        utf8: vec![id],
        ..Revision::default()
    };
    let check = |through, id| {
        let shown = worker.drain();
        assert_eq!(shown.revision_through, through);
        assert_eq!(shown.revision.unwrap().unwrap().utf8, [id]);
    };
    worker.post_scroll_or_wake(motion(1, 4, 10.)).unwrap();
    entered();
    for (offset, sequence, refill) in [(20., 4, 1), (30., 7, 4)] {
        assert_eq!(
            worker.post_pointer_coalesced(moved(8, 1)),
            Ok((sequence - 2, false))
        );
        assert_eq!(
            worker.post_pointer_coalesced(listener(8)),
            Ok((sequence - 1, false))
        );
        assert_eq!(
            worker.post_scroll_or_wake(motion(1, 4, offset)),
            Ok(sequence)
        );
        assert_eq!(
            worker.post_pointer_coalesced(moved(8, 2)),
            Ok((sequence - 2, true))
        );
        frames.send(frame(refill)).unwrap();
        release.send(()).unwrap();
        assert_eq!(entered(), format!("{:?}", moved(8, 2)));
        if sequence == 7 {
            check(1, 1);
        }
        release.send(()).unwrap();
        assert_eq!(entered(), format!("{:?}", listener(8)));
        if sequence == 7 {
            // The move releases the refill from scroll 4 before the wheel runs.
            check(5, 4);
        }
        release.send(()).unwrap();
        assert_eq!(entered(), format!("{:?}", motion(1, 4, offset)));
    }
    frames.send(frame(7)).unwrap();
    release.send(()).unwrap();
    barrier(&worker);
    check(7, 7);
}

#[test]
fn scroll_coalesce_checks_one_wheel_run_across_deliveries() {
    let Event::Observed { mut record, .. } = motion(1, 4, 10.) else {
        unreachable!()
    };
    let mut queue = VecDeque::from([
        (2, Call::Post(listener(7), None)),
        (3, Call::Deliver(1u64, reply())),
        (4, Call::Post(listener(8), None)),
    ]);
    assert!(Call::motion_tail(
        &mut queue,
        &mut (record, WheelRun::default())
    ));
    queue[2].1 = Call::Post(wheel(Target::new(4, 8, 1), 4, TICK), None);
    assert!(!Call::motion_tail(
        &mut queue,
        &mut (record, WheelRun::default())
    ));
    queue[2].1 = Call::Post(listener(8), None);
    record.phase = Phase::Completed as u32;
    assert!(!Call::motion_tail(
        &mut queue,
        &mut (record, WheelRun::default())
    ));
}

#[test]
fn history_terminals_keep_their_order_under_pressure() {
    for phase in ["ended", "cancelled"] {
        let (worker, release, log, _frames) = stepped_worker();
        let post = |amount, phase| {
            let value = format!("1,2,{amount},{phase},back");
            worker.post_pointer_coalesced(native(
                Target::new(4, 7, 1),
                NativeEvent::HistorySwipe,
                3,
                &value,
            ))
        };
        assert_eq!(post(0., "began"), Ok((1, false)));
        assert!(log
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .contains("began"));
        for i in 1..=62 {
            assert_eq!(post(i as f64 / 100., "changed"), Ok((i + 1, false)));
        }
        assert_eq!(post(0.8, "changed"), Err(Verdict::QueueFull));
        let terminal = post(0.8, phase);
        for _ in 0..64 {
            release.send(()).unwrap();
        }
        barrier(&worker);
        assert_eq!(terminal, Ok((64, false)), "{phase}");
        let events = log.try_iter().collect::<Vec<_>>();
        assert_eq!(events.len(), 63);
        assert!(events.last().unwrap().contains(phase));
        assert_eq!(post(0., "began"), Ok((65, false)));
        release.send(()).unwrap();
        barrier(&worker);
        assert!(log.try_recv().unwrap().contains("began"));
    }
}

#[test]
fn executed_wheel_and_queued_tail_must_share_one_live_run() {
    let Event::Observed { record, .. } = motion(1, 4, 10.) else {
        unreachable!()
    };
    let mut run = WheelRun::bounded(2);
    let mut tick: Call<u64> = Call::Post(listener(8), None);
    assert!(tick.continues(&record, &mut run));
    // A shown move must match the scroll generation. Hover only observes it.
    use NativeEvent::{HoverEnter, HoverLeave, PointerMove};
    let replaced = Target::new(record.revision, record.node, record.node_generation + 1);
    for kind in [HoverEnter, HoverLeave, PointerMove] {
        let shown = native(replaced, kind, 0, "");
        let mut call = Call::<u64>::Post(shown.clone(), None);
        assert_eq!(call.continues(&record, &mut run), kind != PointerMove);
        let Event::Shown { input, .. } = shown else {
            unreachable!()
        };
        assert!(Call::<u64>::Post(*input, None).continues(&record, &mut run));
    }
    let mut mismatched = moved(record.node, 0);
    if let Event::Shown { generation, .. } = &mut mismatched {
        *generation += 1;
    }
    let mut active = (record, run);
    for stale in [
        mismatched,
        wheel(Target::new(4, 8, 2), 3, TICK),
        wheel(Target::new(3, 8, 1), 3, TICK),
        wheel(Target::new(4, 7, 2), 3, TICK),
        wheel(Target::new(4, 8, 1), 4, TICK),
        wheel(Target::new(4, 8, 1), 3, "1,2,0,-3,0,0,ended,0"),
    ] {
        let mut tail = VecDeque::<(_, Call<u64>)>::from([(5, Call::Post(stale, None))]);
        assert!(!Call::motion_tail(&mut tail, &mut active));
        assert!(!tail[0].1.continues(&record, &mut active.1));
    }
    for node in 9..20 {
        let mut tail = VecDeque::<(_, Call<u64>)>::from([(5, Call::Post(listener(node), None))]);
        assert!(Call::motion_tail(&mut tail, &mut active));
    }
}
