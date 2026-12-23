use super::*;

#[test]
fn a_paragraph_can_move_float_groups_without_changing_local_stretch_offsets() {
    let page = r#"<p>Check the boxes below.</p>
        <div style="position:relative;width:140px;height:80px">
            <div style="float:right;width:40px;height:27px"></div>
            <div class="item" style="width:100px;height:stretch;display:flow-root;margin-top:42px"
                 data-expected-height="80" data-offset-y="0"></div>
        </div>
        <div style="position:relative;width:140px;height:80px">
            <div style="float:left;width:40px;height:27px"></div>
            <div class="item" style="width:100px;height:stretch;clear:left;margin-top:42px"
                 data-expected-height="80" data-offset-y="27"></div>
        </div>"#;
    let check = "<script>checkLayout('.item')</script>";
    let result = fixture(page, check, crate::seeds::HARNESS);
    assert!(
        matches!(result.outcome, Outcome::Matched),
        "{:?}",
        result.outcome
    );
    assert_eq!(
        (result.reading.elements, result.reading.expectations),
        (2, 4)
    );
    assert!(result.html.unwrap().contains("Check the boxes below."));
    let wider = page.replacen("100px", "101px", 1);
    let wrong = fixture(&wider, check, crate::seeds::HARNESS);
    assert!(matches!(wrong.outcome, Outcome::Differs(d)
        if d.attribute == "data-offset-y" && d.got == "27"));
    for dependent in [
        page.replace("position:relative", "position:static"),
        page.replace("height:27px", "height:81px"),
        page.replace("width:40px", "width:141px"),
        page.replace("height:27px", "height:27px;padding-bottom:60px"),
        page.replace("height:80px", "height:80px;max-height:26px"),
        page.replace("margin-top:42px", "margin-top:-42px"),
        page.replace("data-offset-y", "data-expected-client-height"),
        page.replace(
            "<div style=\"position",
            "<div data-offset-y=\"0\" style=\"position",
        ),
        page.replace("<p>", r#"<p data-expected-height="18">"#),
    ] {
        refuse(&dependent, check, "font");
    }
}

#[test]
fn a_ratio_limits_a_definite_stretch_after_margin_collapse() {
    for display in ["block", "flow-root", "flex", "grid"] {
        for (limits, height) in [
            ("max-height:max-content", 100),
            ("max-height:fit-content", 100),
            ("min-height:max-content;max-height:30px", 100),
            ("max-height:min-content;min-height:130px", 130),
            ("", 120),
        ] {
            let page = format!(
                r#"<div id="t" style="width:200px;height:120px">
                    <div style="display:{display};width:stretch;height:stretch;aspect-ratio:2;margin:10px 0;{limits}"
                        data-expected-width="200" data-expected-height="{height}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_orthogonal_ratio_minimum_can_reject_a_float_band() {
    for display in ["block", "flow-root", "flex", "grid"] {
        for (height, width, y) in [(60, 200, 30), (55, 110, 0)] {
            let page = format!(
                r#"<div id="t" style="position:relative;width:200px">
                    <div style="float:right;width:90px;height:30px"></div>
                    <div style="display:{display};writing-mode:vertical-rl;aspect-ratio:2;
                         width:stretch;min-width:min-content;height:{height}px"
                         data-expected-width="{width}" data-expected-height="{height}" data-offset-y="{y}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn an_intrinsic_maximum_keeps_a_stretched_ratio_box_from_growing_to_taller_content() {
    for display in ["block", "flex", "grid"] {
        for (limit, height) in [("max-content", 100), ("none", 140)] {
            let page = format!(
                r#"<div id="t" style="width:200px;height:120px">
                    <div style="display:{display};width:stretch;aspect-ratio:2;max-height:{limit}"
                        data-expected-width="200" data-expected-height="{height}">
                        <div style="width:160px;height:140px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn fit_the_intrinsic_inline_bound_before_transferring_the_block_limit() {
    for display in ["block", "flex", "grid"] {
        for (inline, height, limits, width, used) in [
            (
                "max-width:max-content",
                "stretch",
                "max-height:max-content",
                200,
                100,
            ),
            (
                "min-width:min-content",
                "stretch",
                "max-height:max-content",
                240,
                120,
            ),
            (
                "max-width:max-content",
                "stretch",
                "min-height:max-content;max-height:30px",
                60,
                30,
            ),
            (
                "min-width:min-content",
                "stretch",
                "min-height:max-content;max-height:30px",
                200,
                100,
            ),
            (
                "max-width:max-content",
                "auto",
                "max-height:max-content",
                0,
                0,
            ),
        ] {
            let page = format!(
                r#"<div id="t" style="width:200px;height:120px">
                    <div style="display:{display};aspect-ratio:2;width:stretch;{inline};height:{height};{limits}"
                        data-expected-width="{width}" data-expected-height="{used}"></div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}

#[test]
fn the_automatic_inline_floor_supplies_the_intrinsic_block_minimum() {
    for display in ["block", "flex", "grid"] {
        for (width, height) in [(70, 35), (160, 80)] {
            let page = format!(
                r#"<div id="t" style="width:200px;height:120px">
                    <div style="display:{display};aspect-ratio:2;height:stretch;min-height:max-content;max-height:30px"
                        data-expected-width="{width}" data-expected-height="{height}">
                        <div style="width:{width}px;height:140px"></div>
                    </div>
                </div>"#
            );
            admit(&page, CHECK);
        }
    }
}
