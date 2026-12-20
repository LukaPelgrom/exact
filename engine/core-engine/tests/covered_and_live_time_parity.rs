use exact_core_engine::CoreEngine;
use exact_engine_api::{
    Acknowledgement, Answered, Engine, Event, Question, ScrollMotion, Verdict, Viewport,
};
use exact_scene::{Authored, Snapshot, Text};

fn present(engine: &mut CoreEngine, scene: &mut Snapshot) {
    let revision = engine.take_revision().unwrap().unwrap();
    scene.apply(&revision).unwrap();
    let header = revision.header;
    let ack = Acknowledgement::new(header.session, header.revision, header.generation);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
}

fn find(engine: &mut CoreEngine, test_id: &str) -> u32 {
    let answer = engine
        .sync(Question::Find {
            test_id: test_id.into(),
        })
        .unwrap();
    let Answered::Node(Some(id)) = answer else {
        panic!("missing {test_id}");
    };
    id
}

fn host(viewport: Viewport) -> exact_core_engine::HostInputs {
    struct Grid;
    impl exact_engine_api::StyledPlatform for Grid {
        fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> exact_engine_api::Metrics {
            let width = match r.width {
                exact_scene::text::AxisOffer::Definite(w) => w,
                exact_scene::text::AxisOffer::MinContent => 0.,
                exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
            };
            let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
            let size = r.runs[0].style.font_size;
            let advance = size / 2.;
            let wrap = ((width / advance).floor() as usize).max(1);
            let (mut widest, mut lines) = (0, 0);
            for line in text.split('\n') {
                let n = line.chars().count();
                widest = widest.max(n.min(wrap));
                lines += n.max(1).div_ceil(wrap);
            }
            exact_engine_api::Metrics::new(
                (advance * widest as f32).min(width),
                size * lines as f32,
                size - size / 4.,
            )
        }
    }
    exact_core_engine::HostInputs {
        viewport,
        platform: Box::new(Grid),
        column: exact_kernel_style::style::metrics::Column::Web,
    }
}

#[test]
fn covered_pending_scroll_and_live_time_staging_stay_exact_across_turns() {
    let source = r#"
routes nav:
  home "/"
  detail "/detail"
component App:
  state count = 0
  state show_extra = false
  action bump:
    count = count + 1
  action toggle:
    show_extra = !show_extra
  view:
    column navigationBack="back":
      button "Bump" testId="bump" press=bump
      button "Toggle" testId="toggle" press=toggle
      text `${count}`
      time datetime=-119000 format="relative" testId="age"
      time datetime=-30000 format="timer" testId="timer"
      progress start=0 end=1500 testId="progress"
      if show_extra:
        column navigationKey="1" height=20:
          text "extra"
      scroll height=200 testId="list":
        column:
          column navigationKey="1" height=120:
            text "row 1"
          column navigationKey="2" height=120:
            text "row 2"
          column navigationKey="3" height=120:
            text "row 3"
"#;
    let plan = contract::compile(source).unwrap();
    let vp = Viewport {
        width: 320.,
        height: 480.,
        font: 16.,
    };
    let mut engine = CoreEngine::new(plan, 1, host(vp)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    present(&mut engine, &mut scene);
    let scroller = find(&mut engine, "list");
    let timer = find(&mut engine, "timer");
    let age = find(&mut engine, "age");
    let progress = find(&mut engine, "progress");

    // Scroll with an unpublished text edit, then with a second occurrence of key 1.
    for (button, offset) in [("bump", 24.), ("toggle", 48.)] {
        let node = find(&mut engine, button);
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(
            engine.post(Event::Scroll {
                node: scroller,
                motion: ScrollMotion::Offset(offset),
                position: None,
            }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        present(&mut engine, &mut scene);
        assert_eq!(scene.row::<Text>(timer).unwrap().1, "00:30");
        assert_eq!(scene.row::<Text>(age).unwrap().1, "1 min. ago");
    }

    // Both clocks tick at 1000 ms. The interval ends before the next timer tick.
    for (by_ms, text, value) in [
        (1000., "00:31", 666_667),
        (500., "00:31", 1_000_000),
        (500., "00:32", 1_000_000),
    ] {
        assert_eq!(
            engine.post(Event::Clock { by_ms: Some(by_ms) }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        present(&mut engine, &mut scene);
        assert_eq!(scene.row::<Text>(timer).unwrap().1, text);
        assert_eq!(scene.row::<Text>(age).unwrap().1, "2 min. ago");
        assert_eq!(scene.row::<Authored>(progress).unwrap().0.value, value);
    }
}
