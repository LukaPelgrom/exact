use super::*;
use exact_engine_api::{Answered, DrawSession, Event, Platform, Question, ShownInputs};
use exact_scene::{Metrics, Snapshot, Target};

struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 20.,
            height: size,
            baseline: size,
        }
    }
}

#[test]
fn canvas_runs_queued_text_before_return_and_keeps_press_input() {
    for drawn in [false, true] {
        assert_eq!(
            canvas_text_then_return(false, drawn),
            (true, "B:101".into(), 4)
        );
    }
}

#[test]
fn canvas_return_survives_a_taken_text_publication() {
    for drawn in [false, true] {
        assert_eq!(
            canvas_text_then_return(true, drawn),
            (true, "B:101".into(), 4)
        );
    }
}

fn acknowledged_canvas() -> (Session, Snapshot, u64) {
    let plan = contract::compile(
        r#"component App
  state value = "A"
  state taps = 0
  action edit(text: string)
    value = text
  action key(name: string)
    taps = taps + 10
  action press
    taps = taps + 1
  action submit
    taps = taps + (value == "B" ? 100 : 0)
  view
    column
      canvas surface=tile width=40 height=40
      canvas surface=other width=40 height=40
      input input=edit keydown=key submit=submit value=value testId="field" aria-label="Editor"
      button "Tap" press=press testId="button"
      text `${value}:${taps}` testId="read"
"#,
    )
    .unwrap()
    .encode();
    let core = crate::core_engine(
        &plan,
        7,
        Box::new(Fixed),
        Viewport {
            width: 390.,
            height: 700.,
            font: 17.,
        },
    )
    .unwrap();
    let mut engine =
        CoreDrawing::new(core, DrawSession::new(7).advance(), &["tile", "other"], 1.).unwrap();
    engine.install_field_policy();
    engine.install_field_submit();
    engine.install_key_receiver();
    let mut session = Session::prepared::<true>(engine).unwrap();
    let engine = session.engine().unwrap();
    let publication = engine.engine.take_canvas_revision().unwrap().unwrap();
    let mut snapshot = Snapshot::default();
    snapshot.apply(&publication.scene).unwrap();
    assert_eq!(
        engine
            .engine
            .acknowledge_canvas(&publication.acknowledgement),
        Verdict::Accepted
    );
    (session, snapshot, publication.scene.header.revision)
}

fn target(engine: &mut Interim, snapshot: &Snapshot, id: &str) -> Target {
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find { test_id: id.into() }) else {
        panic!("missing {id}");
    };
    Target::new(
        snapshot.header.revision,
        node,
        snapshot.item(node).unwrap().node.generation,
    )
}

#[test]
fn canvas_posts_read_the_payload_before_writing_an_overlapping_flag() {
    use exact_scene::NativeEvent;
    use shown_native::*;

    let (mut session, snapshot, _) = acknowledged_canvas();
    let engine = &mut session.engine().unwrap().engine;
    let field = target(engine, &snapshot, "field");
    let shown = engine.shown_identity();
    let raw = (&raw mut session).cast();
    let mut queued = true;
    let flag = &raw mut queued;
    let value = flag.cast::<u8>();
    let kind = NativeEvent::Key;
    // SAFETY: The session is exclusive and each post copies the bool byte before borrowing the flag.
    unsafe {
        assert!(exact_canvas_post_text(raw, &field, &shown, value, 1, flag) && queued);
        assert!(
            exact_canvas_post_text_with_capture(raw, &field, &shown, value, 1, false, flag)
                && queued
        );
        assert!(
            exact_canvas_post_native(raw, &field, &shown, kind as u32, 0, value, 1, flag) && queued
        );
    }
    let text = Event::Text {
        node: field.node,
        text: "\x01".into(),
    };
    let key = Event::Native {
        target: field,
        kind,
        request: 0,
        value: "\x01".into(),
    };
    let expected = [text.clone(), text, key].map(|event| Event::Shown {
        revision: field.revision,
        generation: field.generation,
        input: Box::new(event),
    });
    assert_eq!(
        session.engine().unwrap().engine.take_posted_events(),
        expected
    );
}

fn canvas_text_then_return(take_between_runs: bool, drawn: bool) -> (bool, String, u64) {
    let (mut session, mut snapshot, original) = acknowledged_canvas();
    let engine = session.engine().unwrap();
    // A drawing-only frame advances the displayed revision without a core turn.
    if drawn {
        let canvas = &mut engine.engine;
        let draws = canvas.take_draws().unwrap();
        assert_eq!(draws.len(), 2);
        for draw in draws {
            let list = exact_engine_api::DrawList {
                lists: Vec::new(),
                wants_frame: false,
            };
            assert_eq!(
                canvas.deliver(&draw.capability, Reply::Drawn(Ok(list))),
                Verdict::Accepted
            );
            let frame = canvas.take_canvas_revision().unwrap().unwrap();
            assert!(canvas.drawing_only());
            snapshot.apply(&frame.scene).unwrap();
            assert_eq!(
                canvas.acknowledge_canvas(&frame.acknowledgement),
                Verdict::Accepted
            );
        }
    }
    let h = snapshot.header;
    let first = engine.engine.next_turn_index();
    let field = target(&mut engine.engine, &snapshot, "field");
    assert!(snapshot.field_accepts_submit(field.node));
    let button = target(&mut engine.engine, &snapshot, "button");
    let read = target(&mut engine.engine, &snapshot, "read").node;
    if drawn {
        let canvas = &mut engine.engine;
        let shown = canvas.shown_identity();
        for (outer, target_revision, generation) in [
            (h.revision, original, field.generation),
            (original, original, field.generation),
            (h.revision, h.revision, field.generation + 1),
        ] {
            let target = Target::new(target_revision, field.node, generation);
            assert_eq!(
                canvas.post_shown(shown, outer, generation, Event::Submit { target }),
                Verdict::Queued
            );
            assert_eq!(canvas.run(), Verdict::Dropped);
        }
    }
    let raw = (&mut session as *mut Session).cast::<c_void>();
    let returned;
    unsafe {
        let shown = shown_native::exact_canvas_shown_identity(raw);
        assert!(!shown.is_null());
        assert!(!crate::exact_session_text(raw, &field, b"B".as_ptr(), 1));
        assert!(!crate::exact_session_press(raw, &button));
        let mut queued = false;
        let text =
            shown_native::exact_canvas_post_text(raw, &field, shown, b"B".as_ptr(), 1, &mut queued);
        assert!(queued);
        assert!(shown_native::exact_canvas_post_submit(
            raw,
            &field,
            shown,
            &mut queued
        ));
        assert!(queued);
        assert!(exact_canvas_field_edit_queued(
            raw,
            field.node,
            field.generation
        ));
        let mut ran = false;
        let text_ran = shown_native::exact_canvas_run_native(raw, &mut ran);
        assert!(ran);
        assert!(!exact_canvas_field_edit_queued(
            raw,
            field.node,
            field.generation
        ));
        if !take_between_runs {
            assert!(shown_native::exact_canvas_run_native(raw, &mut ran) && ran);
        }
        let engine = &mut session.engine().unwrap().engine;
        let text_publication = engine.take_canvas_revision().unwrap().unwrap();
        snapshot.apply(&text_publication.scene).unwrap();
        assert_eq!(
            snapshot.row::<exact_scene::Text>(field.node).unwrap().1,
            "B"
        );
        assert!(!exact_canvas_field_edit_queued(
            raw,
            field.node,
            field.generation
        ));
        assert_eq!(
            session
                .engine()
                .unwrap()
                .engine
                .acknowledge_canvas(&text_publication.acknowledgement),
            Verdict::Accepted
        );
        if take_between_runs {
            assert!(shown_native::exact_canvas_run_native(raw, &mut ran));
        }
        returned = ran;
        let button = Target::new(snapshot.header.revision, button.node, button.generation);
        let press = shown_native::exact_canvas_post_press(raw, &button, shown, &mut queued);
        assert!(queued);
        let press_ran = shown_native::exact_canvas_run_native(raw, &mut ran);
        assert!(ran);
        shown_native::exact_canvas_shown_identity_release(shown);
        assert_eq!([text, text_ran, press, press_ran], [true; 4]);
    }
    let engine = session.engine().unwrap();
    let Ok(Answered::Texts(text)) = engine.sync(Question::Text { node: read }) else {
        panic!("the Canvas result must be readable");
    };
    assert_eq!(text.len(), 1);
    assert_eq!(engine.engine.turns(0).len(), 1);
    (
        returned,
        text.into_iter().next().unwrap(),
        engine.engine.next_turn_index() - first + 1,
    )
}
