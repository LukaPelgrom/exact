use exact_android::{launch_urls, FixedMeasure, Session};
use exact_engine_api::{SafeAreaInsets, Viewport};
use exact_scene::flag;

#[path = "../compile/child_order.rs"]
mod child_order;

mod wire;

const LIST_APP: &str = r##"
type Row = {
  id: string,
  title: string,
}

source fetchRows() -> Row[200]:
  url "http://127.0.0.1:8787/rows"

component App:
  resource rows = fetchRows() as shape Row[200] else empty()
  state taps = 0

  action bump:
    taps = taps + 1

  view:
    column width="100%" height="100%" background-color="#ffffff":
      button press=bump testId="bump-btn":
        text `Taps: ${taps}` testId="tap-count"
      list virtualized=true flex=1 min-height=0 width="100%" estimated-item-height=48 testId="main-list":
        for row in rows key=row.id:
          column width="100%" height=48 padding=8 testId=`row-${row.id}`:
            text row.title font-size=14 color="#0f172a"
"##;

fn compile_plan(source: &str) -> Vec<u8> {
    contract::compile(source)
        .expect("compile contract")
        .encode()
}

fn read_u32(bytes: &[u8], off: &mut usize) -> u32 {
    let v = u32::from_le_bytes(bytes[*off..*off + 4].try_into().unwrap());
    *off += 4;
    v
}

fn read_u64(bytes: &[u8], off: &mut usize) -> u64 {
    let v = u64::from_le_bytes(bytes[*off..*off + 8].try_into().unwrap());
    *off += 8;
    v
}

#[test]
fn plain_labels_select_android_typography_without_a_font_or_line_height() {
    for (style, typography) in [
        (r#"white-space="nowrap""#, true),
        ("line-clamp=1", true),
        (r#"text-decoration="line-through""#, true),
        (r#"text-decoration-line="underline""#, true),
        (r#"text-decoration="none""#, false),
        (r#"text-decoration-line=(on ? "underline" : "none")"#, true),
    ] {
        let source =
            format!("component App:\n  state on = false\n  view:\n    text \"a label\" {style}\n");
        let plan = contract::compile(&source).unwrap();
        assert_eq!(
            exact_core_link::plan_uses_android_typography(&plan),
            typography,
            "{style}"
        );
        assert!(!exact_core_link::plan_uses_paragraphs(&plan), "{style}");
    }
}

#[test]
fn alphabetic_end_uses_the_last_visible_baseline() {
    let source = r#"component App:
  view:
    column text-box-edge="text alphabetic":
      view position="relative" width=320 height=180:
        view position="absolute" left=0 right=0 top=160 height=1 background-color="blue" testId="rule"
        text "Daily goal" position="absolute" left=112 right=112 bottom=20 font-size="28px" text-align="center" text-box="trim-end text alphabetic" testId="caption"
        text "74" position="absolute" left=8 width=96 bottom=20 font-size="28px" text-align="center" text-box="trim-end text alphabetic" testId="number"
      text "Daily goal" width=160 font-size=40 testId="plain"
      text "Daily goal" width=160 font-size=40 text-box-trim="trim-end" testId="wrapped"
      text "Daily goal" width=240 font-size=40 text-box-trim="trim-end" testId="wide"
      text "Daily goal" width=96 font-size=40 text-box-trim="trim-end" line-clamp=2 testId="limited"
"#;
    let mut session = Session::boot(
        &compile_plan(source),
        1,
        Viewport {
            width: 390.,
            height: 844.,
            font: 16.,
        },
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = wire::Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    let frame = |id| mirror.nodes[&mirror.by_test_id(id).unwrap()].frame;
    let trim = cfg!(any(exact_text_box, not(exact_native)));
    // FixedMeasure puts the first baseline at the font size and advances 1.25 em.
    let rule = frame("rule")[1];
    assert_eq!(rule, 160.);
    for (id, baseline) in [("caption", 28. + 35.), ("number", 28.)] {
        let [_, top, width, height] = frame(id);
        assert_eq!(width, 96.);
        assert_eq!(top + height, rule);
        assert_eq!(top + baseline, if trim { rule } else { rule - 7. }, "{id}");
    }
    let descent = if trim { 10. } else { 0. };
    for (id, height) in [
        ("plain", 100.),
        ("wrapped", 100. - descent),
        ("wide", 50. - descent),
        ("limited", 100. - descent),
    ] {
        assert_eq!(frame(id)[3], height, "{id}");
    }
}

#[cfg(exact_typography)]
#[test]
fn spacing_and_decoration_reach_the_canvas_and_clear_on_style_only_updates() {
    let plan = compile_plan(
        r#"component App:
  state styled = true
  action clear:
    styled = false
  view:
    column:
      text("SPACED OUT", font-size=18, letter-spacing=(styled ? 6 : 0), line-clamp=2)
      text "Old price" text-decoration="line-through"
      text "Sale" text-decoration-line=(styled ? "underline" : "none")
      button("Clear", press=clear, letter-spacing=-0.5)
"#,
    );
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 16.,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut mirror = wire::Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    let text = find_text_node(&session, "SPACED OUT").unwrap();
    let price = find_text_node(&session, "Old price").unwrap();
    let sale = find_text_node(&session, "Sale").unwrap();
    let caption = find_text_node(&session, "Clear").unwrap();
    let button = mirror.nodes[&caption].parent;
    assert_eq!(mirror.nodes[&text].letter_spacing, 6.);
    assert_eq!(mirror.nodes[&text].max_lines, 2);
    assert_eq!(mirror.nodes[&caption].letter_spacing, -0.5);
    let (strike, underline) = if cfg!(exact_text_decoration) {
        (8, 4)
    } else {
        (0, 0)
    };
    assert_eq!(mirror.nodes[&price].text_flags & 0x0c, strike);
    assert_eq!(mirror.nodes[&sale].text_flags & 0x0c, underline);
    let rev = session.snapshot().header.revision;
    assert!(session.press(rev, button, mirror.nodes[&button].generation, 1));
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_eq!(mirror.nodes[&text].letter_spacing, 0.);
    assert_eq!(mirror.nodes[&sale].text_flags & 0x0c, 0);
}

#[cfg(exact_typography)]
#[test]
fn line_limits_set_the_frame_and_keep_the_full_label() {
    let source = r#"component App:
  view:
    column:
      text "A line with enough words to wrap over several rows." width=160 font-size=16 line-height="24px" white-space="nowrap" text-overflow="ellipsis" overflow="hidden" testId="nowrap"
      text "A line with enough words to wrap over several rows." width=160 font-size=16 line-height="24px" testId="normal"
      text "A line with enough words to wrap over several rows." width=160 font-size=16 line-height="24px" line-clamp=1 testId="clamp"
      text "A line with enough words to wrap over several rows." width=160 font-size=16 line-height="24px" line-clamp=2 text-overflow="ellipsis" testId="two"
      text "A line with enough words to wrap over several rows." width=160 font-size=16 line-height="24px" white-space="nowrap" overflow="hidden" testId="clip"
"#;
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session = Session::boot(
        &compile_plan(source),
        1,
        viewport,
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = wire::Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    for (id, height, flags, lines) in [
        ("nowrap", 24.0, 0xc0, 1),
        ("normal", 72.0, 0, 0),
        ("clamp", 24.0, 0xc0, 1),
        ("two", 48.0, 0x80, 2),
        ("clip", 24.0, 0x40, 1),
    ] {
        let node = &mirror.nodes[&mirror.by_test_id(id).unwrap()];
        assert_eq!(&node.frame[2..], &[160.0, height], "{id}");
        assert_eq!(node.text_flags & 0xc0, flags, "{id}");
        assert_eq!(node.max_lines, lines, "{id}");
        assert_eq!(
            node.text,
            "A line with enough words to wrap over several rows."
        );
    }
}

#[cfg(exact_typography)]
#[test]
fn single_line_labels_shrink_next_to_an_icon() {
    let source = r#"component App:
  view:
    row width=200:
      view width=40 height=24 flex-shrink=0
      text "A line with enough words to wrap over several rows." font-size=16 line-height="24px" line-clamp=1 testId="title"
"#;
    let mut session = Session::boot(
        &compile_plan(source),
        1,
        exact_engine_api::DEFAULT_VIEWPORT,
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut mirror = wire::Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    let title = &mirror.nodes[&mirror.by_test_id("title").unwrap()];
    assert_eq!(title.frame, [40.0, 0.0, 160.0, 24.0]);
    assert_eq!(title.text_flags & 0xc0, 0xc0);
}

#[test]
fn mounted_text_publishes_its_changed_test_id() {
    let plan = compile_plan(
        r#"component App:
  state step = 0
  action change:
    step = step + 1
  view:
    column padding=80 gap=40:
      text (step > 0 ? "New" : "Old") testId=(step == 0 ? "before" : step == 2 ? "" : "after")
      button "Change" press=change testId="change" height=64
"#,
    );
    let mut session = Session::boot(
        &plan,
        1,
        exact_engine_api::DEFAULT_VIEWPORT,
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    let text = scene.by_test_id("before").unwrap();
    let generation = scene.nodes[&text].generation;
    assert_eq!(scene.nodes[&text].text, "Old");
    let button = scene.by_test_id("change").unwrap();
    let button_generation = scene.nodes[&button].generation;
    for (time, expected) in [(1, "after"), (2, ""), (3, "after")] {
        assert!(session.press(scene.revision, button, button_generation, time));
        let bytes = session.take_delta().expect("identifier update");
        let delta = scene.apply(bytes);
        assert!(session.acknowledge_in_flight());
        assert!(!delta.whole);
        if time > 1 {
            assert_eq!(delta.encoded, 1, "only the identifier changed");
        }
        let node = &scene.nodes[&text];
        assert_eq!(node.generation, generation);
        assert_eq!(node.text, "New");
        assert_eq!(node.test_id, expected);
    }
    assert!(session.press(scene.revision, button, button_generation, 4));
    assert!(
        session.take_delta().is_none(),
        "unchanged text and identifier"
    );
}

#[test]
fn boots_preloads_delivers_and_publishes_incremental_deltas() {
    let plan = compile_plan(LIST_APP);
    let urls = launch_urls(&plan, "/");
    assert_eq!(urls, vec!["http://127.0.0.1:8787/rows".to_string()]);

    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();

    let whole = session
        .take_and_acknowledge_delta()
        .expect("initial whole snapshot")
        .to_vec();
    let mut off = 0;
    let rev1 = read_u64(&whole, &mut off);
    let _gen1 = read_u32(&whole, &mut off);
    assert_eq!(whole[off], 1, "first revision is whole");
    assert!(rev1 >= 1);

    let reqs = session.take_http_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, "http://127.0.0.1:8787/rows");

    let rows: Vec<String> = (1..=120)
        .map(|i| format!(r#"{{"id":"r-{i}","title":"Item #{i}"}}"#))
        .collect();
    let body = format!("[{}]", rows.join(",")).into_bytes();
    assert!(session.complete_http(
        reqs[0].id,
        200,
        vec![("content-type".into(), "application/json".into())],
        body,
        10,
    ));

    let after_http = session
        .take_and_acknowledge_delta()
        .expect("delta after HTTP reply")
        .to_vec();
    let mut off = 0;
    let rev2 = read_u64(&after_http, &mut off);
    let _gen2 = read_u32(&after_http, &mut off);
    assert_eq!(after_http[off], 0, "second revision is incremental delta");
    assert!(rev2 > rev1);

    let list_id = session
        .roots()
        .iter()
        .copied()
        .find_map(|root| find_scroll(session.snapshot(), root))
        .expect("virtualized list mounted");
    assert!(session.scroll(list_id, 1.0, 15));
    let _ = session.take_and_acknowledge_delta();
    let quiet = session.quiet_interval(list_id);
    assert!(
        quiet.is_some_and(|(lo, hi)| lo < hi),
        "virtualized list exposes non-empty quiet scroll interval: {quiet:?}"
    );

    assert!(session.scroll(list_id, 1200.0, 20));
    let scrolled = session
        .take_and_acknowledge_delta()
        .expect("delta after scroll beyond quiet interval");
    assert_eq!(scrolled[12], 0, "scroll produces incremental delta");
}

fn find_scroll(snap: &exact_scene::Snapshot, id: u32) -> Option<u32> {
    let item = snap.item(id)?;
    if item.node.flags & flag::SCROLLS != 0 {
        return Some(id);
    }
    for &c in &item.children {
        if let Some(found) = find_scroll(snap, c) {
            return Some(found);
        }
    }
    None
}

const DECLARATIVE_MODAL_APP: &str = r##"
routes nav
  notes "/" NotesList
    compose "/notes/new" modal Compose
    note "/notes/:id: uint" NoteDetail
  redirect "/n/:id: uint" -> note status=301
  notfound NotFound

component App
  action openCompose
    nav = push(nav, "/notes/new")
  action openNote
    nav = push(nav, path("note", 7))
  action resetHome
    nav = reset(nav, "/")
  view
    column width="100%" height="100%" background-color="#ffffff"
      button press=openCompose testId="open-compose"
        text "Compose"
      button press=openNote testId="open-note"
        text "Open 7"
      button press=resetHome testId="reset-home"
        text "Reset"
      outlet

component NotesList
  view
    text "Notes Home" testId="notes-home"

component Compose
  view
    text "Compose Modal" testId="compose-modal"

component NoteDetail
  props
    id: number
  view
    text `Note ${id}` testId="note-detail"

component NotFound
  view
    text "404"
"##;

fn find_text_in(snap: &exact_scene::Snapshot, id: u32, needle: &str) -> Option<u32> {
    if let Some((_, text)) = snap.row::<exact_scene::Text>(id) {
        if text.as_str() == needle {
            return Some(id);
        }
    }
    let item = snap.item(id)?;
    for &c in &item.children {
        if let Some(found) = find_text_in(snap, c, needle) {
            return Some(found);
        }
    }
    None
}

fn find_text_node(session: &Session, needle: &str) -> Option<u32> {
    session
        .roots()
        .iter()
        .copied()
        .find_map(|root| find_text_in(session.snapshot(), root, needle))
}

#[test]
fn every_published_sibling_rank_selects_child_order() {
    use exact_core_engine::{CoreEngine, HostInputs};
    use exact_engine_api::{Engine, Measurement, Metrics, StyledPlatform};

    struct Fixed;
    impl StyledPlatform for Fixed {
        fn measure(&self, _: &Measurement<'_>) -> Metrics {
            Metrics::new(40., 16., 12.)
        }
    }

    // Exercise publication directly so the test also runs without Android presenters.
    let check = |child: &str, popover: &str| {
        let source = format!(
            "component App:\n  view:\n    column:\n      {child}{popover}\n      text \"Next\"\n"
        );
        let plan = contract::compile(&source).unwrap();
        let host = HostInputs {
            column: exact_core_plan::StyleColumn::Web,
            viewport: exact_engine_api::DEFAULT_VIEWPORT,
            platform: Box::new(Fixed),
        };
        let mut engine = CoreEngine::new(&plan, 1, host).unwrap();
        engine.open("/").unwrap();
        let revision = engine.take_revision().unwrap().unwrap();
        let ranked = revision.stacking.iter().any(|row| row.rank != 0);
        assert!(ranked || !popover.is_empty(), "missing rank for {child}");
        assert!(
            !ranked || child_order::needs_child_order(&plan),
            "{child}{popover}"
        );
    };
    for child in [
        r#"view position="relative""#,
        r#"view position="absolute""#,
        r#"view position="sticky" top=0"#,
        "view z-index=3",
        "view opacity=0.9",
        r#"view translate="2px 0px""#,
        "view scale=1",
        #[cfg(exact_android_canvas)]
        r#"view rotate="0deg""#,
        r#"view backgroundMaterial="glass""#,
        "canvas",
        r#"image "symbol:star""#,
        #[cfg(exact_canvas_images)]
        r##"image "assets/photo.png" -exact-tint-color="#ff0000""##,
    ] {
        check(child, "");
        check(child, r#" popover="auto""#);
    }
    // Contract forbids popover on a native button.
    check(r#"button "OK" buttonStyle="glass""#, "");
    check(r#"button "OK" buttonStyle="filled" disabled=true"#, "");
}

#[test]
fn a_positioned_child_paints_above_an_in_flow_sibling_without_z_index() {
    let plan = compile_plan(
        r#"component App:
  view:
    column:
      view position="absolute" testId="front" width=20 height=20
      view testId="back" width=20 height=20
"#,
    );
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 16.,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_eq!(scene.painted(), session.snapshot().paint_order());
    assert_eq!(scene.painted().last().copied(), scene.by_test_id("front"));
    assert_eq!(scene.reachable().last().copied(), scene.by_test_id("back"));
}

#[test]
fn sibling_paint_order_changes_without_reordering_accessibility() {
    let plan = compile_plan(
        r#"component App:
  state raised = true
  action swap:
    raised = !raised
  view:
    column:
      row:
        view testId="badge" width=20 height=20 z-index=(raised ? 2 : "auto")
        view width=20 height=20
      view position="relative" width=240 height=160:
        button testId="red" aria-label="Red" press=swap position="absolute" top=0 left=0 width=160 height=100 z-index=(raised ? 2 : 1)
        button testId="blue" aria-label="Blue" press=swap position="absolute" top=40 left=60 width=160 height=100 z-index=1
"#,
    );
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 16.,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut scene = wire::Mirror::default();
    for (step, top) in ["red", "blue", "red"].into_iter().enumerate() {
        let update = scene.apply(&session.take_and_acknowledge_delta().unwrap());
        assert_eq!(update.whole, step == 0);
        let badge = scene.by_test_id("badge").unwrap();
        assert_eq!(
            session
                .snapshot()
                .row::<exact_scene::PaintOrder>(badge)
                .is_some(),
            top == "red",
            "auto removes the flex item's rank"
        );
        assert_eq!(scene.reachable(), session.snapshot().all_reading_order());
        let painted = scene.painted();
        assert_eq!(painted, session.snapshot().paint_order());
        let hit = *painted.last().unwrap();
        assert_eq!(scene.nodes[&hit].test_id, top);
        if step < 2 {
            assert!(session.press(
                update.revision,
                hit,
                scene.nodes[&hit].generation,
                step as u64 + 1
            ));
        }
    }
}

#[cfg(exact_native)]
#[test]
fn a_box_with_a_press_handler_accepts_input_until_disabled() {
    let plan = compile_plan(
        r#"
component App
  state saved = false
  action save
    saved = true
  view
    column
      box role="button" press=save disabled=saved
        text "Save"
      box role="button"
        text "Label"
      text (saved ? "Done" : "Pending")
"#,
    );
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    session.take_and_acknowledge_delta().unwrap();
    let parent = |label| {
        let text = find_text_node(&session, label).unwrap();
        session.snapshot().parent(text).unwrap()
    };
    let save = parent("Save");
    let label = parent("Label");
    assert_eq!(
        session.snapshot().tier(save, exact_scene::Host::Uikit),
        Some(exact_scene::Tier::View)
    );
    let press = |session: &mut Session, id, now| {
        let snapshot = session.snapshot();
        session.press(
            snapshot.header.revision,
            id,
            snapshot.item(id).unwrap().node.generation,
            now,
        )
    };
    assert!(!press(&mut session, label, 1));
    assert!(press(&mut session, save, 2));
    session.take_and_acknowledge_delta().unwrap();
    assert!(find_text_node(&session, "Done").is_some());
    assert!(!press(&mut session, save, 3));
}

#[test]
fn a_native_button_measures_its_title_again_when_pressed() {
    let plan = compile_plan(
        r#"component App:
  state saved = false
  action save:
    saved = true
  view:
    row:
      button press=save:
        text (saved ? "OK" : "Save changes to workspace")
      button press=save aria-label="Archive":
        text "Hidden" display="none"
"#,
    );
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut mirror = wire::Mirror::default();
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    let extra = find_text_node(&session, "Hidden").unwrap();
    assert_ne!(mirror.nodes[&extra].flags & wire::COVERED, 0);
    let rev = session.snapshot().header.revision;
    let caption = find_text_node(&session, "Save changes to workspace").unwrap();
    assert_eq!(mirror.nodes[&caption].flags & wire::COVERED, 0);
    let button = session.snapshot().parent(caption).unwrap();
    let owner = session.snapshot().item(button).unwrap().node;
    assert!(owner.width > 160.0);
    assert_eq!(session.snapshot().item(caption).unwrap().node.width, 0.0);
    assert!(session.press(rev, button, owner.generation, 1));
    mirror.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_ne!(mirror.nodes[&extra].flags & wire::COVERED, 0);
    assert_eq!(mirror.nodes[&extra].frame[2], 0.0);
    assert_eq!(find_text_node(&session, "OK"), Some(caption));
    assert!(session.snapshot().item(button).unwrap().node.width < owner.width);
}

#[test]
fn declarative_modal_and_reset_routes_publish_and_toggle_inert_entries() {
    let plan = compile_plan(DECLARATIVE_MODAL_APP);
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();

    let whole = session
        .take_and_acknowledge_delta()
        .expect("initial whole snapshot")
        .to_vec();
    let mut off = 0;
    let rev = read_u64(&whole, &mut off);
    assert_eq!(whole[12], 1, "first revision is whole");
    assert!(
        find_text_node(&session, "Notes Home").is_some(),
        "initial home route mounts"
    );

    let compose_text = find_text_node(&session, "Compose").expect("compose button text");
    let compose_btn = session
        .snapshot()
        .parent(compose_text)
        .expect("compose button parent");
    let compose_gen = session
        .snapshot()
        .item(compose_btn)
        .unwrap()
        .node
        .generation;
    assert!(session.press(rev, compose_btn, compose_gen, 10));
    let modal_delta = session
        .take_and_acknowledge_delta()
        .expect("modal push delta")
        .to_vec();
    assert_eq!(modal_delta[12], 0, "modal push publishes incremental delta");
    assert!(
        find_text_node(&session, "Compose Modal").is_some(),
        "modal route mounts"
    );

    // Back dismisses the modal back to Notes Home.
    assert!(session.back(20), "back failed: {:?}", session.last_error());
    let back_delta = session
        .take_and_acknowledge_delta()
        .expect("modal back delta")
        .to_vec();
    let mut off = 0;
    let rev = read_u64(&back_delta, &mut off);
    assert_eq!(back_delta[12], 0, "back publishes incremental delta");
    assert!(
        find_text_node(&session, "Compose Modal").is_none(),
        "back removes modal route"
    );
    assert!(
        find_text_node(&session, "Notes Home").is_some(),
        "home route remains mounted after modal dismiss"
    );

    // Push typed uint detail route `/notes/7`, then reset back to `/`.
    let open_text = find_text_node(&session, "Open 7").expect("open button text");
    let open_btn = session
        .snapshot()
        .parent(open_text)
        .expect("open button parent");
    let open_gen = session.snapshot().item(open_btn).unwrap().node.generation;
    assert!(session.press(rev, open_btn, open_gen, 30));
    let detail_delta = session
        .take_and_acknowledge_delta()
        .expect("detail push delta")
        .to_vec();
    let mut off = 0;
    let rev = read_u64(&detail_delta, &mut off);
    assert!(
        find_text_node(&session, "Note 7").is_some(),
        "typed uint detail route renders parsed id"
    );

    let reset_text = find_text_node(&session, "Reset").expect("reset button text");
    let reset_btn = session
        .snapshot()
        .parent(reset_text)
        .expect("reset button parent");
    let reset_gen = session.snapshot().item(reset_btn).unwrap().node.generation;
    assert!(session.press(rev, reset_btn, reset_gen, 40));
    let _ = session.take_and_acknowledge_delta().expect("reset delta");
    assert!(
        find_text_node(&session, "Note 7").is_none(),
        "reset removes detail route"
    );
    assert!(
        find_text_node(&session, "Notes Home").is_some(),
        "reset restores home route"
    );
}

#[cfg(exact_native)]
#[test]
fn closing_press_checks_the_live_button_and_publishes_the_edits() {
    let plan = compile_plan(
        r#"component App
  state edits = 0
  state value = ""
  state marked = 0
  action edit(next: string)
    value = next
    edits = edits + 1
  action mark
    marked = edits
  view
    main
      input value=value input=edit aria-label="Field"
      if value != "gone"
        button press=mark disabled=(value == "off")
          text "Mark"
      text `${edits}:${marked}:${value}`
"#,
    );
    let viewport = Viewport {
        width: 390.,
        height: 844.,
        font: 16.,
    };
    for (last, accepted, expected) in [
        ("off", false, "3:0:off"),
        ("gone", false, "3:0:gone"),
        ("on", true, "3:3:on"),
    ] {
        let mut session =
            Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
        session.take_and_acknowledge_delta().unwrap();
        let scene = session.snapshot();
        let revision = scene.header.revision;
        let field = scene
            .reading_order()
            .into_iter()
            .find(|&id| scene.item(id).unwrap().node.flags & flag::EDITABLE != 0)
            .unwrap();
        let field_gen = scene.item(field).unwrap().node.generation;
        let button = scene
            .parent(find_text_node(&session, "Mark").unwrap())
            .unwrap();
        let button_gen = scene.item(button).unwrap().node.generation;
        for text in ["a", "ab", last] {
            assert!(session.text(revision, field, field_gen, text.into(), 10));
        }
        assert_eq!(
            session.press(revision, button, button_gen, 11),
            accepted,
            "{last}"
        );
        assert_eq!(session.snapshot().header.revision, revision);
        session
            .take_and_acknowledge_delta()
            .expect("publish the edits even after a refused press");
        assert!(find_text_node(&session, expected).is_some(), "{expected}");
        assert!(session.take_and_acknowledge_delta().is_none());
    }
}

#[cfg(exact_typography)]
#[test]
fn pre_text_remeasures_when_android_wraps_at_a_narrower_width() {
    let plan = compile_plan(
        r#"component App:
  view:
    column width="100%":
      text "Several words" font-size=16 line-height="24px" white-space="pre" testId="pre"
"#,
    );
    let viewport = |width| Viewport {
        width,
        height: 844.0,
        font: 16.0,
    };
    let insets = SafeAreaInsets::default();
    let mut session = Session::boot(&plan, 1, viewport(160.0), insets, FixedMeasure).unwrap();
    let mut mirror = wire::Mirror::default();
    for (step, (width, height)) in [(160.0, 24.0), (48.0, 72.0), (160.0, 24.0)]
        .into_iter()
        .enumerate()
    {
        if step != 0 {
            assert!(session.resize(viewport(width), insets, step as u64));
        }
        mirror.apply(&session.take_and_acknowledge_delta().unwrap());
        let node = &mirror.nodes[&mirror.by_test_id("pre").unwrap()];
        assert_eq!(&node.frame[2..], &[width, height]);
    }
}

#[cfg(exact_native)]
fn toggle_frames(style: &str) -> [wire::Node; 3] {
    let plan = compile_plan(&format!(
        r#"component App:
  state on = true
  action toggle:
    on = !on
  view:
    main width="100%" height="100%" viewport-fit="cover" testId="box" {style}:
      button "Toggle" press=toggle testId="toggle"
"#
    ));
    let viewport = exact_engine_api::DEFAULT_VIEWPORT;
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let mut scene = wire::Mirror::default();
    std::array::from_fn(|step| {
        if step != 0 {
            let id = scene.by_test_id("toggle").unwrap();
            assert!(session.press(scene.revision, id, scene.nodes[&id].generation, step as u64));
        }
        let delta = scene.apply(&session.take_and_acknowledge_delta().unwrap());
        assert_eq!(delta.whole, step == 0);
        scene.nodes[&scene.by_test_id("box").unwrap()].clone()
    })
}

#[test]
#[cfg(exact_native)]
fn status_style_reaches_the_window_without_a_fill_change() {
    let frames = toggle_frames(r#"status-bar-style=(on ? "light-content" : "dark-content")"#);
    let icons = frames.map(|n| n.light_icons);
    assert_eq!(icons, [Some(true), Some(false), Some(true)]);
}

#[test]
#[cfg(exact_native)]
fn outer_shadow_changes_without_a_fill_change() {
    let frames = toggle_frames(r##"box-shadow=(on ? "0 12px 22px #06445AC0" : "none")"##);
    let expected = Some(([0., 12., 22., 0.], 0xc006445a));
    assert_eq!(frames.map(|n| n.shadow), [expected, None, expected]);
}

#[test]
#[cfg(all(exact_native, exact_scene_admission))]
fn local_scheme_updates_auto_icons_and_shadow_ink() {
    let frames = toggle_frames(
        r#"color-scheme=(on ? "dark" : "light") status-bar-style="auto" box-shadow="0 0 0 6px light-dark(#123456,#abcdef)""#,
    );
    let paint = |dark, ink| (Some(dark), Some(([0., 0., 0., 6.], ink)));
    let dark = paint(true, 0xffabcdef);
    assert_eq!(
        frames.map(|n| (n.light_icons, n.shadow)),
        [dark, paint(false, 0xff123456), dark]
    );
}

#[path = "session/scheme.rs"]
mod scheme;
