use super::*;

// An independent, deliberately slow oracle builds each candidate in full.
fn reference(text: &str, limit: Option<u32>, space: WhiteSpace) -> Vec<(String, u32)> {
    let keep = matches!(space, WhiteSpace::Pre | WhiteSpace::PreWrap);
    let paragraphs = if keep || space == WhiteSpace::PreLine {
        text.split('\n').collect()
    } else {
        vec![text]
    };
    let mut out = Vec::new();
    for paragraph in paragraphs {
        let pieces: Vec<_> = if keep {
            paragraph.split_inclusive(' ').collect()
        } else {
            paragraph.split_ascii_whitespace().collect()
        };
        let mut line = String::new();
        for piece in pieces {
            let gap = if keep || line.is_empty() { "" } else { " " };
            let trial = format!("{line}{gap}{piece}");
            if !line.is_empty()
                && !matches!(space, WhiteSpace::Pre | WhiteSpace::Nowrap)
                && limit.is_some_and(|w| width(trial.trim_end_matches(' ')) > w)
            {
                let ink = width(line.trim_end_matches(' '));
                out.push((line, ink));
                line = piece.to_owned();
            } else {
                line = trial;
            }
        }
        let ink = width(line.trim_end_matches(' '));
        out.push((line, ink));
    }
    out
}

#[test]
fn seeded_line_advance_keeps_spaces_and_exact_breaks() {
    use WhiteSpace::*;
    for space in [Normal, Nowrap, Pre, PreWrap, PreLine] {
        for text in [
            "",
            "\n",
            "\n\n a\n",
            "  ",
            " a  b c  ",
            "w i W i",
            "\t   a\tb\r\nc\u{a0}  d",
            "a \u{2003} b",
            "a\x0cb",
            "ab \t  窓 X",
            "oversize   word \n   \n",
            "🚀 a \u{a0} ",
            "i\t \n \n \n tail ",
        ] {
            for limit in (0..=width(text) + 1).map(Some).chain([None]) {
                let mut actual = Vec::new();
                each_line(text, limit, space, false, &mut |line, ink| {
                    actual.push((line.to_owned(), ink));
                    true
                });
                assert_eq!(
                    actual,
                    reference(text, limit, space),
                    "{space:?} {text:?} {limit:?}"
                );
            }
        }
    }
}

#[test]
fn overwide_words_split_only_at_grapheme_boundaries() {
    use WhiteSpace::*;
    let cases = [
        ("wwwwwwwwwwww", "wwwww", vec!["wwwww", "wwwww", "ww"]),
        ("ww wwwwww w", "wwwww", vec!["ww", "wwwww", "w w"]),
        ("ab wwww", "wwww", vec!["ab", "wwww"]),
        ("e\u{301}e\u{301}", "e", vec!["e\u{301}", "e\u{301}"]),
        ("👨‍👩‍👧‍👦🐻", "w", vec!["👨‍👩‍👧‍👦", "🐻"]),
        ("👋🏻🏁", "", vec!["👋🏻", "🏁"]),
        (
            "ww wwwwww w",
            "w",
            vec!["w", "w", "w", "w", "w", "w", "w", "w", "w"],
        ),
        ("👋🏻 🏁", "", vec!["👋🏻", "🏁"]),
        ("a \u{301}w", "", vec!["a", " \u{301}", "w"]),
        ("\u{a0}a", "", vec!["\u{a0}", "a"]),
        ("x \u{a0}w", "?", vec!["x", "\u{a0}", "w"]),
        ("a", "w", vec!["a"]),
    ];
    for (text, capacity, want) in cases {
        for ws in [Normal, PreLine, PreWrap, Pre, Nowrap] {
            let mut lines = Vec::new();
            let lim = Some(width(capacity));
            assert!(each_line(text, lim, ws, true, &mut |line, ink| {
                lines.push(line.trim_end_matches(' ').to_owned());
                assert_eq!(width(line.trim_end_matches(' ')), ink);
                true
            }));
            if matches!(ws, Pre | Nowrap) {
                assert_eq!(lines, [text]);
            } else {
                assert_eq!(lines, want, "{text:?} {ws:?}");
            }
            let mut calls = 0;
            assert!(!each_line(text, lim, ws, true, &mut |_, _| {
                calls += 1;
                false
            }));
            assert_eq!(calls, 1);
        }
    }
}

#[test]
fn seeded_intrinsic_width_keeps_words_except_under_anywhere() {
    use exact_scene::text::{Paragraph, ResolvedStyle, TextRun};
    use exact_schema::OverflowWrap::*;
    use AxisOffer::*;

    let style = ResolvedStyle::initial();
    let runs = [TextRun::new("e", style), TextRun::new("\u{301}w", style)];
    let measure = |wrap, width| {
        let mut paragraph = Paragraph::initial(style);
        paragraph.overflow_wrap = wrap;
        Measurer.measure(&Measurement {
            runs: &runs,
            paragraph,
            width,
            height: MaxContent,
            exclusions: &[],
            atoms: Default::default(),
        })
    };
    let word = width("e\u{301}w") as f32;
    let cluster = width("e\u{301}").max(width("w")) as f32;
    for policy in [Normal, BreakWord, Anywhere] {
        assert_eq!(measure(policy, MaxContent).width, word);
        let minimum = if policy == Anywhere { cluster } else { word };
        assert_eq!(measure(policy, MinContent).width, minimum, "{policy:?}");
    }
}

#[test]
fn seeded_extreme_sizes_report_their_whole_height() {
    use exact_scene::text::{Paragraph, ResolvedStyle, TextRun};
    let style = ResolvedStyle {
        font_size: 256_000.,
        ..ResolvedStyle::initial()
    };
    let text = vec!["w".repeat(150); 100].join("\n");
    let mut paragraph = Paragraph::initial(style);
    paragraph.white_space = WhiteSpace::PreWrap;
    paragraph.overflow_wrap = exact_schema::OverflowWrap::Anywhere;
    let metrics = Measurer.measure(&Measurement {
        runs: &[TextRun::new(&text, style)],
        paragraph,
        width: AxisOffer::Definite(1.),
        height: AxisOffer::MaxContent,
        exclusions: &[],
        atoms: Default::default(),
    });
    // 15,000 lines of one letter, each 18 pixels at 16,000 times the strike.
    assert_eq!(metrics.height, 4_320_000_000.);
}

#[test]
fn seeded_bitmap_without_graphemes_requires_the_wrap_feature() {
    for policy in ["normal", "anywhere", "break-word"] {
        let plan = contract::compile(&format!(
            r#"component App:
  view:
    text "filename" overflow-wrap="{policy}"
"#
        ))
        .unwrap();
        let result = check_whole_words(&plan);
        if policy == "normal" {
            result.unwrap();
        } else {
            let reason = result.unwrap_err();
            assert!(reason.contains("overflow-wrap") && reason.contains("bitmap-wrap"));
        }
    }
}
