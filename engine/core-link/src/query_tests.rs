use super::material_sp;

#[test]
fn only_named_text_selects_material_samples() {
    let samples = |node| {
        let source = format!("component App:\n  state flag = true\n  view:\n    {node}\n");
        material_sp(&contract::compile(&source).unwrap())
    };
    for node in [
        r#"text "a""#,
        r#"text "a" font-size=16"#,
        r#"text "a" font-size="1rem""#,
    ] {
        assert_eq!(samples(node), "0", "{node}");
    }
    for node in [
        r#"h1 "a""#,
        r#"text "a" font="-exact-title1""#,
        r#"text "a" font-size="min(-exact-title1, 32px)""#,
        r#"text "a" font-size=(flag ? "-exact-caption2" : "12px")"#,
    ] {
        assert_eq!(samples(node), "11,12,14,16,20,22,24,28,32,36,44", "{node}");
    }
}

#[test]
fn rounded_clips_require_both_a_clip_and_corners_on_its_owner() {
    let selects = |node: &str| {
        let source =
            format!("component App:\n  state r = 12\n  view:\n    {node}:\n      text \"Row\"\n");
        exact_core_link::plan_uses_android_rounded_clips(&contract::compile(&source).unwrap())
    };
    assert!(!selects("box"));
    assert!(!selects("box border-radius=12"));
    assert!(!selects(r#"box border-radius=12 overflow="visible""#));
    assert!(!selects("scroll height=80"));
    for radius in ["0", r#""0px""#, r#""0%""#, r#""0.0em""#, r#""0rem""#] {
        let node = format!("scroll height=80 border-radius={radius}");
        assert!(!selects(&node), "{node}");
    }
    assert!(selects(r#"scroll height=80 border-radius="0.5%""#));
    assert!(!selects(r#"box overflow="hidden""#));
    assert!(selects(r#"box border-radius=12 overflow="hidden""#));
    assert!(selects("scroll height=80 border-top-left-radius=r"));
}
