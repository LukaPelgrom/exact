use super::*;

fn paint_slow(
    p: &Prepared,
    start: usize,
    b: BreakPoint,
    origin: f64,
    available: f64,
    shaper: &mut dyn Shaper,
) -> (Line, f64) {
    let p = p.as_ref();
    let mut job = PaintJob::new(p, start, b, LayoutUnit::ZERO, origin, available);
    job.synchronous = true;
    // Bypass fast path by stepping the state machine directly.
    while job.find_ends(p) {}
    loop {
        if job.step(p, shaper) == Poll::Ready(true) {
            return job.finish(p);
        }
    }
}

#[test]
fn fast_ltr_paint_and_intrinsic_match_full_state_machine() {
    let samples = [
        (
            Direction::Ltr,
            "The quick brown fox jumps over the lazy dog near the river bank.",
        ),
        (Direction::Ltr, "SingleWord"),
        (
            Direction::Ltr,
            "Tabs? No, plain punctuation: (hello), [world], {123.45}!",
        ),
        (
            Direction::Ltr,
            "Mixed LTR with Arabic مرحبا بالعالم and back to English 2026.",
        ),
        (
            Direction::Ltr,
            "日本語の段落も禁則処理と約物の詰めを含めて折り返されます。",
        ),
        (
            Direction::Rtl,
            "يدعم المحرك تشكيل النصوص العربية من اليمين إلى اليسار مع الحركات والروابط بدقة كاملة.",
        ),
        (
            Direction::Rtl,
            "טקסט בעברית מוצג מימין לשמאל עם סידור דו-כיווני מדויק בכל רוחב עמודה.",
        ),
    ];
    for (dir, text) in samples {
        for align in [
            TextAlign::Left,
            TextAlign::Start,
            TextAlign::Center,
            TextAlign::Right,
            TextAlign::End,
            TextAlign::Justify,
        ] {
            for indent in [LayoutUnit::ZERO, LayoutUnit::from_raw(12 * 64)] {
                let mut shaper = DeterministicShaper { em: 14. };
                let style = TextStyle {
                    text_align: align,
                    ..Default::default()
                };
                let settings = Settings {
                    width: LayoutUnit::from_raw(180 * 64),
                    indent,
                    direction: dir,
                    ..Default::default()
                };
                let p =
                    Prepared::new(&Items::plain(text), &[style], settings, &mut shaper).unwrap();
                // Verify fast `layout` lines match slow `paint_slow` bit-for-bit.
                let lines = p.layout(&mut shaper, None);
                for line in &lines {
                    let start = p.flow.index(line.bytes.start);
                    let b = *p
                        .breaks
                        .iter()
                        .find(|b| b.byte() == line.bytes.end)
                        .unwrap();
                    let line_indent = if start == 0 { indent.to_f64() } else { 0. };
                    let avail = p.settings.width.to_f64() - line_indent;
                    let (mut slow, _) = paint_slow(&p, start, b, line_indent, avail, &mut shaper);
                    slow.block = line.block;
                    assert_eq!(line, &slow, "align={align:?} indent={indent:?} text={text}");
                }
                // Verify fast `min_content_width` & `max_content_width` match slow `paint_slow`.
                for is_min in [false, true] {
                    let fast_w = if is_min {
                        p.min_content_width(&mut shaper)
                    } else {
                        p.max_content_width(&mut shaper)
                    };
                    let mut slow_max: f64 = 0.;
                    let mut start = 0;
                    for &b in &p.breaks {
                        let end = p.flow.index(b.byte());
                        let st = &p.styles[p.flow.style(end - 1)];
                        let ordinary = b.kind != BreakKind::Emergency
                            || st.overflow_wrap == OverflowWrap::Anywhere
                            || st.word_break == WordBreak::BreakWord;
                        if !(matches!(b.kind, BreakKind::Forced | BreakKind::End)
                            || is_min && ordinary)
                        {
                            continue;
                        }
                        let seg_indent = if start == 0 { indent.to_f64() } else { 0. };
                        let (ln, used) = paint_slow(&p, start, b, seg_indent, 0., &mut shaper);
                        let contrib = if is_min && unit(used, Rounding::Ceil) == ln.used {
                            p.minimum_line_width(&ln).to_f64()
                        } else {
                            used
                        };
                        slow_max = slow_max.max(seg_indent + contrib);
                        start = end;
                    }
                    assert_eq!(
                        fast_w,
                        unit(slow_max, Rounding::Ceil),
                        "intrinsic min={is_min} align={align:?} text={text}"
                    );
                }
            }
        }
    }
}

#[test]
fn forced_break_and_wide_lines_match_full_state_machine() {
    let long_line =
        "let value = compute_layout_metrics(node, available_width, cache_key); ".repeat(4);
    let multi =
        alloc::format!("fn first_line(x: usize) -> usize {{\n    {long_line}\n    x + 1\n}}\n");
    for ws in [WhiteSpace::Pre, WhiteSpace::PreWrap, WhiteSpace::PreLine] {
        for align in [
            TextAlign::Left,
            TextAlign::Center,
            TextAlign::Right,
            TextAlign::Justify,
        ] {
            for omitted in [None, Some(PlaceRule::NewlineRange)] {
                let mut shaper = DeterministicShaper { em: 13.3 };
                let style = TextStyle {
                    white_space: ws,
                    text_align: align,
                    ..Default::default()
                };
                #[allow(unused_mut)]
                let mut settings = Settings {
                    width: LayoutUnit::from_raw(3200 * 64),
                    ..Default::default()
                };
                #[cfg(debug_assertions)]
                {
                    settings.omitted = omitted;
                }
                let p =
                    Prepared::new(&Items::plain(&multi), &[style], settings, &mut shaper).unwrap();
                let lines = p.layout(&mut shaper, None);
                for line in &lines {
                    let start = p.flow.index(line.bytes.start);
                    let b = *p
                        .breaks
                        .iter()
                        .find(|b| b.byte() == line.bytes.end)
                        .unwrap();
                    let (mut slow, _) =
                        paint_slow(&p, start, b, 0., p.settings.width.to_f64(), &mut shaper);
                    slow.block = line.block;
                    assert_eq!(line, &slow, "ws={ws:?} align={align:?} omitted={omitted:?}");
                }
            }
        }
    }
}

#[test]
fn cached_probes_check_the_glyph_budget_before_visiting_a_cluster() {
    let mut shaper = DeterministicShaper { em: 10. };
    let mut p = Prepared::new(
        &Items::plain("a"),
        &[TextStyle::default()],
        Settings::default(),
        &mut shaper,
    )
    .unwrap();
    let run = &mut alloc::rc::Rc::get_mut(&mut p.core).unwrap().runs[0];
    let count = STEPS_PER_CHARGE + 1;
    run.glyphs = vec![run.glyphs[0]; count].into_boxed_slice();
    let b = *p.breaks.last().unwrap();
    for limit in [count, STEPS_PER_CHARGE] {
        let mut visited = 0;
        let line = check_simple_ltr(
            p.as_ref(),
            0,
            1,
            0,
            1,
            b,
            shaper.capabilities(),
            limit,
            |(_, glyphs)| visited += glyphs.len(),
        );
        assert_eq!(line.is_some(), limit == count);
        assert_eq!(visited, if limit == count { count } else { 0 });
    }
}

#[test]
fn fast_paint_charges_for_every_cell_including_the_newline() {
    let mut shaper = DeterministicShaper { em: 13.3 };
    let style = TextStyle {
        white_space: WhiteSpace::Pre,
        ..Default::default()
    };
    for cells in [
        STEPS_PER_CHARGE,
        STEPS_PER_CHARGE + 1,
        4 * STEPS_PER_CHARGE,
        4 * STEPS_PER_CHARGE + 1,
    ] {
        let text = alloc::format!("{}\n", "x".repeat(cells - 1));
        let p = Prepared::new(
            &Items::plain(&text),
            core::slice::from_ref(&style),
            Settings::default(),
            &mut shaper,
        )
        .unwrap();
        let b = *p.breaks.last().unwrap();
        let mut job = PaintJob::new(p.as_ref(), 0, b, LayoutUnit::ZERO, 0., 8000.);
        let needed = cells.div_ceil(STEPS_PER_CHARGE) as u32;
        let mut short = Budget::new(needed - 1);
        assert!(job
            .try_paint_simple_ltr(p.as_ref(), &mut shaper, &mut short)
            .is_none());
        assert_eq!(short.remaining, needed - 1);

        let mut budget = Budget::new(needed);
        let result = job.try_paint_simple_ltr(p.as_ref(), &mut shaper, &mut budget);
        if needed > 4 {
            assert!(result.is_none());
            assert_eq!(budget.remaining, needed);
        } else {
            let Some(Poll::Ready(fast)) = result else {
                panic!("fast path declined {cells} cells");
            };
            assert_eq!(budget.remaining, 0);
            assert_eq!(fast.0.text_ranges.len(), 1);
            assert_eq!(fast, paint_slow(&p, 0, b, 0., 8000., &mut shaper));
        }
    }
}

#[test]
fn streaming_measure_and_spill_fast_paint_match_slow_past_inline_run_cap() {
    struct AlternatingShaper;
    impl Shaper for AlternatingShaper {
        fn shape(&mut self, req: &ShapeRequest<'_>) -> ShapedRun {
            let glyphs = req.paragraph[req.target.clone()]
                .char_indices()
                .map(|(off, ch)| Glyph {
                    id: ch as u32,
                    advance: if ch.is_ascii() { 7.0 } else { 11.0 },
                    x_offset: 0.0,
                    y_offset: 0.0,
                    cluster: (req.target.start + off) as u32,
                })
                .collect::<Vec<_>>();
            let n = glyphs.len();
            ShapedRun {
                glyphs: glyphs.into(),
                font: req.font,
                unsafe_to_break: Some(vec![false; n]),
                unsafe_to_concat: Some(vec![false; n]),
            }
        }
        fn metrics(&mut self, font: FontId) -> FontMetrics {
            FontMetrics {
                ascent: if font == FontId(0) { 12.0 } else { 14.0 },
                descent: 4.0,
                line_gap: 1.0,
                x_height: 7.0,
                alphabetic_baseline: 0.0,
                ideographic_baseline: 0.0,
                hanging_baseline: 0.0,
            }
        }
        fn fallback(
            &mut self,
            text: &str,
            style: &FontStyle,
            _: Lang,
        ) -> Vec<(Range<usize>, FontId)> {
            let mut out: Vec<(Range<usize>, FontId)> = Vec::new();
            for (i, ch) in text.char_indices() {
                let font = if ch.is_ascii() { style.font } else { FontId(1) };
                let end = i + ch.len_utf8();
                if let Some(last) = out.last_mut().filter(|r| r.1 == font) {
                    last.0.end = end;
                } else {
                    out.push((i..end, font));
                }
            }
            out
        }
        fn word_boundaries(&mut self, _: &str, _: Lang) -> Option<Segmentation> {
            None
        }
        fn capabilities(&self) -> ShaperCapabilities {
            ShaperCapabilities {
                range_in_context: true,
                unsafe_to_break: true,
                unsafe_to_concat: true,
            }
        }
    }

    // 20 alternating ASCII/non-ASCII runs on a single line exceed the 16-run inline buffer.
    let text = "aé".repeat(10);
    let mut shaper = AlternatingShaper;
    let style = TextStyle::default();
    let settings = Settings {
        width: LayoutUnit::from_raw(2000 * 64),
        ..Default::default()
    };
    let p = Prepared::new(
        &Items::plain(&text),
        core::slice::from_ref(&style),
        settings,
        &mut shaper,
    )
    .unwrap();
    assert_eq!(p.runs.len(), 20);
    let b = *p.breaks.last().unwrap();
    let (range, used) =
        simple_ltr_line_range(p.as_ref(), 0, b, 0., 2000., shaper.capabilities()).unwrap();
    let (slow, slow_used) = paint_slow(&p, 0, b, 0., 2000., &mut shaper);
    assert_eq!(used.to_bits(), slow_used.to_bits());
    assert_eq!(range.height, slow.height);
    assert_eq!(range.baseline, slow.baseline);
    assert_eq!(range.used, slow.used);
    let lines = p.layout(&mut shaper, None);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0], slow);
}
