//! Parity and edge-case regression tests for CSS gradient and shadow parsing,
//! formatting, and ramp resolution hot paths.

use exact_kernel_style::gradient::{refused_function, split_top, BackgroundImage, StopUnit};
use exact_kernel_style::style::{BoxShadows, TextShadow};

#[test]
fn gradient_parse_format_and_ramp_parity() {
    let cases = [
        ("none", "none"),
        ("  NONE  ", "none"),
        (
            "LINEAR-GRADIENT(TO BOTTOM RIGHT, #112233 0%, #445566 50%, #778899 100%)",
            "linear-gradient(to bottom right, #112233ff 0%, #445566ff 50%, #778899ff 100%)",
        ),
        (
            "repeating-linear-gradient(45DEG, #ff0000 0PX, #00ff00 12PX, #0000ff 24PX)",
            "repeating-linear-gradient(45deg, #ff0000ff 0px, #00ff00ff 12px, #0000ffff 24px)",
        ),
        (
            "linear-gradient(in oklch longer hue to right, #ff0000, #0000ff)",
            "linear-gradient(90deg in oklch longer hue, #ff0000ff 0%, #0000ffff 100%)",
        ),
        (
            "linear-gradient(to left in oklab, transparent, light-dark(#111, #eee))",
            "linear-gradient(270deg in oklab, #00000000 0%, light-dark(#111111ff, #eeeeeeff) 100%)",
        ),
        (
            "radial-gradient(CIRCLE CLOSEST-SIDE AT TOP LEFT, #000 10%, #fff 90%)",
            "radial-gradient(circle closest-side at 0% 0%, #000000ff 10%, #ffffffff 90%)",
        ),
        (
            "radial-gradient(120% 80% AT 25PX 75%, #123456, #abcdef)",
            "radial-gradient(ellipse 120% 80% at 25px 75%, #123456ff 0%, #abcdefff 100%)",
        ),
        (
            "conic-gradient(FROM 0.25TURN AT CENTER BOTTOM, #f00 0DEG, #0f0 180DEG, #00f 1TURN)",
            "conic-gradient(from 90deg at 50% 100%, #ff0000ff 0%, #00ff00ff 50%, #0000ffff 100%)",
        ),
        (
            "linear-gradient(red, blue), radial-gradient(circle 40px, #fff, #000), conic-gradient(#111, #999)",
            "linear-gradient(180deg, #ff0000ff 0%, #0000ffff 100%), radial-gradient(circle 40px at 50% 50%, #ffffffff 0%, #000000ff 100%), conic-gradient(from 0deg at 50% 50%, #111111ff 0%, #999999ff 100%)",
        ),
    ];

    for (input, expected) in cases {
        let parsed = BackgroundImage::check(input).unwrap_or_else(|e| panic!("{input}: {e}"));
        assert_eq!(parsed.css(), expected, "css parity for {input}");
        let reparsed = BackgroundImage::check(&parsed.css()).unwrap();
        assert_eq!(reparsed, parsed, "roundtrip parity for {input}");
        assert_eq!(parsed.wire(), expected, "wire parity for {input}");
    }

    // Start/end clamping in resolved() pads endpoints cleanly without shifting errors.
    let mid = BackgroundImage::check("linear-gradient(#ff0000 20%, #0000ff 80%)").unwrap();
    let ramp = mid.gradient().unwrap().resolved(false);
    assert_eq!(ramp.len(), 4);
    assert_eq!(ramp[0].0, 0.0);
    assert_eq!(ramp[1].0, 0.2);
    assert_eq!(ramp[2].0, 0.8);
    assert_eq!(ramp[3].0, 1.0);
    assert_eq!(ramp[0].1, ramp[1].1);
    assert_eq!(ramp[2].1, ramp[3].1);

    // 4-layer ceiling and >4 refusal.
    let four = "linear-gradient(#000, #fff), linear-gradient(#111, #eee), linear-gradient(#222, #ddd), linear-gradient(#333, #ccc)";
    assert_eq!(BackgroundImage::check(four).unwrap().layers().len(), 4);
    let five = format!("{four}, linear-gradient(#444, #bbb)");
    assert!(BackgroundImage::check(&five).is_err());

    // Zero-alloc refused_function boundary checks (including ASCII case & UTF-8 prefix).
    assert!(refused_function("linear-gradient(#000, #fff)").is_none());
    assert!(refused_function("my-url(foo.png)").is_none());
    assert!(refused_function("xurl(foo.png)").is_none());
    assert!(refused_function("URL(foo.png)").is_some());
    assert!(refused_function("linear-gradient(red, blue), IMAGE-SET(a 1x)").is_some());
    assert!(refused_function("é url(a.png)").is_some());
    assert!(refused_function("REPEATING-CONIC-GRADIENT(red, blue)").is_some());

    // Unitless zero length stop and px stops skip percentage fix-up.
    let px = BackgroundImage::check("linear-gradient(#000 0, #fff 16px)").unwrap();
    let stops = &px.gradient().unwrap().stops;
    assert_eq!(stops[0].unit, StopUnit::Px);
    assert_eq!(stops[1].unit, StopUnit::Px);
    assert_eq!(stops[1].at, 16.0);

    // split_top public API parity.
    assert_eq!(
        split_top("a(1, 2), b(3, (4, 5)), c", ','),
        vec!["a(1, 2)", "b(3, (4, 5))", "c"]
    );
    assert_eq!(
        split_top("  rgb(1 2 3)  50%  ", ' '),
        vec!["rgb(1 2 3)", "50%"]
    );
}

#[test]
fn box_shadow_and_text_shadow_parse_format_and_error_parity() {
    let raw =
        "0 2px 12px rgba(0, 0, 0, 0.25), INSET #fff 1px 2px 3px 4px, -2px 0 light-dark(#111, #eee)";
    let parsed = BoxShadows::check(raw).unwrap();
    assert_eq!(parsed.shadows().len(), 3);
    assert_eq!(
        parsed.css(),
        "0px 2px 12px 0px #00000040, inset 1px 2px 3px 4px #ffffffff, -2px 0px 0px 0px light-dark(#111111ff, #eeeeeeff)"
    );
    assert_eq!(BoxShadows::check(&parsed.css()).unwrap(), parsed);

    assert_eq!(BoxShadows::check("none").unwrap().css(), "none");
    assert!(BoxShadows::check("0 1px 2px 3px 4px #000").is_err());

    let ts = TextShadow::check("1px 2px 3px rgba(255, 0, 0, 0.5)").unwrap();
    assert_eq!(ts.css(), "1px 2px 3px #ff000080");
    assert_eq!(TextShadow::check(&ts.css()).unwrap(), ts);

    // Comma precedence holds even when earlier tokens have multiple colours.
    assert!(TextShadow::check("1px 1px #000 #fff, 2px 2px")
        .unwrap_err()
        .contains("one shadow"));
    assert!(TextShadow::check("1px 1px 2px 3px #000")
        .unwrap_err()
        .contains("no spread"));
}
