use super::*;
use crate::entries::{exact_images_clock_shown_field_edit_queued, exact_images_clock_shown_submit};
use exact_core_scene::{NativeEvent, Observation, Observed, Phase};

#[path = "navigation_tests.rs"]
mod navigation_tests;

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

#[derive(Clone, Copy, Debug)]
enum Input {
    Text,
    Marked,
    Key,
    Hover,
}
impl Input {
    fn edits_text(self) -> bool {
        matches!(self, Input::Text | Input::Marked)
    }

    fn event(self, target: Target) -> Event {
        let (kind, value) = match self {
            Self::Text => {
                return Event::Text {
                    node: target.node,
                    text: "new".into(),
                }
            }
            Self::Marked => (NativeEvent::MarkedInput, "new"),
            Self::Key => (NativeEvent::Key, "x\nKeyX\nfalse\nfalse"),
            Self::Hover => (NativeEvent::HoverEnter, ""),
        };
        Event::Native {
            target,
            kind,
            request: 0,
            value: value.into(),
        }
    }

    fn post(self, raw: *mut c_void, target: Target, shown: ShownIdentity) -> bool {
        let mut queued = false;
        let accepted = unsafe {
            match self.event(target) {
                Event::Text { text, .. } => {
                    exact_images_text(raw, &target, &shown, text.as_ptr(), text.len(), &mut queued)
                }
                Event::Native { kind, value, .. } => exact_images_native(
                    raw,
                    &target,
                    &shown,
                    kind as u32,
                    0,
                    value.as_ptr(),
                    value.len(),
                    &mut queued,
                ),
                _ => unreachable!(),
            }
        };
        accepted && queued
    }
}

fn test_session(plan: &[u8], configure: impl FnOnce(&mut CoreEngine)) -> ImageSession {
    ImageSession::build::<true>(7, || {
        let mut engine =
            exact_apple_session::core_engine(plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT)?;
        configure(&mut engine);
        Ok(engine)
    })
    .unwrap()
}

impl ImageSession {
    fn publish(&mut self) -> Box<Revision> {
        let raw = self.take(false);
        assert!(!raw.is_null());
        let rev = unsafe { Box::from_raw(raw.cast::<Revision>()) };
        let h = rev.header;
        assert_eq!(
            self.images.acknowledge(
                &mut self.base.engine().unwrap().engine,
                Acknowledgement::new(h.session, h.revision, h.generation),
            ),
            Verdict::Accepted
        );
        rev
    }

    fn test_target(&mut self, name: &str) -> Target {
        let Ok(Answered::Node(Some(node))) = self.base.engine().unwrap().sync(Question::Find {
            test_id: name.into(),
        }) else {
            panic!("missing {name}");
        };
        let shown = self.images.producer.snapshot();
        Target::new(
            shown.header.revision,
            node,
            shown.item(node).unwrap().node.generation,
        )
    }
}

fn order(input: Input, rows: usize, overtakes: bool) -> Result<(), String> {
    let plan = contract::compile(&format!(
        r#"component App
  state visible = true
  state draft = "old"
  state changes = 0
  action remove
    visible = false
  action edit(value: string)
    draft = value
    changes = changes + 1
  action hearKey(value: string)
    changes = changes + 1
  action hearHover(entered: bool)
    changes = changes + 1
  view
    column
      image "symbol:star"
      button "Remove" press=remove testId="remove"
      if visible
        input value=draft input=edit keydown=hearKey hover=hearHover testId="owner" aria-label="owner"
      for row in range({rows}) key=row
        text `${{row}}`
"#,
    ))
    .unwrap()
    .encode();
    let mut session = test_session(&plan, |engine| {
        engine.install_field_policy();
        engine.install_key_receiver();
        engine.install_hover_receiver();
    });
    let revision = session.publish();
    assert!(revision.nodes.len() >= rows);
    let h = revision.header;
    let shown = unsafe { *Box::from_raw(capture(&mut session)) };
    let remove = session.test_target("remove");
    let owner = session.test_target("owner");
    let raw = (&mut session as *mut ImageSession).cast();
    let mut queued = false;
    if matches!(input, Input::Key) {
        let Event::Native {
            target,
            kind,
            request,
            ..
        } = input.event(owner)
        else {
            unreachable!("the key fixture constructs a typed key");
        };
        let oversized = vec![b'x'; MAX_NATIVE_KEY_BYTES + 1];
        assert!(!unsafe {
            exact_images_native(
                raw,
                &target,
                &shown,
                kind as u32,
                request,
                oversized.as_ptr(),
                oversized.len(),
                &mut queued,
            )
        });
        assert!(!queued && session.pending.is_empty());
    }
    let value = b"foreign".to_vec();
    let mut record = Observation::new(
        h.session + 1,
        owner.revision,
        h.generation,
        owner.node,
        owner.generation,
        1,
        Observed::Value as u32,
        Phase::Completed as u32,
    );
    record.value_count = value.len() as u32;
    assert_eq!(
        session
            .base
            .engine()
            .unwrap()
            .post(Event::Observed { record, value }),
        Verdict::Queued
    );
    assert!(unsafe { exact_images_press(raw, &remove, &shown, &mut queued) } && queued);
    let edit_queued =
        || unsafe { exact_images_clock_shown_field_edit_queued(raw, owner.node, owner.generation) };
    assert!(
        !edit_queued(),
        "a parked observation belongs to another session"
    );
    assert_eq!(session.run_next::<0>().unwrap().0, Verdict::WrongSession);
    let before = session.base.engine().unwrap().engine.next_turn_index();
    assert!(input.post(raw, owner, shown));
    assert_eq!(edit_queued(), input.edits_text());
    assert!(!unsafe {
        exact_images_clock_shown_field_edit_queued(raw, owner.node, owner.generation + 1)
    });
    if overtakes {
        // The broken bridge lets the second post reach dispatch before the queued press.
        session.pending.swap(0, 1);
    }
    let started = std::time::Instant::now();
    assert!(unsafe { exact_images_run(raw) });
    assert_eq!(input.edits_text(), edit_queued());
    assert!(unsafe { exact_images_run(raw) });
    assert_eq!(overtakes && input.edits_text(), edit_queued());
    let revision = session.take(false).cast::<Revision>();
    assert!(!revision.is_null());
    drop(unsafe { Box::from_raw(revision) });
    assert!(!edit_queued());
    let engine = &session.base.engine().unwrap().engine;
    let turns = engine.next_turn_index() - before;
    let changes = engine.state(&["changes".into()]).unwrap();
    eprintln!("{input:?} with {rows} retained rows, overtakes={overtakes}: {turns} turns, state={changes:?}, {:?}", started.elapsed());
    if turns != 1 || changes != ["0"] {
        return Err(format!("{input:?} ran a turn before its owner retired"));
    }
    assert!(matches!(
        engine.latest_turn().unwrap().cause, Cause::Event(Event::Press { node }) if node == remove.node
    ));
    assert!(session.pending.is_empty());
    Ok(())
}

#[test]
fn an_image_press_retires_the_later_edit_key_and_hover_before_they_run() {
    for rows in [8, 64] {
        for input in [Input::Text, Input::Marked, Input::Key, Input::Hover] {
            order(input, rows, false).unwrap();
            assert_eq!(
                order(input, rows, true),
                Err(format!("{input:?} ran a turn before its owner retired"))
            );
        }
    }
}

#[test]
fn image_callbacks_must_match_the_published_target() {
    let plan = contract::compile(
        r#"component App:
  state count = 0
  action accept:
    count = count + 1
  view:
    column:
      image "symbol:star"
      button "Confirm" press=accept testId="button"
      probe-view submit=accept testId="probe" width=80 height=40
"#,
    )
    .unwrap()
    .encode();
    let mut session = test_session(&plan, |_| {});
    session.publish();
    let shown = unsafe { *Box::from_raw(capture(&mut session)) };
    let button = session.test_target("button");
    let probe = session.test_target("probe");
    let engine = &mut session.base.engine().unwrap().engine;
    let press = Event::Press { node: button.node };
    let submit = Event::Native {
        target: probe,
        kind: NativeEvent::Submit,
        request: 0,
        value: String::new(),
    };
    for (event, target, other) in [(press, button, probe), (submit, probe, button)] {
        assert_eq!(
            session
                .images
                .dispatch_shown(engine, shown, other, event.clone(), false),
            Verdict::Dropped
        );
        assert_eq!(
            session
                .images
                .dispatch_shown(engine, shown, target, event, false),
            Verdict::Accepted
        );
    }
    assert_eq!(engine.state(&["count".into()]).unwrap(), ["2"]);
}

#[test]
fn image_submit_reports_a_missing_receiver_at_post() {
    for installed in [false, true] {
        let plan = contract::compile(
            r#"component App
  state count = 0
  action submit
    count = count + 1
  view
    column
      image "symbol:star"
      input submit=submit testId="owner" aria-label="Editor"
      text `${count}`
"#,
        )
        .unwrap()
        .encode();
        let mut session = test_session(&plan, |engine| {
            engine.install_field_policy();
            if installed {
                engine.install_field_submit();
            }
        });
        session.publish();
        let shown = unsafe { *Box::from_raw(capture(&mut session)) };
        let target = session.test_target("owner");
        let before = session.base.engine().unwrap().engine.next_turn_index();
        let snapshot = session.images.producer.snapshot();
        assert_eq!(snapshot.field_accepts_submit(target.node), installed);
        let raw = (&mut session as *mut ImageSession).cast();
        let mut queued = true;
        let accepted =
            unsafe { exact_images_clock_shown_submit(raw, &target, &shown, &mut queued) };
        assert_eq!(
            (accepted, queued),
            (installed, installed),
            "image Submit without its receiver must refuse at post"
        );
        assert_eq!(session.pending.len(), usize::from(installed));
        assert_eq!(
            session.base.engine().unwrap().engine.next_turn_index(),
            before
        );
        if installed {
            assert!(unsafe { exact_images_run(raw) });
        } else {
            let error = String::from_utf8_lossy(session.base.error_output());
            assert!(error.contains("AppRefused"), "{error}");
        }
        let engine = session.base.engine().unwrap();
        assert_eq!(
            engine.engine.next_turn_index(),
            before + u64::from(installed)
        );
        assert_eq!(
            engine.engine.state(&["count".into()]).unwrap(),
            [if installed { "1" } else { "0" }]
        );
    }
}

#[test]
fn ordinary_change_draft_survives_an_unrelated_image_publication_in_the_record() {
    let plan = contract::compile(
        r#"component App
  state draft = "old"
  state count = 0
  action finish(value: string)
    draft = value
  action tick
    count = count + 1
  view
    column
      image "symbol:star"
      input value=draft change=finish testId="owner" aria-label="Owner"
      button "Tick" press=tick testId="tick"
      text `${count}`
"#,
    )
    .unwrap()
    .encode();
    let mut session = test_session(&plan, |engine| {
        engine.install_field_policy();
    });
    session.publish();
    let shown = unsafe { *Box::from_raw(capture(&mut session)) };
    let owner = session.test_target("owner");
    let tick = session.test_target("tick");
    let raw = (&mut session as *mut ImageSession).cast();
    let mut queued = false;
    assert!(unsafe { exact_images_press(raw, &tick, &shown, &mut queued) } && queued);
    assert!(unsafe { exact_images_run(raw) });
    assert!(session.publish().header.revision > owner.revision);
    assert_eq!(
        session
            .images
            .producer
            .snapshot()
            .item(owner.node)
            .unwrap()
            .node
            .generation,
        owner.generation
    );
    assert!(Input::Text.post(raw, owner, shown));
    assert!(unsafe { exact_images_run(raw) });
    let engine = &session.base.engine().unwrap().engine;
    assert_eq!(
        engine.state(&["draft".into(), "count".into()]).unwrap(),
        ["\"new\"", "1"]
    );
    let turn = &engine.turns(2)[0];
    assert_eq!(
        (&turn.cause, turn.writes[0].value.as_str()),
        (&Cause::Event(Input::Text.event(owner)), "\"new\""),
        "an unrelated image publication must keep the ordinary cause and write public"
    );
    assert!(session.field_edit_queued(owner));
    assert!(!session.field_edit_queued(Target::new(
        owner.revision,
        owner.node,
        owner.generation + 1
    )));
    session.publish();
    assert!(!session.field_edit_queued(owner));
}

#[test]
fn image_field_capture_stays_secure_when_an_earlier_turn_reveals_the_field() {
    let plan = contract::compile(
        r#"component App
  state revealed = false
  state draft = "old"
  action reveal
    revealed = true
  action store(value: string)
    draft = value
  view
    column
      image "symbol:star"
      button "Reveal" press=reveal testId="reveal"
      input type=(revealed ? "text" : "password") value=draft input=store keydown=store testId="owner" aria-label="Owner"
"#,
    )
    .unwrap()
    .encode();
    for (input, visible) in [(Input::Text, "new"), (Input::Key, "x")] {
        for forget in [false, true] {
            let mut session = test_session(&plan, |engine| {
                engine.install_field_policy();
                engine.install_key_receiver();
            });
            session.publish();
            let shown = unsafe { *Box::from_raw(capture(&mut session)) };
            let reveal = session.test_target("reveal");
            let owner = session.test_target("owner");
            let raw = (&mut session as *mut ImageSession).cast();
            let mut queued = false;
            assert!(unsafe { exact_images_press(raw, &reveal, &shown, &mut queued) } && queued);
            assert!(input.post(raw, owner, shown));
            if forget {
                let Some(Pending::Shown(_, _, _, secure)) = session.pending.back_mut() else {
                    panic!("the fixture requires a secure captured edit");
                };
                assert!(*secure);
                *secure = false;
            }
            assert!(unsafe { exact_images_run(raw) });
            assert!(unsafe { exact_images_run(raw) });
            let engine = &session.base.engine().unwrap().engine;
            let turn = &engine.turns(2)[0];
            let plain = format!("\"{visible}\"");
            assert_eq!(engine.state(&["draft".into()]).unwrap(), [plain.clone()]);
            let expected = if forget {
                plain.as_str()
            } else {
                "\"•••\""
            };
            assert_eq!(turn.writes[0].value, expected, "{input:?}, seed={forget}");
        }
    }
}

#[test]
#[ignore = "apple/images/src/lib.rs owns shown input dispatch order"]
fn a_shown_press_reads_the_already_due_timer() {
    use std::{cell::Cell, rc::Rc};

    let plan = contract::compile(
        r#"component App
  state count = 0
  state copied = -1
  action tick
    count = 1
  action press
    copied = count
  task alarm mount
    after(5, tick)
  view
    column
      image "symbol:star"
      button "Capture" testId="press" press=press
      text `${copied}`
"#,
    )
    .unwrap()
    .encode();
    let mut session = test_session(&plan, |_| {});
    session.publish();
    let shown = unsafe { *Box::from_raw(capture(&mut session)) };
    session.base.keep_turns();
    let target = session.test_target("press");
    let engine = session.base.engine().unwrap();
    let time = Rc::new(Cell::new(0.));
    let read = time.clone();
    assert_eq!(
        engine.engine.live_clock(Box::new(move || read.get())),
        Verdict::Accepted
    );
    let arm = engine.engine.armed_deadline().unwrap();
    assert_eq!(arm.time.at_ms, 5.);
    let before = engine.turns(0).len() as u64;
    let raw = (&mut session as *mut ImageSession).cast();
    let mut queued = false;
    time.set(6.);
    assert!(unsafe { exact_images_press(raw, &target, &shown, &mut queued) } && queued);
    time.set(10.);
    assert_eq!(session.run_next::<0>().unwrap().0, Verdict::Accepted);
    let engine = session.base.engine().unwrap();
    if let Some(arm) = engine.engine.armed_deadline() {
        assert_eq!(engine.engine.post_deadline(arm, 10.), Verdict::Queued);
        assert_eq!(session.run_next::<0>().unwrap().0, Verdict::Accepted);
    }
    let engine = session.base.engine().unwrap();
    let turns = engine.turns(before);
    let order: Vec<_> = turns
        .iter()
        .map(|turn| matches!(turn.cause, Cause::ClockFired(_)))
        .collect();
    let copied = engine.engine.state(&["copied".into()]).unwrap();
    assert_eq!((order, copied), (vec![true, false], vec!["1".into()]));
}

#[test]
fn unchanged_images_still_deliver_dialog_commands_once() {
    use exact_engine_api::DialogAction::{Close, ShowModal};

    let plan = contract::compile(
        r#"component App
  action open
    showModal("details")
  action dismiss
    close("details")
  view
    column
      image "symbol:star"
      button "Details" press=open testId="open"
      dialog id="details" testId="dialog"
        button "Done" press=dismiss testId="dismiss"
"#,
    )
    .unwrap()
    .encode();
    let mut session = test_session(&plan, |engine| {
        assert!(engine.select_dialog_commands().unwrap());
    });
    let mut base = session.publish().header.revision;
    for (button, action) in [("open", ShowModal), ("dismiss", Close)] {
        let dialog = session.test_target("dialog").node;
        let node = session.test_target(button).node;
        let engine = &mut session.base.engine().unwrap().engine;
        let images = &mut session.images;
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let effect = images.take(engine).unwrap().expect("dialog publication");
        let h = effect.header;
        assert_eq!(h.base, base);
        base = h.revision;
        assert!(effect.nodes.is_empty());
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        let commands = images.acknowledge_dialogs(engine, ack).unwrap();
        assert_eq!(commands.len(), 1);
        assert_eq!((commands[0].action, commands[0].target), (action, dialog));
        assert!(images.take(engine).unwrap().is_none());
        if action == ShowModal {
            images.set_presented_dialogs(engine, &[dialog]);
        }
    }
}

#[test]
fn viewport_sample_runs_the_earlier_image_press_exactly_once() {
    let plan = contract::compile(
        r#"type Window = {
  safeAreaTop: number,
}
component App:
  resource viewport = exactViewport() as shape Window
  state taps = 0
  action tap:
    taps = taps + 1
  view:
    main viewport-fit="cover":
      if viewport.safeAreaTop < 100:
        button "Tap" testId="tap" press=tap
      text `${taps}`
      image "symbol:sf/star.fill" width=1 height=1
"#,
    )
    .unwrap()
    .encode();
    for path in ["insets", "placed", "native", "equal", "bypass"] {
        let mut session = test_session(&plan, |_| {});
        session.publish();
        let shown = unsafe { *Box::from_raw(capture(&mut session)) };
        let target = session.test_target("tap");
        let raw = (&mut session as *mut ImageSession).cast();
        let mut queued = false;
        assert!(unsafe { exact_images_press(raw, &target, &shown, &mut queued) } && queued);
        let mut sample = ViewportSample::default();
        sample.safe_area.top = 162.;
        let result = unsafe {
            match path {
                "insets" | "equal" => {
                    if path == "equal" {
                        sample.safe_area.top = 0.;
                    }
                    exact_session_resize_with_insets(
                        raw,
                        sample.width,
                        sample.height,
                        sample.font,
                        sample.safe_area,
                    )
                }
                "placed" => exact_session_resize_placed(raw, &sample, 0.),
                "native" => {
                    exact_session_resize_native(raw, &sample, 0., ptr::null(), 0, ptr::null())
                }
                // Bypassing the publisher lets the sample retire the target first.
                _ => session.base.report_layout(None, |engine| {
                    engine.resize_with_insets(sample.viewport(), sample.safe_area)
                }),
            }
        };
        assert_eq!(result, 1, "{path}");
        session.publish();
        let (verdict, recorded) = session.run_next::<0>().unwrap();
        let engine = &mut session.base.engine().unwrap().engine;
        let taps = engine.state(&["taps".into()]).unwrap();
        if path == "bypass" {
            assert_eq!(taps, ["0"]);
        } else {
            assert_eq!(taps, ["1"], "{path}");
            assert_eq!((verdict, recorded), (Verdict::Idle, false), "{path}");
        }
    }
}

#[test]
fn a_queued_image_press_reads_the_presented_controller_inset() {
    let plan = contract::compile(
        r#"type Insets = { top: number, right: number, bottom: number, left: number }
type Observed = { safeArea: Insets? }
type Box = { observations: Observed? }
fn inset(b: Box) -> number = match b.observations { case some(o) => match o.safeArea { case some(i) => i.top, case none => -1 }, case none => -2 }
routes nav
  home "/"
component App
  resource page = exactGeometry("page") as shape Box
  state observed = -3
  action save
    observed = inset(page)
  view
    main viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` id="page" position="absolute" inset=0 testId="owner"
          button "Save" testId="save" press=save
          text `${observed} / ${inset(page)}` testId="reading"
          image "symbol:sf/star.fill" width=1 height=1
"#,
    )
    .unwrap()
    .encode();
    for path in ["owner", "keyboard", "controller", "invalid", "bypass"] {
        let mut s = test_session(&plan, |_| {});
        s.publish();
        let target = s.test_target("owner");
        let id = ContentOwnerId {
            node: target.node,
            generation: target.generation,
        };
        let mut sample = OwnerSample {
            width: 360.,
            height: 700.,
            cover: 1,
            ..Default::default()
        };
        sample.safe_area.top = 24.;
        assert_eq!(
            s.base
                .report_layout(Some(id), |engine| engine.update_owner(id, Some(sample))),
            1
        );
        s.publish();
        let shown = unsafe { *Box::from_raw(capture(&mut s)) };
        let button = s.test_target("save");
        let raw = (&mut s as *mut ImageSession).cast();
        let mut queued = false;
        assert!(unsafe { exact_images_press(raw, &button, &shown, &mut queued) } && queued);
        sample.safe_area.top = 88.;
        if path == "invalid" {
            sample.width = 0.;
            assert_eq!(unsafe { exact_session_update_owner(raw, id, &sample) }, -1);
            assert!(String::from_utf8_lossy(s.base.error_output()).contains("AppRefused"));
            continue;
        }
        let result = unsafe {
            match path {
                "owner" => exact_session_update_owner(raw, id, &sample),
                "keyboard" => exact_session_update_owner_with_keyboard(raw, id, &sample, 0.),
                "controller" => exact_session_update_controller(
                    raw,
                    id,
                    &sample,
                    ControllerMargins::default(),
                    ptr::null(),
                ),
                _ => s
                    .base
                    .report_layout(Some(id), |engine| engine.update_owner(id, Some(sample))),
            }
        };
        assert_eq!(result, 1, "{path}");
        s.publish();
        let (verdict, _) = s.run_next::<0>().unwrap();
        let observed = s
            .base
            .engine()
            .unwrap()
            .engine
            .state(&["observed".into()])
            .unwrap();
        let label = s.test_target("reading");
        let displayed = &s
            .images
            .producer
            .snapshot()
            .row::<scene::Text>(label.node)
            .unwrap()
            .1;
        if path == "bypass" {
            assert_eq!(observed, ["88"]);
            assert_eq!(displayed, "-3 / 88");
        } else {
            assert_eq!(observed, ["24"], "{path}");
            assert_eq!(displayed, "24 / 88", "{path}");
            assert_eq!(verdict, Verdict::Idle);
        }
    }
}

#[test]
fn queued_dismissal_retires_the_sheet_before_its_controller_report() {
    let plan = contract::compile(
        r#"
routes nav
  home "/"
    edit "/edit" modal detents="large"
component App
  action open
    nav = push(nav, "/edit")
  action close
    nav = back(nav)
  view
    main viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            button "Open" press=open testId="open"
            image "symbol:sf/star.fill" width=1 height=1
        else
          column navigationKey=`${e.id}` position="absolute" inset=0 testId="sheet"
            button "Close" press=close testId="close"
"#,
    )
    .unwrap()
    .encode();
    let mut s = test_session(&plan, |_| {});
    let raw = (&mut s as *mut ImageSession).cast();
    let press = |s: &mut ImageSession, name: &str| {
        let shown = unsafe { *Box::from_raw(capture(s)) };
        let target = s.test_target(name);
        let mut queued = false;
        assert!(unsafe { exact_images_press(raw, &target, &shown, &mut queued) } && queued);
    };
    s.publish();
    press(&mut s, "open");
    assert_eq!(s.run_next::<0>().unwrap().0, Verdict::Accepted);
    s.publish();
    let sheet = s.test_target("sheet");
    let id = ContentOwnerId {
        node: sheet.node,
        generation: sheet.generation,
    };
    press(&mut s, "close");
    let sample = OwnerSample {
        width: 380.,
        height: 620.,
        ..Default::default()
    };
    let result = unsafe {
        exact_session_update_controller(raw, id, &sample, ControllerMargins::default(), ptr::null())
    };
    assert_eq!(
        result,
        1,
        "{}",
        String::from_utf8_lossy(s.base.error_output())
    );
    s.publish();
    assert_eq!(s.base.engine().unwrap().url(), "/");
}
