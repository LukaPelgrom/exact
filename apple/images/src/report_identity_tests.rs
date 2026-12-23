// Across constructions that reuse a session number, UIKit sends only for views it still
// holds and cancels pending reports on dispose. See image_reports_stay_with_the_disposed_view.

use super::*;

struct Host(*mut c_void);

unsafe extern "C" fn measure(_: *const u8, _: usize, size: f32, _: f32, out: *mut Metrics) {
    *out = Metrics::new(size, size, size);
}

impl Host {
    fn new(plan: &[u8], session: u64) -> Self {
        let mut registry = exact_apple_session::links::Registry::core();
        registry.select_seek();
        let host = Self(unsafe {
            exact_images_create_inputs(
                plan.as_ptr(),
                plan.len(),
                session,
                390.,
                844.,
                17.,
                Some(measure),
                registry.into_raw(),
            )
        });
        assert!(!host.0.is_null());
        host.acknowledge(session);
        host
    }

    fn acknowledge(&self, session: u64) {
        unsafe {
            let revision = exact_images_take(self.0);
            assert!(!revision.is_null(), "expected an image publication");
            let header = *revision::exact_revision_header(revision);
            assert_eq!(header.session, session);
            assert!(exact_images_acknowledge(
                self.0,
                &Acknowledgement::new(header.session, header.revision, header.generation),
            ));
            revision::exact_revision_release(revision);
        }
    }

    fn session(&mut self) -> &mut ImageSession {
        unsafe { &mut *self.0.cast::<ImageSession>() }
    }

    fn shown(&mut self) -> (scene::NaturalImageSize, String, Target) {
        let session = self.session();
        let Ok(Answered::Node(Some(list))) = session.base.engine().unwrap().sync(Question::Find {
            test_id: "first".into(),
        }) else {
            panic!("missing list");
        };
        let shown = session.images.producer.snapshot();
        let image = shown
            .all_reading_order()
            .into_iter()
            .find(|&node| shown.row::<scene::ImageSource>(node).is_some())
            .expect("shown image");
        let (row, source) = shown.row::<scene::ImageSource>(image).unwrap();
        let size = scene::NaturalImageSize {
            session: shown.header.session,
            revision: shown.header.revision,
            node: image,
            generation: shown.item(image).unwrap().node.generation,
            width: 16.,
            height: 48.,
            source_offset: 0,
            source_count: source.len() as u32,
        };
        assert_ne!(row.kind, 0, "the fixture must display its system symbol");
        let list = Target::new(
            shown.header.revision,
            list,
            shown.item(list).unwrap().node.generation,
        );
        (size, source.clone(), list)
    }

    fn size(&self, size: scene::NaturalImageSize, source: &str) -> bool {
        unsafe { exact_images_sizes(self.0, &size, 1, source.as_ptr(), source.len()) }
    }

    fn scroll(&self, session: u64, list: Target) -> bool {
        unsafe { scroll(self.0, session, &list, 10_000., 10_000., false) }
    }

    fn state(&mut self, image: u32) -> (Option<(f32, f32)>, Vec<String>, u64) {
        let session = self.session();
        let dimensions = session.images.applied_size(image);
        let engine = session.base.engine().unwrap();
        let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
            test_id: "edges".into(),
        }) else {
            panic!("missing edge counter");
        };
        let Ok(Answered::Texts(texts)) = engine.sync(Question::Text { node }) else {
            panic!("missing edge counter text");
        };
        (dimensions, texts, engine.engine.next_turn_index())
    }

    fn has_publication(&self) -> bool {
        unsafe {
            let revision = exact_images_take(self.0);
            if revision.is_null() {
                return false;
            }
            revision::exact_revision_release(revision);
            true
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        unsafe { exact_images_free(self.0) }
    }
}

#[test]
fn replacement_refuses_image_reports_from_a_different_session_number() {
    let plan = contract::compile(include_str!("../tests/scroll/app.contract"))
        .unwrap()
        .encode();
    let mut first = Host::new(&plan, 28);
    let (size, source, list) = first.shown();
    drop(first);
    let mut replacement = Host::new(&plan, 29);
    let (current, current_source, current_list) = replacement.shown();
    assert_ne!(size.session, current.session);
    assert_eq!(size.revision, current.revision);
    assert_eq!(size.node, current.node);
    assert_eq!(size.generation, current.generation);
    assert_eq!(source, current_source);
    assert_eq!(list, current_list);
    let before = replacement.state(size.node);
    assert_eq!(before.0, None);
    assert_eq!(before.1, ["First: 0 Second: 0"]);
    assert!(!replacement.has_publication());

    let accepted = replacement.size(size, &source);
    assert_eq!(replacement.state(size.node), before, "foreign size batch");
    assert!(
        !replacement.has_publication(),
        "foreign size batch published"
    );
    assert!(!accepted, "foreign size batch was accepted");
    assert!(replacement
        .session()
        .base
        .image_error()
        .starts_with("image size WrongSession;"));

    let accepted = replacement.scroll(size.session, list);
    assert_eq!(replacement.state(size.node), before, "foreign scroll");
    assert!(!replacement.has_publication(), "foreign scroll published");
    assert!(!accepted, "foreign scroll was accepted");
    assert_eq!(
        replacement.session().base.image_error(),
        "invalid image scroll; report a finite offset and valid range from the current session"
    );

    assert!(replacement.size(current, &source));
    assert!(replacement.scroll(current.session, list));
    let (dimensions, edges, turns) = replacement.state(size.node);
    assert_eq!(dimensions, Some((16., 48.)));
    assert_eq!(edges, ["First: 1 Second: 0"]);
    assert!(turns > before.2);
    assert!(replacement.has_publication());
}

#[test]
fn a_self_moving_inset_reports_the_layout_refusal_after_rollback() {
    let plan = contract::compile(
        r#"component App:
  state visible = false
  action show:
    visible = true
  view:
    main width="100%" height="100%" viewport-fit="cover" position="relative":
      button "Show" testId="show" press=show
      if visible:
        view position="absolute" top="calc(var(--exact-safe-area-inset-top) + 8px)" width=80 height=40
"#,
    ).unwrap().encode();
    let mut host = Host::new(&plan, 1);
    let session = host.session();
    let engine = session.base.engine().unwrap();
    let mut sample = engine.engine.viewport_sample();
    sample.safe_area.top = 62.;
    assert_eq!(engine.engine.resize_with_sample(sample), Verdict::Idle);
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: "show".into(),
        })
        .unwrap()
    else {
        panic!("missing button");
    };
    assert!(session.post_pending(Event::Press { node }, Pending::Engine));
    let error = session.run::<0>(&mut false).unwrap_err();
    assert!(
        error.contains("layout.unstable-insets") && error.contains("padding"),
        "{error}"
    );
    assert!(!error.contains("image"));
    assert!(!host.has_publication());
}

#[cfg(exact_native)]
#[test]
fn a_refused_image_load_keeps_the_image_diagnostic() {
    let plan = contract::compile(
        r#"component App:
  state size = 50
  action loaded:
    size = 50 / (size - 50)
  view:
    column testId="first":
      image "symbol:star" load=loaded width=size height=40
"#,
    )
    .unwrap()
    .encode();
    let mut host = Host::new(&plan, 1);
    let (size, _, _) = host.shown();
    let target = Target::new(size.revision, size.node, size.generation);
    let session = host.session();
    let shown = session.base.engine().unwrap().engine.shown_identity();
    session.shown = Some(shown);
    let mut queued = false;
    assert!(unsafe {
        exact_images_native(
            (session as *mut ImageSession).cast(),
            &target,
            &shown,
            exact_core_scene::NativeEvent::Load as u32,
            0,
            ptr::null(),
            0,
            &mut queued,
        )
    });
    assert!(queued);
    assert_eq!(
        session.run::<0>(&mut false).unwrap_err(),
        "turn CommitRefused; inspect the image input and queue"
    );
    assert!(!host.has_publication());
}

#[test]
fn inset_feedback_names_the_wrapping_reader_after_rollback() {
    // At 50%, a narrow chip fits on the first line. Reading the top
    // makes it wrap. The next line has no top inset, so it fits again.
    let source = r#"component App:
  state narrow = false
  action squeeze:
    narrow = true
  view:
    main width="100%" height="100%" viewport-fit="cover" position="relative":
      row position="absolute" top=0 left=0 right=0 height=232 flex-wrap="wrap" align-items="flex-start":
        column width=(narrow ? "50%" : "0%") height=220
        column id="chip" testId="wrapping-chip" width="calc(40% + var(--exact-safe-area-inset-top) * 200)" max-width="100%" height=12
      column padding-top="var(--exact-safe-area-inset-top)" testId="settled-strip":
        button "Squeeze" testId="squeeze" press=squeeze
"#;
    let plan = contract::compile(source).unwrap().encode();
    let mut host = Host::new(&plan, 1);
    let session = host.session();
    let engine = session.base.engine().unwrap();
    let mut sample = engine.engine.viewport_sample();
    sample.safe_area.top = 62.;
    sample.safe_area.right = 17.;
    assert_eq!(engine.engine.resize_with_sample(sample), Verdict::Accepted);
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: "squeeze".into(),
        })
        .unwrap()
    else {
        panic!("missing squeeze")
    };
    host.acknowledge(1);
    for _ in 0..2 {
        let session = host.session();
        assert!(session.post_pending(Event::Press { node }, Pending::Engine));
        let error = session.run::<0>(&mut false).unwrap_err();
        assert!(error.contains("layout.unstable-insets"), "{error}");
        assert_eq!(error.matches("Reader ").count(), 1);
        assert!(!error.contains("settled-strip"));
        assert!(
            error.ends_with("Reader `wrapping-chip` top 0 → 62 pt."),
            "{error}"
        );
        assert!(!host.has_publication());
    }
    sample.safe_area.top = 0.;
    let engine = &mut host.session().base.engine().unwrap().engine;
    assert_eq!(engine.resize_with_sample(sample), Verdict::Accepted);
    host.acknowledge(1);
    let session = host.session();
    assert!(session.post_pending(Event::Press { node }, Pending::Engine));
    assert_eq!(session.run::<0>(&mut false).unwrap(), Verdict::Accepted);
    assert!(session
        .base
        .engine()
        .unwrap()
        .engine
        .inset_error()
        .is_none());
    assert!(host.has_publication());
}
