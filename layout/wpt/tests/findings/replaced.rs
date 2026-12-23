use super::*;
use crate::seeds::HARNESS;

const FLOAT: &str = r#"<p>Picture</p><div id="t" style="height:140px">
    <div style="height:100%" data-expected-height="80">
        <div style="float:right;height:100%" data-expected-width="120">
            <canvas width="30" height="20" style="display:block;height:100%" data-expected-width="120"></canvas>
        </div>
    </div>
</div>"#;
const RESIZE: &str = "document.body.offsetTop; document.getElementById('t').style.height = '80px'; checkLayout('#t');";

#[test]
fn a_synchronous_resize_counts_the_enclosing_harness_test() {
    let source = format!("test(() => {{ {RESIZE} }}, 'Resize the picture');");
    let script = format!("<script>{source}</script>");
    let run = fixture(FLOAT, &script, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.harness_tests, run.reading.calls), (2, 1));
    assert_eq!((run.reading.elements, run.reading.expectations), (3, 3));
    let reading = run.html.unwrap();
    assert!(reading.contains(&source) && reading.contains(">Picture</p>"));
    let stale = script.replace("80px", "140px");
    assert!(matches!(
        fixture(FLOAT, &stale, HARNESS).outcome,
        Outcome::Differs(d) if d.got == "140"
    ));
    let set_width = script.replace("style.height", "style.width");
    admit(
        r#"<div id="t" style="width:25px"><canvas style="width:50%" data-expected-width="40"></canvas></div>"#,
        &set_width,
    );
    admit(
        r#"<div id="t" style="width:25px" data-expected-width="65"><canvas width="65"></canvas></div>"#,
        &set_width.replace("80px", "max-content"),
    );
    for invalid in [
        script.replace("() =>", "()\n=>"),
        script.replace("offsetTop;", "missing();"),
        script.replace("document.body.offsetTop;", ""),
        script.replace("'80px'", "height()"),
        script.replace("height =", "marginTop ="),
        script.replace(".style.height", ".firstElementChild.style.height"),
        script.replace("checkLayout", "done(); checkLayout"),
        script.replace("'#t'", "'#t', false"),
        script.replace("'#t'", "'div'"),
        script.replace("'#t'", "'#other'"),
        script.replace("'Resize the picture'", "description()"),
        script.replace("'Resize the picture'", "'#t 1'"),
        script.replace("</script>", "checkLayout('#t')</script>"),
    ] {
        refuse(FLOAT, &invalid, "script");
    }
    for unsafe_page in [
        FLOAT.replace("height:140px", "height:140px !important"),
        format!("<style>div[style] {{ width:10px }}</style>{FLOAT}"),
        format!("<style>body > div:last-child {{ height:10px }}</style>{FLOAT}"),
        format!("<div id='log'></div>{FLOAT}"),
        format!("<div id='t'></div>{FLOAT}"),
    ] {
        refuse(&unsafe_page, &script, "script");
    }
}

#[test]
fn a_float_takes_its_replaced_width_from_the_new_percentage_height() {
    let script = format!("<script>{RESIZE}</script>");
    for label in ["Picture".into(), "Picture ".repeat(50)] {
        admit(&FLOAT.replace("Picture", &label), &script);
    }
    let shorter = script.replace("80px", "60px");
    let run = fixture(FLOAT, &shorter, HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(d) if d.got == "60"));
    admit(&FLOAT.replace("80", "60").replace("120", "90"), &shorter);
    refuse(FLOAT, &script.replace("80px", "max-content"), "font");
    for changed in [
        FLOAT.replace("data-expected-width", "data-offset-y"),
        FLOAT.replace("data-expected-height", "data-expected-client-height"),
        FLOAT.replace("height:140px", "height:auto"),
        FLOAT.replace("height:140px", "height:50%"),
        FLOAT.replace("height:100%", "height:100%;margin-top:3px"),
        FLOAT.replace("<canvas", "<div></div><canvas"),
        format!("{FLOAT}<div></div>"),
    ] {
        refuse(&changed, &script, "font");
    }
}

#[test]
fn cyclic_canvas_percentages_contribute_zero_to_the_inline_block_minimum() {
    let page = r#"<style>.item {display:inline-block; margin:7px; border:2px solid}</style>
        <div style="width:10px">
            <div class="item" data-expected-client-width="0"><canvas style="width:60%;max-width:45px"></canvas></div>
            <div class="item" data-expected-client-width="0"><canvas style="width:42px;max-width:30%"></canvas></div>
        </div>"#;
    let check = "<script>checkLayout('.item')</script>";
    let run = fixture(page, check, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(run.reading.expectations, 2);
    assert!(run.html.unwrap().contains("</div>\n            <div"));
    for (changed, width) in [
        (page.replace("30%", "30px"), "30"),
        (page.replace("60%", "60%;min-width:7px"), "7"),
    ] {
        assert!(matches!(
            fixture(&changed, check, HARNESS).outcome,
            Outcome::Differs(d) if d.got == width
        ));
    }
    for changed in [
        page.replace("width:10px", "width:100px"),
        page.replace("width:10px", "width:10px;min-width:100px"),
        page.replace("margin:7px", "margin:7px -7px"),
        page.replace("margin:7px", "margin:7.5px"),
        format!(r#"<div style="float:left;width:6px;height:45px"></div>{page}"#),
        page.replace("width:10px", "width:10px;white-space:nowrap"),
        page.replace("data-expected-client-width", "data-expected-client-height"),
        page.replace("data-expected-client-width", "data-offset-x"),
        page.replace("</canvas>", "</canvas><canvas></canvas>"),
    ] {
        refuse(&changed, check, "font");
    }
}

#[test]
fn border_box_ratio_transfers_the_height_after_clamping_to_the_borders() {
    let page = r#"<style>.s { box-sizing:border-box; border:12px solid; aspect-ratio:2 }</style>
        <img class="s" width="18" height="42" style="width:36px;height:auto" data-expected-width="36" data-expected-height="24">
        <img class="s" width="18" height="42" style="width:auto;height:12px" data-expected-width="48" data-expected-height="24">
        <div class="s" width="18" height="42" style="max-width:36px;height:auto" data-expected-width="36" data-expected-height="24"></div>"#;
    let check = "<script>checkLayout('.s')</script>";
    let run = fixture(page, check, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(run.reading.expectations, 6);
    let html = run.html.unwrap();
    assert!(html
        .split_once("<img")
        .unwrap()
        .1
        .contains(">\n        <img"));
    assert_eq!(html.matches("height=\"42\"").count(), 3);
    let wider = page.replace("aspect-ratio:2", "aspect-ratio:3");
    assert!(matches!(
        fixture(&wider, check, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "72"
    ));
    for changed in [
        page.replace("data-expected-width", "data-expected-client-width"),
        page.replace("data-expected-height", "data-offset-y"),
        page.replace("max-width", "position:absolute;max-width"),
        page.replace("</div>", "<div></div></div>"),
    ] {
        refuse(&changed, check, "font");
    }
}

#[test]
fn a_negative_inline_start_can_keep_an_oversized_atomic_on_the_line() {
    for (parent, first, next, height) in [
        ("", 50, r#"<span style="margin-left:-40px">XXX</span>"#, 10),
        ("", 50, r#"<span style="margin-left:-39px">XXX</span>"#, 20),
        (
            "",
            50,
            r#"<canvas style="width:10px;margin-left:-20px"></canvas>"#,
            10,
        ),
        (
            "",
            50,
            r#"<canvas style="width:10px;margin-left:-19px"></canvas>"#,
            20,
        ),
        ("", 40, r#"<span style="margin-right:-40px">XXX</span>"#, 20),
        (
            "",
            50,
            r#"<span><canvas style="width:10px;margin-left:-20px"></canvas></span>"#,
            20,
        ),
        (
            "",
            50,
            r#"<span style="margin:0 -10px"><canvas style="width:10px"></canvas></span>"#,
            10,
        ),
        (
            "direction:rtl",
            50,
            r#"<span style="margin-left:-20px"><canvas style="width:10px"></canvas></span>"#,
            20,
        ),
        (
            "white-space:break-spaces",
            50,
            r#" <span style="margin-left:-50px">XXX</span>"#,
            20,
        ),
    ] {
        let page = format!(
            r#"{AHEM}<style>canvas {{height:6px}}</style>
            <div id="t" style="width:40px;font:10px/1 Ahem;{parent}" data-expected-height="{height}"><canvas
            style="width:{first}px"></canvas>{next}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_bidi_boundary_keeps_the_opening_margin_next_to_the_image() {
    for bidi in [
        "isolate",
        "embed",
        "bidi-override",
        "isolate-override",
        "plaintext",
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="width:40px;font:10px/1 Ahem"
            data-expected-height="10"><img style="width:50px;height:6px"><span
            style="unicode-bidi:{bidi};margin-left:-40px">XXX</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn adjacent_inline_edges_can_cancel_after_the_word_fits() {
    for (word, height) in [("X", 10), ("XX", 20)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="width:40px;font:10px/1 Ahem"
            data-expected-height="{height}">AA <span style="padding-right:30px">{word}</span><span
            style="margin-left:-40px">Y</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn an_opening_edge_must_fit_before_the_atomic_it_contains() {
    for (margin, height, left, top) in [(10, 10, 40, 2), (11, 20, 11, 12)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;width:40px;font:10px/1 Ahem"
            data-expected-height="{height}">AA <span style="margin-left:{margin}px"><canvas
            style="width:50px;height:6px" data-offset-x="{left}" data-offset-y="{top}"></canvas></span><span
            style="margin-left:-100px">X</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_negative_start_cannot_recover_an_earlier_overflowing_separator() {
    for (word, height, left, top) in [("XXX", 10, 40, 2), ("XXXX", 20, 0, 12)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;width:40px;font:10px/1 Ahem"
                data-expected-height="{height}">{word} <canvas style="width:50px;height:6px"
                data-offset-x="{left}" data-offset-y="{top}"></canvas><span
                style="margin-left:-100px">X</span></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_separate_space_can_fit_with_its_own_margins() {
    for (left, height) in [(5, 30), (15, 20)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="width:28px;font:10px/1 Ahem"
                data-expected-height="{height}"><canvas style="width:30px;height:6px"></canvas>XX<span
                style="margin-left:{left}px;margin-right:-35px"> </span>X</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn the_opening_margin_stays_with_text_after_a_wrapped_space() {
    for (width, word, margin, height, top) in [(40, "X", -40, 30, 22), (28, "XXX", -20, 50, 42)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;width:{width}px;font:10px/1 Ahem;overflow-wrap:anywhere"
            data-expected-height="{height}">AA <span style="margin-right:30px">{word}</span><span
            style="margin-left:10px;margin-right:{margin}px"> X</span>Y <canvas
            style="width:10px;height:6px" data-offset-x="0" data-offset-y="{top}"></canvas></div>"#
        );
        admit(&page, READY);
    }
    let earlier = format!(
        r#"{AHEM}<div id="t" style="width:30px;font:10px/1 Ahem;white-space:pre-line"
        data-expected-height="30">X <span>X</span><span style="margin-left:3px;margin-right:-5px"> X </span>Y</div>"#
    );
    admit(&earlier, READY);
}

#[test]
fn the_first_overflowing_letter_keeps_its_trailing_space() {
    let page = format!(
        r#"{AHEM}<div id="t" style="position:relative;width:40px;font:10px/1 Ahem;overflow-wrap:anywhere"
        data-expected-height="40">X <span style="margin-right:30px">X</span><span
        style="margin-left:40px;margin-right:30px"> X </span>Y <canvas
        style="width:10px;height:6px" data-offset-x="20" data-offset-y="32"></canvas></div>"#
    );
    admit(&page, READY);
}

#[test]
fn a_collapsible_space_between_opposing_edges_can_disappear() {
    for (margin, height) in [(-29, 30), (-30, 20), (-39, 20), (-40, 10)] {
        let page = format!(
            r#"{AHEM}<div id="t" style="width:40px;font:10px/1 Ahem"
            data-expected-height="{height}">AA <span style="margin-right:30px">X</span><span
            style="margin-right:{margin}px"> </span>Y</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn fitting_an_opposing_margin_preserves_the_space_policy() {
    for (style, height, x, y) in [
        ("white-space:normal", 10, 30, 2),
        ("white-space:nowrap", 10, 40, 2),
        ("white-space:pre-wrap", 20, 0, 12),
        ("overflow-wrap:anywhere", 10, 30, 2),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;width:40px;font:10px/1 Ahem;{style}"
            data-expected-height="{height}">AA <span style="margin-right:30px">X</span><span
            style="margin-right:-40px"> </span><canvas style="width:10px;height:6px"
            data-offset-x="{x}" data-offset-y="{y}"></canvas></div>"#
        );
        admit(&page, READY);
    }
    let justified = format!(
        r#"{AHEM}<div id="t" style="width:40px;font:10px/1 Ahem;text-align:justify"
        data-expected-height="20">AA <span style="margin-right:30px">X</span><span
        style="margin-right:-40px">  </span>YY</div>"#
    );
    admit(&justified, READY);
}

#[test]
fn an_overflowing_word_wraps_before_a_tab_or_hanging_run() {
    for (width, mode, text) in [
        (
            100,
            "break-spaces",
            r#"XXXXX <span style="margin-right:-100px">XXXXXX</span>&#9;X"#,
        ),
        (
            40,
            "pre-wrap",
            r#"XX <span style="margin-right:-50px">XXX</span> <span></span>&#10;"#,
        ),
        (
            90,
            "pre-wrap",
            r#"X&#9;<span style="margin-right:-30px">XX</span> <span></span>&#10;"#,
        ),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="width:{width}px;font:10px/1 Ahem;white-space:{mode}"
            data-expected-height="20">{text}</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_single_kept_space_can_fit_with_its_own_closing_margin() {
    for (before, space, left, extra, height) in [
        ("AA X", " ", 0, "", 10),
        ("AA ", "X ", 0, "", 20),
        ("AA X", "  ", 0, "", 20),
        ("AA X", " ", 10, "", 20),
        ("AA XX", " ", 0, "", 20),
        ("AA X", " ", 0, "overflow-wrap:anywhere", 20),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="width:40px;font:10px/1 Ahem;white-space:break-spaces;{extra}"
            data-expected-height="{height}">{before}<span style="margin-left:{left}px;margin-right:-40px">{space}</span>Y<canvas
            style="width:10px;height:6px"></canvas></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn an_opening_edge_wraps_only_after_a_fitting_word() {
    for (prefix, margin, height, x, y) in [
        (
            r#"AAA<span style="margin-left:30px"> XX</span>"#,
            25,
            30,
            10,
            22,
        ),
        (
            r#"AAA<span style="margin-left:20px"> XX</span>"#,
            15,
            30,
            25,
            22,
        ),
        (
            r#"<span style="margin-right:-30px">XXXXX</span>"#,
            40,
            20,
            10,
            12,
        ),
        (
            r#"<span style="margin-right:-30px">XXXXX</span>X"#,
            40,
            20,
            10,
            12,
        ),
        (
            r#"<span style="margin-right:-30px">XXXX</span>"#,
            40,
            30,
            0,
            22,
        ),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;width:40px;font:10px/1 Ahem"
            data-expected-height="{height}">{prefix}<span style="margin-left:{margin}px"> Y</span><canvas
            style="width:10px;height:6px" data-offset-x="{x}" data-offset-y="{y}"></canvas></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_later_tab_cannot_change_a_break_before_a_newline() {
    let hanging = format!(
        r#"{AHEM}<div id="t" style="width:40px;font:10px/1 Ahem;white-space:pre-wrap"
        data-expected-height="40">AA <span style="margin-right:30px">X</span><span
        style="margin-right:-40px"> </span>Y&#10;X&#9;Y</div>"#
    );
    admit(&hanging, READY);
    let opening = format!(
        r#"{AHEM}<div id="t" style="position:relative;width:40px;font:10px/1 Ahem;white-space:pre-line"
        data-expected-height="30">AAA<span style="margin-left:20px"> Y</span><canvas
        style="width:10px;height:6px" data-offset-x="30" data-offset-y="12"></canvas>&#10;<span
        style="white-space:pre">X&#9;Y</span></div>"#
    );
    admit(&opening, READY);
}

#[test]
fn a_kept_space_can_wrap_after_an_atomic_inline() {
    for (separator, extra, x) in [
        (" ", "", 20),
        (
            r#"<span style="margin-left:10px;margin-right:-30px"> </span>"#,
            "",
            0,
        ),
        (
            r#"<span style="margin-right:-10px"> </span>"#,
            "overflow-wrap:anywhere",
            10,
        ),
    ] {
        let page = format!(
            r#"{AHEM}<style>canvas {{width:10px;height:6px}}</style>
            <div id="t" style="position:relative;width:40px;font:10px/1 Ahem;white-space:break-spaces;{extra}"
            data-expected-height="20">AA <canvas data-offset-x="30" data-offset-y="2"></canvas>{separator}Y<canvas
            data-offset-x="{x}" data-offset-y="12"></canvas></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn kept_spaces_can_change_direction_at_the_end_of_a_line() {
    let end = format!(
        r#"{AHEM}<div id="t" style="width:40px;font:10px/1 Ahem;direction:rtl;white-space:break-spaces"
        data-expected-height="10">AA<span style="margin-left:-10px"> X </span></div>"#
    );
    admit(&end, READY);
    let newline = format!(
        r#"{AHEM}<div id="t" style="width:40px;font:10px/1 Ahem;direction:rtl;white-space:break-spaces"
        data-expected-height="20">AA X <span style="margin-right:-10px">&#10;</span>Y</div>"#
    );
    admit(&newline, READY);
    let part = format!(
        r#"{AHEM}<style>canvas {{width:10px;height:6px}}</style>
        <div id="t" style="position:relative;width:40px;font:10px/1 Ahem;direction:rtl;white-space:break-spaces"
        data-expected-height="20">AA <canvas data-offset-x="35" data-offset-y="2"></canvas><span
        style="margin-right:-15px;margin-left:-30px"> X </span>Y<canvas
        data-offset-x="30" data-offset-y="12"></canvas></div>"#
    );
    admit(&part, READY);
}

#[test]
fn a_preserved_newline_applies_its_closing_margin_after_the_break() {
    for (width, tail, margin, x, height) in [
        (21, " ", 10, 9, 30),
        (22, " ", 10, 0, 20),
        (32, " ", 10, 0, 20),
        (40, " ", 10, 8, 20),
        (21, " ", -10, 9, 30),
        (22, " ", -10, 10, 20),
        (22, " X", -10, 0, 30),
        (40, " X", 10, 0, 20),
    ] {
        let page = format!(
            r#"{AHEM}<div id="t" style="position:relative;width:{width}px;font:10px/1 Ahem;
            white-space:break-spaces;text-align:right" data-expected-height="{height}"><span
            style="margin-right:{margin}px"><canvas style="width:12px;height:6px"
            data-offset-x="{x}" data-offset-y="2"></canvas>{tail}&#10;</span>Y</div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn an_opening_margin_can_fit_two_kept_spaces_together() {
    for (margin, height, y) in [(-11, 30, 22), (-10, 40, 32)] {
        let page = format!(
            r#"{AHEM}<style>canvas {{width:10px;height:6px}}</style>
            <div id="t" style="position:relative;width:19px;font:10px/1 Ahem;white-space:break-spaces"
            data-expected-height="{height}"><canvas data-offset-y="2"></canvas> <span
            style="margin-left:{margin}px"> XX</span><canvas data-offset-y="{y}"></canvas></div>"#
        );
        admit(&page, READY);
    }
}

#[test]
fn a_negative_opening_edge_on_a_newline_cannot_make_an_oversized_word_fit() {
    let page = format!(
        r#"{AHEM}<div id="t" style="width:22px;font:10px/1 Ahem;direction:rtl;white-space:break-spaces"
        data-expected-height="20">XXX <span style="margin:-10px">&#10;</span><canvas
        style="width:10px;height:6px"></canvas></div>"#
    );
    admit(&page, READY);
}

#[test]
fn a_kept_space_must_fit_before_the_inline_end_margin() {
    let page = format!(
        r#"{AHEM}<style>canvas {{height:6px}}</style>
        <div id="t" style="position:relative;width:40px;font:10px/1 Ahem;white-space:break-spaces"
            data-expected-height="20"><canvas style="width:50px"></canvas><span
            style="margin:0 -30px">XXX </span><canvas style="width:10px"
            data-offset-x="-20" data-offset-y="12"></canvas></div>"#
    );
    admit(&page, READY);
}

#[test]
fn css_dimensions_place_an_inline_image_without_a_source() {
    let page = format!(
        r#"{AHEM}<style>img {{height:0.6em}}</style>
        <div id="t" style="width:4ch;font:10px/1 Ahem" data-expected-height="10"><img
        style="width:5ch"><img style="width:1ch;margin-left:-2ch"></div>"#
    );
    let run = fixture(&page, READY, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    let reading = run.html.unwrap();
    let images: Vec<_> = reading.split("<img ").skip(1).collect();
    assert_eq!(images.len(), 2);
    for image in images {
        let attrs = image.split_once('>').unwrap().0;
        assert!(!attrs.contains("src=") && !attrs.contains("alt="));
    }
    let short = page.replace("-2ch", "-19px");
    assert!(matches!(
        fixture(&short, READY, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "20"
    ));
    let text = page.replace(
        r#"<img style="width:1ch;margin-left:-2ch">"#,
        r#"<span style="margin-left:-4ch">XXX</span>"#,
    );
    admit(&text, READY);
    for changed in [
        page.replace("<img", "<img alt=''"),
        page.replace("<img", "<img width='50'"),
        page.replace("<img", "<img height='6'"),
        page.replace("width:5ch", "width:50%"),
        page.replace("height:0.6em", "height:auto"),
        page.replace("width:5ch", "width:5ch;max-width:min-content"),
        page.replace("width:5ch", "width:5ch;aspect-ratio:auto"),
        page.replace("width:5ch", "width:5ch;position:absolute"),
        page.replace("width:5ch", "width:5ch;float:left"),
        page.replace("width:4ch", "width:auto"),
        page.replace("width:4ch", "width:4ch;min-width:max-content"),
        page.replace("width:4ch", "width:4ch;max-width:min-content"),
        page.replace("width:4ch", "width:4ch;display:grid"),
        page.replace("width:4ch", "width:4ch;display:flex"),
    ] {
        refuse(&changed, READY, "img src");
    }
}

#[test]
fn inline_images_need_an_unambiguous_separator_and_line_strut() {
    let line = format!(
        r#"{AHEM}<style>img {{height:6px}}</style>
        <div id="t" style="width:40px;font:10px/1 Ahem" data-expected-height="20"><img
        style="width:20px"> <img style="width:20px"><img style="width:10px;margin-left:-20px"></div>"#
    );
    admit(&line, READY);
    let gap = line.replace(r#"20px"> <img style="width:20px">"#, r#"39px"> "#);
    let text = format!(
        r#"{AHEM}<div id="t" style="width:40px;font:10px/1 Ahem" data-expected-height="10"><img
        style="width:50px;height:6px"><span style="margin-left:-50px">XXX</span></div>"#
    );
    for changed in [
        gap.clone(),
        gap.replace("39px", "50px"),
        text.replace("><span", "> <span"),
        text.replace("XXX", " XXX"),
        text.replace("XXX", "<span>XXX</span>"),
        text.replace("10px/1", "13px/1"),
        text.replace("margin-left", "writing-mode:vertical-rl;margin-left"),
        text.replace("width:40px", "width:40px;white-space:pre-wrap"),
        format!(r#"<style>span::before {{content:"";display:block;height:10px}}</style>{text}"#),
    ] {
        refuse(&changed, READY, "inline image context");
    }
}

#[test]
fn image_wraps_require_known_glyph_advances_and_breaks() {
    let pair = format!(
        r#"{AHEM}<div id="t" style="position:relative;width:40px;font:10px/1 Ahem"
        data-expected-height="20"><img style="width:50px;height:6px">ABC<img
        style="width:10px;height:6px;margin-left:-20px" data-offset-x="10"></div>"#
    );
    admit(&pair, READY);
    refuse(&pair.replace("ABC", "..."), READY, "inline image context");
    let line = format!(
        r#"{AHEM}<div id="t" style="width:40px;font:10px/1 Ahem" data-expected-height="10"><img
        style="width:50px;height:6px"><span style="margin-left:-40px">X Y</span></div>"#
    );
    admit(&line, READY);
    for changed in [
        line.replace("X Y", "X\u{c}Y"),
        line.replace("10px/1", "10005px/0"),
        line.replace("50px", "200ch;font-size:13.126px"),
        line.replace("50px", "0.02em;font-size:15000px"),
    ] {
        refuse(&changed, READY, "inline image context");
    }
}

#[test]
fn a_second_inline_edge_can_move_the_image_after_a_long_word() {
    for (width, run, last) in [
        (
            30,
            r#"<span style="margin-right:-75px">XXX</span>"#,
            "width:20px;margin-right:-5px",
        ),
        (
            41,
            r#"<span>XXX</span><span style="margin-left:-50px">XX</span>"#,
            "width:10px;margin-left:5px",
        ),
    ] {
        let page = format!(
            r#"{AHEM}<style>img {{height:6px}}</style>
            <div id="t" style="width:15px;font:10px/1 Ahem" data-expected-height="30"><img
            style="width:{width}px">{run}<img style="{last}"></div>"#
        );
        refuse(&page, READY, "inline image context");
    }
}

#[test]
fn definite_css_sizes_an_empty_image_against_the_content_box() {
    let page = r#"<div style="width:210px;height:80px;min-height:18px;padding:15px;border:5px solid">
        <img id="t" src="" style="width:40%;height:75%" data-expected-width="84" data-expected-height="60">
    </div>"#;
    admit(page, CHECK);
    let bordered = page.replace("min-height", "box-sizing:border-box;min-height");
    let run = fixture(&bordered, CHECK, HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(d) if d.got == "68"));
    admit(&bordered.replace("84", "68").replace("60", "30"), CHECK);
    for changed in [
        page.replace("width:40%", "width:auto"),
        page.replace("height:80px", "height:auto"),
        page.replace("height:80px", "height:50%"),
        page.replace("height:75%", "height:75%;position:absolute"),
        page.replace("width:210px", "display:flex;width:210px"),
        page.replace("height:75%", "height:min-content"),
        page.replace("height:75%", "height:75%;min-height:max-content"),
        page.replace("src=\"\"", "src='missing.png'"),
        page.replace("src=\"\"", "src='' alt='Text'"),
    ] {
        refuse(&changed, CHECK, "img src");
    }
}

#[test]
fn an_intrinsic_query_has_no_percentage_basis_for_an_empty_image() {
    let page = r#"<div style="width:210px;height:80px">
        <img id="t" src="" style="width:40%;height:60px" data-expected-width="84">
    </div>"#;
    for changed in [
        page.replace("width:210px", "width:210px;min-width:max-content"),
        page.replace("width:210px", "width:210px;max-width:min-content"),
        format!(r#"<div style="display:flex;min-width:max-content">{page}</div>"#),
        format!(r#"<div style="display:inline-flex">{page}</div>"#),
        format!(
            r#"<div style="display:flex">{}</div>"#,
            page.replace("width:210px", "width:210px;flex-basis:min-content")
        ),
    ] {
        refuse(&changed, CHECK, "img src");
        admit(&changed.replace("40%", "84px"), CHECK);
    }
    let column = format!(
        r#"<div style="display:flex;flex-direction:column;height:40px">{}</div>"#,
        page.replace("width:40%;height:60px", "width:84px;height:75%")
    );
    refuse(&column, CHECK, "img src");
    admit(&column.replace("column", "row"), CHECK);
    let vertical = column
        .replace("display:flex", "display:flex;writing-mode:vertical-rl")
        .replace("width:210px", "writing-mode:horizontal-tb;width:210px");
    refuse(
        &vertical.replace("width:84px", "width:40%"),
        CHECK,
        "img src",
    );
    admit(&vertical, CHECK);
}

#[test]
fn a_limit_on_an_empty_image_needs_the_same_basis_as_its_size() {
    let row = r#"<div style="width:210px;height:80px">
        <img id="t" src="" style="width:150px;max-width:40%;height:60px" data-expected-width="84">
    </div>"#;
    admit(row, CHECK);
    let intrinsic = row
        .replace("width:210px", "width:210px;max-width:min-content")
        .replace("\"84\"", "\"60\"");
    refuse(&intrinsic, CHECK, "img src");
    let flex = format!(r#"<div style="display:flex">{row}</div>"#);
    refuse(&flex, CHECK, "img src");
    let minimum = flex.replace("width:150px;max-width", "width:10px;min-width");
    refuse(&minimum, CHECK, "img src");
    for (size, expected) in [
        ("height:60px;max-height:50%", 30),
        ("height:10px;min-height:50%", 20),
    ] {
        let column = format!(
            r#"<div style="display:flex;flex-direction:column;height:40px">
                <div style="width:210px;height:80px">
                    <img id="t" src="" style="width:84px;{size}" data-expected-height="{expected}">
                </div>
            </div>"#
        );
        refuse(&column, CHECK, "img src");
    }
}

#[test]
fn video_fallback_dimensions_do_not_supply_a_ratio() {
    let page = r#"<div id="t" style="float:left;border:2px solid" data-expected-client-width="300">
        <video style="max-height:72px" data-expected-height="72"></video>
    </div>"#;
    admit(page, CHECK);
    let with_ratio = page.replace("max-height:72px", "height:72px;aspect-ratio:3/2");
    let run = fixture(&with_ratio, CHECK, HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(d) if d.got == "108"));
    admit(&with_ratio.replace("300", "108"), CHECK);
    admit(
        r#"<video id="t" style="width:120px" data-expected-height="150"></video>"#,
        CHECK,
    );
    for attr in ["src", "poster", "controls"] {
        refuse(
            &page.replace("<video", &format!("<video {attr}")),
            CHECK,
            &format!("attribute video.{attr}"),
        );
    }
    refuse(
        &page.replace("</video>", "<source src='clip.mp4'></video>"),
        CHECK,
        "video content",
    );
}

#[test]
fn svg_viewbox_sizes_the_flex_item_independently_of_its_shapes() {
    let page = r#"<div style="display:flex;flex-direction:column;width:270px">
        <svg id="t" viewBox="0 0 9 4" data-expected-bounding-client-rect-width="270"
            data-expected-bounding-client-rect-height="120">
            <g><rect width="18" height="12" fill="blue"/></g>
        </svg>
    </div>"#;
    admit(page, CHECK);
    let labeled = format!("A column{page}");
    let run = fixture(&labeled, CHECK, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    let reading = run.html.unwrap();
    assert!(reading.contains("A column") && reading.contains("<g><rect "));
    let taller = labeled.replace("9 4", "9 5");
    let run = fixture(&taller, CHECK, HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(d) if d.got == "150"));
    for attr in [
        "data-expected-width='18'",
        "style='width:15px'",
        "onclick='doTest()'",
    ] {
        refuse(
            &page.replace("<rect", &format!("<rect {attr}")),
            CHECK,
            "SVG content",
        );
    }
    for attr in ["data-offset-y='26'", "data-total-x='8'"] {
        refuse(
            &labeled.replace("<svg", &format!("<svg {attr}")),
            CHECK,
            "font",
        );
    }
    refuse(
        &format!("<style>rect {{ width:15px }}</style>{page}"),
        CHECK,
        "SVG content",
    );
    refuse(&page.replace("<g>", "<g><svg/>"), CHECK, "SVG content");
    for tag in ["title", "desc"] {
        let wrap = |text: &str| page.replace("<g>", &format!("<{tag}>{text}</{tag}><g>"));
        admit(&wrap("Illustration"), CHECK);
        refuse(
            &wrap(r#"<div data-expected-display="none"></div>"#),
            CHECK,
            "SVG content",
        );
    }
    refuse(
        page,
        r#"<script>document.getElementById('t').style.width = "90px";checkLayout('#t')</script>"#,
        "SVG content",
    );
}
