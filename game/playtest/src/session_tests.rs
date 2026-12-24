use crate::{
    handle_json_line, FactValue, LookFilter, LookProvider, LookSnapshot, LookSummary, ObserveMask,
    PlaytestAdapter, PlaytestError, PlaytestSession, StopOn,
};
use exact_game_core::{
    components, CueKind, Data, Entity, Game, Identity, Input, InputKind, Outbound, Owner, Player,
    PointerPhase, Read, Registration, Settings, Sim, Tick, ViewId, World,
};
use exact_game_data::OrderedMap;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct TestArgs {
    paused: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct State {
    ticks: u32,
    cancels: u32,
    downs: u32,
    right_ticks: u32,
    moves: u32,
    ups: u32,
    cancel_x: i32,
}

const PING: CueKind = CueKind::named("ping");

components! {
    resources: [State],
    cues: [PING],
}

struct TestGame;

impl Game for TestGame {
    type Args = TestArgs;

    fn registration() -> Registration {
        Registration::new().list(list()).pause("paused")
    }

    fn setup(w: &mut World, _: &TestArgs) {
        w.insert_resource(State::default());
    }

    fn tick(w: &mut World, input: &Input, _: &TestArgs) {
        let p0 = input.player(Player(0));
        let right = p0.held("right");
        let mut st = w.resource_mut::<State>();
        for ptr in p0.pointers() {
            match ptr.phase {
                PointerPhase::Down => st.downs += 1,
                PointerPhase::Move => st.moves += 1,
                PointerPhase::Up => st.ups += 1,
                PointerPhase::Cancel => {
                    st.cancels += 1;
                    st.cancel_x = ptr.position[0];
                }
            }
        }
        st.ticks += 1;
        if right {
            st.right_ticks += 1;
        }
        w.cue(PING, None, ());
    }
}

#[derive(Clone, Default)]
struct TestAdapter;

impl PlaytestAdapter<TestGame> for TestAdapter {
    fn observe_facts(&self, read: &Read<'_>, out: &mut OrderedMap<String, FactValue>) {
        let st = read.resource::<State>();
        out.insert("ticks".into(), FactValue::Int(i64::from(st.ticks)));
        out.insert("cancels".into(), FactValue::Int(i64::from(st.cancels)));
        out.insert("downs".into(), FactValue::Int(i64::from(st.downs)));
        out.insert(
            "right_ticks".into(),
            FactValue::Int(i64::from(st.right_ticks)),
        );
    }

    fn tick_events(&mut self, _: &Read<'_>, _: Tick, outbound: &[Outbound], out: &mut Vec<String>) {
        for item in outbound {
            if let Outbound::Cue(cue) = item {
                if cue.key.kind == PING.id {
                    out.push("ping".into());
                }
            }
        }
    }
}

fn new_session() -> PlaytestSession<TestGame, TestAdapter> {
    PlaytestSession::new(
        TestArgs::default(),
        42,
        Identity {
            logic: 7,
            content: 1,
        },
        TestAdapter,
    )
    .expect("session init")
}

struct StubLookProvider {
    snapshot: LookSnapshot,
}

impl LookProvider for StubLookProvider {
    fn on_reset(&mut self, _: &mut Sim, _: &Settings) {}
    fn on_sync(&mut self, _: &mut Sim, _: &Settings) {}
    fn snapshot(&self, _: &Sim, _: ViewId) -> Option<LookSnapshot> {
        Some(self.snapshot.clone())
    }
}

#[test]
fn a_sign_is_no_hex_digit() {
    let mut s = new_session();
    for (request, expected) in [
        (
            r#"{"op":"checkpoint","name":"\u0041"}"#,
            r#""checkpoint":"A""#,
        ),
        (
            r#"{"op":"checkpoint","name":"\u+041"}"#,
            "invalid hex in \\\\u escape",
        ),
        (
            r#"{"op":"input","kind":"message","topic":"t","payload_hex":"0FaBcd"}"#,
            r#""accepted":true"#,
        ),
        (
            r#"{"op":"input","kind":"message","topic":"t","payload_hex":"+F"}"#,
            "invalid hex byte",
        ),
        (
            r#"{"op":"input","kind":"message","topic":"t","payload_hex":"0F+1"}"#,
            "invalid hex byte",
        ),
    ] {
        let response = handle_json_line(&mut s, request);
        assert!(response.contains(expected), "{request}: {response}");
    }

    let mut inputs = s.input_log.iter();
    let exact_game_core::InputKind::Message(message) = &inputs.next().unwrap().event.kind else {
        panic!("expected a recorded message");
    };
    assert!(inputs.next().is_none());
    let expected = vec![0x0f, 0xab, 0xcd];
    assert_eq!(message.payload, expected);
    assert_eq!(message.payload.capacity(), expected.capacity());
}

#[test]
fn seeded_abandoned_input_log_changes_replay_after_restore() {
    let mut s = new_session();
    s.save_checkpoint("start").unwrap();
    s.press(Player(0), "right").unwrap();
    s.step(5).unwrap();
    let abandoned = s.input_log.clone();

    s.restore_checkpoint("start").unwrap();
    s.step(5).unwrap();
    let replay = |s: &PlaytestSession<TestGame, TestAdapter>| {
        exact_game_scenario::drive::<TestGame>(&s.export_drive_bytes().unwrap()).unwrap()[0].world
    };
    assert_eq!(replay(&s), s.world_hash());
    s.input_log = abandoned;
    assert_ne!(replay(&s), s.world_hash());
}

#[test]
fn seeded_replacing_a_checkpoint_does_not_copy_recorded_payloads() {
    let mut session = new_session();
    let mut original = Vec::new();
    for tick in 0..128 {
        session.save_checkpoint("latest").unwrap();
        let payload = vec![tick; 1024];
        original.push(payload.as_ptr());
        session.message(Player(0), "sample", payload).unwrap();
        session.step(1).unwrap();
    }
    // Count retained allocations instead of timing the allocator.
    let mut retained = 0;
    for (index, input) in session.input_log.iter().enumerate() {
        let exact_game_core::InputKind::Message(message) = &input.event.kind else {
            panic!("expected a recorded message");
        };
        assert_eq!(input.enqueue, Tick(index as u64));
        retained += usize::from(message.payload.as_ptr() == original[index]);
    }
    assert_eq!(retained, original.len());
    session.restore_checkpoint("latest").unwrap();
    assert_eq!(session.input_log.iter().count(), 127);
    let bytes = session.export_capsule_bytes().unwrap();
    let replay = session.replay_capsule_bytes(&bytes).unwrap();
    assert_eq!(replay.final_hash, session.world_hash());
}

#[test]
fn seeded_mid_drag_failure_restores_sim_and_preserves_delivery() {
    let mut s = new_session();
    let hash_before = s.world_hash();
    s.seed_fail_admit_at(Some(2));
    let err = s
        .drag(
            Player(0),
            ViewId(0),
            [10.0, 10.0],
            [50.0, 50.0],
            4,
            [100, 100],
            1.0,
        )
        .expect_err("seeded mid-drag failure must refuse");
    assert_eq!(err.code(), "input_refused");
    assert_eq!(s.world_hash(), hash_before);

    // Stepping after rollback must still deliver outbound cues (Sim::restore preserved Delivery lifetime)
    // and must NOT have any dangling PointerPhase::Down from the failed drag.
    s.step(2).expect("step after rollback");
    let obs = s.observe(
        ObserveMask::FACTS.union(ObserveMask::EVENTS),
        &LookFilter::default(),
        ViewId(0),
    );
    let facts = obs.facts.expect("facts");
    assert!(facts.contains(&("downs".into(), FactValue::Int(0))));
    let events = obs.events.expect("events");
    assert_eq!(
        events.len(),
        2,
        "Delivery must remain live across Sim::restore rollback"
    );
}

#[test]
fn seeded_gesture_lease_conflict_retirement_and_reset_input() {
    let mut s = new_session();

    // Invalid gesture_id rejected cleanly.
    let bad = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"press","action":"right","gesture_id":""}"#,
    );
    assert!(bad.contains(r#""refused":"invalid_gesture_id""#), "{bad}");
    assert!(bad.contains(r#""phase":"validate""#), "{bad}");
    assert!(bad.contains(r#""may_have_applied":false"#), "{bad}");

    // Player 0 opens a gesture lease with press + pointer down.
    let r1 = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"press","action":"right","gesture_id":"g1"}"#,
    );
    assert!(r1.contains(r#""ok":true"#), "{r1}");
    let r2 = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"pointer","phase":"down","x":12,"y":24,"view_width":200,"view_height":100,"scale":2,"gesture_id":"g1"}"#,
    );
    assert!(r2.contains(r#""ok":true"#), "{r2}");
    assert_eq!(s.active_gesture(Player(0)), Some("g1"));

    // Competing gesture_id or unleased input on Player 0 is refused; Player 1 stays independent.
    let conflict = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"press","action":"jump","gesture_id":"g2"}"#,
    );
    assert!(
        conflict.contains(r#""refused":"gesture_owned""#),
        "{conflict}"
    );
    assert!(conflict.contains(r#""phase":"validate""#), "{conflict}");
    assert!(
        conflict.contains(r#""may_have_applied":false"#),
        "{conflict}"
    );

    let p1 = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"press","action":"jump","player":1,"gesture_id":"p1-g"}"#,
    );
    assert!(p1.contains(r#""ok":true"#), "{p1}");

    // reset_input on Player 0 cancels active pointer using recorded view geometry, releases actions,
    // retires g1, and leaves Player 1's lease intact.
    let reset = handle_json_line(&mut s, r#"{"op":"input","kind":"reset_input","player":0}"#);
    assert!(reset.contains(r#""canceled_pointers":1"#), "{reset}");
    assert!(reset.contains(r#""released_actions":1"#), "{reset}");
    assert!(reset.contains(r#""retired_gesture":"g1""#), "{reset}");
    assert_eq!(s.active_gesture(Player(0)), None);
    assert_eq!(s.active_gesture(Player(1)), Some("p1-g"));

    // Reusing retired g1 is refused.
    let reuse = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"press","action":"right","gesture_id":"g1"}"#,
    );
    assert!(reuse.contains(r#""refused":"gesture_retired""#), "{reuse}");
    assert!(reuse.contains(r#""may_have_applied":false"#), "{reuse}");

    // Same-tick press + release on a fresh lease settles and retires cleanly without wedging.
    let r3 = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"press","action":"right","gesture_id":"g3"}"#,
    );
    assert!(r3.contains(r#""ok":true"#), "{r3}");
    let r4 = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"release","action":"right","gesture_id":"g3"}"#,
    );
    assert!(r4.contains(r#""ok":true"#), "{r4}");
    assert_eq!(s.active_gesture(Player(0)), None);
    let reuse3 = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"tap","action":"right","gesture_id":"g3"}"#,
    );
    assert!(
        reuse3.contains(r#""refused":"gesture_retired""#),
        "{reuse3}"
    );

    // Step and verify the canceled pointer actually reached the simulation.
    s.step(1).expect("step");
    let obs = s.observe(ObserveMask::FACTS, &LookFilter::default(), ViewId(0));
    let facts = obs.facts.expect("facts");
    assert!(facts.contains(&("cancels".into(), FactValue::Int(1))));
}

#[test]
fn seeded_batch_partial_failure_and_inline_observe_honesty() {
    let mut s = new_session();

    // Malformed inline observe on `step` must fail in `parse` BEFORE advancing Sim.
    let bad_inline = handle_json_line(
        &mut s,
        r#"{"id":1,"op":"step","ticks":3,"observe":["not_a_channel"]}"#,
    );
    assert!(bad_inline.contains(r#""phase":"parse""#), "{bad_inline}");
    assert!(
        bad_inline.contains(r#""may_have_applied":false"#),
        "{bad_inline}"
    );
    assert_eq!(s.tick(), Tick(0));

    // Batch: step 0 pure read-only observe (FACTS), step 1 fails validation -> may_have_applied: false.
    let pure_batch = handle_json_line(
        &mut s,
        r#"{"id":2,"op":"batch","steps":[{"op":"observe","mask":["facts"]},{"op":"step","ticks":0}]}"#,
    );
    assert!(pure_batch.contains(r#""phase":"validate""#), "{pure_batch}");
    assert!(
        pure_batch.contains(r#""may_have_applied":false"#),
        "{pure_batch}"
    );
    assert!(pure_batch.contains(r#""failed_step":1"#), "{pure_batch}");

    // Batch: step 0 steps Sim, step 1 fails -> phase: execute, may_have_applied: true, failed_step: 1.
    let mutated_batch = handle_json_line(
        &mut s,
        r#"{"id":3,"op":"batch","steps":[{"op":"step","ticks":2},{"op":"restore","name":"missing"}]}"#,
    );
    assert!(
        mutated_batch.contains(r#""phase":"execute""#),
        "{mutated_batch}"
    );
    assert!(
        mutated_batch.contains(r#""may_have_applied":true"#),
        "{mutated_batch}"
    );
    assert!(
        mutated_batch.contains(r#""failed_step":1"#),
        "{mutated_batch}"
    );
    assert_eq!(s.tick(), Tick(2));

    // Batch: step 0 destructive observe (EVENTS drains ring), step 1 fails -> may_have_applied: true.
    let destructive_batch = handle_json_line(
        &mut s,
        r#"{"id":4,"op":"batch","steps":[{"op":"observe","mask":["events"]},{"op":"step","ticks":0}]}"#,
    );
    assert!(
        destructive_batch.contains(r#""phase":"execute""#),
        "{destructive_batch}"
    );
    assert!(
        destructive_batch.contains(r#""may_have_applied":true"#),
        "{destructive_batch}"
    );
}

#[test]
fn seeded_looks_actionability_matches_click_owner_and_rejects_nan() {
    let e_ok = Owner::Entity(Entity {
        index: 3,
        generation: 2,
    });
    let e_occ = Owner::Entity(Entity {
        index: 4,
        generation: 1,
    });
    let e_nan = Owner::Entity(Entity {
        index: 5,
        generation: 1,
    });
    let inst = Owner::Instance {
        scope: (1, 2),
        key: Rc::from(&[0xAB, 0xCD][..]),
    };
    let snap = LookSnapshot {
        view_size_px: [200, 100],
        view_scale: 1.0,
        seen: vec![
            // Multi-look owner: first look occluded, second look visible -> actionable!
            LookSummary {
                owner: e_ok.clone(),
                rect_px: [10.0, 10.0, 30.0, 30.0],
                depth: 0.0,
                overlay: false,
                visible_pixels: Some(0),
                visible_point_px: None,
                occluded_by: vec![(e_occ.clone(), 400)],
            },
            LookSummary {
                owner: e_ok.clone(),
                rect_px: [40.0, 20.0, 60.0, 40.0],
                depth: 0.0,
                overlay: false,
                visible_pixels: Some(120),
                visible_point_px: Some([50.0, 30.0]),
                occluded_by: vec![],
            },
            // Fully occluded owner.
            LookSummary {
                owner: e_occ.clone(),
                rect_px: [10.0, 10.0, 30.0, 30.0],
                depth: 1.0,
                overlay: false,
                visible_pixels: Some(0),
                visible_point_px: None,
                occluded_by: vec![(e_ok.clone(), 400)],
            },
            // NaN rect must never emit invalid JSON NaN and must report actionable: false.
            LookSummary {
                owner: e_nan.clone(),
                rect_px: [f32::NAN, 0.0, 20.0, 20.0],
                depth: 0.0,
                overlay: false,
                visible_pixels: None,
                visible_point_px: None,
                occluded_by: vec![],
            },
            // Instance owner.
            LookSummary {
                owner: inst.clone(),
                rect_px: [100.0, 10.0, 120.0, 30.0],
                depth: 0.0,
                overlay: false,
                visible_pixels: None,
                visible_point_px: None,
                occluded_by: vec![],
            },
        ],
        rejected: vec![],
    };

    let mut s = new_session().with_look_provider(Box::new(StubLookProvider { snapshot: snap }));
    let resp = handle_json_line(&mut s, r#"{"op":"observe","mask":["looks"]}"#);
    assert!(!resp.contains("NaN"), "JSON must never contain NaN: {resp}");
    assert!(
        resp.contains(
            r#"{"owner":"entity:3:2","entity":[3,2],"rect_px":[10.000,10.000,60.000,40.000],"actionable":true,"action_point_px":[50.000,30.000],"occlusion_checked":true,"occluded":false}"#
        ),
        "{resp}"
    );
    assert!(
        resp.contains(
            r#"{"owner":"entity:4:1","entity":[4,1],"rect_px":[10.000,10.000,30.000,30.000],"actionable":false,"action_point_px":null,"occlusion_checked":true,"occluded":true}"#
        ),
        "{resp}"
    );
    assert!(
        resp.contains(
            r#"{"owner":"entity:5:1","entity":[5,1],"rect_px":[0.000,0.000,0.000,0.000],"actionable":false,"action_point_px":null,"occlusion_checked":false,"occluded":false}"#
        ),
        "{resp}"
    );
    assert!(
        resp.contains(
            r#"{"owner":"instance:1:2:abcd","rect_px":[100.000,10.000,120.000,30.000],"actionable":true,"action_point_px":[110.000,20.000],"occlusion_checked":false,"occluded":false}"#
        ),
        "{resp}"
    );
    assert!(resp.contains(r#""owners_truncated":false"#), "{resp}");

    // Round-trip click_owner matches the same actionability verdict.
    let clicked = s
        .click_owner(Player(0), &e_ok, ViewId(0), 5)
        .expect("e_ok is actionable");
    assert_eq!(clicked, [50.0, 30.0]);
    let occ_err = s
        .click_owner(Player(0), &e_occ, ViewId(0), 1)
        .expect_err("e_occ is occluded");
    assert!(matches!(occ_err, PlaytestError::OwnerOccluded { .. }));
    let nan_err = s
        .click_owner(Player(0), &e_nan, ViewId(0), 1)
        .expect_err("e_nan has no valid action point");
    assert!(matches!(nan_err, PlaytestError::OwnerNotVisible(_)));

    s.run_until(&StopOn::Ticks(2), 5).unwrap();
    assert_eq!(s.reset_input(Player(0)).unwrap().canceled_pointers, 1);
    s.step(4).unwrap();
    let state = *s.sim().world().resource::<State>();
    assert_eq!((state.cancel_x, state.cancels, state.ups), (50 * 64, 1, 0));
    assert_replays(&s);
}

#[test]
fn seeded_timed_gesture_flick_detent_longpress_leases_and_rollback() {
    let mut s = new_session();

    // 1. Velocity-specified flick (`velocity_px_s` + `duration_ms` + `tick_hz`) succeeds and retires its gesture_id.
    let flick_ok = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"flick","from":[100,100],"velocity_px_s":[600,0],"duration_ms":100,"tick_hz":60,"gesture_id":"flick-1"}"#,
    );
    assert!(flick_ok.contains(r#""ok":true"#), "{flick_ok}");
    assert!(flick_ok.contains(r#""steps":6"#), "{flick_ok}");
    assert!(flick_ok.contains(r#""to":[160.000,100.000]"#), "{flick_ok}");
    let replay = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"flick","from":[100,100],"to":[200,100],"steps":4,"gesture_id":"flick-1"}"#,
    );
    assert!(
        replay.contains(r#""refused":"gesture_retired""#),
        "replaying retired flick gesture_id must fail: {replay}"
    );

    // 2. Validation-phase refusals return `may_have_applied: false` without mutating state.
    let bad_hz = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"flick","from":[0,0],"velocity_px_s":[100,0],"duration_ms":50,"tick_hz":0}"#,
    );
    assert!(bad_hz.contains(r#""phase":"validate""#), "{bad_hz}");
    assert!(bad_hz.contains(r#""may_have_applied":false"#), "{bad_hz}");

    // 3. `detent_drag` with `release: false` holds the pointer under `det-1`, rejects competing inputs,
    //    and cancels cleanly via `reset_input`.
    let hold_drag = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"detent_drag","from":[50,0],"to":[50,240],"steps":4,"hold_ticks":2,"release":false,"gesture_id":"det-1"}"#,
    );
    assert!(hold_drag.contains(r#""ok":true"#), "{hold_drag}");
    assert_eq!(s.active_gesture(Player(0)), Some("det-1"));
    let conflict = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"longpress","at":[10,10],"hold_ticks":10,"gesture_id":"other"}"#,
    );
    assert!(
        conflict.contains(r#""refused":"gesture_owned""#),
        "{conflict}"
    );
    let reset = handle_json_line(&mut s, r#"{"op":"input","kind":"reset_input"}"#);
    assert!(reset.contains(r#""ok":true"#), "{reset}");
    assert_eq!(s.active_gesture(Player(0)), None);

    // 4. `longpress` with `release: true` succeeds and steps cleanly.
    let lp = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"longpress","at":[80,80],"hold_ticks":6,"release":true,"gesture_id":"lp-1"}"#,
    );
    assert!(lp.contains(r#""ok":true"#), "{lp}");
    assert!(lp.contains(r#""at":[80.000,80.000]"#), "{lp}");

    // 5. W1 seeded failure: injected mid-enqueue failure rolls back `detent_drag` atomically via Sim::restore!
    let hash_before = s
        .observe(ObserveMask::STATE, &LookFilter::default(), ViewId(0))
        .world_hash;
    s.seed_fail_admit_at(Some(2));
    let failed = handle_json_line(
        &mut s,
        r#"{"op":"input","kind":"detent_drag","from":[0,0],"to":[100,100],"steps":4,"hold_ticks":1,"release":false,"gesture_id":"atomic-1"}"#,
    );
    assert!(failed.contains(r#""ok":false"#), "{failed}");
    assert_eq!(
        s.active_gesture(Player(0)),
        None,
        "failed multi-event enqueue must leave lease clean"
    );
    let hash_after = s
        .observe(ObserveMask::STATE, &LookFilter::default(), ViewId(0))
        .world_hash;
    assert_eq!(
        hash_before, hash_after,
        "Sim::restore must roll back atomically"
    );
}

const DRAG: &str = r#"{"op":"input","kind":"drag","from":[0,0],"to":[80,0],"steps":20}"#;

fn assert_replays(s: &PlaytestSession<TestGame, TestAdapter>) {
    let drive = s.export_drive_bytes().unwrap();
    let pins = exact_game_scenario::drive::<TestGame>(&drive).unwrap();
    assert_eq!(pins[0].world, s.world_hash());
    let capsule = s.export_capsule_bytes().unwrap();
    let report = s.replay_capsule_bytes(&capsule).unwrap();
    assert!(report.matched, "{:?}", report.detail);
    assert_eq!(report.final_hash, s.world_hash());
}

#[test]
fn seeded_reset_input_withdraws_the_rest_of_a_queued_gesture() {
    // Each gesture still has input queued when the reset arrives at tick 5.
    let gestures = [
        (
            r#""kind":"drag","from":[0,0],"to":[80,0],"steps":20"#,
            5,
            20,
        ),
        (
            r#""kind":"flick","from":[0,0],"to":[80,0],"steps":20"#,
            5,
            20,
        ),
        (
            r#""kind":"flick","from":[0,0],"to":[80,0],"steps":20,"release":false"#,
            5,
            20,
        ),
        (
            r#""kind":"detent_drag","from":[0,0],"to":[80,0],"steps":4,"hold_ticks":16"#,
            4,
            80,
        ),
        (
            r#""kind":"detent_drag","from":[0,0],"to":[80,0],"steps":20,"release":false"#,
            5,
            20,
        ),
        (r#""kind":"longpress","at":[80,0],"hold_ticks":20"#, 0, 80),
    ];
    for (gesture, moves, cancel_px) in gestures {
        let mut s = new_session();
        let queued = handle_json_line(&mut s, &format!(r#"{{"op":"input",{gesture}}}"#));
        assert!(queued.contains(r#""ok":true"#), "{queued}");
        s.step(5).unwrap();
        let observed = handle_json_line(&mut s, r#"{"op":"observe","mask":["state"]}"#);
        assert!(
            observed.contains(r#""active_pointers":[[0,0]]"#),
            "{gesture}: {observed}"
        );
        let reset = handle_json_line(&mut s, r#"{"op":"input","kind":"reset_input"}"#);
        assert!(
            reset.contains(r#""canceled_pointers":1"#),
            "{gesture}: {reset}"
        );
        // What is left of the old gesture must not move or release the next press.
        let press = r#"{"op":"input","kind":"pointer","phase":"down","x":40,"y":0}"#;
        let pressed = handle_json_line(&mut s, press);
        assert!(pressed.contains(r#""ok":true"#), "{pressed}");
        s.step(20).unwrap();
        assert_eq!(
            *s.sim().world().resource::<State>(),
            State {
                ticks: 25,
                downs: 2,
                moves,
                cancels: 1,
                cancel_x: cancel_px * 64,
                ..State::default()
            },
            "{gesture}"
        );
        assert_eq!(s.reset_input(Player(0)).unwrap().canceled_pointers, 1);
        s.step(1).unwrap();
        assert_eq!(s.sim().world().resource::<State>().cancel_x, 40 * 64);
        assert_replays(&s);
    }
}

#[test]
fn a_queued_drag_is_active_from_its_down_to_its_up() {
    let mut s = new_session();
    let active = |s: &mut PlaytestSession<TestGame, TestAdapter>| {
        s.observe(ObserveMask::STATE, &LookFilter::default(), ViewId(0))
            .active_pointers
    };
    handle_json_line(&mut s, DRAG);
    assert_eq!(active(&mut s), [(0, 0)]);
    s.step(19).unwrap();
    assert_eq!(active(&mut s), [(0, 0)]);
    s.step(1).unwrap();
    assert_eq!(active(&mut s), []);
}

#[test]
fn reset_input_drops_the_release_of_a_queued_tap() {
    let mut s = new_session();
    s.tap(Player(0), "right", 10).unwrap();
    s.step(5).unwrap();
    assert_eq!(s.reset_input(Player(0)).unwrap().released_actions, 1);
    let obs = s.observe(ObserveMask::STATE, &LookFilter::default(), ViewId(0));
    assert!(obs.held_actions.is_empty(), "{:?}", obs.held_actions);
    assert_eq!(s.reset_input(Player(0)).unwrap().released_actions, 0);
    s.press(Player(0), "right").unwrap();
    s.step(20).unwrap();
    assert_eq!(s.sim().world().resource::<State>().right_ticks, 25);
    assert_replays(&s);
}

#[test]
fn seeded_refused_reset_preserves_overlapping_gestures() {
    let mut s = new_session();
    s.tap(Player(0), "right", 20).unwrap();
    handle_json_line(&mut s, DRAG);
    s.step(5).unwrap();
    let drive = s.export_drive_bytes().unwrap();
    let pins = exact_game_scenario::drive::<TestGame>(&drive).unwrap();
    assert_eq!(pins[0].world, s.world_hash());

    // Refuse the action release after the pointer cancellation.
    s.seed_fail_admit_at(Some(1));
    assert!(matches!(
        s.reset_input(Player(0)),
        Err(PlaytestError::InputRefused(_))
    ));
    assert_eq!(s.export_drive_bytes().unwrap(), drive);
    let obs = s.observe(ObserveMask::STATE, &LookFilter::default(), ViewId(0));
    assert_eq!(obs.active_pointers, [(0, 0)]);
    assert_eq!(obs.held_actions, [(0, "right".to_string())]);

    s.step(15).unwrap();
    let reset = s.reset_input(Player(0)).unwrap();
    assert_eq!((reset.canceled_pointers, reset.released_actions), (0, 0));
    let last: Vec<_> = s
        .input_log
        .iter()
        .filter(|input| input.enqueue == Tick(20))
        .map(|input| &input.event.kind)
        .collect();
    assert!(matches!(
        last.as_slice(),
        [InputKind::Released(_), InputKind::Pointer(_)]
    ));
    s.step(1).unwrap();
    let state = *s.sim().world().resource::<State>();
    assert_eq!(
        (state.right_ticks, state.moves, state.ups, state.cancels),
        (20, 19, 1, 0)
    );
    assert_replays(&s);
}

#[test]
fn reset_input_leaves_other_players_and_checkpoints_their_queued_input() {
    let mut s = new_session();
    handle_json_line(&mut s, DRAG);
    s.tap(Player(1), "right", 20).unwrap();
    s.step(5).unwrap();
    let queued = s.later_input.clone();
    s.save_checkpoint("mid-drag").unwrap();

    s.reset_input(Player(0)).unwrap();
    let held = |s: &mut PlaytestSession<TestGame, TestAdapter>| {
        s.observe(ObserveMask::STATE, &LookFilter::default(), ViewId(0))
            .held_actions
    };
    s.step(10).unwrap();
    assert_eq!(held(&mut s), [(1, "right".to_string())]);
    s.step(10).unwrap();
    assert_eq!(held(&mut s), []);
    assert_replays(&s);

    s.restore_checkpoint("mid-drag").unwrap();
    assert!(Rc::ptr_eq(&queued, &s.later_input));
    s.step(1).unwrap();
    assert!(Rc::ptr_eq(&queued, &s.later_input));
    s.step(19).unwrap();
    let state = *s.sim().world().resource::<State>();
    assert_eq!((state.moves, state.ups, state.cancels), (19, 1, 0));
    let observed = s.observe(ObserveMask::STATE, &LookFilter::default(), ViewId(0));
    assert_eq!(observed.active_pointers, []);
    assert_replays(&s);
}

#[test]
fn a_run_with_a_reset_first_differs_at_the_reset() {
    let run = |reset: bool| {
        let mut s = new_session();
        handle_json_line(&mut s, DRAG);
        s.step(5).unwrap();
        if reset {
            s.reset_input(Player(0)).unwrap();
        }
        s.step(10).unwrap();
        s.export_capsule_bytes().unwrap()
    };
    let report = new_session()
        .compare_capsule_bytes(&run(false), &run(true))
        .unwrap();
    assert_eq!(report.first_divergence_tick, Some(5), "{:?}", report.detail);
}
