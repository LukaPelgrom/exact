//! A component prop's default is read at file level and has the prop's type.

use super::{boot, text_of, EmptySource, Kernel, Runner};
use contract::{compile, compile_at_tier, ComponentTier};

const APP: &str = "component App
  state title = \"root\"
  state n = 0
  action hit
    n = n + 1
  view
    column
      button `${title}${n}` press=hit
      Row(a=\"x\")
      Row(a=\"y\")
component Row
  props
    a: string
    PROP
  view
    text a testId=a
";

#[test]
fn the_uses_share_one_body() {
    let src = APP.replace("PROP", "sub: string = \"t\"");
    let shared = compile_at_tier(&src, ComponentTier::Frames).unwrap();
    assert_eq!(shared.component_defs.len(), 1);
}

/// The one refusal `prop` gets, as (id, message, column) on line 14: the same
/// first error with inlined bodies and with shared ones.
fn refusal(prop: &str) -> (&'static str, String, u32) {
    let src = APP.replace("PROP", prop);
    let file = contract_syntax::parse(&src).unwrap();
    let all = contract_types::check_all(&file, false, contract_lower::tags::style, None);
    let mut all = all.err().unwrap_or_else(|| panic!("`{prop}` was accepted"));
    assert_eq!(all.len(), 1, "{prop}: {all:?}");
    let e = all.remove(0);
    for tier in [ComponentTier::Inline, ComponentTier::Frames] {
        let first = compile_at_tier(&src, tier).unwrap_err();
        assert_eq!((first.id.as_str(), first.span), (e.id, e.span), "{prop}");
    }
    assert_eq!(e.span.line, 14, "{prop}: {e}");
    (e.id, e.message, e.span.col)
}

#[test]
fn a_default_cannot_read_a_component() {
    const RULE: &str = "a prop's default reads only file-level names (`data`, `fn` and enum cases)";
    // `title` is only the root's state; `a` is the prop beside the default.
    let title = format!("unknown name `title`: {RULE}. Pass `sub` where `Row` is used");
    let a = format!("{RULE}, and `a` is declared in `Row`. Read `a` in the body of `Row`");
    for (prop, col, want) in [
        ("sub: string = title", 19, &title),
        ("sub: string = `${a}!`", 22, &a),
    ] {
        let (id, message, at) = refusal(prop);
        assert_eq!((id, at), ("type-unknown-name", col), "{message}");
        assert!(message.starts_with(want), "{message}");
    }
    let (id, message, at) = refusal("go: action = hit");
    assert_eq!((id, at), ("type-prop", 18));
    let want = "`go` is an `action` prop, which takes no default";
    assert!(message.starts_with(want), "{message}");
}

#[test]
fn a_default_names_the_component_that_declares_a_mutation_or_action() {
    for (name, declaration) in [
        ("saved", "mutation saved as shape string"),
        ("save", "state n = 0\n  action save\n    n = n + 1"),
    ] {
        let (id, message, _) = refusal(&format!("sub: string? = {name}\n  {declaration}"));
        assert_eq!(id, "type-unknown-name");
        assert!(
            message.contains(&format!("`{name}` is declared in `Row`")),
            "{message}"
        );
    }
}

#[test]
fn a_kept_request_reports_the_authored_data_name() {
    let src = r#"data limit: number = 10
type Item = { id: string }
source fetch(n: number) as shape Item[]
  url "https://notes.example/items/{n}"
component App
  view
    Row()
component Row(n: number = limit)
  resource items = fetch(n) as shape Item[] else empty() keep
  view
    text "items"
"#;
    let e = compile(src).unwrap_err();
    assert_eq!(e.id, "lower-resource-keep-identity");
    assert!(e.message.contains("reads `limit`"), "{e}");
}

#[test]
fn a_default_has_its_props_type() {
    for (prop, col, want) in [
        (
            "sub: number = \"q\"",
            19,
            "the default of `sub` is `string`, where the prop is declared `number`",
        ),
        (
            "sub: number where 1..5 = \"q\"",
            30,
            "the default of `sub` is `string`, where the prop is declared `number`",
        ),
        (
            "sub: enum<\"sm\", \"lg\"> = \"lgg\"",
            29,
            "\"lgg\" is not a declared member; did you mean \"lg\"?",
        ),
        ("sub: string[] = [1]", 21, "is declared `string[]`"),
    ] {
        let (id, message, at) = refusal(prop);
        assert_eq!((id, at), ("type-prop", col), "{message}");
        assert!(message.contains(want), "{message}");
        // The fault is the default's, whatever the uses pass and with no use at all.
        let src = APP.replace("PROP", prop);
        let unused = src.replace("      Row(a=\"x\")\n      Row(a=\"y\")\n", "");
        let e = compile(&unused).unwrap_err();
        assert_eq!((e.id.as_str(), e.message), ("type-prop", message));
    }
    let passed = APP
        .replace("PROP", "sub: number = \"q\"")
        .replace("a=\"x\"", "a=\"x\", sub=1")
        .replace("a=\"y\"", "a=\"y\", sub=2");
    assert_eq!(compile(&passed).unwrap_err().id, "type-prop");
}

#[test]
fn repeated_reads_report_a_bad_default_once() {
    let src = APP
        .replace("PROP", "sub: number where 1..5 = missing")
        .replace("text a", "text `${sub + 1} ${sub}`");
    let file = contract_syntax::parse(&src).unwrap();
    let errors = contract_types::check_all(&file, false, contract_lower::tags::style, None)
        .err()
        .unwrap();
    assert_eq!(errors.len(), 1, "{errors:?}");
    let e = &errors[0];
    assert_eq!(
        (e.id, e.span.line, e.span.col),
        ("type-unknown-name", 14, 30)
    );
}

/// Every use of `Row` stands where `title` also names something else: the
/// root's state, a loop's item, or the prop of a component holding the use.
const SHADOWED: &str = "data title: string = \"file\"
data size: number = 3
component App
  state title = \"root\"
  state size = \"root\"
  action rename
    title = \"new\"
  view
    column
      button `${title}${size}` press=rename
      Row(id=\"state\")
      for title in [\"item\"] key=title
        Row(id=title)
      Card(title=\"card1\")
      Card(title=\"card2\")
component Card(title: string)
  view
    row
      Row(id=title)
component Row(id: string, name: string = title, n: number = size)
  view
    text `${name}${n + 1}` testId=id
";

#[test]
fn a_default_reads_the_files_data_wherever_its_use_stands() {
    use ComponentTier::{Defs, Frames, Inline};
    for tier in [Inline, Defs, Frames] {
        let plan = compile_at_tier(SHADOWED, tier).unwrap();
        let (kernel, config) = (Kernel::with_monospace(), Default::default());
        let r = Runner::boot(plan, EmptySource, kernel, config, "/").unwrap();
        for id in ["state", "item", "card1", "card2"] {
            assert_eq!(text_of(&r, id), "file4", "{tier:?} {id}");
        }
    }
}

#[test]
fn a_scenario_fills_defaults_outside_the_components_scope() {
    let src = "data title: string = \"file\"
component App
  view
    Row()
component Row(name: string = title, n: number = max(2, 1))
  state title = \"own\"
  action max
    title = \"changed\"
  view
    button `${name} ${title}` press=max
assert Row():
  expect name == \"file\"
  expect n == 2
";
    compile(src).unwrap();
}

const FILE_LEVEL: &str = "enum Size = \"sm\" | \"lg\"
data names: string[] = [\"ann\", \"bo\"]
data x: string = \"!\"
fn twice(n: number) -> number = n * 2
type Item = { id: string }
component App
  state hits = 0
  action max
    hits = hits + 1
  view
    column
      button `${hits}` press=max
      Row(id=\"r\")
      Row(id=\"s\", n=1)
component Row
  props
    id: string
    n: number = twice(max(3, 1))
    who: string = names.map(x => x + \"!\").join(\",\")
    size: Size = \"lg\"
    note: string? = none
    items: Item[] = []
    sizes: Size[] = [\"sm\"]
    item: Item = Item(id=\"z\")
  view
    text `${n} ${who} ${size} ${note ?? \"-\"} ${items.length}${sizes.length} ${item.id}` testId=id
";

#[test]
fn a_default_reads_file_level_names() {
    let (_, r) = boot(FILE_LEVEL, EmptySource);
    assert_eq!(text_of(&r, "r"), "6 ann!,bo! lg - 01 z");
    assert_eq!(text_of(&r, "s"), "1 ann!,bo! lg - 01 z");
    let shared = compile_at_tier(FILE_LEVEL, ComponentTier::Frames).unwrap();
    assert_eq!(shared.component_defs.len(), 1);
}

#[test]
fn a_default_keeps_its_call_when_only_one_parent_is_inlined() {
    let src = r#"component App
  state n = 0
  action max
    n = n + 2
  action min
    n = n + 1
  view
    column
      button "add" press=max
      Outer(id="a", max=min)
      Outer(id="b", max=min)
      column popover="auto" id="menu"
        Outer(id="c", max=min)
component Outer(id: string, max: action())
  view
    column
      button "go" press=max
      Row(id=id)
component Row(id: string, v: number = max(3, 1))
  view
    text `${v}` testId=id
"#;
    // A strong element keeps Row inline even in the shared Outer body.
    let render = |src: &str, defs| {
        let (plan, r) = boot(src, EmptySource);
        assert_eq!(plan.component_defs.len(), defs);
        ["a", "b", "c"].map(|id| text_of(&r, id))
    };
    let shared = render(src, 2);
    let inline = render(&src.replace("text `", "strong `"), 1);
    assert_eq!([shared, inline], [["3"; 3]; 2]);
}

#[test]
fn a_default_can_translate_beside_an_action_named_t() {
    let src = APP
        .replace("hit", "t")
        .replace("PROP", "sub: string = t(\"label\")")
        .replace("text a", "text sub");
    let file = contract_syntax::parse(&src).unwrap();
    let en = [("label".into(), "Hello".into())].into();
    let strings = contract::Strings {
        base: "en".into(),
        tables: [("en".into(), en)].into(),
    };
    let checked = contract_types::check_all(
        &file,
        false,
        contract_lower::tags::style,
        Some(strings.into()),
    )
    .unwrap();
    let plan = contract_lower::lower(&checked, &Default::default(), None).unwrap();
    let r = Runner::boot(
        plan,
        EmptySource,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text_of(&r, "x"), "Hello");
}
