//! Which computed lengths a product refuses because it links no reader for them.
use exact_core_plan::AdmissionSite;

fn compile(value: &str, field: &str, state: &str, store: &str) -> exact_plan::Plan {
    contract::compile(&format!(
        r#"component App:
  state n = 0
  state tag = "a"
{state}  action more:
{store}    n = n + 1
    tag = "calc("
  view:
    column {field}={value}:
      button "More" press=more
"#
    ))
    .unwrap()
}

/// The refusals of each host. A generated product must agree with them.
fn refusals(plan: &exact_plan::Plan) -> Vec<String> {
    let mut gaps = exact_core_link::ProductGaps::default();
    let host = exact_core_plan::AdmissionHost::UIKit;
    let ios = exact_core_link::emit_apple_with_sites(
        plan,
        false,
        false,
        host,
        Some(true),
        false,
        &mut gaps,
    );
    assert!(gaps.other.is_empty());
    let sites: Vec<_> = gaps.paint.iter().map(|(_, site)| *site).collect();
    let (mac, _) = exact_core_link::appkit_presenter_refusals(plan, false);
    let android: Vec<_> = exact_core_link::android_presenter_refusals(plan).collect();
    for (reported, emitted) in [
        (
            &mac,
            exact_core_link::emit_appkit(plan, false, false, true, true),
        ),
        (&android, exact_core_link::emit_android(plan)),
    ] {
        assert_eq!(reported.is_empty(), emitted.is_ok(), "{emitted:?}");
        assert!(reported
            .iter()
            .filter_map(|refusal| refusal.sites.first())
            .eq(&sites));
    }
    assert_eq!(ios.is_ok(), sites.is_empty());
    // An Origin product reads whole calculations with the full style parser.
    assert!(exact_core_link::appkit_presenter_refusals(plan, true)
        .0
        .is_empty());
    exact_core_link::admit_ios(plan, false).unwrap();
    assert!(sites
        .iter()
        .all(|site| matches!(site, AdmissionSite::NodeBinding(..))));
    mac.into_iter().map(|refusal| refusal.message).collect()
}

#[test]
fn a_calculation_without_a_reader_is_refused_at_its_property() {
    let live = "`calc(10vw + ${n}px)`";
    for (field, names) in [
        ("padding-top", "padding-top"),
        ("margin-top", "margin-top"),
        ("max-height", "max-height"),
        ("gap", "column-gap, row-gap"),
        ("line-height", "line-height"),
    ] {
        for value in [live.into(), format!("(n == 0 ? \"24px\" : {live})")] {
            let [message] = &refusals(&compile(&value, field, "", ""))[..] else {
                panic!("{field}={value}")
            };
            assert!(message.ends_with(&format!("for {names}.")), "{message}");
        }
        let repaired = compile("(n == 0 ? \"24px\" : `${n}px`)", field, "", "");
        assert!(refusals(&repaired).is_empty(), "{field}");
    }
    // Two properties that share their code are both located.
    let plan = compile(
        &format!("{live} padding-bottom={live}"),
        "padding-top",
        "",
        "",
    );
    let (mac, _) = exact_core_link::appkit_presenter_refusals(&plan, false);
    assert_eq!(
        mac.iter().map(|refusal| refusal.sites.len()).sum::<usize>(),
        2
    );
    for value in [
        "`calc(10vw + ${sum([n, 8])}px)`",
        "`${n == 0 ? \"min(\" : \"max(\"}${n}px, 10vw)`",
        "`CALC(10vw + ${n}px)`",
        "(n == 0 ? \"calc(10vw + 8px)\" : `calc(10vw + ${n}px)`)",
    ] {
        assert_eq!(
            refusals(&compile(value, "padding-top", "", "")).len(),
            1,
            "{value}"
        );
    }
    // A height links one live pixel term. It has no reader for another unit.
    for value in [
        "`calc(10vw + ${n}rem)`",
        "`${n}vw`",
        "`calc(env(viewport-segment-width 1 0, 17px) + ${n}px)`",
    ] {
        let plan = compile(value, "height", "", "");
        assert_eq!(refusals(&plan).len(), 1, "{value}");
    }
}

/// The condition contains a call, so the values are not a closed choice.
#[test]
fn a_size_the_source_writes_is_linked_whatever_chooses_it() {
    let (small, large) = ("min(1rem, 17px)", "clamp(8px, 10vw, 34px)");
    let choice = format!("tag.length > 8 ? \"{small}\" : \"{large}\"");
    let arms = format!("  derive small = \"{small}\"\n  derive large = \"{large}\"\n");
    for (value, state, store) in [
        (format!("({choice})"), String::new(), String::new()),
        (
            "size".into(),
            format!("  derive size = {choice}\n"),
            "".into(),
        ),
        ("(tag.length > 8 ? small : large)".into(), arms, "".into()),
        (
            "size".into(),
            format!("  state size = \"{large}\"\n"),
            format!("    size = tag.length > 8 ? \"{small}\" : \"24px\"\n"),
        ),
    ] {
        for field in [
            "font-size",
            "line-height",
            "width",
            "height",
            "max-height",
            "margin-top",
            "padding-top",
            "flex-basis",
        ] {
            let plan = compile(&value, field, &state, &store);
            assert_eq!(refusals(&plan), [""; 0], "{field}={value}");
            for links in [
                exact_core_link::emit(&plan),
                exact_core_link::emit_android(&plan),
                exact_core_link::emit_uikit(&plan, false, false, true, false),
                exact_core_link::emit_appkit(&plan, false, false, true, true),
            ] {
                let links = links.unwrap();
                for size in [small, large] {
                    assert!(links.contains(size), "{field}={value} {size}");
                }
            }
        }
    }
}

/// The host's column decides a theme length, and only a literal declaration asks for it.
#[test]
fn a_theme_length_behind_a_call_is_refused_on_apple_hosts() {
    let value = "(tag.length > 8 ? \"space.sm\" : \"space.md\")";
    let plan = compile(value, "padding-top", "", "");
    let (mac, _) = exact_core_link::appkit_presenter_refusals(&plan, false);
    assert_eq!(mac.len(), 1);
    exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap_err();
    exact_core_link::emit_android(&plan).unwrap();
    // An open line height reads the words of literal declarations.
    for (other, refused) in [("20px", 1), ("space.sm", 0)] {
        let value = format!(
            "(tag.length > 8 ? \" space.sm \" : \"20px\"):\n      column line-height=\"{other}\""
        );
        let plan = compile(&value, "line-height", "", "");
        let (mac, _) = exact_core_link::appkit_presenter_refusals(&plan, false);
        assert_eq!(mac.len(), refused, "{other}");
    }
}

#[test]
fn a_calculation_is_followed_through_the_derive_a_length_returns() {
    let live = "`calc(10vw + ${n}px)`";
    let derive = format!("  derive pad = {live}\n");
    for value in ["pad", "(n == 0 ? \"24px\" : pad)"] {
        let plan = compile(value, "padding-top", &derive, "");
        assert_eq!(refusals(&plan).len(), 1, "{value}");
    }
}

#[test]
fn text_that_a_length_does_not_return_is_not_refused() {
    let state = "  state size = \"Auto (default)\"\n";
    let store = "    size = \"12px\"\n";
    for value in [
        "(tag == \"calc(\" ? \"17px\" : `${n}px`)",
        "(`min(${n}px, 1rem)` == tag ? \"17px\" : `${n}px`)",
        "`${tag.includes(\"calc(\") ? n : 16}px`",
        "`${(\"calc(\" + tag).length}px`",
        "(size == \"Auto (default)\" ? \"8px\" : size)",
        "(tag == \"a(b\" ? `${n}px` : \"0px\")",
    ] {
        let plan = compile(value, "padding-top", state, store);
        assert_eq!(refusals(&plan), [""; 0], "{value}");
    }
}

#[test]
fn a_calculation_with_a_reader_stays_linked() {
    for (field, value) in [
        ("height", "`calc(10vw + ${n}px)`"),
        // The reader of the second arm also takes the first.
        (
            "height",
            "(n == 0 ? \"calc(10vw + 8px)\" : `calc(10vw + ${n}px)`)",
        ),
        (
            "height",
            "(n == 0 ? `calc(10vw + ${n}px)` : `calc(20vw - ${n}px)`)",
        ),
        (
            "height",
            "(n == 0 ? \"var(--exact-safe-area-inset-top)\" : `${n}px`)",
        ),
        ("padding-top", "(n == 0 ? \"max(10vw, 24px)\" : `${n}px`)"),
        ("padding-top", "(n == 0 ? \"24px\" : \"calc(10vw + 2px)\")"),
        ("font-size", "`min(2rem, clamp(20px, 6vw, ${n}px))`"),
    ] {
        let plan = compile(value, field, "", "");
        assert_eq!(refusals(&plan), [""; 0], "{field}={value}");
    }
}

/// A length can wait until the state holds a size, so its other texts are no lengths.
#[test]
fn a_text_that_a_guarded_derive_chooses_is_not_refused() {
    for text in ["space.sm", UNHELD, "min(1rem, 17px)", "(none)"] {
        for (value, live) in [
            (
                &format!("(size == \"{text}\" ? \"8px\" : size)")[..],
                "`${n}px`",
            ),
            ("(size.length > 5 ? \"8px\" : size)", "`${n}px`"),
            ("(n == 0 ? \"8px\" : size)", "`${n}px`"),
            ("(wide ? \"8px\" : size)", "`${n}px`"),
            ("(size.length > 5 ? \"8px\" : `${size}px`)", "`${n}`"),
        ] {
            let derive = format!(
                "  derive size = n == 0 ? \"{text}\" : {live}\n  derive wide = size == \"{text}\"\n"
            );
            let plan = compile(value, "padding-top", &derive, "");
            assert_eq!(refusals(&plan), [""; 0], "{value}");
        }
    }
}

#[test]
fn a_text_kept_in_state_is_not_refused() {
    let unheld = "calc(env(viewport-segment-width 1 0, 17px) + 1px)";
    for text in ["space.sm", unheld, "min(1rem, 17px)", "(none)"] {
        for (value, mounted) in [
            (
                &format!("(size == \"{text}\" ? \"8px\" : size)")[..],
                "true",
            ),
            ("(wide ? \"8px\" : size)", "true"),
            ("(auto ? \"8px\" : size)", "true"),
            ("(size.includes(\"(\") ? \"8px\" : size)", "true"),
            ("(wide ? \"8px\" : `${size}px`)", "true"),
            ("size", "!wide"),
        ] {
            let plan = contract::compile(&format!(
                r#"component App:
  state size = "{text}"
  state auto = true
  state n = 8
  derive wide = size == "{text}"
  derive held = auto ? "{text}" : "7px"
  action more:
    size = size == "9px" ? held : "9px"
    auto = false
  action live:
    size = `calc(10vw + ${{n}}px)`
    n = n + 1
  view:
    column:
      if {mounted}:
        column padding-top={value}:
          text "Row"
      button "More" press=more
      button "Live" press=live
"#
            ))
            .unwrap();
            assert_eq!(refusals(&plan), [""; 0], "{value}");
            exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
        }
    }
}

#[test]
fn a_reader_that_another_node_links_serves_the_same_property() {
    for (field, value, other) in [
        (
            "padding-top",
            "`calc(10vw + ${n == 0 ? 8 : 16}px)`",
            "(n == 0 ? \"calc(10vw + 8px)\" : \"calc(10vw + 16px)\")",
        ),
        ("margin-top", "size(n == 0 ? 8 : 12, 20)", "size(8, 20)"),
        ("height", "`calc(10vw + -${n}px)`", "`calc(10vw + ${n}px)`"),
        (
            "height",
            "`min(${n == 0 ? \"8px\" : \"16px\"}, calc(20vw + 3rem))`",
            "`min(${n}px, calc(20vw + 3rem))`",
        ),
        (
            "height",
            "`min(${n}px, ${n == 0 ? \"calc(20vw + 3rem)\" : \"calc(20vw + 3rem)\"})`",
            "`min(${n}px, calc(20vw + 3rem))`",
        ),
    ] {
        let derive = format!("  derive late = {value}\n");
        let plan = |value: &str| {
            let app = "component App:\n  state n = 0\n";
            let size = "fn size(a: number, b: number) -> string = `clamp(${a}px, 3vw, ${b}px)`\n";
            let source = format!(
                r#"{size}{app}{derive}  action more:
    n = n + 1
  view:
    column:
      button "More" press=more
      column {field}={value}:
        text "Row"
"#
            );
            contract::compile(&source).unwrap()
        };
        assert_eq!(refusals(&plan("late")).len(), 1, "{field}={value}");
        let both = format!("late:\n        text \"Row\"\n      column {field}={other}");
        assert_eq!(refusals(&plan(&both)), [""; 0], "{field}={value}");
    }
}

#[test]
fn a_label_for_an_unmounted_length_is_not_refused() {
    for label in [
        "\"Auto (default)\"",
        "\"(none)\"",
        "`(auto ${n}px)`",
        "`(0-${n}px)`",
    ] {
        let source = format!(
            r#"component App:
  state n = 0
  derive size = n == 0 ? {label} : `${{n}}px`
  action more:
    n = n + 1
  view:
    column:
      if n > 0:
        column padding-top=size:
          text "Row"
      button "More" press=more
"#
        );
        let plan = contract::compile(&source).unwrap();
        assert_eq!(refusals(&plan), [""; 0], "{label}");
    }
}

/// The math table of a product holds no fallback for a segment.
const UNHELD: &str = "calc(env(viewport-segment-width 1 0, 17px) + 1px)";

#[test]
fn a_calculation_that_the_math_table_cannot_hold_is_refused_at_its_property() {
    for field in ["padding-top", "height", "margin-left"] {
        for value in [
            format!("\"{UNHELD}\""),
            format!("(n == 0 ? \"8px\" : \"{UNHELD}\")"),
            format!("(tag.length > 8 ? \"{UNHELD}\" : \"8px\")"),
        ] {
            let [message] = &refusals(&compile(&value, field, "", ""))[..] else {
                panic!("{field}={value}")
            };
            assert!(message.ends_with(&format!("for {field}.")), "{message}");
        }
    }
    // The helper returns one text for its constant argument.
    let source = UNHELD.replace("1px", "${n}px");
    let plan = contract::compile(&format!(
        r#"fn pad(n: number) -> string = `{source}`
component App:
  state n = 0
  action more:
    n = n + 1
  view:
    column padding-top=pad(1):
      button "More" press=more
"#
    ));
    assert_eq!(refusals(&plan.unwrap()).len(), 1);
}

#[test]
fn an_app_that_reads_its_platform_can_keep_a_calculation_for_the_web() {
    let unheld = format!("\"{UNHELD}\"");
    let live = "`calc(env(viewport-segment-width 1 0, 17px) + ${n}px)`";
    for (field, ty, test, refused) in [
        ("platform", "string", "page.platform == \"web\"", 0),
        ("frozen", "bool", "page.frozen", 1),
    ] {
        for (property, web, own, refused) in [
            ("padding-top", "`calc(10vw + ${n}px)`", "`${n}px`", refused),
            ("height", &unheld, "`${n}px`", refused),
            ("height", live, "`${n}px`", refused),
            // A product links every value of a closed choice before it can start.
            ("height", &unheld, "\"8px\"", 1),
        ] {
            let source = format!(
                r#"type Page = {{
  {field}: {ty},
}}
component App:
  state n = 0
  resource page = exactPage() as shape Page
  action more:
    n = n + 1
  view:
    column {property}=({test} ? {web} : {own}):
      button "More" press=more
"#
            );
            let plan = contract::compile(&source).unwrap();
            assert_eq!(refusals(&plan).len(), refused, "{field} {web} {own}");
            if refused == 0 {
                let links = exact_core_link::emit(&plan).unwrap();
                assert!(!links.contains("styles: None"), "{web}");
            }
        }
    }
}

/// A closed choice clears a declaration it cannot parse and reports it at run time.
#[test]
fn a_closed_choice_keeps_its_invalid_alternative() {
    let derive = "  derive pad = n == 0 ? \"24px\" : \"calc(10vw+8px)\"\n";
    let plan = compile("pad", "padding-top", derive, "");
    assert_eq!(refusals(&plan), [""; 0]);
}
