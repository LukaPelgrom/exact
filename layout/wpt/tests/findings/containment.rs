use super::*;
use crate::seeds::HARNESS;

pub(crate) const HIDDEN: &str = r#"<style>
    .box {content-visibility:hidden;width:max-content;height:max-content;
        contain-intrinsic-width:23px;border:1px solid}
    .box::before {content:"";display:block;width:90px;height:80px}
    </style><div id="t"><div class="box" data-expected-client-width="23"
        data-expected-client-height="0"></div>
    <fieldset class="box" data-expected-client-width="47" data-expected-client-height="16"></fieldset>
    <canvas class="box" data-expected-client-width="23"
        data-expected-client-height="0"></canvas>
    <svg class="box" viewBox="0 0 2 1" data-expected-client-width="23"
        data-expected-client-height="0"></svg>
    <iframe class="box" data-expected-client-width="23" data-expected-client-height="0"></iframe>
    <button class="box" data-expected-client-width="35" data-expected-client-height="2"></button>
    <select class="box" data-expected-client-width="23" data-expected-client-height="17">
        <option>Wide label</option></select>
    <select class="box" multiple data-expected-client-width="23" data-expected-client-height="64">
        <option>Wide label</option></select></div>"#;

#[test]
fn skipped_contents_keep_intrinsic_overrides_and_native_edges() {
    for kind in ["content-visibility:hidden", "contain:size"] {
        let page = HIDDEN.replace("content-visibility:hidden", kind);
        admit(&page, CHECK);
        let higher = page.replace("width:23px", "size:23px 13px");
        assert!(matches!(fixture(&higher, CHECK, HARNESS).outcome,
            Outcome::Differs(d) if d.attribute == "data-expected-client-height" && d.got == "13"));
        let empty = page.replace("23px", "none");
        assert!(matches!(fixture(&empty, CHECK, HARNESS).outcome,
            Outcome::Differs(d) if d.attribute == "data-expected-client-width" && d.got == "0"));
    }
}

#[test]
fn hidden_contents_skip_generated_overflow_but_size_containment_keeps_it() {
    let page = r#"<style>#t {content-visibility:hidden;width:max-content;height:max-content;
        contain-intrinsic-size:15px 20px}
        #t::before {content:'';display:block;width:870px;height:32px}</style>
        <div id="t" data-expected-client-width="15" data-expected-client-height="20"></div>"#;
    admit(page, CHECK);
    refuse(
        &page.replace("content-visibility:hidden", "contain:size"),
        CHECK,
        "scrollbar geometry",
    );
}

#[test]
fn contained_client_sizes_exclude_ratio_hints_and_dependent_checks() {
    refuse(
        r#"<iframe id="t" data-expected-client-height="150"></iframe>"#,
        CHECK,
        "element iframe",
    );
    for edit in [
        HIDDEN.replace("<canvas ", r#"<canvas width="72" height="36" "#),
        HIDDEN.replace("<iframe ", r#"<iframe src="child.html" "#),
        HIDDEN.replace("<option>", r#"<option data-expected-width="23">"#),
        HIDDEN.replace("multiple", "multiple size=1"),
        HIDDEN.replace("height:max-content", "height:auto"),
        HIDDEN.replace("border:", "aspect-ratio:2;border:"),
        HIDDEN.replace("border:", "writing-mode:vertical-lr;border:"),
        HIDDEN.replace("border:", "padding:1em;border:"),
        HIDDEN.replace("data-expected-client-width", "data-offset-x"),
        HIDDEN.replace("data-expected-client-height", "data-expected-scroll-height"),
        HIDDEN.replace("</fieldset>", "<legend>Text</legend></fieldset>"),
        HIDDEN.replace("id=\"t\"", "id=\"t\" style=\"display:flex\""),
        format!("<style>option {{padding:8px}}</style>{HIDDEN}"),
    ] {
        assert!(
            matches!(
                fixture(&edit, CHECK, HARNESS).outcome,
                Outcome::Unsupported(_)
            ),
            "{edit}"
        );
    }
}

#[test]
fn empty_selects_keep_the_native_size_only_on_unspecified_axes() {
    let menu = r#"<select id="t" style="contain:size;contain-intrinsic-size:0px none;
        padding:3px;border:2px solid" data-expected-client-width="6"
        data-expected-client-height="23" data-expected-height="27"></select>"#;
    admit(menu, CHECK);
    let natural = fixture(&menu.replace("0px none", "none"), CHECK, HARNESS);
    assert!(matches!(natural.outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-client-width" && d.got == "22"));

    let list = r#"<select multiple id="t" style="contain:size;contain-intrinsic-width:37px;
        padding:0" data-expected-client-width="37" data-expected-client-height="64"></select>"#;
    admit(list, CHECK);
    let shorter = fixture(&list.replace("multiple", r#"size="3""#), CHECK, HARNESS);
    assert!(matches!(shorter.outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-client-height" && d.got == "48"));
    let empty = list.replace("37px;", "37px;contain-intrinsic-height:0px;");
    assert!(matches!(fixture(&empty, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-client-height" && d.got == "0"));
}

#[test]
fn native_select_sizes_require_an_empty_control_and_its_default_font() {
    let list = r#"<select id="t" multiple size="3" style="padding:0"
        data-expected-client-height="48"></select>"#;
    admit(list, CHECK);
    for edit in [
        list.replace("</select>", "Label</select>"),
        list.replace("multiple", "multiple disabled"),
        list.replace("padding:0", "font-size:20px"),
        list.replace("padding:0", "padding:1em"),
        list.replace("padding:0", "display:none"),
        list.replace(r#"size="3""#, r#"size="1""#),
        list.replace(r#"size="3""#, r#"size="3x""#),
        list.replace("data-expected-client-height", "data-offset-y"),
        format!("<div>{list}</div>"),
    ] {
        assert!(
            matches!(
                fixture(&edit, CHECK, HARNESS).outcome,
                Outcome::Unsupported(_)
            ),
            "{edit}"
        );
    }
}

pub(crate) const LISTS: &str = r#"<style>
    select {padding:1px 3px;border:2px solid}
    .case {contain:size}
    .width {contain-intrinsic-width:37px}
    .height {contain-intrinsic-height:27px}
    </style>
    <select id="sample" multiple size="2"></select>
    <select multiple class="case width" data-expected-client-width="43"></select>
    <select multiple class="case width" size="3" data-expected-client-width="43"></select>
    <select multiple class="case height" data-expected-client-height="29"></select>
    <select multiple class="case fixed" style="contain-intrinsic-size:37px 27px" data-expected-client-height="29"
        data-expected-client-width="43"></select>
    <script>
    const gauge = document.getElementById('sample');
    const across = gauge.clientWidth;
    for (let test of document.querySelectorAll('.case.width')) {
        gauge.size = test.size || 4;
        test.dataset.expectedClientHeight = gauge.clientHeight;
    }
    for (let box of document.querySelectorAll('.height')) {
        box.dataset.expectedClientWidth = across;
    }
    checkLayout('.case');
    </script>"#;

#[test]
fn select_client_heights_follow_each_change_to_the_reference_row_count() {
    let run = fixture(LISTS, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    let reading = run.reading;
    assert_eq!(
        (reading.calls, reading.harness_tests, reading.expectations),
        (1, 4, 8)
    );
    let stale = LISTS.replace("test.size || 4", "test.size || 2");
    assert!(matches!(fixture(&stale, "", HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-client-height"
            && d.expected == "34" && d.got == "66"));
    let changed = LISTS.replace("37px", "41px");
    assert!(matches!(fixture(&changed, "", HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-client-width" && d.got == "47"));
    // Switching the reference from a menu to a list changes its width.
    // The second loop still uses the width saved before that change.
    let menu = LISTS
        .replace(r#"multiple size="2""#, "")
        .replace(r#"multiple class="case height""#, r#"class="case height""#);
    admit(&menu, "");
}

#[test]
fn the_select_action_limit_counts_size_writes_reads_and_expectations() {
    use crate::{document::Document, seeds::fixture_files};
    let (_, script) = LISTS.split_once("<script>").unwrap();
    let accepts = |n| {
        let rows = r#"<select class="case width"></select>"#.repeat(84);
        let widths = r#"<select class="case height"></select>"#.repeat(n);
        let source = format!(
            r#"<!doctype html>{HARNESS}<select id="sample"></select>{rows}{widths}<script>{script}"#
        );
        let html = scraper::Html::parse_document(&source);
        Document::parse(&html, &source, "seed.html", &fixture_files()).is_ok()
    };
    assert!(accepts(2));
    assert!(!accepts(3));
}

#[test]
fn a_menu_can_copy_both_client_sizes_from_an_uncontained_select() {
    let page = r#"<select id="sample" style="padding:0"></select>
        <select class="case" style="contain:size;padding:0"
            data-expected-client-width="default" data-expected-client-height="default"></select>
        <script>
        const reference = document.getElementById("sample");
        const w = reference.clientWidth;
        const h = reference.clientHeight;
        for (let el of document.querySelectorAll(".case")) {
            el.dataset.expectedClientWidth = w;
        }
        for (let el of document.querySelectorAll(".case")) {
            el.dataset.expectedClientHeight = h;
        }
        checkLayout(".case");
        </script>"#;
    admit(page, "");
    for (edge, attr, expected, got) in [
        ("left", "data-expected-client-width", "19", "16"),
        ("top", "data-expected-client-height", "20", "17"),
    ] {
        let edit = page.replacen("padding:0", &format!("padding:0;padding-{edge}:3px"), 1);
        assert!(matches!(fixture(&edit, "", HARNESS).outcome,
            Outcome::Differs(d) if d.attribute == attr && d.expected == expected && d.got == got));
    }
}

#[test]
fn select_measurements_require_stable_targets_and_an_independent_reference() {
    for edit in [
        LISTS.replace("gauge", "window"),
        LISTS.replace("across", "gauge"),
        LISTS.replace("let test", "let gauge"),
        LISTS.replace("test.size || 4", "test.size || 04"),
        LISTS.replace("= gauge.clientHeight", "= 66"),
        LISTS.replace("= across", "= gauge.clientHeight"),
        LISTS.replace(".case.width'", ".case[size]'"),
        LISTS.replace("checkLayout('.case')", "checkLayout('.width')"),
        LISTS.replace("checkLayout", "gauge.remove(); checkLayout"),
        LISTS.replace("id=\"sample\"", "id=\"sample\" class=\"case\""),
        LISTS.replace("id=\"sample\"", "id=\"sample\" style=\"contain:size\""),
        LISTS.replace("'.case.width'", "'.case.width, #sample'"),
        LISTS.replace("size=\"3\"", "size=\"3\" id=\"sample\""),
        LISTS.replace("select {", "select[size] {"),
        LISTS.replace("select {", "select:last-child {"),
        LISTS.replace("data-expected-client-width", "data-offset-x"),
        LISTS.replacen("</select>", "Text</select>", 1),
    ] {
        assert!(
            matches!(fixture(&edit, "", HARNESS).outcome, Outcome::Unsupported(_)),
            "{edit}"
        );
    }
}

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
fn max_content_inline_blocks_keep_their_box_and_column_checks() {
    for page in [BOX.to_owned(), COLUMNS.replace("div", "span")] {
        let sized = page.replace(
            "display:inline-block",
            "display:inline-block;width:max-content;height:max-content",
        );
        admit(&sized, CHECK);
    }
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
