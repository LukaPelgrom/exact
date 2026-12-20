#![cfg(exact_native)]
//! UIKit element hatch projection (`Table::Hatch`, `LLP 1075.003.000`).
use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn;
#[cfg(exact_hatches)]
use exact_engine_api::Event;
use exact_engine_api::{Answered, Engine, Question, StyledPlatform, Verdict, Viewport};
#[cfg(exact_hatches)]
use exact_scene::Hatch;
use exact_scene::{Acknowledgement, Host, Metrics, NativeViewData, Snapshot, Tier};

struct FixedMeasure;

impl StyledPlatform for FixedMeasure {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        Metrics::new((text.len() as f32 * 8.0).max(8.0), 20.0, 15.0)
    }
}

fn compile_app(manifest: &str, source: &str) -> Result<exact_plan::Plan, String> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.json"), manifest).unwrap();
    let entry = dir.path().join("app.contract");
    std::fs::write(&entry, source).unwrap();
    contract::compile_path(&entry).map_err(|e| format!("{e:?}"))
}

fn apply_next(engine: &mut CoreEngine, snapshot: &mut Snapshot) {
    let rev = engine
        .take_revision()
        .unwrap()
        .expect("expected scene revision");
    snapshot.apply(&rev).expect("snapshot apply");
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(
            rev.header.session,
            rev.header.revision,
            rev.header.generation,
        )),
        Verdict::Accepted
    );
}

fn find(eng: &mut CoreEngine, id: &str) -> u32 {
    let Ok(Answered::Node(Some(node))) = eng.sync(Question::Find { test_id: id.into() }) else {
        panic!("missing node {id}");
    };
    node
}

fn sample_hatch_plan() -> exact_plan::Plan {
    let manifest = r#"{"name":"HatchApp","app":{"id":"dev.exact.hatch","name":"HatchApp"},"data":["level"],"hatches":{"marker":["ios"],"web-only":["web"],"mac-only":["macos"]}}"#;
    let source = r#"component App
  state level = 10
  action bump
    level = level + 1
  view
    column
      button press=bump testId="bump"
        text "Bump"
      text "Fixed" testId="label-hatch" hatch="marker" data-level=level
      column testId="box-hatch" hatch="marker"
      text "web" testId="web-hatch" hatch="web-only" data-level=level
      text "mac" testId="mac-hatch" hatch="mac-only" data-level=level
"#;
    compile_app(manifest, source).expect("plan with declared hatches compiles")
}

#[cfg(not(exact_hatches))]
#[test]
fn uikit_hatch_stays_absent_when_exact_hatches_cfg_is_off() {
    let plan = sample_hatch_plan();
    let ios_host = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(FixedMeasure),
        column: StyleColumn::Ios,
    };
    let mut engine = CoreEngine::new(plan, 1, ios_host).unwrap();
    let mut snapshot = Snapshot::default();
    engine.open("/").unwrap();
    apply_next(&mut engine, &mut snapshot);

    let label_node = find(&mut engine, "label-hatch");
    let box_node = find(&mut engine, "box-hatch");
    assert_eq!(snapshot.tier(box_node, Host::Uikit), Some(Tier::Nothing));
    assert!(snapshot.row::<NativeViewData>(label_node).is_none());
    assert!(snapshot.row::<NativeViewData>(box_node).is_none());
}

#[cfg(exact_hatches)]
#[test]
fn uikit_hatch_projects_dataset_updates_raises_box_and_stays_absent_on_other_hosts() {
    let plan = sample_hatch_plan();

    // 1. UIKit presenter (`StyleColumn::Ios`): projects initial + updated dataset rows while
    // keeping visible text fixed, elevates plain Box to Tier::View, leaves NativeViewData empty,
    // and excludes web-only and mac-only hatches.
    let ios_host = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(FixedMeasure),
        column: StyleColumn::Ios,
    };
    let mut engine = CoreEngine::new(plan.clone(), 1, ios_host).unwrap();
    let mut snapshot = Snapshot::default();
    engine.open("/").unwrap();
    apply_next(&mut engine, &mut snapshot);

    let label_node = find(&mut engine, "label-hatch");
    let box_node = find(&mut engine, "box-hatch");
    let bump_node = find(&mut engine, "bump");
    assert_eq!(
        snapshot.row::<Hatch>(label_node).map(|(_, s)| s.as_str()),
        Some("marker\0{\"level\":\"10\"}")
    );
    assert!(snapshot.row::<NativeViewData>(label_node).is_none());
    assert_eq!(
        snapshot.row::<Hatch>(box_node).map(|(_, s)| s.as_str()),
        Some("marker\0{}")
    );
    assert_eq!(snapshot.tier(box_node, Host::Uikit), Some(Tier::View));
    assert!(snapshot.row::<NativeViewData>(box_node).is_none());
    for excluded in ["web-hatch", "mac-hatch"] {
        let node = find(&mut engine, excluded);
        assert!(
            snapshot.row::<Hatch>(node).is_none(),
            "{excluded} must not emit a UIKit Hatch row"
        );
    }

    // Dataset-only change updates the Hatch row while visible text stays "Fixed".
    assert_eq!(
        engine.post(Event::Press { node: bump_node }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    apply_next(&mut engine, &mut snapshot);
    assert_eq!(
        snapshot
            .row::<exact_scene::Text>(label_node)
            .map(|(_, s)| s.as_str()),
        Some("Fixed")
    );
    assert_eq!(
        snapshot.row::<Hatch>(label_node).map(|(_, s)| s.as_str()),
        Some("marker\0{\"level\":\"11\"}")
    );

    // 2. Non-UIKit presenter (`StyleColumn::Web` on Portable host): emits zero Hatch rows.
    let web_host = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(FixedMeasure),
        column: StyleColumn::Web,
    };
    let mut web_engine = CoreEngine::new(plan, 2, web_host).unwrap();
    let mut web_snapshot = Snapshot::default();
    web_engine.open("/").unwrap();
    apply_next(&mut web_engine, &mut web_snapshot);
    let web_label = find(&mut web_engine, "label-hatch");
    let web_box = find(&mut web_engine, "box-hatch");
    assert!(
        web_snapshot.row::<Hatch>(web_label).is_none()
            && web_snapshot.row::<Hatch>(web_box).is_none(),
        "non-UIKit presenter must emit zero Hatch rows"
    );
}
