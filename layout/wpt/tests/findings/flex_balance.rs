use super::*;
use crate::seeds::HARNESS;

pub(crate) const BALANCED: &str = r#"<style>
    #t {position:relative;display:flex;width:100px;gap:10px;flex-wrap:balance}
    #t > div {width:25px;height:10px}
    </style>
    <div id="t" data-expected-height="30">
        <div></div><div></div>
        <div data-offset-y="20" data-offset-x="0"></div><div></div>
    </div>"#;

#[test]
fn balanced_wrapping_keeps_the_fixed_part_of_a_cyclic_gap() {
    for (axis, width, height, x, y) in [("row", 115, 25, 42, 15), ("column", 25, 55, 0, 30)] {
        let page = format!(
            r#"<style>
            #t {{position:relative;display:inline-flex;flex-flow:{axis} balance;gap:calc(5px + 10%)}}
            #t > div {{width:25px;height:10px}}
            </style>
            <div id="t" data-expected-width="{width}" data-expected-height="{height}">
                <div></div><div data-offset-x="{x}"></div>
                <div data-offset-y="{y}"></div><div></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_capped_column_fits_the_tallest_line_after_wrapping() {
    for (wrap, height, third) in [("wrap", 85, 60), ("balance", 55, 0)] {
        let page = format!(
            r#"<style>
            #t {{position:relative;display:flex;flex-flow:column {wrap};
                max-height:100px;row-gap:calc(5px + 10%)}}
            #t > div {{flex:none;height:25px}}
            </style>
            <div id="t" data-expected-height="{height}">
                <div></div><div></div><div data-offset-y="{third}"></div><div></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_percentage_limit_can_narrow_a_column_after_the_height_is_assigned() {
    for (limit, width, second) in [("0%", 60, 20), ("0px", 90, 35)] {
        let page = format!(
            r#"<div id="t" style="position:relative;display:flex;width:100px;
                flex-direction:column;align-items:flex-start">
                <div style="display:flex;flex-flow:column balance;height:15px;
                    flex-basis:content;min-height:{limit}"
                    data-expected-width="{width}" data-expected-height="20">
                    <div style="width:20px;height:10px;flex:none"></div>
                    <div style="width:30px;height:20px;flex:none" data-offset-x="{second}"></div>
                    <div style="width:40px;height:10px;flex:none;margin-bottom:-15px"
                        data-offset-y="20"></div>
                </div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn the_fixed_part_of_a_cyclic_flex_minimum_survives_a_smaller_maximum() {
    let column = "display:flex;flex-direction:column";
    let row = "display:flex;flex-flow:row balance;align-items:flex-start";
    let balanced_column = "display:flex;flex-flow:column balance";
    for (parent, child) in [
        (row, "display:block"),
        (column, row),
        (column, balanced_column),
        (column, column),
        ("display:block", "display:block"),
    ] {
        for (height, minimum) in [("auto", 5), ("60px", 17)] {
            let page = format!(
                r#"<div id="t" style="{parent};height:{height}">
                    <div style="{child};min-height:calc(5px + 20%);max-height:2px"
                        data-expected-height="{minimum}">
                        <div style="height:0"></div><div style="height:0"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn a_grid_resolves_a_balanced_items_minimum_again_after_sizing_its_row() {
    for bound in ["height:5px", "max-height:5px"] {
        let page = format!(
            r#"<div id="t" style="display:grid;grid-template-columns:100px"
                data-expected-height="20">
                <div style="display:flex;flex-flow:column balance;
                    min-height:calc(20px + 50%);{bound}" data-expected-height="30"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_balanced_line_counts_the_fixed_part_of_a_cyclic_inline_minimum() {
    for direction in ["row", "column"] {
        let page = format!(
            r#"<div id="t" style="display:inline-flex;flex-flow:{direction} balance"
                data-expected-width="20">
                <div style="width:5px;min-width:calc(20px + 50%)"
                    data-expected-width="30"></div>
            </div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn the_ratio_limits_column_breaks_before_child_percentages_resolve() {
    for wrap in ["wrap", "balance"] {
        let page = format!(
            r#"<style>
            #t {{display:flex;flex-direction:column;align-items:flex-start;max-height:25px}}
            #t > div {{display:flex;flex-flow:column {wrap};width:50px;padding:5px;
                box-sizing:border-box;aspect-ratio:4/1}}
            #t > div > div {{width:40px;height:calc(5px + 25%)}}
            </style>
            <div id="t"><div data-expected-height="13">
                <div></div><div></div><div></div>
            </div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_negative_margin_can_shorten_a_column_without_breaking_it() {
    for wrap in ["wrap", "wrap-reverse", "balance", "wrap-reverse balance"] {
        let page = format!(
            r#"<style>
            #t {{display:flex;flex-direction:column;align-items:flex-start}}
            #t > div {{position:relative;display:flex;flex-flow:column {wrap}}}
            #t > div > div {{width:40px;height:10px;flex:none}}
            </style>
            <div id="t"><div data-expected-width="40" data-expected-height="10">
                <div></div><div data-offset-x="0" data-offset-y="10"></div>
                <div style="margin-bottom:-20px" data-offset-y="20"></div>
            </div></div>"#
        );
        admit(&page, CHECK);
    }
}

#[test]
fn a_column_item_contributes_its_tallest_line_before_flexing() {
    for (wrap, limit, height, last) in [
        ("balance", "50px", 40, 20),
        ("wrap", "50px", 50, 0),
        ("balance", "50%", 50, 20),
    ] {
        let page = format!(
            r#"<style>
            #t {{display:flex;flex-direction:column;height:100px;position:relative}}
            #t > div {{display:flex;flex-flow:column {wrap};max-height:{limit}}}
            </style>
            <div id="t"><div data-expected-height="{height}">
                <div style="height:10px"></div><div style="height:20px"></div>
                <div style="height:30px"></div><div style="height:20px"></div>
                <div style="height:20px" data-offset-y="{last}"></div>
            </div></div>"#
        );
        admit(&page, CHECK);
    }
    // A single oversized item still contributes its full 70 px. The 60 px
    // parent shrinks both items in proportion to their 70 and 50 px bases.
    let page = r#"<div id="t" style="display:flex;flex-direction:column;height:60px">
        <div style="display:flex;flex-flow:column balance;max-height:50px;min-height:0"
            data-expected-height="35">
            <div style="height:70px"></div><div style="height:10px"></div>
        </div>
        <div style="height:50px;min-height:0" data-expected-height="25"></div>
    </div>"#;
    admit(page, CHECK);
}

#[test]
fn a_column_break_limit_leaves_percentages_indefinite_during_measurement() {
    let page = r#"<div id="t" style="display:flex;flex-direction:column;align-items:start">
        <div style="display:flex;flex-flow:column balance;flex-basis:content;
            height:50px;row-gap:10%" data-expected-width="10" data-expected-height="30">
            <div style="width:10px;height:50%" data-expected-height="0"></div>
            <div style="width:10px;height:20px"></div>
            <div style="width:10px;height:10px"></div>
        </div>
    </div>"#;
    admit(page, CHECK);
}

#[test]
fn an_inline_flex_ratio_resolves_both_the_line_gap_and_item_height() {
    let row = r#"<style>
        #t {display:inline-flex;position:relative;aspect-ratio:2/1;gap:10%;flex-wrap:balance}
        #t > div {width:40px;height:25%;flex:none}
        </style>
        <div id="t" data-expected-width="120" data-expected-height="60">
            <div></div><div></div><div data-offset-y="33" data-expected-height="15"></div>
        </div>"#;
    admit(row, CHECK);
    let cyclic = row.replace("aspect-ratio:2/1;", "");
    assert!(matches!(
        fixture(&cyclic, CHECK, HARNESS).outcome,
        Outcome::Differs(_)
    ));
}

#[test]
fn inline_flex_height_limits_constrain_the_width_before_breaking_lines() {
    for (limit, width, x, y) in [
        ("min-height:80px", 160, 112, 0),
        ("max-height:50px", 100, 0, 28),
        ("height:50px", 100, 0, 28),
    ] {
        let row = format!(
            r#"<style>
            #t {{display:inline-flex;position:relative;aspect-ratio:2/1;gap:10%;
                 flex-wrap:balance;{limit}}}
            #t > div {{width:40px;height:25%;flex:none}}
            </style>
            <div id="t" data-expected-width="{width}">
                <div></div><div></div><div data-offset-x="{x}" data-offset-y="{y}"></div>
            </div>"#
        );
        admit(&row, CHECK);
        admit(&row.replace("balance", "wrap"), CHECK);
    }
}

#[test]
fn balanced_flex_lines_move_the_third_item_before_distributing_space() {
    for rule in [
        "flex-wrap:balance",
        "flex-wrap:wrap balance",
        "flex-wrap:balance wrap",
        "flex-flow:row balance",
        "flex-flow:balance wrap row",
    ] {
        admit(&BALANCED.replace("flex-wrap:balance", rule), CHECK);
    }
    let greedy = BALANCED.replace("balance", "wrap");
    assert!(matches!(
        fixture(&greedy, CHECK, HARNESS).outcome,
        Outcome::Differs(_)
    ));
    let fitted = BALANCED.replace(
        "display:flex;width:100px;gap:10px",
        "display:inline-flex;gap:10px 10%",
    );
    admit(&fitted, CHECK);
    let reversed = BALANCED.replace(r#"data-offset-y="20""#, r#"data-offset-y="0""#);
    for rule in [
        "flex-wrap:wrap-reverse balance",
        "flex-wrap:balance wrap-reverse",
        "flex-flow:row wrap-reverse balance",
    ] {
        admit(&reversed.replace("flex-wrap:balance", rule), CHECK);
    }
}

pub(crate) const BALANCED_ITEMS: &str = r#"<style>
    #t {display:flex;flex-wrap:wrap;flex-wrap:balance;width:100px;gap:10px;margin:100px}
    #t > div {flex-grow:1;height:10px}
    </style>
    <div id="t">
        <div style="width:150px"></div>
        <div style="width:0;max-width:10px;margin:0 -50px" data-expected-width="10"></div>
        <div style="width:0" data-expected-width="120"></div>
        <div style="max-width:50px" data-expected-width="50"></div>
    </div>"#;

#[test]
fn a_flex_item_without_a_width_check_still_counts_as_a_target() {
    let script = "<script>checkLayout('#t > div')</script>";
    let run = |page: &str| fixture(page, script, HARNESS);
    let result = run(BALANCED_ITEMS);
    assert!(
        matches!(result.outcome, Outcome::Matched),
        "{:?}",
        result.outcome
    );
    assert_eq!((result.reading.harness_tests, result.reading.calls), (4, 1));
    assert_eq!(
        (result.reading.elements, result.reading.expectations),
        (3, 3)
    );
    for width in [10, 120, 50] {
        let wrong = BALANCED_ITEMS.replace(
            &format!(r#"data-expected-width="{width}""#),
            &format!(r#"data-expected-width="{}""#, width + 1),
        );
        assert!(matches!(run(&wrong).outcome, Outcome::Differs(d) if d.got == width.to_string()));
    }
    let first = BALANCED_ITEMS.replace(
        r#"style="width:150px""#,
        r#"style="width:150px" data-expected-width="99""#,
    );
    assert!(matches!(run(&first).outcome, Outcome::Differs(d) if d.got == "100"));
    let unknown = first.replace("data-expected-width=\"99\"", "data-expected-wdith=\"100\"");
    refuse(&unknown, script, "expectation data-expected-wdith");
}

#[test]
fn balanced_flex_lines_keep_signed_margins_when_growing() {
    let row = BALANCED_ITEMS
        .replace(
            r#"style="width:150px""#,
            r#"style="width:150px" data-expected-width="100""#,
        )
        .replace(r#"id="t""#, r#"id="t" data-expected-height="30""#);
    admit(&row, CHECK);
    let clamped = row.replace(r#"width="120""#, r#"width="70""#);
    assert!(matches!(fixture(&clamped, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.got == "120"));
}

#[test]
fn unmeasured_flex_items_require_a_complete_static_group() {
    let script = "<script>checkLayout('#t > div')</script>";
    for page in [
        BALANCED_ITEMS.replace("display:flex", "display:block"),
        BALANCED_ITEMS.replace("<style>", r#"<div id="log"></div><style>"#),
        BALANCED_ITEMS.replace("width:150px", "width:150px;position:absolute"),
        BALANCED_ITEMS.replace("width:150px", "width:150px;display:none"),
        BALANCED_ITEMS.replace(r#"<div id="t">"#, r#"<div id="t"><span></span>"#),
        BALANCED_ITEMS.replacen("</div>", "<div></div></div>", 1),
        BALANCED_ITEMS.replace("data-expected-width", "data-offset-x"),
        BALANCED_ITEMS.replace("data-expected-width", "data-expected-client-width"),
        BALANCED_ITEMS.replace("</style>", "#t:last-child {width:30px}</style>"),
    ] {
        refuse(&page, script, "unchecked target");
    }
    refuse(
        BALANCED_ITEMS,
        "<script>checkLayout('#t > div', false);checkLayout('#t')</script>",
        "unchecked target",
    );
    refuse(
        BALANCED_ITEMS,
        "<script>window.onload = () => {checkLayout('#t > div');};</script>",
        "unchecked target",
    );
    refuse(
        BALANCED_ITEMS,
        "<script>document.fonts.ready.then(() => checkLayout('#t > div'))</script>",
        "unchecked target",
    );
    let none = BALANCED_ITEMS.replace("data-expected-width", "data-test-width");
    refuse(&none, script, "no checked expectations");
}

#[test]
fn positioned_flex_rows_need_a_known_height_basis() {
    let row = r#"<style>
        body {margin:0}
        #t {display:flex;flex-wrap:balance;position:absolute;width:100px;top:0;bottom:0}
        #t > div {width:50px}
        </style>
        <div id="t"><div data-expected-height="0"></div><div></div></div>"#;
    refuse(row, CHECK, "flex viewport height");
    refuse(
        &row.replace("top:0;bottom:0", "height:50%"),
        CHECK,
        "flex viewport height",
    );
    let local = row.replace("<style>", "<style>body {position:relative}");
    admit(&local, CHECK);
    refuse(
        &local.replace("position:absolute", "position:fixed"),
        CHECK,
        "flex viewport height",
    );
    let fixed = row
        .replace("top:0;bottom:0", "height:80px")
        .replace("height=\"0\"", "height=\"80\"");
    admit(&fixed, CHECK);
}

#[test]
fn the_document_padding_box_can_differ_from_the_initial_containing_block() {
    let page = |root: &str, body: &str, placement: &str, expected: &str| {
        format!(
            r#"<style>html {{{root}}} body {{margin:0;{body}}}
            #t {{display:flex;flex-wrap:balance;position:absolute;top:0;{placement}}}
            </style><div id="t" {expected}></div>"#
        )
    };
    let center = "left:0;right:0;width:300px;justify-self:center";
    // The initial containing block centers the row at 250 px, even
    // when the root element is only 400 px wide.
    for (root, placement, expected) in [
        ("width:400px", center, r#"data-offset-x="50""#),
        (
            "max-width:400px",
            "position:fixed;right:0;width:100px",
            r#"data-offset-x="300""#,
        ),
        (
            "border-left:50px solid",
            "left:0;width:40px",
            r#"data-offset-x="50""#,
        ),
        (
            "height:240px;aspect-ratio:2/1",
            "left:0;width:50%",
            r#"data-expected-width="240""#,
        ),
        (
            "writing-mode:vertical-rl;height:300px",
            "left:0;width:40px;height:50%",
            r#"data-expected-height="150""#,
        ),
    ] {
        refuse(
            &page(root, "", placement, expected),
            CHECK,
            "flex viewport padding box",
        );
    }
    admit(
        &page(
            "width:400px",
            "position:relative",
            center,
            r#"data-offset-x="50""#,
        ),
        CHECK,
    );
    for root in ["width:100%", "padding-left:50px"] {
        admit(&page(root, "", center, r#"data-offset-x="250""#), CHECK);
    }
}

#[test]
fn a_positioned_flex_box_needs_the_viewport_along_the_document_block_axis() {
    for mode in ["vertical-rl", "vertical-lr"] {
        let page = |body: &str, style: &str, expected: &str| {
            format!(
                r#"<style>html {{writing-mode:{mode}}} body {{margin:0;{body}}}
                #t {{display:flex;flex-wrap:balance;position:absolute;top:0;{style}}}
                </style><div id="t" {expected}></div>"#
            )
        };
        for style in [
            "right:0;width:50%;height:40px",
            "left:0;width:stretch;height:40px",
            "left:50%;width:40px;height:40px",
            "left:0;right:0;height:40px",
            "writing-mode:horizontal-tb;left:0;max-width:50%;height:40px",
        ] {
            refuse(
                &page("", style, r#"data-expected-width="0""#),
                CHECK,
                "flex viewport width",
            );
        }
        let fixed = "width:20px;height:20px";
        if mode == "vertical-rl" {
            refuse(
                &page("width:100px", fixed, r#"data-offset-x="80""#),
                CHECK,
                "flex viewport width",
            );
        } else {
            admit(&page("width:100px", fixed, r#"data-offset-x="0""#), CHECK);
        }
        let inline = "left:0;width:40px;height:50%";
        let height = r#"data-expected-height="300""#;
        admit(&page("", inline, height), CHECK);
        admit(&page("position:relative", inline, height), READY);
        let block = "left:0;right:0;height:40px";
        let body = "position:relative;height:80px";
        let variable = page(body, block, r#"data-expected-width="0""#);
        admit(&variable, CHECK);
        refuse(&variable, READY, "harness log");
        admit(
            &page(
                "position:relative;width:80px",
                block,
                r#"data-expected-width="80""#,
            ),
            READY,
        );
    }
}

#[test]
fn an_orthogonal_flex_box_fits_its_inline_size_to_the_containing_height() {
    let page = r#"<style>
        body {margin:0}
        #t {display:flex;flex-wrap:balance;writing-mode:vertical-lr;
            position:absolute;top:0;left:0}
        #t > div {width:20px;height:50px;flex:none}
        </style>
        <div id="t" data-expected-width="80">
            <div></div><div></div><div></div><div></div>
        </div>"#;
    // All four items fit in the viewport. The empty document would
    // instead give each item its own column and pass a wrong width.
    for sizing in [
        "",
        "height:fit-content",
        "bottom:0;height:20px;min-height:fit-content",
        "bottom:0;height:200px;max-height:fit-content",
    ] {
        refuse(
            &page.replace("left:0", &format!("left:0;{sizing}")),
            CHECK,
            "flex viewport height",
        );
    }
    let local = page.replace("margin:0", "margin:0;position:relative");
    admit(&local, CHECK);
    refuse(&local, READY, "harness log");
    let definite = local
        .replace("margin:0", "margin:0;height:200px")
        .replace(r#"width="80""#, r#"width="20""#);
    admit(&definite, READY);
    admit(&page.replace("left:0", "left:0;height:50px"), CHECK);
}

#[test]
fn an_appended_log_can_stretch_a_flex_row_before_the_first_check() {
    let row = r#"<style>
        body {margin:0;position:relative}
        #t {position:absolute;top:0;bottom:0;width:100px;display:flex;flex-wrap:balance}
        #t > div {width:50px}
        </style>
        <div id="t"><div></div><div data-expected-height="0"></div></div>"#;
    let direct = "<script>checkLayout('#t > div')</script>";
    let later = "<script>document.fonts.ready.then(() => checkLayout('#t > div'))</script>";
    admit(row, direct);
    refuse(row, later, "unchecked target");
    let checked = row.replace("<div></div>", r#"<div data-expected-height="0"></div>"#);
    admit(&checked, direct);
    admit(
        &checked,
        "<script>checkLayout('#t > div', false);checkLayout('#t > div')</script>",
    );
    refuse(&checked, later, "harness log");
    refuse(&checked, READY, "harness log");
    refuse(
        &checked,
        "<script>window.onload = () => {t.style.width='100px';checkLayout('#t > div');};</script>",
        "harness log",
    );
    admit(&checked.replace("position:absolute;", ""), later);
    let fixed_body = checked
        .replace("margin:0", "margin:0;height:80px")
        .replace("height=\"0\"", "height=\"80\"");
    admit(&fixed_body, later);
}

#[test]
fn a_positioned_wrapper_can_pass_its_height_to_a_flex_row() {
    let wrapped = r#"<style>
        body {margin:0}
        #box {position:absolute;top:0;bottom:0;width:100px}
        #t {display:flex;flex-wrap:balance;height:100%}
        </style>
        <div id="box"><div id="t" data-expected-height="0"></div></div>"#;
    refuse(wrapped, CHECK, "flex viewport height");
    let local = wrapped.replace("margin:0", "margin:0;position:relative");
    admit(&local, CHECK);
    refuse(&local, READY, "harness log");
    let nested = local.replace("height:100%", "position:absolute;top:0;bottom:0");
    refuse(&nested, READY, "harness log");
    let fixed = local
        .replace("top:0;bottom:0", "height:40px")
        .replace(r#"height="0""#, r#"height="40""#);
    admit(&fixed, READY);
}

#[test]
fn an_intrinsic_bound_can_let_the_log_resize_a_positioned_body() {
    for sizes in [
        "height:0;min-height:min-content",
        "height:0;min-height:fit-content",
        "height:60px;max-height:max-content",
    ] {
        let page = format!(
            r#"<style>body {{position:relative;margin:0;{sizes}}}
            #t {{position:absolute;top:0;bottom:0;display:flex;flex-wrap:balance}}
            </style><div id="t" data-expected-height="0"></div>"#
        );
        admit(&page, CHECK);
        refuse(&page, READY, "harness log");
    }
}

#[test]
fn a_fixed_height_row_can_still_need_the_viewport_for_its_offset() {
    for (placement, offset) in [
        ("top:50%", 0),
        ("bottom:0", -20),
        ("top:0;bottom:0;margin:auto 0", -10),
        ("top:0;bottom:0;align-self:center", -10),
    ] {
        let page = format!(
            r#"<style>body {{margin:0}} #t {{display:flex;flex-wrap:balance;
                position:absolute;height:20px;{placement}}}</style>
                <div id="t" data-offset-y="{offset}"></div>"#
        );
        refuse(&page, CHECK, "flex viewport height");
    }
}

#[test]
fn default_alignment_keeps_an_overflowing_flex_box_at_the_start_edge() {
    for (property, axis) in [("align-self", "y"), ("justify-self", "x")] {
        let page = |alignment: &str, offset: i32| {
            format!(
                r#"<div style="position:relative;width:10px;height:10px">
                <div id="t" style="position:absolute;inset:0;display:flex;flex-wrap:balance;
                    width:20px;height:20px;{property}:{alignment}" data-offset-{axis}="{offset}"></div>
                </div>"#
            )
        };
        for (alignment, inset, wrong) in [("center", 0, -5), ("end", 0, -10), ("start", 4, 4)] {
            let placed =
                |offset| page(alignment, offset).replace("inset:0", &format!("inset:{inset}px"));
            admit(&placed(0), CHECK);
            assert!(matches!(
                fixture(&placed(wrong), CHECK, HARNESS).outcome,
                Outcome::Differs(d) if d.got == "0"
            ));
        }
        admit(&page("unsafe center", -5), CHECK);
        admit(&page("safe end", 0), CHECK);
        admit(&page("center", 10).replace("10px", "40px"), CHECK);
    }
}

pub(crate) const REVERSED_SCROLL: &str = r#"<div style="display:flex;flex-wrap:wrap-reverse balance;
    position:relative;overflow:hidden;width:20px;height:20px">
    <div id="t" style="position:absolute;inset:0;width:50px;height:50px;align-self:end;justify-self:end"
        data-offset-x="0" data-offset-y="-30"></div></div>"#;

#[test]
fn a_reversed_scroll_axis_allows_the_positioned_box_to_overflow_toward_the_start() {
    for display in ["flex", "inline-flex"] {
        let row = REVERSED_SCROLL.replace("display:flex", &format!("display:{display}"));
        admit(&row, CHECK);
        admit(&row.replace("wrap-reverse balance", "wrap-reverse"), CHECK);
        let column = row.replace(
            "flex-wrap:wrap-reverse balance",
            "flex-direction:column-reverse",
        );
        admit(&column, CHECK);
        let forward = row.replace("wrap-reverse balance", "balance");
        assert!(matches!(
            fixture(&forward, CHECK, HARNESS).outcome,
            Outcome::Differs(d) if d.got == "0"
        ));
    }
}

#[test]
fn a_positioned_edge_cannot_lose_its_unsafe_preference() {
    for parent in ["block", "flex", "grid"] {
        for (property, edge, axis) in [
            ("justify-self", "left", "x"),
            ("justify-self", "right", "x"),
            ("justify-self", "self-start", "x"),
            ("align-self", "self-end", "y"),
        ] {
            let page = format!(
                r#"<div style="display:{parent};position:relative;width:10px;height:10px">
                <div id="t" style="position:absolute;inset:4px;display:flex;flex-wrap:balance;
                    width:20px;height:20px;{property}:unsafe {edge}" data-offset-{axis}="0"></div>
                </div>"#
            );
            // The containing block limits the default position to zero.
            // An unsafe edge would instead place the box at 4 or −14 px.
            let default = page.replace("unsafe ", "");
            admit(&default, CHECK);
            refuse(&page, CHECK, "positioned alignment");
            if edge == "right" {
                let edit = "<script>document.getElementById('t').style.justifySelf = 'unsafe right'; checkLayout('#t');</script>";
                refuse(&default, edit, "positioned alignment");
            }
        }
    }
}

#[test]
fn positioned_flex_alignment_uses_the_overflow_preference_at_each_check() {
    for (property, setter, axis) in [
        ("justify-self", "justifySelf", "x"),
        ("align-self", "alignSelf", "y"),
        ("place-self", "placeSelf", "x"),
    ] {
        let page = |value: &str| {
            format!(
                r#"<div style="position:relative;width:10px;height:10px">
                <div id="t" style="position:absolute;inset:0;display:flex;flex-wrap:balance;
                    width:20px;height:20px;{property}:{value}" data-offset-{axis}="-5"></div>
                </div>"#
            )
        };
        let edit = |before: &str, value: &str| {
            format!(
                "<script>{before}document.getElementById('t').style.{setter} = '{value}'; checkLayout('#t');</script>"
            )
        };
        let original = page("unsafe center");
        admit(&original.replace("\"-5\"", "\"0\""), &edit("", "center"));
        for before in ["", "checkLayout('#t', false); "] {
            assert!(matches!(
                fixture(&original, &edit(before, "center"), HARNESS).outcome,
                Outcome::Differs(d) if d.got == "0"
            ));
        }
        admit(&page("center"), &edit("", "unsafe center"));
    }
}

#[test]
fn stretching_a_positioned_flex_box_can_move_it_inside_the_padding_edges() {
    for (property, axis, size) in [
        ("justify-self", "x", "width"),
        ("align-self", "y", "height"),
    ] {
        let page = |bounds: &str, offset| {
            format!(
                r#"<div style="position:relative;width:10px;height:10px">
                <div id="t" style="position:absolute;inset:4px;display:flex;flex-wrap:balance;
                    {bounds};{property}:stretch" data-offset-{axis}="{offset}"></div>
                </div>"#
            )
        };
        admit(&page("", 4), CHECK);
        admit(&page(&format!("{size}:2px"), 4), CHECK);
        for (bound, offset) in [(format!("{size}:8px"), 2), (format!("min-{size}:20px"), 0)] {
            admit(&page(&bound, offset), CHECK);
            assert!(matches!(
                fixture(&page(&bound, 4), CHECK, HARNESS).outcome,
                Outcome::Differs(d) if d.got == offset.to_string()
            ));
        }
    }
    let width = r#"<div style="position:relative;width:10px;height:10px">
        <div id="t" style="position:absolute;inset:4px;display:flex;flex-wrap:balance;
            width:8px;justify-self:stretch" data-expected-width="8"></div></div>"#;
    admit(width, CHECK);
    let wrong = width.replace("width=\"8\"", "width=\"9\"");
    assert!(matches!(
        fixture(&wrong, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.got == "8"
    ));
    assert!(matches!(
        fixture(&width.replace("8px", "8.5px"), CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.got == "9"
    ));
    let viewport = r#"<div id="t" style="position:absolute;inset:4px;display:flex;
        flex-wrap:balance;height:8px;align-self:stretch" data-offset-y="4"></div>"#;
    refuse(viewport, CHECK, "flex viewport height");
}

#[test]
fn balanced_flex_lines_require_one_contiguous_wrap_value() {
    for value in [
        "nowrap balance",
        "balance nowrap",
        "balance balance",
        "wrap balance wrap-reverse",
    ] {
        refuse(
            &BALANCED.replace("balance", value),
            CHECK,
            "value flex-wrap",
        );
    }
    for value in [
        "wrap row balance",
        "balance column wrap",
        "row balance column",
        "nowrap balance",
    ] {
        let page = BALANCED.replace("flex-wrap:balance", &format!("flex-flow:{value}"));
        refuse(&page, CHECK, "value flex-flow");
    }
    refuse(
        &BALANCED.replace("balance", "balance;flex-line-count:3"),
        CHECK,
        "property flex-line-count",
    );
}

#[test]
fn the_parents_self_edge_only_sets_the_static_position() {
    for (edge, x) in [("self-start", 0), ("self-end", 80)] {
        for align in ["", "align-self:auto"] {
            let page = format!(
                r#"<div style="position:relative;display:flex;flex-flow:column balance;
                    direction:rtl;width:100px;height:100px;align-items:{edge}">
                <div id="t" style="position:absolute;direction:ltr;width:20px;height:20px;
                    top:0;bottom:0;{align}" data-offset-x="{x}" data-offset-y="0"></div></div>"#
            );
            admit(&page, CHECK);
        }
    }
    let overflow = r#"<div style="position:relative;display:flex;flex-wrap:balance;
        width:100px;height:100px;align-items:self-start">
        <div id="t" style="position:absolute;top:20px;bottom:20px;left:0;width:20px;height:90px"
            data-offset-y="20"></div></div>"#;
    admit(overflow, CHECK);
    let explicit = overflow.replace("left:0", "left:0;align-self:self-start");
    assert!(matches!(
        fixture(&explicit, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.got == "10"
    ));
}

#[test]
fn positioned_self_edges_keep_the_flex_cross_axis_and_the_block_axis_separate() {
    for (insets, start, end) in [
        ("inset:0", [80, 0], [80, 80]),
        ("top:0;bottom:0", [0, 0], [80, 80]),
        ("left:0;right:0", [80, 0], [80, 0]),
        ("", [0, 0], [80, 0]),
    ] {
        for (edge, [x, y]) in [("self-start", start), ("self-end", end)] {
            let page = format!(
                r#"<div style="position:relative;display:flex;flex-flow:column balance;
                    direction:rtl;width:100px;height:100px">
                <div id="t" style="position:absolute;direction:ltr;width:20px;height:20px;
                    {insets};align-self:{edge}" data-offset-x="{x}" data-offset-y="{y}"></div></div>"#
            );
            admit(&page, CHECK);
        }
    }
}

pub(crate) const UNSAFE_CENTER: &str = r#"<div style="position:relative;display:flex;flex-wrap:balance;width:10px;height:10px">
    <div id="t" style="position:absolute;inset:0;width:20px;height:20px;place-self:unsafe center"
        data-offset-x="-5" data-offset-y="-5"></div></div>"#;

#[test]
fn positioned_flex_children_keep_their_overflow_preference_after_an_edit() {
    let page = UNSAFE_CENTER;
    admit(page, CHECK);
    let edit = "<script>document.getElementById('t').style.placeSelf = 'center'; checkLayout('#t');</script>";
    let safe = page.replace("\"-5\"", "\"0\"");
    admit(&safe, edit);
    admit(&safe.replace("unsafe center", "safe center"), CHECK);
    assert!(matches!(
        fixture(page, edit, HARNESS).outcome,
        Outcome::Differs(d) if d.got == "0"
    ));
}

#[test]
fn safe_alignment_can_move_the_static_position_on_the_other_axis() {
    let page = r#"<div style="position:relative;display:flex;flex-flow:row-reverse balance;
        writing-mode:vertical-lr;width:10px;height:10px">
        <div id="t" style="position:absolute;writing-mode:horizontal-tb;width:20px;height:20px;
            left:0;right:0;align-self:safe center" data-offset-y="-10"></div></div>"#;
    admit(&page.replace("safe center", "center"), CHECK);
    refuse(page, CHECK, "safe flex static position");
}
