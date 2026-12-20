//! LLP 1162.001: a `source` declared in `app.contract` is checked, written to
//! the plan's `fetches` table, and left out of the data module's types.

const APP: &str = r#"type Current = {
  temperature_2m: number,
}

type Ack = {
  id: string,
}

source weather(latitude: number, place: string) -> Current:
  url "https://API.example.test:443/v1?lat={latitude}&q={place}"
  header "X-Key" "k-{place}"
  pointer "/current"

source save(title: string) -> Ack:
  url "https://api.example.test/items"
  method "POST"
  body json

component App:
  resource now = weather(1, "a") as shape Current
  resource other = loadOther() as shape Current
  mutation saved as shape Ack
  action add:
    send saved = save("Milk")
  view:
    text `${now.temperature_2m} ${other.temperature_2m}`
"#;

#[test]
fn stateless_fetch_grant_only_warns_outside_the_declared_origins() {
    let app = super::diagnostics::App::new("fetch-grant-consumer");
    let path = app.write("app.contract", APP);
    for (target, count) in [
        ("https://api.example.test", 0),
        ("https://*.example.test", 0),
        ("https:", 0),
        ("https://api.example.test:444", 1),
    ] {
        app.write(
            "app.ts",
            &format!("export const grants = `clock\n  net.fetch {target}`;\nexport function loadOther() {{ return {{temperature_2m: 0}}; }}"),
        );
        let report = contract::check_path(&path);
        assert!(report.ok, "{:?}", report.diagnostics);
        assert_eq!(report.diagnostics.len(), count, "{target}");
        let (compiled, warnings) =
            contract::compile_path_for_build(&path, Default::default(), Some("ios"))
                .unwrap()
                .compiled;
        compiled.unwrap();
        assert_eq!(warnings.len(), count, "{target}");
    }
}

#[test]
fn a_declaration_is_written_to_the_plan_with_its_origin() {
    let plan = contract::compile(APP).unwrap();
    let row = plan.fetch_named("weather").expect("the declared row");
    assert_eq!(plan.str(row.method), "GET");
    assert_eq!(plan.str(row.origin), "https://api.example.test");
    assert_eq!(plan.str(row.pointer), "/current");
    let params: Vec<_> = plan.fetch_parts(row.params).map(|(n, _)| n).collect();
    assert_eq!(params, ["latitude", "place"]);
    let headers: Vec<_> = plan.fetch_parts(row.headers).collect();
    assert_eq!(headers, [("X-Key", "k-{place}")]);
    let save = plan.fetch_named("save").unwrap();
    assert_eq!(
        (plan.str(save.method), plan.str(save.body)),
        ("POST", "json")
    );
    assert!(plan.fetch_named("loadOther").is_none());
    assert_eq!(
        exact_data_seam::grants::declared(&plan),
        ["net.fetch https://api.example.test"]
    );
    // The data module answers `loadOther` alone.
    let types = contract::typescript(&plan).unwrap();
    assert!(types.contains("loadOther"), "{types}");
    assert!(
        !types.contains("weather") && !types.contains("\"save\""),
        "{types}"
    );
}

fn refused(src: &str) -> String {
    match contract::compile(src) {
        Ok(_) => panic!("compiled:\n{src}"),
        Err(e) => format!("{} {}", e.id, e.message),
    }
}

#[test]
fn a_declaration_that_names_no_origin_or_disagrees_with_its_call_is_refused() {
    let head = "type S = {\n  n: number,\n}\n";
    let view = "component App\n  resource r = s(1) as shape S\n  view\n    text `${r.n}`\n";
    for (decl, expected) in [
        ("source s(x: number) -> S:\n  url \"https://{x}/a\"\n", "origin is written out"),
        ("source s(x: number) -> S:\n  url \"/a/{x}\"\n", "absolute"),
        ("source s(x: number) -> S:\n  url \"ftp://a.test/{x}\"\n", "`https` or `http`"),
        ("source s(x: number) -> S:\n  url \"https://a.test/{y}\"\n", "names no parameter"),
        ("source s(x: number) -> S:\n  url \"https://a.test/{secret:t}\"\n", "never the URL"),
        ("source s(x: number) -> S:\n  method \"GET\"\n", "needs a `url`"),
        ("source s(x: number) -> S:\n  url \"https://a.test/\"\n  body json\n", "name its `method`"),
        ("source s(x: number) -> S:\n  url \"https://a.test/\"\n  graphql \"{ a }\"\n  method \"POST\"\n", "takes no `method`"),
        ("source s(x: number) -> S:\n  url \"https://a.test/\"\n  header \"Origin\" \"x\"\n", "browser sets itself"),
        ("source s(x: number) -> S:\n  url \"https://a.test/\"\n  pointer \"data\"\n", "JSON Pointer"),
        ("source s(x: string) -> S:\n  url \"https://a.test/{x}\"\n", "type-source-declared"),
    ] {
        let message = refused(&format!("{head}{decl}{view}"));
        assert!(message.contains(expected), "{decl}→ {message}");
    }
    // A record goes in a body, never a URL.
    let message = refused(&format!(
        "{head}source s(x: S) as shape S\n  url \"https://a.test/{{x}}\"\ncomponent App\n  resource r = s(S(n=1)) as shape S\n  view\n    text `${{r.n}}`\n"
    ));
    assert!(message.contains("body json"), "{message}");
}

/// A call's argument is typed by the declared parameter it fills: a member
/// literal is that enum, and `none` or `[]` that option or list.
#[test]
fn a_call_argument_takes_its_declared_parameter_type() {
    let enums = r#"type R = {
  n: number,
}

source search(kind: enum<"a", "b">) -> R:
  url "https://api.example.test/s?k={kind}"

source save(kind: enum<"a", "b">) -> R:
  url "https://api.example.test/save"
  method "POST"
  body json

component App:
  state q = "a"
  resource r = search("a") as shape R
  mutation m as shape R
  action go:
    send m = save("b")
  view:
    text `${r.n} ${q}`
"#;
    let typed = |param: &str, arg: &str| {
        format!(
            "type R = {{\n  n: number,\n}}\n\nsource search({param}) -> R:\n  url \"https://api.example.test/s\"\n  method \"POST\"\n  body json\n\ncomponent App:\n  resource r = search({arg}) as shape R\n  view:\n    text `${{r.n}}`\n"
        )
    };
    let mut failed = Vec::new();
    for src in [
        enums.to_string(),
        typed("tag: string?", "none"),
        typed("ids: string[]", "[]"),
        typed("ids: string[]?", "some([])"),
    ] {
        if let Err(e) = contract::compile(&src) {
            failed.push(format!("{} {}", e.id, e.message));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
    // A literal that is no member, or a string that may be none, is refused.
    for (from, to) in [
        ("search(\"a\")", "search(\"z\")"),
        ("search(\"a\")", "search(q)"),
        ("save(\"b\")", "save(q)"),
    ] {
        let message = refused(&enums.replace(from, to));
        assert!(message.contains("type-source-declared"), "{to}: {message}");
    }
}

/// A state a later action fills can leave the argument's branches disagreeing.
#[test]
fn an_argument_whose_branches_disagree_after_a_write_is_refused() {
    let src = r#"type R = {
  n: number,
}

source search(kind: enum<"a", "b">) as shape R
  url "https://api.example.test/s?k={kind}"

component App
  state pick = none
  resource r = search(match pick { case some(v) => v, case none => "a" }) as shape R
  action set(v)
    pick = some(v)
  view
    column
      button press=set(1)
        text "Set"
      text `${r.n}`
"#;
    let message = refused(src);
    assert!(message.starts_with("type-branches"), "{message}");
}

/// A route's `pages=` call and a placeholder's call are typed the same way.
#[test]
fn pages_and_placeholder_calls_take_their_declared_parameter_types() {
    let pages = |arg: &str| {
        format!(
            "source ids(kind: enum<\"a\", \"b\">) as shape string[]\n  url \"https://api.example.test/ids?k={{kind}}\"\n\nroutes nav\n  home \"/\"\n  item \"/item/:id\" render=build pages=ids({arg})\n\ncomponent App\n  view\n    text \"a\"\n"
        )
    };
    let placeholder = |arg: &str| {
        format!(
            "type R = {{\n  n: number,\n}}\n\nsource search(kind: enum<\"a\", \"b\">) as shape R\n  url \"https://api.example.test/s?k={{kind}}\"\n\ncomponent App\n  resource r = search(\"a\") as shape R else search({arg})\n  view\n    text `${{r.n}}`\n"
        )
    };
    for src in [pages("\"a\""), placeholder("\"b\"")] {
        if let Err(e) = contract::compile(&src) {
            panic!("{} {}\n{src}", e.id, e.message);
        }
    }
    for src in [pages("\"z\""), pages("1"), placeholder("\"z\"")] {
        let message = refused(&src);
        assert!(message.contains("type-source-declared"), "{message}");
    }
}

#[test]
fn a_declaration_outside_the_root_file_is_refused() {
    let dir = std::env::temp_dir().join(format!("exact-declared-root-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "use Card from \"./card.contract\"\ncomponent App\n  view\n    Card()\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("card.contract"),
        "type S = {\n  n: number,\n}\nsource s() -> S:\n  url \"https://a.test/\"\ncomponent Card:\n  view:\n    text \"card\"\n",
    )
    .unwrap();
    let error = contract::compile_path(&dir.join("app.contract")).unwrap_err();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(error.id, "contract-source-root", "{}", error.message);
}

#[test]
fn a_declaration_formats_unchanged() {
    for line in ["", "  refusal \"error\"\n", "  refusal none\n"] {
        let source = APP.replace("  pointer", &format!("{line}  pointer"));
        assert_eq!(contract_syntax::fmt::format(&source).unwrap(), source);
    }
    for name in ["échec", &"é".repeat(64), "two words"] {
        let app = APP.replace("  pointer", &format!("  refusal \"{name}\"\n  pointer"));
        let plan = contract::compile(&app).unwrap();
        let weather = plan.fetch_named("weather").unwrap();
        assert_eq!(plan.refusal_field(weather.source), Some(name));
    }
}

#[test]
fn refusal_must_name_one_http_member_at_its_declaration() {
    let source = "source read() -> string:\n  url \"https://posts.example\"";
    let api = "api demo:\n  url \"https://posts.example\"";
    let app = "\ncomponent App:\n  view:\n    text \"ok\"\n";
    for declaration in [
        "refusal \"\"",
        "refusal \"reason\"",
        "refusal \"/error\"",
        "refusal \"data.error\"",
        "refusal \"a/b\"",
        "refusal \"   \"",
        "refusal \"constructor\"",
        "refusal \"prototype\"",
        "refusal \"__proto__\"",
        "refusal \"a\u{7f}\"",
        &format!("refusal \"{}\"", "a".repeat(129)),
        &format!("refusal \"{}a\"", "é".repeat(64)),
        "refusal 1",
        "refusal error",
        "refusal \"error\" \"code\"",
        "refusal \"error\"\n  refusal \"detail\"",
    ] {
        for (prefix, suffix) in [
            (source, ""),
            (api, "\n  source read() -> string:\n    refusal none"),
        ] {
            let input = format!("{prefix}\n  {declaration}{suffix}{app}");
            let Err(e) = contract::compile(&input) else {
                panic!("{input}")
            };
            assert!(e.message.contains("refusal"), "{e:?}");
            assert_eq!(e.span.line, declaration.lines().count() as u32 + 2, "{e:?}");
        }
    }
    let remote = source.replace("-> string", "as remote X3RS");
    assert!(refused(&format!("{api}\n  refusal none{app}")).contains("refusal"));
    assert!(refused(&format!("{remote}\n  refusal \"error\"{app}")).contains("refusal"));
}
