use crate::{boot, compare, compile_both_source, find_by_test_id, Outcome, PropId};

#[test]
fn prop_fed_literal_attributes_match_inline() {
    for (name, ty, value, body, refusal) in [
        (
            "aria-hidden",
            "string",
            r#""false""#,
            "text id testId=id aria-hidden=value",
            None,
        ),
        (
            "aria-pressed",
            "string",
            r#""mixd""#,
            "text id testId=id aria-pressed=value",
            Some("lower-attr-value"),
        ),
        (
            "hover",
            "number",
            "0.5",
            "text id testId=id\n      :hover\n        opacity=value",
            None,
        ),
        (
            "loading",
            "string",
            r#""lazy""#,
            "column\n      image \"/sample.png\" loading=value testId=id",
            None,
        ),
        (
            "intersect-margin",
            "string",
            r#""20px""#,
            "text id testId=id intersect-margin=value",
            None,
        ),
        (
            "glassGroup",
            "number",
            "4",
            "column glassGroup=value testId=id",
            None,
        ),
        (
            "negative glassGroup",
            "number",
            "-2",
            "column glassGroup=value testId=id",
            Some("lower-attr-value"),
        ),
        (
            "image src",
            "string",
            r#""symbol:gear""#,
            "column\n      image value testId=id",
            None,
        ),
        (
            "backgroundMaterial",
            "string",
            r#""nope""#,
            "column testId=id backgroundMaterial=value",
            Some("lower-attr-value"),
        ),
        (
            "markup",
            "string",
            r#""nope""#,
            "text id testId=id markup=value",
            Some("lower-attr-value"),
        ),
    ] {
        let source = format!("component App\n  view\n    column\n      Badge(id=\"a\", value={value})\n      Badge(id=\"b\", value={value})\ncomponent Badge\n  props\n    id: string\n    value: {ty}\n  view\n    {body}\n");
        let pair = compile_both_source(&source).unwrap();
        match (&pair.0, &pair.1, refusal) {
            (Outcome::Accepted(compiled), Outcome::Accepted(_), None) => {
                assert!(compiled.component_uses.is_empty(), "{name}");
                if name == "image src" {
                    let runner = boot(compiled.redecode().unwrap()).unwrap();
                    for id in ["a", "b"] {
                        let node = runner
                            .kernel()
                            .node(find_by_test_id(&runner, id).unwrap())
                            .unwrap();
                        assert_eq!(node.props.str(PropId::ImageSource), Some("symbol:settings"));
                    }
                }
            }
            (Outcome::Refused(a), Outcome::Refused(b), Some(id)) => {
                assert_eq!((*a, *b), (id, id), "{name}");
            }
            _ => panic!("{name} has unexpected admission"),
        }
        compare(name, pair, &[]).unwrap();
    }
}

#[test]
fn shared_admission_checks_constant_derives() {
    for (row, value) in [
        ("margin-top", "nope"),
        ("color", "not-a-color"),
        ("aria-pressed", "mixd"),
    ] {
        let source = format!(
            "component App\n  view\n    column\n      Badge()\n      Badge()\n\
             component Badge\n  derive styled = {value:?}\n  view\n    text \"Badge\" {row}=styled\n"
        );
        assert!(
            matches!(
                compile_both_source(&source).unwrap(),
                (
                    Outcome::Refused("lower-attr-value"),
                    Outcome::Refused("lower-attr-value")
                )
            ),
            "{row}"
        );
    }
}
