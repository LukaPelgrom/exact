use super::{admit, fixture, refuse, Outcome, CHECK};

#[test]
fn a_stretched_caption_spans_the_table_and_keeps_its_block() {
    let page = super::STRETCHED_CAPTION;
    let run = fixture(page, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    let html = run.html.unwrap();
    assert!(html.contains("display:table-caption;"));
    assert!(html.contains("justify-items:center;"));
    assert!(html.contains("height:stretch;"));
    assert!(html.contains("width:55px;"));
    let changed = page.replace("height:12px", "height:13px");
    let run = fixture(&changed, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(diff) if
        diff.attribute == "data-expected-height" && diff.got == "27"));
}

#[test]
fn a_stretched_caption_cannot_change_the_column_widths() {
    let page = r#"<style>table {border-spacing:0} td {padding:0} caption {height:stretch}</style>
        <table id="t" data-expected-width="40">
            <caption><div style="width:40px;height:10px"></div></caption>
            <tr>
                <td><div style="width:13px;height:12px"></div></td>
                <td><div style="width:27px;height:14px"></div></td>
            </tr>
        </table>"#;
    admit(page, CHECK);
    refuse(
        &page.replace("width:40px", "width:40.25px"),
        CHECK,
        "table caption",
    );
    refuse(
        &page.replace("spacing:0", "spacing:2px"),
        CHECK,
        "table caption",
    );
    for other in [
        page.replace("width:40px", "width:100%"),
        page.replace("height:stretch", "height:stretch;margin-top:2px"),
        page.replace("height:stretch", "height:stretch;caption-side:bottom"),
        page.replace("spacing:0", "spacing:0;height:stretch"),
        page.replace("</caption>", "<div></div></caption>"),
    ] {
        refuse(&other, CHECK, "stretched table parts");
    }
}

#[test]
fn stretched_cells_reserve_their_column_until_the_end_of_the_span() {
    let page = r#"<style>table {border-spacing:0} td {padding:0;height:stretch}</style>
        <table id="t" data-expected-width="65" data-expected-height="27">
            <tbody data-expected-height="24">
                <tr data-expected-height="10">
                    <td><div style="width:10px;height:10px"></div></td>
                    <td rowspan="2" data-expected-width="20" data-expected-height="24">
                        <div style="width:20px;height:15px"></div>
                    </td>
                    <td><div style="width:30px;height:4px"></div></td>
                </tr>
                <tr data-expected-height="14">
                    <td><div style="width:12px;height:14px"></div></td>
                    <td data-expected-width="33"><div style="width:33px;height:9px"></div></td>
                </tr>
            </tbody>
            <tbody><tr>
                <td><div style="width:4px;height:3px"></div></td>
                <td data-expected-width="20"><div style="width:7px;height:2px"></div></td>
                <td><div style="width:1px;height:1px"></div></td>
            </tr></tbody>
        </table>"#;
    for span in ["0", "2", "65534"] {
        let attr = format!(r#"rowspan="{span}""#);
        let case = page.replace(r#"rowspan="2""#, &attr);
        let run = fixture(&case, CHECK, crate::seeds::HARNESS);
        assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
        let html = run.html.unwrap();
        assert!(html.contains(&attr) && html.contains("height:stretch;"));
    }
    let changed = page.replace("width:33px", "width:34px");
    let run = fixture(&changed, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(diff) if
        diff.attribute == "data-expected-width" && diff.got == "66"));
    for span in ["", "+2", " 2", "2.0", "-1", "65535"] {
        let changed = page.replace(r#"rowspan="2""#, &format!(r#"rowspan="{span}""#));
        refuse(&changed, CHECK, "attribute td.rowspan");
    }
    refuse(&page.replace(r#"rowspan="2""#, ""), CHECK, "table columns");
    refuse(
        &page.replace(
            r#"<tr data-expected-height="14">"#,
            r#"<tr><td><div style="width:1px;height:1px"></div></td>"#,
        ),
        CHECK,
        "table columns",
    );
}

#[test]
fn a_spanning_cell_must_fit_the_rows_and_the_spacing_between_them() {
    let page = r#"<style>table {border-spacing:1px 3px} td {padding:0}</style>
        <table id="t" data-expected-height="33">
            <tr><td><div style="width:10px;height:10px"></div></td>
                <td rowspan="2" data-expected-height="27" style="height:stretch">
                    <div style="width:2px;height:27px"></div>
                </td>
            </tr>
            <tr><td><div style="width:11px;height:14px"></div></td></tr>
        </table>"#;
    admit(page, CHECK);
    let tall = page.replace("height:27px", "height:27.25px");
    refuse(&tall, CHECK, "table span height");
    refuse(
        &tall.replace("height:stretch", ""),
        CHECK,
        "table span height",
    );
    refuse(
        &page.replace("height:14px", "height:50%"),
        CHECK,
        "stretched table parts",
    );
}

#[test]
fn stretched_table_height_is_shared_in_proportion_to_row_heights() {
    let page = r#"<style>table {border-spacing:0;height:stretch}
            tbody, tr, td {height:stretch} td {padding:0}</style>
        <div style="height:45px"><table id="t" data-expected-height="45">
            <tbody data-expected-height="45">
                <tr data-expected-height="15"><td><div style="width:10px;height:5px"></div></td></tr>
                <tr data-expected-height="30"><td><div style="width:10px;height:10px"></div></td></tr>
            </tbody>
        </table></div>"#;
    admit(page, CHECK);
    let changed = page.replace("height:5px", "height:8px");
    let run = fixture(&changed, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(diff) if
        diff.attribute == "data-expected-height" && diff.got == "20"));
}

#[test]
fn a_trailing_zero_height_row_receives_no_stretched_table_height() {
    let rows = r#"<tr><td><div style="height:1px"></div></td></tr>"#.repeat(64);
    let page = format!(
        r#"<style>table {{border-spacing:0;height:stretch}}
            tbody, tr, td {{height:stretch}} td {{padding:0}} td div {{width:10px}}</style>
        <div style="height:66px"><table id="t"><tbody>{rows}
            <tr data-expected-height="2"><td><div style="height:1px"></div></td></tr>
            <tr data-expected-height="0"><td><div style="height:0"></div></td></tr>
        </tbody></table></div>"#
    );
    admit(&page, CHECK);
    let wrong = page.replace("expected-height=\"0\"", "expected-height=\"1\"");
    assert!(
        matches!(fixture(&wrong, CHECK, crate::seeds::HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "0")
    );
}

#[test]
fn extra_table_height_requires_group_sizing_before_row_sizing() {
    let page = r#"<style>table {border-spacing:0;height:stretch}
            tr {height:stretch} td {padding:0} td div {width:10px;height:0}</style>
        <div style="height:45px"><table id="t" data-expected-height="45">
            <tbody data-expected-height="23"><tr><td><div></div></td></tr></tbody>
            <tbody><tr><td><div></div></td></tr><tr><td><div></div></td></tr></tbody>
        </table></div>"#;
    refuse(page, CHECK, "stretched table parts");
    let plain = page.replace("tr {height:stretch}", "");
    for sizing in [
        "height:stretch",
        "height:45px",
        "height:100%",
        "min-height:45px",
        "min-height:stretch",
        "width:45px;aspect-ratio:1",
    ] {
        refuse(
            &plain.replace("height:stretch", sizing),
            CHECK,
            "table group height",
        );
    }
    let auto = plain.replace("height:stretch", "height:auto");
    for parent in ["display:flex", "display:grid;align-items:stretch"] {
        refuse(
            &auto.replace("height:45px", &format!("height:45px;{parent}")),
            CHECK,
            "table group height",
        );
    }
    let natural = auto
        .replace("height=\"45\"", "height=\"0\"")
        .replace("height=\"23\"", "height=\"0\"");
    admit(&natural, CHECK);
    admit(&natural.replace("height:auto", "min-height:0"), CHECK);
}

#[test]
fn stretched_table_parts_follow_the_rows_sized_by_the_cells() {
    for part in ["tbody", "tr", "td", "tbody, tr, td"] {
        let page = format!(
            r#"<style>table {{border-spacing:0}} td {{padding:0}} {part} {{height:stretch}}</style>
            <div style="height:80px"><table id="t" data-expected-height="24">
                <tbody data-expected-width="40" data-expected-height="24">
                    <tr data-expected-height="10">
                        <td data-expected-height="10"><div style="width:10px;height:6px"></div></td>
                        <td><div style="width:30px;height:10px"></div></td>
                    </tr>
                    <tr data-expected-height="14">
                        <td><div style="width:10px;height:14px"></div></td>
                        <td data-expected-height="14"><div style="width:30px;height:7px"></div></td>
                    </tr>
                </tbody>
            </table></div>"#
        );
        admit(&page, CHECK);
        let changed = page.replace("height:14px", "height:15px");
        let run = fixture(&changed, CHECK, crate::seeds::HARNESS);
        assert!(matches!(run.outcome, Outcome::Differs(diff) if
            diff.attribute == "data-expected-height" && diff.got == "25"));
    }
}

#[test]
fn stretched_rows_require_independent_cell_contents_and_size_checks() {
    let page = r#"<style>td {padding:0} tr {block-size:stretch}</style>
        <table id="t" data-expected-height="13">
            <tr><td><div style="width:12px;height:9px"></div></td></tr>
        </table>"#;
    let run = fixture(page, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched));
    assert!(run.html.unwrap().contains("height:stretch;"));
    for other in [
        page.replace("height:9px", "height:50%"),
        page.replace("padding:0", "padding:1px"),
        page.replace("<table ", r#"<table style="height:45px" "#),
        page.replace("tr {", "tr {position:relative;"),
        page.replace("</div>", "</div><div></div>"),
    ] {
        refuse(&other, CHECK, "stretched table parts");
    }
    for other in [
        page.replace("data-expected-height", "data-offset-y"),
        page.replace("data-expected-height", "data-expected-client-height"),
        page.replace("<table", r#"<div id="log"></div><table"#),
    ] {
        refuse(&other, CHECK, "table part geometry");
    }
}

#[test]
fn a_vertical_table_cell_cannot_stretch_its_inline_axis() {
    let row = r#"<style>
        #t {display:grid;grid-auto-flow:column;position:relative;
            align-items:baseline;writing-mode:vertical-rl}
        #t > div, td {line-height:0;font-size:9px}
        table {border-spacing:0} td {padding:4px;vertical-align:baseline}
        span {display:inline-block;width:20px;height:10px}
        </style><div id="t">
        <div data-offset-x="4"><span></span></div>
        <table data-offset-x="0"><tr><td><span></span></td></tr></table>
        </div>"#;
    admit(row, CHECK);
    for axis in ["height", "inline-size"] {
        let css = format!("<style>td {{{axis}:stretch}}</style>");
        refuse(&format!("{css}{row}"), CHECK, "table part geometry");
        let hidden = r#"<div style="display:none;writing-mode:vertical-lr">
            <table><tr><td></td></tr></table></div>
            <div id="t" style="height:10px" data-expected-height="10"></div>"#;
        refuse(&format!("{css}{hidden}"), CHECK, "table part geometry");
    }
}

#[test]
fn vertical_table_baselines_bisect_odd_inline_blocks_from_the_left() {
    for mode in ["vertical-lr", "vertical-rl"] {
        for layout in ["flex", "grid"] {
            for (cell, peer, table_x, peer_x) in [(21., 20.015625, 0, 1), (20.015625, 21., 1, 0)] {
                admit(
                    &format!(
                        r#"<style>
                    #t {{display:{layout};grid-auto-flow:column;position:relative;
                         align-items:baseline;writing-mode:{mode}}}
                    #t > div, td {{line-height:0;font-size:9px}}
                    table {{border-spacing:0}} td {{padding:0;vertical-align:baseline}}
                    span {{display:inline-block;height:10px}}
                    </style><div id="t">
                    <div data-offset-x="{peer_x}"><span style="width:{peer}px"></span></div>
                    <table data-offset-x="{table_x}"><tr><td><span style="width:{cell}px"></span></td></tr></table>
                    </div>"#
                    ),
                    CHECK,
                );
            }
        }
    }
}

#[test]
fn table_baselines_exclude_both_captions_and_use_the_first_line_of_each_row() {
    for layout in ["flex", "grid"] {
        for (mode, axis, first, last) in [
            ("horizontal-tb", "y", 22, 72),
            ("vertical-lr", "x", 23, 70),
            ("vertical-rl", "x", 103, 56),
        ] {
            for (align, offset) in [("baseline", first), ("last baseline", last)] {
                let page = format!(
                    r#"<style>
                    #t {{display:{layout};position:relative;align-items:{align};writing-mode:{mode};
                         grid-auto-flow:column;justify-items:start}}
                    table {{border-spacing:0}}
                    #t > div,td {{line-height:0;font-size:20px}}
                    td {{padding:4px;min-width:5px;min-height:5px}}
                    tr {{vertical-align:baseline}}
                    span {{display:inline-block;width:1em;height:1em}}
                    </style><div id="t"><div data-offset-{axis}="{offset}"><span></span></div>
                    <table data-offset-{axis}="0">
                      <caption style="block-size:14px;margin:3px">A</caption>
                      <tr><td style="font-size:12px"><span></span><br><span></span></td>
                          <td style="font-size:18px"><span></span><br><span></span></td></tr>
                      <tr><td style="font-size:24px"><span></span><br><span></span></td>
                          <td style="font-size:16px"><span></span><br><span></span></td></tr>
                      <caption style="block-size:18px;margin:4px;caption-side:bottom">B</caption>
                    </table></div>"#
                );
                admit(&page, CHECK);
            }
        }
    }
}

#[test]
fn table_baselines_fall_back_to_the_lowest_cell_content_edge() {
    for (align, offset) in [("baseline", 20), ("last baseline", 70)] {
        let row = r#"<tr><td style="border:solid 10px"></td><td style="border:solid 5px"></td>
                         <td style="border:solid 20px"></td></tr>"#;
        admit(
            &format!(
                r#"<style>
                #t {{display:flex;position:relative;align-items:{align}}}
                #t > div {{font-size:20px;line-height:0}}
                span {{display:inline-block;width:1em;height:1em}}
                td {{padding:5px;min-height:5px;min-width:5px}}
                table {{border-spacing:0}}
                </style><div id="t"><div data-offset-y="{offset}"><span></span></div>
                <table data-offset-y="0">{row}{row}</table></div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn an_ordinary_block_in_a_cell_needs_no_atomic_line_proof() {
    for (padding, offset) in [(0, 12), (4, 16)] {
        admit(
            &format!(
                r#"<div id="t" style="display:flex;position:relative;align-items:baseline">
                <div style="line-height:0;font-size:20px" data-offset-y="{offset}">
                    <span style="display:inline-block;width:1em;height:1em"></span></div>
                <table style="border-spacing:0" data-offset-y="0">
                    <tr><td style="padding:{padding}px"><div style="height:32px"></div></td></tr>
                </table></div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn a_fixed_caption_only_isolates_block_offsets_in_one_line() {
    let page = super::TABLE_CAPTION;
    let run = fixture(page, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched));
    let html = run.html.unwrap();
    assert!(html.contains("display:table-caption;"));
    assert!(html.contains("caption-side:bottom;"));
    assert!(html.contains("Bottom</caption>"));
    assert!(html.find("<caption ").unwrap() < html.find("<tbody ").unwrap());

    let top = page.replace("caption-side:bottom", "caption-side:top");
    let wrong = fixture(&top, CHECK, crate::seeds::HARNESS);
    assert!(matches!(wrong.outcome, Outcome::Differs(diff) if
        diff.attribute == "data-offset-y" && diff.got == "28"));
    admit(
        &top.replace(r#"data-offset-y="4""#, r#"data-offset-y="28""#),
        CHECK,
    );
    admit(
        &page.replace("<td>", r#"<td style="min-height:85px">"#),
        CHECK,
    );
    for other in [
        page.replace("block-size:24px", "block-size:auto"),
        page.replace("block-size:24px", "block-size:50%"),
        page.replace("block-size:24px", "block-size:24px;display:block"),
        page.replace(">Bottom<", "><div>Bottom</div><"),
        page.replace("display:flex", "display:flex;flex-wrap:wrap"),
        page.replace("border-spacing:0", "border-spacing:5px"),
        page.replace("width:1em", "width:50%"),
        page.replace("<caption ", r#"<caption data-expected-height="24" "#),
        page.replace("data-offset-y", "data-offset-x"),
        page.replace("data-offset-y", "data-expected-width"),
    ] {
        refuse(&other, CHECK, "table caption");
    }
    for other in [
        page.replace("<td>", r#"<td style="min-height:90%">"#),
        page.replace("<td>", r#"<td style="vertical-align:top">"#),
        page.replace("<br>", r#"<br style="clear:both">"#),
        page.replace("</span><br>", "</span><span></span><br>"),
        page.replace("<span></span><br><span></span>", ""),
    ] {
        refuse(&other, CHECK, "table cell");
    }
    refuse(
        &page.replace("border-spacing:0", "border-spacing:0;caption-side:top"),
        CHECK,
        "caption-side context",
    );
}

#[test]
fn table_baselines_include_spacing_and_cell_padding_in_orthogonal_flex_columns() {
    for (outer, inner, axis, offset) in [
        ("horizontal-tb", "vertical-lr", "x", 10),
        ("horizontal-tb", "vertical-rl", "x", 136),
        ("vertical-lr", "horizontal-tb", "y", 10),
        ("vertical-rl", "horizontal-tb", "y", 10),
    ] {
        admit(
            &format!(
                r#"<style>
                #t {{position:relative;display:flex;flex-direction:column;align-items:baseline;
                     width:160px;writing-mode:{outer};font:12px/14px monospace}}
                #t > * {{writing-mode:{inner}}}
                table {{padding:4px;border:3px solid}}
                </style><div id="t"><table><tr><td style="vertical-align:baseline">
                    <div>two<br>lines</div></td></tr></table>
                <div data-offset-{axis}="{offset}">one</div></div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn an_orthogonal_table_requires_offsets_independent_of_word_widths() {
    let page = r#"<style>
        #t {display:flex;flex-direction:column;align-items:baseline;position:relative;
            font:12px/14px monospace;width:160px}
        #t > * {writing-mode:vertical-lr}
        </style><div id="t"><table><tr><td style="vertical-align:baseline">
        <div>two<br>lines</div></td></tr></table><div data-offset-x="3">one</div></div>"#;
    admit(page, CHECK);
    for other in [
        page.replace("data-offset-x", "data-expected-height"),
        page.replace("column", "column;flex-wrap:wrap"),
        page.replace("14px", "13px"),
        page.replace("<table>", r#"<table style="aspect-ratio:2">"#),
        page.replace("vertical-align:baseline", ""),
    ] {
        refuse(&other, CHECK, "table layout");
    }
}

#[test]
fn a_flex_line_reserves_the_table_minimum_before_shrinking_other_items() {
    for (axis, size, limit, width, height, sibling) in [
        ("row", "width", "40px", 126, 96, 10),
        ("column", "height", "35px", 116, 101, 5),
    ] {
        for property in [size.to_owned(), format!("max-{size}")] {
            for (outer, w, h, other) in [
                ("width:max-content", width, height, sibling),
                ("width:85px;height:75px", 85, 75, 0),
            ] {
                admit(
                    &format!(
                        r#"<div id="t" style="display:flex;flex-direction:{axis};align-items:start;{outer}"
                             data-expected-width="{w}" data-expected-height="{h}">
                            <table style="{property}:{limit}" data-expected-width="116" data-expected-height="96">
                                <tr><td><div style="width:110px;height:90px"></div></td></tr>
                            </table>
                            <div style="width:10px;height:5px" data-expected-{size}="{other}"></div>
                        </div>"#
                    ),
                    CHECK,
                );
            }
        }
    }
}

#[test]
fn a_grid_track_keeps_the_minimum_of_its_table_item() {
    for constraint in ["width:40px", "max-width:50px"] {
        admit(
            &format!(
                r#"<div id="t" style="position:relative;display:grid;grid-template-columns:auto 10px;width:100px">
                    <table style="{constraint}" data-expected-width="116">
                        <tr><td><div style="width:110px;height:10px"></div></td></tr>
                    </table>
                    <div style="width:10px;height:5px" data-offset-x="116"></div>
                </div>"#
            ),
            CHECK,
        );
    }
    admit(
        r#"<div id="t" style="position:relative;display:grid;width:max-content" data-expected-height="41">
            <table style="aspect-ratio:2;height:35px;max-width:50px" data-expected-height="36">
                <tr><td><div style="width:30px;height:30px"></div></td></tr>
            </table>
            <div style="width:10px;height:5px" data-offset-y="36"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_shrink_wrapping_block_respects_the_table_grid_minimum() {
    for (style, cell, expected) in [
        ("width:40px", 110, 116),
        ("max-width:50px", 110, 116),
        ("aspect-ratio:2;height:35px;max-width:50px", 110, 116),
        ("aspect-ratio:2;height:35px;max-width:50px", 30, 50),
    ] {
        admit(
            &format!(
                r#"<div id="t" style="float:left" data-expected-width="{expected}">
                    <table style="{style}" data-expected-width="{expected}">
                        <tr><td><div style="width:{cell}px;height:10px"></div></td></tr>
                    </table>
                </div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn a_cell_edit_can_raise_the_table_minimum_above_its_maximum_width() {
    let page = r#"<div id="t" style="width:max-content" data-expected-width="111">
        <table style="max-width:50px" data-expected-width="111">
            <tr><td data-expected-width="107">
                <div id="child" style="width:10px;height:10px"></div>
            </td></tr>
        </table>
    </div>"#;
    let script = r#"<script>
        child.style.width = "19px";
        child.offsetWidth;
        child.style.width = "105px";
        checkLayout('#t');
    </script>"#;
    admit(page, script);
    let stale = fixture(
        page,
        &script.replace("105px", "19px"),
        crate::seeds::HARNESS,
    );
    assert!(matches!(stale.outcome, Outcome::Differs(d) if d.got == "25"));
}

#[test]
fn a_fit_content_table_uses_the_available_width_after_intrinsic_measurement() {
    admit(
        r#"<div id="t" style="position:relative;width:min-content" data-expected-width="57">
            <div style="display:table;width:fit-content" data-expected-width="57" data-expected-height="30">
                <div style="float:left;width:36px;height:10px"></div>
                <div style="float:left;width:57px;height:20px" data-offset-y="10"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_positioned_table_keeps_its_content_minimum_on_both_axes() {
    for (writing, width, height) in [("horizontal-tb", 30, 20), ("vertical-rl", 10, 30)] {
        let page = format!(
            r#"<style>.box::before {{ content:'';display:block;width:10px;height:20px }}</style>
            <div id="t" style="position:relative;width:40px;height:40px;writing-mode:{writing}">
                <div class="box" style="position:absolute;inset:5px;display:table;justify-self:stretch"
                     data-expected-width="{width}" data-expected-height="{height}"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
    let large = r#"<div id="t" style="position:relative;display:grid;width:40px;height:40px">
        <div style="position:absolute;inset:5px;display:table;align-self:stretch"
             data-expected-width="50" data-expected-height="60">
            <div style="width:50px;height:60px"></div>
        </div>
    </div>"#;
    admit(large, CHECK);
    for other in [
        large.replace("data-expected-width", "data-offset-x"),
        large.replace("inset:5px", "top:5px"),
        large.replace("inset:5px", "inset:5px;aspect-ratio:2"),
    ] {
        refuse(&other, CHECK, "positioned table");
    }
}

#[test]
fn automatic_margins_place_a_table_from_the_start_of_crossed_insets() {
    for (direction, x) in [("ltr", 14), ("rtl", -5)] {
        let page = format!(
            r#"<div style="position:relative;display:inline-block;direction:{direction};
                           width:24px;height:32px;border:3px solid">
                <div id="t" style="position:absolute;display:table;margin:auto;
                                  inset:21px 17px 15px 14px"
                     data-expected-width="12" data-expected-height="14"
                     data-offset-x="{x}" data-offset-y="14">
                    <div style="width:12px;height:14px"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
        let moved = page.replace("21px", "22px");
        let result = fixture(&moved, CHECK, crate::seeds::HARNESS);
        assert!(matches!(result.outcome, Outcome::Differs(d)
            if d.attribute == "data-offset-y" && d.got == "15"));
        for other in [
            page.replace("21px 17px 15px 14px", "-12px 3px 7px 1px"),
            page.replace("margin:auto", "margin:0"),
            page.replace("position:relative", "position:static"),
            page.replace("data-offset-x", "data-total-x"),
        ] {
            refuse(&other, CHECK, "positioned table");
        }
    }
}

#[test]
fn an_empty_positioned_table_can_keep_space_for_both_column_edges() {
    let page = r#"<div style="position:relative;width:24px;height:32px">
        <div id="t" style="position:absolute;display:table;margin:auto;inset:3px;
             border-spacing:2px 3px" data-expected-width="4" data-offset-x="10"></div></div>"#;
    refuse(page, CHECK, "positioned table");
    let cell = page.replace("></div></div>", "><div style='width:0'></div></div></div>");
    admit(&cell, CHECK);
}

#[test]
fn an_empty_table_has_no_outer_tracks_for_an_intrinsic_ratio_transfer() {
    let page = r#"<div id="t" style="width:50px;height:60px">
        <table style="aspect-ratio:1/2;height:100%" data-expected-width="26"></table>
    </div>"#;
    refuse(page, CHECK, "table ratio");
    admit(
        &page
            .replace("aspect-ratio", "border-spacing:0;aspect-ratio")
            .replace("26", "30"),
        CHECK,
    );
}

#[test]
fn an_empty_orthogonal_table_transfers_its_grid_height_to_width() {
    let page = r#"<div id="t" style="display:grid;width:24px;height:32px">
        <div style="display:table;writing-mode:vertical-rl;aspect-ratio:1/2;height:100%;justify-self:start"
             data-expected-width="16" data-expected-height="32"></div>
    </div>"#;
    admit(page, CHECK);
    admit(
        &page
            .replace("vertical-rl", "vertical-lr")
            .replace("justify-self:start", "justify-self:normal")
            .replace("width=\"16\"", "width=\"24\"")
            .replace("height=\"32\"", "height=\"48\""),
        CHECK,
    );
    for other in [
        page.replace("display:grid", "display:block"),
        page.replace("></div>", "><div></div></div>"),
    ] {
        refuse(&other, CHECK, "table layout");
    }
}

#[test]
fn a_table_shrink_wraps_one_anonymous_cell_around_its_blocks() {
    admit(
        r#"<div id="t" style="width:200px">
            <div style="display:table" data-expected-width="51" data-expected-height="20">
                <div style="width:37px;height:11px"></div>
                <div style="width:51px;height:9px"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_table_resolves_percentage_limits_before_fitting_beside_a_float() {
    admit(
        r#"<div id="t" style="width:120px;position:relative">
            <div style="float:left;width:50px;height:20px"></div>
            <div style="display:table;width:10px;min-width:75%;height:10px"
                 data-expected-width="90" data-offset-x="0" data-offset-y="20"></div>
        </div>"#,
        CHECK,
    );
    admit(
        r#"<div id="t" style="width:120px;position:relative">
            <div style="float:right;width:50px;height:20px"></div>
            <div style="display:table;max-width:50%"
                 data-expected-width="60" data-expected-height="30" data-offset-y="0">
                <div style="float:left;width:40px;height:12px"></div>
                <div style="float:left;width:40px;height:18px" data-offset-y="12"></div>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn the_cell_minimum_can_move_the_whole_table_below_a_float() {
    let page = r#"<div id="t" style="width:120px;position:relative">
        <div style="float:left;width:50px;height:20px"></div>
        <div style="display:table;max-width:50%" data-expected-width="140" data-offset-y="20">
            <div style="width:140px;height:12px"></div>
        </div>
    </div>"#;
    admit(page, CHECK);
    refuse(
        &page
            .replace("max-width:50%", "margin:0 10px")
            .replace("140", "51")
            .replace("data-offset-y=\"20\"", "data-offset-y=\"0\""),
        CHECK,
        "table margin beside float",
    );
}

#[test]
fn local_float_and_table_sizes_move_together_after_a_paragraph() {
    let page = r#"<p>Check the two boxes below.</p>
        <div id="t" style="width:120px">
            <div style="float:right;width:50px;height:20px"></div>
            <div style="display:table;width:10px;min-width:50%;height:12px"
                 data-expected-width="60"></div>
        </div>"#;
    admit(page, CHECK);
    let wrong = fixture(&page.replace("50%", "25%"), CHECK, crate::seeds::HARNESS);
    assert!(matches!(wrong.outcome, Outcome::Differs(d) if d.got == "30"));
    assert!(wrong.html.unwrap().contains("Check the two boxes below."));
    for dependent in [
        page.replace("data-expected-width", "data-offset-y"),
        page.replace("data-expected-width", "data-expected-client-height"),
        page.replace("width:120px", "width:max-content"),
        page.replace("float:right", "margin-top:-10px;float:right"),
    ] {
        refuse(&dependent, CHECK, "font");
    }
}

#[test]
fn a_flex_line_includes_table_cell_padding_and_outer_spacing() {
    admit(
        r#"<div id="t" style="display:flex;width:160px" data-expected-height="28">
            <table data-expected-width="28" data-expected-height="28">
                <tr><td style="padding:12px" data-expected-width="24"></td></tr>
            </table>
        </div>"#,
        CHECK,
    );
}

#[test]
fn row_boxes_cover_the_cells_and_the_spacing_between_them() {
    admit(
        r#"<div id="t" style="position:relative;width:160px">
            <table style="border-spacing:3px 5px" data-expected-width="44"
                   data-expected-height="22" data-expected-padding-left="0">
                <tbody data-expected-width="38" data-expected-display="table-row-group">
                    <tr data-expected-height="12" data-expected-display="table-row">
                        <td data-expected-width="25" data-expected-display="table-cell" data-offset-x="3">
                            <div style="width:23px;height:10px" data-offset-x="1" data-offset-y="1"></div>
                        </td>
                        <td data-expected-width="10" data-offset-x="31" data-offset-y="5">
                            <div style="width:8px;height:10px"></div>
                        </td>
                    </tr>
                </tbody>
            </table>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_table_uses_the_distributed_flex_height_for_its_percentage_floor() {
    admit(
        r#"<div id="t" style="display:flex;flex-direction:column;width:96px">
            <div style="flex-basis:50px;height:150px" data-expected-height="50">
                <table style="height:100%;width:100%" data-expected-height="50">
                    <tr><td data-expected-width="92" data-expected-height="46">
                        <div style="height:14px" data-offset-y="16"></div>
                    </td></tr>
                </table>
            </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn an_empty_block_before_the_label_preserves_later_table_sizes() {
    let page = r#"<div></div><p>Check the box below.</p>
        <div id="t" style="display:flex;flex-direction:column;width:96px">
            <div style="flex-basis:50px;height:150px" data-expected-height="50">
                <table style="height:100%;width:100%" data-expected-height="50">
                    <tr><td><div style="height:14px"></div></td></tr>
                </table>
            </div>
        </div>"#;
    admit(page, CHECK);
    for before in [
        r#"<div data-expected-height="0"></div>"#,
        r#"<div style="height:10px" data-expected-height="10"></div>"#,
    ] {
        admit(
            &page.replace("<div></div>", before),
            "<script>checkLayout('body > div')</script>",
        );
    }
    admit(&page.replace("width:96px", "width:fit-content"), CHECK);
    admit(
        page,
        "<script>t.style.width='80px'; checkLayout('#t')</script>",
    );
    for dependent in [
        page.replace(
            "<div></div>",
            r#"<div style="float:left;width:20px;height:80px"></div>"#,
        ),
        page.replace("<p>", r#"<p data-expected-height="18">"#),
        page.replace("data-expected-height", "data-offset-y"),
        format!(r#"<body style="width:fit-content">{page}"#),
    ] {
        refuse(&dependent, CHECK, "font");
    }
    refuse(
        page,
        "<script>document.body.style.width='fit-content'; checkLayout('#t')</script>",
        "font",
    );
}

#[test]
fn a_table_distinguishes_height_from_a_minimum_when_the_cells_widen_it() {
    for (rule, height) in [("height", 40), ("min-height", 55)] {
        admit(
            &format!(
                r#"<div id="t" style="width:120px">
                <table style="aspect-ratio:2;{rule}:40px;border-spacing:0"
                       data-expected-width="110" data-expected-height="{height}">
                    <tr><td style="padding:0" data-expected-height="{height}">
                        <div style="width:110px;height:10px"></div>
                    </td></tr>
                </table>
            </div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn border_spacing_reduces_the_space_available_to_cells() {
    admit(
        r#"<table id="t" style="width:80px;box-sizing:content-box;padding:4px;border-spacing:1px 3px"
                   data-expected-width="88" data-expected-padding-top="4">
            <tr><td data-expected-width="78" data-offset-x="5" data-offset-y="7"></td></tr>
        </table>"#,
        CHECK,
    );
}

#[test]
fn native_table_fixup_keeps_the_limits_of_the_automatic_grid() {
    let page = r#"<table id="t" data-expected-width="6">
        <tbody><tr><td></td></tr></tbody>
    </table>"#;
    admit(page, CHECK);
    for (tag, reason) in [
        (r#"<td style="min-width:30px">"#, "table cell"),
        (r#"<td style="padding:10%">"#, "table cell"),
        (r#"<td style="aspect-ratio:2">"#, "table cell"),
        (r#"<td style="display:block">"#, "table display"),
        (r#"<td colspan="2">"#, "attribute td.colspan"),
        (r#"<td style="justify-self:start">"#, "table cell"),
    ] {
        refuse(&page.replace("<td>", tag), CHECK, reason);
    }
    refuse(
        &page.replace("<tr>", r#"<tr style="height:40px">"#),
        CHECK,
        "table row",
    );
    refuse(
        &page.replace("</tr>", "</tr><tr><td></td><td></td></tr>"),
        CHECK,
        "table columns",
    );
    refuse(
        &page.replace("<table ", r#"<table style="border-spacing:1.5px" "#),
        CHECK,
        "border-spacing",
    );
}

#[test]
fn inline_atoms_in_a_cell_can_expose_an_unverified_line_height() {
    let page = r#"<div id="t" style="display:flex;width:200px">
        <table style="width:100%;border-spacing:0"><tr><td style="padding:0" data-expected-width="200"><div
            style="display:inline-block;width:10px;height:10px"></div></td></tr></table>
    </div>"#;
    admit(page, CHECK);
    refuse(
        &page.replace("data-expected-width", "data-expected-height"),
        CHECK,
        "font",
    );
    refuse(
        &page.replace("data-expected-width", "data-offset-y"),
        CHECK,
        "font",
    );
    refuse(
        &page
            .replace("display:flex", "display:block")
            .replace("width:100%", "width:auto;aspect-ratio:2"),
        CHECK,
        "font",
    );
}

#[test]
fn a_tables_contribution_and_its_used_width_resolve_the_block_axis_separately() {
    for (width, height, cell, parent, used) in [
        ("min-content", "height:40px", 8, 80, 80),
        ("max-content", "min-height:40px", 8, 80, 8),
        ("fit-content", "min-height:40px;max-width:50px", 8, 80, 8),
        ("auto", "min-height:40px;max-width:50px", 8, 80, 50),
        ("auto", "max-height:15px", 115, 30, 115),
        ("60px", "max-height:15px", 115, 60, 115),
        ("10px", "min-height:40px", 8, 80, 10),
    ] {
        admit(
            &format!(
                r#"<div id="t" style="float:left" data-expected-width="{parent}">
                    <table style="border-spacing:0;aspect-ratio:2;width:{width};{height}" data-expected-width="{used}">
                        <tr><td style="padding:0"><div style="width:{cell}px;height:10px"></div></td></tr>
                    </table>
                </div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn an_automatic_table_and_its_float_share_the_transferred_minimum() {
    let page = r#"<div id="t" style="float:left" data-expected-width="80">
        <table style="aspect-ratio:2;min-height:40px;border-spacing:0"
               data-expected-width="80" data-expected-height="40">
            <tr><td style="padding:0" data-expected-width="80">
                <div style="width:8px;height:10px" data-offset-y="15"></div>
            </td></tr>
        </table>
    </div>"#;
    admit(page, CHECK);
    for other in [
        page.replace("float:left", "display:flex;width:80px"),
        page.replace("aspect-ratio", "padding:4px;aspect-ratio"),
    ] {
        refuse(&other, CHECK, "table ratio");
    }
}

#[test]
fn an_implied_row_keeps_its_cells_and_selector_matches() {
    let page = r#"<style>table > tbody > tr > td { padding:3px }</style>
        <div id="t">
            <table data-expected-width="10">
                <td data-expected-width="6"></td>
            </table>
            <table data-expected-width="18">
                <td></td><td data-offset-x="10"></td>
            </table>
        </div>"#;
    let result = fixture(page, CHECK, crate::seeds::HARNESS);
    assert!(
        matches!(result.outcome, Outcome::Matched),
        "{:?}",
        result.outcome
    );
    let reading = result.html.unwrap();
    assert_eq!(reading.matches("<tbody ").count(), 2);
    assert_eq!(reading.matches("<tr ").count(), 2);
    refuse(
        &page.replace("</div>", "</div></span>"),
        CHECK,
        "HTML parse error",
    );
    refuse(
        &page.replace("<table ", "<table class=a class=b "),
        CHECK,
        "HTML parse error",
    );
}

#[test]
fn only_the_verified_harness_can_follow_the_head_end_tag() {
    let harness = crate::seeds::HARNESS.replace("></script><", "></script>\n<");
    let source = format!(
        r#"<html><head><title>Table</title></head>
        {harness}
        <body onload="checkLayout('#t')"><table id="t" data-expected-height="6">
            <tr><td></td></tr>
        </table></body></html>"#
    );
    let result = fixture(&source, "", "");
    assert!(
        matches!(result.outcome, Outcome::Matched),
        "{:?}",
        result.outcome
    );
    for bad in [
        source.replace("</head>", "</head><style>td { padding: 4px }</style>"),
        source.replace("</table>", "</table></span>"),
        source.replace("</head>", "</head><!--after-->"),
    ] {
        assert!(matches!(
            fixture(&bad, "", "").outcome,
            Outcome::Unsupported(reason) if reason == "HTML parse error"
        ));
    }
}
