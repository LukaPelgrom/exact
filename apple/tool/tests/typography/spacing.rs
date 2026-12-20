use super::*;
fn texts() -> Vec<(String, f64)> {
    let profile: Value = serde_json::from_str(include_str!("letter-oracle.json")).unwrap();
    let cases: Vec<_> = profile["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["text"].as_str().unwrap().to_string(),
                r["units"].as_f64().unwrap(),
            )
        })
        .collect();
    assert!(
        cases.len() >= 7,
        "the browser corpus must retain every native character case"
    );
    cases
}
#[test]
fn letter_spacing_admits_numeric_pixels_and_names_other_forms() {
    for value in ["2", "-1", "0", "\"2px\"", "\"normal\""] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    text \"A\" letter-spacing={value}\n"
        ))
        .unwrap();
        assert!(
            exact_apple_tool::selection::style_refusals(&plan).is_empty(),
            "{value}"
        );
    }
}
#[test]
fn spacing_frontend_names_the_property_for_an_unknown_keyword() {
    let error =
        contract::compile("component App\n  view\n    text \"A\" letter-spacing=\"normally\"\n")
            .unwrap_err();
    assert!(format!("{error:?}").contains("letter-spacing"), "{error}");
}
fn fixture() -> String {
    let mut s=String::from("routes nav\n  home \"/\"\nstyle Kern\n  letter-spacing=2\nstyle Empty\n  flex-shrink=0\ncomponent App\n  state stage = 0\n  action advance\n    stage = stage + 1\n  view\n    column align-items=\"start\"\n      button press=advance testId=\"advance\"\n        text \"Next\"\n");
    for (i, (text, _)) in texts().iter().enumerate() {
        let text = text.replace('\n', "\\n");
        s+=&format!("      text \"{text}\" font-size=24 line-height=\"32px\" white-space=\"pre-line\" letter-spacing=(stage == 0 ? 2 : stage == 1 ? -1 : 0) testId=\"k{i}\"\n");
    }
    s+="      text \"AAAA\" font-size=24 line-height=\"32px\" class=(stage == 0 ? Kern : Empty) testId=\"remove-kern\"\n      column class=(stage == 0 ? Kern : Empty)\n        text \"AAAA\" font-size=24 line-height=\"32px\" testId=\"inherited-kern\"\n";
    s += "      text \"AAAA\" font-size=24 line-height=\"32px\" letter-spacing=\"2px\" testId=\"px-kern\"\n";
    s
}
#[test]
fn spacing_fixture_compiles() {
    contract::compile(&fixture()).unwrap();
}
#[test]
#[ignore = "reads attributed kern, measured widths and pixels from independent UIKit labels"]
fn spacing_presented() -> Result<()> {
    super::type_support::presented(
        "letter-spacing",
        fixture(),
        |stage| {
            let spacing = if stage == 0 {
                2.
            } else if stage == 1 {
                -1.
            } else {
                0.
            };
            let mut cases = vec![];
            for (i, (text, units)) in texts().iter().enumerate() {
                cases.push((format!("k{i}"),json!({"text":text,"size":24,"weight":null,"alignment":4,"lineHeight":32,"geometry":true,"kern":spacing,"trackingDelta":units*spacing})));
            }
            for id in ["remove-kern", "inherited-kern"] {
                cases.push((id.into(),json!({"text":"AAAA","size":24,"weight":null,"alignment":4,"lineHeight":32,"geometry":true,"kern":if stage==0{2.}else{0.},"trackingDelta":if stage==0{8.}else{0.}})));
            }
            cases.push(("px-kern".into(),json!({"text":"AAAA","size":24,"weight":null,"alignment":4,"lineHeight":32,"geometry":true,"kern":2,"trackingDelta":8})));
            cases
        },
        &[("kerning-dropped", "kerning")],
        |row| {
            let mut failed = vec![];
            if !matches!((row["kern"].as_f64(),row["expectedKern"].as_f64()),(Some(a),Some(b)) if (a-b).abs()<1e-6)
            {
                failed.push("kerning".into());
            }
            for field in ["labelTrackingDelta", "kernelTrackingDelta"] {
                if !matches!((row[field].as_f64(),row["expectedTrackingDelta"].as_f64()),(Some(a),Some(b)) if (a-b).abs() <= WIDTH_TOLERANCE)
                {
                    failed.push(format!("browser-tracking {field}"));
                }
            }
            failed
        },
        (texts().len() + 3) * 3 * 4 * 2,
    )
}
