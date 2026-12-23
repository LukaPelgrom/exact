use super::*;
use crate::seeds::HARNESS;

pub(crate) const CHANGE: &str = r#"<div style="display:flex;width:127px">
    <input id="t" style="position:relative;flex:1;width:0;height:20px"
        data-expected-width="127" data-expected-height="26"></div>
    <script>test(function() {
        document.body.offsetTop;
        document.getElementById('t').value = 'word';
        checkLayout('#t');
    });</script>"#;

#[test]
fn a_value_edit_after_layout_keeps_the_flexed_input_size() {
    let run = fixture(CHANGE, "", HARNESS);
    assert!(matches!(run.outcome, Outcome::Matched), "{:?}", run.outcome);
    assert_eq!((run.reading.harness_tests, run.reading.calls), (2, 1));
    assert_eq!((run.reading.elements, run.reading.expectations), (1, 2));
    assert!(run
        .html
        .unwrap()
        .contains("document.getElementById('t').value = 'word';"));
    let smaller = CHANGE.replace("width:127px", "width:97px");
    assert!(matches!(fixture(&smaller, "", HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "97"));
    let fixed = CHANGE.replace("flex:1;width:0", "flex:none;width:20px");
    assert!(matches!(fixture(&fixed, "", HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "28"));

    let intrinsic = CHANGE
        .replace("<input", "<input size=9")
        .replace("flex:1;width:0", "flex:none")
        .replace(r#"width="127""#, r#"width="76""#);
    admit(&intrinsic, "");
}

#[test]
fn punctuation_in_a_field_value_stays_inside_the_literal() {
    let input = CHANGE.replace("'word'", "'a; } checkLayout(0); &#34;'");
    admit(&input, "");
    refuse(
        &input.replace("&#34;'", "&#34;'; checkLayout(0)"),
        "",
        "script",
    );
}

#[test]
fn the_implicit_test_name_must_differ_from_the_titled_checker_name() {
    let titled = CHANGE.replace("<input", "<input title='Count'");
    admit(&format!("<title>#t 1</title>{titled}"), "");
    refuse(&format!("<title>#t 1: Count</title>{titled}"), "", "script");
}

#[test]
fn a_field_edit_must_check_the_same_native_input_once() {
    for edit in [
        CHANGE.replace("document.body.offsetTop;", ""),
        CHANGE.replace("'word'", "other.value"),
        CHANGE.replace(".value =", ".value +="),
        CHANGE.replace(".value =", ".size ="),
        CHANGE.replace("'word';", "'word'; document.body.offsetTop;"),
        CHANGE.replace("checkLayout('#t')", "checkLayout('input')"),
        CHANGE.replace("checkLayout('#t')", "checkLayout('#t'); checkLayout('#t')"),
        CHANGE.replace("id=\"t\"", "id=\"u\""),
        CHANGE.replace("<input", "<input id=t><input"),
        CHANGE
            .replace("<input", "<textarea")
            .replace("></div>", "></textarea></div>"),
        CHANGE.replace(
            "display:flex",
            "display:inline-block;vertical-align:top;height:50px",
        ),
        format!("<title>#t 1</title>{CHANGE}"),
        format!("<div id=log></div>{CHANGE}"),
    ] {
        assert!(
            matches!(fixture(&edit, "", HARNESS).outcome, Outcome::Unsupported(_)),
            "{edit}"
        );
    }
}

#[test]
fn native_text_fields_use_their_column_count_before_flexing() {
    let row = r#"<div id="t" style="display:flex;align-items:flex-start;width:500px">
        <input size="9" data-expected-width="76" data-expected-height="21">
        <textarea cols="40" data-expected-width="344" data-expected-height="36"></textarea>
        </div>"#;
    admit(row, CHECK);
    let defaults = row
        .replace(r#"size="9""#, r#"size="0""#)
        .replace(r#"cols="40""#, "")
        .replace(r#"width="76""#, r#"width="153""#)
        .replace(r#"width="344""#, r#"width="183""#);
    admit(&defaults, CHECK);
    let shorter = row.replace(r#"cols="40""#, r#"cols="39""#);
    assert!(matches!(fixture(&shorter, CHECK, HARNESS).outcome,
        Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == "335"));
}

#[test]
fn the_field_maximum_clamps_the_flexed_size_after_shrinking() {
    for (field, end, uncapped, narrow) in [
        ("input size", "", "179", "57"),
        ("textarea cols", "</textarea>", "189", "69"),
    ] {
        let row = format!(
            r#"<div id="t" style="display:flex;align-items:flex-start;width:300px">
            <{field}="60" style="min-width:0;max-width:100px;box-sizing:border-box"
                data-expected-width="100">{end}
            <div style="min-width:0" data-expected-width="200"><div style="width:300px;height:10px"></div></div>
            </div>"#
        );
        admit(&row, CHECK);
        for (edit, width) in [
            (row.replace("max-width:100px;", ""), uncapped),
            (row.replace(r#"="60""#, r#"="8""#), narrow),
        ] {
            assert!(matches!(fixture(&edit, CHECK, HARNESS).outcome,
                Outcome::Differs(d) if d.attribute == "data-expected-width" && d.got == width));
        }
    }
}

#[test]
fn a_flex_field_requires_native_text_metrics_and_local_box_sizes() {
    let row = r#"<div id="t" style="display:flex;width:300px">
        <textarea cols="6" data-expected-width="71"></textarea></div>"#;
    admit(row, CHECK);
    for edit in [
        row.replace("cols=", "rows="),
        row.replace('6', "65536"),
        row.replace('6', "+6"),
        row.replace("></textarea>", ">text</textarea>"),
        row.replace("cols=", r#"style="font-size:10px" cols="#),
        row.replace("cols=", r#"style="border-spacing:2em" cols="#),
        row.replace("display:flex", "display:block"),
        row.replace("display:flex", "display:flex;flex-direction:column"),
        row.replace("display:flex", "display:flex;align-items:baseline"),
        row.replace("data-expected-width", "data-expected-client-width"),
        row.replace("data-expected-width", "data-offset-x"),
    ] {
        assert!(
            matches!(
                fixture(&edit, CHECK, HARNESS).outcome,
                Outcome::Unsupported(_)
            ),
            "{edit}"
        );
    }
}
