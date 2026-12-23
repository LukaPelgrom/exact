//! Tests for packed `POSN` position-only deltas, lazy `sent_geom` allocation,
//! `viewport-fit` and open-dialog fallback guards, restored `MOTN` motion rows,
//! and rollback when JNI byte-array allocation fails.

mod wire;

use exact_android::{FixedMeasure, FlightState, Session, WakeOutcome, POSN_MAGIC};
use exact_engine_api::{SafeAreaInsets, Viewport};
use wire::Mirror;

fn viewport() -> Viewport {
    Viewport {
        width: 412.0,
        height: 915.0,
        font: 16.0,
    }
}

fn compile_plan(source: &str) -> Vec<u8> {
    contract::compile(source)
        .expect("compile contract")
        .encode()
}

fn moving_interactive_app(n: usize) -> String {
    let items: String = (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
    format!(
        r##"component App
  state tick = 0
  state wide = false
  action step
    tick = tick + 1
  action grow
    wide = !wide
  task ticker mount
    every(8, step)
  derive items = [{items}]
  view
    column width=412 height=915 position="relative" overflow="hidden" background-color="#111827"
      for i in items key=i
        box position="absolute" left=((i * 7 + tick * 3) % 396) top=((i * 13 + tick * 5) % 899) width=(wide ? 24 : 16) height=16 border-radius=8 background-color="#38bdf8"
      button press=grow testId="grow" width=80 height=40
        text "Grow"
"##
    )
}

#[test]
fn general_position_only_deltas_build_sent_geom_lazily_pack_posn_and_fall_back_on_size_change() {
    let plan = compile_plan(&moving_interactive_app(16));
    let mut session = Session::boot(
        &plan,
        2,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    session.set_test_clock_ms(0.0);

    let mut mirror = Mirror::default();
    let init = session.take_and_acknowledge_delta().expect("initial delta");
    assert_eq!(init[12], 1);
    assert_eq!(
        session.sent_geom_len_for_test(),
        0,
        "initial whole frame must not retain per-node sent_geom signatures before motion occurs"
    );
    mirror.apply(&init);
    let grow_id = mirror.by_test_id("grow").expect("grow button");
    let grow_gen = mirror.nodes[&grow_id].generation;

    // Tick 1 is the first position-only candidate: it lazily builds sent_geom and emits a
    // standard incremental frame establishing the baseline.
    let d1 = session.next_deadline().expect("tick 1");
    session.set_test_clock_ms(d1.at_ms);
    assert_eq!(
        session.wake_deadline(d1.token, d1.at_ms as u64),
        WakeOutcome::Ran
    );
    let first_move = session
        .take_and_acknowledge_delta()
        .expect("first moving delta");
    assert_eq!(
        first_move[12], 0,
        "first position-only tick populates baseline signatures and emits standard incremental frame"
    );
    assert!(
        session.sent_geom_len_for_test() >= 16,
        "sent_geom populated lazily on first position-only change"
    );
    mirror.apply(&first_move);

    // Tick 2 changes only left/top of the 16 boxes -> must emit packed POSN (12 B/node),
    // skipping the stationary button completely.
    let d2 = session.next_deadline().expect("tick 2");
    session.set_test_clock_ms(d2.at_ms);
    assert_eq!(
        session.wake_deadline(d2.token, d2.at_ms as u64),
        WakeOutcome::Ran
    );
    let pos_delta = session
        .take_and_acknowledge_delta()
        .expect("pos-only delta");
    assert_eq!(
        pos_delta[12], 2,
        "subsequent position-only tick must pack as POSN"
    );
    assert_eq!(
        u32::from_le_bytes(pos_delta[13..17].try_into().unwrap()),
        POSN_MAGIC
    );
    let count = u32::from_le_bytes(pos_delta[17..21].try_into().unwrap()) as usize;
    assert_eq!(
        count, 16,
        "stationary button must not be emitted in POSN frame"
    );
    assert_eq!(
        pos_delta.len(),
        21 + 16 * 12,
        "POSN frame must be exactly 12 B/node + 21 B header"
    );
    mirror.apply(&pos_delta);
    let root = mirror.roots[0];
    let boxes: Vec<u32> = mirror.nodes[&root]
        .children
        .iter()
        .copied()
        .filter(|&id| id != grow_id)
        .collect();
    assert_eq!(boxes.len(), 16);
    for (i, &cid) in boxes.iter().enumerate() {
        assert_eq!(
            mirror.nodes[&cid].frame[0],
            ((i * 7 + 6) % 396) as f32,
            "node {cid} x at tick 2"
        );
        assert_eq!(
            mirror.nodes[&cid].frame[1],
            ((i * 13 + 10) % 899) as f32,
            "node {cid} y at tick 2"
        );
    }

    // Pressing Grow changes box width 16 -> 24 -> must fall back to full incremental MASK_GEOM frame.
    assert!(session.press(mirror.revision, grow_id, grow_gen, 20));
    let size_delta = session
        .take_and_acknowledge_delta()
        .expect("size change delta");
    assert_eq!(
        size_delta[12], 0,
        "width change must emit standard incremental delta, not POSN"
    );
    mirror.apply(&size_delta);
    let first_box = boxes[0];
    assert_eq!(
        mirror.nodes[&first_box].frame[2], 24.0,
        "width updated to 24"
    );

    // Next position-only tick resumes packed POSN cleanly with the new width preserved.
    let d3 = session.next_deadline().expect("tick 3");
    session.set_test_clock_ms(d3.at_ms);
    assert_eq!(
        session.wake_deadline(d3.token, d3.at_ms as u64),
        WakeOutcome::Ran
    );
    let pos_delta_2 = session
        .take_and_acknowledge_delta()
        .expect("resumed POSN delta");
    assert_eq!(
        pos_delta_2[12], 2,
        "subsequent position-only tick resumes POSN"
    );
    assert_eq!(
        session.sent_geom_walks_for_test(),
        1,
        "only the first position-only tick populates sent_geom"
    );
    mirror.apply(&pos_delta_2);
    assert_eq!(
        mirror.nodes[&first_box].frame[2], 24.0,
        "POSN preserves width 24"
    );

    // Refusing a POSN delta drops sent_geom entries AND backing capacity, and recovers via a whole snapshot.
    let d4 = session.next_deadline().expect("tick 4");
    session.set_test_clock_ms(d4.at_ms);
    assert_eq!(
        session.wake_deadline(d4.token, d4.at_ms as u64),
        WakeOutcome::Ran
    );
    let in_flight = session.take_delta().expect("POSN in flight").to_vec();
    assert_eq!(in_flight[12], 2);
    let seq = session.in_flight_seq();
    let rev = u64::from_le_bytes(in_flight[0..8].try_into().unwrap());
    let gen = u32::from_le_bytes(in_flight[8..12].try_into().unwrap());
    assert!(session.refuse_delta(seq, rev, gen));
    assert_eq!(session.sent_geom_len_for_test(), 0);
    assert_eq!(
        session.sent_geom_capacity_for_test(),
        0,
        "whole-scene recovery / refusal must release sent_geom HashMap capacity"
    );
    let recovery = session
        .take_and_acknowledge_delta()
        .expect("whole recovery");
    assert_eq!(recovery[12], 1, "refused POSN recovers via whole snapshot");
    assert_eq!(session.sent_geom_capacity_for_test(), 0);
    let mut fresh = Mirror::default();
    fresh.apply(&recovery);
    assert_eq!(
        fresh.nodes[&first_box].frame[0],
        ((4 * 3) % 396) as f32,
        "recovery snapshot keeps latest moved position"
    );
}

#[test]
fn width_only_change_does_not_walk_scene_or_allocate_sent_geom() {
    let items: String = (0..64)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let src = format!(
        r##"component App
  state wide = false
  action toggle
    wide = !wide
  derive items = [{items}]
  view
    column width=412 height=915 position="relative" overflow="hidden"
      for i in items key=i
        box position="absolute" left=(i * 4) top=(i * 8) width=(wide ? 32 : 16) height=16 background-color="#38bdf8"
      button press=toggle testId="toggle" width=80 height=40
        text "Toggle"
"##
    );
    let plan = compile_plan(&src);
    let mut session = Session::boot(
        &plan,
        21,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    let init = session.take_and_acknowledge_delta().expect("init");
    mirror.apply(&init);
    assert_eq!(session.sent_geom_len_for_test(), 0);
    assert_eq!(session.sent_geom_capacity_for_test(), 0);
    assert_eq!(session.sent_geom_walks_for_test(), 0);

    let toggle_id = mirror.by_test_id("toggle").unwrap();
    let toggle_gen = mirror.nodes[&toggle_id].generation;
    for step in 1..=4u64 {
        assert!(session.press(mirror.revision, toggle_id, toggle_gen, step * 16));
        let delta = session.take_and_acknowledge_delta().expect("width delta");
        assert_eq!(delta[12], 0, "width-only change must stay on ordinary path");
        mirror.apply(&delta);
        assert_eq!(
            session.sent_geom_walks_for_test(),
            0,
            "step {step}: width-only change without any node move must not walk the scene"
        );
        assert_eq!(
            session.sent_geom_len_for_test(),
            0,
            "step {step}: width-only change must keep sent_geom empty"
        );
        assert_eq!(
            session.sent_geom_capacity_for_test(),
            0,
            "step {step}: width-only change must allocate zero sent_geom capacity"
        );
    }
}

#[test]
fn whole_scene_replacing_large_moving_scene_releases_sent_geom_capacity() {
    let plan = compile_plan(&moving_interactive_app(256));
    let mut session = Session::boot(
        &plan,
        22,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    session.set_test_clock_ms(0.0);
    let _ = session.take_and_acknowledge_delta().expect("init");
    // Two ticks warm sent_geom and emit a POSN frame over 256+ nodes.
    for _ in 0..2 {
        let d = session.next_deadline().expect("tick");
        session.set_test_clock_ms(d.at_ms);
        assert_eq!(
            session.wake_deadline(d.token, d.at_ms as u64),
            WakeOutcome::Ran
        );
        let _ = session.take_and_acknowledge_delta().expect("tick delta");
    }
    assert!(
        session.sent_geom_capacity_for_test() >= 256,
        "large animated scene populated sent_geom"
    );
    // A theme refresh emits a whole scene and must return sent_geom backing capacity to 0.
    session.set_dark(true);
    let whole = session.take_and_acknowledge_delta().expect("whole theme");
    assert_eq!(whole[12], 1);
    assert_eq!(session.sent_geom_len_for_test(), 0);
    assert_eq!(
        session.sent_geom_capacity_for_test(),
        0,
        "whole scene replacement must release sent_geom capacity"
    );
}

#[test]
fn move_with_clipboard_or_world_message_drains_commands_alongside_posn() {
    // 1. Tap that moves a box AND posts a world message after POSN is warm:
    //    both the position update and the queued world message are emitted immediately.
    let world_src = r##"component App
  state x = 10
  action move_only
    x = x + 10
  action move_and_post
    x = x + 10
    postMessage("ping", "world")
  view
    column width=412 height=915 position="relative"
      canvas surface=world() width=200 height=80
      box position="absolute" left=x top=20 width=24 height=24 background-color="#38bdf8" testId="mover"
      button press=move_only testId="move" width=80 height=40
        text "Move"
      button press=move_and_post testId="post" width=80 height=40
        text "Post"
"##;
    let plan = compile_plan(world_src);
    let mut session = Session::boot(
        &plan,
        23,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    let init = session.take_and_acknowledge_delta().expect("init");
    mirror.apply(&init);
    let move_id = mirror.by_test_id("move").unwrap();
    let move_gen = mirror.nodes[&move_id].generation;
    let post_id = mirror.by_test_id("post").unwrap();
    let post_gen = mirror.nodes[&post_id].generation;

    // Warm sent_geom and confirm pure move emits POSN.
    assert!(session.press(mirror.revision, move_id, move_gen, 10));
    mirror.apply(&session.take_and_acknowledge_delta().expect("warm 1"));
    assert!(session.press(mirror.revision, move_id, move_gen, 20));
    let posn = session.take_and_acknowledge_delta().expect("warm 2");
    assert_eq!(posn[12], 2, "pure move uses POSN");
    mirror.apply(&posn);

    // Tap moving the box and posting a world message: take_delta + immediate drain yields both.
    assert!(session.press(mirror.revision, post_id, post_gen, 30));
    let delta = session
        .take_delta()
        .expect("move + postMessage delta")
        .to_vec();
    assert_eq!(delta[12], 2, "a message does not widen a pure move");
    assert_eq!(
        session.take_surface_message(),
        Some(("world".to_string(), "ping".to_string())),
        "world postMessage must be immediately drainable alongside a position frame"
    );
    assert!(session.acknowledge_in_flight());
    mirror.apply(&delta);
    let mover_id = mirror.by_test_id("mover").unwrap();
    assert_eq!(mirror.nodes[&mover_id].frame[0], 40.0);

    // 2. Tap that moves a box AND writes the clipboard after POSN is warm (when built with
    //    `--features clipboard-writer`, matching shipping Android builds that grant clipboard.write).
    #[cfg(feature = "clipboard-writer")]
    {
        let dir = std::env::temp_dir().join(format!("exact-andmotion-clip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("app.json"),
            r#"{"app":{"id":"org.example.clipmove","name":"ClipMove"},"grants":["clipboard.write"]}"#,
        )
        .unwrap();
        let clip_src = r##"component App
  state x = 10
  action move_only
    x = x + 10
  action move_and_copy
    x = x + 10
    copyText("moved-value")
  view
    column width=412 height=915 position="relative"
      box position="absolute" left=x top=20 width=24 height=24 background-color="#38bdf8" testId="mover"
      button press=move_only testId="move" width=80 height=40
        text "Move"
      button press=move_and_copy testId="copy" width=80 height=40
        text "Copy"
"##;
        let clip_path = dir.join("app.contract");
        std::fs::write(&clip_path, clip_src).unwrap();
        let clip_plan = contract::compile_path(&clip_path)
            .expect("compile clipboard move contract")
            .encode();
        let _ = std::fs::remove_dir_all(&dir);

        let mut clip_session = Session::boot(
            &clip_plan,
            24,
            viewport(),
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut clip_mirror = Mirror::default();
        clip_mirror.apply(&clip_session.take_and_acknowledge_delta().expect("init"));
        let c_move = clip_mirror.by_test_id("move").unwrap();
        let c_move_gen = clip_mirror.nodes[&c_move].generation;
        let c_copy = clip_mirror.by_test_id("copy").unwrap();
        let c_copy_gen = clip_mirror.nodes[&c_copy].generation;

        assert!(clip_session.press(clip_mirror.revision, c_move, c_move_gen, 10));
        clip_mirror.apply(&clip_session.take_and_acknowledge_delta().expect("warm 1"));
        assert!(clip_session.press(clip_mirror.revision, c_move, c_move_gen, 20));
        let c_posn = clip_session.take_and_acknowledge_delta().expect("warm 2");
        assert_eq!(c_posn[12], 2, "pure move uses POSN");
        clip_mirror.apply(&c_posn);

        assert!(clip_session.press(clip_mirror.revision, c_copy, c_copy_gen, 30));
        let c_delta = clip_session
            .take_delta()
            .expect("move + copyText delta")
            .to_vec();
        assert_eq!(
            c_delta[12], 2,
            "a clipboard write does not widen a pure move"
        );
        assert_eq!(
            clip_session.take_clipboard_writes_for_test(),
            vec!["moved-value".to_string()],
            "clipboard write must be immediately drainable alongside a position frame"
        );
        assert!(clip_session.acknowledge_in_flight());
        clip_mirror.apply(&c_delta);
        let c_mover = clip_mirror.by_test_id("mover").unwrap();
        assert_eq!(clip_mirror.nodes[&c_mover].frame[0], 40.0);
    }

    // 7. Production call-site wiring checks (W1): ExactCanvasView.drawNode must actually call
    //    tryDrawSimpleNode, and ExactActivity must not skip reset or early-acknowledge.
    let canvas_kt = include_str!("../app/src/main/java/exact/android/ExactCanvasView.kt");
    let draw_node_body = canvas_kt
        .split_once("private fun drawNode(")
        .expect("drawNode in ExactCanvasView.kt")
        .1
        .split_once("private fun drawNodeBody(")
        .expect("drawNodeBody after drawNode")
        .0;
    assert!(
        draw_node_body.contains("tryDrawSimpleNode("),
        "ExactCanvasView.drawNode must call tryDrawSimpleNode on the production draw path"
    );

    // 8. ExactActivity.drainOwner must run every outbound drain unconditionally for POSN frames
    //    (no `isPosFast` branch skipping clipboard, world postMessage, HTTP, intents, or viewport-fit).
    let activity = include_str!("../app/src/main/java/exact/android/ExactActivity.kt");
    assert!(
        !activity.contains("isPosFast"),
        "ExactActivity.drainOwner must not skip outbound queue drains on POSN frames"
    );
    let drain_body = activity
        .split_once("private fun drainOwner(")
        .expect("drainOwner in ExactActivity.kt")
        .1
        .split_once("private fun syncSceneImages(")
        .expect("syncSceneImages after drainOwner")
        .0;
    let take_idx = drain_body.find("Native.takeDelta(h)").expect("takeDelta");
    let clip_idx = drain_body
        .find("clipboard?.drain()")
        .expect("clipboard drain");
    let world_idx = drain_body
        .find("worldPostQueue.drainOnOwner")
        .expect("worldPostQueue drain");
    let http_idx = drain_body
        .find("Native.takeHttpRequests(h)")
        .expect("HTTP drain");
    let intents_idx = drain_body
        .find("Native.takeWindowIntents(h)")
        .expect("intents drain");
    let post_ui_idx = drain_body
        .find("postOwnerResult {")
        .expect("postOwnerResult");
    assert!(
        take_idx < http_idx
            && http_idx < intents_idx
            && intents_idx < clip_idx
            && clip_idx < world_idx
            && world_idx < post_ui_idx,
        "all outbound queues must drain in canonical order before posting the UI frame"
    );
}

#[test]
fn static_scene_with_text_updates_retains_zero_sent_geom_signatures() {
    let src = r##"component App
  state count = 0
  action inc
    count = count + 1
  view
    column width=412 height=915
      text `Count: ${count}` testId="label"
      button press=inc testId="inc"
        text "Inc"
"##;
    let plan = compile_plan(src);
    let mut session = Session::boot(
        &plan,
        3,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    let init = session.take_and_acknowledge_delta().expect("init");
    mirror.apply(&init);
    assert_eq!(session.sent_geom_len_for_test(), 0);

    let inc_id = mirror.by_test_id("inc").unwrap();
    let inc_gen = mirror.nodes[&inc_id].generation;
    for step in 1..=5u64 {
        assert!(session.press(mirror.revision, inc_id, inc_gen, step * 16));
        let delta = session.take_and_acknowledge_delta().expect("text delta");
        assert_eq!(delta[12], 0);
        mirror.apply(&delta);
        assert_eq!(
            session.sent_geom_len_for_test(),
            0,
            "app that never moves a node must retain zero sent_geom signatures"
        );
    }
}

#[test]
fn byte_array_boundary_contract_and_failed_take_rollback() {
    // 6. Real JNI takeDelta test (when compiled with exact_android_open_url) verifies
    //    `take_delta_rolls_back_flight_loan_when_new_byte_array_returns_null`; also check
    //    the rollback contract directly on Session here.
    let jni_rs = include_str!("../src/jni.rs");
    let raw_rs = include_str!("../src/jni/raw.rs");
    let native_kt = include_str!("../app/src/main/java/exact/android/Native.kt");
    let activity_kt = include_str!("../app/src/main/java/exact/android/ExactActivity.kt");
    assert!(!jni_rs.contains("takeDeltaBuffer"));
    assert!(!raw_rs.contains("FN_NEW_DIRECT_BYTE_BUFFER"));
    assert!(!native_kt.contains("takeDeltaBuffer"));
    assert!(activity_kt.contains("Native.takeDelta(h)"));
    assert!(!activity_kt.contains("takeDeltaBuffer"));
    assert!(jni_rs.contains("session.rollback_failed_take()"));

    // 2. Behavioral check: rolling back a failed JNI take releases the flight loan so the next
    //    take succeeds with a whole snapshot instead of withholding every subsequent frame.
    let plan = compile_plan(&moving_interactive_app(4));
    let mut session = Session::boot(
        &plan,
        4,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    assert!(session.take_delta().is_some());
    assert!(session.flight_state().is_in_flight());
    assert!(
        session.take_delta().is_none(),
        "in-flight loan withholds take"
    );
    assert!(session.rollback_failed_take());
    assert_eq!(session.flight_state(), FlightState::Idle);
    assert!(session.has_pending_revision());
    let retried = session
        .take_and_acknowledge_delta()
        .expect("next take succeeds after rollback");
    assert_eq!(retried[12], 1, "rollback recovers with a whole snapshot");
}

#[cfg(exact_native)]
#[test]
fn viewport_fit_change_alongside_absolute_move_takes_full_path() {
    let src = r##"component App
  state covered = false
  state x = 10
  action move_and_toggle
    x = x + 15
    covered = !covered
  action move_only
    x = x + 15
  view
    main viewport-fit=(covered ? "cover" : "auto") width=412 height=915 position="relative"
      box position="absolute" left=x top=20 width=24 height=24 background-color="#38bdf8" testId="mover"
      button press=move_only testId="move" width=80 height=40
        text "Move"
      button press=move_and_toggle testId="toggle" width=80 height=40
        text "Toggle"
"##;
    let plan = compile_plan(src);
    let mut session = Session::boot(
        &plan,
        5,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    let init = session.take_and_acknowledge_delta().expect("init");
    mirror.apply(&init);
    assert!(!session.viewport_cover());

    let move_id = mirror.by_test_id("move").unwrap();
    let move_gen = mirror.nodes[&move_id].generation;
    let toggle_id = mirror.by_test_id("toggle").unwrap();
    let toggle_gen = mirror.nodes[&toggle_id].generation;

    // Warm sent_geom with two position-only moves so POSN is active.
    assert!(session.press(mirror.revision, move_id, move_gen, 10));
    let d1 = session.take_and_acknowledge_delta().expect("move 1");
    mirror.apply(&d1);
    assert!(session.press(mirror.revision, move_id, move_gen, 20));
    let d2 = session.take_and_acknowledge_delta().expect("move 2");
    assert_eq!(d2[12], 2, "pure move uses POSN");
    mirror.apply(&d2);

    // Move + change root viewport-fit auto -> cover in the same turn: MUST NOT emit POSN,
    // so ExactActivity runs syncViewportFit on the full branch.
    assert!(session.press(mirror.revision, toggle_id, toggle_gen, 30));
    let d3 = session
        .take_and_acknowledge_delta()
        .expect("viewport-fit change delta");
    assert_eq!(
        d3[12], 0,
        "viewport-fit change alongside position move must fall back to full incremental frame"
    );
    assert!(session.viewport_cover());
    mirror.apply(&d3);
    let mover_id = mirror.by_test_id("mover").unwrap();
    assert_eq!(mirror.nodes[&mover_id].frame[0], 55.0);
}

#[cfg(all(exact_native, exact_dialogs))]
#[test]
fn moving_box_outside_open_sheet_takes_full_path_for_open_dialog_guard() {
    // Move a box OUTSIDE the open dialog (so `dialogs.projection_dirty` stays false!) after
    // warming POSN while the sheet is closed. This directly exercises the `!self.dialogs.open.is_empty()`
    // guard rather than the independent `projection_dirty` guard in `dialogs.rs`.
    let src = r##"component App
  state x = 10
  state draft = ""
  action shift
    x = x + 20
  action edit(v: string)
    draft = v
  view
    column width=412 height=915 position="relative"
      button "Shift" press=shift testId="shift" width=80 height=40
      button "Open" commandfor="sheet" command="show-modal" testId="open" width=80 height=40
      box position="absolute" left=x top=10 width=16 height=16 background-color="#38bdf8" testId="outer"
      dialog id="sheet"
        column width=300 height=300 position="relative"
          button "SheetShift" press=shift testId="sheet-shift" width=80 height=40
          input value=draft input=edit aria-label="Sheet field" testId="sheet-field" width=200 height=44
"##;
    let plan = compile_plan(src);
    let mut session = Session::boot(
        &plan,
        6,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = Mirror::default();
    let init = session.take_and_acknowledge_delta().expect("init");
    mirror.apply(&init);

    // Warm sent_geom while the sheet is closed so pure moves use POSN.
    let shift_id = mirror.by_test_id("shift").unwrap();
    let shift_gen = mirror.nodes[&shift_id].generation;
    assert!(session.press(mirror.revision, shift_id, shift_gen, 10));
    mirror.apply(&session.take_and_acknowledge_delta().expect("warm 1"));
    assert!(session.press(mirror.revision, shift_id, shift_gen, 20));
    let posn_closed = session.take_and_acknowledge_delta().expect("warm 2");
    assert_eq!(
        posn_closed[12], 2,
        "moving outer box with sheet closed uses POSN"
    );
    mirror.apply(&posn_closed);

    // Open the commanded sheet.
    let open_id = mirror.by_test_id("open").unwrap();
    let open_gen = mirror.nodes[&open_id].generation;
    assert!(session.press(mirror.revision, open_id, open_gen, 30));
    while let Some(d) = session.take_and_acknowledge_delta() {
        mirror.apply(&d);
    }

    // Now move ONLY the outer box while the sheet stays open: no node inside the dialog changes,
    // so `projection_dirty` is false, and only `!self.dialogs.open.is_empty()` forces full encoding.
    let sheet_shift_id = mirror.any_by_test_id("sheet-shift")[0];
    let sheet_shift_gen = mirror.nodes[&sheet_shift_id].generation;
    for step in 1..=2u64 {
        assert!(session.press(
            mirror.revision,
            sheet_shift_id,
            sheet_shift_gen,
            40 + step * 10
        ));
        let delta = session
            .take_and_acknowledge_delta()
            .expect("outer move while sheet open");
        assert_eq!(
            delta[12], 0,
            "step {step}: open-sheet guard must force full incremental path even when projection_dirty is false"
        );
        mirror.apply(&delta);
    }
}

#[cfg(all(exact_native, exact_transforms))]
#[test]
fn translate_retains_motn_rows_alongside_extf() {
    let items: String = (0..8).map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
    let src = format!(
        r##"component App
  state tick = 0
  action step
    tick = tick + 1
  task ticker mount
    every(8, step)
  derive items = [{items}]
  view
    column width=412 height=915 position="relative" overflow="hidden"
      for i in items key=i
        box position="absolute" left=0 top=0 width=16 height=16 translate=`${{i + tick * 2}}px ${{i + tick * 3}}px`
"##
    );
    let plan = compile_plan(&src);
    let mut session = Session::boot(
        &plan,
        7,
        viewport(),
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    session.set_test_clock_ms(0.0);
    let init = session.take_and_acknowledge_delta().expect("init");
    assert!(
        init.windows(4).any(|w| w == b"MOTN"),
        "base MOTN rows must be preserved on initial translate frame"
    );
    let d1 = session.next_deadline().expect("tick 1");
    session.set_test_clock_ms(d1.at_ms);
    assert_eq!(
        session.wake_deadline(d1.token, d1.at_ms as u64),
        WakeOutcome::Ran
    );
    let delta = session
        .take_and_acknowledge_delta()
        .expect("translate delta");
    assert!(
        delta.windows(4).any(|w| w == b"MOTN"),
        "base MOTN rows must be preserved on incremental translate frames"
    );
    assert!(
        delta
            .windows(4)
            .any(|w| w == &exact_android::transforms::TRANSFORM_TAIL_MAGIC.to_le_bytes()),
        "incremental translate frame still emits EXTF tail"
    );
    let ax_src = include_str!("../app/src/main/java/exact/android/Scene.kt");
    let tf_src = include_str!("../app/src/main/java/exact/android/transforms/ExactTransforms.kt");
    assert!(
        ax_src.contains(
            "if (trackAx || (EXACT_NATIVE_VIEWS_ENABLED && trackNativeViews)) transforms.version"
        ),
        "transform version tracking for accessibility must not be gated on EXACT_NATIVE_VIEWS_ENABLED"
    );
    assert!(
        !tf_src.contains("EXACT_NATIVE_VIEWS_ENABLED"),
        "ExactTransforms.version updates must not be gated on EXACT_NATIVE_VIEWS_ENABLED"
    );
}
