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
