//! The boxes of a video, a canvas, a web view, an `svg` and controls: parts that have a size
//! without boxes in them. The expected sizes are those Chromium and Firefox agree on.
use exact_core::{
    layout_seam::{Constraints, LayoutKind},
    style_ir::{
        literal::{value, Literal},
        CalcExpr, Selector, StyleIr, StyleOperand, StylePropId, StyleRule, StyleSite, StyleValue,
    },
    CoreSession,
};
use LayoutKind::*;
use StylePropId as P;

type Style<'a> = &'a [(P, &'a str)];
const HALF_AND_5: &str = "calc(50% + 5px)";
const ROW: (P, &str) = (P::DISPLAY, "flex");

/// The width and height of `part`, the first child of the last of `parents`, in a document
/// `width` wide. Each parent holds the next, and `after` is as wide as given and does not shrink.
fn size(width: i32, parents: &[Style<'_>], part: (LayoutKind, Style<'_>), after: &str) -> [f32; 2] {
    let site = |style: Style<'_>| {
        let rules = style.iter().map(|&(property, css)| StyleRule {
            selector: Selector::default(),
            specificity: 0,
            order: 0,
            property,
            operand: StyleOperand::Value(match css {
                HALF_AND_5 => StyleValue::Calc(CalcExpr {
                    length: 5 * 64,
                    basis_points: 5_000,
                }),
                _ => css
                    .parse()
                    .ok()
                    .and_then(|n| value(property, Literal::Number(n)))
                    .or_else(|| value(property, Literal::Str(css)))
                    .unwrap_or_else(|| panic!("{css}")),
            }),
        });
        StyleSite::new(StyleIr::compile(&rules.collect::<Vec<_>>()).unwrap())
    };
    let mut s = CoreSession::new(1);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let part = s
        .turn(|t| {
            let mut add = |parent, kind, style| {
                let space = Constraints::new(width * 64, 400 * 64);
                t.layout_node("", parent, kind, space, site(style))
            };
            let mut parent = None;
            for style in parents {
                parent = Some(add(parent, Container, style)?);
            }
            let id = add(parent, part.0, part.1)?;
            if !after.is_empty() {
                add(parent, Container, &[(P::WIDTH, after), (P::SHRINK, "0")])?;
            }
            Ok(id)
        })
        .unwrap();
    let rect = s.reader().get(part).unwrap().layout.unwrap().rect;
    [rect.width, rect.height].map(|v| v as f32 / 64.)
}

/// A percentage width would make its least contribution zero (CSS Sizing 3 §5.2.2). Without
/// one, it is the width.
#[test]
fn a_video_and_a_web_view_hold_a_row_open() {
    for part in [Video, WebView, Svg] {
        assert_eq!(size(150, &[&[ROW], &[]], (part, &[]), ""), [300., 150.]);
        let least = size(90, &[], (part, &[(P::WIDTH, "min-content")]), "");
        assert_eq!(least, [300., 150.], "{part:?}");
    }
}

/// A canvas has the ratio of its natural size, 300 by 150, and a row does not shrink it to nothing.
#[test]
fn a_canvas_keeps_its_ratio() {
    let canvas = |style| size(300, &[&[]], (Canvas, style), "");
    assert_eq!(canvas(&[]), [300., 150.]);
    assert_eq!(canvas(&[(P::MAX_WIDTH, "20px")]), [20., 10.]);
    assert_eq!(canvas(&[(P::HEIGHT, "20px")]), [40., 20.]);
    assert_eq!(canvas(&[(P::ASPECT_RATIO, "16 / 9")]), [300., 168.75]);
    assert_eq!(canvas(&[(P::PAD_LEFT, "2px")]), [302., 150.]);
    let auto = [(P::WIDTH, "10px"), (P::ASPECT_RATIO, "auto 3 / 2")];
    assert_eq!(canvas(&auto), [10., 5.]);
    let row = |style| size(240, &[&[ROW]], (Canvas, style), "300px");
    assert_eq!(row(&[(P::WIDTH, "120px")]), [120., 60.]);
    assert_eq!(row(&[(P::MAX_WIDTH, "50px")]), [50., 25.]);
    assert_eq!(row(&[(P::FLEX_BASIS, "0px")]), [300., 150.]);
}

/// A percentage width makes a control's least contribution zero, as it does an image's
/// (CSS Sizing 3 §5.2.2).
#[test]
fn a_control_as_wide_as_its_box_does_not_widen_it() {
    for part in [Range, Field, TextArea, Select, File] {
        let full = (part, &[(P::WIDTH, "100%")][..]);
        assert_eq!(size(20, &[&[ROW], &[]], full, "")[0], 20., "{part:?}");
        let wider = (part, &[(P::WIDTH, "110%")][..]);
        assert_eq!(size(20, &[&[ROW]], wider, "")[0], 20., "{part:?}");
    }
}

/// The percentage of a `calc()` resolves against zero in that contribution, and its pixels stay.
#[test]
fn a_control_shrinks_to_the_pixels_of_its_width() {
    for part in [Range, Field, Select, File] {
        let sum = (part, &[(P::WIDTH, HALF_AND_5)][..]);
        assert_eq!(size(40, &[&[ROW]], sum, "300px")[0], 5., "{part:?}");
        assert_eq!(size(40, &[&[ROW], &[]], sum, "")[0], 25., "{part:?}");
    }
}

/// What overflows an `svg` is clipped and a `textarea` scrolls, so neither has an automatic
/// minimum (CSS Flexbox 1 §4.5).
#[test]
fn an_svg_and_a_text_area_shrink_in_a_row_and_a_column() {
    for part in [Svg, TextArea] {
        let row = size(20, &[&[ROW]], (part, &[]), "");
        assert_eq!(row[0], 20., "{part:?}");
        let column = [ROW, (P::FLEX_DIRECTION, "column"), (P::HEIGHT, "5px")];
        assert_eq!(size(20, &[&column], (part, &[]), "")[1], 5., "{part:?}");
    }
    let visible = [(P::OVERFLOW_X, "visible"), (P::OVERFLOW_Y, "visible")];
    assert_eq!(size(20, &[&[ROW]], (Svg, &visible), ""), [300., 150.]);
}

/// A video's ratio gives it no width of its own. The minimum a row gives it is the width it
/// would have there without one: the row's (CSS Flexbox 1 §4.5).
#[test]
fn a_video_with_a_ratio_does_not_collapse_in_a_row() {
    let ratio = (P::ASPECT_RATIO, "2 / 1");
    let check = |part, width, style: (P, &str), expected| {
        let style = [style, ratio, (P::ALIGN_SELF, "flex-start")];
        assert_eq!(size(width, &[&[ROW]], (part, &style), "300px"), expected);
    };
    check(Video, 240, (P::WIDTH, "120px"), [120., 60.]);
    check(Video, 100, (P::WIDTH, "120px"), [100., 50.]);
    check(Video, 240, (P::FLEX_BASIS, "0px"), [240., 120.]);
    check(WebView, 240, (P::WIDTH, "120px"), [120., 60.]);
}

/// A control has the automatic minimum a box with content has: a ratio does not make it
/// narrower than its own width, nor shorter than its own height unless its box sets that
/// (CSS Sizing 4 §5.1).
#[test]
fn a_ratio_does_not_make_a_control_narrower_than_its_content() {
    let ratio = |ratio| (P::ASPECT_RATIO, ratio);
    let low = [(P::HEIGHT, "9px"), ratio("1 / 1")];
    assert_eq!(size(300, &[&[]], (Checkbox, &low), ""), [13., 9.]);
    assert_eq!(
        size(300, &[&[(P::DISPLAY, "grid")]], (Checkbox, &low), ""),
        [13., 9.]
    );
    let narrow = [(P::WIDTH, "10px"), ratio("2 / 1")];
    assert_eq!(size(300, &[&[]], (Checkbox, &narrow), ""), [10., 13.]);
    let column = [ROW, (P::FLEX_DIRECTION, "column")];
    let narrow = [(P::MAX_WIDTH, "10px"), ratio("2 / 1")];
    assert_eq!(size(300, &[&column], (Checkbox, &narrow), ""), [10., 5.]);
    // A text area scrolls, so it has none.
    assert_eq!(size(300, &[&[]], (TextArea, &low), ""), [9., 9.]);
}

/// A block that aligns its boxes gives a video with only a ratio the width it would fill.
#[test]
fn a_video_with_a_ratio_does_not_collapse_in_a_block_that_centers() {
    let ratio = (P::ASPECT_RATIO, "2 / 1");
    for align in ["center", "start", "end"] {
        let block: Style<'_> = &[(P::JUSTIFY_ITEMS, align)];
        let video = |style: Style<'_>| size(300, &[block], (Video, style), "");
        assert_eq!(video(&[ratio]), [300., 150.], "{align}");
        assert_eq!(video(&[ratio, (P::MAX_WIDTH, "100px")]), [100., 50.]);
    }
}
