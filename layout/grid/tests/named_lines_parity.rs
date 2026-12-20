//! Bit-exact parity and edge-case tests for CSS Grid named line parsing,
//! area expansion, binary-search span lookup, and stack-buffered edge lookup.

use exact_layout::GridLine;
use exact_layout_grid::GridLineNames;

#[test]
fn named_lines_span_binary_search_matches_linear_scan_exhaustively() {
    let (_, lines) = GridLineNames::split_repeated_template(
        "[col] 10px repeat(3, [col] 20px 30px [col]) [end]",
        1,
    )
    .unwrap();
    // Repeated groups share a boundary. The explicit matches are 1, 2, 4, 6 and 8.
    for anchor in (-9..=12).filter(|&n| n != 0) {
        let start = if anchor > 0 { anchor } else { 9 + anchor };
        for span in 1..=10 {
            for forward in [true, false] {
                let step = if forward { 1 } else { -1 };
                let distance = (1..)
                    .filter(|d| {
                        let line = start + d * step;
                        [1, 2, 4, 6, 8].contains(&line) || if forward { line > 8 } else { line < 1 }
                    })
                    .nth(span as usize - 1)
                    .unwrap();
                assert_eq!(
                    lines.resolve_span_from(anchor, span, "col", forward, 7),
                    Ok(GridLine::Span(distance as u32)),
                    "anchor={anchor} span={span} forward={forward}"
                );
            }
        }
    }
}

#[test]
fn backward_named_span_checks_the_distance_between_representable_lines() {
    let lines = GridLineNames::default();
    let span = "span 2147483647 x";
    assert_eq!(
        lines.resolve_pair([span, "1"], 0, true),
        Ok([GridLine::Span(i32::MAX as u32), GridLine::Line(1)])
    );
    assert_eq!(lines.resolve_pair([span, "2"], 0, true), Err("grid-line"));
}

#[test]
fn long_identifiers_and_all_resolve_pair_forms_stay_exact() {
    let long_name = "a".repeat(140);
    let template = format!("[{long_name}-start] 10px 20px [{long_name}-end]");
    let (sizes, lines) = GridLineNames::split_template(&template).unwrap();
    assert_eq!(sizes, "10px 20px");
    assert_eq!(lines.resolve_edge(&long_name, false), Ok(GridLine::Line(1)));
    assert_eq!(lines.resolve_edge(&long_name, true), Ok(GridLine::Line(3)));
    assert_eq!(lines.resolve(&long_name), Err("grid-line"));
    assert_eq!(
        lines.resolve_pair([&long_name, &long_name], 2, false),
        Ok([GridLine::Line(1), GridLine::Line(3)])
    );

    // Pair parsing edge cases (auto, 1/2/3 tokens, >3 tokens refused).
    assert_eq!(
        lines.resolve_pair(["auto", "span 2"], 2, true),
        Ok([GridLine::Auto, GridLine::Span(2)])
    );
    assert_eq!(
        lines.resolve_pair(["1", "2 span"], 2, true),
        Ok([GridLine::Line(1), GridLine::Span(2)])
    );
    assert_eq!(
        lines.resolve_pair(["1 2 3 4", "auto"], 2, true),
        Err("grid-line")
    );
    assert_eq!(GridLineNames::from_areas(&[]).unwrap_err(), "grid-area");
    assert_eq!(
        GridLineNames::from_areas(&["   "]).unwrap_err(),
        "grid-area"
    );
}
