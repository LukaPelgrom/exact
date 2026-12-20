//! Parity and edge-case tests for zero-allocation CSS colour parsing, named
//! lookup, interpolation-method parsing, single-buffer `Wide::css`, and `mix`.

use exact_color::{
    mix, parse, parse_profiled, HueMethod, Interpolation, MixSpace, Parsed, Rgba8, Space, Wide,
};

#[test]
fn case_insensitive_hex_named_and_function_parsing_matches_canonical_forms() {
    let pairs = [
        ("#AbC", "#abc"),
        ("#aBcD", "#abcd"),
        (" #1E293b ", "#1e293b"),
        ("\t#0F172aCC\n", "#0f172acc"),
        ("CURRENTCOLOR", "currentcolor"),
        ("Transparent", "transparent"),
        ("RebeccaPurple", "rebeccapurple"),
        ("DarkSlateGray", "darkslategray"),
        ("WHITE", "white"),
        ("RGB(255, 128, 64)", "rgb(255, 128, 64)"),
        ("RGBA(15 23 42 / 50%)", "rgba(15 23 42 / 50%)"),
        ("HSL(120DEG 100% 50% / NONE)", "hsl(120deg 100% 50% / none)"),
        ("HSLA(0.5TURN 50% 50% / 0.4)", "hsla(0.5turn 50% 50% / 0.4)"),
        ("HWB(200GRAD 10% 20% / 80%)", "hwb(200grad 10% 20% / 80%)"),
        ("LAB(55% 20 -30 / NONE)", "lab(55% 20 -30 / none)"),
        (
            "LCH(55 40 3.141592653589793RAD)",
            "lch(55 40 3.141592653589793rad)",
        ),
        ("OKLAB(NONE -0.08 0.04)", "oklab(none -0.08 0.04)"),
        (
            "OKLCH(0.68 0.14 235DEG / 80%)",
            "oklch(0.68 0.14 235deg / 80%)",
        ),
        (
            "COLOR(Display-P3 0.9 0.4 0.2 / 0.95)",
            "color(display-p3 0.9 0.4 0.2 / 0.95)",
        ),
        (
            "Color(Display-P3-Linear 0.5 NONE 0.25)",
            "color(display-p3-linear 0.5 none 0.25)",
        ),
        ("COLOR(XYZ-D65 0.4 0.5 0.6)", "color(xyz-d65 0.4 0.5 0.6)"),
        ("COLOR(XYZ 0.4 0.5 0.6)", "color(xyz 0.4 0.5 0.6)"),
    ];
    for (upper, lower) in pairs {
        assert_eq!(parse(upper), parse(lower), "mismatch for {upper:?}");
        assert!(
            parse(upper).is_some(),
            "expected valid colour for {upper:?}"
        );
    }

    for invalid in [
        "",
        "#",
        "#12",
        "#12345",
        "#1234567",
        "#123456789",
        "#gggggg",
        "rgb(NONE, 0, 0)",
        "rgb(255, 50%, 0)",
        "rgb(1 2 3",
        "rgb (1 2 3)",
        "hwb(120, 10%, 20%)",
        "color(unknown-space 1 0 0)",
        "averylongcolourkeywordexceeding20chars",
        "c\u{00e9}leste",
    ] {
        assert_eq!(parse(invalid), None, "expected None for {invalid:?}");
    }
}

#[test]
fn interpolation_parse_wide_css_and_polar_mix_preserve_exact_semantics() {
    let cases = [
        (
            &["IN", "OKLCH", "LONGER", "HUE"][..],
            MixSpace::Oklch,
            HueMethod::Longer,
            4,
        ),
        (
            &["in", "HSL", "Shorter", "hue"][..],
            MixSpace::Hsl,
            HueMethod::Shorter,
            4,
        ),
        (
            &["In", "HWB", "Increasing", "HUE"][..],
            MixSpace::Hwb,
            HueMethod::Increasing,
            4,
        ),
        (
            &["in", "lch", "DECREASING", "hue"][..],
            MixSpace::Lch,
            HueMethod::Decreasing,
            4,
        ),
        (
            &["IN", "Display-P3"][..],
            MixSpace::DisplayP3,
            HueMethod::Shorter,
            2,
        ),
        (
            &["in", "XYZ-D50"][..],
            MixSpace::XyzD50,
            HueMethod::Shorter,
            2,
        ),
    ];
    for (words, space, hue, consumed) in cases {
        assert_eq!(
            Interpolation::parse(words),
            Some((Interpolation { space, hue }, consumed))
        );
    }
    assert_eq!(Interpolation::parse(&["in", "oklch", "bogus", "hue"]), None);
    assert_eq!(Interpolation::parse(&["out", "srgb"]), None);

    let wide_forms = [
        "oklch(0.7 0.1 200 / 0.5)",
        "oklch(none 0.1 200 / none)",
        "color(display-p3 0.9 0.4 0.2)",
        "color(display-p3 0.9 none 0.2 / 0.75)",
        "hsl(120 50% 50%)",
        "hsl(120 none 50% / 0.25)",
        "hwb(60 10% 20% / none)",
    ];
    for src in wide_forms {
        let w = match parse(src).unwrap() {
            Parsed::Wide(w) | Parsed::Legacy(_, w) => w,
            Parsed::Current => unreachable!(),
        };
        assert_eq!(w.css(), src, "css() mismatch for {src:?}");
    }

    // Powerless hue on converted gray in HSL and HWB must take the chromatic endpoint's hue.
    let gray = Wide::new(Space::Srgb, [0.5, 0.5, 0.5], 1.0);
    let red = Wide::new(Space::Srgb, [1.0, 0.0, 0.0], 1.0);
    for space in [MixSpace::Hsl, MixSpace::Hwb] {
        let (lin, alpha) = mix(
            &gray,
            &red,
            0.5,
            Interpolation {
                space,
                hue: HueMethod::Shorter,
            },
        );
        assert_eq!(alpha, 1.0);
        // Mixed halfway between neutral gray and pure red stays purely on the red axis (g == b).
        assert!((lin[1] - lin[2]).abs() < 1e-12, "{space:?}: {lin:?}");
        assert!(lin[0] > lin[1], "{space:?}: {lin:?}");
    }

    assert_eq!(
        parse_profiled("COLOR(--DCI-P3 0.5 0.25 0.75 / 50%)"),
        Some(("--dci-p3".to_string(), vec![0.5, 0.25, 0.75], 0.5))
    );
    assert_eq!(
        parse("#00ff80"),
        Some(Parsed::Legacy(
            Rgba8 {
                r: 0,
                g: 255,
                b: 128,
                a: 1.0,
            },
            Wide::new(Space::Srgb, [0.0, 1.0, 128.0 / 255.0], 1.0)
        ))
    );
}

#[test]
fn srgb_lut_and_encode_steps_match_reference_transfer() {
    fn ref_srgb_to_linear(v: f64) -> f64 {
        let a = v.abs();
        let l = if a <= 0.04045 {
            a / 12.92
        } else {
            libm::pow((a + 0.055) / 1.055, 2.4)
        };
        l.copysign(v)
    }
    fn ref_linear_to_srgb8(v: f64) -> u8 {
        let a = v.abs();
        let s = if a > 0.0031308 {
            1.055 * libm::pow(a, 1.0 / 2.4) - 0.055
        } else {
            12.92 * a
        };
        let encoded = s.copysign(v).clamp(0.0, 1.0);
        libm::round(encoded * 255.0) as u8
    }

    for byte in 0u8..=255 {
        let c = byte as f64 / 255.0;
        let expected_lin = ref_srgb_to_linear(c);
        let gray = Rgba8 {
            r: byte,
            g: byte,
            b: byte,
            a: 1.0,
        };
        let p3 = exact_color::srgb8_to_p3(gray);
        let back = exact_color::p3_8_to_srgb(p3);
        let wide = Wide::new(Space::Srgb, [c, c, c], 1.0);
        let lin = wide.linear_srgb();
        assert!((lin[0] - expected_lin).abs() < 1e-15, "byte {byte}");
        let encoded = Wide::new(
            Space::SrgbLinear,
            [expected_lin, expected_lin, expected_lin],
            1.0,
        )
        .srgb8();
        assert_eq!(encoded.r, byte, "roundtrip byte {byte}");
        assert_eq!(ref_linear_to_srgb8(expected_lin), byte);
        assert_eq!(p3, gray, "neutral gray {byte} must be invariant in P3");
        assert_eq!(back, gray, "neutral gray {byte} must roundtrip from P3");
    }

    // Probe linear values directly around every 0.5/255 sRGB step boundary.
    for step in 0u16..255 {
        let mid_srgb = (step as f64 + 0.5) / 255.0;
        let mid_lin = ref_srgb_to_linear(mid_srgb);
        for delta in [-1e-9, -1e-14, 0.0, 1e-14, 1e-9] {
            let x = mid_lin + delta;
            let got = Wide::new(Space::SrgbLinear, [x, x, x], 1.0).srgb8().r;
            let want = ref_linear_to_srgb8(x);
            assert_eq!(got, want, "step {step} delta {delta:e} x={x:e}");
        }
    }
    for edge in [-1.0, -0.0, 0.0, 1.0, 2.0, f64::NAN] {
        let got = Wide::new(Space::SrgbLinear, [edge, edge, edge], 1.0)
            .srgb8()
            .r;
        let want = if edge.is_nan() {
            0
        } else {
            ref_linear_to_srgb8(edge)
        };
        assert_eq!(got, want, "edge {edge:?}");
    }
}

#[test]
fn fast_number_parser_and_composed_matrices_preserve_exact_semantics() {
    for valid in [
        "rgb(0 128 255 / 0.5)",
        "rgb(-0 +255 127.5 / .25)",
        "rgb(1e2 5e-1 2.5E+1 / 1e0)",
        "color(srgb 0.123456789012345 0.1234567890123456 0.9999999999999999)",
        "color(display-p3 0.8 0.3 0.1)",
        "color(display-p3-linear 0.5 0.2 0.1)",
        "color(a98-rgb 0.7 0.4 0.2)",
        "color(prophoto-rgb 0.6 0.5 0.3)",
        "color(rec2020 0.75 0.45 0.25)",
        "color(xyz-d50 0.3 0.4 0.2)",
        "color(xyz-d65 0.3 0.4 0.2)",
        "color(rec2100-hlg 0.5 0.6 0.4)",
        "color(rec2100-pq 0.5 0.5 0.5)",
        "color(rec2100-linear 0.4 0.5 0.6)",
    ] {
        let Some(Parsed::Wide(w) | Parsed::Legacy(_, w)) = parse(valid) else {
            panic!("failed to parse {valid:?}");
        };
        let lin = w.linear_srgb();
        assert!(
            lin.iter().all(|v| v.is_finite()),
            "non-finite {valid}: {lin:?}"
        );
    }
    for bad in [
        "rgb(5. 0 0)",
        "rgb(. 0 0)",
        "rgb(1.2.3 0 0)",
        "color(--dci-p3)",
        "color(--dci-p3 1 2 3 4 5)",
        "color(--dci-p3 1, 2, 3)",
    ] {
        assert_eq!(parse(bad), None, "expected None for {bad:?}");
        assert_eq!(
            parse_profiled(bad),
            None,
            "expected None profiled for {bad:?}"
        );
    }
    assert_eq!(exact_color::refusal("not-a-function"), None);
    assert_eq!(exact_color::refusal("#112233"), None);
    assert!(exact_color::refusal("oklch(0.5 0.1 120 / )").is_none());
    assert_eq!(
        Interpolation {
            space: MixSpace::Oklch,
            hue: HueMethod::Longer,
        }
        .css(),
        "in oklch longer hue"
    );
    assert_eq!(
        Interpolation {
            space: MixSpace::Srgb,
            hue: HueMethod::Shorter,
        }
        .css(),
        "in srgb"
    );
}

#[test]
fn tiny_positive_alpha_keeps_finite_premultiplied_components() {
    let color = Wide::new(Space::SrgbLinear, [1.0, 0.0, 0.5], f64::MIN_POSITIVE / 8.0);
    let (rgb, alpha) = mix(
        &color,
        &color,
        0.5,
        Interpolation {
            space: MixSpace::SrgbLinear,
            hue: HueMethod::Shorter,
        },
    );
    assert_eq!(rgb, color.c);
    assert_eq!(alpha, color.alpha);
}
