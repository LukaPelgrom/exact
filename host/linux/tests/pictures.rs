//! Pictures an app gives for the scene's images (LLP 1231 D9).
mod support;
use exact_linux::frame::{Clip, Grid, SQUARE};
use exact_linux::paint::{paint_native, Native, Surface};
use exact_linux::{Frame, Host, Key, Picture, Rect};
use std::cell::RefCell;
use std::rc::Rc;

const PAGE: &str = r#"component App
  state shown = true
  action hide
    shown = false
  view
    column
      if shown
        image "scope" width=8 height=4 aria-label="Scope"
      button press=hide aria-keyshortcuts="x" appearance="none"
        text "Hide"
"#;

const BLACK: u32 = 0x0000_00ff;
const GREY: u32 = 0x8080_80ff;
const CLEAR: u32 = 0;

/// What the app has to give, and each source it was asked for.
#[derive(Default)]
struct Drawn {
    next: Option<Picture>,
    asked: Vec<String>,
}

fn boot(page: &str) -> (Host, Rc<RefCell<Drawn>>) {
    let plan = contract::compile(page).unwrap_or_else(|e| panic!("{e:?}"));
    let mut host: Host = Host::boot(plan, "/", (), (), support::SMALL).unwrap();
    let drawn = Rc::new(RefCell::new(Drawn::default()));
    let app = drawn.clone();
    host.pictures_with(Box::new(move |source| {
        let mut drawn = app.borrow_mut();
        drawn.asked.push(source.to_string());
        drawn.next.take()
    }));
    (host, drawn)
}

/// Four pixels by two: the image's box is eight by four, so each covers two by two.
fn picture(pixels: [u32; 8]) -> Picture {
    Picture {
        width: 4,
        height: 2,
        pixels: pixels.to_vec(),
    }
}

fn at(host: &mut Host, x: i32, y: i32) -> u32 {
    host.settle().unwrap();
    host.frame().unwrap().pixel(x, y).unwrap() & 0x00ff_ffff
}

#[test]
fn an_image_shows_the_picture_given_for_its_source() {
    let (mut host, drawn) = boot(PAGE);
    assert_eq!(drawn.borrow().asked, ["scope"]);
    assert_eq!(at(&mut host, 0, 0), 0xff_ffff, "no picture yet: the ground");
    drawn.borrow_mut().next = Some(picture([
        BLACK, GREY, CLEAR, BLACK, GREY, BLACK, BLACK, CLEAR,
    ]));
    let mut row = |y| [0, 1, 2, 3, 4, 5, 6, 7].map(|x| at(&mut host, x, y));
    let (black, grey, white) = (0x00_0000, 0x80_8080, 0xff_ffff);
    let top = [black, black, grey, grey, white, white, black, black];
    let bottom = [grey, grey, black, black, black, black, white, white];
    assert_eq!(row(0), top);
    assert_eq!(row(1), top, "each pixel covers two rows");
    assert_eq!(row(3), bottom);
    assert_eq!(at(&mut host, 8, 0), white, "outside the image");
}

#[test]
#[cfg(feature = "smooth-pictures")]
fn seeded_still_provider_filters_coverage_before_opacity_and_keeps_the_crop() {
    let (mut host, _) = boot(
        r#"component App
  view
    column
      image "scope" width=5 height=3 object-fit="fill" aria-label="Wide"
      column width=3 height=3 overflow="hidden"
        image "scope" width=5 height=3 object-fit="fill" aria-label="Cut"
      image "scope" width=3 height=1 opacity=0.5 object-fit="fill" aria-label="Half"
      image "scope" width=2 height=1 aria-label="Exact"
      image "scope" width=1 height=1 object-fit="fill" aria-label="Small"
"#,
    );
    let provide = || {
        Some(Picture {
            width: 2,
            height: 1,
            pixels: vec![0xff00_00ff, 0x00ff_0000],
        })
    };
    host.smooth_pictures_with(Box::new(move |_| provide()));
    let frame = host.frame().unwrap();
    let pixel = |x, y| frame.pixel(x, y).unwrap() & 0xff_ffff;
    assert_eq!(pixel(0, 0), 0xff_0000);
    assert_eq!(pixel(2, 1), 0xff_7f7f);
    assert_eq!(pixel(4, 2), 0xff_ffff);
    for x in 0..3 {
        assert_eq!(pixel(x, 4), pixel(x, 1));
    }
    assert_eq!(pixel(3, 4), 0xff_ffff);
    assert_eq!(pixel(1, 6), 0xff_bfbf);
    assert_eq!([pixel(0, 7), pixel(1, 7)], [0xff_0000, 0xff_ffff]);
    assert_eq!(pixel(0, 8), 0xff_7f7f);
    let mut expected = frame.pixels.clone();
    host.pictures_with(Box::new(move |_| provide()));
    assert_eq!(at(&mut host, 2, 1), 0xff_0000);
    if !cfg!(feature = "smooth-view-pictures") {
        expected.clone_from(&host.frame().unwrap().pixels);
    }
    let view = host.view();
    let native = paint_native(&view, Surface::default(), &mut |_, _, _| false);
    assert_eq!(native.frame.pixels, expected);
    assert_eq!(exact_linux::paint::paint(&view).frame.pixels, expected);
}

#[test]
#[cfg(feature = "smooth-pictures")]
fn seeded_still_provider_blends_both_axes_inside_a_rounded_mask() {
    const TILE: [[u32; 2]; 2] = [[0xff00_00ff, 0x00ff_00ff], [0x0000_ffff, BLACK]];
    let (mut host, _) = boot(
        r#"component App
  view
    column
      image "scope" width=7 height=5 object-fit="fill" border-radius=2 aria-label="Corners"
      image "scope" width=9 height=5 object-fit="fill" aria-label="Wider"
      image "scope" width=7 height=7 object-fit="fill" aria-label="Taller"
"#,
    );
    host.smooth_pictures_with(Box::new(|_| {
        Some(Picture {
            width: 2,
            height: 2,
            pixels: TILE.concat(),
        })
    }));
    let frame = host.frame().unwrap();
    let pixel = |x, y| frame.pixel(x, y).unwrap() & 0xff_ffff;
    assert_eq!(pixel(0, 0), 0xff_ffff);
    assert_eq!(pixel(3, 0), 0x80_8000);
    assert_eq!(pixel(0, 2), 0x80_0080);
    assert_eq!(pixel(3, 2), 0x40_4040);
    assert_eq!(pixel(6, 2), 0x00_8000);
    assert_eq!(pixel(3, 4), 0x00_0080);
    assert_eq!(pixel(6, 4), 0xff_ffff);

    // The centre output pixel covers eight rows and columns. A transparent
    // blue centre leaves three quarters of the opaque red square visible.
    host.smooth_pictures_with(Box::new(|_| {
        let mut pixels = vec![0xff00_00ff; 56 * 40];
        for row in pixels.chunks_mut(56).skip(18).take(4) {
            row[26..30].fill(0x0000_ff00);
        }
        Some(Picture {
            width: 56,
            height: 40,
            pixels,
        })
    }));
    let frame = host.frame().unwrap();
    assert_eq!(frame.pixel(3, 2), Some(0xffff_4040));
    assert_eq!(frame.pixel(2, 2), Some(0xffff_0000));
    // Either axis below eight keeps the bilinear taps inside the hole.
    assert_eq!(frame.pixel(4, 7), Some(0xffff_ffff));
    assert_eq!(frame.pixel(3, 13), Some(0xffff_ffff));

    // The first visible pixel on the rounded top row spans a 16 by 16
    // tile. A grid that always rounds ties up sees only black.
    host.smooth_pictures_with(Box::new(|_| {
        let mut pixels = vec![BLACK; 112 * 80];
        for (y, row) in pixels.chunks_exact_mut(112).take(16).enumerate() {
            for (x, pixel) in row[16..32].iter_mut().enumerate() {
                *pixel = TILE[y % 2][x % 2];
            }
        }
        // At nine pixels wide, two cell centres land on mirrored edges
        // at source columns 7 and 105.
        for row in pixels.chunks_exact_mut(112).skip(16).take(16) {
            row[6] = 0xffff_ffff;
            row[105] = 0xffff_ffff;
        }
        Some(Picture {
            width: 112,
            height: 80,
            pixels,
        })
    }));
    let frame = host.frame().unwrap();
    let row = [0, 1, 2].map(|x| frame.pixel(x, 0).unwrap() & 0xff_ffff);
    assert_eq!(row, [0xff_ffff, 0x40_4040, 0x00_0000]);
    assert_eq!(frame.pixel(0, 6), Some(0xff20_2020));
    assert_eq!(frame.pixel(8, 6), Some(0xff20_2020));
}

#[test]
fn the_same_picture_fits_each_box_and_stays_inside_it() {
    let (mut host, drawn) = boot(
        r#"component App
  view
    column
      image "scope" width=4 height=4 object-fit="contain" aria-label="Contain"
      image "scope" width=2 height=2 object-fit="cover" aria-label="Cover"
      image "scope" width=8 height=6 object-fit="scale-down" aria-label="Scale down"
      image "scope" width=2 height=4 object-fit="none" aria-label="None"
      image "scope" width=2 height=1 object-fit="scale-down" aria-label="Shrink"
      column width=3 height=4 overflow="hidden"
        image "scope" width=4 height=4 object-fit="cover" border-radius=2 aria-label="Round"
      image "scope" width=4 height=4 border="1px solid red" border-radius=3 aria-label="Framed"
"#,
    );
    let stripes = [GREY, BLACK, BLACK, GREY, GREY, BLACK, BLACK, GREY];
    drawn.borrow_mut().next = Some(picture(stripes));
    let (black, grey, white) = (0x00_0000, 0x80_8080, 0xff_ffff);
    host.settle().unwrap();
    let frame = host.frame().unwrap();
    let row = |y| [0, 1, 2, 3].map(|x| frame.pixel(x, y).unwrap() & 0x00ff_ffff);
    assert_eq!(row(0), [white; 4]);
    assert_eq!(row(1), [grey, black, black, grey]);
    assert_eq!(row(3), [white; 4]);
    assert_eq!(row(4), [black, black, white, white]);
    assert_eq!(row(8), [white, white, grey, black]);
    assert_eq!(row(12), [white; 4]);
    assert_eq!(row(13), [black, black, white, white]);
    assert_eq!(row(16), [grey, black, white, white]);
    assert_eq!(row(17), [white, black, black, white]);
    assert_eq!(row(18), [black, black, black, white]);
    assert_eq!(row(23), [0xff0000, grey, black, black]);
}

#[test]
fn seeded_scaled_picture_meets_its_border_inside_a_rounded_parent() {
    struct Scaled;
    impl Native for Scaled {
        fn grid(&self) -> Grid {
            Grid::new((4, 4), (5, 5))
        }
    }
    let (mut host, drawn) = boot(
        r#"component App
  view
    column width=6 height=8 border-radius=3 overflow="hidden"
      image "scope" width=8 height=6 border="1px solid red" border-radius=2 aria-label="Scope"
"#,
    );
    drawn.borrow_mut().next = Some(picture([BLACK; 8]));
    host.settle().unwrap();
    let frame = paint_native(&host.view(), Surface::default(), &mut Scaled).frame;
    let row = |y| [0, 1, 2, 3, 4, 5, 6, 7, 8].map(|x| frame.pixel(x, y).unwrap() & 0x00ff_ffff);
    let (red, black, white) = (0xff_0000, 0, 0xff_ffff);
    // At 125% the outer radius rounds to three pixels and the left border to one.
    assert_eq!(
        row(1),
        [white, red, black, black, black, black, black, white, white]
    );
    assert_eq!(
        row(2),
        [red, black, black, black, black, black, black, black, white]
    );
}

#[test]
fn wide_border_and_picture_stay_inside_the_outer_curve() {
    let (mut host, drawn) = boot(
        r#"component App
  view
    image "scope" width=2 height=10 border-right="8px solid red" border-radius=5 aria-label="Scope"
"#,
    );
    drawn.borrow_mut().next = Some(picture([BLACK; 8]));
    host.settle().unwrap();
    let frame = host.frame().unwrap();
    let row = |y| [0, 1, 2, 3].map(|x| frame.pixel(x, y).unwrap() & 0x00ff_ffff);
    let (red, black, white) = (0xff_0000, 0, 0xff_ffff);
    assert_eq!(row(0), [white, white, white, red]);
    assert_eq!(row(4), [black, black, red, red]);
}

#[test]
fn picture_alpha_combines_with_each_box_and_its_parent() {
    let (mut host, drawn) = boot(
        r#"component App
  view
    column
      image "ink" width=4 height=2 opacity=0 aria-label="Hidden"
      column opacity=0.5
        image "ink" width=4 height=2 aria-label="Half"
        image "ink" width=4 height=2 opacity=0.5 aria-label="Quarter"
      image "ink" width=4 height=2 aria-label="Full"
"#,
    );
    drawn.borrow_mut().next = Some(picture([0x0000_0080; 8]));
    let pixels = [0, 2, 4, 6].map(|y| at(&mut host, 0, y));
    assert_eq!(pixels, [0xff_ffff, 0xbf_bfbf, 0xdf_dfdf, 0x7f_7f7f]);
}

#[test]
fn a_bad_picture_cannot_overflow_its_cover_box() {
    let (mut host, drawn) = boot(
        r#"component App
  view
    image "scope" width=4 height=4 object-fit="cover" aria-label="Cover"
"#,
    );
    drawn.borrow_mut().next = Some(Picture {
        width: u32::MAX,
        height: 1,
        pixels: vec![BLACK],
    });
    assert_eq!(at(&mut host, 0, 0), 0xff_ffff);
}

#[test]
fn a_new_picture_replaces_the_last_and_none_keeps_it() {
    let (mut host, drawn) = boot(PAGE);
    drawn.borrow_mut().next = Some(picture([BLACK; 8]));
    assert_eq!(at(&mut host, 0, 0), 0x00_0000);
    assert!(!host.stale());
    host.settle().unwrap();
    assert!(!host.stale(), "nothing new was given: no frame is due");
    assert_eq!(at(&mut host, 0, 0), 0x00_0000, "the last picture stays");
    drawn.borrow_mut().next = Some(picture([GREY; 8]));
    host.settle().unwrap();
    assert!(host.stale(), "a new picture is to be shown");
    assert_eq!(at(&mut host, 0, 0), 0x80_8080);
}

#[test]
fn a_picture_goes_with_its_image() {
    let (mut host, drawn) = boot(PAGE);
    drawn.borrow_mut().next = Some(picture([BLACK; 8]));
    assert_eq!(at(&mut host, 0, 0), 0x00_0000);
    host.key(Key::Named("x")).unwrap();
    host.frame().unwrap();
    let asked = drawn.borrow().asked.len();
    host.settle().unwrap();
    assert_eq!(drawn.borrow().asked.len(), asked, "no requests after hide");
}

/// The image was eight by four: a picture one pixel different must show, so a painter
/// that drew the first picture again is refused.
#[test]
fn seeded_a_picture_one_pixel_different_is_seen() {
    let (mut host, drawn) = boot(PAGE);
    drawn.borrow_mut().next = Some(picture([BLACK; 8]));
    host.settle().unwrap();
    let first = host.frame().unwrap().pixels.clone();
    let mut next = [BLACK; 8];
    next[7] = GREY;
    drawn.borrow_mut().next = Some(picture(next));
    host.settle().unwrap();
    let second = &host.frame().unwrap().pixels;
    let changed = first.iter().zip(second).filter(|(a, b)| a != b).count();
    assert_eq!(changed, 4, "one picture pixel covers two rows and columns");
}

#[test]
fn current_color_follows_each_image_through_a_change_of_ink() {
    let (mut host, drawn) = boot(
        r##"component App
  state next = false
  action change
    next = !next
  view
    column
      image "dot" width=8 height=4 color=(next ? "blue" : "red") -exact-tint-color="currentColor" testId="first"
      image "dot" width=8 height=4 color="light-dark(#222222, #eeeeee)" -exact-tint-color="currentColor" testId="second"
      image "photo" width=8 height=4 color="red" testId="photo"
      button press=change aria-keyshortcuts="x" appearance="none"
        text "Change"
"##,
    );
    let ink = |host: &Host| {
        ["first", "second", "photo"].map(|id| host.companion().nodes[&host.find(id).unwrap()].tint)
    };
    drawn.borrow_mut().next = Some(picture([GREY; 8]));
    let pair = Some([0x2222_22ff, 0xeeee_eeff]);
    assert_eq!(at(&mut host, 0, 0), 0x80_8080);
    assert_eq!(ink(&host), [Some([0xff00_00ff; 2]), pair, None]);
    host.key(Key::Named("x")).unwrap();
    assert_eq!(at(&mut host, 0, 0), 0x80_8080);
    assert_eq!(ink(&host), [Some([0x0000_ffff; 2]), pair, None]);
}

#[test]
fn clipped_picture_keeps_its_source_coordinates() {
    let image = picture([
        BLACK, GREY, CLEAR, 0xff000080, GREY, CLEAR, BLACK, 0x008800ff,
    ]);
    let area = Rect::snap(1., 1., 9., 6.);
    let clip = Clip {
        rect: area,
        round: Some((area, [(3, 3); 4])),
    };
    let mut actual = Frame::new(11, 8, 0xffffffff);
    let mut expected = actual.clone();
    actual.pixels.truncate(1);
    actual.picture(&image, Rect::snap(10., 0., 12., 8.), clip);
    assert_eq!(
        actual.pixels.len(),
        1,
        "a hidden picture keeps the solid ground"
    );
    actual.picture(&image, Rect::snap(-2., 0., 12., 8.), clip);
    for (i, colour) in image.pixels.into_iter().enumerate() {
        let cell = Rect::snap((i % 4 * 3) as f32 - 2., (i / 4 * 4) as f32, 3., 4.);
        expected.fill(cell, SQUARE, clip, colour);
    }
    assert_eq!(actual, expected);
}
