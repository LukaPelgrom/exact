use super::*;

/// Cost law (LLP 1177.010 W10): finding the white space that trails
/// before the places that end a line reads each cell of the line at
/// most once, however many runs of space and place alternate there.
#[test]
fn the_walk_over_places_that_end_a_line_reads_each_cell_once() {
    for groups in [32usize, 256] {
        let mut items = Items::default();
        items.push_text("X", 0, 0);
        for group in 0..groups {
            let at = 1 + 2 * group;
            items.push_text(" ", at, 0);
            items.push(
                ItemKind::AtomicInline {
                    node: NodeKey {
                        index: group as u32,
                        generation: 0,
                    },
                    width: LayoutUnit::ZERO,
                    height: LayoutUnit::ZERO,
                    baseline: LayoutUnit::ZERO,
                    vertical_align: VerticalAlign::Baseline,
                    out_of_flow: true,
                },
                at + 1..at + 2,
                0,
            );
        }
        let mut shaper = DeterministicShaper { em: 1. };
        let style = TextStyle {
            white_space: WhiteSpace::PreWrap,
            ..Default::default()
        };
        let p = Prepared::new(&items, &[style], Settings::default(), &mut shaper).unwrap();
        let cells = 1 + 2 * groups;
        assert_eq!(p.flow.cells.len(), cells);
        let paint = || {
            let mut job = PaintJob::new(
                p.as_ref(),
                0,
                *p.breaks.last().unwrap(),
                LayoutUnit::ZERO,
                0.,
                1e6,
            );
            while job.find_ends(p.as_ref()) {}
            job
        };
        let job = paint();
        assert_eq!((job.fit_end, job.places), (1, 1));
        for seed in [false, true] {
            let reads = job.end_reads[0] + if seed { paint().end_reads[0] } else { 0 };
            assert_eq!(reads <= cells, !seed);
            println!("{cells} cells, seed {seed}: {reads} of {cells} reads");
        }
    }
}

/// Cost law (LLP 1177.010 W10, LLP 1186 §3.2): the walks that find where
/// a line's content, its trailing white space and its last places end
/// read no cell when the job is built and one a step after, so no call
/// between two yields reads more cells than the paint bound, on the
/// worst line of each walk: places after one character; white space
/// the line keeps with a place after each; places after a taken soft
/// hyphen. Each walk reads a cell of its line at most once and the cell
/// that ends it twice at most, and a paragraph without paint positions reads
/// none. Seeded: each walk run to its end in one step, and a paragraph
/// with no place walked as one that has one.
#[test]
fn no_call_between_two_yields_reads_more_of_a_lines_end_than_the_paint_bound() {
    let place = |index| ItemKind::AtomicInline {
        node: NodeKey {
            index,
            generation: 0,
        },
        width: LayoutUnit::ZERO,
        height: LayoutUnit::ZERO,
        baseline: LayoutUnit::ZERO,
        vertical_align: VerticalAlign::Baseline,
        out_of_flow: true,
    };
    let worst = |walk: usize, n: usize, places: bool, empties: bool| {
        let mut items = Items::default();
        let mut at = 0;
        let text = |items: &mut Items, at: &mut usize, s: &str| {
            items.push_text(s, *at, 0);
            *at += s.len();
        };
        text(&mut items, &mut at, if walk == 2 { "X\u{ad}" } else { "X" });
        for index in 0..n {
            if walk == 1 {
                text(&mut items, &mut at, " ");
            }
            if empties {
                items.push(ItemKind::EmptyInline { decorated: false }, at..at, 0);
            } else if places {
                items.push(place(index as u32), at..at + 1, 0);
                at += 1;
            } else {
                text(&mut items, &mut at, " ");
            }
        }
        if walk == 2 {
            text(&mut items, &mut at, "Y");
        }
        let style = TextStyle {
            white_space: if walk == 1 {
                WhiteSpace::BreakSpaces
            } else {
                WhiteSpace::Normal
            },
            ..Default::default()
        };
        let mut shaper = DeterministicShaper { em: 1. };
        let p = Prepared::new(&items, &[style], Settings::default(), &mut shaper).unwrap();
        let end = p.flow.cells.len() - usize::from(walk == 2);
        let b = *p
            .breaks
            .iter()
            .find(|b| p.flow.index(b.byte()) == end)
            .expect("a break after the places");
        (p, b)
    };
    let run = |p: &Prepared, b: BreakPoint, whole: Option<usize>| {
        let mut job = PaintJob::new(p.as_ref(), 0, b, LayoutUnit::ZERO, 0., 1e6);
        assert_eq!(job.end_reads, [0; 3], "a cell read before the first charge");
        job.whole_walk = whole;
        let mut shaper = DeterministicShaper { em: 1. };
        let mut widest = 0;
        loop {
            let (reads, steps) = (job.end_reads.iter().sum::<usize>(), job.steps);
            let done = job
                .poll(p.as_ref(), &mut shaper, &mut Budget::new(1))
                .is_ready();
            widest = widest.max(job.end_reads.iter().sum::<usize>() - reads);
            assert!(job.steps - steps <= STEPS_PER_CHARGE);
            if done {
                return (job.end_reads, widest, job.steps);
            }
        }
    };
    for n in [512usize, 4096] {
        for walk in 0..3 {
            let (mut p, b) = worst(walk, n, true, false);
            let cells = p.flow.index(b.byte());
            let (reads, widest, steps) = run(&p, b, None);
            assert!(
                reads[walk] >= n,
                "walk {walk} reads {reads:?} of {n} places"
            );
            assert!(
                reads.iter().all(|&r| r <= cells + 2),
                "{reads:?} of {cells}"
            );
            assert!(
                widest <= STEPS_PER_CHARGE,
                "walk {walk}: {widest} in a call"
            );
            let (seeded, whole, _) = run(&p, b, Some(walk));
            assert_eq!(seeded, reads);
            assert!(whole > STEPS_PER_CHARGE, "walk {walk}: {whole} unrefused");
            let core = alloc::rc::Rc::make_mut(&mut p.core);
            core.flow.has_place = false;
            core.flow.has_paint_positions = false;
            let (none, _, unwalked) = run(&p, b, None);
            assert_eq!(none, [0; 3]);
            if walk == 0 {
                assert_eq!(steps, unwalked + reads.iter().sum::<usize>());
            }
            println!(
                "walk {walk}, {n} places: {reads:?} cells read, at most {widest} a call, \
                 {steps} steps; seeded {whole} in one call"
            );
            let (mut p, b) = worst(walk, n, false, false);
            assert_eq!(run(&p, b, None).0, [0; 3]);
            let core = alloc::rc::Rc::make_mut(&mut p.core);
            core.flow.has_place = true;
            core.flow.has_paint_positions = true;
            assert!(run(&p, b, None).0.iter().sum::<usize>() > 0);
        }
        let (p, b) = worst(2, n, false, true);
        assert!(!p.flow.has_place && p.flow.has_paint_positions);
        let ([_, _, reads], widest, _) = run(&p, b, None);
        assert_eq!(reads, n + 1);
        assert!(widest <= STEPS_PER_CHARGE);
    }
}
