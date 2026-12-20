use super::*;

/// Cost law (LLP 1177.010 W10, LLP 1186 §3.2): the level a removed
/// character takes from the character before it is sought a cell a
/// step, and the removed characters before it share the search. A
/// strong character, `n` characters the algorithm removes and a strong
/// one, painted without the rule that puts a removed character beside
/// the cell after it: `n` cells read, one a step at most, at 512 and
/// 4,096. Seeded: the search run to its end in one step.
#[test]
fn a_removed_characters_level_is_sought_a_cell_a_step() {
    for n in [512usize, 4096] {
        let text: String = core::iter::once('a')
            .chain(core::iter::repeat_n('\u{ad}', n))
            .chain(core::iter::once('b'))
            .collect();
        let paragraph = resolve(&text, Some(0));
        assert_eq!(paragraph.levels.len(), n + 2);
        assert!(paragraph.levels[1..=n].iter().all(Option::is_none));
        let run = |whole: bool| {
            let mut order = VisualOrder::new(0..n + 2, 0, None).with_paint_positions(false);
            order.whole_seek = whole;
            let (mut steps, mut widest) = (0, 0);
            loop {
                let before = order.level_reads;
                let done = order.step(&paragraph);
                steps += 1;
                widest = widest.max(order.level_reads - before);
                if done {
                    return (order.level_reads, widest, steps, order.result.levels);
                }
            }
        };
        let (reads, widest, steps, levels) = run(false);
        assert_eq!(levels, vec![Some(0); n + 2]);
        assert_eq!((reads, widest), (n, 1));
        let (seeded, whole, _, seeded_levels) = run(true);
        assert_eq!((seeded, seeded_levels), (reads, levels));
        assert_eq!(whole, n);
        println!("{n} removed: {reads} cells read in {steps} steps; seeded {whole} in one step");
    }
}

/// Differential check (LLP 1186.001 D4b): the pure-LTR fast path matches
/// the full UAX #9 algorithm bit-for-bit across ASCII, Latin, digits,
/// separators, currency terminators, nested/overflowing brackets, tabs,
/// paragraph breaks, combining marks and seeded checkpoints.
#[test]
fn pure_ltr_fast_path_matches_full_uax9() {
    let cases = [
        "",
        "hello world",
        "Cost ($1)\n2 + 3\r\nend",
        "e\u{0301}clair\u{2029}\u{0301}next",
        "Café (x\n12)\r\n",
        "Order #12345: $99.50 (+12.5% / -3,400.00)",
        "a (b [c {d}]) + 1-2 = -1\tend",
        "(((1 + 2) * (3 - 4)) / 5)",
        &format!("{}x{}", "(".repeat(66), ")".repeat(66)),
        "Café résumé naïve 2026-12-07 100%",
    ];
    for text in cases {
        for requested in [None, Some(0)] {
            let fast = resolve(text, requested);
            let slow = resolve_slow_reference(text, requested);
            assert_eq!(
                fast, slow,
                "pure-LTR fast path diverged for text={text:?} requested={requested:?}"
            );
        }
        let full = resolve(text, Some(0));
        if let Some(cp) = full.checkpoints.first() {
            let tail = &text[cp.byte..];
            let fast_tail = resume(tail, cp);
            let slow_tail = resolve_slow_reference_seeded(tail, cp);
            assert_eq!(
                fast_tail, slow_tail,
                "seeded pure-LTR diverged for {text:?}"
            );
        }
    }
    for non_ltr in [
        "hello \u{05d0}\u{05d1}",
        "price 100 \u{0627}\u{0644}",
        "a\u{2067}b\u{2069}c",
        "soft\u{00ad}hyphen",
    ] {
        assert_eq!(
            resolve(non_ltr, Some(0)),
            resolve_slow_reference(non_ltr, Some(0))
        );
    }
    assert_eq!(
        resolve("hello 123", Some(1)),
        resolve_slow_reference("hello 123", Some(1))
    );
}

#[test]
fn flat_bidi_matches_isolating_sequences_and_restarts() {
    for text in [
        "… ا123 (a[ב] ٣) \u{301} 45!",
        "abc 12\nا123 (ב)\u{2029}e\u{301}",
        " 1.2 אב (x)\u{301} [س 34] z",
        "abc ([ب) 12] (ג) a",
        &"א(abc [ع] 12)".repeat(300),
    ] {
        for base in [None, Some(0), Some(1)] {
            let full = resolve_slow_reference(text, base);
            assert_eq!(resolve(text, base), full);
            for cp in full.checkpoints.iter().take(4) {
                let tail = &text[cp.byte..];
                assert_eq!(resume(tail, cp), resolve_slow_reference_seeded(tail, cp));
            }
        }
    }
}

#[test]
fn ascii_bidi_tables_match_unicode_tables() {
    for b in 0u8..128 {
        let ch = b as char;
        assert_eq!(is_non_bn_ascii(b), bidi_class(ch) != BN);
        assert_eq!(ASCII_BIDI[b as usize], bidi_class(ch), "byte {b:#x}");
        assert_eq!(
            ascii_bidi_bracket(b).map(|(p, k)| (p as char, k)),
            bidi_bracket(ch),
            "bracket byte {b:#x}"
        );
    }
}

fn resolve_slow_reference(text: &str, requested: Option<u8>) -> Paragraph {
    crate::work::finish(resolve_steps_full_ref(
        text,
        requested,
        None,
        &mut Default::default(),
    ))
}

fn resolve_slow_reference_seeded(text: &str, cp: &Checkpoint) -> Paragraph {
    crate::work::finish(resolve_steps_full_ref(
        text,
        None,
        Some(cp),
        &mut Default::default(),
    ))
}

async fn resolve_steps_full_ref(
    text: &str,
    requested: Option<u8>,
    seed: Option<&Checkpoint>,
    work: &mut crate::work::Work,
) -> Paragraph {
    let mut tagged = String::with_capacity(text.len() + 2);
    tagged.push_str(text);
    tagged.push('\u{00ad}');
    let mut p = resolve_steps(&tagged, requested, seed, true, false, work).await;
    p.levels.pop();
    p.classes.pop();
    p.original.pop();
    p
}

#[test]
fn multiline_ascii_and_bn_mixed_paragraphs_match_full_prepare() {
    use crate::items::Items;
    use crate::lines::{Prepared, Settings};
    let mut shaper = exact_layout::DeterministicShaper { em: 14. };
    let style = exact_layout::TextStyle {
        white_space: exact_layout::WhiteSpace::PreWrap,
        ..Default::default()
    };
    for text in [
        "line one\nline two 12345\nline three (a + b)\n",
        "alpha\r\nbeta\ngamma",
        &format!("{}\n{}", "a".repeat(300), "b\x00c\nd"),
    ] {
        let p = Prepared::new(
            &Items::plain(text),
            &[style.clone()],
            Settings::default(),
            &mut shaper,
        )
        .unwrap();
        let editable = Prepared::new_editable(
            &Items::plain(text),
            &[style.clone()],
            Settings::default(),
            &mut shaper,
        )
        .unwrap();
        assert_eq!(
            p.layout(&mut shaper, None),
            editable.layout(&mut shaper, None),
            "multiline ASCII compact bidi diverged from editable full bidi for {text:?}"
        );
    }
}
