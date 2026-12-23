//! Headless Windows input, shared engine, bitmap painter and presentation acknowledgement.
//! Run with cargo test --release -p exact-windows --test scroll_cost -- --ignored --nocapture.
use exact_windows::{Display, Input};
use std::time::Instant;

fn list(window: bool, rows: usize) -> Display {
    let source = r##"component App:
  state picked = -1
  action choose(n: number):
    picked = n
  view:
    list WINDOW listStyle="none" width="100%" height="100%":
      for n in range(ROWS) key=n:
        button press=choose(n) appearance="none" display="flex" width="100%" height=110 flex-shrink=0 background-color=(n == picked ? "#ffeecc" : "#fafafa"):
          row width="100%" padding=6:
            column gap=4:
              text `Message ${n}` font-size=16 color="#112233"
              text `Here is the body of message ${n}. Open the message to read the full thread.` color="#334455"
"##
    .replace("ROWS", &rows.to_string())
    .replace("WINDOW", if window { "virtualized=true estimated-item-height=110" } else { "" });
    Display::boot(contract::compile(&source).unwrap(), (640, 660), 96).unwrap()
}

#[cfg(target_arch = "x86_64")]
fn ticks() -> u64 {
    // The timestamp counter measures elapsed reference ticks, including preemption.
    unsafe {
        std::arch::x86_64::_mm_lfence();
        let now = std::arch::x86_64::_rdtsc();
        std::arch::x86_64::_mm_lfence();
        now
    }
}
#[cfg(not(target_arch = "x86_64"))]
fn ticks() -> u64 {
    0
}

#[test]
#[ignore = "release measurement"]
fn scroll_cost() {
    for window in [true, false] {
        let start = Instant::now();
        let mut app = list(window, 10_000);
        app.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
        let scene = app.host.snapshot();
        let shown = app.host.presented().unwrap();
        let labels = scene.rows::<exact_scene::Text>();
        println!("open {window} {:?} nodes={} controls={} visited={} meta={} labels={} bytes={} port={:?}",
            start.elapsed(), scene.node_count(), shown.controls.len(), shown.visited, app.host.companion().nodes.len(), labels.len(), labels.iter().map(|(_, (_,s))|s.len()).sum::<usize>(), shown.scrollers);
        let mut offset = 0;
        for i in 1..=193 {
            let next = if i == 193 { 8000 * 110 } else { i * 96 };
            let mut draw = 0;
            let start = Instant::now();
            let begin = ticks();
            app.host.wheel(20., 10., (next - offset) as f32).unwrap();
            let engine = ticks();
            app.dispatch(Input::Tick, |f, _| {
                draw = ticks();
                Ok(f)
            })
            .unwrap();
            let end = ticks();
            let ns = start.elapsed().as_nanos();
            let shown = app.host.presented().unwrap();
            assert_eq!(shown.scrollers[0].offset, next as f32);
            println!(
                "step {window} {i} {ns} {} {} {} {} {} {}",
                engine - begin,
                draw - engine,
                end - draw,
                app.host.snapshot().header.revision,
                shown.visited,
                shown.controls.len()
            );
            offset = next;
        }
    }
}

#[test]
fn seeded_nested_scroll_matches_a_full_frame_and_preserves_input() {
    for window in [false, true] {
        let mut app = list(window, 128);
        app.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
        let initial = app.host.snapshot().header.revision;
        for delta in [112., 9., 7_715., -42., -23., -10_000.] {
            app.dispatch(Input::Wheel(40, 50, delta), |f, _| Ok(f))
                .unwrap();
            let shown = app.host.presented().unwrap();
            let reference = app.host.stage();
            assert!(shown.frame == reference.frame, "delta {delta}");
            assert_eq!(shown.controls, reference.controls);
            assert_eq!(shown.scrollers, reference.scrollers);
            if delta == 112. {
                assert_eq!(app.host.snapshot().header.revision, initial);
                assert!(shown.visited < 20, "visited {} nodes", shown.visited);
            }
            if delta == 9. {
                assert!(shown.visited <= 7, "visited {} nodes", shown.visited);
            }
        }
        for event in [Input::Down(34, 128), Input::Up(34, 128)] {
            app.dispatch(event, |f, _| Ok(f)).unwrap();
        }
        assert!(app
            .host
            .presented()
            .unwrap()
            .frame
            .pixels
            .contains(&0xffffeecc));
    }
}

#[test]
fn fractional_steps_keep_the_bitmap_until_the_next_pixel() {
    for window in [false, true] {
        let mut app = list(window, 32);
        app.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
        for (delta, offset, expected) in [
            (0.25, 0.25, 0),
            (0.25, 0.5, 1),
            (0.25, 0.75, 0),
            (-0.5, 0.25, 1),
        ] {
            let mut frames = 0;
            app.dispatch(Input::Wheel(40, 50, delta), |f, _| {
                frames += 1;
                Ok(f)
            })
            .unwrap();
            assert_eq!(frames, expected);
            let shown = app.host.presented().unwrap();
            let reference = app.host.stage();
            assert_eq!(shown.scrollers[0].offset, offset);
            assert_eq!(shown.scrollers, reference.scrollers);
            assert_eq!(shown.controls, reference.controls);
            assert!(shown.frame == reference.frame);
        }
    }
}

#[test]
fn buffered_steps_still_dispatch_scroll_handlers() {
    let source = r#"component App:
  state at = 0
  action moved(left: number, top: number):
    at = top
  view:
    list virtualized=true estimated-item-height=40 height=200 scroll=moved:
      for n in range(90) key=n:
        text `offset ${at}` height=40
"#;
    let mut app = Display::boot(contract::compile(source).unwrap(), (320, 200), 96).unwrap();
    app.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
    for y in [4, 8, 12] {
        app.dispatch(Input::Wheel(50, 50, 4.), |f, _| Ok(f))
            .unwrap();
        let wanted = format!("offset {y}");
        assert!(app
            .host
            .snapshot()
            .rows::<exact_scene::Text>()
            .iter()
            .any(|(_, (_, text))| text.as_str() == wanted));
    }
}
