use super::{admit, fixture, refuse, Outcome, CHECK};
use crate::seeds::HARNESS;

pub(crate) const SPANNING: &str = r#"<p>Scroll below</p>
    <div id="t" style="width:80px;height:90px;overflow:auto" data-expected-scroll-height="139">
        <div style="display:grid;grid-template-columns:80px;grid-template-rows:33px 45px;row-gap:12px;height:90px">
            <div style="grid-row:span 2"><div style="position:relative;top:100%;height:49px"></div></div>
        </div>
    </div>"#;

#[test]
fn grid_descendants_extend_the_reachable_scroll_height() {
    admit(SPANNING, CHECK);
    admit(&SPANNING.replace("top:100%", "bottom:-100%"), CHECK);
    let implicit = SPANNING
        .replace("grid-template-rows:33px 45px;row-gap:12px;", "")
        .replace("grid-row:span 2", "");
    admit(&implicit, CHECK);
    let clipped = SPANNING
        .replace("display:grid", "display:grid;overflow:hidden")
        .replace("139", "90");
    admit(&clipped, CHECK);
    let moved = SPANNING.replace("top:100%", "top:50%");
    assert!(matches!(fixture(&moved, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-scroll-height" && d.got == "94"));
}

#[test]
fn grid_scroll_height_requires_a_local_physical_scrollport() {
    for page in [
        SPANNING.replace("overflow:auto", "overflow:visible"),
        SPANNING.replace("overflow:auto", "overflow:auto;direction:rtl"),
        SPANNING.replace("height:90px;overflow", "height:auto;overflow"),
        SPANNING.replace("display:grid", "display:block"),
        SPANNING.replace("position:relative", "position:sticky"),
        SPANNING.replace("scroll-height", "scroll-width"),
    ] {
        refuse(
            &page.replace("<p>Scroll below</p>", ""),
            CHECK,
            "scrolling area",
        );
    }
    refuse(
        &SPANNING.replace("id=\"t\"", "id=\"t\" data-offset-y=\"42\""),
        CHECK,
        "font",
    );
}

pub(crate) const COLUMNS: &str = r#"<div id="t" style="display:grid;grid-template-columns:31px 46px 23px;
        column-gap:7px;width:min-content;overflow-y:scroll;padding:0 4px;border:2px solid"
        data-expected-client-width="122">words</div>"#;

#[test]
fn fixed_grid_columns_determine_the_scrollports_intrinsic_width() {
    for width in ["min-content", "max-content"] {
        let page = COLUMNS
            .replace("min-content", width)
            .replace("words", &"i".repeat(220));
        let run = fixture(&page, CHECK, HARNESS);
        assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
        let reading = run.html.unwrap();
        assert!(reading.contains(&"i".repeat(220)));
        assert!(reading.contains("overflow-y:scroll;"));
    }
    let wider = COLUMNS.replace("46px", "50px");
    assert!(matches!(fixture(&wider, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-client-width" && d.got == "126"));
}

#[test]
fn a_text_dependent_track_or_check_still_needs_a_known_font() {
    for page in [
        COLUMNS.replace("46px", "auto"),
        COLUMNS.replace("46px", "1fr"),
        COLUMNS.replace("client-width", "client-height"),
        COLUMNS.replace("client-width", "scroll-width"),
        COLUMNS.replace("words", "<div>words</div>"),
        COLUMNS.replace("width:min-content", "width:min-content;aspect-ratio:2"),
        COLUMNS.replace("display:grid", "display:grid;grid-auto-flow:column"),
        format!("<style>#t::before {{content:'';display:block}}</style>{COLUMNS}"),
    ] {
        refuse(&page, CHECK, "font");
    }
}

pub(crate) const FLEX_ITEM: &str = r#"<div id="t" style="display:flex;width:50px" data-expected-height="22">
    <div style="overflow:auto;min-width:0;min-height:0;border:1px solid"
        data-expected-client-width="48" data-expected-client-height="20">
        <div style="width:100px;height:20px"></div>
    </div></div>"#;

#[test]
fn a_horizontal_overlay_scrollbar_leaves_the_flex_item_client_box_intact() {
    for direction in ["row", "row-reverse"] {
        let page = FLEX_ITEM.replace(
            "display:flex",
            &format!("display:flex;flex-direction:{direction}"),
        );
        admit(&page, CHECK);
        let wider = page.replace("50px", "52px");
        assert!(matches!(fixture(&wider, CHECK, HARNESS).outcome,
            Outcome::Differs(d) if d.attribute == "data-expected-client-width" && d.got == "50"));
    }
}

#[test]
fn automatic_horizontal_overflow_needs_a_fixed_child_and_zero_flex_minima() {
    for page in [
        FLEX_ITEM.replace("display:flex", "display:block"),
        FLEX_ITEM.replace("min-height:0", "min-height:1px"),
        FLEX_ITEM.replace("min-width:0", "min-width:auto"),
        FLEX_ITEM
            .replace("100px", "200%")
            .replace("overflow:auto", "overflow:auto;width:48px"),
        FLEX_ITEM.replace("height:20px", "height:20px;position:relative;top:-5px"),
        FLEX_ITEM.replace("overflow:auto", "overflow:auto;direction:rtl"),
        FLEX_ITEM.replace("></div>", "></div><div></div>"),
    ] {
        refuse(&page, CHECK, "scrollbar geometry");
    }
}

pub(crate) const MEASURED: &str = r#"<style>
    .row, .column {position:relative;border:2px solid}
    .row {display:flex;width:46px}
    .column {display:inline-flex;writing-mode:vertical-rl;flex-direction:column;height:46px}
    .port {overflow:auto;min-width:0;min-height:0;border:1px solid}
    </style><body onload="checkLayout('.row, .column')">
    <div id="log"></div>
    <div class="row boxes" read-height add-gap>
        <div class="port"><div style="width:87px;height:23px"></div></div></div>
    <div class="row boxes" read-height>
        <div class="port"><div style="width:87px;height:20px"></div></div></div>
    <div class="column boxes" read-width add-gap>
        <div class="port"><div style="width:23px;height:87px"></div></div></div>
    <div class="column boxes" read-width>
        <div class="port"><div style="width:20px;height:87px"></div></div></div>
    <div id="gauge" style="display:inline-block;overflow:auto;width:40.5px;height:20px;border-right:3px solid">
        <div style="height:80px"></div></div>
    <script>
    var box = document.getElementById('gauge');
    var gap = box.offsetWidth - box.clientWidth;
    var list = document.getElementsByClassName('boxes');
    for (var j = 0; j < list.length; j++) {
        var item = list[j];
        // Include the outer and inner borders.
        var base = 26;
        if (item.hasAttribute('read-height')) {
            var dy = item.hasAttribute('add-gap') ? gap : 0;
            item.setAttribute('data-expected-height', base + dy);
        } else {
            var dx = item.hasAttribute('add-gap') ? gap : 0;
            item.setAttribute('data-expected-width', base + dx);
        }
    }
    </script>"#;

#[test]
fn a_single_probe_supplies_each_selected_flex_size_before_load() {
    let run = fixture(MEASURED, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.harness_tests, run.reading.calls), (4, 1));
    assert_eq!((run.reading.elements, run.reading.expectations), (4, 4));
    let html = run.html.unwrap();
    assert!(html.contains("box.offsetWidth - box.clientWidth"));
    assert!(html.contains("base + dx"));
    let border = MEASURED.replace("3px solid", "4px solid");
    assert!(matches!(fixture(&border, "", HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.expected == "30" && d.got == "29"));
    let marker = MEASURED.replace("read-width add-gap", "read-width");
    assert!(matches!(fixture(&marker, "", HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.expected == "26" && d.got == "29"));
}

#[test]
fn the_probe_loop_requires_one_measurement_and_stable_checked_targets() {
    for page in [
        MEASURED.replace("base", "onload"),
        MEASURED.replace("base", "status"),
        MEASURED.replace("list", "localStorage"),
        MEASURED.replace("list", "screen"),
        MEASURED.replace("var j = 0", "var j = 1"),
        MEASURED
            .replace("var j =", "var scrollX =")
            .replace("j <", "scrollX <")
            .replace("j++", "scrollX++")
            .replace("list[j]", "list[scrollX]"),
        MEASURED.replace("box.clientWidth", "item.clientWidth"),
        MEASURED.replace("box.offsetWidth", "box.offsetHeight"),
        MEASURED.replace("gap =", "gap = 0; gap ="),
        MEASURED.replace("j++", "j--"),
        MEASURED.replace("j++", "j\n++"),
        MEASURED.replace("list[j]", "list[0]"),
        MEASURED.replace("26;", "026;"),
        MEASURED.replace("var dy", "var base"),
        MEASURED.replace("base + dx", "base + dy"),
        MEASURED.replace("base + dx", "base - dx"),
        MEASURED.replace(
            "dx = item.hasAttribute('add-gap')",
            "dx = item.hasAttribute('read-width')",
        ),
        MEASURED.replace("data-expected-height", "data-expected-width"),
        MEASURED.replace("read-width add-gap", "read-height read-width"),
        MEASURED.replace("id=\"gauge\"", "id=\"gauge\" add-gap"),
        MEASURED.replace("id=\"log\"", "id=\"gauge\""),
        MEASURED.replace("id=\"log\"></div>", "id=\"log\"><div></div></div>"),
        MEASURED.replace(".row, .column')", ".row')"),
        MEASURED.replace(".row, .column')", "[data-expected-height], .column')"),
        MEASURED.replace(".row, .column')", ".row, .column', false)"),
        MEASURED.replace("</style>", "[data-expected-width] {width:12px}</style>"),
        MEASURED.replace("</style>", "div:last-child {width:12px}</style>"),
        MEASURED.replace("inline-block", "block"),
        MEASURED.replace("40.5px", "50%"),
        MEASURED.replace("overflow:auto;width:40", "overflow:scroll;width:40"),
        MEASURED.replace("read-width add-gap", "read-width add-gap data-offset-y='0'"),
        MEASURED.replace("position:relative", "position:sticky"),
        MEASURED.replace("<body ", "<body style='width:320px' "),
        MEASURED.replace("var base = 26;", "var base = '26';"),
        MEASURED.replace("</script>", "alert(1);</script>"),
        format!("{MEASURED}<div></div>"),
    ] {
        refuse(&page, "", "script");
    }
}

#[test]
fn both_probe_reads_count_toward_the_script_limit() {
    let extra = r#"<div class="row boxes" style="width:26px;border:0"></div>"#;
    let page = |n| MEASURED.replace("<script>", &format!("{}<script>", extra.repeat(n)));
    // The four original targets leave room for 249 writes after two reads and one check.
    admit(&page(249), "");
    refuse(&page(250), "", "script");
}

pub(crate) const RESIZED: &str = r#"<style>html,body {margin:0;padding:0}</style>
    <div id="log"></div><p>An <em>independent</em> label</p>
    <div id="t" style="display:flex;width:320px">
        <div style="width:120px;height:80px;margin:0 auto" data-offset-x="100">
            <div style="height:40px;overflow-y:auto;visibility:hidden"><div id="inner"></div></div>
        </div>
    </div>"#;
pub(crate) const GROW: &str = r#"<script>document.body.offsetTop;
    document.getElementById("inner").style.height="900px";
    checkLayout('#t');</script>"#;

#[test]
fn hidden_scrollports_keep_their_boxes_and_their_contents() {
    let page = r#"<div id="t" style="visibility:hidden;height:30px;overflow:auto"
        data-expected-client-height="30"><div style="height:800px;visibility:visible"
        data-expected-height="800"></div></div>"#;
    let run = fixture(page, CHECK, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(run.reading.expectations, 2);
    let html = run.html.unwrap();
    assert!(html.contains("visibility:hidden;"));
    assert!(html.contains("visibility:visible;"));
    refuse(
        &page.replace("hidden", "collapse"),
        CHECK,
        "value visibility",
    );
}

#[test]
fn a_label_cannot_shift_the_flex_item_sideways_when_its_scroller_grows() {
    let run = fixture(RESIZED, GROW, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.expectations), (1, 1));
    let html = run.html.unwrap();
    assert!(html.contains("<em ") && html.contains("independent</em>"));
    assert!(html.contains("visibility:hidden;") && html.contains("height=\"900px\""));
    admit(&RESIZED.replace("label", &"long label ".repeat(20)), GROW);
    let narrower = RESIZED.replace("320px", "280px");
    assert!(matches!(fixture(&narrower, GROW, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-offset-x" && d.got == "80"));
}

#[test]
fn a_height_write_inside_the_scrollport_can_change_the_auto_margins() {
    let page = RESIZED
        .replace("width:120px;", "")
        .replace("id=\"inner\"", "id=\"inner\" style=\"aspect-ratio:1\"")
        .replace("=\"100\"", "=\"115\"");
    admit(&page, &GROW.replace("900px", "90px"));
    assert!(
        matches!(fixture(&page, &GROW.replace("900px", "50px"), HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-offset-x" && d.got == "135")
    );
}

#[test]
fn an_emphasized_label_requires_an_independent_offset_after_the_edit() {
    for page in [
        RESIZED.replace("offset-x", "offset-y"),
        RESIZED.replace("<em>", "<em style='display:block'>"),
        RESIZED.replace(
            "<div id=\"inner\"></div>",
            "<em id=\"inner\" style='display:block'></em>",
        ),
        format!(
            "{}</em>",
            RESIZED
                .strip_suffix("</div>")
                .unwrap()
                .replace("<div id=\"t\"", "<em id=\"t\"")
        ),
        RESIZED.replace("<p>", "<p style='float:left'>"),
        RESIZED.replace("display:flex", "display:inline-flex"),
        RESIZED.replace("display:flex", "display:flex;position:sticky"),
        RESIZED.replace("overflow-y:auto", "overflow-y:visible"),
        RESIZED
            .replace("</style>", "body {width:max-content}</style>")
            .replace("display:flex;width:320px", "display:flex")
            .replace(
                "independent",
                "independent text used to determine the containing width",
            )
            .replace("=\"100\"", "=\"0\""),
        RESIZED.replace("margin:0;padding:0", "width:max-content"),
        RESIZED.replace("id=\"log\"></div>", "id=\"log\"><div></div></div>"),
    ] {
        refuse(&page, GROW, "element em");
    }
    refuse(
        RESIZED,
        &GROW.replace("style.height", "style.width"),
        "element em",
    );
    refuse(
        r#"<div id="t" data-expected-height="12"><em>text</em></div>"#,
        CHECK,
        "element em",
    );
}
