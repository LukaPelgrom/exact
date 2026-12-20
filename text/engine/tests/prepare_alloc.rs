//! Allocation and wall-time benchmarks for `Prepared` and `Preparation`.
use exact_layout::*;
use exact_text::{
    items::Items,
    lines::{BalancePolicy, BalanceSearch, Preparation, Prepared, Settings},
};
use std::rc::Rc;
use std::task::Poll;

#[path = "../../../layout/api/tests/support/allocations.rs"]
mod allocations;
use allocations::measure;

#[test]
fn multiline_ltr_resolves_without_extra_bidi_buffers() {
    let cost = |text: &str| {
        let (p, allocations, bytes, _) = measure(|| exact_text::bidi::resolve(text, None));
        assert!(p.levels.iter().all(|&level| level == Some(0)));
        (allocations, bytes)
    };
    for line in ["Total ($12)", "Cafe\u{301} (12)"] {
        let text = line.repeat(64);
        let plain = cost(&text);
        assert_eq!(plain, cost(&text.replace(' ', "\n")));
        assert!(plain.0 <= if text.is_ascii() { 3 } else { 4 });
    }
}

#[test]
fn balance_measures_cached_candidates_without_allocating_lines() {
    struct Probe(Vec<usize>);
    impl BalanceSearch for Probe {
        fn poll(
            &mut self,
            budget: &mut Budget,
            width: &mut dyn FnMut(usize, usize, &mut Budget) -> Poll<f64>,
        ) -> Poll<Vec<usize>> {
            let (widths, allocations, bytes, _) = measure(|| {
                [
                    width(0, self.0[0], budget),
                    width(self.0[0], self.0[1], budget),
                ]
            });
            assert_eq!(widths, [Poll::Ready(23.), Poll::Ready(20.)]);
            assert_eq!((allocations, bytes), (0, 0));
            Poll::Ready(std::mem::take(&mut self.0))
        }
    }
    let mut shaper = DeterministicShaper { em: 10. };
    let p = Prepared::new(
        &Items::plain("aa bb"),
        &[TextStyle::default()],
        Settings {
            indent: LayoutUnit::from_raw(3 * 64),
            width: LayoutUnit::from_raw(25 * 64),
            ..Default::default()
        },
        &mut shaper,
    )
    .unwrap();
    let policy = BalancePolicy {
        select: |_, greedy, _, _| Box::new(Probe(greedy.to_vec())),
        max_lines: 2,
    };
    assert_eq!(p.balanced(&mut shaper, policy), p.layout(&mut shaper, None));
}

#[test]
fn measuring_cached_runs_does_not_allocate() {
    let cost = |text: &str, runs| {
        let settings = Settings {
            width: LayoutUnit::from_raw(2000 * 64),
            ..Default::default()
        };
        let p = Prepared::new(
            &Items::plain(text),
            &[TextStyle::default()],
            settings,
            &mut DeterministicShaper::default(),
        )
        .unwrap();
        assert_eq!(p.runs.len(), runs);
        let (line, allocations, bytes, _) = measure(|| {
            p.next_line_fast(&mut Default::default(), p.offer())
                .unwrap()
        });
        assert!(line.is_exact());
        assert_eq!(line.into_inner().bytes, (0, text.len()));
        (allocations, bytes)
    };
    assert_eq!(cost(&"a".repeat(20), 1), (0, 0));
    assert_eq!(cost(&"a語".repeat(10), 20), (0, 0));
}

#[test]
fn scheduled_and_sync_preparation_match_on_plain_and_pre_lines() {
    let styles = [TextStyle::default()];
    let mut shaper = DeterministicShaper::default();
    let settings = Settings {
        width: LayoutUnit::from_f64(240.0, Rounding::Trunc).unwrap(),
        ..Default::default()
    };
    for sample in [
        "    pub fn resolve_border_axis(value: LengthValue, basis: Option<U>) -> Option<U> {",
        "The quick brown fox jumps over the lazy dog while scrolling through a transcript.",
        "line one\nline two\nline three",
    ] {
        let items = Items::plain(sample);
        let sync_p = Prepared::new(&items, &styles, settings.clone(), &mut shaper).unwrap();
        let sync_lines = sync_p.layout(&mut shaper, None);

        let arena = FragmentArena::default();
        let mut sched_items = Preparation::<DeterministicShaper>::collect_items(arena.clone());
        sched_items.push_text(sample, 0, 0);
        let mut prep = Preparation::new(
            sched_items,
            Rc::new(styles.to_vec()),
            settings.clone(),
            DeterministicShaper::default(),
            Some(settings.width),
            &CalcTable::default(),
            None,
            arena,
        )
        .unwrap();
        let (sched_p, mut sched_shaper) = loop {
            match prep.step(&mut Budget::new(u32::MAX)) {
                Poll::Ready(res) => break res.unwrap(),
                Poll::Pending => {}
            }
        };
        let sched_lines = sched_p.layout(&mut sched_shaper, None);
        assert_eq!(sync_lines, sched_lines);
    }
}

#[test]
#[ignore = "release measurement"]
fn bench_text_engine_prepare_allocs() {
    let lines: Vec<Items> = (0..200)
        .map(|i| {
            Items::plain(&format!(
                "    let entry_{i} = resolve_item(node_{i}, width, height, padding, margin);"
            ))
        })
        .collect();
    let styles = [TextStyle::default()];
    let settings = Settings {
        width: LayoutUnit::from_f64(320.0, Rounding::Trunc).unwrap(),
        ..Default::default()
    };
    let mut shaper = DeterministicShaper::default();
    for items in &lines[..4] {
        let _ = Prepared::new(items, &styles, settings.clone(), &mut shaper).unwrap();
    }

    let (_, allocs, bytes, ns) = measure(|| {
        let mut total_breaks = 0usize;
        for items in &lines {
            let p = Prepared::new(items, &styles, settings.clone(), &mut shaper).unwrap();
            total_breaks += p.breaks.len();
        }
        total_breaks
    });
    println!(
        "BENCH text_prepare_sync_200: total_us={:.1} per_line_us={:.2} allocs/line={:.2} bytes/line={:.1}",
        ns as f64 / 1000.0,
        ns as f64 / lines.len() as f64 / 1000.0,
        allocs as f64 / lines.len() as f64,
        bytes as f64 / lines.len() as f64,
    );

    let rc_styles = Rc::new(styles.to_vec());
    let calc = CalcTable::default();
    let raw_lines: Vec<String> = (0..200)
        .map(|i| {
            format!("    let entry_{i} = resolve_item(node_{i}, width, height, padding, margin);")
        })
        .collect();
    let (_, s_allocs, s_bytes, s_ns) = measure(|| {
        let arena = FragmentArena::default();
        let mut shaper = DeterministicShaper::default();
        let mut total = 0usize;
        for s in &raw_lines {
            let mut items = Preparation::<DeterministicShaper>::collect_items(arena.clone());
            items.push_text(s, 0, 0);
            let mut prep = Preparation::new(
                items,
                rc_styles.clone(),
                settings.clone(),
                shaper,
                Some(settings.width),
                &calc,
                None,
                arena.clone(),
            )
            .unwrap();
            let (p, ret) = loop {
                match prep.step(&mut Budget::new(u32::MAX)) {
                    Poll::Ready(res) => break res.unwrap(),
                    Poll::Pending => {}
                }
            };
            shaper = ret;
            total += p.breaks.len();
        }
        total
    });
    println!(
        "BENCH text_prepare_sched_200: total_us={:.1} per_line_us={:.2} allocs/line={:.2} bytes/line={:.1}",
        s_ns as f64 / 1000.0,
        s_ns as f64 / raw_lines.len() as f64 / 1000.0,
        s_allocs as f64 / raw_lines.len() as f64,
        s_bytes as f64 / raw_lines.len() as f64,
    );
    assert!(
        allocs <= 20 * lines.len(),
        "{allocs} allocations for synchronous text"
    );
    assert!(
        s_allocs <= 21 * lines.len(),
        "{s_allocs} allocations for scheduled text"
    );
}

#[test]
fn long_words_do_not_allocate_a_token_per_scalar() {
    use exact_text::linebreak::opportunities;
    let text = "e\u{301}".repeat(4096);
    let (breaks, allocs, bytes, _) = measure(|| opportunities(&text, Default::default()));
    assert_eq!(breaks.len(), 1);
    assert_eq!(breaks[0].byte, text.len());
    println!("{allocs} allocations, {bytes} bytes for a single break");
    assert!(allocs <= 1 && bytes <= 4096);
}

#[test]
fn uniform_shaping_flags_need_no_heap_storage() {
    use exact_text::{itemize::Run, shaping::CachedRun};
    let run = Run {
        bytes: 0..128,
        level: BidiLevel(0),
        script: exact_text_tables::Script::Latin,
        font: FontId::default(),
        style: 0,
    };
    let shaped = |unsafe_flag| ShapedRun {
        font: run.font,
        glyphs: (0..128)
            .map(|cluster| Glyph {
                cluster,
                id: 1,
                advance: 1.,
                x_offset: 0.,
                y_offset: 0.,
            })
            .collect(),
        unsafe_to_break: Some(vec![unsafe_flag; 128]),
        unsafe_to_concat: Some(vec![false; 128]),
    };
    for unsafe_flag in [false, true] {
        let input = shaped(unsafe_flag);
        let (cached, allocs, _, _) = measure(|| CachedRun::new(run.clone(), input));
        assert_eq!(cached.safe_at(65), !unsafe_flag);
        assert_eq!(allocs, 0);
    }
    for first in [1, 63, 64, 65, 127] {
        let mut input = shaped(false);
        input.unsafe_to_concat.as_mut().unwrap()[first] = true;
        let cached = CachedRun::new(run.clone(), input);
        for byte in 1..128 {
            assert_eq!(cached.safe_at(byte), byte != first);
        }
    }
    let mut short = shaped(false);
    short.unsafe_to_break.as_mut().unwrap().truncate(65);
    let cached = CachedRun::new(run, short);
    assert!(cached.safe_at(64));
    assert!(!cached.safe_at(65));
}
