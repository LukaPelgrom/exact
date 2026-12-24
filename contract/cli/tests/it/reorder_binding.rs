//! Arrange payloads preserve exact string keys; physical admission is Runner-owned.
use crate::exact_runner::Kernel;
use crate::exact_runner::{DataError, DataSource, Event, Runner};
use exact_kernel_style::PropId;
use exact_plan::{EventKind, Value};

struct Rows;
impl DataSource for Rows {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::list(vec![Value::str(""), Value::str("a,🦀\n")]))
    }
}
fn source(params: &str, target: &str, callback: &str) -> String {
    format!("component App\n  state received = \"initial\"\n  resource rows = rows() as shape string[]\n  action receive({params})\n    received = item\n  view\n    list id=\"arrange\" virtualized=true height=200 reorderdrop={callback} testId=\"list\"\n      for x in rows key=x\n        column reorderFor={target} testId=`grip-${{x}}`\n          text x\n")
}

fn vertical_list() -> String {
    source(
        "item: string, before: option<string>",
        "\"arrange\"",
        "receive",
    )
}

#[test]
fn reorder_prop_event_roundtrip_and_exact_payload_types() {
    let p = contract::compile(&vertical_list()).unwrap();
    let p = exact_plan::Plan::decode(&p.encode()).unwrap();
    let mut r = Runner::boot(p, Rows, Kernel::with_monospace(), Default::default(), "/").unwrap();
    assert_eq!(PropId::from_name("reorderFor").unwrap() as u16, 77);
    assert_eq!(EventKind::from_name("reorderdrop").unwrap() as u8, 17);
    let list = r
        .kernel()
        .node_by_key(r.kernel().find_by_test_id("list")[0])
        .unwrap()
        .id;
    assert_eq!(r.handlers_of(list), vec![EventKind::Reorderdrop]);
    r.dispatch(
        list,
        Event::ReorderDrop {
            item: "a,🦀\n".into(),
            before: Some(String::new()),
        },
    )
    .unwrap();
    assert_eq!(r.slot("received"), Some(&Value::str("a,🦀\n")));
    assert_eq!(EventKind::Transformrelease as u8, 16);
    assert_eq!(PropId::TransformDragFor as u16, 76);
}
#[test]
fn reorder_handler_rejects_wrong_option_and_key_types_after_currying() {
    for params in [
        "item: number, before: option<string>",
        "item: string, before: string",
        "item: string, before: option<number>",
        "item: string",
    ] {
        let invalid = source(params, "\"arrange\"", "receive")
            .replace("received = item", "received = \"constant\"");
        let error = contract::compile(&invalid).unwrap_err().to_string();
        assert!(
            error.contains("handler-type")
                || error.contains("handler-payload")
                || error.contains("handler-arity"),
            "{error}"
        );
    }
    assert!(contract::compile(&source(
        "item: string, before: option<string>",
        "12",
        "receive"
    ))
    .is_err());
    contract::compile(&source(
        "origin: string, item: string, before: option<string>",
        "\"arrange\"",
        "receive(\"curried\")",
    ))
    .unwrap();
}

#[test]
fn reorderdrop_refuses_a_numeric_index_as_the_row_key() {
    let src = r#"component App
  state rows = ["a", "b", "c", "d", "e", "f", "g", "h"]
  state dropped = ""
  action receive(item: string, before: option<string>)
    dropped = item
  view
    list id="arrange" testId="list" virtualized=true height=100 reorderdrop=receive
      for name in rows key=rows.indexOf(name)
        column reorderFor="arrange" testId=`grip-${name}` height=20
          text name
"#;
    let e = contract::compile(src).unwrap_err();
    assert_eq!(
        (e.id.as_str(), e.message.as_str(), e.span.line, e.span.col),
        (
            "lower-reorder-key",
            "`reorderdrop` passes row keys as strings, so key this `for` by a string that identifies the item, not by a `number`",
            8,
            33,
        )
    );
}

#[test]
fn numeric_keys_remain_valid_for_collections_without_reorderdrop() {
    let base = vertical_list();
    let numeric = base
        .replace("shape string[]", "shape number[]")
        .replace("text x", "text `${x}`");
    assert_eq!(
        contract::compile(&numeric).unwrap_err().id,
        "lower-reorder-key"
    );
    let plain = numeric.replace(" reorderdrop=receive", "");
    contract::compile(&plain).unwrap();
    contract::compile(&base.replace("shape string[]", r#"shape enum<"0", "1">[]"#)).unwrap();
}

fn tile_grid() -> String {
    vertical_list()
        .replace("virtualized=true", r#"display="flex" flex-wrap="wrap""#)
        .replace(
            "column reorderFor",
            "column width=100 height=100 reorderFor",
        )
}

#[test]
fn mounted_grid_reorder_requires_one_keyed_tile_and_a_host_that_moves_it() {
    let source = tile_grid();
    let app = crate::diagnostics::App::new("tile-order");
    let path = app.write("app.contract", &source);
    contract::compile_path_ported_for_target(&path, "web").unwrap();
    for target in ["ios", "android", "macos", "linux", "windows"] {
        let errors = contract::compile_path_ported_for_target(&path, target)
            .err()
            .expect("native grid drag needs horizontal sibling offsets");
        let e = &errors[0];
        assert_eq!(
            (e.id.as_str(), e.span.line),
            ("lower-reorder-collection", 7)
        );
        for hint in [target, "reorderdrop", "virtualized=true"] {
            assert!(e.message.contains(hint), "{e}");
        }
    }
    for (from, to, error) in [
        ("key=x", "key=0", "lower-reorder-key"),
        (
            "reorderdrop",
            "reorderGroup=\"board\" reorderdrop",
            "lower-reorder-group",
        ),
        (
            "text x",
            "text x\n        text x",
            "lower-reorder-collection",
        ),
        (
            "flex-wrap=\"wrap\"",
            "flex-wrap=\"nowrap\"",
            "lower-reorder-collection",
        ),
    ] {
        assert_eq!(
            contract::compile(&source.replace(from, to)).unwrap_err().id,
            error
        );
    }
}

#[test]
fn mounted_tile_bounds_include_styles_and_respect_inline_overrides() {
    let grid = tile_grid().replace("width=100 height=100", "class=Tile");
    let styled = format!("style Tile\n  width=100\n  height=100\n{grid}");
    contract::compile(&styled).unwrap();
    contract::compile(&styled.replace(
        "class=Tile",
        r#"class=Tile border="3px solid blue" border-color=(x == "a" ? "blue" : "gray")"#,
    ))
    .unwrap();
    let absolute = styled.replace("height=100", "height=100\n  position=\"absolute\"");
    let inline = absolute.replace("class=Tile", "class=Tile width=100 height=100");
    assert_eq!(
        contract::compile(&inline).unwrap_err().id,
        "lower-reorder-collection"
    );
    contract::compile(&inline.replace("class=Tile", "class=Tile position=\"relative\"")).unwrap();
    for attr in [
        r#"display="none""#,
        r#"padding=(x == "a" ? 1 : 0)"#,
        r#"border=(x == "a" ? "4px solid blue" : "1px solid gray")"#,
        r#"border-left=(x == "a" ? "4px solid blue" : "1px solid gray")"#,
        r#"border-width=4 border-style=(x == "a" ? "solid" : "none")"#,
        r#"border-top-width=4 border-top-style=(x == "a" ? "solid" : "none")"#,
    ] {
        let invalid = styled.replace("class=Tile", &format!("class=Tile {attr}"));
        assert_eq!(
            contract::compile(&invalid).err().map(|e| e.id),
            Some("lower-reorder-collection".into()),
            "{attr}"
        );
    }
}

#[test]
fn saved_plans_require_a_grid_capable_host_even_without_locations() {
    let path = std::path::Path::new("tiles.plan");
    let plan = contract::compile(&vertical_list()).unwrap();
    contract::check_plan_target(&plan, "linux", None, path).unwrap();
    for opt in ["", "virtualized=false"] {
        let grid = tile_grid().replace("display=", &format!("{opt} display="));
        let plan = exact_plan::Plan::decode(&contract::compile(&grid).unwrap().encode()).unwrap();
        contract::check_plan_target(&plan, "web", None, path).unwrap();
        let errors = contract::check_plan_target(&plan, "linux", None, path).unwrap_err();
        assert_eq!(errors[0].id, "lower-reorder-collection");
    }
}

#[test]
fn preview_and_native_admission_locate_each_grid() {
    let path = std::path::Path::new("app.contract");
    let mut session = contract::CompileSession::new();
    session.set_contract_overlay(
        path,
        r#"component App:
  state result = ""
  action move(item: string, before: string?):
    result = item
  view:
    column:
      list id="a" display="flex" flex-wrap="wrap" reorderdrop=move:
        for x in ["a", "b"] key=x:
          column width=100 height=100 reorderFor="a"
      list id="b" display="grid" grid-template-columns="100px 100px" reorderdrop=move:
        for x in ["a", "b"] key=x:
          column width=100 height=100 reorderFor="b"
      dialog:
        ::backdrop:
          background-color="red"
        text "Edit"
"#,
    );
    session
        .check_target(path, Some("web"), &mut Default::default())
        .unwrap();
    for host in [Some("ios"), None] {
        let errors = session
            .check_target(path, host, &mut Default::default())
            .err()
            .expect("web only");
        let lines: Vec<_> = errors
            .iter()
            .filter(|e| e.id == "lower-reorder-collection")
            .map(|e| e.span.line)
            .collect();
        assert_eq!(lines, [7, 10], "{errors:?}");
        if host.is_some() {
            assert!(errors.iter().any(|e| e.message.contains("::backdrop")));
        }
    }
}
