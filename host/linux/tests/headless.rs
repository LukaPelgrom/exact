//! CPU exports from one Contract session (LLP 1231 D2).
use exact_linux::headless::{Picture, Session};

const PAGE: &str = r##"component App
  state currentFrame = 0
  action seek(n: number)
    currentFrame = n
  view
    column width="100%" height="100%" background-color=(currentFrame == 3 ? "#143659" : "#badeff")
      text `${currentFrame}`
"##;

#[test]
fn seeded_first_input_and_later_frames_pair_pixels_with_their_own_tree() {
    // The opening revision still awaits presentation when the first input arrives.
    let mut movie = Session::compile(PAGE, (48, 24)).unwrap();
    let mut still = Session::compile(PAGE, (48, 24)).unwrap();
    let first = movie.render_frame("seek", 3).unwrap();
    assert_eq!((first.width, first.height), (48, 24));
    assert_eq!(first.pixels.len(), 48 * 24);
    assert_eq!(first.pixels[48 * 24 - 1], 0xff143659);
    let tree = first.tree().unwrap();
    assert_eq!(tree[0].frame, (0., 0., 48., 24.));
    assert_eq!(tree[0].children[0].name, "3");
    let revision = first.revision;
    let storage = first.pixels.as_ptr();

    let repeated = movie.render().unwrap();
    assert_eq!(repeated.revision, revision);
    assert_eq!(repeated.pixels.as_ptr(), storage);
    let next = movie.render_frame("seek", 0).unwrap();
    assert!(next.revision > revision);
    assert_eq!(next.pixels.last(), Some(&0xffbadeff));
    let initial = still.render().unwrap();
    assert_eq!(initial.tree().unwrap()[0].children[0].name, "0");
    assert_eq!(next.tree().unwrap(), initial.tree().unwrap());
    assert_eq!(next.pixels, initial.pixels);
    assert_eq!(tree[0].children[0].name, "3");
}

#[test]
fn seeded_missing_or_malformed_image_never_becomes_a_blank_still() {
    let source = "component App\n  view\n    image \"tile\" width=2 height=1 aria-label=\"Tile\"\n";
    let mut session = Session::compile(source, (2, 1)).unwrap();
    let tile = |pixels| Picture {
        width: 2,
        height: 1,
        pixels,
    };
    assert!(session.render().err().unwrap().contains("tile"));
    assert!(session.set_image("tile", tile(vec![0])).is_err());
    let picture = tile(vec![0x56789aff, 0x00000080]);
    session.set_image("tile", picture.clone()).unwrap();
    let pixels = session.render().unwrap().pixels;
    assert_eq!(pixels, [0xff56789a, 0xff7f7f7f]);
    let storage = pixels.as_ptr();
    session.set_image("tile", picture).unwrap();
    assert_eq!(session.render().unwrap().pixels.as_ptr(), storage);
    session.set_image("unused", tile(vec![0, 0])).unwrap();
    assert_eq!(session.render().unwrap().pixels.as_ptr(), storage);
    session.set_image("tile", tile(vec![0, 0])).unwrap();
    assert_eq!(session.render().unwrap().pixels, [0xffffffff; 2]);
}

#[test]
fn seeded_invalid_size_and_action_fail_with_a_remedy() {
    for size in [(0, 1), (1, 0), (u32::MAX, 2), (4096, 4097)] {
        assert!(Session::compile(PAGE, size)
            .err()
            .unwrap()
            .contains("pixels"));
    }
    let mut session = Session::compile(PAGE, (48, 24)).unwrap();
    let error = session.render_frame("missing", 3).err().unwrap();
    assert!(
        error.contains("missing") && error.contains("number"),
        "{error}"
    );
    assert_eq!(
        session.render().unwrap().tree().unwrap()[0].children[0].name,
        "0"
    );
}

fn refuses(source: &str, reason: &str) {
    let error = Session::compile(source, (48, 24)).err().unwrap_or_default();
    assert!(
        error.contains(reason) && error.contains("headless"),
        "{source} expected {reason}, got {error:?}"
    );
}

#[test]
fn seeded_unpainted_nodes_and_unsupported_styles_fail_at_compile_time() {
    for (element, reason) in [
        ("dialog\n      text \"Open\"", "dialog"),
        ("button \"OK\"", "Control"),
        (
            "column display=\"none\"\n      image \"missing\"",
            "display",
        ),
        (
            "text \"Hi\" display=(active ? \"flex\" : \"none\")",
            "display",
        ),
        ("text \"A B C D E\" text-align=\"justify\"", "text-align"),
        ("column overflow-y=\"scroll\"", "overflow-y"),
        ("column overflow-x=\"auto\"", "overflow-x"),
        ("view appearance=\"auto\"", "appearance"),
        ("view column-count=2", "column-count"),
        ("view position=\"sticky\"", "position"),
        ("column border=\"1px dashed #000000\"", "solid"),
    ] {
        refuses(
            &format!("component App\n  state active = true\n  view\n    {element}\n"),
            reason,
        );
    }
}

#[test]
fn seeded_border_choices_must_all_be_paintable() {
    let source = r#"component App
  state active = true
  action seek(n: number)
    active = n == 0
  view
    column width=8 height=8 border-style=(active ? "solid" : "none") border-width=1 border-color="red"
"#;
    refuses(&source.replace("none", "dashed"), "solid");
    let mut movie = Session::compile(source, (8, 8)).unwrap();
    assert_eq!(movie.render().unwrap().pixels[0], 0xffff0000);
    assert_eq!(movie.render_frame("seek", 1).unwrap().pixels[0], 0xffffffff);
}

#[test]
fn seeded_standalone_templates_cannot_depend_on_host_services() {
    for (declaration, reason) in [
        ("  state saved = 0 persist", "persist"),
        (
            "  action show\n    openURL(\"https://example.org\")",
            "command",
        ),
        (
            "  state n = 0\n  action tick\n    n = n + 1\n  task boot mount\n    after(300, tick)",
            "timer",
        ),
    ] {
        refuses(
            &format!("component App\n{declaration}\n  view\n    text \"Frame\"\n"),
            reason,
        );
    }
    refuses(
        "routes nav\n  home \"/\"\n  notfound\ncomponent App\n  view\n    text top(nav).name\n",
        "routes",
    );
    refuses(
        r#"source read() -> string
  url "https://example.org/read"
component App
  resource data = read() as shape string else empty()
  view
    text data
"#,
        "source",
    );
}

#[test]
fn seeded_only_the_requested_frame_needs_a_picture() {
    let source = r#"component App
  state currentFrame = 0
  action seek(n: number)
    currentFrame = n
  view
    image (currentFrame == 0 ? "opening" : "title") width=1 height=1
"#;
    let mut session = Session::compile(source, (1, 1)).unwrap();
    let title = Picture {
        width: 1,
        height: 1,
        pixels: vec![0x123456ff],
    };
    session.set_image("title", title).unwrap();
    assert_eq!(
        session.render_frame("seek", 4).unwrap().pixels,
        [0xff123456]
    );
    assert!(session
        .render_frame("seek", 0)
        .err()
        .unwrap()
        .contains("opening"));
    assert!(session.render().is_err());
    assert_eq!(
        session.render_frame("seek", 2).unwrap().pixels,
        [0xff123456]
    );
}

#[test]
fn seeded_unsupported_glyph_is_never_exported_as_a_question_mark() {
    let mut session =
        Session::compile("component App\n  view\n    text \"Café\"\n", (60, 32)).unwrap();
    let error = session.render().err().unwrap();
    assert!(error.contains('é') && error.contains("image"), "{error}");
}

#[test]
fn seeded_glyph_check_follows_bitmap_whitespace_processing() {
    let render = |space: &str, separator: &str| {
        let source =
            format!("component App\n  view\n    text \"A{separator}B\" white-space=\"{space}\"\n");
        Session::compile(&source, (32, 24))
            .unwrap()
            .render()
            .map(|f| f.pixels.to_vec())
    };
    for mode in ["pre", "pre-wrap"] {
        for separator in ["\t", "\r"] {
            assert!(render(mode, separator).is_err_and(|e| e.contains("glyph")));
        }
    }
    for mode in ["normal", "nowrap", "pre-line"] {
        assert_eq!(
            render(mode, "\t\r\x0c").unwrap(),
            render(mode, " ").unwrap()
        );
    }
}

#[test]
fn seeded_templates_cannot_read_unavailable_geometry_or_time() {
    for (expression, reason) in [
        ("measure(\"tile\").width", "measure"),
        ("frame(\"tile\").width", "frame()"),
        ("performanceNow()", "performanceNow"),
    ] {
        let source = format!(
            r#"component App
  state size = 7
  action seek(n: number)
    size = {expression} + n
  view
    view id="tile" width=size height=1
"#
        );
        refuses(&source, reason);
    }
    refuses(
        "component App\n  view\n    text performanceNow().toString()\n",
        "performanceNow",
    );
}
