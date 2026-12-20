use super::*;
use crate::seeds::{fixture_files, HARNESS};

fn checked(doctype: &str, page: &str) -> crate::Run {
    crate::evaluate(
        &format!("{doctype}{HARNESS}{page}{CHECK}"),
        "flex.html",
        &fixture_files(),
        &crate::Font::read(None).unwrap(),
        |_| true,
    )
}

const COLUMN: &str = r#"<style>
    .column {display:flex;flex-direction:column}
    .column > div {flex:none}
    </style>
    <div style="height:180px">
        <div id="t" class="column">
            <div style="height:50%" data-expected-height="0"></div>
            <div style="min-height:50%;height:12px" data-expected-height="12"></div>
            <div style="max-height:50%;height:105px" data-expected-height="105"></div>
            <div style="flex:0 0 25%" data-expected-height="0"></div>
        </div>
    </div>"#;

#[test]
fn an_auto_height_flex_column_stops_the_quirks_percentage_walk() {
    for mode in ["", "<!doctype quirks>"] {
        let run = checked(mode, COLUMN);
        assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
        assert_eq!(run.reading.expectations, 4);
        let reading = run.html.unwrap();
        assert_eq!(
            scraper::Html::parse_document(&reading).quirks_mode,
            scraper::Html::parse_document(COLUMN).quirks_mode
        );
        let definite = COLUMN.replace("display:flex", "display:flex;height:120px");
        assert!(matches!(checked(mode, &definite).outcome, Outcome::Differs(d) if d.got == "60"));
        let resized = definite
            .replacen(r#"height="0""#, r#"height="60""#, 1)
            .replace(r#"height="12""#, r#"height="60""#)
            .replace(r#"height="105""#, r#"height="60""#)
            .replace(r#"height="0""#, r#"height="30""#);
        assert!(matches!(checked(mode, &resized).outcome, Outcome::Matched));
    }
}

pub(crate) const RATIO: &str = r#"<p>Two items</p><div id="t" style="height:240px">
        <div style="display:flex" data-expected-height="40">
            <canvas width="4" height="2" style="width:80px;height:50%" data-expected-height="40"></canvas>
            <div style="width:30px;height:100%" data-expected-height="0"></div>
        </div></div>"#;

#[test]
fn a_replaced_items_ratio_supplies_an_unresolved_cross_size() {
    let run = checked("", RATIO);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    let square = RATIO.replace(r#"width="4""#, r#"width="2""#);
    assert!(matches!(checked("", &square).outcome, Outcome::Differs(d) if d.got == "80"));
}

pub(crate) const LIMITS: &str = r#"<div id="t" style="display:flex;width:180px" data-expected-height="80">
        <canvas width="6" height="3" style="width:80px;height:80px;max-height:50%" data-expected-height="40"></canvas>
        <canvas width="6" height="3" style="width:48px;height:5px;min-height:25%" data-expected-height="20"></canvas>
        <canvas width="6" height="3" style="width:32px;height:75%;max-height:50%" data-expected-height="16"></canvas>
    </div>"#;

#[test]
fn percentage_bounds_on_replaced_items_use_the_final_flex_line_in_quirks_mode() {
    let run = checked("", LIMITS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!(run.reading.expectations, 4);
    assert!(
        matches!(checked("<!doctype html>", LIMITS).outcome, Outcome::Differs(d) if d.got == "80")
    );
    let wrapped = LIMITS
        .replace("width:180px", "width:112px;flex-wrap:wrap")
        .replace(r#"height="80""#, r#"height="96""#)
        .replace(r#"height="20""#, r#"height="5""#)
        .replace(r#"height="16""#, r#"height="8""#);
    let run = checked("<!doctype quirks>", &wrapped);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
}

#[test]
fn a_wrapped_row_keeps_the_container_basis_only_for_the_preferred_height() {
    let row = r#"<div id="t" style="display:flex;flex-wrap:wrap;width:120px;height:156px;column-gap:20px;row-gap:4px">
        <canvas width="4" height="4" style="width:70px;height:25%;min-height:50%"
            data-expected-bounding-client-rect-height="42.5"></canvas>
        <div style="width:40px;height:60px"></div></div>"#;
    for limit in ["height:25%;min-height:50%", "height:80px;max-height:50%"] {
        let page = row.replace("height:25%;min-height:50%", limit);
        let run = checked("", &page);
        assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
        assert!(matches!(
            checked("<!doctype html>", &page).outcome,
            Outcome::Differs(d) if d.got == "78"
        ));
    }
    let preferred = row.replace("min-height:50%", "max-height:99%");
    assert!(matches!(checked("", &preferred).outcome, Outcome::Differs(d) if d.got == "39"));
}

#[test]
fn quirks_checks_exclude_other_height_bases_and_case_folding() {
    for page in [
        COLUMN.replace("display:flex", "display:block"),
        COLUMN.replace("display:flex", "display:flex;contain:size"),
        COLUMN.replace("flex:none", "flex:none;contain:strict"),
        COLUMN.replace("class=\"column\"", "class=\"Column\""),
        COLUMN.replace(".column", ".Column"),
        COLUMN.replace("height:180px", "height:50%"),
        COLUMN.replace("data-expected-height", "data-offset-y"),
        COLUMN.replace("display:flex", "display:flex;writing-mode:vertical-rl"),
        COLUMN.replace("height:50%", "height:calc(20% + 2px)"),
        COLUMN.replace(
            "class=\"column\"",
            "class=\"column\" data-expected-client-height=\"0\"",
        ),
        format!(r#"<div id="log" style="height:10px"></div>{COLUMN}"#),
        format!(r#"<style>[id] {{height:120px}}</style>{COLUMN}"#),
        format!("<style>.column::before {{content:''}}</style>{COLUMN}"),
        format!("<style>body {{height:120px}}</style>{COLUMN}"),
        format!("<style>body > div:last-child {{height:120px}}</style>{COLUMN}"),
        format!("{COLUMN}</span>"),
    ] {
        let run = checked("", &page);
        assert!(
            matches!(run.outcome, Outcome::Unsupported(_)),
            "{:?} for {page}",
            run.outcome
        );
    }
    assert!(matches!(
        checked("<!doctype other>", COLUMN).outcome,
        Outcome::Unsupported(reason) if reason == "quirks mode"
    ));
}

#[test]
fn only_a_lone_semicolon_at_stylesheet_eof_can_be_discarded() {
    let page = COLUMN.replace("</style>", "; \n</style>");
    assert!(matches!(checked("", &page).outcome, Outcome::Matched));
    for extra in [
        "; div { height:7px }",
        "; {}",
        "; @media (width = 800px) {}",
        ";;",
    ] {
        let page = COLUMN.replace("</style>", &format!("{extra}</style>"));
        assert!(
            matches!(checked("", &page).outcome, Outcome::Unsupported(_)),
            "{extra}"
        );
    }
}

pub(crate) const WRAPPERS: &str = r#"<style>
    .row {display:flex;border:3px solid}
    .row .box {display:inline-block;vertical-align:top;width:36px}
    </style>
    Two automatic blocks
    <div style="height:130px"><div class="row"><div><div><div>
        <div class="box" id="t" style="height:50%;min-height:7px" data-expected-height="36"></div>
        <div class="box" style="height:72px"></div>
    </div></div></div></div></div>"#;

#[test]
fn a_stretched_item_supplies_the_final_percentage_height_through_auto_blocks() {
    let run = checked("<!doctype quirks>", WRAPPERS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    let taller = WRAPPERS.replace("height:72px", "height:96px");
    assert!(matches!(checked("", &taller).outcome, Outcome::Differs(d) if d.got == "48"));
    let full = WRAPPERS.replace("height:50%", "height:100%");
    assert!(matches!(checked("", &full).outcome, Outcome::Differs(d) if d.got == "72"));
    let direct = WRAPPERS
        .replace("<div><div><div>", "<div>")
        .replace("</div></div></div>", "</div>");
    assert!(matches!(checked("", &direct).outcome, Outcome::Matched));
}

#[test]
fn the_unmeasured_space_cannot_choose_a_line_or_a_checked_width() {
    for page in [
        WRAPPERS.replace("width:36px", "width:480px"),
        WRAPPERS.replace("top", "baseline"),
        WRAPPERS.replace("display:flex", "display:flex;align-items:start"),
        WRAPPERS.replace("height:72px", "height:8px"),
        WRAPPERS.replace("height:130px", "height:130px;width:48px"),
        WRAPPERS.replace("height:130px", "height:130px;font-size:40px"),
        WRAPPERS.replace("<div><div><div>", "<div><div style='padding:2px'><div>"),
        WRAPPERS.replace("<div><div><div>", "<div><div>text<div>"),
        WRAPPERS.replace(
            "<div><div><div>",
            "<div><div><div data-expected-width='72'>",
        ),
        WRAPPERS.replace("class=\"row\"", "class=\"row\" data-expected-height=\"78\""),
    ] {
        let run = checked("", &page);
        assert!(
            matches!(run.outcome, Outcome::Unsupported(_)),
            "{:?} for {page}",
            run.outcome
        );
    }
}
