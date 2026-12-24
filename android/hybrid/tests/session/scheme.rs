use super::{compile_plan, wire, FixedMeasure, SafeAreaInsets, Session, Viewport};
use exact_android::BootInputs;
use exact_engine_api::DEFAULT_VIEWPORT;

fn boot(plan: &[u8], dark: bool, top: f32) -> Session {
    Session::boot_with_inputs(
        plan,
        1,
        DEFAULT_VIEWPORT,
        SafeAreaInsets {
            top,
            ..Default::default()
        },
        FixedMeasure,
        BootInputs {
            dark,
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn first_frame_and_updates_use_the_same_scheme_for_paint_and_viewport() {
    let plan = compile_plan(
        r#"type Media = { prefersColorScheme: string, safeAreaTop: number }
type Rect = { height: number }
type Keys = { occupancy: Rect? }
type Box = { keyboard: Keys? }
component App:
  resource vp = exactViewport() as shape Media
  resource box = exactGeometry("target") as shape Box
  view:
    column id="target" width=220 height=80:
      text `${vp.prefersColorScheme}:${vp.safeAreaTop}` color="light-dark(#123456,#abcdef)" testId="appearance"
      text (match box.keyboard { case some(k) => "measured", case none => "absent" }) testId="keyboard"
"#,
    );
    for (dark, top) in [(false, 0.), (false, 24.), (true, 0.), (true, 24.)] {
        let mut session = boot(&plan, dark, top);
        let mut view = wire::Mirror::default();
        let top = if cfg!(exact_native) { top } else { 0. };
        for (index, next) in [dark, !dark, dark].into_iter().enumerate() {
            if index > 0 {
                assert!(session.set_dark(next));
                assert!(session.take_delta().is_none());
                assert!(session.has_pending_revision());
                assert!(session.acknowledge_in_flight());
            }
            assert!(view.apply(session.take_delta().unwrap()).whole);
            let label = &view.nodes[&view.by_test_id("appearance").unwrap()];
            let (scheme, ink) = if next {
                ("dark", 0xffabcdef)
            } else {
                ("light", 0xff123456)
            };
            assert_eq!(label.text, format!("{scheme}:{top}"));
            assert_eq!(label.text_color, ink);
            assert_eq!(
                view.nodes[&view.by_test_id("keyboard").unwrap()].text,
                "absent"
            );
            assert!(!session.set_dark(next));
        }
        assert!(session.acknowledge_in_flight());
        assert!(session.take_delta().is_none());
        assert!(!session.has_pending_revision());
    }
}

#[test]
fn scheme_change_before_first_draw_publishes_the_new_scene_in_full() {
    let plan = compile_plan(
        r#"type Scheme = { prefersColorScheme: string }
component App:
  resource vp = exactViewport() as shape Scheme
  view:
    column:
      if vp.prefersColorScheme == "dark":
        text "night" testId="night"
"#,
    );
    let mut session = boot(&plan, false, 0.);
    let mut view = wire::Mirror::default();
    assert!(session.roots().is_empty());
    assert!(session.set_dark(true));
    assert!(
        view.apply(&session.take_and_acknowledge_delta().unwrap())
            .whole
    );
    assert!(view.by_test_id("night").is_some());
    assert!(session.take_delta().is_none());
    assert!(!session.has_pending_revision());
}

#[test]
fn scheme_changes_cancel_and_start_requests_even_without_a_scene_change() {
    let plan = compile_plan(
        r#"type Scheme = { prefersColorScheme: string }
type Palette = { title: string }
source day() -> Palette:
  url "http://127.0.0.1/day"
source night() -> Palette:
  url "http://127.0.0.1/night"
component App:
  resource vp = exactViewport() as shape Scheme
  resource morning = day() when vp.prefersColorScheme == "light" as shape Palette else empty()
  resource evening = night() when vp.prefersColorScheme == "dark" as shape Palette else empty()
  view:
    text `${morning.title}${evening.title}`
"#,
    );
    let mut session = boot(&plan, true, 0.);
    let initial = session.take_http_requests();
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].url, "http://127.0.0.1/night");
    assert!(session.take_aborted_http().is_empty());
    assert!(session.set_dark(false));
    assert_eq!(session.take_aborted_http(), vec![initial[0].id]);
    let next = session.take_http_requests();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].url, "http://127.0.0.1/day");
    assert!(!session.set_dark(false));
    assert!(session.take_http_requests().is_empty());
    assert!(session.take_aborted_http().is_empty());
}

#[test]
fn a_refused_scheme_change_can_retry_after_layout_recovers() {
    let plan = compile_plan(
        r#"type Scheme = { prefersColorScheme: string }
component App:
  resource vp = exactViewport() as shape Scheme
  view:
    column width="100%":
      if vp.prefersColorScheme == "dark":
        text "abcdefghijkl" font-size=3000000
      else:
        text "day" testId="light"
"#,
    );
    let mut viewport = Viewport {
        width: 1.,
        ..DEFAULT_VIEWPORT
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut view = wire::Mirror::default();
    view.apply(&session.take_and_acknowledge_delta().unwrap());
    assert!(view.by_test_id("light").is_some());
    assert!(!session.set_dark(true));
    assert!(session.last_error().contains("colour scheme refused"));
    assert!(session.take_and_acknowledge_delta().is_none());
    viewport.width = 25_000_000.;
    assert!(session.resize(viewport, SafeAreaInsets::default(), 100));
    assert!(session.set_dark(true));
    view.apply(&session.take_and_acknowledge_delta().unwrap());
    assert!(view.by_test_id("light").is_none());
}

#[test]
fn activity_connects_the_scheme_controller_to_the_window_and_session() {
    let activity = include_str!("../../app/src/main/java/exact/android/ExactActivity.kt");
    let callbacks = activity.split_once("override fun onResume(").unwrap().1;
    let (resume, config) = callbacks
        .split_once("override fun onConfigurationChanged(")
        .unwrap();
    assert!(resume.contains("requestTheme(if (VIEWPORT_SCHEME) isNightMode(resources.configuration) else darkMode, paletteChanged)"));
    assert!(config.contains("windowInsets.resample()\n        requestTheme(isNightMode(newConfig), themeState.updateFrom(this))"));
    assert!(config.contains("themeState.drainScheme({ themeState.setDark(h, it, nowMs()) })"));
    assert!(config.contains("themeState.takeScheme(whole)"));
    assert!(config.contains("decodeScene(scheme, { scene.applyDelta(delta) }, ::showTheme)"));
    assert!(config.contains("themeState.takeScheme(!withheld)"));
}
