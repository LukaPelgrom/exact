use super::*;
use crate::seeds::HARNESS;

#[test]
fn a_content_flex_basis_measures_the_child_despite_a_definite_preference() {
    for (direction, main) in [("row", "width"), ("column", "height")] {
        let page = format!(
            r#"<div id="t" style="display:flex;flex-direction:{direction};width:120px;height:120px">
            <div style="{main}:19px;flex:0 0 content" data-expected-{main}="37">
                <div style="width:37px;height:37px"></div>
            </div></div>"#
        );
        for basis in [
            "0 0 content",
            "content 0 0",
            "content 0",
            "none;flex-basis:content",
        ] {
            admit(&page.replace("0 0 content", basis), CHECK);
        }
        assert!(matches!(
            fixture(&page.replace("content", "auto"), CHECK, HARNESS).outcome,
            Outcome::Differs(d) if d.attribute == format!("data-expected-{main}") && d.got == "19"
        ));
        for invalid in [
            page.replace("display:flex", "display:grid"),
            page.replace("flex:0 0", "position:absolute;flex:0 0"),
        ] {
            refuse(&invalid, CHECK, "value flex-basis");
        }
        for prefix in ["", "min-", "max-"] {
            let prop = format!("{prefix}{main}");
            refuse(
                &page.replace("flex:0 0 content", &format!("{prop}:content")),
                CHECK,
                &format!("value {prop}"),
            );
        }
    }
}

#[test]
fn a_content_flex_basis_transfers_a_definite_cross_size_before_flexing() {
    admit(
        r#"<div id="t" style="display:flex;width:200px;height:40px">
            <div style="width:23px;aspect-ratio:2;flex:none;flex-basis:content"
                data-expected-width="80" data-expected-height="40"></div>
            <canvas width="4" height="2" style="flex:0 0 content;width:23px;height:30px"
                data-expected-width="60" data-expected-height="30"></canvas>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_transferred_content_basis_does_not_clamp_the_intrinsic_row_width() {
    for (basis, preferred, row, used) in [
        ("content", 19, 19, 38),
        ("content", 75, 75, 38),
        ("0%", 19, 19, 19),
        ("48px", 19, 48, 48),
        ("auto", 19, 19, 19),
    ] {
        let rule = format!("flex:0 0 {basis};width:{preferred}px;height:19px");
        for item in [
            format!(
                r#"<canvas width="40" height="20" style="{rule}" data-expected-width="{used}"></canvas>"#
            ),
            format!(r#"<div style="aspect-ratio:2;{rule}" data-expected-width="{used}"></div>"#),
        ] {
            admit(
                &format!(
                    r#"<div id="t" style="display:inline-flex" data-expected-width="{row}">{item}</div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn an_intrinsic_row_keeps_the_content_floor_only_for_an_automatic_minimum() {
    for display in ["flex", "grid", "block"] {
        for (minimum, row) in [("auto", 43), ("0", 38)] {
            for width in ["auto", "min-content", "max-content"] {
                let used = if width == "auto" { row } else { 38 };
                admit(
                    &format!(
                        r#"<div id="t" style="display:inline-flex" data-expected-width="{row}">
                        <div style="display:{display};flex:0 0 content;aspect-ratio:2;
                                    width:{width};height:19px;min-width:{minimum}" data-expected-width="{used}">
                            <div style="width:43px;height:31px;flex:none"></div>
                        </div></div>"#
                    ),
                    CHECK,
                );
            }
        }
    }
}

#[test]
fn a_column_content_basis_measures_descendants_without_the_preferred_height() {
    for display in ["block", "flex", "grid"] {
        for (basis, canvas, width, height) in [
            ("content", "width:100%;height:100%", 14, 10),
            ("max-content", "width:100%;height:100%", 14, 10),
            ("auto", "width:100%;height:100%", 27, 19),
            ("content", "width:100%", 14, 10),
        ] {
            admit(
                &format!(
                    r#"<div id="t" style="display:flex;flex-direction:column;width:90px;height:100px">
                    <div style="display:{display};flex:0 0 {basis};height:19px;min-height:0;align-self:start"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <canvas width="14" height="10" style="display:block;{canvas}"
                            data-expected-width="{width}" data-expected-height="{height}"></canvas>
                    </div></div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn a_column_transfers_the_height_minimum_before_sharing_free_space() {
    for display in ["block", "flex", "grid"] {
        for wrap in ["nowrap", "wrap"] {
            for (ratio, child, rule, width, height, rest) in [
                (1, 1, "min-height:100px", 149.5, 149.5, 50.5),
                (2, 20, "min-height:40px;max-height:80%", 239., 119.5, 80.5),
                (2, 20, "min-height:30%;width:min-content", 209., 104.5, 95.5),
                (2, 20, "min-height:calc(20px + 20%)", 219., 109.5, 90.5),
                (2, 20, "min-height:calc(20px + 60%)", 280., 140., 60.),
                (
                    2,
                    20,
                    "min-height:40px;height:50%;flex-basis:content",
                    239.,
                    119.5,
                    80.5,
                ),
            ] {
                admit(
                    &format!(
                        r#"<div id="t" style="display:flex;flex-flow:column {wrap};align-items:start;
                                              width:160px;height:200px">
                            <div style="display:{display};aspect-ratio:{ratio};flex:1 0 auto;{rule}"
                                 data-expected-bounding-client-rect-width="{width}"
                                 data-expected-bounding-client-rect-height="{height}">
                                <div style="width:{child}px"></div>
                            </div>
                            <div style="flex:1 0 1px" data-expected-bounding-client-rect-height="{rest}"></div>
                        </div>"#
                    ),
                    CHECK,
                );
            }
        }
    }
}

#[test]
fn a_column_shrinks_from_the_width_capped_by_an_independent_height_maximum() {
    for display in ["block", "flex", "grid"] {
        for minimum in ["5%", "10px"] {
            admit(
                &format!(
                    r#"<div id="t" style="display:flex;flex-flow:column;align-items:start;width:160px;height:75px">
                        <div style="display:{display};aspect-ratio:2;min-height:{minimum};max-height:30px"
                             data-expected-bounding-client-rect-width="47.875"
                             data-expected-bounding-client-rect-height="23.9375">
                            <div style="width:120px"></div>
                        </div>
                        <div style="flex:0 1 64px" data-expected-bounding-client-rect-height="51.0625"></div>
                    </div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn a_column_refits_the_item_width_at_the_distributed_height() {
    let check = |display: &str, column: &str, flex: &str, width, height, child_height| {
        admit(
            &format!(
                r#"<div id="t" style="display:flex;flex-direction:column;width:90px;height:{column}">
                        <div style="display:{display};flex:{flex};height:19px;min-height:0;align-self:start"
                            data-expected-width="{width}" data-expected-height="{height}">
                            <canvas width="14" height="10" style="display:block;height:50%"
                                data-expected-width="{width}" data-expected-height="{child_height}"></canvas>
                        </div></div>"#
            ),
            CHECK,
        );
    };
    for display in ["block", "grid", "flex", "flex;flex-direction:column"] {
        check(display, "100px", "0 0 content", 7, 10, 5);
        check(display, "100px", "0 0 50%", 35, 50, 25);
        check(display, "75px", "1 1 content", 53, 75, 38);
        check(display, "auto", "0 0 36px", 25, 36, 18);
    }
    for display in ["block", "flex", "flex;flex-direction:column"] {
        check(display, "6px", "0 1 content", 4, 6, 3);
        check(display, "auto", "0 0 content", 14, 10, 10);
    }
    // The grid row keeps the canvas's 10 px automatic minimum.
    check("grid", "6px", "0 1 content", 7, 6, 5);
    check("grid", "auto", "0 0 content", 7, 10, 5);
}

#[test]
fn a_column_refits_intrinsic_bounds_at_the_distributed_height() {
    let check = |rule: &str, natural, column, width, canvas| {
        let page = format!(
            r#"<div id="t" style="display:flex;flex-direction:column;width:200px;height:{column}px">
                <div style="min-height:0;{rule}"
                    data-expected-width="{width}" data-expected-height="{column}">
                    <canvas width="20" height="{natural}" style="display:block;height:100%"
                        data-expected-width="{canvas}" data-expected-height="{column}"></canvas>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
        admit(
            &page.replace(&format!("height:{column}px"), "height:40px"),
            &format!(
                r#"<script>document.body.offsetTop;
                    document.getElementById('t').style.height = '{column}px';
                    checkLayout('#t');</script>"#
            ),
        );
    };
    for rule in [
        "flex:1 1 content;max-width:min-content",
        "flex:1 1 auto;width:10px;min-width:min-content",
        "flex:1 1 content;width:200px;max-width:max-content",
        "display:grid;flex:1 1 content;max-width:30px;min-width:min-content",
        "align-self:start;flex:1 1 auto;height:21px;min-width:min-content;max-width:30px",
        "display:grid;align-self:start;flex:1 1 14px;min-width:min-content;max-width:30px",
    ] {
        check(rule, 10, 80, 160, 160);
    }
    for (rule, width) in [
        ("flex:0 1 content;max-width:fit-content", 8),
        ("flex:0 1 50px;width:200px;max-width:min-content", 8),
        ("flex:0 1 content;width:10px;min-width:min-content", 10),
        (
            "align-self:start;flex:0 1 content;min-width:min-content;max-width:30px",
            8,
        ),
    ] {
        check(rule, 50, 20, width, 8);
    }
}

#[test]
fn an_orthogonal_item_transfers_the_fitted_inline_size_to_the_basis_and_minimum() {
    for display in ["block", "flex", "grid"] {
        for (basis, preference, alignment, limits, width, height) in [
            ("content", "19px", "start", "", 62, 31),
            ("content", "19px", "start", "min-height:0", 19, 10),
            ("content", "75px", "start", "min-width:0", 75, 38),
            (
                "content",
                "auto",
                "start",
                "min-width:0;min-height:0",
                62,
                31,
            ),
            ("content", "min-content", "stretch", "min-width:0", 240, 120),
            ("28px", "auto", "start", "", 62, 31),
            ("28px", "auto", "start", "max-height:22px", 44, 22),
        ] {
            admit(
                &format!(
                    r#"<div id="t" style="display:flex;width:160px;height:120px">
                        <div style="writing-mode:vertical-rl;display:{display};aspect-ratio:2;
                            flex:0 0 {basis};width:{preference};align-self:{alignment};{limits}"
                            data-expected-width="{width}" data-expected-height="{height}">
                            <div style="width:43px;height:31px;flex:none"></div>
                        </div></div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn an_orthogonal_row_item_fits_a_known_cross_size_before_ratio_transfer() {
    for display in ["block", "flex", "grid"] {
        for (basis, preferred, cross, [width, height]) in [
            ("content", "19px", "max-height:min-content", [19, 10]),
            (
                "content",
                "19px",
                "align-self:start;min-height:0;max-height:min-content",
                [19, 10],
            ),
            (
                "content",
                "19px",
                "align-self:start;min-height:24px;max-height:fit-content",
                [48, 24],
            ),
            (
                "auto",
                "19px",
                "align-self:start;min-height:24px;max-height:fit-content",
                [19, 24],
            ),
            (
                "content",
                "19px",
                "height:60px;align-self:start;max-height:fit-content",
                [19, 10],
            ),
            (
                "content",
                "auto",
                "height:60px;max-height:min-content;min-width:0",
                [60, 30],
            ),
            ("content", "19px", "min-height:min-content", [120, 60]),
            ("content", "19px", "height:60px", [120, 60]),
            ("max-content", "19px", "max-height:17px", [34, 17]),
            ("auto", "19px", "max-height:min-content", [19, 10]),
            (
                "11px",
                "19px",
                "max-height:min-content;min-width:0",
                [11, 6],
            ),
        ] {
            admit(
                &format!(
                    r#"<div id="t" style="display:flex;width:300px;height:60px">
                        <div style="display:{display};writing-mode:vertical-rl;width:{preferred};
                                    aspect-ratio:2;flex:0 0 {basis};{cross}"
                            data-expected-width="{width}" data-expected-height="{height}">
                            <div style="width:10px;height:30px;flex:none"></div>
                        </div>
                    </div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn the_orthogonal_block_offer_is_independent_of_the_main_minimum() {
    for (display, preference, width) in [
        ("flex", 19, 19),
        ("flex", 75, 75),
        ("grid", 19, 43),
        ("grid", 75, 75),
        ("block", 75, 43),
    ] {
        for minimum in ["0", "auto"] {
            admit(
                &format!(
                    r#"<div id="t" style="display:flex;width:160px;height:120px">
                        <div style="writing-mode:vertical-rl;display:{display};flex:0 0 content;
                            width:{preference}px;min-width:{minimum};align-self:start"
                            data-expected-width="{width}" data-expected-height="31">
                            <div style="width:43px;height:31px;flex:none"></div>
                        </div></div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn column_stretch_sizes_the_canvas_for_the_basis_and_automatic_minimum() {
    for (display, align, basis, preferred, column, width, height) in [
        ("grid", "stretch", "content", 19, 120, 120, 60),
        ("flex", "stretch", "content", 19, 120, 120, 60),
        ("flex", "stretch", "auto", 19, 120, 120, 19),
        ("flex", "stretch", "max-content", 75, 150, 150, 75),
        ("flex", "stretch", "34px", 75, 150, 150, 75),
        ("flex", "start", "34px", 75, 150, 68, 34),
    ] {
        admit(
            &format!(
                r#"<div id="t" style="display:inline-flex;flex-direction:column;align-items:{align}"
                        data-expected-width="{column}" data-expected-height="{}">
                    <div style="display:{display};height:{preferred}px;flex:0 0 {basis}"
                            data-expected-width="{width}" data-expected-height="{height}">
                        <canvas width="44" height="22" style="display:block;width:100%"></canvas>
                    </div>
                    <div style="width:120px;height:10px"></div>
                </div>"#,
                height + 10
            ),
            CHECK,
        );
    }
}

#[test]
fn a_fitted_column_width_stretches_the_item_before_ratio_transfer() {
    for (basis, limits, column, width, height, child) in [
        ("auto", "", 120, 120, 60, 30),
        ("content", "height:100px", 200, 200, 100, 50),
        ("content", "margin:0 10px", 120, 100, 50, 25),
        ("auto", "max-width:80px", 120, 80, 40, 20),
        ("content", "min-width:min-content", 120, 120, 60, 30),
        ("auto", "max-width:min-content", 120, 43, 22, 11),
    ] {
        admit(
            &format!(
                r#"<div id="t" style="display:inline-flex;flex-direction:column"
                    data-expected-width="{column}" data-expected-height="{}">
                    <div style="width:120px;height:10px"></div>
                    <div style="aspect-ratio:2;flex:0 0 {basis};{limits}"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:43px;height:50%" data-expected-height="{child}"></div>
                    </div>
                </div>"#,
                height + 10
            ),
            CHECK,
        );
    }
}

#[test]
fn a_column_fits_the_preferred_contribution_before_resolving_the_content_basis() {
    for display in ["block", "grid", "flex"] {
        for (align, preferred, column, width, height) in [
            ("start", "height:100px", 200, 44, 22),
            ("stretch", "height:100px", 200, 200, 100),
            ("stretch", "height:12px;min-width:0", 24, 24, 12),
        ] {
            admit(
                &format!(
                    r#"<div id="t" style="display:inline-flex;flex-direction:column;align-items:{align}"
                            data-expected-width="{column}">
                        <div style="display:{display};flex:0 0 content;{preferred};min-height:0;aspect-ratio:2"
                             data-expected-width="{width}" data-expected-height="{height}">
                            <div style="width:44px;height:31px;flex:none"></div>
                        </div>
                    </div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn a_column_measures_percentage_descendants_before_distributing_height() {
    let grow = "height:46px;flex:1 1 auto";
    let shrink = "height:51px;flex:0 1 20px";
    let content = "flex:1 1 content";
    let limit = "min-width:min-content;max-width:35px";
    for (wrap, display, sizing, bounds, preferred, column, width, height) in [
        ("nowrap", "block", grow, limit, "auto", 83, 99, 55),
        ("wrap", "grid", shrink, limit, "auto", 92, 36, 20),
        ("wrap", "flex", content, limit, "auto", 27, 99, 55),
        ("wrap", "block", grow, limit, "32px", 83, 99, 55),
        ("nowrap", "flex", shrink, limit, "125px", 92, 36, 20),
        ("wrap", "block", grow, "", "auto", 83, 99, 55),
    ] {
        admit(
            &format!(
                r#"<div id="t" style="display:inline-flex;flex-flow:column {wrap};align-items:start;height:65px"
                        data-expected-width="{column}">
                    <div style="display:{display};width:{preferred};min-height:0;{sizing};{bounds}"
                         data-expected-width="{width}" data-expected-height="{height}">
                        <canvas style="display:block;height:100%" width="18" height="10"
                                data-expected-width="{width}" data-expected-height="{height}"></canvas>
                    </div>
                    <div style="flex:none;width:27px;height:10px"></div>
                </div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn a_column_fits_each_intrinsic_contribution_to_its_own_offer() {
    for (outer, expected, height) in [
        ("min-content", 20, 20),
        ("max-content", 50, 10),
        ("auto", 30, 20),
    ] {
        for rule in [
            "width:20px;min-width:fit-content",
            "width:10px;min-width:fit-content",
            "width:100px;max-width:fit-content",
        ] {
            admit(
                &format!(
                    r#"{AHEM}<div style="width:30px;font:10px/1 Ahem">
                        <div id="t" style="display:inline-flex;flex-direction:column;width:{outer}"
                             data-expected-width="{expected}">
                            <div style="{rule}" data-expected-width="{expected}"
                                 data-expected-height="{height}">AA BB</div>
                        </div></div>"#
                ),
                READY,
            );
        }
    }
}

#[test]
fn a_column_transfers_height_limits_before_resolving_width_contributions() {
    for display in ["block", "grid", "flex"] {
        for (outer, rule, column, width, height) in [
            (
                "max-content",
                "height:fit-content;max-height:8px",
                16,
                16,
                8,
            ),
            ("min-content", "min-height:30px", 60, 60, 30),
            ("auto", "max-height:14px;max-width:35px", 28, 28, 14),
            ("max-content", "max-height:8px;min-width:30px", 30, 30, 8),
            (
                "max-content",
                "max-height:10px;min-width:fit-content",
                20,
                20,
                10,
            ),
            (
                "min-content",
                "max-height:8px;min-width:fit-content",
                16,
                16,
                8,
            ),
            (
                "max-content",
                "min-height:20px;max-width:min-content",
                40,
                40,
                20,
            ),
            (
                "auto",
                "height:fit-content;max-height:8px;min-width:fit-content",
                16,
                16,
                8,
            ),
            (
                "max-content",
                "height:50%;max-height:8px;min-width:fit-content",
                16,
                16,
                8,
            ),
            (
                "max-content",
                "width:10px;max-height:10px;min-width:fit-content;margin:0 5px",
                30,
                20,
                10,
            ),
        ] {
            admit(
                &format!(
                    r#"{AHEM}<div style="width:30px;font:10px/1 Ahem">
                        <div id="t" style="display:inline-flex;flex-direction:column;width:{outer}"
                             data-expected-width="{column}">
                            <div style="display:{display};aspect-ratio:2;{rule}"
                                 data-expected-width="{width}" data-expected-height="{height}">
                                <div>AA BB</div>
                            </div>
                        </div></div>"#
                ),
                READY,
            );
        }
    }
}

#[test]
fn wrapping_columns_transfer_height_limits_before_summing_line_widths() {
    for display in ["block", "flex", "grid"] {
        for (column, height, lines, expected) in [
            ("align-items:start", "50%", 1, 16),
            ("height:12px", "fit-content", 2, 32),
        ] {
            let item = format!(
                r#"<div style="display:{display};height:{height};aspect-ratio:2;max-height:8px"
                         data-expected-width="20" data-expected-height="8">
                    <div style="width:20px;height:10px" data-expected-width="20"></div>
                </div>"#
            );
            admit(
                &format!(
                    r#"<div id="t" style="display:inline-flex;flex-flow:column wrap;{column}"
                             data-expected-width="{expected}">{}</div>"#,
                    item.repeat(lines)
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn an_orthogonal_wrapping_column_allows_items_to_overflow_their_lines() {
    for (mode, column, block, lines, height) in [
        ("vertical-rl", "", "50%", 1, 16),
        ("vertical-lr", "block-size:12px", "fit-content", 2, 35),
    ] {
        let item = format!(
            r#"<div style="display:flex;aspect-ratio:0.5;max-block-size:8px;block-size:{block}"
                     data-expected-width="8" data-expected-height="20">
                <div style="inline-size:20px;block-size:10px"
                     data-expected-width="10" data-expected-height="20"></div>
            </div>"#
        );
        admit(
            &format!(
                r#"<div id="t" style="display:inline-flex;writing-mode:{mode};
                         flex-flow:column wrap;column-gap:3px;{column}"
                         data-expected-height="{height}">{}</div>"#,
                item.repeat(lines)
            ),
            CHECK,
        );
    }
}

#[test]
fn an_orthogonal_column_fits_its_content_within_a_definite_offer() {
    for (writing, width) in [("vertical-rl", 16), ("horizontal-tb", 55)] {
        admit(
            &format!(
                r#"<div style="writing-mode:{writing};height:45px;width:55px">
                    <div id="t" style="display:flex;writing-mode:horizontal-tb;flex-flow:column wrap;
                             align-items:start" data-expected-width="{width}">
                        <div style="aspect-ratio:2;max-height:8px;height:50%" data-expected-width="20">
                            <div style="width:20px;height:10px"></div>
                        </div>
                    </div></div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn an_orthogonal_block_fits_the_inline_range_of_a_wrapping_row() {
    for (offer, height, width) in [(15, 20, 12), (30, 30, 12), (50, 40, 6)] {
        admit(
            &format!(
                r#"<div style="width:80px;height:{offer}px">
                    <div id="t" style="writing-mode:vertical-rl"
                         data-expected-width="{width}" data-expected-height="{height}">
                        <div style="display:flex;flex-wrap:wrap"
                             data-expected-width="{width}" data-expected-height="{height}">
                            <div style="height:20px;width:6px"></div>
                            <div style="height:20px;width:6px"></div>
                        </div>
                    </div>
                </div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn a_row_measures_an_orthogonal_block_at_its_fitted_inline_size() {
    for (offer, width, height, child) in [
        ("max-content", 5.5, 11, 2.75),
        ("auto", 5.5, 11, 2.75),
        ("16px", 16., 16, 8.),
        ("80px", 80., 40, 20.),
    ] {
        admit(
            &format!(
                r#"<div id="t" style="display:inline-flex;align-items:start;height:200px;width:{offer}"
                        data-expected-bounding-client-rect-width="{width}">
                    <div style="writing-mode:vertical-rl;flex:1 1 content;min-width:0"
                         data-expected-bounding-client-rect-width="{width}" data-expected-height="{height}">
                        <div style="width:50%;aspect-ratio:0.5;max-width:20px;min-height:11px"
                             data-expected-bounding-client-rect-width="{child}" data-expected-height="{height}"></div>
                    </div>
                </div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn a_row_fits_orthogonal_bounds_before_measuring_its_own_width() {
    for (display, limits, width, height) in [
        ("flex", "min-height:max-content;max-height:20px", 6, 40),
        ("block", "height:75px;max-height:fit-content", 12, 30),
        ("grid", "height:fit-content;max-height:fit-content", 12, 30),
    ] {
        admit(
            &format!(
                r#"<div id="t" style="display:inline-flex;width:max-content;height:36px"
                         data-expected-width="{width}">
                    <div style="display:{display};writing-mode:vertical-rl;margin:3px 0;
                         flex:1 1 content;min-width:0;{limits}"
                         data-expected-width="{width}" data-expected-height="{height}">
                        <div style="display:flex;flex-wrap:wrap"
                             data-expected-width="{width}" data-expected-height="{height}">
                            <div style="height:20px;width:6px"></div>
                            <div style="height:20px;width:6px"></div>
                        </div>
                    </div>
                </div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn an_auto_height_row_remeasures_the_inline_limit_after_growth() {
    for (limits, height) in [
        ("height:75px;max-height:fit-content", 75),
        ("min-height:max-content;max-height:20px", 160),
    ] {
        admit(
            &format!(
                r#"<div id="t" style="display:flex;width:80px" data-expected-height="{}">
                    <div style="writing-mode:vertical-rl;flex:1 1 auto;width:35px;
                         margin:3px 0;{limits}" data-expected-width="80" data-expected-height="{height}">
                        <canvas width="10" height="20" style="display:block;width:100%"
                                data-expected-width="80" data-expected-height="160"></canvas>
                    </div>
                </div>"#,
                height + 6,
            ),
            CHECK,
        );
    }
}

#[test]
fn a_row_refits_orthogonal_inline_bounds_at_the_distributed_width() {
    for display in ["block", "grid", "flex"] {
        for limits in [
            "max-height:min-content",
            "min-height:min-content;max-height:30px",
            "height:10px;min-height:min-content",
        ] {
            admit(
                &format!(
                    r#"<div id="t" style="display:flex;width:80px;height:200px">
                        <div style="display:{display};writing-mode:vertical-rl;
                             flex:1 1 content;min-width:0;{limits}"
                             data-expected-width="80" data-expected-height="160">
                            <canvas width="10" height="20" style="display:block;width:100%"
                                    data-expected-width="80" data-expected-height="160"></canvas>
                        </div>
                    </div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn a_row_refits_an_orthogonal_column_after_assigning_its_block_size() {
    for row in [
        "display:flex;width:55px",
        "display:inline-flex",
        "display:inline-flex;flex-wrap:wrap",
    ] {
        for display in ["block", "flex", "grid"] {
            admit(
                &format!(
                    r#"<div style="{row};height:45px;align-items:start">
                        <div id="t" style="display:flex;writing-mode:vertical-lr;flex-flow:column wrap"
                             data-expected-width="8" data-expected-height="20">
                            <div style="display:{display};aspect-ratio:0.5;max-block-size:8px;block-size:50%"
                                 data-expected-width="4" data-expected-height="20">
                                <div style="inline-size:20px;block-size:10px"
                                     data-expected-width="10" data-expected-height="20"></div>
                            </div>
                        </div></div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn a_column_fits_an_unresolved_height_at_the_item_width() {
    let check = |outer: &str, align: &str, rule: &str, [column, width, height]: [u32; 3]| {
        admit(
            &format!(
                r#"{AHEM}<div id="t" style="display:inline-flex;flex-direction:column;
                     width:{outer};align-items:{align};font:10px/1 Ahem" data-expected-width="{column}">
                    <div style="aspect-ratio:2;{rule}" data-expected-width="{width}"
                         data-expected-height="{height}">AA BB</div>
                </div>"#
            ),
            READY,
        );
    };
    check(
        "min-content",
        "stretch",
        "height:50%;max-height:14px",
        [20, 20, 10],
    );
    check(
        "min-content",
        "stretch",
        "height:auto;max-height:14px",
        [20, 20, 14],
    );
    check(
        "max-content",
        "start",
        "height:50%;max-height:8px",
        [16, 20, 8],
    );
    check(
        "max-content",
        "stretch",
        "height:50%;max-height:8px",
        [16, 16, 8],
    );
    check(
        "min-content",
        "start",
        "height:50%;min-width:fit-content;max-height:14px",
        [20, 20, 10],
    );
    check(
        "max-content",
        "start",
        "height:50%;width:10px;min-width:min-content;max-height:14px",
        [20, 20, 10],
    );
}

#[test]
fn a_column_fits_width_limits_between_the_item_margins() {
    for (rule, width, height) in [
        ("width:10px;min-width:fit-content;margin:0 5px", 30, 20),
        ("width:100px;max-width:fit-content", 40, 20),
        ("min-width:fit-content;max-width:15px", 40, 20),
        (
            "aspect-ratio:2;min-width:fit-content;margin:0 5px;min-height:0",
            30,
            15,
        ),
    ] {
        admit(
            &format!(
                r#"{AHEM}<div id="t" style="display:flex;flex-direction:column;width:40px;font:10px/1 Ahem">
                    <div style="{rule}" data-expected-width="{width}"
                         data-expected-height="{height}">AA BB</div></div>"#
            ),
            READY,
        );
    }
}

#[test]
fn a_column_transfers_the_fitted_width_to_the_automatic_minimum() {
    admit(
        &format!(
            r#"{AHEM}<div id="t" style="display:flex;flex-direction:column;align-items:start;
                    width:40px;height:5px;font:10px/1 Ahem">
                <div style="aspect-ratio:2;min-width:fit-content;max-width:min-content;flex:0 1 2px"
                     data-expected-width="40" data-expected-height="20">
                    <div style="height:50px">AA BB</div>
                </div></div>"#
        ),
        READY,
    );
}

#[test]
fn a_column_fits_replaced_widths_before_the_canvas_flexes() {
    let minimum = "min-width:min-content;max-width:12px";
    for (wrap, width, height, bounds, column, used) in [
        ("wrap", "auto", "auto", "", 20, 102),
        ("wrap", "min-content", "auto", "max-width:42px", 20, 42),
        ("wrap", "34px", "31px", minimum, 62, 102),
        ("nowrap", "auto", "50%", minimum, 60, 102),
    ] {
        admit(
            &format!(
                r#"<div id="t" style="display:inline-flex;height:60px;flex-flow:column {wrap};align-items:start"
                        data-expected-width="{column}">
                    <canvas width="20" height="10" data-expected-width="{used}" data-expected-height="51"
                            style="width:{width};height:{height};flex:1 1 auto;min-height:0;{bounds}"></canvas>
                    <div style="flex:none;width:12px;height:9px"></div>
                </div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn a_wrapping_column_collects_replaced_items_at_their_preferred_contribution() {
    let minimum = "width:34px;min-width:min-content;max-width:15px";
    let narrow = "min-width:min-content;max-width:7px";
    let maximum = "max-height:min-content";
    for (height, preferred, rule, basis, floor, column, width, used_height) in [
        (63, 31, minimum, "content", "0", 126, 22, 11),
        (64, 31, minimum, "content", "0", 62, 22, 11),
        (63, 31, "width:min-content", "max-content", "0", 126, 22, 11),
        (63, 31, "max-width:30px", "content", "0", 30, 22, 11),
        (43, 31, maximum, "content", "auto", 22, 22, 11),
        (63, 31, "", "19px", "auto", 126, 38, 19),
        (63, 31, "", "19px", "min-content", 126, 38, 19),
        (63, 31, "", "19px", "0", 62, 38, 19),
        (12, 5, "", "content", "min-content", 46, 22, 11),
        (12, 5, narrow, "3px", "auto", 10, 10, 5),
    ] {
        let canvas = format!(
            r#"<canvas width="22" height="11" data-expected-width="{width}" data-expected-height="{used_height}"
                       style="height:{preferred}px;flex:0 1 {basis};min-height:{floor};{rule}"></canvas>"#
        );
        admit(
            &format!(
                r#"<div id="t" style="display:inline-flex;flex-flow:column wrap;align-items:start;
                           height:{height}px;gap:2px" data-expected-width="{column}">{canvas}{canvas}</div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn an_intrinsic_cross_minimum_can_outgrow_the_stretch_offer() {
    let column = "flex-direction:column;width:40px;height:28px";
    let row = "width:28px;height:40px";
    let inline = "min-width:min-content;max-width:7px";
    let block = "min-height:min-content;max-height:7px";
    for (flow, natural, limit, preferred, width, height) in [
        (column, [22, 11], inline, "height:5px", 10, 5),
        (column, [22, 11], inline, "height:31px", 22, 11),
        (column, [22, 11], inline, "aspect-ratio:1.5", 22, 15),
        (row, [11, 22], block, "width:5px", 5, 10),
        (row, [11, 22], block, "width:31px", 11, 22),
    ] {
        let [w, h] = natural;
        let canvas = format!(
            r#"<canvas width="{w}" height="{h}" data-expected-width="{width}" data-expected-height="{height}"
                       style="flex:0 1 3px;{preferred};{limit}"></canvas>"#
        );
        admit(
            &format!(r#"<div id="t" style="display:flex;gap:2px;{flow}">{canvas}{canvas}</div>"#),
            CHECK,
        );
    }
}

#[test]
fn an_intrinsic_column_fits_width_limits_at_the_preferred_height() {
    let minimum = "height:36px;flex:0 0 content;min-width:min-content;max-width:14px";
    let maximum = "height:36px;flex:0 0 content;max-width:min-content";
    let shrink = "height:17px;flex:0 1 12px;max-width:min-content";
    for (wrap, preferred, rule, column, width, used) in [
        ("nowrap", "32px", shrink, 26, 18, 12),
        ("wrap", "32px", maximum, 32, 27, 18),
        ("wrap", "auto", minimum, 108, 27, 18),
        ("wrap", "min-content", minimum, 108, 27, 18),
    ] {
        let item = format!(
            r#"<div style="width:{preferred};min-height:0;aspect-ratio:1.5;{rule}"
                        data-expected-width="{width}" data-expected-height="{used}">
                <div style="width:27px;height:19px"></div>
            </div>"#
        );
        admit(
            &format!(
                r#"<div id="t" style="display:inline-flex;flex-flow:column {wrap};align-items:start;height:63px"
                        data-expected-width="{column}">{item}{item}</div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn wrapping_columns_keep_the_preferred_width_contribution_before_distribution() {
    for display in ["block", "flex", "grid"] {
        for (basis, preferred, minimum, align, [w, h], column, [width, height]) in [
            ("10px", "50px", "auto", "stretch", [5, 5], 200, [200, 10]),
            ("10px", "50px", "0", "stretch", [5, 5], 100, [100, 10]),
            ("content", "50px", "auto", "stretch", [5, 5], 200, [200, 5]),
            ("content", "50px", "auto", "start", [5, 5], 200, [10, 5]),
            ("content", "50px", "0", "start", [5, 5], 200, [5, 3]),
            ("content", "auto", "0", "start", [5, 35], 5, [5, 3]),
            ("content", "24px", "0", "start", [140, 5], 280, [140, 70]),
        ] {
            let item = format!(
                r#"<div style="display:{display};height:{preferred};min-height:{minimum};aspect-ratio:2;flex:0 0 {basis}"
                    data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:{w}px;height:{h}px;flex:none"></div>
                </div>"#
            );
            admit(
                &format!(
                    r#"<div id="t" style="display:inline-flex;flex-flow:column wrap;height:60px;align-items:{align}"
                            data-expected-width="{column}">{item}{item}</div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn a_wrapping_column_measures_the_intrinsic_maximum_before_flexing_its_items() {
    for (basis, width, height) in [("content", 17, 9), ("11px", 22, 11)] {
        let item = format!(
            r#"<div style="display:flex;aspect-ratio:2;flex:0 0 {basis};max-width:min-content"
                    data-expected-width="{width}" data-expected-height="{height}">
                <div style="width:17px;height:21px;flex:none"></div>
            </div>"#
        );
        admit(
            &format!(
                r#"<div id="t" style="display:inline-flex;flex-flow:column wrap;height:72px;align-items:start"
                        data-expected-width="17">{item}{item}</div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn a_ratio_transferred_from_fitted_content_resolves_descendant_percentages() {
    for display in ["block", "flex", "grid"] {
        for (basis, extra, width, height, child) in [
            ("auto", "", 44, 22, 11),
            ("content", "height:100px", 44, 22, 11),
            ("content", "max-width:32px", 32, 16, 8),
            ("min-content", "width:80px", 80, 40, 20),
        ] {
            admit(
                &format!(
                    r#"<div id="t" style="display:flex;flex-direction:column;width:120px">
                        <div style="display:{display};flex:0 0 {basis};aspect-ratio:2;min-height:0;
                                    align-self:start;{extra}"
                            data-expected-width="{width}" data-expected-height="{height}">
                            <div style="width:44px;height:50%;flex:none" data-expected-height="{child}"></div>
                        </div>
                    </div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn a_column_caps_the_automatic_minimum_before_refitting_the_width() {
    for (flex, preference, width, height) in [
        ("0 0 auto", "width:min-content", 10, 5),
        ("0 0 2px", "width:max-content", 10, 5),
        ("0 0 content", "height:100px", 10, 5),
        ("0 0 content", "width:4px", 4, 5),
        ("1 1 content", "width:min-content", 160, 80),
    ] {
        admit(
            &format!(
                r#"<div id="t" style="display:flex;flex-direction:column;width:200px;height:80px">
                    <div style="aspect-ratio:2;flex:{flex};{preference};max-width:min-content"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:10px;height:10px"></div>
                    </div>
                </div>"#
            ),
            CHECK,
        );
    }
}

#[test]
fn a_column_refits_an_intrinsic_width_after_distributing_height() {
    for display in ["block", "grid", "flex"] {
        for (flex, rule, column, width, height) in [
            ("1 1 content", "", 100, 200, 100),
            ("0 1 content", "", 10, 20, 10),
            ("0 1 content", "height:min-content", 10, 44, 10),
            ("1 1 content", "max-width:max-content", 80, 160, 80),
            (
                "0 1 content",
                "height:min-content;min-width:min-content",
                10,
                20,
                10,
            ),
            ("1 1 content", "height:100px", 80, 160, 80),
            ("0 0 0px", "", 10, 0, 0),
        ] {
            admit(
                &format!(
                    r#"<div id="t" style="display:flex;flex-direction:column;width:120px;height:{column}px">
                        <div style="display:{display};flex:{flex};aspect-ratio:2;width:min-content;
                                    min-height:0;align-self:start;{rule}"
                            data-expected-width="{width}" data-expected-height="{height}">
                            <div style="width:44px;height:50%;flex:none"></div>
                        </div>
                    </div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn a_column_ratio_uses_the_inline_fit_even_with_an_intrinsic_height() {
    for display in ["flex", "grid", "block"] {
        for (basis, height, align, extra, width, used) in [
            ("content", "19px", "start", "", 43, 22),
            ("content", "50%", "start", "", 43, 22),
            ("auto", "auto", "start", "", 43, 22),
            ("auto", "19px", "start", "", 38, 19),
            ("content", "min-content", "stretch", "", 164, 82),
            ("auto", "min-content", "start", "min-height:auto", 43, 22),
            ("content", "min-content", "start", "flex-grow:1", 240, 120),
            (
                "auto",
                "min-content",
                "start",
                "max-width:min-content;flex-grow:1",
                240,
                120,
            ),
            (
                "content",
                "max-content",
                "start",
                "min-width:auto;max-width:fit-content;max-height:16px",
                32,
                16,
            ),
            ("content", "min-content", "start", "max-height:19px", 38, 19),
            ("content", "auto", "start", "min-height:auto", 62, 31),
            (
                "content",
                "min-content",
                "start",
                "min-width:auto;flex-grow:1",
                240,
                120,
            ),
            (
                "auto",
                "max-content",
                "start",
                "min-width:auto;max-height:16px",
                43,
                16,
            ),
        ] {
            admit(
                &format!(
                    r#"<div id="t" style="display:flex;flex-direction:column;width:164px;height:120px">
                    <div style="display:{display};flex:0 0 {basis};height:{height};align-self:{align};
                                min-width:0;min-height:0;aspect-ratio:2;{extra}"
                         data-expected-width="{width}" data-expected-height="{used}">
                        <div style="width:43px;height:31px;flex:none"></div>
                    </div>
                </div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn the_column_minimum_uses_the_fitted_width_even_with_a_definite_basis() {
    for display in ["flex", "grid", "block"] {
        for (basis, child, width, height) in [
            ("auto", 7, 43, 22),
            ("auto", 31, 62, 31),
            ("content", 7, 43, 22),
            ("content", 31, 62, 31),
        ] {
            admit(
                &format!(
                    r#"<div id="t" style="display:flex;flex-direction:column;width:164px;height:9px">
                <div style="display:{display};flex:0 1 {basis};height:90px;align-self:start;
                            min-width:0;aspect-ratio:2" data-expected-width="{width}" data-expected-height="{height}">
                    <div style="width:43px;height:{child}px;flex:none"></div>
                </div>
            </div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn a_stretch_basis_fits_the_margin_box_before_shrinking() {
    let page = r#"<div id="t" style="display:flex;width:120px">
        <div style="flex:0 1 stretch;min-width:0;margin:0 10px;border:4px solid;padding:6px"
            data-expected-width="52" data-expected-client-width="44"></div>
        <div style="flex:0 1 120px" data-expected-width="48"></div>
    </div>"#;
    for basis in [
        "0 1 stretch",
        "stretch 0 1",
        "stretch 0",
        "0 1 auto;flex-basis:stretch",
    ] {
        admit(&page.replace("0 1 stretch", basis), CHECK);
    }
    let fixed = page.replace("0 1 stretch", "0 0 stretch");
    assert!(matches!(fixture(&fixed, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "100"));
    for invalid in [
        page.replace("display:flex", "display:grid"),
        page.replace("min-width:0", "position:absolute"),
    ] {
        refuse(&invalid, CHECK, "value flex-basis");
    }
}

#[test]
fn a_stretch_basis_uses_the_container_inline_size_for_percentage_margins() {
    admit(
        r#"<div id="t" style="display:flex;width:120px;height:90px">
            <div style="writing-mode:vertical-rl;flex:0 0 stretch;margin-left:10%;margin-right:5%;
                        width:30px;min-width:0;padding:6px;border:2px solid"
                data-expected-width="102" data-expected-client-width="98"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn a_column_stretch_basis_uses_content_until_the_height_is_definite() {
    let page = r#"<div id="t" style="display:flex;flex-direction:column;width:120px">
        <div style="flex-basis:stretch;height:87px;min-height:0"
            data-expected-height="35"><div style="height:35px"></div></div>
    </div>"#;
    admit(page, CHECK);
    let definite = page.replace("width:120px", "width:120px;height:130px");
    admit(
        &definite,
        r#"<script>document.body.offsetTop; document.getElementById('t').style.height = 'auto';
            checkLayout('#t');</script>"#,
    );
    assert!(matches!(fixture(&definite, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "130"));
}

#[test]
fn a_basis_cannot_separate_the_two_flex_factors() {
    let page = r#"<style>#t {flex:0 0 45px}</style><div style="display:flex;width:120px">
        <div id="t" style="width:30px;flex:2 auto 1!important" data-expected-width="45"></div>
    </div>"#;
    for middle in ["auto", "0%", "25px", "stretch", "max-content", "content"] {
        admit(&page.replace("auto", middle), CHECK);
    }
    for valid in ["auto 2 1", "2 1 auto", "2 1 0", "0% 2 1"] {
        let changed = page.replace("2 auto 1", valid);
        assert!(
            matches!(fixture(&changed, CHECK, HARNESS).outcome,
            Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "120"),
            "{valid}"
        );
    }
    refuse(
        &page.replace("auto", "var(--basis)"),
        CHECK,
        "value flex-shrink",
    );
    refuse(
        page,
        r#"<script>document.getElementById('t').style.flex = '2 auto 1'; checkLayout('#t');</script>"#,
        "value flex-shrink",
    );
    admit(
        r#"<div id="t" style="display:flex;width:120px">
            <div style="flex:25px 2 0" data-expected-width="75"></div>
            <div style="flex:1 0 20px" data-expected-width="45"></div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn paragraph_labels_do_not_size_sibling_flex_items() {
    let page = r#"<p style="margin-bottom:4px">Row</p>
        <div style="display:flex;width:120px">
          <div class="item" style="flex:0 1 stretch;margin:10%;border:3px solid"
            data-expected-client-width="90"></div>
        </div>
        <p>Column</p>
        <div style="display:flex;width:120px;flex-direction:column">
          <div class="item" style="flex:0 1 stretch;min-height:0" data-expected-client-height="35">
            <div style="height:35px"></div>
          </div>
        </div>"#;
    let check = "<script>checkLayout('.item')</script>";
    admit(page, check);
    for metric in ["data-offset-y", "data-expected-scroll-height"] {
        refuse(
            &page.replace("data-expected-client-height", metric),
            check,
            "font",
        );
    }
    refuse(&format!(r#"<div id="log"></div>{page}"#), check, "font");
    refuse(&format!("<div>{page}</div>"), check, "font");
    refuse(
        &page
            .replace("display:flex", "display:block")
            .replace("stretch", "auto"),
        check,
        "font",
    );
}
