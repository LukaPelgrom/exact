use super::*;
use crate::seeds::HARNESS;

pub(crate) const GRID: &str = r#"<style>
    body {line-height:24px}
    #t {display:grid}
    .short::first-line {line-height:8px}
    .short::first-letter {line-height:19px}
    .raised::first-letter {line-height:37px}
    .raised::first-letter {line-height:56px}
    </style>
    <div id="t" data-expected-height="99">
      <div class="short" data-expected-height="19">Orange apple.</div>
      <div class="raised" data-expected-height="56">Pear</div>
      <div data-expected-height="24">Plum</div>
    </div>"#;

#[test]
fn first_line_and_letter_set_separate_line_metrics_in_grid_items() {
    admit(GRID, CHECK);
    let stale = GRID.replace("56px", "32px");
    let result = fixture(&stale, CHECK, HARNESS);
    assert!(matches!(result.outcome, Outcome::Differs(d) if d.got == "75"));
}

#[test]
fn first_letter_stops_at_flex_and_grid_containers() {
    for display in ["flex", "inline-flex", "grid", "inline-grid"] {
        let page = format!(
            r#"<style>
              body {{line-height:24px}}
              .row {{display:{display}}}
              .row::first-line {{line-height:72px}}
              .row::first-letter, #t::first-letter {{line-height:96px}}
            </style>
            <div id="t"><div class="row"><div data-expected-height="24">Orange apple.</div></div>
              <div data-expected-height="24">Plain label.</div>
              <div class="row" data-expected-height="24">Anonymous item.</div>
            </div>"#
        );
        admit(&page, CHECK);
        refuse(
            &page.replace("#t::first-letter", "#t::first-line"),
            CHECK,
            "first line context",
        );
        refuse(
            &page.replace("<div class=\"row\"><div", "<div><div"),
            CHECK,
            "first line context",
        );
    }
}

#[test]
fn first_line_sizes_follow_the_winning_rule_for_each_subject() {
    let grid = r#"<style>
        #t {display:grid}
        #t > div, .short::first-line {line-height:31px}
        div.short::first-line {line-height:12px}
        .short::first-letter {line-height:7px}
        .tall::first-letter {line-height:43px !important}
        #t .tall::first-letter {line-height:9px}
        </style>
        <div id="t">
          <div class="short" data-expected-height="12">A.</div>
          <div class="tall" data-expected-height="43">B.</div>
          <div data-expected-height="31">C.</div>
        </div>"#;
    let run = fixture(grid, CHECK, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.elements, run.reading.expectations), (3, 3));
    let reading = run.html.unwrap();
    assert!(reading.contains(">A.</div>") && reading.contains(">B.</div>"));
    let flex = grid
        .replace("display:grid", "display:flex")
        .replace("height=\"12\"", "height=\"43\"")
        .replace("height=\"31\"", "height=\"43\"");
    admit(&flex, CHECK);
}

#[test]
fn first_line_heights_require_enough_width_for_every_word() {
    let word = "W".repeat(24);
    let full = format!(
        r#"<style>#t {{display:grid}} #t::first-line {{line-height:40px}}</style>
           <div id="t" data-expected-height="36">
              <div>{word} {word}</div><div>{word}</div>
           </div>"#
    );
    admit(&full, CHECK);
    refuse(
        &full.replace("display:grid", "display:flex"),
        CHECK,
        "first line wrapping",
    );
    refuse(
        &full.replacen(&word, &format!("{word}W"), 1),
        CHECK,
        "first line wrapping",
    );
}

#[test]
fn first_line_checks_cannot_read_glyph_widths_or_the_outer_line() {
    for attr in [
        "data-expected-width",
        "data-expected-client-height",
        "data-offset-y",
    ] {
        refuse(
            &GRID.replace("data-expected-height", attr),
            CHECK,
            "first line geometry",
        );
    }
    let wrapper = format!(r#"<div data-expected-height="99">{GRID}</div>"#);
    refuse(&wrapper, CHECK, "first line geometry");
    for text in [
        "&#12;Orange",
        "&#201;tude",
        ".Apple",
        "A<div>B</div>",
        "A<span>B</span>",
    ] {
        refuse(
            &GRID.replace("Orange apple.", text),
            CHECK,
            "first line context",
        );
    }
}

#[test]
fn first_line_cascades_exclude_edits_and_other_formatting_contexts() {
    for rule in [
        "html {line-height:18px}",
        "#t {width:30px}",
        "#t {padding:16px}",
        "#t {font-size:18px}",
        "#t {font-family:monospace}",
        "#t::before {content:'';display:block}",
        "#t:last-child {line-height:26px}",
        "div[class] {line-height:26px}",
        "body::first-line {line-height:21px}",
    ] {
        refuse(
            &format!("<style>{rule}</style>{GRID}"),
            CHECK,
            "first line context",
        );
    }
    let script = "<script>t.style.width = '80px'; checkLayout('#t')</script>";
    refuse(GRID, script, "first line context");
    for log in [
        "<div id=log>Text</div>",
        "<div id=log class=short></div>",
        "<style id=log></style>",
        "<div id=log data-note=''></div>",
    ] {
        refuse(&format!("{log}{GRID}"), CHECK, "first line context");
    }
    refuse(
        &GRID.replace("line-height:56px", "font-size:56px"),
        CHECK,
        "first line declaration",
    );
    for value in ["1.5em", "28.5px", "normal"] {
        refuse(&GRID.replace("56px", value), CHECK, "first line height");
    }
}
