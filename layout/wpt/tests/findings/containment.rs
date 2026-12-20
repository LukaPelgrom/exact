use super::*;
use crate::seeds::HARNESS;

pub(crate) const BOX: &str = r#"<style>#t::before{content:'';display:block;width:83px;height:42px}</style>
    <div id="t" style="display:inline-block;contain:size;contain-intrinsic-size:37px 19px;
        padding:3px 5px;border:2px solid;box-sizing:border-box;min-height:32px"
        data-expected-width="51" data-expected-height="32"
        data-expected-client-width="47" data-expected-client-height="28"></div>"#;

#[test]
fn size_containment_changes_the_content_contribution_before_box_limits() {
    admit(BOX, CHECK);
    let wider = BOX.replace("37px", "52px");
    assert!(matches!(fixture(&wider, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "66"));
}

#[test]
fn strict_flex_items_take_no_size_from_their_labels() {
    for direction in ["row", "column"] {
        let row = format!(
            r#"<p>Caption:</p><div id="t" style="display:inline-flex;flex-direction:{direction}"
                data-expected-width="37" data-expected-height="20">
                <div style="contain:strict;contain-intrinsic-size:37px 20px"
                    data-expected-width="37" data-expected-height="20">Long text</div></div>"#
        );
        let run = fixture(&row, CHECK, HARNESS);
        assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
        let reading = run.html.unwrap();
        assert!(reading.contains("Long text") && reading.contains("Caption:"));
        let empty = row.replace(";contain-intrinsic-size:37px 20px", "");
        assert!(matches!(fixture(&empty, CHECK, HARNESS).outcome,
            Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "0"));
    }
}

#[test]
fn a_contained_flex_basis_can_shrink_below_its_intrinsic_size() {
    for (direction, axis) in [("row", "width"), ("column", "height")] {
        let page = format!(
            r#"<div style="display:inline-flex;flex-direction:{direction};width:8px;height:8px">
                <div id="t" style="contain:strict;contain-intrinsic-size:35px"
                data-expected-{axis}="8">Long text</div></div>"#
        );
        admit(&page, CHECK);
        let minimum = page.replace("strict", &format!("strict;min-{axis}:min-content"));
        assert!(matches!(fixture(&minimum, CHECK, HARNESS).outcome,
            Outcome::Differs(d) if d.got == "35"));
        let zero = page
            .replace(";width:8px;height:8px", "")
            .replace("strict", "strict;flex:0 0 0px")
            .replace("=\"8\"", "=\"0\"");
        admit(&zero, CHECK);
    }
}

#[test]
fn contained_buttons_fit_their_inner_size_inside_the_authored_edges() {
    let button = BOX
        .replace("div", "button")
        .replace("display:inline-block;", "");
    admit(&format!(r#"<meta charset="utf8">{button}"#), CHECK);
    let no_width = button.replace("37px", "none");
    assert!(matches!(fixture(&no_width, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "14"));
}

#[test]
fn a_generated_block_cannot_borrow_the_body_font_on_a_button() {
    let button = BOX.replace("div", "button");
    admit(&button.replace("83px", "5rem"), CHECK);
    admit(&BOX.replace("83px", "3em"), CHECK);
    for width in ["3em", "calc(2em + 4px)"] {
        refuse(&button.replace("83px", width), CHECK, "font");
    }
}

#[test]
fn intrinsic_size_shorthand_resets_both_axes_before_longhand_overrides() {
    let page = r#"<div id="t" style="display:inline-block;contain:size;
        contain-intrinsic-size:23px;contain-intrinsic-height:38px"
        data-expected-width="23" data-expected-height="38"></div>"#;
    admit(page, CHECK);
    admit(
        &page.replace("intrinsic-height", "intrinsic-block-size"),
        CHECK,
    );
    admit(
        &page.replace(
            "23px;contain-intrinsic-height:38px",
            "10px 38px;contain-intrinsic-inline-size:23px",
        ),
        CHECK,
    );
    admit(
        &page
            .replace("23px;contain-intrinsic-height:38px", "23px")
            .replace("38", "23"),
        CHECK,
    );
    for (invalid, property) in [
        ("-3px", "width"),
        ("5%", "width"),
        ("none auto", "height"),
        ("auto 23px", "width"),
        ("2px 3px 4px", "size"),
    ] {
        refuse(
            &page.replace("23px", invalid),
            CHECK,
            &format!("value contain-intrinsic-{property}"),
        );
    }
}

#[test]
fn size_containment_needs_independent_checks_and_a_stable_log() {
    let row = r#"<div id="t" style="display:inline-flex" data-expected-width="0">
        <div style="contain:strict">Text</div></div>"#;
    let log = r#"<div id="log"></div>"#;
    admit(&format!("{log}{row}"), CHECK);
    for unsafe_page in [
        row.replace("data-expected-width", "data-offset-x"),
        row.replace("data-expected-width", "data-expected-scroll-width"),
        row.replace("Text", "<span>Text</span>"),
        row.replace(">Text", r#" id="log">Text"#),
        row.replace("Text</div>", "Text</div><div></div>"),
        row.replace("strict", "size"),
        format!("<style>body > :last-child {{width:90px}}</style>{row}"),
        format!(r#"<div id="log" style="height:10px"></div>{row}"#),
        BOX.replace("inline-block", "block"),
        BOX.replace("inline-block", "inline-block;writing-mode:vertical-lr"),
        BOX.replace("inline-block", "inline-block;white-space:pre"),
        BOX.replace("</div>", "Text</div>"),
    ] {
        refuse(&unsafe_page, CHECK, "size containment");
    }
    refuse(
        row,
        "<script>t.style.width = '80px'; checkLayout('#t')</script>",
        "size containment",
    );
}

pub(crate) const SCROLL: &str = r#"<style>#t::before{content:'';display:block;width:83px;height:42px}</style>
    <div id="t" style="display:inline-block;contain:size;contain-intrinsic-size:37px 65px;
        border:2px solid;overflow:auto;scrollbar-gutter:stable"
        data-expected-client-width="37" data-expected-client-height="65"
        data-expected-scroll-width="83" data-expected-scroll-height="65"></div>"#;

#[test]
fn a_contained_scrollport_includes_the_generated_block_and_end_padding() {
    for overflow in ["auto;scrollbar-gutter:stable", "auto", "hidden", "scroll"] {
        let page = SCROLL.replace("auto;scrollbar-gutter:stable", overflow);
        admit(&page, CHECK);
        let empty = page
            .replace("37px 65px", "none")
            .replace("width=\"37\"", "width=\"0\"")
            .replace("client-height=\"65\"", "client-height=\"0\"")
            .replace("scroll-height=\"65\"", "scroll-height=\"42\"");
        admit(&empty, CHECK);
    }
    let padded = SCROLL
        .replace("border:", "padding:3px 5px;border:")
        .replace("width=\"37\"", "width=\"47\"")
        .replace("width=\"83\"", "width=\"93\"")
        .replace("height=\"65\"", "height=\"71\"");
    admit(&padded, CHECK);
    let taller = SCROLL.replace("42px", "81px");
    assert!(matches!(fixture(&taller, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-scroll-height" && d.got == "81"));
}

#[test]
fn contained_scroll_sizes_require_reachable_fixed_content() {
    for outside in [
        SCROLL.replace("width:83px", "width:50%"),
        SCROLL.replace("height:42px", "height:0"),
        SCROLL.replace("width:83px", "margin-left:-5px;width:83px"),
        SCROLL.replace("overflow:auto;scrollbar-gutter:stable", "overflow:visible"),
        SCROLL.replace(
            "overflow:auto;scrollbar-gutter:stable",
            "overflow:hidden clip",
        ),
        SCROLL.replace("display:inline-block", "direction:rtl;display:inline-block"),
        SCROLL.replace("</div>", "Text</div>"),
    ] {
        refuse(&outside, CHECK, "size containment");
    }
    refuse(
        &SCROLL.replace("gutter:stable", "gutter:stable both-edges"),
        CHECK,
        "scrollbar geometry",
    );
}

pub(crate) const COLUMNS: &str = r#"<div id="t" style="display:inline-block;columns:32px 3;column-gap:5px;
        contain:size;contain-intrinsic-size:none 24px;border:2px solid"
        data-expected-client-width="106" data-expected-client-height="24"></div>"#;

#[test]
fn the_explicit_inner_width_overrides_the_whole_column_set() {
    admit(COLUMNS, CHECK);
    for (declaration, width) in [
        ("3 32px", "106"),
        ("32px 3;column-count:2", "69"),
        ("32px 3;column-width:36px", "118"),
    ] {
        admit(
            &COLUMNS.replace("32px 3", declaration).replace("106", width),
            CHECK,
        );
    }
    for (gap, width) in [
        ("column-gap:normal", "128"),
        ("", "128"),
        ("font-size:16.5px;column-gap:normal", "130"),
        ("font-size:16.5px;column-gap:16.5px", "129"),
        ("font-size:16.25px", "128"),
        ("font-size:110%", "132"),
    ] {
        admit(
            &COLUMNS.replace("column-gap:5px", gap).replace("106", width),
            CHECK,
        );
    }
    for width in ["0", "42"] {
        let narrower = COLUMNS.replace("none", &format!("{width}px"));
        assert!(matches!(fixture(&narrower, CHECK, HARNESS).outcome,
            Outcome::Differs(d) if d.attribute == "data-expected-client-width" && d.got == width));
    }
}

#[test]
fn intrinsic_width_limits_fit_the_contained_column_set() {
    for (declaration, width) in [
        ("width:min-content", "0"),
        ("width:max-content", "106"),
        ("width:fit-content", "106"),
        ("max-width:min-content", "0"),
        ("width:18px;min-width:max-content", "106"),
        ("width:130px;max-width:fit-content", "106"),
    ] {
        let page = COLUMNS.replace("display:", &format!("{declaration};display:"));
        admit(&page.replace("106", width), CHECK);
        let overridden = page.replace("none", "42px");
        assert!(matches!(fixture(&overridden, CHECK, HARNESS).outcome,
            Outcome::Differs(d) if d.got == "42"));
    }
}

#[test]
fn column_intrinsics_need_a_contained_empty_box_and_fixed_tracks() {
    for outside in [
        COLUMNS.replace("contain:size;", ""),
        COLUMNS.replace("column-gap:5px", "column-gap:25%"),
        COLUMNS.replace("columns:32px 3", "column-width:32px"),
        COLUMNS.replace("columns:32px 3", "column-count:3"),
        format!(
            "<style>#t::before{{content:'';display:block;width:10px;height:30px}}</style>{COLUMNS}"
        ),
    ] {
        refuse(&outside, CHECK, "column sizing");
    }
    for invalid in [
        "32px 0",
        "32px -2",
        "32px 65536",
        "auto 3",
        "32px 3px",
        "2 3",
        "32px 1 2",
    ] {
        refuse(&COLUMNS.replace("32px 3", invalid), CHECK, "value columns");
    }
}
