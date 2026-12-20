use super::*;
use crate::seeds::HARNESS;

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
