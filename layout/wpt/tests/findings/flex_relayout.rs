use super::*;
use crate::seeds::HARNESS;

pub(crate) const RESIZED_COLUMN: &str = r##"<style>
    html, body { height:100% }
    .column { display:flex; flex-direction:column }
    #stack { height:100% }
    .inner { max-height:100% }
    .pane { overflow-y:hidden; flex:1 1 auto }
    </style><body onload="resizeStack()">
    <div id="stack" class="column" data-expected-height="70">
      <div class="column inner" data-expected-height="70">
        <div class="pane" data-expected-height="70">
          <ul><li>One row.</li><li>Two</li><li>Three</li></ul>
        </div>
      </div>
    </div>
    <script>
      function resizeStack() {
        document.body.offsetHeight;
        document.body.style.height = '24px';
        document.body.offsetHeight;
        document.body.style.height = '70px';
        document.body.offsetHeight;
        checkLayout('#stack');
      }
    </script>"##;

pub(crate) fn unclipped_column() -> String {
    // The last word can wrap. The 125 px outer column leaves room to
    // observe an extra line beyond the list's natural 86 px height.
    RESIZED_COLUMN
        .replace("One row.", &format!("{} W", "W".repeat(44)))
        .replace("'70px'", "'125px'")
        .replacen(r#"height="70""#, r#"height="125""#, 1)
        .replace(r#"height="70""#, r#"height="86""#)
}

#[test]
fn a_resized_column_caps_its_inner_column_at_the_current_height() {
    let run = fixture(RESIZED_COLUMN, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.harness_tests, run.reading.calls), (1, 1));
    assert_eq!((run.reading.elements, run.reading.expectations), (3, 3));
    let html = run.html.unwrap();
    assert_eq!(html.matches("display:list-item;").count(), 3);
    assert!(html.contains(">One row.</li>"));
    assert_eq!(html.matches("document.body.offsetHeight;").count(), 3);
    let stale = RESIZED_COLUMN.replace("'70px'", "'24px'");
    assert!(matches!(fixture(&stale, "", HARNESS).outcome, Outcome::Differs(d) if d.got == "24"));

    let tall = unclipped_column();
    let run = fixture(&tall.replace("=\"86\"", "=\"70\""), "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(d) if d.got == "86"));
    admit(&tall, "");
    refuse(&tall.replace(" W</li>", " WW</li>"), "", "list context");
}

#[test]
fn a_height_write_needs_a_unit_unless_its_value_is_zero() {
    let resized = |value: &str, height: i32| {
        RESIZED_COLUMN
            .replace("70px", value)
            .replace(r#"height="70""#, &format!(r#"height="{height}""#))
    };
    for zero in ["0", "-.0", "+0e-55", "0e300", "0px"] {
        assert_eq!(crate::values::dimension(zero), Some((0., "px")));
        admit(&resized(zero, 0), "");
    }
    // An invalid write leaves the previous 24 px height in the browser.
    for invalid in ["1e-46", "+1E-46", "-1e-50", "-1e-46px"] {
        refuse(&resized(invalid, 24), "", "list context");
        assert_eq!(crate::values::dimension(invalid), None);
    }
}

#[test]
fn each_list_item_needs_one_line_after_the_marker_indent() {
    let row = |n| RESIZED_COLUMN.replace("One row.", &"W".repeat(n));
    // The body has 784 px. After the 40 px indent, 46 em fit and 47 do not.
    admit(&row(46), "");
    let stray = RESIZED_COLUMN.replace("<ul>", "<li>Outside</li><ul>");
    refuse(&stray, "", "element li");
    for page in [
        row(47),
        RESIZED_COLUMN
            .replace("<ul>", "<ul><ul>")
            .replace("</ul>", "</ul></ul>"),
        RESIZED_COLUMN.replace("One row.", "<span>One</span>"),
        RESIZED_COLUMN.replace("<ul>", r#"<ul style="padding:0">"#),
        RESIZED_COLUMN.replace("<li>", r#"<li style="display:block">"#),
        RESIZED_COLUMN.replace("max-height:100%", "width:20px"),
        RESIZED_COLUMN.replace("max-height:100%", "align-self:center"),
        RESIZED_COLUMN.replace("overflow-y:hidden", "overflow:visible"),
        RESIZED_COLUMN.replace("<li>", r#"<li dir="rtl">"#),
        RESIZED_COLUMN.replace("<ul>", r#"<ul id="log">"#),
        RESIZED_COLUMN.replace("data-expected-height", "data-expected-width"),
        RESIZED_COLUMN.replace("style.height", "style.width"),
        RESIZED_COLUMN.replace("checkLayout(", "checkLayout('#stack'); checkLayout("),
    ] {
        refuse(&page, "", "list context");
    }
    for rule in [
        ".pane{justify-items:center}",
        ".pane{line-height:12px}",
        ".pane{white-space:pre}",
        ".pane{font-size:20px}",
        ".pane{font-family:sans-serif}",
        ".pane{display:none}",
        ".inner{writing-mode:vertical-rl}",
        "body{block-size:20px}",
        "body{margin:0}",
        "#stack{justify-self:center}",
        ".inner{flex-wrap:wrap}",
        ".inner{max-width:60px}",
        ".pane{width:1px}",
        "li::before{content:'';display:block}",
    ] {
        let page = format!("<style>{rule}</style>{RESIZED_COLUMN}");
        refuse(&page, "", "list context");
    }
}

#[test]
fn list_selectors_must_stay_stable_when_the_body_and_log_change() {
    let page = |selector| format!("<style>{selector}{{height:70px}}</style>{RESIZED_COLUMN}");
    admit(&page(".pane"), "");
    for selector in ["body[style] .pane", "body > div:last-of-type .pane"] {
        refuse(&page(selector), "", "list context");
    }
}

#[test]
fn the_list_height_requires_standards_mode() {
    let content = r#"<style>
        #t {display:flex; flex-direction:column}
        .pane {overflow:hidden}
        </style>
        <div id="t" data-expected-height="50">
            <div class="pane"><ul><li>One</li></ul></div>
        </div>"#;
    admit(content, CHECK);
    let run = crate::evaluate(
        &format!("{HARNESS}{content}{CHECK}"),
        "flex.html",
        &crate::seeds::fixture_files(),
        &crate::Font::read(None).unwrap(),
        |_| true,
    );
    assert!(matches!(run.outcome, Outcome::Unsupported(reason) if reason == "list context"));
}

const BADGE: &str = r#"<div class="badge">Test</div>"#;

pub(crate) const ABSOLUTE: &str = r#"
    <style>
      .grid { display:grid }
      .row { display:flex; position:relative }
      .badge { position:absolute; border:1px solid }
      p { margin:0 }
      p + div { margin-bottom:12px }
    </style>
    <p>Flexible row</p>
    <div class="grid">
      <div class="row" data-expected-height="32">
        <div class="badge">Test</div>
        <div style="height:32px"></div>
        <div style="height:50%" data-expected-height="16"></div>
      </div>
    </div>
    <script>
      checkLayout('.row');
      for (badge of document.querySelectorAll(".badge")) {
        badge.style.borderWidth = "7px";
      }
      checkLayout('.row');
    </script>"#;

#[test]
fn absolute_border_changes_leave_the_stretched_flex_height_definite() {
    let run = fixture(ABSOLUTE, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.harness_tests), (2, 2));
    assert_eq!(run.reading.expectations, 4);
    let html = run.html.unwrap();
    assert!(html.contains("Flexible row") && html.contains(">Test</div>"));
    assert!(html.contains(r#"badge.style.borderWidth = "7px""#));
    admit(&ABSOLUTE.replace("badge of", "const badge of"), "");
    let changed = ABSOLUTE.replace("height:50%", "height:25%");
    assert!(matches!(fixture(&changed, "", HARNESS).outcome, Outcome::Differs(d) if d.got == "8"));
}

#[test]
fn both_absolute_children_receive_the_border_after_the_first_check() {
    // The runner reports the first mismatch. Expecting 14 px exposes the
    // initial height. Expecting 2 px exposes the height after the write.
    let empty = |height| format!(r#"<div class="badge" data-expected-height="{height}"></div>"#);
    for (children, height) in [
        (empty(14), "2"),
        (format!("{}{BADGE}", empty(2)), "14"),
        (format!("{BADGE}{}", empty(2)), "14"),
    ] {
        let page = ABSOLUTE.replace(BADGE, &children);
        let run = fixture(&page, "", HARNESS);
        assert!(
            matches!(&run.outcome, Outcome::Differs(d) if d.got == height),
            "{children}: {:?}",
            run.outcome
        );
    }
}

#[test]
fn border_rechecks_need_a_stable_loop_and_local_measurements() {
    for page in [
        ABSOLUTE.replace("7px", "1em"),
        ABSOLUTE.replace("7px", "-1px"),
        ABSOLUTE.replace("badge.style", "other.style"),
        ABSOLUTE.replace("badge of", "badge in"),
        ABSOLUTE.replace("badge", "location"),
        ABSOLUTE.replace("badge", "async"),
        ABSOLUTE.replace("<script>", r#"<script>"use strict";"#),
        ABSOLUTE.replacen("'.row'", "'.grid'", 1),
        ABSOLUTE.replace(".badge\"", ".missing\""),
        ABSOLUTE.replace("<p>", "<div id=\"log\"></div><p>"),
        ABSOLUTE.replace(
            "border:1px solid",
            "border:1px solid; border-inline-start-width:2px",
        ),
        format!("<style>[style]{{height:3px}}</style>{ABSOLUTE}"),
        format!("<style>div:last-child{{height:4px}}</style>{ABSOLUTE}"),
    ] {
        refuse(&page, "", "script");
    }
    for page in [
        ABSOLUTE.replace(":absolute", ":relative"),
        ABSOLUTE.replace(":relative", ":static"),
        ABSOLUTE.replace(">Test", r#" data-expected-height="20">Test"#),
        ABSOLUTE.replace("<p>", r#"<p data-expected-height="18">"#),
        ABSOLUTE.replace("data-expected-height", "data-offset-y"),
        ABSOLUTE.replace("display:grid", "display:grid; float:left"),
        ABSOLUTE.replace("display:flex", "display:flex; overflow:auto"),
        ABSOLUTE.replace("Test", "<div>Test</div>"),
        ABSOLUTE.replace("height:32px", "height:32px; position:absolute"),
        ABSOLUTE.replace("display:flex", "display:none"),
        ABSOLUTE.replace("display:flex", "display:flex; writing-mode:vertical-rl"),
        format!("<style>.row::before{{content:'';display:block}}</style>{ABSOLUTE}"),
    ] {
        refuse(&page, "", "flex relayout context");
    }
    let important = ABSOLUTE.replace("1px solid", "1px solid!important");
    refuse(&important, "", "script priority");
}

#[test]
fn both_calls_count_toward_the_border_write_limit() {
    let page = |count| ABSOLUTE.replace(BADGE, &BADGE.repeat(count));
    admit(&page(254), "");
    refuse(&page(255), "", "script");
}

pub(crate) const PADDING: &str = r#"
    <body onload="checkLayout('.stack')">
    <div id="log"></div>
    <p>Padded item</p>
    <div class="stack" style="display:flex;flex-direction:column" data-expected-height="34">
      <div id="box" data-expected-height="34"></div>
    </div>
    <script>
      document.getElementById('box').offsetHeight;
      document.getElementById('box').style.padding = "17px";
    </script>"#;

#[test]
fn padding_before_load_changes_the_auto_height_of_a_flex_column() {
    let run = fixture(PADDING, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.harness_tests), (1, 1));
    assert_eq!(run.reading.expectations, 2);
    let html = run.html.unwrap();
    assert!(html.contains(r#"onload="checkLayout('.stack')""#));
    assert!(html.contains(r#"style.padding = "17px""#));
    let changed = PADDING.replace("17px", "12px");
    assert!(matches!(fixture(&changed, "", HARNESS).outcome, Outcome::Differs(d) if d.got == "24"));
}

#[test]
fn before_load_padding_needs_one_stable_item_and_one_later_check() {
    for page in [
        PADDING.replace("17px", "5%"),
        PADDING.replace("17px", "2px 4px"),
        PADDING.replace("offsetHeight;", "offsetHeight; done();"),
        PADDING.replace("('box').style", "('log').style"),
        PADDING.replace("<p>", r#"<p id="box">"#),
        PADDING.replace("'.stack'", "'.stack',false"),
        PADDING.replace("'.stack'", "'.stack, #log'"),
        PADDING.replace("id=\"box\"", r#"id="box" style="padding-inline:1px""#),
        format!("{PADDING}<div></div>"),
        format!("<style>[style]{{height:4px}}</style>{PADDING}"),
        format!("<style>div:last-child{{height:4px}}</style>{PADDING}"),
    ] {
        refuse(&page, "", "script");
    }
    for page in [
        PADDING.replace("display:flex", "display:block"),
        PADDING.replace("<p>", r#"<p data-expected-height="18">"#),
        PADDING.replace("data-expected-height", "data-offset-y"),
        PADDING.replace(r#"id="log">"#, r#"id="log">content"#),
        format!("<style>.stack::before{{content:'';display:block}}</style>{PADDING}"),
    ] {
        refuse(&page, "", "flex relayout context");
    }
    let important = PADDING.replace(r#"id="box""#, r#"id="box" style="padding:1px!important""#);
    refuse(&important, "", "script priority");
}

pub(crate) const REMOVE: &str = r#"
    <style>
      .row { display:flex; width:72px }
      .row > div { margin:3px; min-width:12px; min-height:14px }
      .tall { height:108px; width:40px }
    </style>
    <body onload="checkLayout('.row')">
    <div id="log"></div>
    <div class="row" data-expected-height="20">
      <div data-expected-width="12" data-expected-height="14"></div>
      <div class="tall"></div>
    </div>
    <div class="row" style="flex-direction:column" data-expected-height="20">
      <div style="writing-mode:vertical-lr" data-expected-width="66" data-expected-height="14"></div>
      <div class="tall"></div>
    </div>
    <script>
      document.body.offsetTop;
      var boxes = document.getElementsByClassName('tall');
      for (var i = boxes.length - 1; i >= 0; i--) {
        boxes[i].remove();
      };
    </script>"#;

#[test]
fn removing_tall_siblings_resizes_stretched_items_on_both_axes() {
    let run = fixture(REMOVE, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.harness_tests), (1, 2));
    assert_eq!((run.reading.elements, run.reading.expectations), (4, 6));
    let html = run.html.unwrap();
    assert_eq!(html.matches(r#"class="tall""#).count(), 2);
    assert!(html.contains("boxes[i].remove()"));
    let vertical = REMOVE.replacen(
        "<div data-expected-width",
        r#"<div style="writing-mode:vertical-rl" data-expected-width"#,
        1,
    );
    admit(&vertical, "");
    let changed = REMOVE.replace("min-height:14px", "min-height:24px");
    assert!(matches!(fixture(&changed, "", HARNESS).outcome, Outcome::Differs(d) if d.got == "30"));
}

#[test]
fn a_later_style_write_skips_the_removed_flex_subtree() {
    use crate::{
        mutations::{flex::Edit, ScriptAction},
        runner::evaluate_scripted,
        seeds::fixture_files,
        Document, Font,
    };

    // Only the runner sees the combined edits. The parser still requires
    // a final leaf removal followed by a check.
    let files = fixture_files();
    let font = Font::read(None).unwrap();
    for read in ["document.body.offsetTop;", ""] {
        let source = format!(
            r#"<!doctype html>{HARNESS}
            <div class="checked" style="display:flex" data-expected-height="28">
              <div id="item" data-expected-height="28"></div>
              <div id="tall" style="height:108px">
                <div class="checked" data-expected-height="99"></div>
              </div>
            </div>
            <script>
              {read}
              document.getElementById('item').style.height = '28px';
              checkLayout('.checked');
            </script>"#
        );
        let html = scraper::Html::parse_document(&source);
        let mut doc = Document::parse(&html, &source, "seed.html", &files).unwrap();
        let tall = doc.unique_id("tall").unwrap();
        doc.actions
            .insert(0, ScriptAction::Flex(Edit::Remove(vec![tall])));
        let (outcome, reading, ..) =
            evaluate_scripted(&doc, "seed.html", &files, &font, |_| true).unwrap();
        assert!(matches!(outcome, Outcome::Matched), "{read:?} {outcome:?}");
        assert_eq!(reading.harness_tests, 1);
        assert_eq!((reading.elements, reading.expectations), (2, 2));
    }
}

#[test]
fn removal_requires_an_unchecked_final_leaf_and_a_reverse_walk() {
    for page in [
        REMOVE.replace("i >= 0", "i > 0"),
        REMOVE.replace("i--", "i++"),
        REMOVE.replace("i--", "i\n--"),
        REMOVE.replace("boxes[i]", "boxes[0]"),
        REMOVE.replace("boxes", "checkLayout"),
        REMOVE.replace("boxes", "customElements"),
        REMOVE.replace("boxes", "name"),
        REMOVE.replace("boxes", "onload"),
        REMOVE.replace("boxes", "i"),
        REMOVE.replace("'tall'", "'not-here'"),
        REMOVE.replace("'tall'", "'tall other'"),
        REMOVE.replace(".remove();", ".remove(); done();"),
        format!("<style>.row > :only-child{{height:80px}}</style>{REMOVE}"),
    ] {
        refuse(&page, "", "script");
    }
    let leaf = r#"<div class="tall"></div>"#;
    for replacement in [
        r#"<div class="tall" data-expected-height="108"></div>"#,
        r#"<div class="tall"><div></div></div>"#,
        r#"<div class="tall"></div><div></div>"#,
        r#"<div class="tall"></div><div class="tall"></div>"#,
        r#"<div><div class="tall"></div></div>"#,
        "",
    ] {
        refuse(
            &REMOVE.replacen(leaf, replacement, 1),
            "",
            "flex relayout context",
        );
    }
}

#[test]
fn the_read_and_check_share_the_action_limit_with_each_removal() {
    let (_, script) = REMOVE.split_once("<script>").unwrap();
    let row = r#"<div class="row" style="display:flex"><div data-expected-height="0"></div><div class="tall"></div></div>"#;
    let page = |n| {
        format!(
            r#"<body onload="checkLayout('.row')">{}<script>{script}"#,
            row.repeat(n)
        )
    };
    let run = fixture(&page(254), "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(run.reading.expectations, 254);
    refuse(&page(255), "", "script");
}

pub(crate) const AUTO: &str = r#"
    <style>
      .frame { width:96px; height:160px }
      .fit .frame { height:auto }
      .row { display:flex }
      .vertical { writing-mode:vertical-rl; width:100% }
      .content { height:48px }
    </style>
    <div id="log"></div>
    <pre>Zero</pre>
    <div class="frame" data-expected-height="48">
      <div class="row" style="height:0%" data-expected-height="48">
        <div data-expected-height="48"><div class="content"></div></div>
      </div>
    </div>
    <pre>Double</pre>
    <div class="frame" data-expected-height="48">
      <div class="row" style="height:200%" data-expected-height="48">
        <div data-expected-height="48"><div class="content"></div></div>
      </div>
    </div>
    <div class="frame" data-expected-height="0">
      <div class="row vertical" style="height:0%" data-expected-height="0">
        <div data-expected-height="48"><div class="content"></div></div>
      </div>
    </div>
    <div class="frame" data-expected-height="300">
      <div class="row vertical" style="height:50%" data-expected-width="96" data-expected-height="300">
        <div data-expected-height="48"><div class="content"></div></div>
      </div>
    </div>
    <script>
      document.body.offsetLeft;
      document.body.classList.add("fit");
      checkLayout('.frame');
    </script>"#;

#[test]
fn a_body_class_changes_the_flex_height_basis_in_both_writing_modes() {
    let run = fixture(AUTO, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.calls, run.reading.harness_tests), (1, 4));
    assert_eq!((run.reading.elements, run.reading.expectations), (12, 13));
    let html = run.html.unwrap();
    assert!(html.contains("body.fit>.frame{height:auto!important}"));
    assert!(html.contains(r#"classList.add("fit")"#));
    let changed = AUTO.replace("height:48px", "height:37px");
    assert!(matches!(fixture(&changed, "", HARNESS).outcome, Outcome::Differs(d) if d.got == "37"));
    let quarter = AUTO.replace("height:50%", "height:25%");
    assert!(
        matches!(fixture(&quarter, "", HARNESS).outcome, Outcome::Differs(d) if d.got == "150")
    );
}

#[test]
fn a_body_class_may_change_only_the_height_basis_of_each_checked_flex_box() {
    for page in [
        AUTO.replace("height:auto", "height:auto!important"),
        AUTO.replace("height:auto", "height:auto; width:auto"),
        AUTO.replace("height:auto", "height:80px"),
        AUTO.replace("height:160px", "height:100%"),
        AUTO.replace("height:160px", "height:160px; block-size:80px"),
        AUTO.replace(".fit .frame", ".fit .frame, .fit .content"),
        AUTO.replace(".fit .frame", ".fit .frame, .fit .row::before"),
        AUTO.replace("class=\"frame\"", "class=\"frame\" style=\"height:96px\""),
        AUTO.replace(
            "classList.add(\"fit\")",
            "classList.add(\"fit\", \"other\")",
        ),
        AUTO.replace("offsetLeft;", "offsetLeft; done();"),
        AUTO.replace("'.frame'", "'.row'"),
        AUTO.replace("<div id=\"log\">", "<body class=\"fit\"><div id=\"log\">"),
    ] {
        refuse(&page, "", "script");
    }
    for page in [
        AUTO.replace("display:flex", "display:block"),
        AUTO.replace("height:50%", "height:50px"),
        AUTO.replace("height:200%", "height:200px"),
        AUTO.replace("<pre>", r#"<pre data-expected-height="13">"#),
        AUTO.replace("<div class=\"row\"", "<div></div><div class=\"row\""),
    ] {
        refuse(&page, "", "flex relayout context");
    }
}
