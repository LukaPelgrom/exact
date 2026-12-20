use super::*;

#[test]
fn alignment_walk_refuses_repeated_resolution() {
    for boxes in [8u32, 64] {
        let mut items = Items::default();
        for index in 0..boxes {
            let at = index as usize * 2;
            let node = NodeKey {
                index,
                generation: 0,
            };
            items.push(
                ItemKind::InlineBoxStart {
                    node,
                    direction: Direction::Ltr,
                    continuation: false,
                    padding_start: LayoutUnit::ZERO,
                    border_start: LayoutUnit::ZERO,
                    margin_start: LayoutUnit::ZERO,
                    vertical_align: VerticalAlign::Sub,
                    paint_only: false,
                },
                at..at,
                0,
            );
            items.push_text("xx", at, 0);
            items.push(
                ItemKind::InlineBoxEnd {
                    node,
                    padding_end: LayoutUnit::ZERO,
                    border_end: LayoutUnit::ZERO,
                    margin_end: LayoutUnit::ZERO,
                },
                at + 2..at + 2,
                0,
            );
        }
        let p = Prepared::new(
            &items,
            &[TextStyle::default()],
            Settings::default(),
            &mut DeterministicShaper { em: 1. },
        )
        .unwrap();
        let cells = p.flow.cells.len();
        let limit = cells + 7 * boxes as usize + 2;
        let run = |repeat_resolution| {
            let start = std::time::Instant::now();
            let mut a = Alignment::new(p.as_ref(), 0..cells);
            let mut slots = vec![
                Slot {
                    measured: true,
                    ..Slot::default()
                };
                cells
            ];
            let mut steps = 0;
            loop {
                if repeat_resolution {
                    if let Phase::Resolve(i) = a.phase {
                        if i <= boxes as usize {
                            assert!(!a.step(p.as_ref(), 0, &mut slots));
                            steps += 1;
                            a.phase = Phase::Resolve(i);
                        }
                    }
                }
                steps += 1;
                if a.step(p.as_ref(), 0, &mut slots) {
                    println!(
                        "{cells} cells and {boxes} boxes: {steps} alignment steps, {:?}",
                        start.elapsed()
                    );
                    return (steps, steps <= limit);
                }
            }
        };
        assert_eq!(run(false), (limit, true));
        assert_eq!(run(true), (limit + boxes as usize, false));
    }
}
