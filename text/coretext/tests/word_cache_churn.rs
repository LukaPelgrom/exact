//! Rollover and repeated paragraph measurements for `CoreTextShaper`'s word cache.
#![cfg(target_os = "macos")]
use exact_layout::*;
use exact_text_coretext::CoreTextShaper;
use std::time::Instant;

fn req<'a>(text: &'a str, font: FontId, features: FeatureSetId) -> ShapeRequest<'a> {
    ShapeRequest {
        paragraph: text,
        shared: None,
        context: 0..text.len(),
        target: 0..text.len(),
        font,
        features,
        level: BidiLevel(0),
        script: Script(0),
        lang: Lang(0),
    }
}

#[test]
#[ignore = "release measurement"]
fn bench_coretext_word_cache_rollover_and_long_paragraphs() {
    let mut shaper = CoreTextShaper::default();
    let style = FontStyle {
        font: FontId(0),
        size: 15.0,
        ..Default::default()
    };
    let hot_words = [
        "the", "and", "with", "from", "that", "this", "return", "const", "let", "mut", "self",
        "node", "style", "layout", "width", "height", "margin", "padding", "frame", "line", "text",
        "glyph", "font", "size", "color", "block", "flex", "grid", "scroll", "offset",
    ];
    let hot_line = hot_words.join(" ");
    let font = shaper.fallback(&hot_line, &style, Lang(0))[0].1;
    let _ = shaper.shape(&req(" ", font, style.features));
    let _ = shaper.shape(&req(&hot_line, font, style.features));

    // Build 4,500 unique words (more than 24,576 glyphs) interleaved with hot words.
    let mut churn_lines = Vec::with_capacity(500);
    for i in 0..500 {
        let mut parts = Vec::with_capacity(14);
        for k in 0..9 {
            parts.push(format!("tok{:04}x{}", i * 9 + k, (i + k) % 97));
        }
        for k in 0..5 {
            parts.push(hot_words[(i * 5 + k) % hot_words.len()].to_owned());
        }
        churn_lines.push(parts.join(" "));
    }

    // Populate past cache limit, then re-shape hot words across repeated waves.
    let t0 = Instant::now();
    let mut glyphs = 0usize;
    for line in &churn_lines {
        glyphs += shaper.shape(&req(line, font, style.features)).glyphs.len();
    }
    let churn_us = t0.elapsed().as_nanos() as f64 / 1000.0;

    // Immediately after rollover, measure shaping 400 hot paragraphs (simulating scrollback/UI chrome).
    let hot_paragraphs: Vec<String> = (0..400)
        .map(|i| {
            (0..20)
                .map(|k| hot_words[(i + k * 3) % hot_words.len()])
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    let t1 = Instant::now();
    for p in &hot_paragraphs {
        glyphs += shaper.shape(&req(p, font, style.features)).glyphs.len();
    }
    let post_rollover_us = t1.elapsed().as_nanos() as f64 / 1000.0;

    // Long all-hit paragraph (179 parts).
    let long_para = std::iter::repeat_n(hot_line.as_str(), 3)
        .collect::<Vec<_>>()
        .join(" ");
    let _ = shaper.shape(&req(&long_para, font, style.features));
    let t2 = Instant::now();
    for _ in 0..400 {
        glyphs += shaper
            .shape(&req(&long_para, font, style.features))
            .glyphs
            .len();
    }
    let long_us = t2.elapsed().as_nanos() as f64 / 1000.0;

    println!(
        "BENCH coretext_churn_500lines: total_us={churn_us:.1} post_rollover_400_us={post_rollover_us:.1} long_para_400_us={long_us:.1} glyphs={glyphs}"
    );
}
