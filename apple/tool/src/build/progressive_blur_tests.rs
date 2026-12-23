use super::*;

fn select(view: &str) -> (Vec<PathBuf>, String) {
    let plan = contract::compile(&format!("component App:\n  view:\n    {view}\n")).unwrap();
    let mut sources = Vec::new();
    let hooks = select_opt_in_hosts(
        &plan,
        Path::new("."),
        false,
        false,
        false,
        &mut sources,
        &core_product::Selected::of(&super::super::BuildAction::Link),
    )
    .unwrap();
    let mut links = String::new();
    hooks.emit(&mut links);
    (sources, links)
}

#[test]
fn only_a_progressive_blur_links_its_source() {
    for (material, selected) in [
        (r#""progressive-blur""#, true),
        (r#""thin""#, false),
        (r#""glass""#, false),
    ] {
        let (sources, links) = select(&format!("column backgroundMaterial={material}"));
        let linked = |name: &str| sources.iter().any(|path| path.ends_with(name));
        assert!(linked("glass/GlassHost.swift"), "{material}");
        assert_eq!(
            linked("glass/ProgressiveBlur.swift"),
            selected,
            "{material}"
        );
        assert_eq!(links.contains("ProgressiveBlur."), selected, "{material}");
    }
}

#[test]
fn material_sources_name_no_private_api() {
    for source in [
        include_str!("../../../glass/GlassHost.swift"),
        include_str!("../../../glass/ProgressiveBlur.swift"),
    ] {
        for private in [
            "CAFilter",
            "retliFAC",
            "variableBlur",
            "NSClassFromString",
            "NSSelectorFromString",
            "setValue(",
        ] {
            assert!(!source.contains(private), "{private}");
        }
    }
}

#[test]
fn a_box_that_scrolls_cannot_fade_its_own_backdrop() {
    let check = |view: &str| {
        let source = format!("component App:\n  view:\n    column height=300:\n      {view}\n");
        let plan = contract::compile(&source).unwrap();
        crate::admit::admit_ios_plan(&plan, Path::new("."), false)
    };
    let blur = r#"backgroundMaterial="progressive-blur""#;
    for scroller in ["scroll height=80", r#"column height=80 overflow-y="auto""#] {
        let refused = check(&format!("{scroller} {blur}")).unwrap_err();
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert_eq!(refused[0].key.as_deref(), Some("host.ios.progressive-blur"));
        assert!(refused[0].guidance.as_ref().unwrap().contains("around"));
        check(&format!(r#"{scroller} backgroundMaterial="thin""#)).unwrap();
    }
    check(&format!(r#"column height=80 overflow="hidden" {blur}"#)).unwrap();
}
