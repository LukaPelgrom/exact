use super::{boot, text_of, EmptySource};
use std::path::Path;

fn refusals(src: &str) -> Vec<String> {
    let Err(errors) = contract::compile_path_source_all(Path::new("app.contract"), src, false)
    else {
        return Vec::new();
    };
    errors
        .iter()
        .map(|e| format!("{} [{}] {}", e.span, e.id, e.message))
        .collect()
}

/// A fill or placeholder no declared slot answers is refused where it is
/// written, even in a component the root does not use.
#[test]
fn a_named_slot_nothing_declares_is_refused() {
    let unknown = "[type-unknown-slot] `Row` has no slot";
    let misplaced = "must stand directly under the component's use or `list` it fills";
    let conditional = "; its condition goes on it there, as in";
    let cases = [
        (
            "    Row():\n      @fotter:\n        text \"a\"\n",
            vec![format!(
                "4:7 {unknown} `@fotter`; available slots: `@head`, `@footer`; did you mean `@footer`?"
            )],
        ),
        // A slot already filled is not what the other name meant.
        (
            "    Row():\n      @footer:\n        text \"a\"\n      @footr:\n        text \"b\"\n",
            vec![format!(
                "6:7 {unknown} `@footr`; available slots: `@head`, `@footer`"
            )],
        ),
        (
            "    column:\n      if true:\n        Row():\n          @side when true:\n            text \"a\"\n",
            vec![format!(
                "6:11 {unknown} `@side`; available slots: `@head`, `@footer`"
            )],
        ),
        (
            "    Plain():\n      @footer:\n        text \"a\"\n",
            vec![
                "4:7 [type-unknown-slot] `Plain` has no slot `@footer`; \
                 `Plain` declares no named slots"
                    .to_owned(),
            ],
        ),
        (
            "    Row():\n      if true:\n        @footer:\n          text \"a\"\n",
            vec![format!(
                "5:9 [type-misplaced-slot] `@footer` {misplaced}{conditional} `@footer when shown:`"
            )],
        ),
        (
            "    list(height=100px):\n      if true:\n        @header:\n          text \"a\"\n",
            vec![format!(
                "5:9 [type-misplaced-slot] `@header` {misplaced}{conditional} `@header when shown:`"
            )],
        ),
        (
            "    column:\n      @footer:\n",
            vec!["4:7 [type-misplaced-slot] Indent content under `@footer:` directly inside the component use or `list` it fills".to_owned()],
        ),
        (
            "    column:\n      @footer:\n        text \"a\"\n",
            vec![format!(
                "4:7 [type-misplaced-slot] `@footer` {misplaced}"
            )],
        ),
    ];
    let rows = "
component Row(@head?: view, @footer?: view):
  view:
    column:
      @head
      @footer
component Plain:
  slot
  view:
    column:
      children
";
    for (view, expected) in cases {
        let root = format!("component App:\n  view:\n{view}{rows}");
        assert_eq!(refusals(&root), expected, "{root}");
    }

    let placeholder = "component App:
  view:
    Row()
component Row(@footer?: view):
  view:
    column:
      @footter
";
    assert_eq!(
        refusals(placeholder),
        [
            "7:7 [syntax-children-without-slot] `@footter` belongs in a component that declares \
          `slot footter`; available slots: `@footer`; did you mean `@footer`?"
        ]
    );

    // Neither an unused component nor a preview is drawn by the root.
    let elsewhere = "component App:
  view:
    text \"a\"
component Page:
  view:
    Row():
      @side:
        text \"a\"
component Row(@footer: view):
  view:
    column:
      @footer
preview \"row\":
  Row():
    @foter:
      text \"a\"
    if true:
      @footer:
        text \"b\"
  list(height=100px):
    @header:
      text \"c\"
";
    assert_eq!(
        refusals(elsewhere),
        [
            "7:7 [type-unknown-slot] `Row` has no slot `@side`; available slots: `@footer`",
            "6:5 [type-missing-slot] `Row` needs `@footer`",
            "15:5 [type-unknown-slot] `Row` has no slot `@foter`; available slots: `@footer`; \
             did you mean `@footer`?",
            "18:7 [type-misplaced-slot] `@footer` must stand directly under the component's use \
             or `list` it fills; its condition goes on it there, as in `@footer when shown:`",
        ]
    );
}

#[test]
fn named_slots_are_checked_even_where_expansion_does_not_run() {
    let src = r#"component App:
  view:
    text "A"
component Plain:
  view:
    text "Plain"
component Unused:
  view:
    column:
      @footer
      Plain():
        @footer:
          text "lost"
preview "p":
  Plain():
    @footer:
      text "lost"
  @footer
component Wrapped(@footer: view):
  view:
    column:
      Plain():
        if true:
          @footer
      Plain():
        column:
          @footer
preview "wrapped":
  Wrapped():
    @footer:
      text "lost"
"#;
    let errors = refusals(src);
    for expected in [
        "10:7 [syntax-children-without-slot]",
        "12:9 [syntax-no-slot]",
        "16:5 [syntax-no-slot]",
        "18:3 [syntax-children-without-slot]",
        "23:9 [syntax-no-slot]",
        "26:9 [syntax-no-slot]",
    ] {
        assert!(errors.iter().any(|e| e.starts_with(expected)), "{errors:?}");
    }
    assert_eq!(errors.len(), 6);
}

/// A component draws each slot it declares, under an `if` for a condition.
/// Otherwise every fill of it is lost.
#[test]
fn a_declared_slot_is_drawn() {
    let app = |view: &str| {
        format!(
            "component App:
  view:
    text \"a\"
component Row(@head?: view, @footer: view):
  state on = true
  view:
    column:
{view}"
        )
    };
    assert_eq!(
        refusals(&app("      text \"row\"\n")),
        ["4:1 [type-undrawn-slot] `Row` declares `@head`, `@footer` but never draws them in its view"]
    );
    assert_eq!(
        refusals(&app("      @head\n      if on:\n        @footer\n")),
        Vec::<String>::new()
    );
    // A placeholder written wrong is the one thing said about its slot.
    assert_eq!(
        refusals(&app("      @head:\n      @footer\n")),
        ["8:7 [type-misplaced-slot] Remove the colon after `@head` to draw this component's own slot"]
    );
    assert_eq!(
        refusals(&app("      @hed\n      @footer when on\n")),
        [
            "9:7 [type-misplaced-slot] `@footer` must stand directly under the component's use or \
             `list` it fills; to draw this component's own slot on a condition, put `@footer` \
             alone in an `if`",
            "8:7 [syntax-children-without-slot] `@hed` belongs in a component that declares \
             `slot hed`; available slots: `@head`, `@footer`; did you mean `@head`?",
        ]
    );
    // A view still to be written draws nothing yet.
    assert_eq!(
        refusals(&app("      ?\n"))
            .iter()
            .filter(|e| e.contains("type-undrawn-slot"))
            .count(),
        0
    );
}

/// A slot declared `@footer: view` is filled at every use; `?` and a
/// `slot footer` line leave the use free to omit it.
#[test]
fn a_required_slot_is_filled_at_every_use() {
    let app = |uses: &str, header: &str, members: &str| {
        format!(
            "component App:
  state shown = false
  view:
    column:
{uses}component Row{header}:
{members}  view:
    column:
      text(\"row\", testId=\"row\")
      @head
      @footer
"
        )
    };
    let bare = "      Row()\n";
    assert_eq!(
        refusals(&app(bare, "(@head?: view, @footer: view)", "")),
        ["5:7 [type-missing-slot] `Row` needs `@footer`"]
    );
    assert_eq!(
        refusals(&app(bare, "(@head: view, @footer: view)", "")),
        ["5:7 [type-missing-slot] `Row` needs `@head`, `@footer`"]
    );
    for repeated in ["@footer?: view", "@footer: view"] {
        let header = format!("(@head?: view, {repeated}, @footer: view)");
        assert_eq!(
            refusals(&app(bare, &header, "  slot footer\n")),
            ["5:7 [type-missing-slot] `Row` needs `@footer`"]
        );
    }
    for (header, members) in [
        ("(@head?: view, @footer?: view)", ""),
        ("", "  slot head\n  slot footer\n"),
    ] {
        let (_plan, r) = boot(&app(bare, header, members), EmptySource);
        assert_eq!(text_of(&r, "row"), "row");
    }
    // A fill counts whatever its condition reads.
    let conditional = "      Row():
        @footer when shown:
          text(\"foot\", testId=\"foot\")
";
    let (_plan, r) = boot(
        &app(conditional, "(@head?: view, @footer: view)", ""),
        EmptySource,
    );
    assert!(r.kernel().find_by_test_id("foot").is_empty());
}

#[test]
fn every_named_fill_needs_a_body() {
    for declaration in ["(@footer?: view):", ":\n  slot footer", "(@footer: view):"] {
        let src = format!(
            r#"component App:
  state shown = false
  view:
    Row():
      @footer when shown:
component Row{declaration}
  view:
    column:
      @footer
"#
        );
        assert_eq!(
            refusals(&src),
            ["5:7 [type-misplaced-slot] Indent content under `@footer` to fill the slot of `Row`"],
            "{src}"
        );
    }
}

/// A component passes a slot on by filling another's with its placeholder,
/// and a list in a fill keeps its own sections.
#[test]
fn a_slot_is_forwarded_through_another_component() {
    let src = r#"
component App:
  state items = ["one"]
  view:
    Outer():
      @end:
        list(testId="list", height=100px):
          @header:
            text("Head", testId="list-head")
          @rows for item in items key=item:
            text(item, testId="list-row")
          @empty:
            text("None")

component Outer(@end: view):
  view:
    column:
      Row():
        @footer:
          @end
        text("Body", testId="body")

component Row(@footer: view):
  slot
  view:
    column:
      children
      @footer
"#;
    let (_plan, r) = boot(src, EmptySource);
    assert_eq!(text_of(&r, "body"), "Body");
    assert_eq!(text_of(&r, "list-head"), "Head");
    assert_eq!(text_of(&r, "list-row"), "one");
}

/// `@footer` with nothing under it is a placeholder, so under a use it is one
/// of the unnamed children, not a fill.
#[test]
fn a_placeholder_under_a_use_is_not_a_fill() {
    let app = |outer: &str, child: &str, footer: &str, row: &str| {
        format!(
            "component App:
  view:
    Outer():
      @{outer}:
        text(\"foot\", testId=\"foot\")
component Outer(@{outer}: view):
  view:
    Row():
      {child}
component Row({footer}: view):
{row}      @footer
"
        )
    };
    let named = "  view:\n    column:\n";
    let both = "  slot\n  view:\n    column:\n      children\n";
    assert_eq!(
        refusals(&app("footer", "@fotter", "@footer?", named)),
        [
            "9:7 [syntax-children-without-slot] `@fotter` belongs in a component that declares \
          `slot fotter`; available slots: `@footer`; did you mean `@footer`?"
        ]
    );
    for (footer, row) in [("@footer", named), ("@footer?", named), ("@footer", both)] {
        assert_eq!(
            refusals(&app("footer", "@footer", footer, row)),
            [
                "9:7 [type-misplaced-slot] `@footer` fills the slot of `Row` only with content \
                 indented under `@footer:`; to pass this component's own slot on, that content is \
                 `@footer`"
            ],
            "{footer}"
        );
    }
    // An enclosing slot can have a different name and sit inside a condition.
    for child in [
        "@end",
        "if true:\n        @end",
        "@end\n      @footer:\n        text \"other\"",
    ] {
        let errors = refusals(&app("end", child, "@footer?", named));
        assert_eq!(errors.len(), 1, "{child}: {errors:?}");
        assert!(
            errors[0].contains("[type-misplaced-slot] `Row` does not draw `children`"),
            "{errors:?}"
        );
    }
    let wrapped = |body: &str| {
        app("end", "@end", "@footer?", named).replace(
            "component Row(",
            &format!("component Row:\n  slot\n  view:\n    Inner():\n{body}\ncomponent Inner("),
        )
    };
    let hidden = refusals(&wrapped("      children"));
    assert_eq!(hidden.len(), 1);
    assert!(hidden[0].starts_with("9:7 [type-misplaced-slot]"));
    let (_, r) = boot(&wrapped("      @footer:\n        children"), EmptySource);
    assert_eq!(text_of(&r, "foot"), "foot");
    let errors = refusals(&app("footer", "@footer:", "@footer?", both));
    let missing =
        "9:7 [type-misplaced-slot] Indent content under `@footer` to fill the slot of `Row`";
    assert!(errors.iter().any(|e| e == missing), "{errors:?}");
    let (_plan, r) = boot(&app("footer", "@footer", "@footer?", both), EmptySource);
    assert_eq!(text_of(&r, "foot"), "foot");
}

/// Nothing is indented under the components a route draws, so none of them
/// can need a named slot.
#[test]
fn a_component_a_route_draws_needs_no_slot() {
    let app = |home: &str, shell: &str| {
        format!(
            "routes nav shell=Shell pending=Wait:
  home \"/\" split Home empty=Blank
    more \"/more\" Missing
  notfound Missing
component App:
  view:
    column:
      outlet
component Home(@side{home}: view):
  view:
    column:
      text \"home\"
      @side
component Shell(@bar{shell}: view):
  slot
  view:
    column:
      @bar
      children
component Wait(@note{home}: view):
  view:
    column:
      text \"wait\"
      @note
component Blank(@note{home}: view):
  view:
    column:
      text \"blank\"
      @note
component Missing:
  view:
    text \"404\"
"
        )
    };
    assert_eq!(refusals(&app("?", "?")), Vec::<String>::new());
    assert_eq!(
        refusals(&app("", "")),
        [
            "2:3 [type-missing-slot] `Home` needs `@side`. Routes cannot fill named slots. Declare `@side?: view`",
            "1:12 [type-missing-slot] `Shell` needs `@bar`. Routes cannot fill named slots. Declare `@bar?: view`",
            "1:24 [type-missing-slot] `Wait` needs `@note`. Routes cannot fill named slots. Declare `@note?: view`",
            "2:23 [type-missing-slot] `Blank` needs `@note`. Routes cannot fill named slots. Declare `@note?: view`",
        ]
    );
}
