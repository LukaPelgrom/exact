use super::*;

#[test]
fn a_group_cannot_skip_over_the_last_fitting_gap() {
    let u = U::from_raw;
    let mut index = FloatIndex::default();
    let mut rects = Vec::new();
    let mut add = |side, x, y, width, height| {
        let rect = LayoutRect {
            x: u(x),
            y: u(y),
            width: u(width),
            height: u(height),
        };
        rects.push(ExclusionRect { rect, side });
        index.append(&rects);
    };
    add(FloatSide::Left, 0, 0, 20, 50);
    for _ in 1..SMALL_LIMIT {
        add(FloatSide::Right, 190, 0, 10, 0);
    }
    add(FloatSide::Right, 180, 50, 20, 10);
    add(FloatSide::Left, 0, 60, 90, 10);
    for _ in 2..SMALL_LIMIT {
        add(FloatSide::Right, 60, 70, 10, 0);
    }
    let area = LayoutRect {
        x: Z,
        y: u(1),
        width: u(200),
        height: u(10),
    };
    let active = index.bands.edges(area.y, area.y + area.height);
    let gap = index.opening(&rects, area, u(10), active, None).unwrap();
    assert_eq!((gap.left, gap.right), (u(20), u(180)));
}

/// The search for a line's gaps is one part of a poll, whatever the number of floats.
#[test]
fn a_line_tries_a_bounded_number_of_gaps() {
    let u = U::from_raw;
    let floats = |n: i32| {
        // Beside a tall left float, the right edge is free above the line and is narrowed by
        // one unit more in each of the `n` rows below it.
        let [left, right] = [FloatSide::Left, FloatSide::Right];
        let tall = (left, [0, 0, 20, n + 2]);
        let above = (0..n).map(|i| (right, [1000 - n + i, i, n - i, 1]));
        let below = (1..=n).map(|i| (right, [1000 - i, n + 1 + i, i, 1]));
        let last = (left, [0, 2 * n + 2, 1000, 1]);
        let floats = [tall].into_iter().chain(above).chain(below).chain([last]);
        let rect = |(side, [x, y, width, height]): (_, [i32; 4])| ExclusionRect {
            rect: LayoutRect {
                x: u(x),
                y: u(y),
                width: u(width),
                height: u(height),
            },
            side,
        };
        floats.map(rect).collect::<Vec<_>>()
    };
    let settings = Settings {
        width: u(1000),
        ..Settings::default()
    };
    for n in [8, 500] {
        let rects = floats(n);
        let mut index = FloatIndex::default();
        for i in 1..=rects.len() {
            index.append(&rects[..i]);
        }
        let gaps = |most| {
            let top = [u(n + 1), u(n + 2)];
            index.line_gaps(
                &rects,
                LayoutPoint { x: Z, y: Z },
                top,
                &settings,
                None,
                most,
            )
        };
        let all = gaps(usize::MAX);
        assert_eq!(all.len(), n as usize + 1);
        assert!(all.windows(2).all(|w| w[0].1 - w[0].0 < w[1].1 - w[1].0));
        let widest = (u(20), u(1000));
        assert_eq!(all.last(), Some(&widest));
        let tried = gaps(LINE_GAPS);
        assert_eq!(tried[..tried.len() - 1], all[..tried.len() - 1]);
        assert_eq!(tried.len(), all.len().min(LINE_GAPS + 1));
        assert_eq!(tried.last(), Some(&widest));
        assert_eq!(gaps(0), [widest]);
    }
}

#[test]
fn equal_tops_keep_the_first_narrowing_float_across_index_levels() {
    let u = U::from_raw;
    let mut starts = FloatStarts::default();
    let mut rects = Vec::new();
    for i in 0..513 {
        let x = match i {
            15 | 241 | 512 => 5,
            111 | 242 | 510 => 25,
            _ => 30,
        };
        rects.push(ExclusionRect {
            side: FloatSide::Right,
            rect: LayoutRect {
                x: u(x),
                y: u(i / 8),
                width: u(10),
                height: Z,
            },
        });
        starts.append(&rects);
        for bottom in [0, 2, 14, 31, 64, 65] {
            let first = rects
                .iter()
                .position(|e| e.rect.y >= u(bottom) && e.rect.x < u(30))
                .unwrap_or(rects.len());
            let band = Edges {
                left: u(20),
                right: u(30),
            };
            let from = rects.partition_point(|e| e.rect.y < u(bottom));
            let (found, _) = starts.prefix(&rects, from, band, |next| next == band);
            assert_eq!(found, first, "{i} {bottom}");
        }
    }
}

fn naive_free(rects: &[ExclusionRect], width: U, top: U, bottom: U) -> Vec<(U, U)> {
    let mut left = Z;
    let mut right = width;
    for e in rects {
        let r = e.rect;
        if r.y < bottom && r.y + r.height > top {
            match e.side {
                FloatSide::Left => left = left.max(r.x + r.width),
                FloatSide::Right => right = right.min(r.x),
                _ => {}
            }
        }
    }
    vec![(left, right)]
}

#[test]
fn small_vec_and_promoted_band_arena_match_naive_scan() {
    let width = U::from_raw(600 * 64);
    let mut rects = Vec::new();
    for count in [1usize, 8, 16, 17, 32, 48] {
        while rects.len() < count {
            let i = rects.len() as i32;
            let side = if i % 2 == 0 {
                FloatSide::Left
            } else {
                FloatSide::Right
            };
            let y = U::from_raw((i * 15) * 64);
            let height = U::from_raw(40 * 64);
            let span = U::from_raw(((i % 5) * 35 + 40) * 64);
            let x = if side == FloatSide::Left {
                Z
            } else {
                width - span
            };
            rects.push(ExclusionRect {
                side,
                rect: LayoutRect {
                    x,
                    y,
                    width: span,
                    height,
                },
            });
        }
        let mut bands = Bands::default();
        for &r in &rects {
            bands.add(r);
        }
        assert_eq!(bands.using_tree, count > SMALL_LIMIT);
        for y in (0..count as i32 * 15 + 60).step_by(7) {
            let top = U::from_raw(y * 64);
            let bottom = U::from_raw((y + 20) * 64);
            assert_eq!(
                vec![bands.edges(top, bottom).clipped(Z, Z, width)],
                naive_free(&rects, width, top, bottom),
                "count={count} y={y}"
            );
            let expected_next = rects
                .iter()
                .map(|e| e.rect.y + e.rect.height)
                .filter(|&b| b > top)
                .min();
            assert_eq!(
                bands.next_bottom(top),
                expected_next,
                "next count={count} y={y}"
            );
        }
    }
}

#[test]
fn a_prefix_search_skips_full_groups_between_partial_ends() {
    let u = U::from_raw;
    for n in [512, 8192] {
        let mut rects = Vec::new();
        let mut starts = FloatStarts::default();
        for i in 0..n {
            rects.push(ExclusionRect {
                side: FloatSide::Right,
                rect: LayoutRect {
                    x: u(n - i),
                    y: u(i),
                    width: u(1),
                    height: u(1),
                },
            });
            starts.append(&rects);
        }
        // At each level the search can cross two boundary groups and
        // reject a group containing the first obstruction.
        let limit = 2 * SMALL_LIMIT + 3 * starts.levels.len();
        for (from, stop) in [(0, n), (1, n - 1), (15, n / 2 + 7), (33, n - 17)] {
            let probes = |index: &FloatStarts| {
                let count = core::cell::Cell::new(0);
                let (found, _) = index.prefix(&rects, from, Edges::FREE, |band| {
                    count.set(count.get() + 1);
                    band.right > u(n - stop)
                });
                assert_eq!(found, stop as usize);
                count.get()
            };
            assert!(probes(&starts) <= limit);
            // Without summaries the same search reads every float.
            assert!(probes(&FloatStarts::default()) > limit);
        }
    }
}

#[test]
fn the_last_obstruction_matches_before_and_after_tree_promotion() {
    let u = U::from_raw;
    let mut bands = Bands::default();
    let mut promoted = Bands::default();
    for (x, y, height) in [(20, 0, 5), (30, 5, 0), (10, 8, 20), (5, 28, 5)] {
        let e = ExclusionRect {
            side: FloatSide::Left,
            rect: LayoutRect {
                x: Z,
                y: u(y),
                width: u(x),
                height: u(height),
            },
        };
        bands.add(e);
        for _ in 0..=SMALL_LIMIT {
            promoted.add(e);
        }
    }
    for (top, bottom, expected) in [(5, 8, 5), (6, 12, 5), (28, 29, 28)] {
        let gap = bands.edges(u(top), u(34));
        for index in [&bands, &promoted] {
            assert_eq!(index.last_obstruction(u(bottom), gap), u(expected));
        }
    }
}
