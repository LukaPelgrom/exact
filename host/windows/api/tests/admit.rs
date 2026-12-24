//! The package and its admission (LLP 1271.000).
use exact_plan::Plan;
use exact_windows_api::{admit, decode, describe, encode, keeps, App, Art, Runner};
use sha2::{Digest, Sha256};
use std::path::Path;

fn plan(source: &str) -> Plan {
    contract::compile(source).unwrap_or_else(|e| panic!("{e}\n{source}"))
}

fn view(body: &str) -> Plan {
    plan(&format!(
        "component App:\n  view:\n    column:\n      {body}\n"
    ))
}

fn refused(plan: &Plan) -> String {
    admit(plan, &App::default())
        .err()
        .unwrap_or_default()
        .iter()
        .map(|r| r.message.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn hello() -> (exact_windows_api::App, Plan) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../apps/apple-text");
    let source = std::fs::read_to_string(root.join("app.contract")).unwrap();
    (describe(&root, false).unwrap(), plan(&source))
}

#[test]
fn a_text_app_uses_the_smallest_program() {
    assert_eq!(admit(&hello().1, &hello().0).unwrap(), Runner::Plain);
}

#[test]
fn a_package_round_trips() {
    let (app, plan) = hello();
    let bytes = encode(&app, &plan, &Art::default()).unwrap();
    let (read, back, _) = decode(&bytes, Runner::Plain).unwrap();
    assert_eq!((read, back.encode()), (app, plan.encode()));
}

#[test]
fn seeded_a_changed_byte_is_refused_everywhere() {
    let (app, plan) = hello();
    let bytes = encode(&app, &plan, &Art::default()).unwrap();
    for index in (0..bytes.len()).step_by(97) {
        let mut bad = bytes.clone();
        bad[index] ^= 1;
        let error = decode(&bad, Runner::Plain).unwrap_err();
        assert!(error.contains("damaged"), "{index}: {error}");
    }
}

#[test]
fn seeded_another_protocol_is_refused_before_the_plan() {
    let (app, plan) = hello();
    let mut bytes = encode(&app, &plan, &Art::default()).unwrap();
    let split = bytes[32..].iter().position(|&b| b == b'\n').unwrap() + 32;
    // Neither a wrong plan nor a wrong protocol may reach the plan decoder.
    bytes.truncate(split + 1);
    let digest = Sha256::digest(&bytes[32..]);
    bytes[..32].copy_from_slice(&digest);
    let error = decode(&bytes, Runner::Standard).unwrap_err();
    assert!(error.contains("another version"), "{error}");
}

/// Each construct used to be accepted without being performed.
#[test]
fn seeded_what_the_window_does_not_perform_is_refused() {
    for (body, reason) in [
        (
            "text \"a\" text-transform=\"uppercase\"",
            "`text-transform`",
        ),
        // Decoration reaches only the text it is written on.
        (
            "column text-decoration-line=\"underline\"",
            "`text-decoration-line` on this element",
        ),
        (
            "column border-top-style=\"dashed\" border-top-width=1",
            "`border-style-top` only as a literal `solid`, `none`",
        ),
        ("text \"a\" box-shadow=\"0 1px 2px #000\"", "`box-shadow`"),
        ("text \"Photo\" rotate=5", "Remove `rotate`"),
        ("column overflow-y=\"auto\"", "`scroll` or a list"),
        ("input type=\"date\" aria-label=\"Day\"", "`date`"),
        ("textarea aria-label=\"Letter\"", "`textarea`"),
        ("input type=\"radio\" aria-label=\"Yes\"", "`radio`"),
        ("column transition=\"opacity 1s\"", "`transition"),
    ] {
        let found = refused(&view(body));
        assert!(found.contains(reason), "{body}: {found:?}");
    }
}

#[test]
fn seeded_a_command_is_accepted_only_in_the_forms_that_run() {
    let using = |call: &str| {
        refused(&plan(&format!(
            "component App:\n  action go:\n    {call}\n  view:\n    column:\n      button press=go testId=\"a\":\n        text \"Go\"\n      list virtualized=true id=\"rows\" height=80:\n        for i in range(9) key=i:\n          row height=20:\n            text `${{i}}`\n"
        )))
    };
    assert_eq!(using("scrollIntoView(\"a\")"), "");
    let row = using("scrollIntoView(\"rows\", 4, block=\"nearest\")");
    assert_eq!(
        row,
        "Windows does not run `scrollIntoView` with these arguments yet."
    );
    let window = using("reload()");
    assert_eq!(window, "Windows does not run the command `reload` yet.");
}

/// The runner sends these with the rules of LLP 1271.004 D3, and no others.
#[test]
fn seeded_only_json_writes_to_a_safe_address_are_accepted() {
    let request = |url: &str, options: &str| {
        plan(&format!(
            "source change(id: number) -> number:\n  url \"{url}\"\n{options}\ncomponent App:\n  mutation saved as shape number\n  action save:\n    send saved = change(1)\n  view:\n    button press=save:\n      text \"Save\"\n"
        ))
    };
    let app = App::default();
    for method in ["POST", "PATCH"] {
        let plan = request(
            "https://a.example/x",
            &format!("  method \"{method}\"\n  body json\n"),
        );
        assert_eq!(refused(&plan), "", "{method}");
        assert!(keeps(&app, &plan));
    }
    for (url, options) in [
        ("https://a.example/x", "  method \"PUT\"\n  body json\n"),
        ("https://a.example/x", "  method \"DELETE\"\n"),
        ("http://a.example/x", "  method \"POST\"\n"),
    ] {
        let found = refused(&request(url, options));
        assert!(
            found.contains("Windows cannot send"),
            "{options}: {found:?}"
        );
    }
    assert!(!keeps(&app, &hello().1));
}

#[test]
fn changing_options_name_the_select_once_and_offer_fixed_options() {
    let menu = |options| view(&format!("select aria-label=\"Plan\":\n        {options}"));
    assert_eq!(refused(&menu("option \"Team\"")), "");
    let changing = menu(
        "if true:\n          option \"Team\"\n        for id in [\"pro\"] key=id:\n          option id",
    );
    let refusals = admit(&changing, &App::default()).unwrap_err();
    assert_eq!(refusals.len(), 1, "{refusals:?}");
    assert!(refusals[0].message.contains("select.options"));
    assert!(refusals[0].message.contains("Use fixed options"));
    let parent = changing.regions[0].parent.unwrap();
    assert_eq!(
        refusals[0].sites,
        [exact_core_plan::AdmissionSite::Node(parent)]
    );
}

#[test]
fn a_refusal_names_each_place_once() {
    let plan = plan(
        "component App:\n  view:\n    column:\n      text \"a\" box-shadow=\"0 1px 2px #000\"\n      text \"b\" box-shadow=\"none\"\n",
    );
    let refusals = admit(&plan, &App::default()).unwrap_err();
    assert_eq!(refusals.len(), 1, "{refusals:?}");
    assert_eq!(refusals[0].sites.len(), 2);
}

#[test]
fn a_window_reads_its_size_and_rejects_nonsense() {
    let dir = tempfile::tempdir().unwrap();
    let write = |window: &str| {
        let json = format!(
            r#"{{"app":{{"id":"a.b","name":"A"}},"host":{{"windows":{{"window":{window}}}}}}}"#
        );
        std::fs::write(dir.path().join("app.json"), json).unwrap();
        describe(dir.path(), false)
    };
    let app = write(r#"{"width":400,"minWidth":500}"#).unwrap();
    assert_eq!((app.window.width, app.window.min_width), (500., 500.));
    assert!(write(r#"{"width":0}"#).unwrap_err().contains("width"));
    assert!(write(r#"{"depth":3}"#).unwrap_err().contains("depth"));
}

#[test]
fn seeded_an_app_id_cannot_leave_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    for id in ["..", "a/b.c", "a..b", "con.app", "a.b ", "plain"] {
        let json = serde_json::json!({"app": {"id": id, "name": "A"}});
        std::fs::write(dir.path().join("app.json"), json.to_string()).unwrap();
        assert!(describe(dir.path(), false).is_err(), "{id}");
    }
}

#[test]
fn seeded_an_app_that_keeps_data_needs_its_own_id() {
    let plan = plan("component App:\n  state n = 0 persist\n  view:\n    text `${n}`\n");
    let folder = tempfile::tempdir().unwrap();
    let app = describe(folder.path(), false).unwrap();
    let refusals = admit(&plan, &app).unwrap_err();
    assert!(refusals[0].message.contains("app.id"), "{refusals:?}");
    assert!(admit(&hello().1, &app).is_ok());
    let app = App {
        id: "com.example.counter".into(),
        ..app
    };
    assert_eq!(admit(&plan, &app).unwrap(), Runner::Standard);
}

#[test]
fn seeded_the_app_must_start_on_a_page_it_has() {
    let (app, plan) = hello();
    let app = App {
        start: "/settings".into(),
        ..app
    };
    let refusals = admit(&plan, &app).unwrap_err();
    assert!(refusals[0].message.contains("start_url"), "{refusals:?}");
}

#[test]
fn seeded_a_post_that_loads_a_page_is_refused() {
    let source = |use_it: &str| {
        plan(&format!(
            r#"source search(tag: string) -> string:
  url "https://example.com/search"
  method "POST"
  body json

component App:
{use_it}
"#
        ))
    };
    let app = App {
        id: "com.example.search".into(),
        start: "/".into(),
        ..App::default()
    };
    let read = source("  resource found = search(\"a\")\n  view:\n    text found");
    let refusals = admit(&read, &app).unwrap_err();
    assert!(refusals[0].message.contains("send"), "{refusals:?}");
    let write = source("  mutation found as shape string\n  action go:\n    send found = search(\"a\")\n  view:\n    button press=go:\n      text \"Go\"");
    assert_eq!(admit(&write, &app).unwrap(), Runner::Standard);
}
