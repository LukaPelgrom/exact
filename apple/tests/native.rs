#![cfg(exact_native)]
use exact_apple_session::Session;
use exact_engine_api::{Answered, Engine, Event, Metrics, Platform, Question, Verdict};
use exact_scene::{NativeEvent, Target};
struct Measure;
impl Platform for Measure {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        Metrics {
            width: (text.len() as f32 * size / 2.).min(width),
            height: size,
            baseline: size * 0.8,
        }
    }
}
fn boot(source: &str) -> Session {
    let plan = contract::compile(source).unwrap();
    let mut s =
        Session::boot::<true>(&plan.encode(), 1, 390., 844., 17., Box::new(Measure)).unwrap();
    assert!(s.open("/"));
    s
}
fn target(s: &mut Session, id: &str) -> Target {
    let e = s.engine().unwrap();
    let Answered::Node(Some(node)) = e.sync(Question::Find { test_id: id.into() }).unwrap() else {
        panic!("target {id}")
    };
    let tables = e.engine.project_tables().unwrap().unwrap();
    let n = tables
        .items
        .iter()
        .find(|i| i.node.node == node)
        .unwrap()
        .node;
    Target::new(1, node, n.generation)
}
fn post(s: &mut Session, target: Target, kind: NativeEvent, request: u64) -> Verdict {
    let e = s.engine().unwrap();
    assert_eq!(
        e.post(Event::Native {
            target,
            kind,
            request,
            value: String::new()
        }),
        Verdict::Queued
    );
    e.run()
}
#[test]
fn activation_close_and_cancel_use_authored_handlers_and_refuse_stale_input() {
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/apple-alerts/app.contract"),
    )
    .unwrap();
    let mut s = boot(&source);
    let action = target(&mut s, "remove");
    let dialog = target(&mut s, "alert");
    assert_eq!(
        post(&mut s, action, NativeEvent::Activate, 1),
        Verdict::Accepted
    );
    assert!(s
        .engine()
        .unwrap()
        .turns(0)
        .last()
        .unwrap()
        .writes
        .iter()
        .any(|w| w.slot == "chosen" && w.value == "\"remove\""));
    assert_eq!(
        post(&mut s, dialog, NativeEvent::Close, 2),
        Verdict::Accepted
    );
    assert!(s
        .engine()
        .unwrap()
        .turns(0)
        .last()
        .unwrap()
        .writes
        .iter()
        .any(|w| w.slot == "closes" && w.value == "1"));
    let stale = Target {
        generation: action.generation + 1,
        ..action
    };
    assert_eq!(
        post(&mut s, stale, NativeEvent::Activate, 3),
        Verdict::Dropped
    );
    let mut s=boot("component App\n  state cancels = 0\n  action cancel\n    cancels = cancels + 1\n    preventDefault()\n  view\n    column\n      dialog id=\"sheet\" cancel=cancel testId=\"sheet\"\n        text \"Sheet\"\n");
    let dialog = target(&mut s, "sheet");
    assert_eq!(
        post(&mut s, dialog, NativeEvent::RequestClose, 4),
        Verdict::Accepted
    );
    let d = s.engine().unwrap().engine.native_decision();
    assert_eq!((d.request, d.allowed), (4, 0));
    assert!(s
        .engine()
        .unwrap()
        .turns(0)
        .last()
        .unwrap()
        .writes
        .iter()
        .any(|w| w.slot == "cancels" && w.value == "1"));
}
#[test]
fn a_switch_presents_on_uikit_and_a_toggle_reaches_its_change_handler() {
    use exact_scene::{state, Authored, Host, Snapshot};
    let mut s = boot("component App\n  state on = false\n  action toggle(v: bool)\n    on = v\n  view\n    column\n      input type=\"checkbox\" switch checked=on change=toggle aria-label=\"Wi-Fi\" testId=\"wifi\"\n");
    let mut held = Snapshot::default();
    let first = s.engine().unwrap().take_revision().unwrap().unwrap();
    first.presentable(Host::Uikit).unwrap();
    held.apply(&first).unwrap();
    let h = first.header;
    let ack = exact_engine_api::Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(s.engine().unwrap().acknowledge(ack), Verdict::Accepted);
    let wifi = target(&mut s, "wifi");
    let checked = |held: &Snapshot| {
        held.row::<Authored>(wifi.node)
            .is_some_and(|(row, _)| row.state & state::CHECKED != 0)
    };
    assert!(!checked(&held));
    let e = s.engine().unwrap();
    for kind in [NativeEvent::ControlInput, NativeEvent::ControlChange] {
        let value = "true".into();
        let toggle = Event::Native {
            target: wifi,
            kind,
            request: 0,
            value,
        };
        assert_eq!(e.post(toggle), Verdict::Queued);
        assert_eq!(e.run(), Verdict::Accepted);
    }
    let turns = e.turns(0);
    let writes = &turns.last().unwrap().writes;
    assert!(writes.iter().any(|w| w.slot == "on" && w.value == "true"));
    let next = e.take_revision().unwrap().unwrap();
    next.presentable(Host::Uikit).unwrap();
    held.apply(&next).unwrap();
    assert!(checked(&held));
}

// The UIKit boundary reports the fitted frame in points before the session opens.
#[cfg(exact_switch_control)]
#[no_mangle]
extern "C" fn exact_uikit_switch_metrics(out: &mut Metrics) {
    out.width = 51.;
    out.height = 31.;
}

#[test]
fn switch_first_layout_reserves_the_fitted_frame_before_flex_distribution() {
    let plan = contract::compile(
        r#"component Sample:
  view:
    column padding=24 gap=16:
      row padding="20px 16px" gap=12 align-items="flex-start":
        column flex=1:
          text "16px inset"
        input type="checkbox" switch aria-label="Switch"
      row padding="20px 16px" gap=12 align-items="flex-start":
        column flex=1:
          text "16px inset, explicit width"
        input type="checkbox" switch width=63 aria-label="Control"
"#,
    )
    .unwrap();
    let mut session =
        Session::boot::<true>(&plan.encode(), 1, 390., 844., 17., Box::new(Measure)).unwrap();
    let first = session.engine().unwrap().take_revision().unwrap().unwrap();
    first.presentable(exact_scene::Host::Uikit).unwrap();
    let mut scene = exact_scene::Snapshot::default();
    scene.apply(&first).unwrap();
    let (width, height) = if cfg!(exact_switch_control) {
        (51., 31.)
    } else {
        (38., 22.)
    };
    let rows = &scene.item(scene.roots()[0]).unwrap().children;
    assert_eq!(rows.len(), 2);
    for (&id, expected) in rows.iter().zip([width, 63.]) {
        let row = scene.item(id).unwrap();
        let label = scene.item(row.children[0]).unwrap().node;
        let control = scene.item(row.children[1]).unwrap().node;
        assert_eq!(control.kind, exact_scene::Kind::Switch as u32);
        assert_eq!((control.width, control.height), (expected, height));
        assert_eq!(row.node.width - control.x - control.width, 16.);
        assert_eq!(control.x - label.x - label.width, 12.);
        assert_eq!((control.y, row.node.height), (20., height + 40.));
    }
}

/// UIKit picks the face of a family other than the system’s from the text style row.
#[cfg(exact_typography)]
#[test]
fn a_heading_in_a_named_family_publishes_its_weight_in_its_text_style() {
    use exact_scene::{Heading, Snapshot, TextStyle};
    let mut s = boot(
        r#"component App:
  state weight = 500
  action thin:
    weight = 400
  view:
    column font-family="Inter":
      input testId="unset" role="heading" font-family="Inter" aria-label="Unset"
      column font-weight=800:
        h2 "Set" testId="set" font-weight=weight
        h2 "Mono" testId="mono" font-family="monospace" font-weight=600
        input testId="field" role="heading" font-family="Inter" font-weight=500 aria-label="Title"
        h4 "Inherited" testId="inherited" font-size=20
        h4 "Default" testId="default"
        h2 "System" testId="system" font-family="system-ui" font-weight=500
      button "Thin" testId="thin" press=thin
"#,
    );
    let mut scene = Snapshot::default();
    for set in [500, 400] {
        let next = s.engine().unwrap().take_revision().unwrap().unwrap();
        scene.apply(&next).unwrap();
        let h = next.header;
        let ack = exact_engine_api::Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(s.engine().unwrap().acknowledge(ack), Verdict::Accepted);
        for (name, authored, weight) in [
            ("set", 1, set),
            ("mono", 1, 600),
            ("field", 1, 500),
            ("inherited", 0, 800),
            ("default", 0, 600),
            ("unset", 0, 0),
            ("system", 1, 0),
        ] {
            let node = target(&mut s, name).node;
            let style = scene.row::<TextStyle>(node).unwrap().0;
            assert_eq!(
                (style.own_weight, style.weight),
                (authored, weight),
                "{name}"
            );
            let heading = scene.row::<Heading>(node).unwrap().0.weight;
            assert!(weight == 0 || heading == weight, "{name}: {heading}");
        }
        let thin = target(&mut s, "thin");
        let verdict = post(&mut s, thin, NativeEvent::Activate, 1);
        assert_eq!(verdict, Verdict::Accepted);
    }
}

#[cfg(exact_apple_markdown)]
#[test]
fn markdown_label_publishes_the_lines_and_faces_measured_for_uikit() {
    use exact_apple_session::{
        exact_snapshot_apply, exact_snapshot_side_text, exact_snapshot_text, Held,
    };
    use exact_scene::{Revision, Table};
    const TEXT: &str = "bold and code\n\n• item one\n• item two";
    struct Label;
    impl exact_engine_api::StyledPlatform for Label {
        fn measure(&self, request: &exact_scene::text::Measurement<'_>) -> Metrics {
            let text: String = request.runs.iter().map(|run| run.text.as_ref()).collect();
            assert_eq!(text, TEXT);
            assert_eq!(
                request.paragraph.white_space,
                exact_schema::WhiteSpace::PreWrap
            );
            let face = |word: &str| {
                request
                    .runs
                    .iter()
                    .find(|r| r.text == word)
                    .unwrap_or_else(|| panic!("missing separate run for {word}"))
                    .style
            };
            assert_eq!(face("bold").font_weight, 700);
            assert_eq!(face("code").font_family, 6);
            Metrics::new(150., 80., 16.)
        }
    }
    let plan = contract::compile(
        r#"component App:
  view:
    column padding=40 padding-top=120:
      text "**bold** and `code`\n- item one\n- item two" markup="markdown"
"#,
    )
    .unwrap();
    let mut session =
        Session::boot_styled::<true>(&plan.encode(), 1, 390., 844., 17., Box::new(Label)).unwrap();
    let revision = session.take().unwrap();
    let node = revision
        .nodes
        .iter()
        .find(|n| n.kind == exact_scene::Kind::Text as u32)
        .unwrap();
    assert_eq!(node.height, 80.);
    let mut held = Held::default();
    let raw = std::ptr::from_mut(&mut held).cast();
    unsafe {
        assert!(exact_snapshot_apply(
            raw,
            (&revision as *const Revision).cast()
        ));
        let mut count = 0;
        let displayed = exact_snapshot_text(raw, node.node, &mut count);
        assert!(!displayed.is_null());
        assert_eq!(
            std::slice::from_raw_parts(displayed, count),
            TEXT.as_bytes()
        );
        let wire = exact_snapshot_side_text(
            raw,
            Table::MarkdownRuns as u32,
            node.node.into(),
            &mut count,
        );
        assert!(!wire.is_null() && count > 0);
    }
}
