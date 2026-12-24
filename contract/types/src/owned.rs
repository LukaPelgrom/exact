//! Component-owned requests at their uses (LLP 1191 S4b): what a child may
//! own depends on where it is used, which only the expanded root shows.

use super::{File, Sink, TypeError, Types};

/// A route's screen in an outlet asks its host's source once for each
/// visit; a use of that component anywhere else would own a row of the
/// host's one answer per use (`check_children` refuses that for any other
/// child). Refused at each such use.
pub(crate) fn host_rows_by_placement(
    file: &File,
    types: &Types,
    expanded: &contract_syntax::Expanded,
    sink: &mut Sink,
) {
    for row in &expanded.owned {
        if !types.shapes.route_components.contains(&row.component) {
            continue;
        }
        let Some(r) = (expanded.root.resources.iter()).find(|r| r.name == row.name) else {
            continue;
        };
        // A device fact holds no app data and opens no request: a row of it
        // per use is allowed here as `check_children` allows it in any child.
        if !exact_plan::host_owned_source(&r.source) || contract_syntax::inline::device_fact(r) {
            continue;
        }
        let (root, name) = (&file.components[0].name, &row.component);
        let resource = r.name.split('#').next().unwrap_or_default();
        sink.push(TypeError::new("type-child-resource", format!(
                "`{}` is the host's, one answer for the app, and `{name}` is used here outside a route's `outlet`, where each use would own a row of it: render `{name}` only through `routes`, or declare `resource {resource} = {}(…)` in `{root}` and pass `{name}` its value as a prop",
                r.source, r.source
            ), row.span));
    }
}

#[cfg(test)]
const ROW: &str = "component App:
  view:
    column:
      for id in [1, 2] key=id:
        Row(id=id)

component Row:
  props:
    id: number
  resource name = getName(id) as shape string
  view:
    text name
";

#[cfg(test)]
fn diagnostics(source: &str) -> Vec<(&'static str, u32, u32)> {
    let file = contract_syntax::parse(source).unwrap();
    crate::check_all(&file, false, |_| false, None)
        .err()
        .unwrap_or_default()
        .into_iter()
        .map(|e| (e.id, e.span.line, e.span.col))
        .collect()
}

#[test]
fn a_keyed_row_allows_independent_reads_and_reports_unsafe_uses_once() {
    let source = ROW;
    let placement = ("syntax-child-request-place", 5, 9);
    assert_eq!(diagnostics(source), []);
    let mutation = source.replace("  resource", "  mutation saved as shape string\n  resource");
    assert_eq!(diagnostics(&mutation), [placement]);
    assert_eq!(
        diagnostics(&mutation.replace("Row(id=id)", "Row(id=id)\n      text missing")),
        [placement, ("type-unknown-name", 6, 12)]
    );
    for app in [
        source.replace("column:", "list virtualized=true:"),
        source.replace("Row(id=id)", "if id == 1:\n          Row(id=id)"),
        source.replace("Row(id=id)", "for x in [1] key=x:\n          Row(id=id)"),
        source.replace(
            "Row(id=id)",
            "Frame():\n          @header when id == 1:\n            Row(id=id)",
        ) + "component Frame:\n  slot header\n  view:\n    column:\n      @header\n",
    ] {
        let errors = diagnostics(&app);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].0, placement.0);
    }
    let indexed = source.replace("for id in", "for id, i in");
    for app in [
        indexed.replace("key=id", "key=i"),
        indexed.replace("Row(id=id)", "Row(id=i)"),
        source.replace("for id in [1, 2]", "let ids = [1, 2]\n      for id in ids"),
        source.replace("Row(id=id)", "let v = id\n        Row(id=v)"),
        source.replace(
            "resource name = getName(id)",
            "resource first = lookup(id) as shape number\n  resource name = getName(first)",
        ),
        source.replace(
            "resource name = getName(id)",
            "state local = 1\n  resource name = getName(local)",
        ),
    ] {
        let errors = diagnostics(&app);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].0, "syntax-child-request-state");
    }
    for usage in [
        "view:\n    text (pending(name) ? \"Wait\" : name)",
        "view:\n    text (failed(name) ? \"Error\" : name)",
        "view:\n    text (failure(name)?.code ?? name)",
        "view:\n    text (current(name) ? name : \"Wait\")",
        "view:\n    match name:\n      case Ok(value):\n        text value\n      case _:\n        text \"Wait\"",
        "view:\n    Frame():\n      text (pending(name) ? \"Wait\" : name)\ncomponent Frame:\n  slot\n  view:\n    column:\n      children",
        "derive busy = name is Pending\n  view:\n    text (busy ? \"Wait\" : name)",
        "action reload:\n    refresh name\n  view:\n    button name press=reload",
    ] {
        let app = source.replace("view:\n    text name", usage);
        assert_eq!(diagnostics(&app), [placement], "{usage}");
    }
}

#[test]
fn keyed_row_enum_keeps_its_type_through_a_local() {
    let app = ROW
        .replace("shape string", r#"shape enum<"a", "b">"#)
        .replace("text name", "let value = name\n    Label(value=value)")
        + "component Label(value: enum<\"a\", \"b\">):\n  view:\n    text value\n";
    assert_eq!(diagnostics(&app), []);
}

#[test]
fn keyed_row_device_facts_must_be_shared() {
    let app = "type VP = {\n  width: number,\n}\n".to_owned()
        + &ROW
            .replace("getName(id) as shape string", "exactViewport() as shape VP")
            .replace("text name", "text name.width.toString()");
    assert_eq!(diagnostics(&app), []);
    let gated = app.replace("exactViewport()", "exactViewport() when id == 1");
    assert_eq!(diagnostics(&gated), [("syntax-child-request-place", 13, 3)]);
}

#[test]
fn keyed_row_idle_is_an_outcome_even_when_it_only_reads_the_gate() {
    for gate in [" when id == 1", ""] {
        let app = ROW
            .replace("getName(id)", &format!("getName(id){gate}"))
            .replace("text name", "text (name is Idle ? \"Idle\" : name)");
        assert_eq!(diagnostics(&app), [("syntax-child-request-place", 10, 3)]);
    }
}

#[test]
fn a_refused_keyed_child_leaves_no_partial_requests() {
    let two = ROW.replace(
        "  resource name",
        "  resource first = lookup(id) as shape number\n  resource name",
    );
    for read in [
        "getName(id) with 1 as shape string",
        "getName(id) as shape string keep",
        "getName(id) as shape string else fallback()",
        "getName(id, cursor)\n    pages cursor: string\n    next page => none\n    limit 3\n    as shape string",
    ] {
        let app = two.replace("getName(id) as shape string", read);
        let file = contract_syntax::parse(&app).unwrap();
        let (expanded, errors) = contract_syntax::inline::expand_all(&file, false);
        let [error] = errors.as_slice() else {
            panic!("{read}: {errors:?}");
        };
        assert_eq!(error.id, "syntax-child-request-place");
        assert_eq!(error.span, file.components[1].resources[1].span);
        assert!(expanded.owned.is_empty(), "{:?}", expanded.owned);
        assert!(expanded.root.resources.is_empty());
    }
}

#[test]
fn a_child_list_resource_points_to_the_root_and_a_prop() {
    let header = r#"source read(id: string) -> string:
  url "https://example.invalid/read/{id}"

component App:"#;
    let requests = r#"  state ids: string[2] = ["a", "b"]
  resource group = read(ids.join(",")) as shape string
  resource names = read(id) for id in ids as shape string"#;
    let check = |source: &str| {
        let file = contract_syntax::parse(source).unwrap();
        crate::check_all(&file, false, |_| false, None).map(|_| ())
    };
    let errors = check(&format!(
        r#"{header}
  view:
    Names()

component Names:
{requests}
  view:
    text names.join(", ")"#
    ))
    .unwrap_err();
    let [error] = errors.as_slice() else {
        panic!("{errors:?}");
    };
    assert_eq!(
        (error.id, error.span.line, error.span.col),
        ("syntax-child-request-place", 11, 3)
    );
    assert_eq!(
        error.message,
        "Declare the list resource `names` and its input list in the root component `App`. Pass the results to `Names` as a prop."
    );
    check(&format!(
        r#"{header}
{requests}
  view:
    Names(values=names)

component Names(values: string[]):
  view:
    text values.join(", ")"#
    ))
    .unwrap();
}
