//! Parity and edge-case tests for zero-allocation CSS/JSON codecs and role CSS
//! emitters across `exact-schema` and `exact-kernel-style`.

#[path = "../../../layout/api/tests/support/allocations.rs"]
mod allocations;

use exact_kernel_style::gradient::ColorText;
use exact_kernel_style::row_json::row_json;
use exact_kernel_style::style::roles::{
    bind, parse_platform, reference_css, role, scheme_classes, theme_css, theme_property, Roles,
};
use exact_kernel_style::{
    Color, ColorValue, Dimension, Edge, LineHeight, RowValue, ShapeOutside, StyleId, Vec2,
    ViewportUnit,
};
use exact_schema::{FontFeatures, FontVariations};

#[test]
fn font_features_and_variations_round_trip_and_refusals() {
    let feats = FontFeatures::parse(
        r#"/* lead */ "tnum" on, 'cv05' 1, "liga" off, "a\"b\\" 2, "tnum" 4 /* tail */"#,
    )
    .unwrap();
    assert_eq!(feats.get(b"tnum"), Some(4));
    assert_eq!(feats.get(b"cv05"), Some(1));
    assert_eq!(feats.get(b"liga"), Some(0));
    assert_eq!(feats.get(b"a\"b\\"), Some(2));
    assert_eq!(FontFeatures::parse(&feats.css()), Some(feats));
    assert_eq!(FontFeatures::parse("  NORMAL  ").unwrap().css(), "normal");
    assert!(FontFeatures::check(r#""tnum" 999999"#).is_ok());
    assert_eq!(
        FontFeatures::parse(r#""tnum" 999999"#)
            .unwrap()
            .get(b"tnum"),
        Some(FontFeatures::MAX_VALUE)
    );
    assert!(FontFeatures::check(r#""tnum" -2"#).is_err());
    assert!(FontFeatures::check(r#""tnum" 1 2"#).is_err());

    let vars = FontVariations::parse(r#""wght" 550, 'opsz' 14.5, "GRAD" -25, "wght" 700"#).unwrap();
    assert_eq!(vars.get(b"wght"), Some(700.0));
    assert_eq!(vars.get(b"opsz"), Some(14.5));
    assert_eq!(vars.get(b"GRAD"), Some(-25.0));
    assert_eq!(vars.css(), r#""wght" 700, "opsz" 14.5, "GRAD" -25"#);
    assert_eq!(FontVariations::parse(&vars.css()), Some(vars));
}

#[test]
fn row_json_formats_all_value_kinds_and_edge_floats() {
    let mut out = String::new();
    let c1 = Color::rgba(0x0a, 0xbc, 0xde, 0xff);
    let c2 = Color::rgba(0xee, 0xdd, 0xcc, 0x80);
    let cases = [
        (StyleId::Opacity, RowValue::Number(0.0), "0"),
        (StyleId::Opacity, RowValue::Number(-0.0), "0"),
        (StyleId::Opacity, RowValue::Number(0.85), "0.85"),
        (
            StyleId::Width,
            RowValue::Dimension(Dimension::Points(16.0)),
            "16",
        ),
        (
            StyleId::Height,
            RowValue::Dimension(Dimension::Percent(50.0)),
            "\"50%\"",
        ),
        (
            StyleId::MinWidth,
            RowValue::Dimension(Dimension::Calc(100.0, -24.0)),
            "\"calc(100% - 24px)\"",
        ),
        (
            StyleId::MaxHeight,
            RowValue::Dimension(Dimension::Viewport(ViewportUnit::Dvh, 10.0)),
            "\"10dvh\"",
        ),
        (
            StyleId::PaddingTop,
            RowValue::Dimension(Dimension::Env(Edge::Top, 12.0)),
            "\"calc(env(safe-area-inset-top) + 12px)\"",
        ),
        (
            StyleId::TextColor,
            RowValue::ColorValue(ColorValue::Fixed(c1)),
            "\"#0abcde\"",
        ),
        (
            StyleId::BackgroundColor,
            RowValue::ColorValue(ColorValue::LightDark(c1, c2)),
            "\"light-dark(#0abcde, #eeddcc80)\"",
        ),
        (
            StyleId::Scale,
            RowValue::Vec2(Vec2 { x: 1.0, y: 1.5 }),
            "[1,1.5]",
        ),
        (
            StyleId::LineHeight,
            RowValue::LineHeight(LineHeight::Number(1.5)),
            "1.5",
        ),
        (
            StyleId::LineHeight,
            RowValue::LineHeight(LineHeight::Length(20.1)),
            "\"20.1px\"",
        ),
    ];
    for (id, val, expected) in cases {
        out.clear();
        row_json(id, val, &mut out);
        assert_eq!(out, expected, "{id:?}");
    }
}

#[test]
fn shape_outside_parses_case_insensitively_and_round_trips() {
    for (input, expected) in [
        ("NONE", "none"),
        (
            "INSET(10PX 20PX 30PX 40PX ROUND 8PX)",
            "inset(10px 20px 30px 40px round 8px)",
        ),
        (
            "CIRCLE(CLOSEST-SIDE AT 25% 75%)",
            "circle(closest-side at 25% 75%)",
        ),
        (
            "ELLIPSE(40PX FARTHEST-SIDE AT 100% 0%)",
            "ellipse(40px farthest-side at 100% 0%)",
        ),
        (
            "POLYGON(EVENODD, 0PX 0PX, 100% 0PX, 50% 100%)",
            "polygon(evenodd, 0px 0px, 100% 0px, 50% 100%)",
        ),
    ] {
        let parsed = ShapeOutside::parse(input).unwrap_or_else(|| panic!("parse failed: {input}"));
        assert_eq!(parsed.css(), expected, "{input}");
        assert_eq!(ShapeOutside::parse(&parsed.css()).unwrap(), parsed);
    }
    // 64-vertex polygon ceiling accepted; 65 rejected.
    let poly64 = format!(
        "polygon({})",
        (0..64)
            .map(|i| format!("{i}px {}px", (i * 3) % 64))
            .collect::<Vec<_>>()
            .join(", ")
    );
    assert!(ShapeOutside::parse(&poly64).is_some());
    let poly65 = format!(
        "polygon({})",
        (0..65)
            .map(|i| format!("{i}px {}px", (i * 3) % 64))
            .collect::<Vec<_>>()
            .join(", ")
    );
    assert!(ShapeOutside::parse(&poly65).is_none());
}

#[test]
fn roles_css_and_platform_parser_parity() {
    let c1 = Color::rgba(0x25, 0x63, 0xeb, 0xff);
    let c2 = Color::rgba(0x60, 0xa5, 0xfa, 0xff);
    let accent_id = role("AccentColor").unwrap();
    let canvas_text_id = role("CanvasText").unwrap();
    let link_id = role("LinkText").unwrap();
    let roles = Roles::new(vec![
        (accent_id, ColorValue::Fixed(c1)),
        (canvas_text_id, ColorValue::LightDark(c1, c2)),
    ]);
    let _guard = bind(&roles);

    let mut named = exact_kernel_style::generated::COLOR_ROLES[0];
    named.name = "CaféText";
    assert_eq!(theme_property(&named), "--exact-café-text");

    let css = theme_css();
    assert!(css.contains("#2563eb"), "{css}");
    assert!(css.contains("#60a5fa"), "{css}");

    let classes = vec![
        "display:flex;color-scheme:dark;gap:8px".to_string(),
        "display:flex;padding:8px".to_string(),
    ];
    let schemes = scheme_classes(&classes);
    assert_eq!(
        schemes,
        "#exact-root :is(.c1){color:var(--exact-scheme-color,currentcolor)}"
    );

    let mut ref_buf = String::new();
    reference_css(&mut ref_buf, ColorValue::Role(link_id), ColorText::Css);
    assert_eq!(
        ref_buf,
        "var(--exact-linktext, var(--exact-accent, light-dark(#0b66d6ff, #68a5feff)))"
    );

    let parsed = parse_platform("-exact-platform-color(ios labelColor, macos labelColor, #112233)");
    assert!(parsed.is_some());
    assert!(parse_platform("not-a-platform-color()").is_none());
}

#[test]
fn font_scanning_and_writing_to_a_reserved_row_allocate_nothing() {
    let mut out = String::with_capacity(64);
    let (features, calls, bytes, _) = allocations::measure(|| {
        row_json(
            StyleId::Width,
            RowValue::Dimension(Dimension::Calc(100., -12.)),
            &mut out,
        );
        FontFeatures::check(r#""tnum" +123, "c\76 05" o\66 f"#).unwrap()
    });
    assert_eq!(out, r#""calc(100% - 12px)""#);
    assert_eq!(features.get(b"cv05"), Some(0));
    assert_eq!(features.get(b"tnum"), Some(123));
    println!("font and row {calls} allocations, {bytes} bytes");
    assert_eq!(calls, 0);
}
