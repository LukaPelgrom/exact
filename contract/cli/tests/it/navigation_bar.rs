//! LLP 1115.000 D5.2: no navigation bar is something a route says.
//! `navigationBar` is a route's prop, `"none"` or `"auto"`; a literal with
//! any other word is refused, and so is the attribute anywhere but on a
//! route, where no host would read it.

use crate::exact_runner::{DataError, DataSource, Kernel, Runner};
use exact_kernel_style::PropId;
use exact_plan::Value;

struct NoData;

impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

/// A stack of two routes; `root`, `route` and `inner` are attributes of the
/// navigation root, of each route and of a box inside each.
fn stack(root: &str, route: &str, inner: &str) -> String {
    format!(
        "routes nav\n  home \"/\"\n    viewer \"/viewer\"\ncomponent App\n  view\n    main navigationKey=`${{top(nav).id}}` {root}\n      for e in stack(nav) key=e.id\n        column navigationKey=`${{e.id}}` testId=`route-${{e.name}}` position=\"absolute\" inset=0 {route}\n          column {inner}\n            text e.name\n"
    )
}

#[test]
fn a_route_says_it_has_no_bar_and_the_word_reaches_the_host() {
    let src = stack(
        "",
        "navigationBar=(e.name == \"viewer\" ? \"none\" : \"auto\")",
        "",
    );
    let plan = contract::bake(contract::compile(&src).unwrap(), NoData).unwrap();
    let r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/viewer",
    )
    .unwrap();
    let bar = |id: &str| {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .props
            .str(PropId::NavigationBar)
            .map(str::to_string)
    };
    assert_eq!(bar("route-home").as_deref(), Some("auto"));
    assert_eq!(bar("route-viewer").as_deref(), Some("none"));
    // A literal on every route, and none at all (the default).
    for route in ["navigationBar=\"none\"", "navigationBar=\"auto\"", ""] {
        contract::compile(&stack("", route, "")).unwrap_or_else(|e| panic!("{route}: {e}"));
    }
}

#[test]
fn a_literal_outside_none_and_auto_is_refused() {
    for value in ["hidden", "false", "", "None", "none auto"] {
        let error =
            contract::compile(&stack("", &format!("navigationBar=\"{value}\""), "")).unwrap_err();
        assert_eq!(error.id, "lower-attr-value", "{value:?}: {error}");
        assert!(
            error.message.contains("`navigationBar` takes \"none\"")
                && error.message.contains("\"auto\""),
            "{value:?}: {error}"
        );
    }
}

#[test]
fn off_a_route_the_attribute_is_refused_naming_where_it_belongs() {
    // On the navigation root (a guess at "no bars in this app") and on a box
    // inside a screen, no host reads it: the screen would keep its bar.
    for (root, inner, on) in [
        ("navigationBar=\"none\"", "", "the navigation root"),
        (
            "",
            "navigationBar=\"none\"",
            "an element with no `navigationKey`",
        ),
    ] {
        let error = contract::compile(&stack(root, "", inner)).unwrap_err();
        assert_eq!(error.id, "lower-route-bar", "{error}");
        assert!(
            error.message.contains(on) && error.message.contains("belongs to a route"),
            "{error}"
        );
        assert_eq!(
            error.span.line,
            if inner.is_empty() { 6 } else { 9 },
            "{error}"
        );
    }
    // With no navigation root at all it is as misplaced.
    let error = contract::compile("component App\n  view\n    column navigationBar=\"none\"\n")
        .unwrap_err();
    assert_eq!(error.id, "lower-route-bar", "{error}");
}

/// A button that presses nothing and opens no popover is no item of the iOS bar and is
/// hidden with the header: the warning says so and names a readout's `role="status"`.
#[test]
fn a_header_button_that_presses_nothing_is_named() {
    let header = "header\n            text \"Log\" role=\"heading\" aria-level=2\n            button aria-label=\"Clock\"\n              text \"● Clock\"";
    let src = stack("", "", "").replace("column \n", &format!("{header}\n          column\n"));
    let (result, warnings) = contract::compile_warned(&src);
    result.unwrap();
    let ids: Vec<_> = warnings
        .iter()
        .map(|w| (w.id.as_str(), w.span.line))
        .collect();
    assert_eq!(ids, [("lower-header-unplaced", 11)], "{src}");
    let says = &warnings[0].message;
    assert!(
        says.starts_with(
            "a `button` that presses nothing in this route's `header` is not shown on iOS"
        ),
        "{says}"
    );
    assert!(says.contains("give it `role=\"status\"`"), "{says}");
    assert!(
        says.contains("say `navigationBar=\"none\"` on the route's element and draw the row yourself (docs/recipes/chat-header.md"),
        "{says}"
    );
    // A disabled one is UIKit's disabled bar item, shown dimmed: no warning.
    let disabled = src.replace("button aria-label", "button disabled=true aria-label");
    let (result, warnings) = contract::compile_warned(&disabled);
    result.unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    // One that says it is not disabled is still no item.
    let enabled = src.replace("button aria-label", "button disabled=false aria-label");
    let (result, warnings) = contract::compile_warned(&enabled);
    result.unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}

/// A symbol image in the heading's own flex row is drawn in the iOS title,
/// before or after its text (`HeaderTitle`): no warning names it. One in a
/// column, a picture, or one beside a text the title does not take is.
#[test]
fn a_symbol_beside_the_heading_in_its_row_is_the_titles() {
    let header = |row: &str, image: &str, extra: &str| {
        format!("header display=\"flex\" align-items=\"center\"\n            {row}\n              image \"{image}\"\n              text \"Detail\" role=\"heading\" aria-level=2{extra}")
    };
    let unplaced = |header: String| {
        let src = stack("", "", "").replace("column \n", &format!("{header}\n          column\n"));
        let (result, warnings) = contract::compile_warned(&src);
        result.unwrap();
        warnings
            .iter()
            .filter(|w| w.id == "lower-header-unplaced")
            .map(|w| w.span.line)
            .collect::<Vec<_>>()
    };
    assert!(unplaced(header("row align-items=\"center\" gap=6", "symbol:add", "")).is_empty());
    assert!(unplaced(header("box display=\"flex\"", "symbol:add", "")).is_empty());
    assert_eq!(unplaced(header("column", "symbol:add", "")), [11]);
    assert_eq!(unplaced(header("row", "photo.png", "")), [11]);
    let beside = "\n              text \"draft\"";
    assert_eq!(
        unplaced(header("row", "symbol:add", beside)),
        [11],
        "a text in the row is the subtitle"
    );
}

fn route(header: &str) -> String {
    let header: String = header.lines().map(|l| format!("          {l}\n")).collect();
    format!("routes nav\n  home \"/\"\ncomponent App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    main navigationKey=`${{top(nav).id}}` width=\"100%\" height=\"100%\"\n      for e in stack(nav) key=e.id\n        column navigationKey=`${{e.id}}` position=\"absolute\" inset=0\n          header\n{header}          scroll flex=1\n            text \"body\"\n")
}

#[test]
fn a_hidden_measurement_box_leaves_the_button_and_subtitle_in_the_bar() {
    let spacer = "  column visibility=\"hidden\"\n    text \"Space\"";
    for header in [
        format!("{spacer}\n  button \"Add\" press=go"),
        format!("  h2 \"Title\"\n{spacer}\n  text \"Subtitle\""),
    ] {
        assert_eq!(crate::warnings::warned(&route(&header)), [], "{header}");
    }
}

#[test]
fn a_header_skips_undisplayed_items_and_subtitles_after_resolving_styles() {
    for (attr, shown) in [
        ("class=Off", false),
        (r#"display="none""#, false),
        (r#"class=Off display="block""#, true),
    ] {
        let warnings = |header: &str| {
            let app = format!("style Off\n  display=\"none\"\n{}", route(header));
            crate::warnings::warned(&app)
        };
        for item in [
            format!("text \"Next\" href=\"/\" {attr}"),
            format!("row {attr}\n    button \"Add\" press=go"),
        ] {
            let header = format!("  text \"Space\" visibility=\"hidden\"\n  {item}");
            let expected = (!shown).then(|| ("lower-header-no-bar".to_owned(), 13));
            assert_eq!(warnings(&header), expected.as_slice(), "{header}");
        }
        let header = format!("  h2 \"Build\"\n  text \"Space\" visibility=\"hidden\"\n  text \"Unavailable\" {attr}\n  text \"Running\"");
        let expected = shown.then(|| ("lower-header-unplaced".to_owned(), 17));
        assert_eq!(warnings(&header), expected.as_slice(), "{header}");
    }
}

#[test]
fn a_role_on_grouped_text_leaves_the_plain_subtitle_for_the_bar() {
    for (attr, line) in [
        (r#"role="alert""#, Some(13)),
        (r#"role="link""#, None),
        (r#"role="link" href="""#, None),
        (r#"href="/""#, None),
        (r#"href="""#, Some(16)),
        (r#"href=(n == 1 ? "/" : "")"#, None),
        (r#"role="status""#, None),
        ("", Some(16)),
    ] {
        let header = format!("  text \"Build\" role=\"heading\"\n  column\n    text \"Space\" visibility=\"hidden\"\n    text \"Notice\" {attr}\n  text \"Running\"");
        let expected: Vec<_> = line
            .into_iter()
            .map(|line| ("lower-header-unplaced".to_string(), line))
            .collect();
        assert_eq!(
            crate::warnings::warned(&route(&header)),
            expected,
            "{header}"
        );
    }
}

#[test]
fn a_linked_row_keeps_its_text_out_of_the_subtitle() {
    for (attr, line) in [
        (r#"href="/""#, None),
        (r#"role="link""#, None),
        (r#"href="""#, Some(16)),
        (r#"href=(n == 1 ? "/" : "")"#, None),
    ] {
        let header = format!("  h2 \"Build\"\n  row {attr}\n    text \"Space\" visibility=\"hidden\"\n    text \"Details\"\n  text \"Running\"");
        let expected: Vec<_> = line
            .into_iter()
            .map(|n| ("lower-header-unplaced".to_owned(), n))
            .collect();
        assert_eq!(
            crate::warnings::warned(&route(&header)),
            expected,
            "{header}"
        );
        for (space, line) in [("", 15), ("    text \"Space\" visibility=\"hidden\"\n", 16)] {
            let heading = format!(
                "  row {attr}\n{space}    h2 \"Build\"\n  text \"Running\"\n  text \"Extra\""
            );
            assert_eq!(
                crate::warnings::warned(&route(&heading)),
                [("lower-header-unplaced".to_string(), line)],
                "{heading}"
            );
        }
    }
}

#[test]
fn an_untitled_bar_keeps_actions_inside_or_beside_a_painted_box() {
    for paint in ["class=Painted", r#"background-color="-exact-system-blue""#] {
        for (extra, no_bar) in [
            ("", false),
            ("    text \"Space\" visibility=\"hidden\"\n", false),
            (
                "    column\n      text \"Space\" visibility=\"hidden\"\n",
                false,
            ),
            ("    text \"Notice\"\n", true),
        ] {
            let expected: Vec<_> = no_bar
                .then(|| ("lower-header-no-bar".to_owned(), 13))
                .into_iter()
                .collect();
            for header in [
                format!("  row {paint}\n{extra}    button \"Add\" press=go"),
                format!("  view {paint} height=1\n{extra}  button \"Add\" press=go"),
            ] {
                let app = format!(
                    "style Painted\n  background-color=\"-exact-system-blue\"\n{}",
                    route(&header)
                );
                assert_eq!(crate::warnings::warned(&app), expected, "{header}");
            }
        }
    }
}

#[test]
fn a_painted_group_of_hidden_labels_warns_at_its_outer_box() {
    let divider = "  text \"Build\" role=\"heading\"\n  view background-color=\"-exact-system-blue\" height=1";
    assert_eq!(crate::warnings::warned(&route(divider)), []);
    let gradient = r#"background-image="linear-gradient(#000, transparent)""#;
    for group in [
        "  column FILL\n    text \"Space\" visibility=\"hidden\"",
        "  column\n    view FILL\n      text \"Space\" visibility=\"hidden\"",
    ] {
        let header = format!("  text \"Build\" role=\"heading\"\n{group}");
        let source = |attr: &str| route(&header.replace("FILL", attr));
        let named = |style: &str, attr: &str| format!("style Gap\n  {style}\n{}", source(attr));
        for paint in [r#"background-color="-exact-system-blue""#, gradient] {
            for (app, line) in [(source(paint), 13), (named(paint, "class=Gap"), 15)] {
                assert_eq!(
                    crate::warnings::warned(&app),
                    [("lower-header-unplaced".to_string(), line)],
                    "{app}"
                );
            }
        }
        for app in [
            named("height=24", "class=Gap"),
            source(r#"background-image="none""#),
            source(r#"background-image="NONE""#),
            named(gradient, r#"class=Gap background-image="none""#),
        ] {
            assert_eq!(crate::warnings::warned(&app), [], "{app}");
        }
        let choice = source("class=(n == 0 ? Painted : Gap)");
        let app = format!("style Painted\n  {gradient}\nstyle Gap\n  height=24\n{choice}");
        assert_eq!(
            crate::warnings::warned(&app),
            [("lower-header-unplaced".to_string(), 17)],
            "{app}"
        );
    }
}

#[test]
fn a_header_of_buttons_alone_is_the_bar_and_one_with_a_text_is_named() {
    let with_button = |before: &str| {
        format!("{before}  button press=go aria-label=\"Add\"\n    image \"symbol:add\"")
    };
    for header in [
        &with_button(""),
        &with_button("  text \"Space\" visibility=\"hidden\"\n"),
        &with_button("  column\n    text \"Space\" visibility=\"hidden\"\n"),
        "  text \"Build\" role=\"heading\"\n  text \"Space\" visibility=\"hidden\"\n  text \"Running\"",
        "  row\n    button press=go aria-label=\"Add\"\n      image \"symbol:add\"\n  view flex=1\n  text \"Live\" role=\"status\"",
    ] {
        assert_eq!(crate::warnings::warned(&route(header)), [], "{header}");
    }
    for spacer in [
        "  text \"Space\" visibility=\"hidden\"\n    text \"Visible\"\n",
        "  text \"Space\" visibility=\"hidden\" tabindex=0\n",
    ] {
        assert_eq!(
            crate::warnings::warned(&route(&with_button(spacer))),
            [("lower-header-no-bar".to_string(), 11)],
            "{spacer}"
        );
    }
    for (style, own) in [
        ("height=24", " visibility=\"hidden\""),
        ("visibility=\"hidden\"", ""),
        ("visibility=\"hidden\"", " visibility=\"hidden\""),
        ("visibility=\"visible\"", " visibility=\"hidden\""),
    ] {
        let gap = format!("  text \"Space\" class=Gap{own}\n");
        for header in [
            with_button(&gap),
            format!("  text \"Build\" role=\"heading\"\n{gap}  text \"Running\""),
        ] {
            let source = format!("style Gap\n  {style}\n{}", route(&header));
            assert_eq!(crate::warnings::warned(&source), [], "{source}");
        }
    }
    let gap = "  text \"Space\" class=(n == 0 ? Gap : Small) visibility=\"hidden\"\n";
    for (header, warning, line) in [
        (with_button(gap), "lower-header-no-bar", 16),
        (
            format!("  text \"Build\" role=\"heading\"\n{gap}  text \"Running\""),
            "lower-header-unplaced",
            19,
        ),
    ] {
        let source = |small: &str| {
            format!(
                "style Gap\n  height=24\nstyle Small\n  {small}\n{}",
                route(&header)
            )
        };
        for small in ["height=16", "visibility=\"visible\""] {
            assert_eq!(crate::warnings::warned(&source(small)), [], "{header}");
        }
        assert_eq!(
            crate::warnings::warned(&source(":disabled\n    opacity=0.5")),
            [(warning.to_owned(), line)],
            "{header}"
        );
    }
    for state in ["disabled", "active"] {
        let label = "  text \"Space\" visibility=\"hidden\"";
        let direct = with_button(&format!("{label}\n    :{state}\n      opacity=0.5\n"));
        let named = with_button(&format!("{label} class=Gap\n"));
        for src in [
            route(&direct),
            format!("style Gap\n  :{state}\n    opacity=0.5\n{}", route(&named)),
        ] {
            let warnings = crate::warnings::warned(&src);
            assert_eq!(
                warnings.iter().any(|(id, _)| id == "lower-header-no-bar"),
                state == "disabled",
                "{src}\n{warnings:?}"
            );
        }
    }
    let named = route(&with_button("  text \"Visible\" class=Gap\n"));
    assert_eq!(
        crate::warnings::warned(&format!("style Gap\n  height=24\n{named}")),
        [("lower-header-no-bar".to_string(), 13)]
    );
    let grouped = "  text \"Build\" role=\"heading\"\n  column\n    text \"Space\" visibility=\"hidden\"\n    text \"Running\"";
    assert_eq!(crate::warnings::warned(&route(grouped)), []);
    let extra = format!("{grouped}\n  text \"Extra\"");
    assert_eq!(
        crate::warnings::warned(&route(&extra)),
        [("lower-header-unplaced".to_string(), 16)]
    );
    let nested = "  column\n    view\n      text \"Space\" visibility=\"hidden\"\n";
    assert_eq!(crate::warnings::warned(&route(&with_button(nested))), []);
    let src = route(&with_button("  text \"Inbox\"\n"));
    let visible = route(&with_button("  column\n    text \"Inbox\"\n"));
    for text in [&src, &visible] {
        assert_eq!(
            crate::warnings::warned(text),
            [("lower-header-no-bar".to_string(), 11)]
        );
    }
    let (_, warnings) = contract::compile_warned(&src);
    let m = &warnings[0].message;
    assert!(
        m.contains("holds no heading, and this text in it is not a bar item")
            && m.contains("one `text role=\"heading\"`")
            && m.contains("a header of buttons alone is the bar"),
        "{m}"
    );
    // A heading is the heading the kernel's bar reads: one is the title, the
    // text after it its subtitle, and two are two headings.
    let heading = "  text \"Inbox\" role=\"heading\"\n";
    let subtitle = format!("{heading}  text \"3 unread\"\n");
    assert_eq!(crate::warnings::warned(&route(&subtitle)), []);
    let (_, warnings) = contract::compile_warned(&route(&heading.repeat(2)));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].message.contains("holds 2 headings"),
        "{}",
        warnings[0].message
    );
}
