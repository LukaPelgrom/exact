use super::*;
use crate::seeds::HARNESS;

#[test]
fn flex_button_gaps_separate_items_and_exclude_the_edges() {
    let column = r#"<button id="t" style="display:flex;flex-direction:column;width:131px;
            row-gap:11px;border:2px solid;padding:4px 7px"
            data-expected-width="131" data-expected-height="63">
        <span style="height:13px" data-expected-width="113"></span>
        <div style="height:27px"></div></button>"#;
    admit(column, CHECK);
    let larger = column.replace("row-gap:11px", "row-gap:18px");
    assert!(matches!(fixture(&larger, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-height" && d.got == "70"));

    let row = r#"<button id="t" style="display:flex;column-gap:9px;border:3px solid;padding:2px 4px"
        data-expected-width="73" data-expected-height="22">
        <span style="width:16px;height:9px"></span><div style="width:34px;height:12px"></div></button>"#;
    admit(row, CHECK);
    admit(
        &row.replace("display:flex", "display:flex;width:fit-content"),
        CHECK,
    );
    let wider = row.replace("width:34px", "width:40px");
    assert!(matches!(fixture(&wider, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "79"));
}

#[test]
fn an_empty_button_fits_its_padding_and_border() {
    for display in ["flex", "grid"] {
        let button = format!(
            r#"<button id="t" style="display:{display};gap:91px;width:max-width"
                data-expected-width="16" data-expected-height="6"></button>"#
        );
        admit(&button, CHECK);
        let padded = button.replace("gap:91px", "gap:91px;padding:0 13px 0 40px;border:0");
        assert!(matches!(fixture(&padded, CHECK, HARNESS).outcome,
            Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "53"));
    }
    admit(
        r#"<button id="t" style="display:flex;border-right:5px solid;padding-top:4px"
            data-expected-width="19" data-expected-height="9"></button>"#,
        CHECK,
    );
}

#[test]
fn button_geometry_requires_known_edges_and_stable_contents() {
    let grid = r#"<button id="t" style="display:grid;grid-template-columns:18px 51px;column-gap:4px"
        data-expected-width="89" data-expected-height="6"></button>"#;
    admit(grid, CHECK);
    for page in [
        grid.replace("18px 51px", "3em"),
        grid.replace("4px", "1em"),
        grid.replace("display:grid", "display:grid;padding:1em"),
        grid.replace("display:grid", "display:grid;font-size:14px"),
        grid.replace("></button>", ">anonymous</button>"),
        grid.replace("></button>", "><span><div></div></span></button>"),
        grid.replace("data-expected-width", "data-offset-x"),
        grid.replace("button", "textarea"),
        format!("<div>{grid}</div>"),
        format!("<div id=log></div>{grid}"),
        format!("<style>button::before{{display:block;content:''}}</style>{grid}"),
    ] {
        refuse(&page, CHECK, "form control");
    }
    refuse(
        r#"<div id="t" style="display:inline-block;vertical-align:top;width:50px;height:40px">
            <button style="width:30px;height:10px" data-expected-width="30"></button></div>"#,
        CHECK,
        "form control",
    );
    refuse(
        grid,
        "<script>t.style.width = '80px'; checkLayout('#t')</script>",
        "form control",
    );
}

#[test]
fn grid_button_labels_keep_the_native_font_in_fixed_columns() {
    let grid = r#"<button id="t" style="display:grid;grid-template-columns:41px 83px;
            column-gap:9px;border:2px solid" data-expected-width="149">
        <span style="border:1px solid;box-sizing:border-box" data-expected-width="41">A longer label</span>
        <span data-expected-width="83">other</span></button>"#;
    let run = fixture(grid, CHECK, HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    admit(
        &grid.replace("display:grid", "display:grid;inline-size:fit-content"),
        CHECK,
    );
    assert_eq!(run.reading.expectations, 3);
    let reading = run.html.unwrap();
    let button = reading
        .split_once("<button ")
        .unwrap()
        .1
        .split_once("</button>")
        .unwrap()
        .0;
    assert!(button.contains(">A longer label</span>"));
    assert!(!button.contains("font-") && !button.contains("line-height"));
    let moved = grid.replace("41px 83px", "51px 73px");
    assert!(matches!(fixture(&moved, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "51"));
}

#[test]
fn native_button_text_cannot_determine_a_checked_size() {
    let label = r#"<button id="t" style="display:grid;grid-template-columns:50px">
        <div data-expected-width="50">This label can occupy several lines</div>
        <span data-expected-width="50">Next row</span></button>"#;
    admit(label, CHECK);
    for page in [
        label.replace("grid-template-columns:50px", ""),
        label.replace("grid-template-columns:50px", "grid-template-columns:auto"),
        label.replace("display:grid;grid-template-columns:50px", "display:flex"),
        label.replace("data-expected-width", "data-expected-height"),
        label.replace("id=\"t\"", "id=\"t\" data-expected-height=\"6\""),
        label.replace("<div ", "<div style='padding:1em' "),
        label.replace("<div ", "<div style='width:fit-content' "),
        label.replace("Next row", "<span>Nested label</span>"),
        label.replace("Next row", "Next row</span>text<span>"),
    ] {
        refuse(&page, CHECK, "form control");
    }
}

#[test]
fn button_frames_preserve_the_width_keyword_and_publish_the_content_end_baseline() {
    use crate::parity::unit;
    use exact_layout::{LayoutTree, LeafSizing, LengthValue, SizeKeyword};

    for display in ["flex", "grid"] {
        for (width, expected) in [
            ("auto", LengthValue::Auto),
            ("fit-content", LengthValue::Keyword(SizeKeyword::FitContent)),
        ] {
            let source = format!(
                r#"<!doctype html>{HARNESS}<button id="t" style="display:{display};width:{width};height:29px;
                padding-bottom:4px;border-bottom:3px solid" data-expected-width="16"></button>{CHECK}"#
            );
            let html = crate::Html::parse_document(&source);
            let files = crate::seeds::fixture_files();
            let doc = crate::Document::parse(&html, &source, "seed.html", &files).unwrap();
            let case =
                crate::model::convert(&doc, "seed.html", &files, &crate::Font::read(None).unwrap())
                    .unwrap();
            let key = case.nodes[doc.unique_id("t").unwrap()];
            let laid = case.run().unwrap();
            let job = &laid.job;
            let child =
                |id| job.published_child(job.arena().get(id).children.get(0).unwrap().fragment);
            let fragment = job.arena().get(child(child(laid.root)));
            assert_eq!(fragment.node, key);
            assert_eq!(fragment.size.width, unit(16.));
            assert_eq!(fragment.baselines.last, Some(unit(22.)));
            let style = job.tree().style(key);
            assert_eq!(style.size[0], expected);
            assert_eq!(style.leaf_sizing, LeafSizing::Button);
        }
    }
}
