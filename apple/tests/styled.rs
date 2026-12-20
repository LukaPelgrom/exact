//! The C boundary carries each resolved run and the paragraph strut.
use exact_apple_session::PlatformStyledMeasure;
use exact_engine_api::{Measurement, Metrics, StyledPlatform};
use exact_scene::{MeasureParagraph, MeasureRun};
use exact_schema::{AxisOffer, Paragraph, TextRun, TextStyle};
use std::{borrow::Cow, slice};
#[path = "../../layout/api/tests/support/allocations.rs"]
mod allocations;
unsafe extern "C" fn capture(
    runs: *const MeasureRun,
    count: usize,
    paragraph: *const MeasureParagraph,
    bytes: *const u8,
    len: usize,
    width: f32,
    out: *mut Metrics,
) {
    let runs = slice::from_raw_parts(runs, count);
    let bytes = slice::from_raw_parts(bytes, len);
    let text =
        |r: &MeasureRun| &bytes[r.text_offset as usize..(r.text_offset + r.text_count) as usize];
    let good = count == 2
        && text(&runs[0]) == b"small"
        && text(&runs[1]) == b"large"
        && runs[0].style.size == 12.
        && runs[1].style.size == 28.
        && runs[1].style.weight == 700
        && runs[1].style.spacing == 2.
        && runs[1].style.line_height_set == 1
        && runs[1].style.line_height == 35.
        && (*paragraph).strut.size == 17.
        && width == 0.;
    *out = Metrics {
        width: if good { 93. } else { f32::NAN },
        height: 34.,
        baseline: 24.,
    };
}
#[test]
fn every_run_reaches_the_c_callback() {
    let base = TextStyle::initial();
    let runs = [
        TextRun {
            text: Cow::Borrowed("small"),
            style: TextStyle {
                font_size: 12.,
                ..base
            },
            inline: None,
            edges: Default::default(),
        },
        TextRun {
            text: Cow::Borrowed("large"),
            style: TextStyle {
                font_size: 28.,
                font_weight: 700,
                letter_spacing: 2.,
                line_height: Some(35.),
                ..base
            },
            inline: None,
            edges: Default::default(),
        },
    ];
    let mut paragraph = Paragraph::initial(base);
    paragraph.strut.font_size = 17.;
    let request = Measurement {
        runs: &runs,
        paragraph,
        width: AxisOffer::MinContent,
        height: AxisOffer::MaxContent,
        exclusions: &[],
        atoms: Default::default(),
    };
    assert_eq!(
        PlatformStyledMeasure(capture).measure(&request),
        Metrics {
            width: 93.,
            height: 34.,
            baseline: 24.
        }
    );
}

// Mirror the Swift cache key. A callback that loses the sign of zero cannot
// tell the narrow probe from the unbounded proposal UIKit gives zero.
unsafe extern "C" fn offer(
    _: *const MeasureRun,
    _: usize,
    _paragraph: *const MeasureParagraph,
    _: *const u8,
    _: usize,
    width: f32,
    out: *mut Metrics,
) {
    (*out).width = width;
    #[cfg(exact_native)]
    {
        (*out).height = (*_paragraph).single_line_field as f32;
    }
}

#[test]
fn intrinsic_offers_survive_the_styled_callback() {
    use exact_schema::WhiteSpace;
    let base = TextStyle::initial();
    let runs = [TextRun::new("one two", base)];
    let mut request = Measurement {
        runs: &runs,
        paragraph: Paragraph::initial(base),
        width: AxisOffer::MinContent,
        height: AxisOffer::MaxContent,
        exclusions: &[],
        atoms: Default::default(),
    };
    let mut check = |white, width, expected: f32| {
        request.paragraph.white_space = white;
        request.width = width;
        let actual = PlatformStyledMeasure(offer).measure(&request).width;
        assert_eq!(actual.to_bits(), expected.to_bits(), "{white:?} {width:?}");
    };
    for white in [WhiteSpace::Normal, WhiteSpace::PreLine, WhiteSpace::PreWrap] {
        check(white, AxisOffer::MinContent, -0.);
        check(white, AxisOffer::Definite(-0.), 0.);
        check(white, AxisOffer::Definite(80.), 80.);
        check(white, AxisOffer::MaxContent, f32::INFINITY);
    }
    for white in [WhiteSpace::Nowrap, WhiteSpace::Pre] {
        check(white, AxisOffer::MinContent, f32::INFINITY);
    }
}

#[cfg(exact_native)]
#[test]
fn only_a_single_line_editor_requests_field_height() {
    let base = TextStyle::initial();
    let runs = [TextRun::new("same sample", base)];
    let request = Measurement {
        runs: &runs,
        paragraph: Paragraph::initial(base),
        width: AxisOffer::MaxContent,
        height: AxisOffer::MaxContent,
        exclusions: &[],
        atoms: Default::default(),
    };
    let platform = PlatformStyledMeasure(offer);
    assert_eq!(platform.measure(&request).height, 0.);
    assert_eq!(platform.measure_single_line_field(&request).height, 1.);
    assert_eq!(platform.measure_field(&request).height, 0.);
}

#[test]
fn with_styled_measurement_matches_reference_across_inline_and_overflow_paths() {
    use exact_apple_session::{styled_measurement, with_styled_measurement};
    use exact_schema::text::{FontFeatures, FontVariations};

    let base = TextStyle::initial();
    let long_utf8 = "hello-é-🚀-".repeat(160);
    assert!(long_utf8.len() > 2048);

    let mut styled_var = base;
    styled_var.font_size = 21.;
    styled_var.font_weight = 600;
    styled_var.font_variations =
        FontVariations::from_axes(&[(u32::from_be_bytes(*b"wght"), 625.0)]);
    styled_var.font_features = FontFeatures::parse("\"tnum\" 1, \"ss01\" 1").unwrap();

    let cases: Vec<(Vec<TextRun<'_>>, Paragraph, AxisOffer)> = vec![
        // Empty runs (inline stack path)
        (vec![], Paragraph::initial(base), AxisOffer::MinContent),
        // Single short run (inline stack path)
        (
            vec![TextRun::new("short label", base)],
            Paragraph::initial(base),
            AxisOffer::Definite(120.),
        ),
        // Short runs
        (
            vec![
                TextRun::new("a", base),
                TextRun::new("bb", base),
                TextRun::new("ccc", base),
                TextRun::new("dddd", base),
            ],
            Paragraph::initial(base),
            AxisOffer::MaxContent,
        ),
        // >2048 bytes UTF-8 run (heap fallback)
        (
            vec![TextRun::new(long_utf8.as_str(), base)],
            Paragraph::initial(base),
            AxisOffer::Definite(320.),
        ),
        // >16 runs (heap fallback)
        (
            (0..17)
                .map(|i| {
                    TextRun::new(
                        Cow::Owned(format!("run-{i}")),
                        TextStyle {
                            font_size: 12. + i as f32,
                            ..base
                        },
                    )
                })
                .collect(),
            Paragraph::initial(base),
            AxisOffer::Definite(240.),
        ),
        // Non-empty font_variations and font_features on run + strut (heap fallback)
        (
            vec![TextRun::new("123.45", styled_var)],
            Paragraph::initial(styled_var),
            AxisOffer::MinContent,
        ),
    ];

    for (runs, paragraph, width) in &cases {
        let req = Measurement {
            runs,
            paragraph: *paragraph,
            width: *width,
            height: AxisOffer::MaxContent,
            exclusions: &[],
            atoms: Default::default(),
        };
        for single_line in [false, true] {
            let (exp_runs, exp_para, exp_arena, exp_width) = styled_measurement(&req, single_line);
            with_styled_measurement(&req, single_line, |got_runs, got_para, got_arena, got_w| {
                assert_eq!(got_runs, exp_runs.as_slice());
                assert_eq!(*got_para, exp_para);
                assert_eq!(got_arena, exp_arena.as_slice());
                assert_eq!(got_w.to_bits(), exp_width.to_bits());
            });
        }
    }
}

#[test]
fn inline_limit_counts_utf8_bytes_and_both_styles() {
    let base = TextStyle::initial();
    for count in [1, 16] {
        let inline = "é".repeat((2048 - 12 * (count + 1)) / 2);
        for text in [inline.clone(), inline + "a"] {
            let mut runs = vec![TextRun::new("", base); count];
            runs[0] = TextRun::new(text.as_str(), base);
            let request = Measurement {
                runs: &runs,
                paragraph: Paragraph::initial(base),
                width: AxisOffer::MaxContent,
                height: AxisOffer::MaxContent,
                exclusions: &[],
                atoms: Default::default(),
            };
            let (expected, paragraph, arena, _) =
                exact_apple_session::styled_measurement(&request, false);
            assert_eq!(expected[0].text_count as usize, text.len());
            assert_eq!(
                paragraph.strut.variations_offset as usize,
                text.len() + 12 * count
            );
            assert_eq!(&arena[..text.len()], text.as_bytes());
            assert_eq!(&arena[text.len()..], b"normalnormal".repeat(count + 1));
            let (_, allocs, bytes, _) = allocations::measure(|| {
                exact_apple_session::with_styled_measurement(
                    &request,
                    false,
                    |runs, para, bytes, _| {
                        assert_eq!(runs, expected);
                        assert_eq!(*para, paragraph);
                        assert_eq!(bytes, arena);
                    },
                );
            });
            println!(
                "{count} runs in {} bytes took {allocs} allocations and {bytes} bytes",
                arena.len()
            );
            if arena.len() == 2048 {
                assert_eq!(allocs, 0);
            }
        }
    }
}
