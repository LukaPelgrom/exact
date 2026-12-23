use super::*;

const EDITOR: &str = r#"component App:
  state draft = "B🌊c"
  state report = ""
  action edit(v: string):
    draft = v
  action moved(e: InputEvent):
    report = `${e.value} ${e.selectionStart} ${e.selectionEnd} ${e.selectionDirection}`
  action mark(label: string):
    report = label
  view:
    column:
      textarea aria-label="Notes" value=draft input=edit selectionchange=moved
      textarea aria-label="Other" value=draft input=edit
      text report
      textarea aria-label="Summary" value=draft input=edit selectionchange=mark("moved")
"#;

fn open(source: &str) -> Result<exact_core_engine::CoreEngine, String> {
    let plan = contract::compile(source).unwrap();
    let mut inputs = host(VIEWPORT);
    inputs.column = if cfg!(exact_host_appkit) {
        exact_core_plan::StyleColumn::Mac
    } else {
        exact_core_plan::StyleColumn::Ios
    };
    let mut links = exact_core_link::dynamic(inputs.column);
    // The metric column alone does not select UIKit on an Android host.
    if !cfg!(exact_host_appkit) {
        links.native = Some(&exact_core_plan::native_tables::NativeTables::UIKIT_TEST);
    }
    let mut engine = exact_core_engine::CoreEngine::selected(&plan, 1, inputs, links)?;
    engine.open("/").unwrap();
    Ok(engine)
}

#[test]
fn android_does_not_admit_apple_selection_handlers() {
    use exact_core_plan::{AdmissionHost, StyleColumn};

    let plan = contract::compile(EDITOR).unwrap();
    for column in [StyleColumn::Web, StyleColumn::Ios] {
        let report = exact_core_link::dynamic(column)
            .admit_on(AdmissionHost::AndroidCanvas, &plan, |_, _| {})
            .unwrap();
        assert_eq!(
            report.missing.get("handlers.event.selectionchange"),
            Some(&2)
        );
    }
}

fn show(engine: &mut impl Engine, scene: &mut Snapshot) {
    let ack = received(engine, scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
}

fn select(
    engine: &mut impl Engine,
    target: exact_scene::Target,
    revision: u64,
    start: u32,
    end: u32,
) -> Verdict {
    let event = Event::Native {
        target,
        kind: exact_scene::NativeEvent::SelectionChange,
        request: revision,
        value: format!("{start} {end} none change\nB🌊c"),
    };
    assert_eq!(engine.post(event), Verdict::Queued);
    engine.run()
}

#[test]
fn field_selection_reports_source_offsets_only_to_its_editor() {
    check_selection(EDITOR);
    check_selection(&EDITOR.replace("textarea", "input"));
}

fn check_selection(source: &str) {
    let mut engine = open(source).unwrap();
    let mut scene = Snapshot::default();
    show(&mut engine, &mut scene);
    let kids = &scene.item(scene.tables().roots[0]).unwrap().children;
    let (field, other, result, summary) = (kids[0], kids[1], kids[2], kids[3]);
    let listens = |node| {
        scene
            .row::<exact_scene::FieldHints>(node)
            .unwrap()
            .0
            .editor_events
    };
    assert_eq!((listens(field), listens(other)), (1, 0));
    for (revision, node, start, end, expected) in [
        (1, field, 1, 3, "B🌊c 1 3 none"),
        (2, field, 4, 4, "B🌊c 4 4 none"),
        (3, summary, 1, 3, "moved"),
    ] {
        let target = exact_scene::Target::new(
            scene.header.revision,
            node,
            scene.item(node).unwrap().node.generation,
        );
        assert_eq!(
            select(&mut engine, target, revision, start, end),
            Verdict::Accepted
        );
        show(&mut engine, &mut scene);
        assert_eq!(scene.row::<Text>(result).unwrap().1, expected);
        assert_eq!(scene.row::<Text>(field).unwrap().1, "B🌊c");
    }
}

#[test]
fn malformed_or_stale_selection_produces_no_revision() {
    let mut engine = open(EDITOR).unwrap();
    let mut scene = Snapshot::default();
    show(&mut engine, &mut scene);
    let kids = &scene.item(scene.tables().roots[0]).unwrap().children;
    let (field, other) = (kids[0], kids[1]);
    let target = |node| {
        exact_scene::Target::new(
            scene.header.revision,
            node,
            scene.item(node).unwrap().node.generation,
        )
    };
    let mut stale = target(field);
    stale.generation += 1;
    for (start, end) in [(3, 1), (1, 5), (2, 3), (0, 2)] {
        assert_eq!(
            select(&mut engine, target(field), 1, start, end),
            Verdict::AppRefused
        );
        assert!(engine.take_revision().unwrap().is_none());
    }
    let unobserved = if cfg!(exact_host_appkit) {
        Verdict::Accepted
    } else {
        Verdict::Dropped
    };
    for (t, revision, expected) in [
        (stale, 1, Verdict::Dropped),
        (target(other), 1, unobserved),
        (target(field), 0, Verdict::Dropped),
    ] {
        assert_eq!(select(&mut engine, t, revision, 1, 3), expected);
        assert!(engine.take_revision().unwrap().is_none());
    }
}

#[test]
#[cfg(not(exact_host_appkit))]
fn uikit_selection_requires_a_text_editor() {
    let reader = r#"component App:
  state changed = false
  action moved(e: Selection):
    changed = true
  view:
    text "Rain" selectionchange=moved
"#;
    let err = open(reader).err().expect("unsupported target admitted");
    assert!(err.contains("handlers.selectionchange-target"), "{err}");
}

#[cfg(not(exact_host_appkit))]
fn editor(scene: &Snapshot) -> exact_scene::Target {
    let node = scene.tables().roots[0];
    exact_scene::Target::new(
        scene.header.revision,
        node,
        scene.item(node).unwrap().node.generation,
    )
}

#[test]
#[cfg(not(exact_host_appkit))]
fn composition_preserves_the_marked_edit_and_masks_both_turns() {
    use exact_engine_api::ShownInputs;
    use exact_scene::NativeEvent::{CompositionEnd, MarkedInput};
    let mut engine = open(
        r#"component App:
  state draft = ""
  state result = ""
  action edit(value: string, e: InputEvent):
    draft = e.isComposing ? value : "ordinary"
  action finish(value: string, e: CompositionEvent):
    result = value + "|" + e.data
  view:
    input value=draft input=edit compositionend=finish aria-label="Word"
"#,
    )
    .unwrap();
    let mut scene = Snapshot::default();
    show(&mut engine, &mut scene);
    let shown = engine.shown_identity();
    let target = editor(&scene);
    let bad = Event::Native {
        target,
        kind: MarkedInput,
        request: 2,
        value: "誤".into(),
    };
    assert_eq!(
        engine.post_shown(shown, target.revision, target.generation, bad),
        Verdict::AppRefused
    );
    for (kind, request, value, slot, expected) in [
        (MarkedInput, 1, "前かな", "draft", "前かな"),
        (CompositionEnd, 13, "仮名前仮名", "result", "前仮名|仮名"),
        (CompositionEnd, 0, "前", "result", "前|"),
    ] {
        let target = editor(&scene);
        let event = Event::Native {
            target,
            kind,
            request,
            value: value.into(),
        };
        assert_eq!(
            engine.post_shown(shown, target.revision, target.generation, event),
            Verdict::Queued
        );
        assert_eq!(engine.field_edit_queued(target), kind == MarkedInput);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(
            engine.slot_by_name(slot),
            Some(&exact_plan::Value::str(expected))
        );
        let turn = engine.latest_turn().unwrap();
        let exact_engine_api::Cause::Event(Event::Native {
            value: recorded, ..
        }) = &turn.cause
        else {
            panic!("missing native turn")
        };
        assert_eq!(recorded, if request == 0 { value } else { "" });
        assert_eq!(turn.writes.len(), 1);
        assert_eq!(
            turn.writes[0].value,
            format!("{:?}", if request == 0 { expected } else { "•••" })
        );
        if kind == MarkedInput {
            show(&mut engine, &mut scene);
        }
    }
}

#[test]
#[cfg(not(exact_host_appkit))]
fn composition_only_reader_gets_the_whole_value() {
    use exact_scene::NativeEvent::CompositionEnd;
    let mut engine = open(
        r#"component App:
  state draft = ""
  action finish(value: string):
    draft = value
  view:
    input value=draft compositionend=finish aria-label="Word"
"#,
    )
    .unwrap();
    let mut scene = Snapshot::default();
    show(&mut engine, &mut scene);
    let target = editor(&scene);
    for (request, expected) in [
        (2, Verdict::AppRefused),
        (u64::MAX, Verdict::AppRefused),
        (6, Verdict::Accepted),
    ] {
        let event = Event::Native {
            target,
            kind: CompositionEnd,
            request,
            value: "字文字".into(),
        };
        assert_eq!(engine.post(event), Verdict::Queued);
        assert_eq!(engine.run(), expected);
    }
    assert_eq!(
        engine.slot_by_name("draft"),
        Some(&exact_plan::Value::str("文字"))
    );
}
