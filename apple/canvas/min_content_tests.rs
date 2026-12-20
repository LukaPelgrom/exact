use super::*;
use exact_schema::{AxisOffer, Paragraph, TextRun, TextStyle, WhiteSpace};

fn sample(words: usize, repetitions: usize, wraps: bool) -> (f32, usize, std::time::Duration) {
    let text = "aa ".repeat(words);
    let base = TextStyle::initial();
    let source = [TextRun {
        text: text.as_str().into(),
        style: base,
        edges: Default::default(),
        inline: None,
    }];
    let mut paragraph = Paragraph::initial(base);
    if !wraps {
        paragraph.white_space = WhiteSpace::Nowrap;
    }
    let request = Measurement {
        runs: &source,
        paragraph,
        width: AxisOffer::MinContent,
        height: AxisOffer::MaxContent,
        exclusions: &[],
        atoms: Default::default(),
    };
    let ranges = [MeasureRun {
        text_count: text.len() as u32,
        ..MeasureRun::default()
    }];
    let mut calls = 0;
    let start = std::time::Instant::now();
    let measured = width(&request, &ranges, text.as_bytes(), |parts, _| {
        let mut advance = 0;
        for _ in 0..repetitions {
            calls += 1;
            advance = parts.iter().map(|r| r.text_count).sum::<u32>();
        }
        advance as f32
    });
    (measured, calls, start.elapsed())
}

#[test]
fn min_content_shapes_each_word_once() {
    for words in [8, 64] {
        let passes = |reading: (f32, usize, _)| reading.0 == 2. && reading.1 <= words;
        let measured = sample(words, 1, true);
        let seed = sample(words, 2, true);
        eprintln!("{words} words: {measured:?}; repeated shaping: {seed:?}");
        assert!(passes(measured));
        assert!(!passes(seed));
        assert!(!passes(sample(words, 1, false)));
    }
}

#[test]
fn min_content_soft_hyphen_preserves_arena_with_and_without_existing_dash() {
    for (text, expect_appended) in [
        ("hy\u{ad}phen word", true),
        ("hy\u{ad}phen mid-word", false),
    ] {
        let base = TextStyle::initial();
        let source = [TextRun {
            text: text.into(),
            style: base,
            edges: Default::default(),
            inline: None,
        }];
        let request = Measurement {
            runs: &source,
            paragraph: Paragraph::initial(base),
            width: AxisOffer::MinContent,
            height: AxisOffer::MaxContent,
            exclusions: &[],
            atoms: Default::default(),
        };
        let ranges = [MeasureRun {
            text_count: text.len() as u32,
            ..MeasureRun::default()
        }];
        let orig = text.as_bytes();
        let mut saw_hyphen = false;
        let measured = width(&request, &ranges, orig, |parts, arena| {
            assert!(arena.starts_with(orig), "arena prefix must stay intact");
            let total: u32 = parts
                .iter()
                .map(|r| {
                    let s = &arena[r.text_offset as usize..(r.text_offset + r.text_count) as usize];
                    if s == b"-" {
                        saw_hyphen = true;
                        assert_eq!(arena.len() > orig.len(), expect_appended);
                    }
                    r.text_count
                })
                .sum();
            total as f32
        });
        assert!(saw_hyphen);
        assert!(measured >= 4.0);
    }
}
