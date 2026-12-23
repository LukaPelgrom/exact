use super::*;
use crate::seeds::HARNESS;

#[test]
fn stretch_uses_the_block_container_across_an_inline_split() {
    let page = r#"<div style="width:100px;height:100px;border:solid">
        <span style="border:3px solid">
            <div id="t" style="height:stretch;margin:25px" data-expected-height="50"></div>
        </span></div>"#;
    admit(page, CHECK);
    let bare = page.replace("border:solid", "outline:solid");
    admit(&bare.replace(r#"height="50""#, r#"height="100""#), CHECK);
    assert!(matches!(fixture(&bare, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "100"));
    admit(
        &page
            .replace("<span", "<div></div><span")
            .replace("25px", "20px")
            .replace("50", "60"),
        CHECK,
    );
}

#[test]
fn a_split_block_resolves_auto_alignment_against_its_inline_parent() {
    let page = r#"<div id="t" style="width:200px;justify-items:start">
        <div style="height:20px" data-expected-width="0"></div>
        <span><div style="height:20px" data-expected-width="200"></div></span>
        </div>"#;
    admit(page, CHECK);
    let wrong = page.replace(r#"width="200""#, r#"width="0""#);
    assert!(matches!(fixture(&wrong, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "200"));
    admit(
        &page
            .replace("start", "stretch")
            .replace(r#"width="0""#, r#"width="200""#),
        CHECK,
    );
}

#[test]
fn each_side_of_a_split_inline_contributes_its_own_edges() {
    let page = format!(
        r#"{AHEM}<div style="display:inline-block;font:10px/1 Ahem">
        <div style="display:inline-block;width:135px;height:10px"></div><span
        style="padding-left:5px;border-right:10px solid"><div id="t" style="height:50px"
        data-expected-width="140"></div></span><div
        style="display:inline-block;width:100px;height:10px"></div></div>"#,
    );
    admit(&page, READY);
    admit(&page.replace("135px", "40px").replace("140", "110"), READY);
    let wrong = page.replace("135px", "136px");
    assert!(matches!(fixture(&wrong, READY, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "141"));
}

#[test]
fn a_fragmented_inline_has_no_single_box_for_the_checker() {
    let page = format!(
        r#"{AHEM}<div style="width:100px;font:10px/1 Ahem"><span>
        <div id="t" style="height:25px" data-expected-width="100"></div></span></div>"#
    );
    admit(&page, READY);
    for changed in [
        page.replace("<span>", "<span data-expected-height=\"25\">"),
        page.replace("data-expected-width", "data-offset-x"),
        page.replace("<span>", "<span style=\"position:relative\">"),
        page.replace("<span>", "<span style=\"white-space:pre\">"),
        page.replace("</span>", "text</span>"),
        page.replace("</span>", "<div></div></span>"),
        page.replace("height:25px", "height:25px;display:grid"),
    ] {
        refuse(&changed, READY, "block in inline");
    }
}

#[test]
fn a_split_edge_can_wrap_away_from_an_atomic_neighbor() {
    let page = format!(
        r#"{AHEM}<div style="font:12px/1 Ahem;width:100px">
        <div style="display:inline-block;width:100px;height:12px"></div><span
        style="border:solid"><div id="t" style="height:553px"
        data-expected-height="553"></div></span></div>"#
    );
    refuse(&page, READY, "block in inline");
    admit(&page.replace("Ahem;width:100", "Ahem;width:103"), READY);
}

#[test]
fn viewport_includes_both_the_margin_edge_and_the_overflowing_inline() {
    let page = |height, margin| {
        format!(
            r#"<div style="display:inline-block;vertical-align:top;height:554px;margin-bottom:{margin}px">
            <span style="border:3px solid"><div id="t" style="height:{height}px"
            data-expected-height="{height}"></div></span></div>"#
        )
    };
    // The body's bottom margin and the closing inline both end at 600 px.
    admit(&page(554, 30), CHECK);
    refuse(&page(554, 31), CHECK, "scrollbar geometry");
    refuse(&page(555, 30), CHECK, "scrollbar geometry");

    let wide = r#"<div style="width:732px;margin-right:25px">
        <span><div id="t" style="width:792px;height:10px"
        data-expected-width="792"></div></span></div>"#;
    admit(wide, CHECK);
    refuse(&wide.replace("792", "793"), CHECK, "scrollbar geometry");
}

#[test]
fn fixed_width_atoms_dominate_short_labels_in_a_shrink_to_fit_block() {
    let page = r#"<div style="justify-self:start;border:1px solid">
        <span style="display:inline-block;width:200px;height:50px">wide inline-block</span>
        <div id="t" style="height:50px" data-expected-width="200">block-in-inline</div>
        <span style="display:inline-block;width:100px;height:50px">inline-block</span>
        </div>"#;
    admit(page, CHECK);
    admit(&page.replace("200", "190"), CHECK);
    let wrong = page.replace("200px", "220px");
    assert!(matches!(fixture(&wrong, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "220"));
    for changed in [
        page.replace("block-in-inline", "wider than the available line"),
        page.replace("inline-block</span>", "unbreakableword</span>"),
        page.replace("50px", "15px"),
        page.replace("200px", "200px;max-width:60px"),
        page.replace("100px", "100px;padding:3px"),
        page.replace("data-expected-width", "data-expected-height"),
        page.replace("height:50px", "height:50px;font-weight:bold"),
        page.replace("block-in-inline", "WWWWWWWWWWWWW"),
        page.replace("justify-self:start", "justify-self:start;font-size:20px"),
        page.replace("data-expected-width", "data-offset-y"),
    ] {
        refuse(&changed, CHECK, "font");
    }
}

pub(crate) const TEMPLATE: &str = r#"<style>
    .sheet { display:inline-block; vertical-align:top }
    .sheet > .box { width:80px; height:90px; margin:10px }
    .sheet.frame > .box { border:2px solid }
    .sheet.line > .box { outline:solid }
    .item { height:stretch; margin:10px }
    </style><div id="log"></div>
    <div class="sheet">
      <div class="box"><div class="item"></div></div>
      <div class="box"><span style="border:3px solid;border-left-width:1px">
        <div class="item"></div></span></div>
    </div>"#;

pub(crate) const COPY: &str = r#"<script>
    let first = document.querySelector(".sheet");
    let second = first.cloneNode(true);
    first.classList.add("frame");
    second.classList.add("line");
    for (let cell of first.querySelectorAll(".item")) {
      cell.dataset.expectedHeight = "70";
    }
    for (let cell of second.querySelectorAll(".item")) {
      cell.dataset.expectedHeight = "90";
    }
    first.after(second);
    checkLayout(".item");
</script>"#;

#[test]
fn a_deep_copy_keeps_the_original_rows_and_gets_its_own_containing_blocks() {
    let run = fixture(TEMPLATE, COPY, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.harness_tests, run.reading.calls), (4, 1));
    assert_eq!((run.reading.elements, run.reading.expectations), (4, 4));
    let html = run.html.unwrap();
    let script = COPY.strip_prefix("<script>").unwrap();
    assert!(html.contains(&format!(">{script}")));
    assert_eq!(html.matches(r#"class="sheet""#).count(), 1);
    assert_eq!(html.matches(r#"class="item""#).count(), 2);
    assert!(!html.contains("data-expected-height="));
    for (expected, wrong) in [("70", "71"), ("90", "89")] {
        let edit = COPY.replace(expected, wrong);
        assert!(matches!(fixture(TEMPLATE, &edit, HARNESS).outcome,
            Outcome::Differs(d) if d.attribute == "data-expected-height"
                && d.expected == wrong && d.got == expected));
    }
}

#[test]
fn cloning_requires_one_stable_template_and_two_scoped_writes() {
    for script in [
        COPY.replace("true", "false"),
        COPY.replace("second.querySelectorAll", "first.querySelectorAll"),
        COPY.replace("let cell", "let second"),
        COPY.replace("first.after(second)", "second.after(first)"),
        COPY.replace("first", "checkLayout"),
        COPY.replace("90", "90px"),
        COPY.replace("line", "frame"),
        COPY.replace("first", "getComputedStyle"),
        COPY.replace("let second", "let first"),
        COPY.replace("second.classList.add", "first.classList.add"),
        COPY.replace("expectedHeight", "offsetY"),
        COPY.replace("checkLayout", "alert(0); checkLayout"),
        COPY.replace(r#"checkLayout(".item")"#, r#"checkLayout(".box")"#),
    ] {
        refuse(TEMPLATE, &script, "script");
    }
    for source in [
        TEMPLATE.replace("sheet\">", "sheet\" id=\"shared\">"),
        TEMPLATE.replace("3px solid", "3px solid!important"),
        TEMPLATE.replace(".sheet {", ".sheet[data-edited] {"),
        TEMPLATE.replace(".sheet {", ".sheet:last-child {"),
        TEMPLATE.replace(".sheet {", ".sheet::before {"),
        format!(r#"{TEMPLATE}<div class="item"></div>"#),
        format!(r#"{TEMPLATE}<div class="sheet"></div>"#),
        TEMPLATE.replace(
            "class=\"item\"",
            "class=\"item\" data-expected-height=\"0\"",
        ),
        TEMPLATE.replace("class=\"box\"", "class=\"box sheet\""),
    ] {
        refuse(&source, COPY, "script");
    }
}

#[test]
fn the_copy_and_each_expectation_share_the_action_limit() {
    let cells = r#"<div class="item"></div>"#.repeat(82);
    let group = format!(r#"<div class="sheet"> {cells}</div>"#);
    let script = COPY.replace("70", "0").replace("90", "0");
    // Eight fixed actions, 84 cloned nodes and 164 writes.
    let run = fixture(&group, &script, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(run.reading.expectations, 164);
    refuse(&group.replace("> ", "> <!--more-->"), &script, "script");
}
