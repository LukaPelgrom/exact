use crate::{
    seeds::{fixture_files, HARNESS},
    Font, Outcome, Run,
};

pub(crate) const PERCENTAGE: &str = r#"<p>Picture</p>
    <body onload="checkLayout('img')">
    <div><img id="photo" style="width:120px;height:100%" data-expected-height="60"></div>
    <script>photo.src = "/images/wide.png?" + Math.random(); photo.offsetTop;</script>"#;

pub(crate) const ROW: &str = r#"<style>.row {display:flex}</style>
    <div id="log"></div><p>Picture</p>
    <div class="row" id="t" data-expected-height="30">
      &nbsp;
      <div class="row" data-expected-width="60">
        <img id="photo" onload="loaded()" data-expected-width="60" data-expected-height="30">
      </div>
    </div>
    <script>
      function change() { document.getElementById("photo").src = "images/wide.png"; }
      step_timeout(change, 0);
      function loaded() { checkLayout('#t') }
    </script>"#;

fn images() -> crate::Files {
    let mut files = fixture_files();
    // Only IHDR supplies dimensions. The browser replay uses complete PNGs.
    let header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    for (name, w, h) in [
        ("wide", 60_u32, 30_u32),
        ("tall", 30, 60),
        ("too-wide", 1 << 25, 30),
        ("too-tall", 30, 1 << 25),
        ("rounded", (1 << 24) + 1, 30),
    ] {
        let mut bytes = header.to_vec();
        bytes.extend(w.to_be_bytes());
        bytes.extend(h.to_be_bytes());
        files.insert(format!("images/{name}.png"), bytes);
    }
    files
}

fn run(page: &str) -> Run {
    crate::evaluate(
        &format!("<!doctype html>{HARNESS}{page}"),
        "seed.html",
        &images(),
        &Font::read(None).unwrap(),
        |_| true,
    )
}

fn check(page: &str, counts: (usize, usize)) {
    let run = run(page);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), counts);
    assert_eq!((run.reading.harness_tests, run.reading.calls), (1, 1));
    let html = run.html.unwrap();
    let image = html
        .split_once("<img ")
        .unwrap()
        .1
        .split('>')
        .next()
        .unwrap();
    assert!(!image.contains("src="));
    assert!(html.contains(page.split_once("<script>").unwrap().1));
}

#[test]
fn an_indefinite_percentage_height_uses_the_loaded_ratio() {
    check(PERCENTAGE, (1, 1));
    // The selector's combinator does not end the late body tag.
    let child = PERCENTAGE.replace("'img'", "'div > #photo'");
    for (from, to) in [
        ("", ""),
        ("onload=", "onload = "),
        ("<body onload", "<BODY\n onload"),
        ("<p>", "<P id='label'>"),
    ] {
        check(&child.replace(from, to), (1, 1));
    }
    let taller = PERCENTAGE.replace("wide.png", "tall.png");
    assert!(matches!(
        run(&taller).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "240"
    ));
    check(&taller.replace("height=\"60\"", "height=\"240\""), (1, 1));
}

fn unsupported(page: &str) {
    let result = run(page).outcome;
    assert!(
        matches!(result, Outcome::Unsupported(_)),
        "{result:?} for {page}"
    );
}

#[test]
fn an_unrepresentable_natural_size_is_refused_before_publication() {
    for name in ["too-wide.png", "too-tall.png", "rounded.png"] {
        for page in [
            ROW.replace("wide.png", name),
            format!(
                r#"<img id="t" src="images/{name}" data-expected-width="1"><script>checkLayout('#t')</script>"#
            ),
        ] {
            let result = run(&page).outcome;
            assert!(
                matches!(&result, Outcome::Unsupported(reason) if reason == "length out of range"),
                "{page}: {result:?}"
            );
        }
    }
}

#[test]
fn loaded_images_and_their_flex_rows_exclude_intrinsic_size_keywords() {
    for keyword in ["min-content", "max-content", "fit-content"] {
        unsupported(&ROW.replace("<img ", &format!("<img style='width:{keyword}' ")));
        unsupported(&ROW.replace(
            r#"class="row" data-expected-width"#,
            &format!(r#"class="row" style="height:{keyword}" data-expected-width"#),
        ));
    }
}

#[test]
fn the_source_write_and_flush_must_reach_one_unloaded_image() {
    let page = PERCENTAGE;
    for invalid in [
        page.replace("photo", "location"),
        page.replace("photo", "print"),
        page.replace("photo", "log"),
        page.replace("photo.src", "other.src"),
        page.replace("photo.offsetTop", "other.offsetTop"),
        page.replace("photo.offsetTop;", ""),
        page.replace(
            "photo.offsetTop;",
            "photo.offsetTop; photo.src='other.png';",
        ),
        page.replace("Math.random()", "choose()"),
        page.replace("wide.png?", "wide.png"),
        page.replace("wide.png", "missing.png"),
        page.replace("/images/", "//images/"),
        page.replace("/images/", "../images/"),
        page.replace("<div>", "<div id='photo'>"),
        page.replace("<img", "<img src=''"),
        page.replace("<img", "<img alt='Loading'"),
        page.replace("<img", "<img width='120'"),
        page.replace("<img", "<img height='30'"),
        page.replace("checkLayout('img')", "checkLayout('img',false)"),
        page.replace(
            "checkLayout('img')",
            "checkLayout('img');checkLayout('img')",
        ),
        page.replace("'img'", "'[src]'"),
        page.replace("'img'", "'p'"),
        format!("<style>img[src] {{ height:20px }}</style>{page}"),
        format!("<style>div:last-child {{ height:20px }}</style>{page}"),
        format!("{page}<div></div>"),
    ] {
        unsupported(&invalid);
    }
}

#[test]
fn image_size_checks_exclude_the_position_and_metrics_of_sibling_text() {
    let explicit = PERCENTAGE.replace("<p>Picture</p>", "");
    check(&explicit, (1, 1));
    check(&explicit.replace("?\" + Math.random()", "\""), (1, 1));
    // A definite height is the percentage basis whatever the loaded ratio.
    let definite = explicit.replace("<div>", "<div style='height:80px'>");
    assert!(matches!(
        run(&definite).outcome,
        Outcome::Differs(d) if d.got == "80"
    ));
    check(&definite.replace("height=\"60\"", "height=\"80\""), (1, 1));
    for page in [
        PERCENTAGE.replace("data-expected-height", "data-offset-y"),
        PERCENTAGE.replace("<p>", "<p data-expected-height='18'>"),
        PERCENTAGE.replace("<div>", "<div>Line"),
        PERCENTAGE.replace("<div>", "<div style='float:left'>"),
        PERCENTAGE.replace("<div>", "<div style='display:none'>"),
        PERCENTAGE.replace("<div>", "<div style='writing-mode:vertical-rl'>"),
        PERCENTAGE.replace("<div>", "<div style='height:max-content'>"),
        PERCENTAGE.replace("height:100%", "height:100%;aspect-ratio:2"),
        PERCENTAGE.replace("<div>", "<div></div></div><div>"),
        format!("<style>div::before {{content:'';display:block}}</style>{PERCENTAGE}"),
    ] {
        unsupported(&page);
    }
}

#[test]
fn natural_dimensions_relayout_both_flex_rows_before_the_load_check() {
    check(ROW, (3, 4));
    let taller = ROW.replace("wide.png", "tall.png");
    assert!(matches!(
        run(&taller).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "60"
    ));
    check(
        &taller
            .replace("height=\"30\"", "height=\"60\"")
            .replace("width=\"60\"", "width=\"30\""),
        (3, 4),
    );
}

pub(crate) fn growing_row() -> String {
    ROW.replace("id=\"t\"", "id=\"t\" style=\"width:80px\"")
        .replace(
            "<div class=\"row\" data-expected-width=\"60\"",
            "<div class=\"row\" style=\"flex-grow:1\" data-expected-width=\"76\"",
        )
}

#[test]
fn an_anonymous_nonbreaking_space_takes_four_pixels_of_the_row() {
    let row = growing_row();
    check(&row, (3, 4));
    let no_gap = row.replace("&nbsp;", " ");
    assert!(matches!(
        run(&no_gap).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "80"
    ));
    check(&no_gap.replace("width=\"76\"", "width=\"80\""), (3, 4));
}

#[test]
fn a_later_source_write_requires_its_own_image_load_handler() {
    let row = ROW;
    check(
        &row.replace("loaded", "pictureLoaded")
            .replace("change", "setPicture"),
        (3, 4),
    );
    for invalid in [
        row.replace("function loaded", "function otherLoaded"),
        row.replace("loaded", "src"),
        row.replace("loaded", "decode"),
        row.replace("loaded", "step_timeout"),
        row.replace("loaded()", "loaded(1)"),
        row.replace("change", "loaded"),
        row.replace("change", "document"),
        row.replace("change", "onload"),
        row.replace("change", "step_timeout"),
        row.replace("change, 0", "other, 0"),
        row.replace("change, 0", "change, 1"),
        row.replace("change, 0", "change(), 0"),
        row.replace("step_timeout(change, 0);", "change();"),
        row.replace("step_timeout", "setTimeout"),
        row.replace(").src", ").srcset"),
        row.replace("getElementById(\"photo\")", "getElementById('t')"),
        row.replace("id=\"photo\"", "id=\"\""),
        row.replace("id=\"t\"", "id=\"photo\""),
        row.replace("onload=\"loaded()\"", "onerror=\"loaded()\""),
        row.replace("onload=\"loaded()\"", "onload=\"checkLayout('#t')\""),
        row.replace(
            "onload=\"loaded()\"",
            "onload=\"document.fonts.ready.then(() => loaded())\"",
        ),
        row.replace("<img ", "<img id='another' onload='loaded()'><img "),
        row.replace(
            "<div id=\"log\">",
            "<body onload=\"checkLayout('#t')\"><div id=\"log\">",
        ),
        row.replace(
            "checkLayout('#t')",
            "document.getElementById('photo').style.width = '12px'; checkLayout('#t')",
        ),
        row.replace("checkLayout('#t')", "checkLayout('#t');done()"),
        row.replace("checkLayout('#t')", "checkLayout('#t',false)"),
        row.replace("#t", "#log"),
        row.replace("#t", "img[src]"),
        row.replace(
            "<script>",
            "<script>setup({explicit_done:true});</script><script>",
        ),
        row.replace("<script>", "<script>checkLayout('#t')</script><script>"),
        row.replace("<script>", "<script>doSomething();"),
        row.replace("</script>", "</script><p>Later</p>"),
        row.split_once("<script>").unwrap().0.to_owned(),
    ] {
        unsupported(&invalid);
    }
}

#[test]
fn row_sizes_must_be_independent_of_progress_text_and_font_fallback() {
    for page in [
        ROW.replace("&nbsp;", "x"),
        ROW.replace("&nbsp;", "&emsp;"),
        ROW.replace("&nbsp;", "&nbsp;\x0c"),
        ROW.replace("&nbsp;", "\x0c&nbsp;"),
        ROW.replace("&nbsp;", "&nbsp;&nbsp;"),
        ROW.replace("display:flex", "display:flex;font-size:24px"),
        ROW.replace("display:flex", "display:flex;white-space:pre"),
        ROW.replace("display:flex", "display:flex;flex-direction:column"),
        ROW.replace("display:flex", "display:grid"),
        ROW.replace("id=\"log\">", "id=\"log\">Notice"),
        ROW.replace("id=\"log\"", "id=\"log\" style=\"width:200px\""),
        ROW.replace("data-expected-width", "data-offset-x"),
        ROW.replace("data-expected-height", "data-offset-y"),
        ROW.replace("<p>Picture", "<p data-expected-height='18'>Picture"),
    ] {
        unsupported(&page);
    }
}

#[test]
fn the_image_gains_its_natural_dimensions_and_preferred_ratio_together() {
    use exact_layout::{AspectRatio, Budget, LayoutTree, LayoutUnit, LeafSizing};

    let files = images();
    let source = format!("<!doctype html>{HARNESS}{ROW}");
    let html = crate::Html::parse_document(&source);
    let doc = crate::Document::parse(&html, &source, "seed.html", &files).unwrap();
    let case =
        crate::model::convert(&doc, "seed.html", &files, &Font::read(None).unwrap()).unwrap();
    let key = case.nodes[doc.unique_id("photo").unwrap()];
    let mut job = case.run().unwrap().job;
    let metrics = |job: &exact_layout::LayoutSession| {
        job.tree()
            .leaf_source(key)
            .flatten()
            .unwrap()
            .measure([None; 2])
            .unwrap()
    };
    let initial = metrics(&job);
    assert_eq!(initial.size, [LayoutUnit::ZERO; 2]);
    assert!(!initial.has_natural_size);
    assert_eq!(initial.ratio, None);
    assert_eq!(job.tree().style(key).aspect_ratio, None);

    job.begin_txn();
    crate::replaced::load_png(&mut job, key, "images/wide.png", "seed.html", &files).unwrap();
    let loaded = metrics(&job);
    assert_eq!(loaded.size, [60., 30.].map(crate::parity::unit));
    assert!(loaded.has_natural_size);
    assert_eq!(loaded.ratio, Some(2.));
    let style = job.tree().style(key);
    assert_eq!(style.aspect_ratio, Some(AspectRatio::new(60., 30.)));
    assert_eq!(
        style.leaf_sizing,
        LeafSizing::Replaced {
            ratio_from_host: true
        }
    );

    while job.rollback_txn(&mut Budget::new(1)).is_none() {}
    assert_eq!(metrics(&job), initial);
    assert_eq!(job.tree().style(key).aspect_ratio, None);
}
