use super::*;
use crate::seeds::HARNESS;

pub(crate) const CASES: &str = r#"<style>
    .sample { display:inline-flex; vertical-align:top; width:32px; height:32px }
    .tall { flex-direction:column }
    .unit { min-width:0; min-height:0 }
    .wide .fill { height:stretch }
    .tall .fill { width:stretch }
    .wide canvas { display:block; height:100% }
    .tall canvas { display:block; width:100% }
</style><div id="cases"></div><div id="log"></div>"#;

pub(crate) const CLONES: &str = r#"let image = document.createElement("canvas");
image.width = image.height = "8";
let tile = document.createElement("div");
tile.appendChild(image);
tile.dataset.expectedWidth = tile.dataset.expectedHeight = "32";
let box = document.createElement("div");
box.appendChild(tile);
let root = document.getElementById("cases");
for (let axis of ["wide", "tall"]) {
    box.className = "sample " + axis;
    for (let fill of [false, true]) {
        tile.className = "unit" + (fill ? " fill" : "");
        for (let size of ["auto", "content", "min-content", "fit-content", "max-content"]) {
            tile.style.flexBasis = size;
            root.appendChild(box.cloneNode(true));
        }
    }
}
checkLayout(".sample");"#;

fn script(code: &str) -> String {
    format!("<script>{code}</script>")
}

#[test]
fn each_deep_clone_keeps_the_basis_and_classes_it_had_when_appended() {
    let run = fixture(CASES, &script(CLONES), HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.harness_tests, run.reading.calls), (20, 1));
    assert_eq!((run.reading.elements, run.reading.expectations), (20, 40));
    let html = run.html.unwrap();
    assert!(html.contains(CLONES));
    assert!(html.contains(r#"<div id="log""#));
    assert!(!html.contains("<canvas"));
    assert_eq!(html.matches("flex-basis:content!important;").count(), 4);
    assert_eq!(html.matches("flex-direction:column!important;").count(), 10);
    for edge in ["width", "height"] {
        assert_eq!(
            html.matches(&format!("{edge}:stretch!important;")).count(),
            5
        );
    }
    let wrong = CLONES.replace("\"32\"", "\"31\"");
    assert!(matches!(fixture(CASES, &script(&wrong), HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "32"));
}

#[test]
fn the_final_check_requires_an_isolated_wrapper_and_a_complete_deep_clone() {
    for change in [
        CLONES.replace("image.height", "image.width"),
        CLONES.replace("\"8\"", "\"8px\""),
        CLONES.replace("\"8\"", "\"0\""),
        CLONES.replace("tile.dataset.expectedWidth", "box.dataset.expectedWidth"),
        CLONES.replace("tile.appendChild(image)", "image.appendChild(tile)"),
        CLONES.replace("let box", "let image"),
        CLONES.replace("let root", "let document"),
        CLONES.replace("root", "Reflect"),
        CLONES.replace("let fill", "let axis"),
        CLONES.replace("false, true", "false, 'true'"),
        CLONES.replace(" fill\"", " bad class\""),
        CLONES.replace("flexBasis = size", "flexBasis = axis"),
        CLONES.replace("flexBasis", "height"),
        CLONES.replace("\"content\"", "\"inherit\""),
        CLONES.replace("\"content\"", "\"content;display:none\""),
        CLONES.replace("box.cloneNode(true)", "box.cloneNode()"),
        CLONES.replace("box.cloneNode(true)", "tile.cloneNode(true)"),
        CLONES.replace("root.appendChild", "tile.offsetWidth; root.appendChild"),
        CLONES.replace(".sample", ".unit"),
        format!("{CLONES} checkLayout('.sample');"),
    ] {
        refuse(CASES, &script(&change), "script");
    }
    for page in [
        CASES.replace("id=\"cases\"", "id=\"other\""),
        CASES.replace(r#"id="cases"></div>"#, r#"id="cases">text</div>"#),
        CASES.replace("<div id=\"log\"", "<div id=\"cases\""),
        CASES.replace("<div id=\"log\"", "<div class=\"sample\""),
        CASES.replace(".unit {", "#log {"),
        CASES.replace(".unit {", ".unit[style] {"),
        CASES.replace(".unit {", ".unit::before {"),
    ] {
        refuse(&page, &script(CLONES), "script");
    }
    refuse(CASES, &format!("{}<div></div>", script(CLONES)), "script");
}

#[test]
fn bound_the_number_of_clones_before_appending_the_first_one() {
    let copies = |n| {
        script(
            &CLONES
                .replace("\"wide\", \"tall\"", &vec!["'wide'"; n].join(","))
                .replace(
                    "\"auto\", \"content\", \"min-content\", \"fit-content\", \"max-content\"",
                    "'content'",
                ),
        )
    };
    let run = fixture(CASES, &copies(128), HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(
        (run.reading.harness_tests, run.reading.expectations),
        (256, 512)
    );
    refuse(CASES, &copies(129), "script");
}

pub(crate) const MINIMUMS: &str = r#"<style>
        div {display:inline-block;line-height:0}
        .row {display:flex;flex-wrap:wrap;width:6px;min-width:fit-content}
        .row > div {width:24px;height:10px}
        </style><body onload="checkLayout('body > div')">
        <div id="log"></div>
        <div class="row" data-expected-width="48"><div></div><div></div></div>
        <div style="width:32px">
            <div class="row" data-expected-width="32"><div></div><div></div></div>
        </div>
        <div style="width:12px">
            <div class="row" data-expected-width="24"><div></div><div></div></div>
        </div>"#;

#[test]
fn wrapping_flex_minimums_take_the_offer_from_each_inline_block() {
    let page = MINIMUMS;
    let run = fixture(page, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(
        (run.reading.harness_tests, run.reading.expectations),
        (4, 3)
    );
    let no_log = page.replace(r#"<div id="log"></div>"#, "");
    admit(&no_log, "");
    refuse(&no_log.replacen("class=", "id=log class=", 1), "", "font");
    refuse(&no_log.replacen("style=", "id=log style=", 1), "", "font");
    let wider = page.replace("width:32px", "width:40px");
    assert!(matches!(
        fixture(&wider, "", HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "40"
    ));
    for change in [
        page.replace("id=\"log\"", "id=\"log\" data-expected-width=\"0\""),
        page.replace("width:32px", "width:32px;position:relative"),
        page.replace("data-expected-width=\"32\"", "data-offset-x=\"8\""),
    ] {
        refuse(&change, "", "font");
    }
    for change in [
        page.replace("data-expected-width=\"32\"", ""),
        page.replace("id=\"log\"", "id=\"other\""),
        page.replace("width:32px", "width:32px;float:left"),
    ] {
        refuse(&change, "", "unchecked target");
    }
}

#[test]
fn the_progress_log_must_not_size_the_flex_containing_block() {
    let page = r#"<style>
        #log {display:inline-block;line-height:0}
        .row {display:flex;flex-wrap:wrap;min-width:fit-content}
        .row > div {width:24px;height:10px}
        </style><body onload="checkLayout('body > div')">
        <div id="log"></div>
        <div class="row" data-expected-width="48"><div></div><div></div></div>"#;
    let full = page.replace("48", "784");
    admit(&full, "");
    let measured = full.replace("id=\"log\"", "id=\"log\" data-expected-width=\"0\"");
    let replaced = full.replace(
        r#"id="log"></div>"#,
        r#"id="log"><div data-expected-width="1"></div></div>"#,
    );
    admit(&measured.replace("log", "messages"), "");
    admit(&replaced.replace("body > div", ".row"), "");
    for change in [measured, replaced] {
        refuse(&change, "", "harness log");
    }
    refuse(
        r#"<div id="log" style="display:inline-block" data-expected-width="0"></div>
           <div id="t" style="display:flex" data-expected-width="784"></div>"#,
        "<script>document.getElementById('t').style.width='784px';checkLayout('body > div')</script>",
        "harness log",
    );
    for change in [
        full.replace("line-height:0", "line-height:normal"),
        full.replace("line-height:0", "line-height:0;width:60px"),
        full.replace("id=\"log\"", "id=\"other\""),
        full.replace("data-expected-width=\"784\"", ""),
        full.replace("body > div", "#log"),
        full.replace("body > div", "#log', false);checkLayout('.row"),
    ] {
        refuse(&change, "", "unchecked target");
    }
    for ancestor in ["html", "body"] {
        for width in ["min-content", "max-content", "fit-content"] {
            let rule = format!("{ancestor} {{width:{width}}}</style>");
            refuse(&page.replace("</style>", &rule), "", "unchecked target");
        }
    }
}

#[test]
fn an_inline_log_can_wrap_its_neighbors_without_changing_their_widths() {
    let page = r#"<style>div {display:inline-block;line-height:0}</style>
        <body style="width:320px" onload="checkLayout('[data-expected-width]')">
        <div id="log"></div><div data-expected-width="0"></div><div
             style="width:50%" data-expected-width="160"></div>
        <div style="display:flex" data-expected-width="320"></div>"#;
    admit(page, "");
    let wider = page.replace("width:50%", "width:75%");
    assert!(matches!(
        fixture(&wider, "", HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "240"
    ));
    let offset = page.replace(r#"data-expected-width="160""#, r#"data-offset-y="8""#);
    refuse(
        &offset.replace("[data-expected-width]", "[data-offset-y]"),
        "",
        "harness log",
    );
}

#[test]
fn progress_text_can_size_a_checked_ancestor_and_move_a_later_box() {
    let log = r#"<div id="log"></div>"#;
    for (style, axis, content) in [
        ("display:inline-flex", "width", log.to_owned()),
        (
            "display:flex;flex-direction:column;width:100px",
            "height",
            format!("<div>{log}</div>"),
        ),
    ] {
        let page =
            format!(r#"<div id="t" style="{style}" data-expected-{axis}="0">{content}</div>"#);
        refuse(&page, CHECK, "harness log");
        admit(&page.replace("id=\"log\"", "id=\"messages\""), CHECK);
        admit(
            &page.replace("id=\"log\"", "id=log style=\"display:none\""),
            CHECK,
        );
    }
    let target = r#"<div id="t" style="display:flex;height:20px" data-offset-y="8"></div>"#;
    refuse(&format!("{log}{target}"), CHECK, "harness log");
    refuse(&format!("{log}<div>{target}</div>"), CHECK, "harness log");
    let total = target.replace("offset-y", "total-y");
    refuse(&format!("{log}{total}"), CHECK, "harness log");
    admit(&format!("{target}{log}"), CHECK);
    let local = target.replace("offset-y=\"8\"", "offset-y=\"0\"");
    admit(
        &format!(r#"{log}<div style="position:relative">{local}</div>"#),
        CHECK,
    );
    let fixed = target.replace("display:flex", "display:flex;position:fixed");
    refuse(
        &format!(r#"{log}<div style="position:relative">{fixed}</div>"#),
        CHECK,
        "harness log",
    );
}

#[test]
fn progress_text_can_break_a_sticky_offset_or_a_collapsed_margin() {
    let sticky = r#"<style>body{margin:0}</style><div id="log"></div>
        <div style="position:relative;height:100px">
            <div id="t" style="position:sticky;top:50px;height:20px" data-offset-y="50"></div>
        </div>"#;
    let before = r#"<style>body{margin:0}</style><div id="t" style="height:0" data-offset-y="50"></div>
        <div id="log" style="margin-bottom:50px"></div>"#;
    let earlier = r#"<style>body{margin:0}</style>
        <div id="t" style="position:sticky;top:50px;height:20px" data-offset-y="0"></div>
        <div id="log"></div>"#;
    for page in [sticky, before, earlier] {
        admit(&page.replace("log", "messages"), CHECK);
        refuse(page, CHECK, "harness log");
        let total = page.replace("offset-y", "total-y");
        refuse(&total, CHECK, "harness log");
    }
    let later = before.replace(r#"id="log" style="#, r#"id="log"></div><div style="#);
    admit(&later.replace("log", "messages"), CHECK);
    refuse(&later, CHECK, "harness log");
}

#[test]
fn replacing_a_hidden_log_can_remove_styles_from_the_document() {
    for sheet in [
        r#"<style id="log">#t{width:100px}</style>"#,
        r#"<div id="log" style="display:none"><style>#t{width:100px}</style></div>"#,
    ] {
        let page = format!(r#"{sheet}<div id="t" data-expected-width="100"></div>"#);
        admit(&page.replace("log", "messages"), CHECK);
        refuse(&page, CHECK, "harness log");
    }
}

#[test]
fn later_checks_include_the_visible_progress_line_in_the_viewport() {
    let page = r#"<style>body{margin:0}</style><div id="log"></div>
        <div id="t" style="width:100px;height:582px" data-expected-width="100"></div>"#;
    let twice = "<script>checkLayout('#t',false);checkLayout('#t')</script>";
    admit(page, twice);
    let tall = page.replace("582px", "583px");
    admit(&tall, CHECK);
    refuse(&tall, twice, "scrollbar geometry");
    admit(
        &tall.replace("id=\"log\"", "id=log style=\"display:none\""),
        twice,
    );
    for style in ["#log{font-size:80px}", "body{width:140px}"] {
        let restyled = page.replace("</style>", &format!("{style}</style>"));
        refuse(&restyled, twice, "harness log");
    }
    let edit = |height| {
        format!(
            "<script>checkLayout('#t',false);document.getElementById('t').style.height='{height}px';checkLayout('#t');</script>"
        )
    };
    admit(&tall, &edit(582));
    refuse(page, &edit(583), "scrollbar geometry");
}

#[test]
fn the_progress_line_separates_adjoining_margins_on_later_checks() {
    let page = r#"<body style="margin:0">
        <div style="height:1px;margin-bottom:36px"></div>
        <div id="log"></div>
        <div><div id="t" style="height:536px;width:120px;margin-top:36px"
                  data-expected-width="120"></div></div>"#;
    let twice = "<script>checkLayout('#t',false);checkLayout('#t')</script>";
    admit(page, CHECK);
    refuse(page, twice, "scrollbar geometry");
    admit(&page.replace("536px", "509px"), twice);
}

#[test]
fn progress_text_can_resize_or_move_siblings_in_either_order() {
    let log = r#"<div id="log"></div>"#;
    let stretched = r#"<div id="t" style="width:50px" data-expected-height="0"></div>"#;
    let growing = r#"<div id="t" style="flex:1" data-expected-width="400"></div>"#;
    let earlier = r#"<div id="t" style="height:20px;width:20px" data-offset-y="8"></div>"#;
    let absolute = r#"<div id="t" style="position:absolute;top:0;height:100%;width:20px"
                           data-expected-height="0"></div>"#;
    for page in [
        format!(r#"<div style="display:flex">{log}{stretched}</div>"#),
        format!(r#"<div style="display:grid;grid-auto-flow:column">{stretched}{log}</div>"#),
        format!(r#"<div style="display:flex;width:400px">{log}{growing}</div>"#),
        format!(r#"<div style="display:flex;flex-direction:column-reverse">{earlier}{log}</div>"#),
        format!(r#"<div style="position:relative">{absolute}{log}</div>"#),
        format!("<style>body {{position:relative}}</style>{absolute}{log}"),
        format!(
            r#"<div style="float:left;width:90px;height:10px"></div>{log}
                   <div id="t" style="display:flex" data-expected-width="694"></div>"#
        ),
        r#"<style>body {text-align:center}</style>
           <div id="t" style="display:inline-block;width:20px;height:20px"
                data-offset-x="390"></div><div id="log" style="display:inline-block"></div>"#
            .into(),
    ] {
        admit(&page.replace("id=\"log\"", "id=\"messages\""), CHECK);
        refuse(&page, CHECK, "harness log");
    }
    admit(
        &format!(
            r#"<div style="display:flex"><div id="log" style="display:none"></div>{stretched}</div>"#
        ),
        CHECK,
    );
}

#[test]
fn a_block_log_preserves_horizontal_offsets_only_in_independent_flow() {
    let row = r#"<div id="log"></div><div id="t" style="display:flex;width:60px" data-offset-x="8"></div>"#;
    admit(row, CHECK);
    refuse(
        &format!(r#"<div style="display:flex">{row}</div>"#),
        CHECK,
        "harness log",
    );
    let centered = row.replace("offset-x=\"8\"", "offset-x=\"370\"");
    refuse(
        &format!("<style>body {{margin:0 auto;width:max-content}}</style>{centered}"),
        CHECK,
        "harness log",
    );
    let beside = row.replace("offset-x=\"8\"", "offset-x=\"98\"");
    refuse(
        &format!(r#"<div style="float:left;width:90px;height:10px"></div>{beside}"#),
        CHECK,
        "harness log",
    );
}

#[test]
fn progress_text_changes_block_alignment_and_replaces_floats() {
    let log = r#"<div id="log"></div>"#;
    for (box_name, alignment, y) in [("body", "center", 98), ("html", "end", 172)] {
        let page = format!(
            r#"<style>{box_name} {{height:200px;align-content:{alignment}}}</style>
               <div id="t" style="width:50px;height:20px" data-offset-y="{y}"></div>{log}"#
        );
        admit(&page.replace("id=\"log\"", "id=\"messages\""), CHECK);
        refuse(&page, CHECK, "harness log");
    }
    let page = r#"<div id="log"><div style="float:left;width:90px;height:100px"></div></div>
                  <div id="t" style="display:flex" data-expected-width="694"></div>"#;
    admit(&page.replace("id=\"log\"", "id=\"messages\""), CHECK);
    refuse(page, CHECK, "harness log");
}

#[test]
fn a_space_can_wrap_a_flex_wrapper_past_the_viewport() {
    let page = r#"<style>
        div {display:inline-block;line-height:0}
        .row {display:flex;height:300px}
        </style><body onload="checkLayout('body > div')">
        <div id="log"></div>
        <div class="row" style="height:1px" data-expected-width="784"></div>
        <div style="width:390px"><div class="row" data-expected-width="390"></div></div>
        <div style="width:390px"><div class="row" data-expected-width="390"></div></div>"#;
    admit(page, "");
    let wrapped = page.replacen("390", "391", 2);
    refuse(&wrapped, "", "scrollbar geometry");
    admit(
        &wrapped.replace("</div>\n        <div style", "</div><div style"),
        "",
    );
}
