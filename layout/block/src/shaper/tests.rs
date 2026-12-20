use super::*;

#[test]
fn failed_run_retains_the_deterministic_glyphs_in_both_directions() {
    for repeat in [4096, 32768] {
        let text: ShapeParagraph = format!("a{}z", "éあ".repeat(repeat)).into();
        for level in [BidiLevel(0), BidiLevel(1)] {
            let input = ShapeInput {
                paragraph: text.clone(),
                target: 1..text.len() - 1,
                context: 0..text.len(),
                font: FontId(1),
                features: Default::default(),
                level,
                script: Script(0),
                lang: Lang::default(),
                metric_revision: 0,
            };
            let expect = DeterministicShaper { em: 12. }.shape(&input.request());
            let mut shaper = BatchShaper::default();
            shaper.em.insert(input.font, 12.);
            shaper
                .ready
                .insert(input.clone(), Some(Err(ShapeFailure::Unavailable)));
            let start = std::time::Instant::now();
            let mut polls = 0;
            let got = loop {
                polls += 1;
                if let Poll::Ready(run) = shaper.poll_shape(&input.request()) {
                    break run;
                }
            };
            let bytes = input.target.len();
            assert!(polls >= 1 + 2 * bytes.div_ceil(FALLBACK_BYTES_PER_POLL));
            assert!(polls <= 1 + 2 * bytes.div_ceil(FALLBACK_BYTES_PER_POLL - 3));
            assert_eq!(got.font, expect.font);
            assert_eq!(got.glyphs, expect.glyphs);
            assert_eq!(got.unsafe_to_break, expect.unsafe_to_break);
            assert_eq!(got.unsafe_to_concat, expect.unsafe_to_concat);
            println!(
                "{bytes} bytes, {polls} polls, {} ns",
                start.elapsed().as_nanos()
            );
        }
    }
}

#[test]
fn inline_em_and_metrics_caches_avoid_single_font_hashmap_and_spill_accurately() {
    let mut shaper = BatchShaper::default();
    let style0 = TextStyle {
        font: FontStyle {
            font: FontId(11),
            size: 14.,
            ..Default::default()
        },
        ..Default::default()
    };
    shaper.configure(core::slice::from_ref(&style0), 0, EnvRevision(1), Epoch(1));
    assert!(shaper.em.is_empty(), "single font stays in inline em0 slot");
    assert_eq!(shaper.em_get(FontId(11)), Some(14.));
    let m0 = shaper.metrics(FontId(11));
    assert!(
        shaper.metrics.is_empty(),
        "single font metrics stays in inline metrics0 slot"
    );
    assert_eq!(shaper.metrics(FontId(11)), m0);

    let style1 = TextStyle {
        font: FontStyle {
            font: FontId(22),
            size: 20.,
            ..Default::default()
        },
        ..Default::default()
    };
    shaper.configure(&[style0, style1], 0, EnvRevision(1), Epoch(1));
    assert_eq!(shaper.em_get(FontId(11)), Some(14.));
    assert_eq!(shaper.em_get(FontId(22)), Some(20.));
    let m1 = shaper.metrics(FontId(22));
    assert_eq!(shaper.metrics(FontId(11)), m0);
    assert_eq!(shaper.metrics(FontId(22)), m1);
    assert_ne!(m0.ascent, m1.ascent);
}
