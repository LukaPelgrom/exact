//! What a route passes to its component is checked against the prop that takes
//! it, and a query default against its parameter's type (LLP 1212 D2).

use std::path::Path;

const ID: &str = "route-param-type";

fn app(rows: &str, prop: &str, view: &str) -> String {
    format!(
        "type Note = {{\n  id: string,\n}}\n\nenum Sort = New | Old\n\nroutes nav:\n  home \"/\"\n  other \"/other/:id\"\n{rows}\n\ncomponent App:\n  view:\n    main:\n      outlet\n\ncomponent Item({prop}):\n  view:\n    column:\n      {view}\n"
    )
}

/// The id and message of every refusal, none when the source compiles.
fn refusals(source: &str) -> Vec<(String, String)> {
    match contract::compile_path_source_all(Path::new("app.contract"), source, false) {
        Ok(_) => Vec::new(),
        Err(all) => all.into_iter().map(|e| (e.id, e.message)).collect(),
    }
}

fn refused(source: &str) -> String {
    match refusals(source).as_slice() {
        [(id, message)] if id == ID => message.clone(),
        other => panic!("expected one {ID}, got {other:?}\n{source}"),
    }
}

/// The outlet decodes `uint` and `int` for a number or a number-carried ID and
/// `bool` for a bool, and passes the text of the URL to every other prop.
#[test]
fn each_parameter_type_fits_only_the_props_its_decoded_value_fits() {
    let kinds = ["", ": string", ": uint", ": int", ": bool", ": Sort"];
    // A prop type and the parameter types that fit it.
    let props: [(&str, &[&str]); 11] = [
        ("string", &kinds),
        ("Id<Note>", &kinds),
        ("number", &[": uint", ": int"]),
        ("bool", &[": bool"]),
        ("Id<Note, number>", &[": uint", ": int"]),
        ("Sort", &[]),
        ("enum<\"New\", \"Old\">", &[]),
        ("string?", &[]),
        ("number?", &[]),
        ("string[]", &[]),
        ("Note", &[]),
    ];
    for (ty, fits) in props {
        for kind in kinds {
            let rows = [
                format!("  item \"/item/:id{kind}\" Item"),
                format!("  item \"/item\" ?id{kind} Item"),
            ];
            for row in rows {
                let source = app(&row, &format!("id: {ty}"), "text(\"item\")");
                if fits.contains(&kind) {
                    assert_eq!(refusals(&source), [], "{source}");
                } else {
                    refused(&source);
                }
            }
        }
    }
}

/// The edits a refusal names leave nothing to refuse.
#[test]
fn a_mismatch_names_the_edit_that_compiles() {
    let path = |kind: &str| format!("  item \"/item/:id{kind}\" Item");
    let query = |kind: &str| format!("  item \"/item\" ?id{kind} Item");
    let show = "text(`${id}`)";
    let format = "text(formatId(id))";
    let open = "link(\"Open\", href=path(\"other\", id))";
    for (row, prop, fix, edits) in [
        (
            path(""),
            "id: number",
            "`Item` takes `id: number`, but `:id` on route `item` is a `string`: write `:id: uint`, or declare `id: string`",
            vec![(path(": uint"), "id: number", show), (path(""), "id: string", show)],
        ),
        (
            query(": uint"),
            "id: bool",
            "`id` on route `item` is a `uint`: write `id: bool`, or declare `id: number`",
            vec![(query(": bool"), "id: bool", show), (query(": uint"), "id: number", show)],
        ),
        (
            path(": uint"),
            "id: number?",
            "a route always passes a value; declare `id: number`",
            vec![(path(": uint"), "id: number", show)],
        ),
        (
            path(""),
            "id: number?",
            "a route always passes a value; write `:id: uint`, and declare `id: number`",
            vec![(path(": uint"), "id: number", show)],
        ),
        (
            path(": uint"),
            "id: string?",
            "a route always passes a value; declare `id: string`",
            vec![(path(": uint"), "id: string", show)],
        ),
        (
            path(": Sort"),
            "id: Sort",
            "a route passes an enum parameter as text; declare `id: string`",
            vec![(path(": Sort"), "id: string", show)],
        ),
        (
            path(""),
            "id: Id<Note, number>",
            "write `:id: uint`, or declare `id: Id<Note>`",
            vec![(path(": uint"), "id: Id<Note, number>", format), (path(""), "id: Id<Note>", open)],
        ),
        (
            path(": uint"),
            "id: Id<Note>?",
            "declare `id: Id<Note>`",
            vec![(path(": uint"), "id: Id<Note>", format)],
        ),
        (
            path(": bool"),
            "id: Id<Note, number>?",
            "write `:id: uint` and declare `id: Id<Note, number>`, or declare `id: Id<Note>`",
            vec![(path(": uint"), "id: Id<Note, number>", format), (path(": bool"), "id: Id<Note>", format)],
        ),
    ] {
        let message = refused(&app(&row, prop, "text(\"item\")"));
        assert!(message.ends_with(fix), "{message}");
        for (row, prop, view) in edits {
            assert_eq!(refusals(&app(&row, prop, view)), [], "{row} {prop}");
        }
    }
}

/// The reads of a mistyped value are refused too, at the route's line or in the
/// component. They follow from the one mistake, so only it is reported.
#[test]
fn a_mismatch_replaces_the_refusals_it_causes() {
    let rows = [
        "  item \"/item/:id\" Item",
        "  item \"/item\" ?id: string Item",
    ];
    for (prop, view) in [
        ("id: number", "text(`${id + 1}`)"),
        ("id: number", "text(\"item\", padding=id)"),
        ("id: bool", "text(id ? \"yes\" : \"no\")"),
        ("id: bool", "text(\"item\", aria-hidden=id)"),
        ("id: string?", "text(id ?? \"none\")"),
        ("id: enum<\"New\", \"Old\">", "text(id)"),
    ] {
        for row in rows {
            refused(&app(row, prop, view));
        }
    }
}

#[test]
fn a_nested_route_repeats_the_type_of_its_parents_parameter() {
    let source = |edit: &str| {
        app(
            &format!("  item \"/item/:id: uint\" Item\n    edit \"/item/:id{edit}/edit\" Item"),
            "id: number",
            "text(`${id}`)",
        )
    };
    assert_eq!(refusals(&source(": uint")), []);
    let message = refused(&source(""));
    assert!(message.contains("`:id` on route `edit`"), "{message}");
}

#[test]
fn every_mistyped_parameter_of_a_path_is_named() {
    let source = app(
        "  item \"/item/:id/:open\" ?page: string = \"1\" Item",
        "id: number, open: bool, page: number",
        "text(\"item\")",
    );
    let all = refusals(&source);
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all.iter().all(|(id, _)| id == ID), "{all:?}");
    assert!(all[0].1.contains("write `:id: uint`"), "{all:?}");
    assert!(all[0].1.contains("write `:open: bool`"), "{all:?}");
    assert!(all[1].1.contains("write `page: uint`"), "{all:?}");
}

#[test]
fn a_query_reports_both_an_incompatible_prop_and_an_invalid_default() {
    for (default, prop, view) in [
        ("zz", "page: bool", "text(page ? \"yes\" : \"no\")"),
        ("", "page: number?", "text(\"item\")"),
    ] {
        let row = format!("  item \"/item\" ?page: uint = {default:?} Item");
        let message = refused(&app(&row, prop, view));
        assert!(message.contains("declare `page: number`"), "{message}");
        assert!(
            message.contains(&format!("cannot default to {default:?}")),
            "{message}"
        );
    }
}

#[test]
fn a_query_default_is_a_value_of_its_parameters_type() {
    let source = |query: &str, prop: &str| {
        app(
            &format!("  item \"/item\" ?{query} Item"),
            prop,
            "text(`${q}`)",
        )
    };
    for (query, prop) in [
        ("q: uint = 3", "q: number"),
        ("q: int = -3", "q: number"),
        ("q: bool = true", "q: bool"),
        ("q: Sort = Old", "q: string"),
        ("q: string = 5", "q: string"),
        // An empty default is the text of an absent value.
        ("q: string = \"\"", "q: string"),
        ("q: uint = \"\"", "q: string"),
        ("q: Sort = \"\"", "q: string"),
    ] {
        assert_eq!(refusals(&source(query, prop)), [], "{query}");
    }
    for (query, prop, said) in [
        ("q: uint = \"zz\"", "q: number", "default to \"zz\""),
        ("q: uint = \"zz\"", "q: string", "default to \"zz\""),
        ("q: uint = -3", "q: number", "default to \"-3\""),
        ("q: uint = 1.5", "q: number", "default to \"1.5\""),
        ("q: uint = \"\"", "q: number", "default to \"\""),
        ("q: bool = maybe", "q: bool", "expected `true` or `false`"),
        ("q: bool = \"\"", "q: bool", "expected `true` or `false`"),
        ("q: Sort = Nope", "q: string", "expected one of: New, Old"),
    ] {
        let message = refused(&source(query, prop));
        assert!(message.contains("`q` on route `item`"), "{message}");
        assert!(message.contains(said), "{message}");
    }
    // A route without a component declares the default for its URLs alone.
    for default in ["zz", ""] {
        let row = format!("  item \"/item\" ?q: uint = {default:?}");
        refused(&app(&row, "q: string", "text(q)"));
    }
    let text = app("  item \"/item\" ?q: string = \"\"", "q: string", "text(q)");
    assert_eq!(refusals(&text), []);
}

#[test]
fn an_empty_typed_default_needs_a_prop_that_reads_the_query_as_text() {
    let source = |path: &str, prop: &str| {
        let row = format!("  item \"/item{path}\" ?id: bool = \"\" Item");
        app(&row, prop, "text(\"item\")")
    };
    for prop in ["id: string", "id: Id<Note>"] {
        assert_eq!(refusals(&source("", prop)), []);
        refused(&source("/:id: uint", prop));
    }
    refused(&source("", "url: string"));
    refused(&source("/:id: uint", "id: number"));
}

#[test]
fn a_visit_preserves_leading_zeroes_in_a_path_id_and_a_default_id() {
    use crate::exact_runner::from_plan_viewport;
    use exact_engine_api::{Answered, Engine, Question, DEFAULT_VIEWPORT};

    let source = app(
        "  item \"/item/:id\" ?related: string = \"007\" Item",
        "id: Id<Note>, related: Id<Note>",
        "text(`${formatId(id)}/${formatId(related)}`, testId=\"ids\")",
    );
    let plan = contract::compile(&source).unwrap();
    let mut engine = from_plan_viewport(plan, 1, DEFAULT_VIEWPORT).unwrap();
    engine.open("/item/001").unwrap();
    let find = Question::Find {
        test_id: "ids".into(),
    };
    let Answered::Node(Some(node)) = engine.sync(find).unwrap() else {
        panic!("missing routed IDs");
    };
    assert_eq!(
        engine.sync(Question::Text { node }).unwrap(),
        Answered::Texts(vec!["001/007".into()])
    );
}

#[test]
fn a_routed_id_can_be_compared_and_formatted() {
    for (row, prop) in [
        ("  item \"/item/:id\" Item", "id"),
        ("  item \"/item\" ?id: string = \"007\" Item", "id"),
        ("  item \"/item\" Item", "url"),
        ("  item \"/item\" Item", "visitId"),
    ] {
        let view = format!("text({prop} == parseId<Note>(\"007\") ? \"found\" : formatId({prop}))");
        let source = app(row, &format!("{prop}: Id<Note>"), &view);
        assert_eq!(refusals(&source), [], "{source}");
    }
}

#[test]
fn displaying_a_routed_id_requires_format_id() {
    let row = "  item \"/item/:id: uint\" Item";
    for prop in ["id: Id<Note>", "id: Id<Note, number>"] {
        for view in ["text(id)", "text(\"item\", testId=id)"] {
            let errors = refusals(&app(row, prop, view));
            assert!(
                matches!(errors.as_slice(), [(id, message)]
                if id == "lower-attr-type" && message.contains("formatId")),
                "{errors:?}"
            );
        }
        assert_eq!(refusals(&app(row, prop, "text(formatId(id))")), []);
    }
}

/// An ID gets the value and the default that its carrier gets.
#[test]
fn an_id_prop_is_decoded_as_its_carrier() {
    let plan = |query: &str, ty: &str| {
        let source = app(
            &format!("  item \"/item\" ?id: {query} Item"),
            &format!("id: {ty}"),
            "link(\"Open\", href=path(\"other\", id))",
        );
        contract::compile(&source).unwrap().encode()
    };
    let text = "string = \"first\"";
    assert_eq!(plan(text, "Id<Note>"), plan(text, "string"));
    for number in ["uint = 3", "int = -3", "uint"] {
        assert_eq!(plan(number, "Id<Note, number>"), plan(number, "number"));
        assert_ne!(plan(number, "Id<Note, number>"), plan(number, "string"));
    }
}

/// The URL, the visit's id and its entry reach the props of those names, and no
/// parameter declares their types.
#[test]
fn a_prop_named_for_the_visit_takes_what_the_visit_passes() {
    let row = "  item \"/item\" Item";
    for prop in [
        "url: string",
        "visitId: string",
        "visitId: Id<Note>",
        "entry: Entry",
    ] {
        assert_eq!(refusals(&app(row, prop, "text(\"item\")")), [], "{prop}");
    }
    for (prop, view, fix) in [
        (
            "url: number",
            "text(\"item\", padding=url)",
            "declare `url: string`",
        ),
        (
            "visitId: number",
            "text(\"item\", padding=visitId)",
            "declare `visitId: string`",
        ),
        (
            "visitId: bool",
            "text(\"item\")",
            "declare `visitId: string`",
        ),
        ("entry: string", "text(\"item\")", "declare `entry: Entry`"),
    ] {
        let message = refused(&app(row, prop, view));
        assert!(message.contains("route `item` passes"), "{message}");
        assert!(message.ends_with(fix), "{message}");
    }
    // A parameter of that name is what reaches the prop.
    let declared = "  item \"/item\" ?url: uint Item";
    assert_eq!(
        refusals(&app(declared, "url: number", "text(\"item\")")),
        []
    );
}
