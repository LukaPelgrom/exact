use super::*;
use crate::items::ItemKind;
use exact_layout::{LayoutUnit, NodeKey, VerticalAlign};
use std::time::Instant;

fn flow_of(cells: usize, cell: impl Fn(usize) -> (char, ItemKind)) -> Flow {
    let mut flow = Flow::default();
    for index in 0..cells {
        let (ch, kind) = cell(index);
        flow.push_raw(ch, index..index + 1, 0, kind, false);
    }
    crate::work::finish(flow.finish_indices(&mut Default::default()));
    flow
}

fn project(flow: &Flow) -> BreakInput {
    crate::work::finish(project_break_input(
        flow,
        &[TextStyle::default()],
        true,
        &mut Default::default(),
    ))
}

#[test]
fn projecting_break_input_visits_each_cell_once() {
    for cells in [64, 512] {
        let flow = flow_of(cells, |index| match index % 2 {
            0 => ('a', ItemKind::Text),
            _ => ('\u{2060}', ItemKind::EmptyInline { decorated: false }),
        });
        for seed in [false, true] {
            let start = Instant::now();
            let input = project(&flow);
            let visits = input.cells_visited
                + if seed {
                    project(&flow).cells_visited
                } else {
                    0
                };
            println!(
                "{cells} cells, seed {seed}, {visits} visits in {:?}",
                start.elapsed()
            );
            assert_eq!(input.visible.text.len(), cells / 2);
            assert_eq!(visits <= cells, !seed);
        }
    }
}

/// Each pair of places straddles a soft wrap opportunity. Restoring the
/// breaks twice must exceed the bound of one read per omitted cell.
#[test]
fn restoring_breaks_reads_each_left_out_cell_once() {
    for cells in [64, 512] {
        let flow = flow_of(cells, |index| match index % 4 {
            0 => ('a', ItemKind::Text),
            1 => (' ', ItemKind::Text),
            _ => (
                '\u{fffc}',
                ItemKind::AtomicInline {
                    node: NodeKey::default(),
                    width: LayoutUnit::ZERO,
                    height: LayoutUnit::ZERO,
                    baseline: LayoutUnit::ZERO,
                    vertical_align: VerticalAlign::Baseline,
                    out_of_flow: true,
                },
            ),
        });
        let input = project(&flow);
        let state = BreakState::default();
        let found: Vec<_> = (2..input.visible.text.len())
            .step_by(2)
            .map(|byte| CssBreak {
                byte,
                kind: BreakKind::Soft,
                after_lookahead: state,
                state,
            })
            .collect();
        for seed in [false, true] {
            let style = [TextStyle::default()];
            let restore = || {
                crate::work::finish(restore_breaks(
                    found.clone(),
                    &input,
                    &flow,
                    &style,
                    [true; 4],
                    &mut Default::default(),
                ))
            };
            let restored = restore();
            let read = restored.cells_read + if seed { restore().cells_read } else { 0 };
            println!("{cells} cells, seed {seed}, {read} left-out cells read");
            // A break on each side of every run of places.
            assert_eq!(restored.breaks.len(), 2 * found.len());
            assert!(restored
                .breaks
                .chunks(2)
                .all(|pair| pair[0].byte + 2 * '\u{fffc}'.len_utf8() == pair[1].byte));
            assert_eq!(read <= cells / 2, !seed);
        }
    }
}

#[test]
fn streaming_ascii_breaks_match_explicit_tokenized_path() {
    let long_ascii = "alpha-123 -456 foo/bar a>b (x-y) \t  double  spaces\nnext-line ".repeat(6);
    let printable: String = (' '..='~').collect();
    let inputs = [
        printable.as_str(),
        "",
        "x",
        "   ",
        "a-1 -1 a--b foo/bar a>b a!>b \t-x\t-1\nline2",
        "ctrl\x00mid\x07end\x7f\x0b\x0c tail",
        long_ascii.as_str(),
    ];
    let configs = [
        CssLineBreakConfig::default(),
        CssLineBreakConfig {
            line_break: LineBreak::Loose,
            overflow_wrap: OverflowWrap::Anywhere,
            ..Default::default()
        },
        CssLineBreakConfig {
            white_space: WhiteSpace::PreWrap,
            word_break: WordBreak::BreakAll,
            overflow_wrap: OverflowWrap::BreakWord,
            ..Default::default()
        },
        CssLineBreakConfig {
            white_space: WhiteSpace::BreakSpaces,
            word_break: WordBreak::KeepAll,
            line_break: LineBreak::Strict,
            ..Default::default()
        },
        CssLineBreakConfig {
            white_space: WhiteSpace::Normal,
            line_break: LineBreak::Anywhere,
            ..Default::default()
        },
        CssLineBreakConfig {
            white_space: WhiteSpace::Nowrap,
            overflow_wrap: OverflowWrap::Anywhere,
            ..Default::default()
        },
    ];
    for text in inputs {
        let explicit = grapheme::GraphemeBounds::Explicit((0..=text.len()).collect());
        for config in configs {
            let fast = tailored(text, config, &[]);
            let mut slow = Vec::new();
            crate::work::finish(tailored_from(
                text,
                (|_| config, |_, _, _| None),
                &explicit,
                &[],
                BreakState::default(),
                &mut Default::default(),
                &mut |b| slow.push(b),
            ));
            assert_eq!(fast, slow, "text={text:?} config={config:?}");
        }
    }
}
