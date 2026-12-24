use super::*;
use Property::{Opacity, Scale, Translate};

const BOX: (f64, f64) = (220., 96.);

#[test]
fn named_height_uses_the_last_position_and_returns_on_no_write() {
    let mut s = HybridGestureSession::new(8.0);
    assert_ne!(s.register_height_handle(9), 0);
    assert!(s.observe_style(9, 4, 140., 0., 0.));
    for (time, phase, y) in [(0., 0, 0.), (0.1, 1, -12.), (0.2, 1, -38.), (0.3, 2, -70.)] {
        s.step_pointer(1, phase, 0., y, time, 100., 100., &[9]);
    }
    let commits = s.take_commits();
    assert_eq!(commits.len(), 1);
    let c = &commits[0];
    assert_eq!((c.node, c.wire_id()), (9, 12));
    assert!(
        c.format_payload()
            .split(',')
            .next()
            .unwrap()
            .parse::<f32>()
            .unwrap()
            > 180.
    );
    let released = s.sample_transform(9, 0.3).0[5];
    assert!(released > 180.);
    assert_eq!(s.sample_transform(9, 0.6).0[5], released);
    assert!(s.observe_style(9, 4, 140., 0., 0.6));
    assert_eq!(s.sample_transform(9, 8.).0[5], 140.);
    for (time, phase, y) in [(9., 0, 0.), (9.1, 1, 12.), (9.2, 1, 38.), (9.3, 3, 40.)] {
        s.step_pointer(1, phase, 0., y, time, 100., 100., &[9]);
    }
    assert!(s.take_commits().is_empty());
    assert_eq!(s.sample_transform(9, 16.).0[5], 140.);
}

#[test]
fn android_style_codes_select_transform_channels() {
    let mut s = HybridGestureSession::new(8.);
    for (code, x) in [12., 1.5, 30., 0.5].into_iter().enumerate() {
        assert!(s.observe_style(9, code as u32, x, 0., 0.));
    }
    assert_eq!(s.sample_transform(9, 0.).0[..5], [12., 0., 1.5, 30., 0.5]);
    assert!(!s.observe_style(9, 5, 1., 0., 0.));
}

#[test]
fn ordinary_scale_interrupts_without_a_recognizer() {
    let mut s = HybridGestureSession::new(8.0);
    let set = |s: &mut HybridGestureSession, value, curve, now| {
        assert!(s.set_style(
            4,
            Scale,
            [value, 0., 0., 0.],
            BOX,
            curve,
            0.15,
            0.,
            [0.; 4],
            now
        ))
    };
    set(&mut s, 1., 1, 0.);
    set(&mut s, 1.25, 1, 0.01);
    let (mid, active) = s.sample_transform(4, 0.08);
    assert!(active && mid[2] > 1. && mid[2] < 1.25);
    set(&mut s, 1., 1, 0.08);
    assert!((s.sample_transform(4, 0.08).0[2] - mid[2]).abs() < 1e-5);
    let (end, active) = s.sample_transform(4, 1.);
    assert!(!active && end[2] == 1.);
    assert!(s.set_style(
        4,
        Scale,
        [2., 0., 0., 0.],
        BOX,
        6,
        1.,
        0.,
        [0.25, 0., 0.75, 0.],
        1.
    ));
    let (cubic, active) = s.sample_transform(4, 1.5);
    assert!(active && (cubic[2] - 1.125).abs() < 1e-5);
    set(&mut s, 1.25, -1, 1.5);
    assert_eq!(s.sample_transform(4, 1.5).0[2], 1.25);
    s.detach_node(4);
    assert_eq!(s.sample_transform(4, 1.).0[2], 1.);
}

#[test]
fn opacity_and_translate_run_and_interrupt_independently() {
    let mut s = HybridGestureSession::new(8.0);
    let set = |s: &mut HybridGestureSession, prop, value, duration, now| {
        assert!(s.set_style(4, prop, value, BOX, 0, duration, 0., [0.; 4], now))
    };
    set(&mut s, Opacity, [1., 0., 0., 0.], 0.6, 0.);
    set(&mut s, Translate, [0.; 4], 1.2, 0.);
    set(&mut s, Opacity, [0., 0., 0., 0.], 0.6, 0.);
    set(&mut s, Translate, [120., -60., 50., 0.], 1.2, 0.);
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-5, "{a} != {b}");
    let (mid, active) = s.sample_transform(4, 0.3);
    assert!(active);
    near(mid[4], 0.5);
    near(mid[0], 30.);
    near(mid[1], -15.);
    near(mid[6], 12.5);
    set(&mut s, Opacity, [1., 0., 0., 0.], 0.6, 0.3);
    let turned = s.sample_transform(4, 0.3).0;
    near(turned[4], 0.5);
    near(turned[0], 30.);
    let (end, active) = s.sample_transform(4, 1.3);
    assert!(!active);
    assert_eq!((end[4], end[0], end[1], end[6]), (1., 120., -60., 50.));
    // The host sends a negative curve when system animations are off.
    assert!(s.set_style(4, Opacity, [0.; 4], BOX, -1, 0.6, 0., [0.; 4], 1.3));
    assert_eq!(s.sample_transform(4, 1.3).0[4], 0.);
}

#[test]
fn translation_springs_settle_at_the_resolved_distance() {
    let frames = |target| {
        let mut s = HybridGestureSession::new(8.);
        for value in [[0.; 4], target] {
            assert!(s.set_style(4, Translate, value, BOX, 5, 0., 0., [100., 12., 1., 0.], 0.));
        }
        (1..600)
            .find(|frame| !s.sample_transform(4, *frame as f64 / 60.).1)
            .expect("spring must settle")
    };
    let points = frames([110., 0., 0., 0.]);
    assert!(points > 1);
    assert_eq!(frames([0., 0., 50., 0.]), points);
    assert_eq!(frames([0., 14., 0., 100.]), points);
}

#[test]
fn disabling_animation_ends_an_unchanged_target_on_the_next_frame() {
    let mut s = HybridGestureSession::new(8.);
    for node in [7, 8] {
        for (prop, target) in [(Opacity, 0.5), (Translate, 80.)] {
            for x in [0., target] {
                assert!(s.set_style(node, prop, [x, 0., 0., 0.], BOX, 0, 1., 0.1, [0.; 4], 0.));
            }
        }
    }
    assert_eq!(s.sample_transform(7, 0.05).0[0], 0.);
    assert_eq!(s.reorder_sibling_offsets(0.05), [0.]);
    for node in [7, 8] {
        let (sample, active) = s.sample_transform(node, 0.6);
        assert!(active);
        assert_eq!((sample[0], sample[4]), (40., 0.25));
        for (prop, target) in [(Opacity, 0.5), (Translate, 80.)] {
            assert!(s.set_style(
                node,
                prop,
                [target, 0., 0., 0.],
                BOX,
                -1,
                0.,
                0.,
                [0.; 4],
                0.6
            ));
        }
        let (sample, active) = s.sample_transform(node, 0.6);
        assert!(!active);
        assert_eq!((sample[0], sample[4]), (80., 0.5));
    }
}

#[cfg(all(exact_native, exact_android_canvas))]
#[test]
fn opacity_and_translate_timings_reach_the_canvas() {
    use exact_engine_api::{SafeAreaInsets, Viewport};
    let plan = contract::compile(
        r#"component App:
  view:
    column opacity=0.5 translate="4px 25%" transition="opacity 300ms linear, translate 600ms ease-out" width=80 height=40
"#,
    )
    .unwrap()
    .encode();
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 16.,
    };
    let insets = SafeAreaInsets::default();
    let mut session =
        crate::Session::boot(&plan, 1, viewport, insets, crate::FixedMeasure).unwrap();
    let bytes = session.take_delta().unwrap();
    let start = bytes.windows(4).position(|w| w == b"MOTN").unwrap();
    let word =
        |at: usize| u32::from_le_bytes(bytes[start + at..start + at + 4].try_into().unwrap());
    let float = |at| f32::from_bits(word(at));
    assert_eq!((word(4), word(36)), (1, 4 | 8));
    // The untimed scale keeps its 24-byte slot. Each timing that follows has its own.
    assert_eq!((word(64), float(68)), (0, 0.3));
    assert_eq!((word(88), float(92)), (3, 0.6));
    assert_eq!((float(24), float(112), float(116)), (4., 0., 25.));
}

#[cfg(all(exact_native, exact_android_canvas))]
#[test]
fn none_disables_all_three_canvas_timings_until_the_next_choice() {
    use crate::{FixedMeasure, SafeAreaInsets, Session, Viewport};
    let plan = contract::compile(
        r#"component App:
  state still = false
  action toggle:
    still = !still
  view:
    column:
      button "Toggle" press=toggle
      Badge(label="First")
      Badge(label="Second")
      column opacity=(still ? 0 : 1) translate=(still ? "40px 25%" : "0px 0px") scale=(still ? 0.5 : 1) transition=(still ? "none" : "opacity 200ms ease, scale 300ms, translate 400ms")
component Badge(label: string):
  view:
    text label
"#,
    )
    .unwrap();
    assert_eq!(plan.component_defs.len(), 1);
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 16.,
    };
    let mut session = Session::boot(
        &plan.encode(),
        1,
        viewport,
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let immediate = 16 | 32;
    let check = |session: &mut Session, flags| {
        let bytes = session.take_and_acknowledge_delta().unwrap();
        let start = bytes.windows(4).position(|w| w == b"MOTN").unwrap();
        let word = |i| u32::from_le_bytes(bytes[start + i..start + i + 4].try_into().unwrap());
        assert_eq!((word(4), word(36)), (1, flags), "scale curve {}", word(40));
        if flags == immediate {
            assert_eq!(
                (f32::from_bits(word(24)), f32::from_bits(word(32))),
                (40., 0.5)
            );
            assert_eq!(word(40), 0, "the unused scale slot must still decode");
            assert_eq!(
                (f32::from_bits(word(64)), f32::from_bits(word(68))),
                (0., 25.)
            );
        }
    };
    let timed = 1 | 4 | 8;
    check(&mut session, timed);
    let snap = session.snapshot();
    let button = snap
        .all_reading_order()
        .into_iter()
        .map(|key| snap.item(key).unwrap().node)
        .find(|node| node.flags & exact_scene::flag::PRESSABLE != 0)
        .unwrap();
    for (time, flags) in [(100, immediate), (200, timed)] {
        let revision = session.snapshot().header.revision;
        assert!(session.press(revision, button.node, button.generation, time));
        check(&mut session, flags);
    }
}

#[test]
fn hybrid_gesture_session_drives_swipe_transform_and_handoff_sheet() {
    let mut s = HybridGestureSession::new(8.0);
    let swipe_gid = s.register_dsl(1, "swipe(both, knee=64, commit=110, resistance=0.2)");
    let photo_gid = s.register_dsl(2, "photo-transform(min-scale=0.6, max-scale=3.0)");
    let sheet_gid = s.register_dsl(
        3,
        "detents(translate, -240, -120, 0, resistance=0.2, scroll=handoff)",
    );
    assert!(swipe_gid > 0 && photo_gid > swipe_gid && sheet_gid >= photo_gid + 3);
    assert_eq!(s.handoff_bounds(3), Some((-240.0, 0.0)));
    assert_eq!(
        s.scroll_arbitration(sheet_gid, 2),
        SCROLL_ALLOW_SIMULTANEOUS
    );

    // Drag swipe card left past knee and release -> commits to -110 with haptic + spring!
    assert_eq!(
        s.step_pointer(1, 0, 0.0, 0.0, 0.0, 200.0, 200.0, &[1]),
        STATE_POSSIBLE
    );
    assert_eq!(
        s.step_pointer(1, 1, -12.0, 0.0, 0.01, 188.0, 212.0, &[]),
        STATE_BEGAN
    );
    assert_eq!(
        s.step_pointer(1, 1, -90.0, 0.0, 0.04, 110.0, 290.0, &[]),
        STATE_CHANGED
    );
    assert!(!s.take_haptics().is_empty());
    assert_eq!(
        s.step_pointer(1, 2, -90.0, 0.0, 0.05, 110.0, 290.0, &[]),
        STATE_ENDED
    );
    let (mid, active) = s.sample_transform(1, 0.10);
    assert!(active && mid[0] < -60.0, "mid tx={}", mid[0]);
    let (done, still_active) = s.sample_transform(1, 2.0);
    assert!(
        !still_active && (done[0] + 110.0).abs() < 1e-2,
        "settled tx={}",
        done[0]
    );
    let commits = s.take_commits();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].node, 1);
    assert_eq!(
        commits[0].wire_id(),
        exact_motion::gesture::COMMIT_WIRE_SWIPE_LEFT
    );
    assert!(s.take_commits().is_empty());
    // Programmatic two-way state reset springs card cleanly back to 0.
    assert!(!s.observe_style(1, 0, -110.0, 0.0, 2.0));
    assert!(s.observe_style(1, 0, 0.0, 0.0, 2.0));
    let (reset, still) = s.sample_transform(1, 4.0);
    assert!(!still && reset[0].abs() < 1e-2, "reset tx={}", reset[0]);

    // Standalone recognizer sequence: long-press(0.35) -> pan -> LongPress + PanRelease commits.
    let mut seq = HybridGestureSession::new(8.0);
    let lp_gid = seq.register_dsl(4, "long-press(duration=0.35); pan; sequence(0, 1)");
    assert!(lp_gid > 0);
    assert_eq!(
        seq.step_pointer(1, 0, 0.0, 0.0, 0.0, 200.0, 200.0, &[4]),
        STATE_POSSIBLE
    );
    assert!((seq.next_deadline() - 0.35).abs() < 1e-6);
    assert_eq!(seq.advance(0.36), STATE_BEGAN);
    assert!(!seq.take_haptics().is_empty());
    let hold_commits = seq.take_commits();
    assert_eq!(hold_commits.len(), 1);
    assert_eq!(
        hold_commits[0].wire_id(),
        exact_motion::gesture::COMMIT_WIRE_LONG_PRESS
    );
    assert_eq!(
        seq.step_pointer(1, 1, 90.0, 0.0, 0.42, 200.0, 200.0, &[]),
        STATE_BEGAN
    );
    assert_eq!(
        seq.step_pointer(1, 2, 120.0, 0.0, 0.50, 200.0, 200.0, &[]),
        STATE_ENDED
    );
    let drop_commits = seq.take_commits();
    assert_eq!(drop_commits.len(), 1);
    assert_eq!(
        drop_commits[0].wire_id(),
        exact_motion::gesture::COMMIT_WIRE_PAN_RELEASE
    );
}

#[cfg(exact_native)]
#[test]
fn session_native_event_delivers_gesture_commits_and_projects_authored_translate() {
    use crate::{AndroidMeasure, Session};
    use exact_engine_api::{Metrics, SafeAreaInsets, Viewport};
    use exact_motion::gesture::{COMMIT_WIRE_DETENT_RELEASE, COMMIT_WIRE_SWIPE_RIGHT};

    struct StubMeasure;
    impl AndroidMeasure for StubMeasure {
        fn measure(&self, text: &str, fs: f32, _: u16, lh: f32, _: bool, _: f32) -> Metrics {
            Metrics {
                width: text.len() as f32 * fs * 0.5,
                height: if lh > 0.0 { lh } else { fs * 1.25 },
                baseline: fs,
            }
        }
    }

    let src = r##"
component App
  state swipes = 0
  state detent = 0
  action onRight
    swipes = swipes + 1
  action onSnap(target, velocity)
    detent = target
  action resetSheet
    detent = 0
  view
    column width="100%" height="100%"
      column width=200 height=80 gesture="swipe(both, knee=64, commit=110)" swiperight=onRight
        text `Swipes: ${swipes}`
      column width=200 height=80 gesture="detents(translate, -220, -110, 0)" detentrelease=onSnap translate=`0px ${detent}px`
        text `Detent: ${detent}`
      button press=resetSheet
        text "Close"
"##;
    let plan = contract::compile(src).unwrap().encode();
    let vp = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session = Session::boot(&plan, 1, vp, SafeAreaInsets::default(), StubMeasure).unwrap();
    let _ = session.take_and_acknowledge_delta().expect("initial delta");

    let rev = session.snapshot().header.revision;
    let mut swipe_node = None;
    let mut sheet_node = None;
    let mut btn_node = None;
    let mut stack: Vec<u32> = session.roots().to_vec();
    while let Some(id) = stack.pop() {
        let Some(item) = session.snapshot().item(id) else {
            continue;
        };
        let g = item.node.generation;
        for &cid in &item.children {
            stack.push(cid);
            if let Some((_, txt)) = session.snapshot().row::<exact_scene::Text>(cid) {
                if txt.starts_with("Swipes:") {
                    swipe_node = Some((id, g));
                } else if txt.starts_with("Detent:") {
                    sheet_node = Some((id, g));
                } else if txt == "Close" {
                    btn_node = Some((id, g));
                }
            }
        }
    }
    let (sid, sgen) = swipe_node.expect("swipe card");
    let (did, dgen) = sheet_node.expect("detent sheet");
    let (bid, bgen) = btn_node.expect("reset button");

    // 1. Swipe-right commit increments state.
    assert!(session.native_event(rev, sid, sgen, COMMIT_WIRE_SWIPE_RIGHT, String::new(), 10));
    let d1 = session
        .take_and_acknowledge_delta()
        .expect("swipe delta")
        .to_vec();
    assert!(
        d1.windows(b"Swipes: 1".len()).any(|w| w == b"Swipes: 1"),
        "expected swipe commit to increment counter"
    );

    // 2. Detent-release commit updates detent state and projects authored translate.
    let rev2 = session.snapshot().header.revision;
    assert!(session.native_event(
        rev2,
        did,
        dgen,
        COMMIT_WIRE_DETENT_RELEASE,
        "-220,0".into(),
        20
    ));
    let d2 = session
        .take_and_acknowledge_delta()
        .expect("detent delta")
        .to_vec();
    assert!(
        d2.windows(b"Detent: -220".len())
            .any(|w| w == b"Detent: -220"),
        "expected detent commit to update state"
    );
    // Trailing gesture_styles section should encode (-220f32).to_le_bytes().
    let y_bytes = (-220.0f32).to_le_bytes();
    assert!(
        d2.windows(4).any(|w| w == y_bytes),
        "expected authored translate -220px in trailing gesture_styles delta"
    );

    // 3. Button press resets detent back to 0 and emits updated authored translate 0px!
    let rev3 = session.snapshot().header.revision;
    assert!(session.press(rev3, bid, bgen, 30));
    let d3 = session
        .take_and_acknowledge_delta()
        .expect("reset delta")
        .to_vec();
    assert!(
        d3.windows(b"Detent: 0".len()).any(|w| w == b"Detent: 0"),
        "expected button press to reset detent to 0"
    );
}

#[test]
fn hybrid_reorder_delta_and_gesture_session_round_trip() {
    let src = r#"component App
  state rows = ["a", "b", "c"]
  state log = ""
  action onDrop(item: string, before: option<string>, ev: ReorderEvent)
    let b = match before { case some(v) => v, case none => "end" }
    log = `${item}->${b}:${ev.from}->${ev.to}`
  view
    column
      list id="tasks" testId="tasks" virtualized=true reorderdrop=onDrop estimated-item-height=50 height=200
        for r in rows key=r
          column height=50
            box reorderFor="tasks" width=24 height=24
            text r
      text log testId="log"
"#;
    struct StubMeasure;
    impl crate::AndroidMeasure for StubMeasure {
        fn measure(
            &self,
            text: &str,
            size_dp: f32,
            _: u16,
            _: f32,
            _: bool,
            _: f32,
        ) -> exact_engine_api::Metrics {
            exact_engine_api::Metrics {
                width: text.len() as f32 * size_dp * 0.5,
                height: size_dp * 1.2,
                baseline: size_dp,
            }
        }
    }
    let plan = contract::compile(src).expect("compile").encode();
    let vp = exact_engine_api::Viewport {
        width: 390.0,
        height: 600.0,
        font: 16.0,
    };
    let mut session =
        crate::Session::boot(&plan, 1, vp, crate::SafeAreaInsets::default(), StubMeasure)
            .expect("session");
    let delta = session.take_and_acknowledge_delta().expect("initial delta");
    assert!(delta.windows(5).any(|w| w == b"tasks"));

    let mut g = HybridGestureSession::new(8.0);
    let mut buf = Vec::new();
    let push_u32 = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
    let push_f32 = |b: &mut Vec<u8>, v: f32| b.extend_from_slice(&v.to_le_bytes());
    let push_str = |b: &mut Vec<u8>, s: &str| {
        push_u32(b, s.len() as u32);
        b.extend_from_slice(s.as_bytes());
    };
    push_u32(&mut buf, 1);
    push_u32(&mut buf, 100);
    push_u32(&mut buf, 3);
    for v in [0.0f32, 100.0, 320.0, 200.0, 0.0, 0.0, 150.0] {
        push_f32(&mut buf, v);
    }
    push_str(&mut buf, "tasks");
    push_str(&mut buf, "");
    push_u32(&mut buf, 3);
    for (idx, (row, y, key)) in [(101u32, 0.0f32, "a"), (102, 50.0, "b"), (103, 100.0, "c")]
        .into_iter()
        .enumerate()
    {
        push_u32(&mut buf, row);
        push_u32(&mut buf, idx as u32);
        push_f32(&mut buf, y);
        push_f32(&mut buf, 50.0);
        push_str(&mut buf, key);
    }
    push_u32(&mut buf, 3);
    for row in [101u32, 102, 103] {
        push_u32(&mut buf, row + 100);
        push_u32(&mut buf, row);
        push_u32(&mut buf, 100);
        buf.push(0);
    }
    assert!(!g.sync_reorder_bytes(&buf, 0.0));
    let down = g.reorder_step_pointer(1, 0, 20.0, 125.0, 0.0, &[201]);
    assert_eq!(down, 0b010);
    let drag = g.reorder_step_pointer(1, 1, 20.0, 190.0, 0.05, &[]);
    assert_eq!(drag, 0b111);
    let (nodes, vals) = g.reorder_lifted(0.05).expect("lifted");
    assert_eq!(nodes[0], 101);
    assert!((vals[5] - 65.0).abs() < 1e-3);
    let offsets = g.reorder_sibling_offsets(0.15);
    assert_eq!(*offsets.last().unwrap(), 1.0);
    let _ = g.reorder_step_pointer(1, 2, 20.0, 190.0, 0.2, &[]);
    let commits = g.take_commits();
    assert_eq!(commits.len(), 1);
    assert_eq!(
        commits[0].wire_id(),
        exact_motion::gesture::COMMIT_WIRE_REORDER_DROP
    );
    assert_eq!(commits[0].format_payload(), r#"["a","c","tasks","tasks"]"#);
}

#[cfg(all(exact_native, exact_android_canvas))]
#[test]
fn layout_pan_final_movement_and_release_share_the_shown_revision_until_acknowledgement() {
    use crate::{FixedMeasure, SafeAreaInsets, Session, Viewport};
    let plan = contract::compile(
        r#"component App:
  state distance = 0
  state speed = 0
  action drag(dx: number, dy: number):
    distance = distance + dx - dy
  action settle(vx: number, vy: number):
    speed = vx - vy
  action restore:
    distance = 0
  view:
    column pan=drag panrelease=settle pancancel=restore touch-action="pan-y" height=80:
      text `Pan ${distance} at ${speed}`
"#,
    )
    .unwrap();
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 16.,
    };
    let mut session = Session::boot(
        &plan.encode(),
        1,
        viewport,
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let delta = session.take_and_acknowledge_delta().unwrap();
    let start = delta.windows(4).position(|w| w == b"MOTN").unwrap();
    let word = |i| u32::from_le_bytes(delta[start + i..start + i + 4].try_into().unwrap());
    assert_eq!(word(4), 1);
    let node = word(8);
    assert_eq!(word(20), 3 | 4 | 8 | 16);
    let revision = session.snapshot().header.revision;
    let generation = session.snapshot().item(node).unwrap().node.generation;
    assert!(!session.native_event(revision, node, generation + 1, 29, "100,0".into(), 0));
    assert!(session.take_delta().is_none());

    let expect = |delta: &[u8], text: &str| {
        assert!(
            delta.windows(text.len()).any(|s| s == text.as_bytes()),
            "missing {text}"
        );
    };
    assert!(session.native_event(revision, node, generation, 29, "23,2".into(), 1));
    expect(
        &session.take_and_acknowledge_delta().unwrap(),
        "Pan 21 at 0",
    );

    let revision = session.snapshot().header.revision;
    assert!(session.native_event(revision, node, generation, 29, "-1.5,3".into(), 2));
    expect(session.take_delta().unwrap(), "Pan 16.5 at 0");
    assert!(session.native_event(revision, node, generation, 16, "470,-30".into(), 2));
    assert!(session.acknowledge_in_flight());
    expect(
        &session.take_and_acknowledge_delta().unwrap(),
        "Pan 16.5 at 500",
    );

    let revision = session.snapshot().header.revision;
    assert!(session.native_event(revision, node, generation, 29, "5,0".into(), 3));
    assert!(session.native_event(revision, node, generation, 37, String::new(), 4));
    expect(
        &session.take_and_acknowledge_delta().unwrap(),
        "Pan 0 at 500",
    );
}
