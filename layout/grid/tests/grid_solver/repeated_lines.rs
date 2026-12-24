use super::*;

#[test]
fn coincident_absolute_lines_span_one_track_before_clipping_to_the_grid() {
    use GridLine::{Auto, Line};
    let mut grid = source(vec![length(60.), length(32.)], vec![length(26.)]);
    grid.position = Position::Relative;
    grid.size[0] = LengthValue::Px(100.);
    grid.padding[1] = LengthValue::Px(13.);
    grid.padding[3] = LengthValue::Px(13.);
    grid.gap[0] = LengthValue::Px(8.);
    let cases = [
        ([Line(1), Line(1)], 13, 60),
        ([Line(2), Line(-2)], 81, 32),
        ([Line(1), Auto], 13, 113),
        ([Line(3), Line(3)], 113, 13),
        ([Line(-4), Line(-4)], 0, 13),
        ([Line(3), Line(1)], 13, 100),
    ];
    check_absolute_columns(grid, &[], cases);
}

#[test]
fn the_only_line_of_an_empty_grid_aligns_inside_its_padding() {
    use GridLine::{Auto, Line};
    use JustifyContent::*;
    for (alignment, line) in [
        (Normal, 13),
        (Start, 13),
        (Center, 63),
        (End, 113),
        (SpaceBetween, 13),
        (SpaceAround, 63),
        (SpaceEvenly, 113),
    ] {
        let mut grid = source(vec![], vec![]);
        grid.position = Position::Relative;
        grid.justify_content = alignment;
        grid.size[0] = LengthValue::Px(100.);
        grid.padding[3] = LengthValue::Px(13.);
        grid.padding[1] = LengthValue::Px(9.);
        let cases = |first_width| {
            [
                ([Line(1), Line(1)], line, first_width),
                ([Line(1), Auto], line, 122 - line),
                ([Auto, Line(-1)], 0, line),
                ([Auto, Auto], 0, 122),
            ]
        };
        check_absolute_columns(grid.clone(), &[], cases(122 - line));
        grid.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
            at: 0,
            tracks: vec![length(20.)],
            fit: true,
        });
        check_absolute_columns(grid, &[], cases(0));
    }
}

#[test]
fn absolute_lines_on_either_side_of_a_collapsed_track_share_one_gutter() {
    use GridLine::{Auto, Line};
    let mut grid = source(vec![], vec![length(40.)]);
    grid.position = Position::Relative;
    grid.size[0] = LengthValue::Px(134.);
    grid.padding[3] = LengthValue::Px(13.);
    grid.padding[1] = LengthValue::Px(7.);
    grid.gap[0] = LengthValue::Px(6.);
    grid.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
        at: 0,
        tracks: vec![length(20.)],
        fit: true,
    });
    check_absolute_columns(
        grid.clone(),
        &[1, 3],
        [
            ([Line(2), Line(2)], 39, 0),
            ([Line(2), Line(4)], 39, 20),
            ([Auto, Line(3)], 0, 33),
            ([Line(5), Auto], 65, 89),
            ([Line(6), Auto], 59, 95),
        ],
    );
    grid.justify_content = JustifyContent::SpaceAround;
    check_absolute_columns(
        grid,
        &[2, 4],
        [
            ([Line(1), Line(1)], 35, 0),
            ([Line(3), Line(3)], 105, 0),
            ([Auto, Line(4)], 0, 55),
            ([Line(3), Line(5)], 105, 20),
            ([Line(5), Auto], 175, 0),
            ([Line(6), Auto], 125, 29),
        ],
    );
}

fn check_absolute_columns<const N: usize>(
    grid: BoxStyle,
    occupied: &[i32],
    cases: [([GridLine; 2], i32, i32); N],
) {
    for budget in [1, u32::MAX] {
        let (mut tree, root, children) = fixture(grid.clone(), occupied.len());
        for (node, &column) in children.into_iter().zip(occupied) {
            let mut item = BoxStyle::default();
            item.grid_item.placement[0] = [GridLine::Line(column), GridLine::Auto];
            tree.set_style(node, item);
        }
        for (lines, _, _) in cases {
            let mut child = absolute_leaf();
            child.inset[3] = LengthValue::Px(0.);
            child.size[0] = LengthValue::Percent(1.);
            child.grid_item.placement[0] = lines;
            tree.insert(Some(root), child);
        }
        let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
        let (id, _, _) = run(&mut job, root, budget);
        let actual = geometry(&job, id)
            .into_iter()
            .skip(occupied.len())
            .map(|(offset, size)| (offset.x, size.width))
            .collect::<Vec<_>>();
        assert_eq!(actual, cases.map(|(_, x, w)| (px(x), px(w))));
    }
}

#[test]
fn a_named_span_needs_an_anchor_to_count_matching_lines() {
    use GridLine::*;
    let (_, lines) = GridLineNames::split_template("[x] 30px [x] 40px [x] 50px").unwrap();
    for span in ["span 2 x", "span x 2", "2 x span", "x 2 span"] {
        assert_eq!(
            lines.resolve_pair(["1", span], 3, true),
            Ok([Line(1), Span(2)])
        );
        assert_eq!(
            lines.resolve_pair(["auto", span], 3, true),
            Ok([Auto, Span(1)])
        );
        assert_eq!(
            lines.resolve_pair([span, "span 3"], 3, true),
            Ok([Span(1), Auto])
        );
    }
}

#[test]
fn inherited_tracks_bound_negative_lines_before_auto_placement() {
    use GridLine::{Auto, Line, Span};
    let (mut tree, root, items) = fixture(source(vec![], vec![]), 3);
    let mut item = BoxStyle::default();
    item.grid_item.placement[0] = [Auto, Span(2)];
    tree.set_style(items[0], item.clone());
    item.order = -1;
    item.grid_item.placement[0] = [Line(-5), Auto];
    tree.set_style(items[1], item.clone());
    item.position = Position::Absolute;
    tree.set_style(items[2], item);

    for (columns, start) in [(3, -1), (5, 1)] {
        let mut placement =
            GridPlacement::new(&tree, root, [columns, 1], BoxChildren::new).unwrap();
        while !placement.step(&tree).unwrap() {
            assert!(placement.areas().is_none());
        }
        assert_eq!(
            placement.areas().unwrap().collect::<Vec<_>>(),
            [
                (items[1], [[start, start + 1], [0, 1]]),
                (items[0], [[start + 1, start + 3], [0, 1]]),
            ]
        );
    }
}

#[test]
fn shared_lines_inherit_edges_and_split_the_gap_difference() {
    let project =
        |local, reversed, gap| project_subgrid_axis([-1, 3], local, reversed, [px(7), px(9)], gap);
    assert_eq!(
        project([0, 1], false, px(6)),
        Some(([-1, 0], [px(7), px(3)]))
    );
    assert_eq!(
        project([0, 1], true, px(-4)),
        Some(([2, 3], [px(-2), px(9)]))
    );
    assert_eq!(
        project([1, 3], true, px(5)),
        Some(([0, 2], [LayoutUnit::from_raw(160); 2]))
    );
    let odd = LayoutUnit::from_raw(1);
    assert_eq!(project([0, 4], false, odd), Some(([-1, 3], [px(7), px(9)])));
    assert_eq!(project([0, 1], false, odd), None);
    for outside in [[-1, 2], [1, 1], [2, 1], [0, 5]] {
        assert_eq!(project(outside, false, px(0)), None);
    }
}

#[test]
fn missing_occurrences_count_outward_from_either_edge() {
    let (_, lines) = GridLineNames::split_template("[a] 20px [a] 40px").unwrap();
    for sign in [-1, 1] {
        assert_eq!(
            lines.resolve_nth("a", sign * 4, 2, true),
            Ok(GridLine::Line(sign * 5))
        );
        assert_eq!(lines.resolve_nth("a", sign * 3, 2, false), Err("grid-line"));
        assert_eq!(
            lines.resolve_nth("a", sign * 3, i32::MAX - 1, true),
            Err("grid-line")
        );
    }
}

#[test]
fn repeated_names_follow_the_count_before_collapse() {
    let mut style = source(vec![length(10.), length(10.)], vec![]);
    style.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
        at: 1,
        tracks: vec![length(10.), length(20.)],
        fit: true,
    });
    style.gap[0] = LengthValue::Px(5.);
    let template = "10px [a] repeat(auto-fit, [a] 10px [b c] 20px [a]) repeat(1, [a] 10px [tail])";
    for (width, copies) in [(0, 1), (104, 1), (105, 2), (145, 3)] {
        let kind = QuestionKind::Layout(ConstraintSpace {
            fixed: [Some((px(width), Definite(true))), None],
            ..Default::default()
        });
        let count = auto_repeat_count(&style, 0, &kind, &CalcTable::default()).unwrap();
        assert_eq!(count, copies);
        let (sizes, names) = GridLineNames::split_repeated_template(template, count).unwrap();
        assert_eq!(sizes, "10px repeat(auto-fit, 10px 20px) repeat(1, 10px)");
        let last = 2 * copies as i32 + 2;
        assert_eq!(names.resolve("tail"), Ok(GridLine::Line(last + 1)));
        assert_eq!(
            names.resolve_nth("c", -1, 0, false),
            Ok(GridLine::Line(last - 1))
        );
        assert_eq!(
            names.resolve_nth("a", copies as i32 + 1, 0, false),
            Ok(GridLine::Line(last))
        );
        assert_eq!(
            names.resolve_nth("a", copies as i32 + 2, 0, true),
            Ok(GridLine::Line(last + 2))
        );
        assert_eq!(
            names.resolve_pair(["-2", "span b"], 0, true),
            Ok([GridLine::Line(-2), GridLine::Span(2)])
        );
    }
}

#[test]
fn repeat_names_reject_unbounded_or_nested_groups() {
    for template in [
        "repeat(0, [x] 1px)",
        "repeat(4096, [x] 1px) 1px",
        "repeat(auto-fit, [x] 1px) repeat(auto-fill, 1px)",
        "repeat(auto-fill, [x])",
        "repeat(2, repeat(2, [x] 1px))",
        "repeat(auto-fit, [span] 1px)",
        "repeat(2, [SpAn] 1px)",
        "repeat(2, [-] 1px)",
        "repeat(2, [-1] 1px)",
        "repeat(2, [default] 1px)",
        "repeat(2, [x] [y] 1px)",
        "repeat(2, minmax(1px, [x] 2px))",
    ] {
        assert_eq!(
            GridLineNames::split_repeated_template(template, 2).unwrap_err(),
            "grid-line",
            "{template}"
        );
    }
    let auto = "repeat(auto-fit, 1px [x])";
    for copies in [0, MAX_GRID_TRACKS + 1, usize::MAX] {
        assert!(GridLineNames::split_repeated_template(auto, copies).is_err());
    }
}

#[test]
fn intrinsic_auto_fill_counts_the_same_tracks_at_every_budget() {
    let intrinsic = GridTrackSize::MinMax(Box::new((length(40.), GridTrackSize::MaxContent)));
    for (maximum, track, width) in [
        (784., length(40.), 760),
        (200., length(40.), 200),
        (200., intrinsic, 200),
    ] {
        for budget in [1, u32::MAX] {
            let mut grid = source(vec![], vec![]);
            grid.size[0] = LengthValue::Keyword(SizeKeyword::FitContent);
            grid.max_size[0] = LengthValue::Px(maximum);
            grid.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
                at: 0,
                tracks: vec![track.clone()],
                fit: false,
            });
            let (mut tree, root, items) = fixture(grid, 2);
            tree.set_text(items[0], "XXXXXX".into());
            tree.set_text(items[1], "X".into());
            let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
            let (id, _, spent) = run(&mut job, root, budget);
            assert!(spent <= budget);
            assert_eq!(job.arena().get(id).size.width, px(width));
            assert_eq!(geometry(&job, id)[1].0.y, px(0));
        }
    }
}

/// A table measures its rows at up to 1,000,000px when its percentages leave its other columns
/// no width. A grid that wide keeps the tracks within the limit.
#[test]
fn an_auto_repeat_stops_at_the_track_limit() {
    let mut grid = source(vec![], vec![length(10.); 2]);
    grid.size[0] = LengthValue::Px(1_000_000.);
    grid.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
        at: 0,
        tracks: vec![length(20.)],
        fit: false,
    });
    let (tree, root, _) = fixture(grid, MAX_GRID_TRACKS + 1);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 1);
    let at = |item: usize| geometry(&job, id)[item].0;
    let last = MAX_GRID_TRACKS - 1;
    assert_eq!([at(last).x, at(last).y], [px(20 * last as i32), px(0)]);
    assert_eq!([at(last + 1).x, at(last + 1).y], [px(0), px(10)]);
}
