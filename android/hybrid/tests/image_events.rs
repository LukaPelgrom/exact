//! Exercise the wire consumed by the hybrid canvas and the session entry used by JNI.

#[cfg(all(exact_android_canvas, exact_native, exact_canvas_images))]
mod wire;

const APP: &str = r#"component App:
  state source = "assets/missing.png"
  state status = "pending"
  action loaded:
    status = "loaded"
  action failed(message: string):
    status = message
  action changePhoto:
    source = "assets/valid.png"
  view:
    column:
      image source width=48 height=48 load=loaded error=failed testId="photo"
      image "exact-vec:missing" width=24 height=24 load=loaded error=failed testId="reserved"
      image ":exact-vec:missing" width=24 height=24 testId="escaped"
      text status testId="status"
      button press=changePhoto testId="change":
        text "Change"
"#;

#[test]
fn only_image_handlers_select_android_image_events() {
    let hello = contract::compile_path(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract"),
    )
    .unwrap();
    assert!(!exact_core_link::plan_uses_images(&hello));
    for (app, expected) in [
        (hello, false),
        (
            contract::compile(&APP.replace("load=loaded error=failed ", "")).unwrap(),
            false,
        ),
        (
            contract::compile(&APP.replace("load=loaded ", "")).unwrap(),
            true,
        ),
        (
            contract::compile(&APP.replace("error=failed ", "")).unwrap(),
            true,
        ),
    ] {
        assert_eq!(exact_core_link::plan_uses_image_events(&app), expected);
    }
}

#[cfg(all(exact_android_canvas, exact_native, exact_canvas_images))]
fn boot(plan: &[u8]) -> exact_android::Session {
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::{SafeAreaInsets, Viewport};
    Session::boot(
        plan,
        1,
        Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap()
}

#[cfg(all(exact_android_canvas, exact_native, exact_canvas_images))]
#[test]
fn android_image_results_reach_only_the_displayed_source() {
    use exact_android::Session;
    use exact_scene::NativeEvent;
    use wire::Mirror;

    let plan = contract::compile(APP).unwrap();
    let admission = exact_core_link::dynamic_images(exact_core_plan::StyleColumn::Web)
        .admit_on(
            exact_core_plan::AdmissionHost::AndroidCanvas,
            &plan,
            |_, _| {},
        )
        .unwrap();
    assert!(admission.missing.is_empty(), "{:?}", admission.missing);
    exact_core_link::emit_images(&plan).expect("Android product links");
    let mut session = boot(&plan.encode());
    let mut scene = Mirror::default();
    let apply = |session: &mut Session, scene: &mut Mirror| {
        scene.apply(&session.take_and_acknowledge_delta().expect("scene delta"));
    };
    apply(&mut session, &mut scene);
    let id = scene.by_test_id("photo").unwrap();
    let status = scene.by_test_id("status").unwrap();
    let change = scene.by_test_id("change").unwrap();
    let generation = scene.nodes[&id].generation;
    assert_eq!(scene.nodes[&id].image_url, "assets/missing.png");
    let url = |name| &scene.nodes[&scene.by_test_id(name).unwrap()].image_url;
    assert_eq!(url("reserved"), ":exact-vec:missing");
    assert_ne!(url("reserved"), url("escaped"));
    let send = |session: &mut Session, rev, gen, kind: NativeEvent| {
        session.native_event(rev, id, gen, kind as u32, String::new(), rev)
    };
    assert!(!send(
        &mut session,
        scene.revision,
        generation.wrapping_add(1),
        NativeEvent::ImageError
    ));
    assert!(send(
        &mut session,
        scene.revision,
        generation,
        NativeEvent::ImageError
    ));
    apply(&mut session, &mut scene);
    assert_eq!(scene.nodes[&status].text, "error");

    let old = scene.revision;
    assert!(session.press(old, change, scene.nodes[&change].generation, old));
    let delta = session.take_delta().expect("replacement delta").to_vec();
    scene.apply(&delta);
    assert!(!send(
        &mut session,
        scene.revision,
        generation,
        NativeEvent::ImageError
    ));
    assert!(session.acknowledge_in_flight());
    assert_eq!(scene.nodes[&id].generation, generation);
    assert_eq!(scene.nodes[&id].image_url, "assets/valid.png");
    assert!(!send(
        &mut session,
        old,
        generation,
        NativeEvent::ImageError
    ));
    assert!(send(
        &mut session,
        scene.revision,
        generation,
        NativeEvent::Load
    ));
    apply(&mut session, &mut scene);
    assert_eq!(scene.nodes[&status].text, "loaded");

    let kotlin = include_str!("../app/src/main/java/exact/android/images/ImageResults.kt");
    for (name, event) in [
        ("IMAGE_ERROR", NativeEvent::ImageError),
        ("IMAGE_LOAD", NativeEvent::Load),
    ] {
        assert!(kotlin.contains(&format!("const val {name} = {}\n", event as u32)));
    }
}

#[cfg(all(exact_android_canvas, exact_native, exact_canvas_images))]
mod deferred {
    use super::{boot, wire::Mirror};
    use exact_android::Session;
    use exact_scene::NativeEvent::{self, ImageError, Load};

    fn publish(session: &mut Session, scene: &mut Mirror) {
        while let Some(bytes) = session.take_and_acknowledge_delta() {
            scene.apply(&bytes);
        }
        assert_eq!(session.last_error(), "");
    }

    fn timed(change: &str, dialog: bool) -> (Session, Mirror) {
        let (present, container) = if dialog {
            (
                r#"action present:
    showModal("sheet")"#,
                r#"      button press=present testId="open":
        text "Open"
      dialog id="sheet" closedby="any" testId="sheet":"#,
            )
        } else {
            ("", "      column:")
        };
        let source = format!(
            r#"component App:
  state url = "assets/a.png"
  state count = 0
  state keyNum = 1
  action change:
    {change}
  action loaded:
    count = count + 1
  action failed(message: string):
    count = count + 1
  task expire mount:
    after(100, change)
  task keyed when keyNum != 1 key=keyNum:
    every(100, change)
  {present}
  view:
    column z-index=keyNum:
      text `Results: ${{count}}` testId="count"
{container}
        image url width=40 height=40 load=loaded error=failed testId="image"
"#,
        );
        let mut session = boot(&contract::compile(&source).unwrap().encode());
        let mut scene = Mirror::default();
        publish(&mut session, &mut scene);
        session.set_test_clock_ms(0.);
        if dialog {
            let button = scene.by_test_id("open").unwrap();
            assert!(session.press(scene.revision, button, scene.nodes[&button].generation, 1));
            publish(&mut session, &mut scene);
            assert_eq!(
                scene.dialogs.as_ref().unwrap().open_stack,
                [scene.any_by_test_id("sheet")[0]]
            );
        }
        let deadline = session.next_deadline().expect("timer armed");
        session.set_test_clock_ms(deadline.at_ms);
        (session, scene)
    }

    fn post(session: &mut Session, scene: &Mirror, kind: NativeEvent) -> bool {
        let id = scene.any_by_test_id("image")[0];
        session.native_event(
            scene.revision,
            id,
            scene.nodes[&id].generation,
            kind as u32,
            String::new(),
            100,
        )
    }

    fn count(scene: &Mirror) -> &str {
        &scene.nodes[&scene.any_by_test_id("count")[0]].text
    }

    #[test]
    fn timer_replaces_the_source_without_renewing_the_node() {
        for kind in [ImageError, Load] {
            let (mut session, mut scene) = timed(r#"url = "assets/b.png""#, false);
            let id = scene.by_test_id("image").unwrap();
            let generation = scene.nodes[&id].generation;
            let accepted = post(&mut session, &scene, kind);
            publish(&mut session, &mut scene);
            assert_eq!(scene.nodes[&id].generation, generation);
            assert_eq!(scene.nodes[&id].image_url, "assets/b.png");
            assert_eq!(count(&scene), "Results: 0");
            assert!(!accepted);
            assert!(post(&mut session, &scene, kind));
            publish(&mut session, &mut scene);
            assert_eq!(count(&scene), "Results: 1");
        }
    }

    #[test]
    fn refusal_of_a_due_timer_does_not_hide_an_accepted_callback() {
        for kind in [ImageError, Load] {
            let (mut session, mut scene) = timed("keyNum = 1 / 0", false);
            let accepted = post(&mut session, &scene, kind);
            publish(&mut session, &mut scene);
            assert_eq!(count(&scene), "Results: 1");
            assert!(accepted);
        }
    }

    #[test]
    fn retry_after_projection_without_a_new_revision() {
        for kind in [ImageError, Load] {
            let (mut session, mut scene) = timed("keyNum = 2", false);
            let revision = scene.revision;
            assert!(!post(&mut session, &scene, kind));
            assert!(session.has_pending_revision());
            publish(&mut session, &mut scene);
            assert_eq!(scene.revision, revision);
            assert!(!session.has_pending_revision());
            assert!(post(&mut session, &scene, kind));
            publish(&mut session, &mut scene);
            assert_eq!(count(&scene), "Results: 1");
        }
    }

    #[cfg(exact_dialogs)]
    #[test]
    fn command_alone_can_close_the_image_dialog() {
        for kind in [ImageError, Load] {
            let (mut session, mut scene) = timed(r#"close("sheet")"#, true);
            let accepted = post(&mut session, &scene, kind);
            publish(&mut session, &mut scene);
            assert!(scene.dialogs.as_ref().unwrap().open_stack.is_empty());
            assert_eq!(count(&scene), "Results: 0");
            assert!(!accepted);
        }
    }
}
