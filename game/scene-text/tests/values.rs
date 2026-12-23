//! Values that check are Rust's bytes, and values that do not are refusals, never
//! neither and never a panic: durations, signs, colours, rotations, variants by
//! their declared form, numbers at their widths' edges, and words checked where
//! they are used (LLP 1183.004 K2, K3).

mod common;

use common::*;
use exact_game_core::data::{encode, Seq, Str};
use exact_game_core::math::{Quat, Vec3};
#[cfg(debug_assertions)]
use exact_game_scene_text::Seed;
use exact_game_scene_text::{Hole, Verdict};

/// Each field of `Shapes` as written, in its order.
const BASE: [(&str, &str); 13] = [
    ("form", "Bare"),
    ("small", "0"),
    ("large", "0"),
    ("low", "0"),
    ("wide", "0"),
    ("text", "\"\""),
    ("seq", "[]"),
    ("arr", "[0, 0, 0]"),
    ("pair", "(0, 0)"),
    ("at", "(0, 0, 0)"),
    ("signed", "0t"),
    ("rgb", "#000000"),
    ("spin", "(0, 0, 0, 1)"),
];

/// The value [`BASE`] writes.
fn base() -> Shapes {
    Shapes {
        spin: Quat::IDENTITY,
        ..Shapes::default()
    }
}

/// `Shapes` written with [`BASE`]'s fields, those in `over` written instead.
fn written(by: By, over: &[(&str, &str)]) -> Verdict {
    let fields: Vec<String> = BASE
        .iter()
        .map(|(name, value)| {
            let value = over.iter().find(|(n, _)| n == name).map_or(*value, |o| o.1);
            format!("{name}: {value}")
        })
        .collect();
    let text = format!(
        "scene s\n  entity a\n    Shapes {{ {} }}\n",
        fields.join(", ")
    );
    by.one(&probe(), "v.scene", &text)
}

/// `over` checks, to Rust's bytes for `expected`.
fn checks_to(by: By, over: &[(&str, &str)], expected: Shapes) {
    let v = written(by, over);
    assert_eq!(v.report(), "", "{over:?}");
    let c = component(&v, "s", "a");
    assert!(c.holes.is_empty());
    assert_eq!(c.bytes, encode(&expected), "{over:?}");
}

/// `over` is refused, once, by `id`; the refusal's expectation.
fn refused(by: By, over: &[(&str, &str)], id: &str) -> String {
    let v = written(by, over);
    assert_eq!(ids(&v), [id], "{over:?}: {}", v.report());
    v.diagnostics[0].fault.expected.clone()
}

/// `Timed.wait`, a `u32` counting ticks, written `wait`.
fn timed(by: By, wait: &str) -> Verdict {
    let text = format!("scene s\n  entity a\n    Timed {{ wait: {wait}, tint: #00000000 }}\n");
    by.one(&probe(), "t.scene", &text)
}

/// Item 1: a duration past 128 bits, or past its field once converted, is
/// `K-int-range` naming the field's range; one written exactly is converted
/// exactly, however many zeros its fraction has.
fn a_duration_is_a_value_or_a_refusal(by: By) {
    let zeros = |n: usize| "0".repeat(n);
    for wait in [
        "170141183460469231731687303715884105728t".to_string(),
        "170141183460469231731687303715884105727s".to_string(),
        "340282366920938463463374607431768211456t".to_string(),
        format!("1{}s", zeros(39)),
        "4294967296t".to_string(),
        "71582789s".to_string(),
    ] {
        let v = timed(by, &wait);
        assert_eq!(ids(&v), ["K-int-range"], "{wait}: {}", v.report());
        assert_eq!(v.diagnostics[0].fault.expected, "0 to 4294967295", "{wait}");
    }
    let v = timed(by, "71582789s");
    let message = &v.diagnostics[0].fault.message;
    assert_eq!(
        message,
        "`71582789s` is 4294967340t, a tick count that does not fit `u32`"
    );
    let v = timed(by, &format!("1{}s", zeros(39)));
    let message = &v.diagnostics[0].fault.message;
    assert!(
        message.ends_with("is a tick count that does not fit the field"),
        "{message}"
    );
    let tiny = timed(by, &format!("0.{}1ms", zeros(40)));
    assert_eq!(ids(&tiny), ["K-unit"], "{}", tiny.report());
    assert_eq!(tiny.diagnostics[0].fault.expected, "`0t` or `1t`");
    let exact = timed(by, &format!("1.{}ms", zeros(36)));
    assert_eq!(ids(&exact), ["K-unit"], "{}", exact.report());
    assert_eq!(exact.diagnostics[0].fault.expected, "`0t` or `1t`");
    let v = timed(by, &format!("2.{}s", zeros(40)));
    assert_eq!(v.report(), "");
    assert_eq!(component(&v, "s", "a").bytes[..4], 120u32.to_le_bytes());
    let v = timed(by, "71582788s");
    assert_eq!(
        component(&v, "s", "a").bytes[..4],
        4294967280u32.to_le_bytes()
    );
}

/// A game of one list at 2^31 ticks a second.
struct Fast;

impl exact_game_core::Game for Fast {
    type Args = ();
    fn registration() -> exact_game_core::Registration {
        exact_game_core::Registration::new()
            .hz(1 << 31)
            .list(list())
    }
    fn setup(_: &mut exact_game_core::World, _: &()) {}
    fn tick(_: &mut exact_game_core::World, _: &exact_game_core::Input, _: &()) {}
}

/// Item 4: a duration is refused only when its tick count is not whole or does
/// not fit the field, however large the product of its digits and the rate; a
/// negative one suggests the two counts around it, with their sign.
fn a_duration_is_refused_by_its_count(by: By) {
    let d = exact_game_core::authoring::describe::<Fast, ()>().expect("no list");
    let fast = exact_game_scene_text::Desc::read(&d.export()).expect("it reads");
    let wait = |w: &str| {
        let text = format!("scene s\n  entity a\n    Timed {{ wait: {w}, tint: #00000000 }}\n");
        by.one(&fast, "t.scene", &text)
    };
    let v = wait("1.0000000004656612873077392578125s");
    assert_eq!(v.report(), "");
    assert_eq!(
        component(&v, "s", "a").bytes[..4],
        2147483649u32.to_le_bytes()
    );
    let v = wait("2.0000000004656612873077392578125s");
    assert_eq!(ids(&v), ["K-int-range"], "{}", v.report());
    assert!(v.diagnostics[0]
        .fault
        .message
        .contains("4294967297t, a tick count that does not fit"));
    for (written, expected) in [("-1.01s", "`-61t` or `-60t`"), ("-0.001s", "`-1t` or `0t`")] {
        let expected_ = refused(by, &[("signed", written)], "K-unit");
        assert_eq!(expected_, expected, "{written}");
    }
}

/// Item 1: a sign is written only where the field's type is signed.
fn a_sign_only_on_a_signed_field(by: By) {
    let signed = Shapes {
        signed: -300,
        ..base()
    };
    checks_to(by, &[("signed", "-5s")], signed);
    let expected = refused(by, &[("signed", "-35791395s")], "K-int-range");
    assert_eq!(expected, "-2147483648 to 2147483647");
    checks_to(
        by,
        &[("signed", "-35791394s")],
        Shapes {
            signed: -2147483640,
            ..base()
        },
    );
    for wait in ["-5s", "-0t", "-0s"] {
        let v = timed(by, wait);
        assert_eq!(ids(&v), ["K-int-range"], "{wait}: {}", v.report());
    }
    refused(by, &[("small", "-0")], "K-int-range");
}

/// Item 4: a colour is as wide as its field; a three-byte field takes no alpha.
fn a_colour_is_as_wide_as_its_field(by: By) {
    let rgb = Shapes {
        rgb: [0x10, 0x20, 0x30],
        ..base()
    };
    checks_to(by, &[("rgb", "#102030")], rgb);
    refused(by, &[("rgb", "#10203040")], "K-unit");
    let v = timed(by, "2t");
    assert_eq!(v.report(), "");
    // Hex digits only (K2), though the lexer lets a sign follow an `e`.
    for written in ["#1e+5ab", "#1E+5ab", "#1e-5ab", "#10203g"] {
        refused(by, &[("rgb", written)], "K-value-kind");
    }
    let text = "scene s\n  entity a\n    Timed { wait: 2t, tint: #1e+5ab00 }\n";
    let v = by.one(&probe(), "t.scene", text);
    assert_eq!(ids(&v), ["K-value-kind"], "{}", v.report());
}

/// Item 5: `turn` is `Quat::from_axis_angle` with the angle read and converted
/// in `f32`, as Rust writes it; a non-finite angle is refused.
fn a_turn_is_the_math_crates(by: By) {
    let angles: [(&str, Vec3, &str, f32); 12] = [
        ("z", Vec3::Z, "-359.5deg", (-359.5f32).to_radians()),
        ("z", Vec3::Z, "90deg", 90f32.to_radians()),
        ("x", Vec3::X, "180deg", 180f32.to_radians()),
        ("y", Vec3::Y, "270deg", 270f32.to_radians()),
        ("z", Vec3::Z, "-90deg", (-90f32).to_radians()),
        ("z", Vec3::Z, "0deg", 0.0),
        ("z", Vec3::Z, "0.000000000000000000000000000001rad", 1e-30),
        (
            "x",
            Vec3::X,
            "0.00000000000000000000000007038531rad",
            7.038531e-26,
        ),
        ("y", Vec3::Y, "1000000000000000000000000000000rad", 1e30),
        (
            "z",
            Vec3::Z,
            "100000000000000000000000000000000000000deg",
            1e38f32.to_radians(),
        ),
        ("z", Vec3::Z, "2.5rad", 2.5),
        ("x", Vec3::X, "-1_000.25deg", (-1000.25f32).to_radians()),
    ];
    for (axis, v, angle, radians) in angles {
        let turn = format!("turn({axis}, {angle})");
        let spin = Quat::from_axis_angle(v, radians);
        checks_to(by, &[("spin", &turn)], Shapes { spin, ..base() });
    }
    let huge = format!("turn(z, 1{}rad)", "0".repeat(39));
    assert_eq!(
        refused(by, &[("spin", &huge)], "K-float"),
        "a finite decimal"
    );
}

/// Item 6: a variant is written in the form it is declared in, with Rust's bytes.
fn a_variant_takes_its_declared_form(by: By) {
    for (text, form) in [
        ("Bare", Form::Bare),
        ("One(1)", Form::One(1)),
        ("Two(1, -2)", Form::Two(1, -2)),
        ("Named { a: 3 }", Form::Named { a: 3 }),
        ("Empty {}", Form::Empty {}),
        ("Nothing()", Form::Nothing()),
    ] {
        checks_to(by, &[("form", text)], Shapes { form, ..base() });
    }
    for text in [
        "Bare()",
        "Bare {}",
        "One",
        "One { a: 1 }",
        "Two(1)",
        "Named(3)",
        "Empty",
        "Empty()",
        "Nothing",
        "Nothing {}",
    ] {
        refused(by, &[("form", text)], "K-variant");
    }
}

/// Item 13: integers in hex and binary at their widths' edges, a bounded string
/// and sequence in range, a fixed array and records by position, as Rust's bytes.
fn shapes_at_their_edges_are_rusts_bytes(by: By) {
    let mut seq = Seq::<u16, 3>::default();
    for x in [1, 2, 65535] {
        seq.push(x).unwrap();
    }
    let all = Shapes {
        small: 255,
        large: u64::MAX,
        low: i8::MIN,
        wide: i64::MIN,
        text: Str::new("abcd").unwrap(),
        seq,
        arr: [-1, 0, i16::MAX],
        pair: Pair(255, i16::MIN),
        at: Vec3::new(1.5, -2.0, 0.25),
        ..base()
    };
    checks_to(
        by,
        &[
            ("small", "0xff"),
            ("large", "0xffff_ffff_ffff_ffff"),
            ("low", "-0x80"),
            ("wide", "-0x8000_0000_0000_0000"),
            ("text", "\"abcd\""),
            ("seq", "[1, 2, 65535]"),
            ("arr", "[-1, 0, 32767]"),
            ("pair", "(255, -32768)"),
            ("at", "(1.5, -2, 0.25)"),
        ],
        all,
    );
    let edges = Shapes {
        small: 255,
        large: 1 << 63,
        low: i8::MAX,
        wide: i64::MAX,
        ..base()
    };
    checks_to(
        by,
        &[
            ("small", "0b1111_1111"),
            (
                "large",
                "0b1000000000000000000000000000000000000000000000000000000000000000",
            ),
            ("low", "0x7f"),
            ("wide", "0x7fff_ffff_ffff_ffff"),
        ],
        edges,
    );
    for (field, value) in [
        ("small", "0x100"),
        ("small", "0b1_0000_0000"),
        ("large", "0x1_0000_0000_0000_0000"),
        ("low", "-0x81"),
        ("low", "0x80"),
        ("wide", "-0x8000_0000_0000_0001"),
    ] {
        refused(by, &[(field, value)], "K-int-range");
    }
}

/// Item 7: an underscore stands only between digits, and a word that is not
/// the production it is used as is refused, never a panic.
fn a_word_is_checked_where_it_is_used(by: By) {
    let numbers = |a: &str, c: &str| {
        let text =
            format!("scene s\n  entity a\n    Numbers {{ a: {a}, b: 0, c: {c}, d: [0, 0] }}\n");
        by.one(&probe(), "w.scene", &text)
    };
    for a in [
        "_", "___", "1e_", "1__0", "_1", "1_", "1._5", "1.5_", "1e5_", "1e_5", "1.e5",
    ] {
        let v = numbers(a, "0");
        assert_eq!(ids(&v), ["K-value-kind"], "{a}: {}", v.report());
    }
    for c in ["_", "1_", "_1", "1__0", "0x_1", "0x1_", "0b_1", "0x", "0b"] {
        let v = numbers("0", c);
        assert_eq!(ids(&v), ["K-value-kind"], "{c}: {}", v.report());
    }
    let v = numbers("1_0.2_5e1_0", "1_0");
    assert_eq!(v.report(), "");
    for text in [
        "scene 1\n  entity\n",
        "prefab 2x\n  entity\n",
        "prefab p(1)\n  entity\n",
        "table of 1\n",
        "scene s\n  use 1 k\n",
        "scene s\n  entity a\n    1x\n",
        "scene s\n  entity a\n    Named { 1: \"a\" }\n",
        "prefab p(Label)\n  entity\n    Named { label: $1 }\n",
        "scene s\n  entity x\n  entity a\n    Aim { at: @x. }\n",
        "scene s\n  entity x\n  entity a\n    Aim { at: @x/y. }\n",
    ] {
        let v = by.one(&probe(), "w.scene", text);
        assert_eq!(ids(&v), ["K-syntax"], "{text}: {}", v.report());
    }
}

/// Item 10: a hole is placed by its path from the row's root (a field's tag, an
/// option's zero, an index), not by an offset into bytes that leave holes out.
fn a_hole_is_placed_by_path(by: By) {
    let text = "scene s\n  entity x\n  entity a\n    Probe { target: some(some(@x)), tags: [], maybe: none, choice: Off }\n";
    let v = by.one(&probe(), "h.scene", text);
    assert_eq!(v.report(), "");
    let holes = component(&v, "s", "a").holes;
    assert_eq!(
        holes,
        [Hole::Ref {
            path: vec![0, 0, 0],
            to: Some("x".into())
        }]
    );
    let text = "prefab p(Spot)\n  entity\n    Placed { pose: { translation: $at } }\n    Probe { target: $target, tags: [], maybe: none, choice: Off }\n";
    let v = by.one(&probe(), "h.scene", text);
    assert_eq!(v.report(), "");
    let p = v.parts.iter().find(|p| p.name == "p").expect("p");
    let holes: Vec<&Hole> = p.entities[0]
        .components
        .iter()
        .flat_map(|(_, c)| &c.holes)
        .collect();
    let param = |path: Vec<u32>, tag: u32| Hole::Param { path, tag };
    assert_eq!(holes, [&param(vec![0, 0], 0), &param(vec![0], 1)]);
    let text = "scene s\n  entity x\n  entity a\n    Holes { slots: [Empty, Held { inner: some({ tint: 1, at: @x }) }], list: [@x, @a], pair: (3, @x) }\n";
    let v = by.one(&probe(), "h.scene", text);
    assert_eq!(v.report(), "");
    let to = |path: Vec<u32>, key: &str| Hole::Ref {
        path,
        to: Some(key.into()),
    };
    assert_eq!(
        component(&v, "s", "a").holes,
        [
            to(vec![0, 1, 0, 0, 1], "x"),
            to(vec![1, 0], "x"),
            to(vec![1, 1], "a"),
            to(vec![2, 1], "x"),
        ]
    );
}

#[test]
fn a_duration_is_a_value_or_a_refusal_plain() {
    a_duration_is_a_value_or_a_refusal(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_1_duration_unchecked_is_refused() {
    refuses(Seed::DurationUnchecked, a_duration_is_a_value_or_a_refusal);
}

#[test]
fn a_duration_is_refused_by_its_count_plain() {
    a_duration_is_refused_by_its_count(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_4_duration_product_is_refused() {
    refuses(Seed::DurationProduct, a_duration_is_refused_by_its_count);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_4_suggestion_unsigned_is_refused() {
    refuses(Seed::SuggestionUnsigned, a_duration_is_refused_by_its_count);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_5_param_tag_of_place_is_refused() {
    refuses(Seed::ParamTagOfPlace, a_hole_is_placed_by_path);
}

#[test]
fn a_sign_only_on_a_signed_field_plain() {
    a_sign_only_on_a_signed_field(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_1_sign_on_unsigned_is_refused() {
    refuses(Seed::SignOnUnsigned, a_sign_only_on_a_signed_field);
}

#[test]
fn a_colour_is_as_wide_as_its_field_plain() {
    a_colour_is_as_wide_as_its_field(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_4_colour_of_four_is_refused() {
    refuses(Seed::ColourOfFour, a_colour_is_as_wide_as_its_field);
}

#[test]
fn a_turn_is_the_math_crates_plain() {
    a_turn_is_the_math_crates(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_5_turn_through_f64_is_refused() {
    refuses(Seed::TurnThroughF64, a_turn_is_the_math_crates);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_5_turn_not_finite_is_refused() {
    refuses(Seed::TurnNotFinite, a_turn_is_the_math_crates);
}

#[test]
fn a_variant_takes_its_declared_form_plain() {
    a_variant_takes_its_declared_form(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_6_variant_transparent_is_refused() {
    refuses(Seed::VariantTransparent, a_variant_takes_its_declared_form);
}

#[test]
fn shapes_at_their_edges_are_rusts_bytes_plain() {
    shapes_at_their_edges_are_rusts_bytes(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_13_seq_without_count_is_refused() {
    refuses(Seed::SeqWithoutCount, shapes_at_their_edges_are_rusts_bytes);
}

#[test]
fn a_word_is_checked_where_it_is_used_plain() {
    a_word_is_checked_where_it_is_used(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_7_underscore_anywhere_is_refused() {
    refuses(Seed::UnderscoreAnywhere, a_word_is_checked_where_it_is_used);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_7_names_unchecked_is_refused() {
    refuses(Seed::NamesUnchecked, a_word_is_checked_where_it_is_used);
}

#[test]
fn a_hole_is_placed_by_path_plain() {
    a_hole_is_placed_by_path(PLAIN);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_10_path_by_fields_alone_is_refused() {
    refuses(Seed::PathByFieldsAlone, a_hole_is_placed_by_path);
}
