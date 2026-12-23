use super::*;

#[path = "../../layout/api/tests/support/allocations.rs"]
mod allocations;

#[test]
fn recycled_photo_starts_at_identity_and_only_live_releases_are_delivered() {
    let mut session = AppleGestureSession::new();
    let dsl = "photo-transform(min-scale=0.6, max-scale=3.0)";
    for (node, start) in [(41, 0.0), (42, 1.0)] {
        session.register_dsl(node, dsl).unwrap();
        for (id, phase, x, time) in [
            (1, PointerPhase::Down, -40., 0.),
            (2, PointerPhase::Down, 40., 0.005),
            (1, PointerPhase::Move, -70., 0.03),
            (2, PointerPhase::Move, 90., 0.035),
            (1, PointerPhase::Up, -70., 0.05),
            (2, PointerPhase::Up, 90., 0.055),
        ] {
            session
                .step_pointer(PointerSample::new(id, phase, x, 0., start + time), &[node])
                .unwrap();
        }
    }
    assert_eq!(
        session
            .pending_commits
            .iter()
            .map(|event| event.node)
            .collect::<Vec<_>>(),
        [41, 42]
    );
    session.detach_node(41);
    session.register_dsl(41, dsl).unwrap();
    let (replacement, _) = session.sample_transform(41, 2.);
    assert_eq!(&replacement[..3], &[0., 0., 1.]);
    let commits = session.take_commits();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].node, 42);
    assert!(
        matches!(commits[0].kind, GestureCommitKind::TransformRelease { scale, .. } if scale > 1.)
    );
}

#[test]
fn seeded_apple_hybrid_scroll_arbitration_and_haptics() {
    // 1. Session-scoped isolation + DSL registration + UIKit scroll delegate bitmask.
    let mut s = AppleGestureSession::new();
    assert!(s.observe(10, Property::Translate, Value::new(0.0, 0.0), 0.0));
    let pids = s
        .register_dsl(
            10,
            "detents(translate, 0, 300, 600, resistance=0.2, scroll=yield)",
        )
        .expect("register detent DSL");
    assert_eq!(pids.len(), 1);
    // GestureId(1) is a vertical pan with ScrollPolicy::YieldToScroll:
    // overlapping vertical UIScrollView -> require_scroll_failure; orthogonal horizontal -> 0.
    assert_eq!(
        s.scroll_arbitration(GestureId(1), ScrollAxes::Vertical),
        SCROLL_REQUIRE_FAILURE
    );
    assert_eq!(
        s.scroll_arbitration(GestureId(1), ScrollAxes::Horizontal),
        0
    );

    // 2. Drive through Began -> Changed crossing detent 300 -> Ended with detent commit + haptic!
    let st_down = s
        .step_pointer(
            PointerSample::new(1, PointerPhase::Down, 50.0, 0.0, 0.0),
            &[10],
        )
        .unwrap();
    assert_eq!(st_down, BRIDGE_STATE_POSSIBLE);
    let st_began = s
        .step_pointer(
            PointerSample::new(1, PointerPhase::Move, 50.0, 10.0, 0.01),
            &[],
        )
        .unwrap();
    assert_eq!(st_began, BRIDGE_STATE_BEGAN);
    let st_ch = s
        .step_pointer(
            PointerSample::new(1, PointerPhase::Move, 50.0, 320.0, 0.05),
            &[],
        )
        .unwrap();
    assert_eq!(st_ch, BRIDGE_STATE_CHANGED);
    let haptics = s.take_haptics();
    assert_eq!(haptics.len(), 1);
    assert_eq!(haptics[0].kind, HapticKind::Selection);
    assert!(s.take_haptics().is_empty(), "take_haptics drains once");
    let st_end = s
        .step_pointer(
            PointerSample::new(1, PointerPhase::Up, 50.0, 320.0, 0.08),
            &[],
        )
        .unwrap();
    assert_eq!(st_end, BRIDGE_STATE_ENDED);
    // Spring animates after release (active == true) and settles cleanly at detent 600.0!
    let (mid, mid_active) = s.sample_transform(10, 0.12);
    assert!(
        mid_active,
        "spring should still be active right after release"
    );
    assert!(mid[1] > 300.0 && mid[1] <= 650.0, "mid ty = {}", mid[1]);
    let (settled, still_active) = s.sample_transform(10, 2.0);
    assert!(!still_active, "spring should settle cleanly by 2.0s");
    assert!(
        (settled[1] - 600.0).abs() < 1e-3,
        "settled ty = {}",
        settled[1]
    );
    // Commit action queued once on release (DetentRelease -> 600.0) and drained once.
    let commits = s.take_commits();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].node, 10);
    assert!(matches!(
        commits[0].kind,
        GestureCommitKind::DetentRelease { target, .. } if (target - 600.0).abs() < 1e-6
    ));
    assert!(s.take_commits().is_empty());
    // Two-way sync: writing back the same detent (600) is an idempotent no-op;
    // resetting via "Close" (0.0) wakes the spring smoothly back to 0!
    assert!(!s.observe_when_idle(10, Property::Translate, Value::new(0.0, 600.0), 2.0));
    assert!(s.observe_when_idle(10, Property::Translate, Value::new(0.0, 0.0), 2.0));
    let (closing, active) = s.sample_transform(10, 2.05);
    assert!(active && closing[1] < 590.0 && closing[1] > 10.0);
    let (closed, still) = s.sample_transform(10, 4.0);
    assert!(!still && closed[1].abs() < 1e-2);

    // 3. C-ABI round-trip smoke test (create -> register_dsl -> sample_transform -> free).
    unsafe {
        let raw = exact_gesture_session_create();
        assert!(!raw.is_null());
        let dsl = b"swipe(right, knee=64, scroll=block)";
        let pid = exact_gesture_register_dsl(raw, 20, dsl.as_ptr(), dsl.len());
        assert!(pid > 0);
        let mut out = [0.0f64; 6];
        assert!(!exact_gesture_sample_transform(
            raw,
            20,
            0.0,
            out.as_mut_ptr()
        ));
        assert_eq!(&out[..5], &[0.0, 0.0, 1.0, 0.0, 1.0]);
        assert!(
            out[5].is_nan(),
            "non-height gesture must leave height slot NaN"
        );
        for (code, x, y) in [(0, 12., -3.), (1, 1.5, 0.), (2, 7., 0.), (3, 0.4, 0.)] {
            assert!(exact_gesture_observe_style(raw, 24, code, x, y, 0.));
        }
        assert!(!exact_gesture_observe_style(raw, 24, 5, 1., 0., 0.));
        exact_gesture_sample_transform(raw, 24, 0., out.as_mut_ptr());
        assert_eq!(&out[..5], &[12., -3., 1.5, 7., 0.4]);
        assert!(out[5].is_nan());
        // Height-drag program observes Property::Height and springs out[5].
        let drawer = b"height-drag(min=0, max=160, detents=0 64 160)";
        let drawer_gid = exact_gesture_register_dsl(raw, 23, drawer.as_ptr(), drawer.len());
        assert!(drawer_gid > 0);
        assert!(exact_gesture_observe_style(raw, 23, 4, 64.0, 0.0, 0.0));
        assert!(exact_gesture_observe_style(raw, 23, 4, 160.0, 0.0, 0.0));
        assert!(exact_gesture_sample_transform(
            raw,
            23,
            0.06,
            out.as_mut_ptr()
        ));
        assert!(
            out[5] > 64.0 && out[5] < 160.0,
            "expected mid-spring height, got {}",
            out[5]
        );
        assert!(!exact_gesture_sample_transform(
            raw,
            23,
            2.0,
            out.as_mut_ptr()
        ));
        assert!(
            (out[5] - 160.0).abs() < 0.5,
            "expected settled height 160, got {}",
            out[5]
        );
        assert!(exact_gesture_observe_style(raw, 23, 4, 0.0, 0.0, 2.0));
        assert!(!exact_gesture_sample_transform(
            raw,
            23,
            4.0,
            out.as_mut_ptr()
        ));
        assert_eq!(out[5], 0.0);
        exact_gesture_detach_node(raw, 23);
        assert_eq!(
            exact_gesture_scroll_arbitration(raw, pid, 2),
            SCROLL_BLOCK_INTERCEPT
        );
        // Multi-node shared session: photo-transform (3 GestureIds) + scroll=handoff detent sheet.
        let photo = b"photo-transform(min-scale=0.6, max-scale=3.0)";
        let photo_gid = exact_gesture_register_dsl(raw, 21, photo.as_ptr(), photo.len());
        assert!(photo_gid > pid);
        let sheet = b"detents(translate, -240, -120, 0, resistance=0.2, scroll=handoff)";
        let sheet_gid = exact_gesture_register_dsl(raw, 22, sheet.as_ptr(), sheet.len());
        assert!(
            sheet_gid >= photo_gid + 3,
            "shared session returns real primary GestureId, not ProgramId"
        );
        assert_eq!(
            exact_gesture_scroll_arbitration(raw, sheet_gid, 2),
            SCROLL_ALLOW_SIMULTANEOUS
        );
        let (mut lo, mut hi) = (0.0, 0.0);
        assert!(exact_gesture_handoff_bounds(raw, 22, &mut lo, &mut hi));
        assert_eq!((lo, hi), (-240.0, 0.0));
        assert!(!exact_gesture_handoff_bounds(raw, 20, &mut lo, &mut hi));
        assert_eq!(exact_gesture_next_deadline(raw), -1.0);
        exact_gesture_detach_node(raw, 20);
        exact_gesture_detach_node(raw, 21);
        exact_gesture_detach_node(raw, 22);
        exact_gesture_session_free(raw);
    }
}

#[test]
fn seeded_apple_reorder_c_abi_drag_commit_and_a11y() {
    extern "C" fn collect_commit(
        ctx: *mut c_void,
        node: u64,
        wire_kind: u32,
        ptr: *const u8,
        len: usize,
    ) {
        let out = unsafe { &mut *ctx.cast::<Vec<(u64, u32, String)>>() };
        let s = if len == 0 {
            String::new()
        } else {
            String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(ptr, len) }).into_owned()
        };
        out.push((node, wire_kind, s));
    }
    extern "C" fn collect_offset(ctx: *mut c_void, row: u64, dy: f64) {
        let out = unsafe { &mut *ctx.cast::<Vec<(u64, f64)>>() };
        out.push((row, dy));
    }
    unsafe {
        let raw = exact_gesture_session_create();
        {
            let s = &mut *raw.cast::<AppleGestureSession>();
            let lists = vec![ReorderListDesc {
                list_node: 100,
                list_id: "tasks".into(),
                group: None,
                document_x: 0.,
                top_clip: 0.,
                first_y: 0.,
                viewport_origin: [0.0, 100.0],
                viewport_size: [320.0, 200.0],
                scroll_y: 0.0,
                max_scroll_y: 600.0,
                content_extent: 800.0,
                total_count: 16,
                slots: ('a'..='p')
                    .enumerate()
                    .map(|(i, key)| ReorderSlot {
                        row_node: 101 + i as u64,
                        logical_index: i,
                        key: key.to_string(),
                        y: i as f64 * 50.0,
                        height: 50.0,
                    })
                    .collect(),
            }];
            let handles = (101..=116)
                .map(|row_node| ReorderHandleDesc {
                    handle_node: row_node + 100,
                    row_node,
                    list_node: 100,
                    disabled: false,
                })
                .collect();
            let evs = s
                .runtime
                .reorder_mut()
                .sync_lists(lists, handles, &mut s.engine, 0.0);
            s.record_events(evs);
            assert!(!s.runtime.reorder().is_active());
        }

        // Drag row 101 ("a", y=0..50 in list at y=100 -> root y=125) past row 102 ("b").
        let hit = [201u64];
        let down = exact_gesture_reorder_step_pointer(
            raw,
            1,
            0,
            20.0,
            125.0,
            0.0,
            hit.as_ptr(),
            hit.len(),
            core::ptr::null_mut(),
            None,
        );
        assert_eq!(
            down, 0b010,
            "handle down arms (active) without claiming until slop passes"
        );
        let drag = exact_gesture_reorder_step_pointer(
            raw,
            1,
            1,
            20.0,
            190.0,
            0.05,
            core::ptr::null(),
            0,
            core::ptr::null_mut(),
            None,
        );
        assert_eq!(drag & 0b111, 0b111, "vertical drag should enter Dragging");

        let mut nodes = [0u64; 4];
        let mut vals = [0.0f64; 9];
        assert!(exact_gesture_reorder_lifted(
            raw,
            0.05,
            nodes.as_mut_ptr(),
            vals.as_mut_ptr()
        ));
        assert_eq!(nodes[0], 101);
        assert_eq!(nodes[2], 101);
        assert!((vals[5] - 65.0).abs() < 1e-3);

        let refresh = |height: f64, offset: f64, maximum: f64, now: f64| {
            extern "C" fn query(ctx: *mut c_void, id: u32, out: *mut f64) -> bool {
                unsafe { core::ptr::copy_nonoverlapping(ctx.cast::<f64>(), out, 9) };
                id == 100
            }
            let mut geometry = [0., 100., 320., height, offset, maximum, 800., 0., 0.];
            exact_gesture_reorder_refresh(
                raw,
                now,
                u64::MAX,
                geometry.as_mut_ptr().cast(),
                Some(query),
            )
        };
        let hint = || {
            (*raw.cast::<AppleGestureSession>())
                .runtime
                .reorder()
                .autoscroll_hint()
        };
        assert!(hint().is_none());
        assert!(refresh(105., 0., 600., 0.06));
        assert!(
            hint().is_some(),
            "the adjusted lower edge reached the finger"
        );
        assert!(refresh(105., 12., 12., 0.07));
        assert!(hint().is_none(), "the new maximum stops autoscroll");

        assert!(refresh(200., 12., 500., 0.08));
        assert!((*raw.cast::<AppleGestureSession>()).engine.now() < 1.0);

        let mut offsets: Vec<(u64, f64)> = Vec::new();
        assert!(exact_gesture_reorder_sibling_offsets(
            raw,
            0.15,
            (&raw mut offsets).cast(),
            Some(collect_offset),
        ));
        assert!(offsets.iter().any(|&(r, dy)| r == 102 && dy < -1.0));

        (*raw.cast::<AppleGestureSession>())
            .pending_haptics
            .reserve(64);
        let mut cues = [0; 8];
        let take = |buf: &mut [u32]| exact_gesture_take_haptics(raw, buf.as_mut_ptr(), buf.len());
        assert_eq!(take(&mut cues), 2);
        assert_eq!(&cues[..2], &[2, 0]);
        assert!(
            (*raw.cast::<AppleGestureSession>())
                .pending_haptics
                .capacity()
                <= 16
        );
        // Cross ten gaps without another pointer event, then release the row.
        for step in 1..=10 {
            let n = f64::from(step);
            assert!(refresh(200., n * 50., 600., 0.15 + n * 0.01));
        }
        let _ = exact_gesture_reorder_step_pointer(
            raw,
            1,
            2,
            20.0,
            190.0,
            0.26,
            core::ptr::null(),
            0,
            core::ptr::null_mut(),
            None,
        );
        assert_eq!(take(&mut []), 0);
        assert_eq!(take(&mut cues), 8);
        assert_eq!(cues, [0; 8]);
        assert_eq!(take(&mut cues), 3);
        assert_eq!(&cues[..3], &[0, 0, 3]);
        assert_eq!(take(&mut cues), 0);
        let mut commits: Vec<(u64, u32, String)> = Vec::new();
        let count =
            exact_gesture_take_commits(raw, (&raw mut commits).cast(), Some(collect_commit));
        assert_eq!(count, 1);
        assert_eq!(commits[0].0, 100);
        assert_eq!(commits[0].1, 17);
        assert_eq!(commits[0].2, r#"["a","m","tasks","tasks"]"#);

        // Reject hold settles cleanly to idle when lifted() advances past spring duration.
        exact_gesture_reorder_reject_hold(raw, 0.30);
        assert!(
            !exact_gesture_reorder_lifted(raw, 2.0, nodes.as_mut_ptr(), vals.as_mut_ptr()),
            "settling overlay must retire to idle once spring settles"
        );
        let avail = exact_gesture_reorder_available_actions(raw, 202, core::ptr::null_mut(), None);
        assert_eq!(avail, 0b11, "middle row can move both up and down");
        assert!(exact_gesture_reorder_step_action(raw, 202, 0, 0, 2.1));
        commits.clear();
        assert_eq!(
            exact_gesture_take_commits(raw, (&raw mut commits).cast(), Some(collect_commit)),
            1
        );
        assert_eq!(commits[0].2, r#"["b","a","tasks","tasks"]"#);

        exact_gesture_session_free(raw);
    }
}

#[test]
fn numeric_releases_match_the_wire_format_and_never_emit_a_partial_tuple() {
    use GestureCommitKind::*;
    for kind in [
        PanRelease { vx: -0.5, vy: 2. },
        HeightRelease {
            height: 64.,
            velocity: -7.,
        },
        DetentRelease {
            target: -120.,
            velocity: 0.,
        },
        TransformRelease {
            x: 1.,
            y: 2.,
            scale: 3.,
            vx: -4.,
            vy: 5.,
            vscale: -0.125,
        },
        PanRelease {
            vx: f64::MAX,
            vy: 0.,
        },
    ] {
        let expected = kind.format_payload();
        let mut received = None;
        let sent = with_commit_payload(&kind, |bytes| received = Some(bytes.to_vec()));
        assert_eq!(sent, expected.len() <= 256);
        assert_eq!(received.as_deref(), sent.then_some(expected.as_bytes()));
    }
}

#[test]
fn reorder_releases_lend_one_complete_payload_without_allocating() {
    use exact_motion::gesture::{ReorderDropCommit, REORDER_DROP_MAX_PAYLOAD_BYTES};
    let escaped = r#"["é\"\\\b\f\n\r\t\u0001",null,"L","L"]"#;
    for extra in [0, 1] {
        let pad = "a".repeat(REORDER_DROP_MAX_PAYLOAD_BYTES - escaped.len() + extra);
        let kind = GestureCommitKind::ReorderDrop(Box::new(ReorderDropCommit {
            item_key: format!("{pad}é\"\\\u{08}\u{0c}\n\r\t\u{01}"),
            before_key: None,
            from_list_id: "L".into(),
            to_list_id: "L".into(),
        }));
        let expected = escaped.replace('é', &format!("{pad}é"));
        let mut received = false;
        let (sent, count, bytes, _) = allocations::measure(|| {
            with_commit_payload(&kind, |payload| {
                assert_eq!(payload, expected.as_bytes());
                received = true;
            })
        });
        assert_eq!((sent, received), (extra == 0, extra == 0));
        assert_eq!(count, 0, "allocated {bytes} bytes");
    }
}
