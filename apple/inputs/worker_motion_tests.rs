use super::*;

fn wheel_queue(
    expected: usize,
    post: impl FnOnce(*mut c_void, Target, ShownIdentity) -> bool,
) -> Revision {
    let bytes = contract::compile(
        r#"component App:
  state log = ""
  action turn(e: WheelEvent):
    log = `${e.deltaX}/${e.deltaY}/${e.offsetX}/${e.offsetY}/${e.phase}`
  view:
    scroll height=100 wheel=turn:
      text log
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let raw = grid_worker(&bytes, 7, 16.);
        let wake = attach_wake(raw);
        let first = wait_revision(raw, &wake);
        let node = first
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::SCROLLS != 0)
            .unwrap();
        let session = &mut *raw.cast::<WorkerSession>();
        let worker = session.worker.as_ref().unwrap();
        worker.turns(0).unwrap();
        // Hold the resize wake while the caller fills the input queue.
        let hold = wake.count.lock().unwrap();
        worker
            .resize(Viewport {
                width: 410.,
                height: 700.,
                font: 16.,
            })
            .unwrap();
        let resized = session.take_waiting_ms(5000).expect("resize");
        let target = Target::new(resized.header.revision, node.node, node.generation);
        let shown = session.shown().unwrap();
        assert!(exact_worker_acknowledge(raw, &receipt(&resized)));
        let accepted = post(raw, target, shown);
        let session = &mut *raw.cast::<WorkerSession>();
        let pending = session.meta.0.lock().unwrap().pending_shown.clone();
        drop(hold);
        session.worker.as_ref().unwrap().turns(0).unwrap();
        let frame = session.drain_mailbox();
        let error = session.error.clone();
        let drained = session.meta.0.lock().unwrap().pending_shown.is_empty();
        exact_worker_free(raw);
        assert!(accepted && error.is_empty(), "{error}");
        assert_eq!(
            pending.into_iter().map(|(_, id)| id).collect::<Vec<_>>(),
            vec![shown; expected]
        );
        assert!(drained);
        frame.unwrap()
    }
}

fn wheel_burst(mode: u8, phase: &str) {
    let frame = wheel_queue(1, |raw, target, shown| {
        (1..=256).all(|x| {
            let value = format!("{x},-{x},-0.25,1.5,{mode},0,{phase},0");
            let mut identity = shown;
            // Only the last displayed identity is valid for delivery.
            if x < 256 {
                identity.construction.generation += 1;
            }
            let mut queued = false;
            let ok = unsafe {
                exact_worker_native(
                    raw,
                    &target,
                    &identity,
                    exact_scene::NativeEvent::Wheel as u32,
                    3,
                    value.as_ptr(),
                    value.len(),
                    &mut queued,
                )
            };
            ok && queued
        })
    });
    let expected = format!("-64/384/256/-256/{phase}");
    assert!(revision_texts(&frame).contains(&expected));
}

#[test]
fn wheel_burst_delivers_one_shown_input_with_both_deltas() {
    wheel_burst(0, "changed");
}

#[test]
fn discrete_wheel_burst_delivers_all_256_ticks_without_refusal() {
    wheel_burst(1, "none");
}

#[test]
fn discrete_wheel_keeps_separate_identities_across_input_boundaries() {
    wheel_queue(8, |raw, target, shown| unsafe {
        let mut queued = false;
        let wheel = |t: Target, fields: &str| {
            let value = format!("1,2,3,4,{fields},0");
            let mut queued = false;
            exact_worker_native(
                raw,
                &t,
                &shown,
                exact_scene::NativeEvent::Wheel as u32,
                3,
                value.as_ptr(),
                value.len(),
                &mut queued,
            ) && queued
        };
        let tick = || wheel(target, "1,0,none");
        tick()
            && wheel(target, "0,0,changed")
            && tick()
            && wheel(target, "1,1,none")
            && tick()
            && wheel(
                Target::new(target.revision, target.node + 1, target.generation),
                "1,0,none",
            )
            && tick()
            && exact_worker_press(raw, &target, &shown, &mut queued)
            && queued
            && tick()
    });
}

#[test]
fn interleaved_wheels_replace_only_the_identity_at_the_reused_sequence() {
    wheel_queue(2, |raw, a, shown| unsafe {
        let b = Target::new(a.revision, a.node + 1, a.generation);
        let mut first = shown;
        first.construction.generation += 1;
        let mut other = shown;
        other.construction.generation += 2;
        let post = |target: Target, identity: ShownIdentity| {
            let value = b"1,2,0,-3,1,0,none,0";
            let mut queued = false;
            exact_worker_native(
                raw,
                &target,
                &identity,
                exact_scene::NativeEvent::Wheel as u32,
                3,
                value.as_ptr(),
                value.len(),
                &mut queued,
            ) && queued
        };
        let meta = (*raw.cast::<WorkerSession>()).meta.clone();
        if !post(a, first) || !post(b, other) {
            return false;
        }
        let pending = || meta.0.lock().unwrap().pending_shown.clone();
        let mut before = pending();
        let [(a_seq, a_id), (b_seq, b_id)] = *before.make_contiguous() else {
            return false;
        };
        if [a_id, b_id] != [first, other] || !post(a, shown) {
            return false;
        }
        let replaced = pending() == [(a_seq, shown), (b_seq, other)];
        // Restore the second listener's live construction before the worker runs.
        post(b, shown) && replaced
    });
}
