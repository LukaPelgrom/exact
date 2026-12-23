//! A platform can take the faces without changing layout or input (LLP 1231).
use exact_linux::Host;
use exact_scene::text::{Measurement, StyledPlatform};
use exact_scene::Kind;

const FORM: &str = r##"component App
  state saved = false
  action save
    saved = true
  view
    column padding=10 gap=10 background-color="#336699"
      input testId="name" aria-label="Name" height=40
      button "Save" testId="save" press=save height=40
      text (saved ? "Saved" : "Ready") testId="status"
"##;

#[test]
fn seeded_panel_metrics_overlap_native_rows() {
    struct Desktop;
    impl StyledPlatform for Desktop {
        fn measure(&self, _: &Measurement<'_>) -> exact_scene::Metrics {
            exact_scene::Metrics::new(70.0, 38.0, 22.0)
        }
    }
    let source = r#"component App:
  action tap:
    close()
  view:
    column:
      button press=tap appearance="none" testId="first":
        text "One"
      button press=tap appearance="none" testId="second":
        text "Two"
"#;
    let spacing = |platform: Box<dyn StyledPlatform>| {
        let plan = contract::compile(source).unwrap();
        let links = exact_core_link::dynamic_images(exact_core_plan::StyleColumn::Neutral);
        let host: Host =
            Host::boot_measured(plan, "/", (), (), (320, 200), links, platform).unwrap();
        let painted = host.stage();
        let top = |name| {
            let id = host.find(name).unwrap();
            painted
                .controls
                .iter()
                .find(|c| c.node == id)
                .unwrap()
                .rect
                .y
        };
        top("second") - top("first")
    };
    assert!(spacing(Box::new(exact_linux::font::Measurer)) < 38);
    assert_eq!(spacing(Box::new(Desktop)), 38);
}

#[test]
fn native_faces_leave_the_ground_and_the_presented_targets() {
    let mut host = Host::boot(contract::compile(FORM).unwrap(), "/", (), (), (250, 200)).unwrap();
    let button = host.find("save").unwrap();
    let field = host.find("name").unwrap();
    let normal = host.stage();
    let mut leaves = Vec::new();
    let native = host.stage_with(|id, kind, rect| {
        if kind == Kind::Box {
            return false;
        }
        leaves.push((id, kind, rect));
        true
    });
    assert_eq!(normal.visited, native.visited);
    assert_eq!(normal.controls, native.controls);
    assert_eq!(leaves.len(), 3, "the button's text belongs to its face");
    let save = normal.controls.iter().find(|c| c.node == button).unwrap();
    assert!(leaves.contains(&(button, Kind::Button, save.rect)));
    let (x, y) = (save.rect.x + 6, save.rect.y + 6);
    let at = (y * 250 + x) as usize;
    assert_eq!(native.frame.pixels[at], 0xff336699);
    assert_ne!(normal.frame.pixels[at], native.frame.pixels[at]);
    host.present(native).unwrap();
    host.pointer_down(x as f32, y as f32).unwrap();
    host.pointer_up(x as f32, y as f32).unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("status").as_deref(), Some("Saved"));
    host.enter(field, "Café".into()).unwrap();
    assert_eq!(host.field_text(field), "Café");
}

#[test]
fn seeded_double_drawing_leaves_ink_in_a_native_button() {
    let host = Host::boot(contract::compile(FORM).unwrap(), "/", (), (), (250, 200)).unwrap();
    let seeded = host.stage_with(|_, kind, _| kind != Kind::Button);
    let save = host.find("save").unwrap();
    let rect = seeded
        .controls
        .iter()
        .find(|c| c.node == save)
        .unwrap()
        .rect;
    let blank = |x: i32| seeded.frame.pixels[((rect.y + 6) * 250 + x) as usize] == 0xff336699;
    assert!(blank(rect.x - 1));
    assert!(!blank(rect.x + 6));
}

// A host with `native-fields` draws its own faces.
#[cfg(not(feature = "native-fields"))]
#[test]
fn seeded_inactive_field_labels_keep_spaces_mask_passwords_and_leave_editing_to_the_host() {
    use exact_linux::frame::Frame;
    use exact_linux::paint::{paint_native, Label, Native, Quad, Surface, View};
    use exact_scene::text::WhiteSpace;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Labels(Vec<String>);
    impl Native for Labels {
        fn label(
            &mut self,
            view: &View<'_>,
            frame: &mut Frame,
            label: Label<'_>,
            _: &mut Option<&mut Vec<Quad>>,
        ) -> bool {
            assert!(label.field(view) && !label.button);
            assert_eq!(frame.pixel(0, label.rect.y), Some(0xff00_0000));
            assert_eq!(frame.pixel(8, label.rect.y), Some(0xffff_ffff));
            assert_eq!(
                label.ink,
                if label.text == "Title" || label.text.is_empty() {
                    0x9999_99ff
                } else {
                    0x0000_00ff
                }
            );
            assert_eq!(label.white_space, WhiteSpace::Pre);
            assert_eq!(label.rect, label.clip.rect);
            assert_eq!((label.rect.x, label.rect.w), (4, 112));
            self.0.push(label.text.to_owned());
            true
        }
    }

    let source = r#"component App:
  view:
    column background-color="red":
      input testId="title" placeholder="Title" aria-label="Title" width=120 height=32
      input testId="code" type="password" aria-label="Code" width=120 height=32
"#;
    let size = (160, 80);
    let host = Host::boot(contract::compile(source).unwrap(), "/", (), (), size).unwrap();
    let title = host.find("title").unwrap();
    let code = host.find("code").unwrap();
    let mut labels = Labels::default();
    let ordinary = host.stage_native(Vec::new(), &mut labels, |_| Default::default());
    assert!(labels.0.is_empty());
    paint_native(&host.view(), Surface::default(), &mut labels);
    assert_eq!(labels.0, ["Title", ""]);
    labels.0.clear();
    let mut view = View {
        typed: &HashMap::from([(code, "abc".into())]),
        ..host.view()
    };
    let painted = paint_native(&view, Surface::default(), &mut labels);
    assert_eq!(painted.controls, ordinary.controls);
    assert_eq!(labels.0, ["Title", "***"]);
    labels.0.clear();
    let edits = HashMap::from([(title, "One  two".into()), (code, "abc".into())]);
    view.typed = &edits;
    view.focus = Some(code);
    paint_native(&view, Surface::default(), &mut labels);
    assert_eq!(labels.0, ["One  two"]);
    labels.0.clear();
    view.caret = Some(title);
    let editing = paint_native(&view, Surface::default(), &mut labels);
    assert!(labels.0.is_empty());
    assert_eq!(editing.frame, exact_linux::paint::paint(&view).frame);
}

// A host with `native-fields` draws its own faces.
#[cfg(not(feature = "native-fields"))]
#[test]
fn seeded_native_fields_keep_the_authored_frame_and_palette() {
    use exact_linux::paint::{paint_native, Label, Native, Quad, Surface, View};
    use exact_linux::Frame;

    #[derive(Default)]
    struct Labels(Vec<(String, u32)>);
    impl Native for Labels {
        fn label(
            &mut self,
            _: &View<'_>,
            _: &mut Frame,
            label: Label<'_>,
            _: &mut Option<&mut Vec<Quad>>,
        ) -> bool {
            self.0.push((label.text.to_owned(), label.ink));
            true
        }
    }

    let source = r##"component App:
  view:
    column width=120 height=128:
      textarea testId="title" appearance="none" placeholder="Title" aria-label="Title" width=120 height=32 background-color="transparent" border-width=0:
        ::placeholder:
          color="light-dark(#345678,#abcdef)"
      input testId="code" type="password" aria-label="Code" width=120 height=32 color="CanvasText" background-color="light-dark(#fedcba,#112233)" border-width=1 border-style="solid" border-color="#334455"
      input testId="plain" aria-label="Plain" width=120 height=32
      input testId="local" aria-label="Local" width=120 height=32 color-scheme="dark"
"##;
    let host = Host::boot(contract::compile(source).unwrap(), "/", (), (), (120, 128)).unwrap();
    let values = std::collections::HashMap::from(
        ["code", "plain", "local"].map(|id| (host.find(id).unwrap(), "abc".to_string())),
    );
    let view = View {
        typed: &values,
        ..host.view()
    };
    let panel = host.stage();
    assert_eq!(panel.frame.pixel(0, 8), Some(0xff00_0000));
    assert_eq!(exact_linux::paint::paint(&host.view()).frame, panel.frame);
    let hardware = host.stage_layers::<true>(Vec::new(), &mut Vec::new(), |_| Default::default());
    assert_eq!(hardware.frame, panel.frame);
    let editor = View {
        focus: host.find("title"),
        caret: host.find("title"),
        ..host.view()
    };
    let editing = paint_native(&editor, Surface::default(), &mut Labels::default());
    assert_eq!(editing.frame.pixel(4, 8), Some(0xffff_ffff));
    assert_eq!(editing.frame.pixel(5, 8), Some(0xff00_0000));
    for (dark, canvas, fill, hint, ink) in [
        (false, 0xffff_ffff, 0xfffe_dcba, 0x3456_78ff, 0x0000_00ffu32),
        (true, 0xff12_1212, 0xff11_2233, 0xabcd_efff, 0xffff_ffff),
    ] {
        let mut labels = Labels::default();
        let surface = Surface {
            dark,
            backdrop: None,
        };
        let painted = paint_native(&view, surface, &mut labels);
        assert_eq!(painted.frame.pixel(0, 8), Some(canvas));
        assert_eq!(painted.frame.pixel(8, 8), Some(canvas));
        assert_eq!(painted.frame.pixel(0, 40), Some(0xff33_4455));
        assert_eq!(painted.frame.pixel(8, 40), Some(fill));
        assert_eq!(painted.frame.pixel(0, 72), Some(ink.rotate_right(8)));
        assert_eq!(painted.frame.pixel(8, 72), Some(canvas));
        assert_eq!(painted.frame.pixel(0, 104), Some(0xffff_ffff));
        assert_eq!(painted.frame.pixel(8, 104), Some(0xff12_1212));
        assert_eq!(
            labels.0,
            [
                ("Title".into(), hint),
                ("***".into(), ink),
                ("abc".into(), ink),
                ("abc".into(), 0xffff_ffff)
            ]
        );
    }
}

#[test]
fn seeded_markdown_paints_the_line_breaks_it_measured() {
    let paint = |space: &str| {
        let source = format!(
            r#"component App:
  view:
    text "First\n\nLast" markup="markdown" white-space="{space}" width=180 height=96
"#
        );
        let plan = contract::compile(&source).unwrap();
        let mut host = Host::boot(plan, "/", (), (), (180, 96)).unwrap();
        host.frame().unwrap().pixels.clone()
    };
    let lines = paint("pre-wrap");
    assert!(lines != paint("nowrap"));
    assert!(lines == paint("normal"));
}

#[cfg(feature = "glass")]
mod glass {
    use super::Host;
    use exact_linux::paint::{paint_native, Glass, Native, Surface};

    struct Presenter(Glass);

    impl Native for Presenter {
        fn glass(&self) -> Option<Glass> {
            Some(self.0)
        }
    }

    #[test]
    fn seeded_filters_the_backdrop_inside_the_rounded_box_before_painting_children() {
        let source = r##"component App
  view
    column width=160 height=80 background-color="#000000"
      column position="absolute" left=80 width=80 height=80 background-color="#ffffff" testId="clear"
      column position="absolute" left=16 top=8 width=1 height=1 background-color="#00ff00" testId="corner"
      column position="absolute" left=16 top=8 width=128 height=64 border-radius=16 backgroundMaterial="glass" background-color="transparent"
        column width=4 height=4 position="absolute" left=64 top=16 background-color="#ff0000"
"##;
        let host = Host::boot(contract::compile(source).unwrap(), "/", (), (), (160, 80)).unwrap();
        let view = host.view();
        let render = |backdrop: Option<&str>, glass| {
            let surface = Surface {
                dark: backdrop.is_some(),
                backdrop: backdrop.map(|name| host.find(name).unwrap()),
            };
            paint_native(&view, surface, &mut Presenter(glass)).frame
        };
        let plain = exact_linux::paint::paint(&view).frame;
        let ordinary = paint_native(&view, Surface::default(), &mut |_, _, _| false);
        assert_eq!(ordinary.frame, plain);
        let glass = render(None, Glass::Filter);
        assert_eq!(plain.pixel(79, 40), Some(0xff00_0000));
        assert_eq!(plain.pixel(80, 40), Some(0xffff_ffff));
        assert_eq!(glass.pixel(80, 24), Some(0xffff_0000));
        assert_eq!(glass.pixel(16, 8), Some(0xff00_ff00));
        assert_eq!(glass.pixel(79, 7), plain.pixel(79, 7));
        let channel = |x| glass.pixel(x, 40).unwrap() & 255;
        assert!(channel(79) > 64 && channel(80) < 192);
        assert_eq!((channel(20), channel(138)), (0, 255));

        let corner = render(Some("corner"), Glass::Filter);
        assert_eq!(corner.pixel(16, 8), Some(0));
        assert_eq!(corner.pixel(79, 40), glass.pixel(79, 40));

        let disabled = render(None, Glass::Canvas);
        assert_eq!(disabled.pixel(79, 40), Some(0xffff_ffff));
        assert_eq!(disabled.pixel(80, 24), Some(0xffff_0000));
        let fallback = render(Some("clear"), Glass::Filter);
        assert_eq!(fallback.pixel(79, 40), Some(0xff12_1212));
        assert_eq!(fallback.pixel(80, 40), Some(0xff12_1212));
        assert_eq!(fallback.pixel(80, 7), Some(0));
    }

    #[test]
    fn seeded_samples_current_native_ink_without_a_box_fill() {
        use exact_linux::frame::{Grid, SQUARE};
        use exact_linux::paint::{Label, Quad, View};
        use exact_linux::Frame;

        struct Ink(u32);
        impl Native for Ink {
            fn glass(&self) -> Option<Glass> {
                Some(Glass::Filter)
            }

            fn grid(&self) -> Grid {
                Grid::new((24, 20), (36, 30))
            }

            fn label(
                &mut self,
                _: &View<'_>,
                frame: &mut Frame,
                label: Label<'_>,
                _: &mut Option<&mut Vec<Quad>>,
            ) -> bool {
                let grid = self.grid();
                frame.fill(grid.rect(label.rect), SQUARE, grid.clip(label.clip), self.0);
                true
            }
        }
        let source = r##"component App
  view
    column width=24 height=20 background-color="#ffffff"
      text "I" width=12 height=20
      column position="absolute" width=24 height=20 backgroundMaterial="glass"
"##;
        let host = Host::boot(contract::compile(source).unwrap(), "/", (), (), (24, 20)).unwrap();
        let surface = Surface::default();
        let view = host.view();
        for (ink, expected) in [(0x000000ff, 0xff808080), (0xff0000ff, 0xffff8080)] {
            let frame = paint_native(&view, surface, &mut Ink(ink)).frame;
            assert_eq!(frame.pixel(0, 0), Some(expected));
            assert_eq!(frame.pixel(35, 29), Some(expected));
        }
    }

    #[test]
    fn seeded_layers_tint_fill_and_border_over_the_filter_or_canvas() {
        let source = r##"component App
  view
    column width=24 height=20 background-color="#000000"
      column width=12 height=20 background-color="#ffffff"
      column position="absolute" width=24 height=20 backgroundMaterial="glass" -exact-glass-tint="light-dark(#ff000080,#0000ff80)" background-color="#00ff0080" border="1px solid green"
"##;
        let host = Host::boot(contract::compile(source).unwrap(), "/", (), (), (24, 20)).unwrap();
        // Half green over half red or blue, on grey ink or the local canvas.
        for (glass, dark, expected) in [
            (Glass::Filter, false, 0xff60a020),
            (Glass::Filter, true, 0xff20a060),
            (Glass::Canvas, false, 0xff7fbf3f),
            (Glass::Canvas, true, 0xff048444),
        ] {
            let surface = Surface {
                dark,
                backdrop: None,
            };
            let frame = paint_native(&host.view(), surface, &mut Presenter(glass)).frame;
            assert_eq!(frame.pixel(0, 0), Some(0xff008000));
            assert_eq!(frame.pixel(1, 1), Some(expected));
            assert_eq!(frame.pixel(22, 18), Some(expected));
        }
    }

    #[test]
    fn seeded_ignores_empty_cells_at_a_rounded_parent_clip() {
        let source = r##"component App
  view
    column width=192 height=192 background-color="#000000"
      column position="absolute" width=24 height=24 testId="outside"
      column position="absolute" left=28 top=28 width=1 height=1 background-color="#ffffff"
      column position="absolute" width=192 height=192 border-radius=96 overflow="hidden"
        column width=192 height=192 backgroundMaterial="glass"
"##;
        let host = Host::boot(contract::compile(source).unwrap(), "/", (), (), (192, 192)).unwrap();
        let surface = Surface {
            backdrop: Some(host.find("outside").unwrap()),
            dark: false,
        };
        // The corner cell lies outside the circle. The white dot just inside
        // the next cell should disappear into black, even beside that empty cell.
        let view = host.view();
        assert_eq!(
            exact_linux::paint::paint(&view).frame.pixel(28, 28),
            Some(0xffffffff)
        );
        let frame = paint_native(&view, surface, &mut Presenter(Glass::Filter)).frame;
        assert_eq!(frame.pixel(23, 23), Some(0));
        assert_eq!(frame.pixel(28, 28), Some(0xff000000));
    }

    #[test]
    fn seeded_clipping_one_more_pixel_keeps_the_visible_glass_cells_in_place() {
        let render = |left: i32| {
            let source = format!(
                r##"component App
  view
    column width=72 height=24 overflow="hidden"
      column position="absolute" left={left} width=72 height=24 background-color="#000000"
        column position="absolute" left=48 width=24 height=24 background-color="#ffffff"
        column position="absolute" width=72 height=24 backgroundMaterial="glass"
"##
            );
            let host =
                Host::boot(contract::compile(&source).unwrap(), "/", (), (), (72, 24)).unwrap();
            let surface = Surface::default();
            let frame = paint_native(&host.view(), surface, &mut Presenter(Glass::Filter)).frame;
            [36, 47, 48, 59].map(|x| frame.pixel(left + x, 12).unwrap() & 255)
        };
        // Moving the first cell out of view leaves two complete cells.
        let edge = render(-24);
        assert!(edge[1] > 64 && edge[2] < 192);
        assert_eq!(render(-23), edge);
    }
}
