use super::{admit, fixture, refuse, Outcome, AHEM, CHECK, READY};
use crate::seeds::HARNESS;

fn nested_grid(item: &str, width: u16) -> String {
    format!(
        r#"<style>.item {{min-inline-size:0;padding-inline:20px 10px}}</style>
        <div style="display:grid"><div style="inline-size:{width}px">
        <div id="t" style="display:grid;grid-template-columns:auto;align-items:baseline"
            data-expected-width="{width}">{item}</div></div></div>"#
    )
}

#[test]
fn a_baseline_aligned_label_fills_the_nested_auto_track() {
    let item = r#"<div class="item" data-expected-width="130">Label</div>"#;
    let page = nested_grid(item, 130);
    admit(&page, CHECK);
    let wider = nested_grid(item, 165);
    assert!(matches!(fixture(&wider, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "165"));
}

#[test]
fn a_baseline_aligned_field_can_shrink_to_its_padding_and_borders() {
    for (width, expected) in [(17, 34), (34, 34), (95, 95), (240, 240)] {
        let item = format!(r#"<input class="item" data-expected-width="{expected}">"#);
        admit(&nested_grid(&item, width), CHECK);
    }
}

#[test]
fn an_automatic_grid_minimum_keeps_the_native_column_count() {
    for (columns, expected) in [(1, 95), (9, 102), (20, 179)] {
        let item =
            format!(r#"<input class="item" size="{columns}" data-expected-width="{expected}">"#);
        let page = nested_grid(&item, 95).replace("min-inline-size:0", "min-inline-size:auto");
        admit(&page, CHECK);
        admit(&page.replace("min-inline-size:auto;", ""), CHECK);
    }
}

#[test]
fn a_nested_grid_width_needs_one_item_and_a_definite_wrapper() {
    for (item, reason) in [
        (
            r#"<div class="item" data-expected-width="130">Label</div>"#,
            "font",
        ),
        (
            r#"<input class="item" data-expected-width="130">"#,
            "form control",
        ),
    ] {
        let page = nested_grid(item, 130);
        for invalid in [
            page.replace(item, &format!("{item}<div></div>")),
            page.replace("inline-size:130px", "inline-size:100%"),
            page.replace("columns:auto", "columns:min-content"),
            page.replace("20px 10px", "20% 10px"),
            page.replace("data-expected-width", "data-expected-height"),
            page.replace("data-expected-width", "data-offset-x"),
        ] {
            refuse(&invalid, CHECK, reason);
        }
        refuse(
            &page,
            "<script>t.style.width='70px';checkLayout('#t')</script>",
            reason,
        );
    }
    let label = nested_grid(r#"<div class="item">WWWWW</div>"#, 110);
    admit(&label, CHECK);
    refuse(&label.replace("WWWWW", "WWWWWW"), CHECK, "font");
}

pub(crate) const AREA: &str = r#"<div style="display:inline-grid;position:relative;
        grid-template:26px 42px / 60px 32px;column-gap:8px">
    <div style="grid-area:2/2/3/3">
        <div id="t" style="position:absolute;top:0;left:0;grid-area:1/1/1/1;padding:50%"
            data-expected-padding-left="30" data-expected-padding-top="30"
            data-offset-x="0" data-offset-y="0"></div>
    </div>
</div>"#;

#[test]
fn a_positioned_descendants_padding_uses_its_own_grid_area() {
    admit(AREA, CHECK);
    let moved = AREA
        .replace("1/1/1/1", "1/2/2/3")
        .replace("\"30\"", "\"16\"")
        .replace("offset-x=\"0\"", "offset-x=\"68\"");
    admit(&moved, CHECK);
    let named = moved
        .replace(
            "grid-template:26px 42px / 60px 32px",
            "grid-template-rows:26px 42px;grid-template-columns:60px [middle] 32px [end]",
        )
        .replace("1/2/2/3", "1/middle/2/end");
    admit(&named, CHECK);
    let wider = AREA.replace("60px", "68px");
    assert!(matches!(fixture(&wider, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-padding-top" && d.got == "34"));
}

#[test]
fn missing_line_names_count_every_automatic_track_before_clipping() {
    let page = r#"<div id="t" style="display:grid;position:relative;width:134px;
        padding:0 11px 0 7px;grid-template-columns:repeat(auto-fill,20px);column-gap:6px">
        <div style="grid-column:1">
            <div style="position:absolute;left:0;width:100%;grid-column:missing / auto"
                data-offset-x="0" data-expected-width="152"></div>
        </div>
        <div style="position:absolute;left:0;width:100%;grid-column:1 / span missing"
            data-offset-x="7" data-expected-width="145"></div>
        <div style="position:absolute;left:0;width:100%;grid-column:auto / -1 missing"
            data-offset-x="0" data-expected-width="152"></div>
    </div>"#;
    admit(page, CHECK);
    admit(&page.replace("auto-fill", "auto-fit"), CHECK);
}

#[test]
fn a_missing_name_can_use_a_line_created_by_an_in_flow_item() {
    let page = r#"<div id="t" style="display:grid;position:relative;width:100px;
        grid-template-columns:repeat(auto-fill,20px);grid-auto-columns:17px">
        <div style="grid-column:6"></div>
        <div style="position:absolute;left:0;width:100%;grid-column:auto / missing"
            data-expected-width="117"></div>
    </div>"#;
    admit(page, CHECK);
    let shorter = page.replace("grid-column:6", "grid-column:5");
    assert!(matches!(fixture(&shorter, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "100"));

    let percentage = page.replace("100px", "50%");
    admit(
        &percentage
            .replace("auto / missing", "1 / 3")
            .replace("117", "40"),
        CHECK,
    );
    refuse(
        &percentage
            .replace("auto / missing", "1 / span missing")
            .replace("117", "392"),
        CHECK,
        "grid repeat constraint",
    );
}

#[test]
fn a_fixed_box_ignores_grid_names_when_layout_determines_the_repeat_count() {
    let page = r#"<div id="t" style="display:grid;position:relative;width:50%;
        grid-template-columns:repeat(auto-fill,20px)">
        <div style="position:fixed;left:0;top:0;width:10%;height:10px;grid-column:missing"
            data-expected-width="80" data-offset-x="0" data-offset-y="0"></div>
    </div>"#;
    admit(page, CHECK);
    refuse(
        &page.replace("position:fixed", "position:absolute"),
        CHECK,
        "grid repeat constraint",
    );
}

#[test]
fn a_percentage_padding_check_needs_a_positioned_grid_and_whole_pixels() {
    for page in [
        AREA.replace("position:relative;", ""),
        AREA.replace("grid-area:2", "position:relative;grid-area:2"),
        AREA.replace("position:absolute", "position:fixed"),
        AREA.replace("60px", "61px"),
        AREA.replace("position:absolute", "display:none;position:absolute"),
    ] {
        refuse(&page, CHECK, "padding serialization");
    }
    let margin = AREA.replace("padding", "margin");
    refuse(&margin, CHECK, "margin serialization");
}

#[test]
fn a_redundant_final_div_end_tag_must_preserve_the_document() {
    let page = r#"<body onload="checkLayout('#t')"><div id="t" data-expected-height="0"></div>"#;
    admit(&format!("{page}\n</div>\n"), "");
    for suffix in ["</div></div>", "</div><p>text</p>", "</span>"] {
        refuse(&format!("{page}{suffix}"), "", "HTML parse error");
    }
}

pub(crate) const LINES: &str = r#"<div id="t" style="display:grid;position:relative;
    grid-template-columns:80px;font:20px/1 Ahem;max-height:52px" data-expected-height="52">
    <div data-expected-height="60">X<br>Y<br>Z<div style="position:absolute;
        width:8px;height:9px;bottom:0" data-offset-y="43"></div></div>
</div>"#;

#[test]
fn the_grid_clamps_its_height_after_measuring_lines_before_an_absolute_box() {
    let page = format!("{AHEM}{LINES}");
    admit(&page, READY);
    let shorter = page.replace("Y<br>", "");
    assert!(matches!(fixture(&shorter, READY, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "40"));
    let inset = page.replace("bottom:0", "bottom:7px");
    assert!(matches!(fixture(&inset, READY, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-offset-y" && d.got == "36"));
    refuse(&page, CHECK, "font");
    refuse(
        &page.replace("bottom:0", "bottom:auto"),
        READY,
        "br context",
    );
    refuse(&page.replace("Z<div", "<div"), READY, "br context");
    refuse(&page.replace("Z<div", "Z<br><div"), READY, "br context");
    for changed in ["<br><br>", "<br style='clear:both'>", "<div></div>"] {
        refuse(&page.replacen("<br>", changed, 1), READY, "br context");
    }
}

#[test]
fn a_paragraph_can_move_the_grid_and_its_absolute_descendant_together() {
    let page = format!(r#"{AHEM}<div id="log"></div><p>Label above the grid</p>{LINES}"#);
    admit(&page, READY);
    let padded = page
        .replace(
            "max-height:52px",
            "box-sizing:border-box;padding:10px;max-height:72px",
        )
        .replace("\"52\"", "\"72\"")
        .replace("\"43\"", "\"63\"");
    admit(&padded, READY);
    let taller = page
        .replace("max-height:52px", "min-height:86px;grid-template-rows:60px")
        .replace("\"52\"", "\"86\"")
        .replace("\"43\"", "\"77\"");
    admit(&taller, READY);
    refuse(&page.replace("position:relative;", ""), READY, "font");
    refuse(
        &page.replace("position:absolute", "position:fixed"),
        READY,
        "font",
    );
    refuse(
        &page.replace("id=\"t\"", "id=\"t\" data-offset-y=\"0\""),
        READY,
        "font",
    );
    refuse(
        &page.replace("id=\"log\"", "id=\"log\" style=\"float:left\""),
        READY,
        "font",
    );
    refuse(
        &page.replace("id=\"log\"", "id=\"log\" data-expected-height=\"0\""),
        READY,
        "font",
    );
}

pub(crate) const ALIGNED: &str = r#"<div id="t" style="display:inline-grid;position:relative;
    grid-template:60px / 50px 80px;column-gap:10px;font:10px/1 Ahem">
    <div style="position:absolute;grid-column:2/3;grid-row:1/2;align-self:end;
        justify-self:center;margin:2px;border:1px solid;padding:3px"
        data-offset-x="86" data-offset-y="30" data-expected-width="28" data-expected-height="28">XX<br>Y</div>
</div>
<div style="direction:rtl"><div>Text after the grid</div></div>
<br>
<div id="next" style="writing-mode:vertical-lr">
    <div style="width:36px" data-expected-width="36">Other<br>lines</div>
</div>"#;

#[test]
fn a_later_block_cannot_change_alignment_inside_a_positioned_grid() {
    let page = format!("{AHEM}{ALIGNED}");
    let run = fixture(&page, READY, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), (1, 4));
    assert!(run.html.unwrap().contains("Other<br"));
    for (axis, x, y) in [
        ("direction:rtl", 26, 30),
        ("writing-mode:vertical-rl", 2, 86),
        ("writing-mode:vertical-lr", 30, 86),
    ] {
        let oriented = page
            .replace("inline-grid;", &format!("inline-grid;{axis};"))
            .replace("x=\"86\"", &format!("x=\"{x}\""))
            .replace("y=\"30\"", &format!("y=\"{y}\""));
        admit(&oriented, READY);
    }
    let end = page.replace("justify-self:center", "justify-self:end");
    assert!(matches!(fixture(&end, READY, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-offset-x" && d.got == "110"));
    refuse(&page, &READY.replace("#t", "#t, #next"), "font");
    refuse(&page.replace("direction:rtl", "float:left"), READY, "font");
    refuse(
        &page.replace("position:relative", "position:static"),
        READY,
        "font",
    );
    refuse(
        &page.replace("id=\"t\"", "id=\"t\" data-offset-y=\"0\""),
        READY,
        "font",
    );
    refuse(&page, CHECK, "font");
}

#[test]
fn a_second_grid_check_can_observe_styles_on_the_new_harness_log() {
    let load = r#"<body onload="document.fonts.ready.then(() => {
        checkLayout('#t > div', false);
        checkLayout('#t');
    })">"#;
    for grid in [format!("<p>Caption</p>{LINES}"), ALIGNED.to_owned()] {
        let page = format!("{AHEM}{load}{grid}");
        admit(&page, "");
        let styled = format!("<style>#log{{height:80px}}</style>{page}");
        refuse(&styled, "", "font");
    }
}

#[test]
fn unmeasured_following_text_requires_fixed_grid_tracks_on_both_axes() {
    let page = format!(
        r#"{AHEM}<div id="t" style="display:inline-grid;position:relative;font:10px/1 Ahem;
            grid-template-columns:20px;grid-template-rows:20px">
            <div style="position:absolute" data-expected-width="10">X</div>
        </div><div>Label</div>"#
    );
    for axis in ["columns", "rows"] {
        let prefix = format!("grid-template-{axis}:20px");
        let tracks = |list: &str| page.replace(&prefix, &format!("{prefix} {list}"));
        admit(&tracks("repeat(2, 20px)"), READY);
        refuse(
            &tracks("repeat(auto-fill, minmax(20px, 1fr))"),
            READY,
            "font",
        );
        refuse(&tracks("repeat(auto-fit, 25%)"), READY, "font");
    }
}

#[test]
fn later_text_must_preserve_scrollport_and_viewport_checks() {
    let page = format!("{AHEM}{ALIGNED}");
    let scroll = page.replace("direction:rtl", "overflow:auto;width:10px;height:10px");
    refuse(&scroll, READY, "font");
    let measured = |word: &str| {
        format!(
            r#"{AHEM}<div id="t" style="display:inline-grid;position:relative;
            grid-template:40px / 80px;font:20px/1 Ahem">
            <div style="position:absolute" data-expected-width="20">X</div>
        </div><div>Label</div><div style="width:10px;font:20px/1 Ahem">{word}</div>"#
        )
    };
    admit(&measured("AAAA"), READY);
    refuse(&measured(&"A".repeat(60)), READY, "scrollbar geometry");
}

pub(crate) const EMPTY: &str = r#"<link rel="stylesheet" href="/fonts/ahem.css">
<style>.grid { display:grid; position:relative; width:min-content; grid-auto-rows:75px }</style>
<script>
function cycle() {
    var item = document.createElement("div");
    item.style.width = "60px";
    item.style.height = "28px";
    item.style.backgroundColor = "blue";
    var host = document.getElementById("target");
    host.appendChild(item);
    host.removeChild(item);
}
setup({explicit_done:true});
function measure() {
    cycle();
    checkLayout(".grid");
}
</script>
<body onload="document.fonts.ready.then(() => { measure(); })">
<div class="grid" data-expected-width="0" data-expected-height="0">
    <div style="position:absolute;font:12px/1 Ahem" data-expected-width="36" data-expected-height="12">XYZ</div>
</div>
<div class="grid" id="target" data-expected-width="0" data-expected-height="0"></div>"#;

#[test]
fn neither_an_absolute_child_nor_a_removed_item_creates_an_implicit_track() {
    let run = fixture(EMPTY, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.harness_tests), (1, 2));
    assert_eq!((run.reading.elements, run.reading.expectations), (3, 6));
    assert!(run.html.unwrap().contains("host.removeChild(item);"));
    let in_flow = EMPTY.replace("position:absolute;", "");
    assert!(matches!(fixture(&in_flow, "", HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "36"));
    let explicit = EMPTY.replace(
        "id=\"target\"",
        "id=\"target\" style=\"grid-template-rows:42px\"",
    );
    assert!(matches!(fixture(&explicit, "", HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "42"));
}

#[test]
fn a_temporary_item_must_leave_the_checked_grid_empty_before_the_first_read() {
    let plain = EMPTY.replace("item.style.backgroundColor = \"blue\";", "");
    admit(&plain, "");
    refuse(&plain.replace("var host", "varhost"), "", "script");
    refuse(
        &EMPTY.replace("display:grid", "display:block"),
        "",
        "script",
    );
    refuse(
        &EMPTY.replace("id=\"target\"", "id=\"target\" style=\"display:none\""),
        "",
        "script",
    );
    refuse(
        &format!("<script>setup({{explicit_done:true}});</script>{EMPTY}"),
        "",
        "script order",
    );
    for (from, to) in [
        ("host.removeChild(item);", ""),
        ("host.removeChild", "item.removeChild"),
        ("removeChild(item)", "removeChild(host)"),
        ("host.removeChild", "host.offsetTop; host.removeChild"),
        ("cycle();", "cycle(); cycle();"),
        ("item.style.width", "host.style.width"),
        ("60px", "70%"),
        ("createElement(\"div\")", "createElement(\"img\")"),
        ("var item", "var document"),
        ("var host", "var item"),
        ("cycle", "getComputedStyle"),
        ("id=\"target\"", "id=\"other\""),
        ("<body ", "<body id=\"target\" "),
        ("checkLayout(\".grid\")", "checkLayout(\".absent\")"),
        ("explicit_done:true", "explicit_done:false"),
        ("</script>", "done();</script>"),
    ] {
        refuse(&EMPTY.replace(from, to), "", "script");
    }
}

#[test]
fn a_grid_edit_binds_the_new_child_and_the_checked_parent_before_layout() {
    use crate::{mutations::ScriptAction, seeds::fixture_files, Document};

    let renamed = EMPTY
        .replace("item", "probe")
        .replace("cycle", "prepare")
        .replace("host", "group")
        .replace("target", "empty")
        .replace("60px", "23.5px");
    let source = format!("<!doctype html>{HARNESS}{renamed}");
    let html = scraper::Html::parse_document(&source);
    let doc = Document::parse(&html, &source, "seed.html", &fixture_files()).unwrap();
    let [ScriptAction::TemporaryGridItem { grid, size }, ScriptAction::Check {
        selectors,
        done: true,
    }] = doc.actions.as_slice()
    else {
        panic!("the temporary item must precede the sole check")
    };
    assert_eq!(*size, [23.5, 28.]);
    assert_eq!(doc.unique_id("empty"), Some(*grid));
    assert!(doc.select_indices(selectors).contains(grid));
    admit(&renamed, "");
}

const RESIZE: &str = r#"<script>
    document.body.offsetTop;
    document.getElementById("t").style.height = "240px";
    checkLayout('#t');
</script>"#;

fn resized_grid(style: &str) -> String {
    format!(
        r#"<style>#t {{ {style} }}</style>
        <div id="t" data-expected-height="240">
            <div style="display:grid;position:relative;writing-mode:horizontal-tb;
                width:200px;grid-template-columns:calc(50% + 10px) 50px">
                <div style="position:absolute;left:0;top:0;grid-column:1/2;padding-left:50%"
                    data-expected-padding-left="55"></div>
            </div>
        </div>"#
    )
}

#[test]
fn a_resize_cannot_shift_the_calculation_used_by_an_absolute_grid_area() {
    let calc = "block-size:calc(10% + 40px)";
    admit(&resized_grid(&format!("{calc};height:90px")), RESIZE);
    refuse(
        &resized_grid(&format!("height:90px;{calc}")),
        RESIZE,
        "script dynamic calc",
    );
    refuse(
        &resized_grid("height:calc(10% + 40px)"),
        &RESIZE.replace("style.height", "style.blockSize"),
        "script dynamic calc",
    );
}

#[test]
fn a_resize_checks_priority_on_the_edited_axis_in_the_targets_writing_mode() {
    let important = "inline-size:140px!important";
    admit(&resized_grid(important), RESIZE);
    let vertical = resized_grid(&format!("writing-mode:vertical-rl;{important}"))
        .replace("height=\"240\"", "height=\"140\"");
    refuse(&vertical, RESIZE, "script priority");
}

#[test]
fn a_resize_requires_unambiguous_writes_to_each_physical_dimension() {
    let grid = resized_grid("height:90px");
    let script = |first: &str, second: &str| {
        format!(
            r#"<script>document.body.offsetTop;
            t.style.{first} = "140px";
            t.style.{second} = "240px";
            checkLayout('#t');</script>"#
        )
    };
    admit(&grid, &script("inlineSize", "height"));
    refuse(&grid, &script("height", "blockSize"), "script");
    refuse(&grid, &script("blockSize", "height"), "script");
    refuse(
        &grid,
        &script("blockSize", "height").replace("140px", "calc(10% + 40px)"),
        "script dynamic calc",
    );
}

#[test]
fn a_script_cannot_remap_a_logical_margin_before_a_grid_calculation() {
    let grid = resized_grid("height:240px;margin-inline-start:calc(10% + 40px);margin-right:15px");
    let script = |write: &str| {
        format!("<script>document.body.offsetTop; t.style.{write}; checkLayout('#t');</script>")
    };
    admit(&grid, &script("direction = 'ltr'"));
    refuse(&grid, &script("direction = 'rtl'"), "script writing mode");
    let plain = resized_grid("height:240px");
    admit(&plain, &script("writingMode = 'horizontal-tb'"));
    refuse(
        &plain,
        &script("writingMode = 'vertical-rl'"),
        "script writing mode",
    );
}
