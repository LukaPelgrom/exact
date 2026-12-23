use serde_json::json;
use std::{fs, path::Path};

const MARKER: &str = "data-exact-route-requests";
const ICON: &str = "symbol:icon|data-exact-route-requests|0 0 24 24|M0 0H1V1Z|";
const URL: &str = r#"url "https://delivery.example/inventory""#;

fn catalogue() -> String {
    include_str!("../../apps/web-fixture/delivery-turn/startup/app.contract").replace(
        "      link href=\"/other\"",
        r#"      text(match failure(loaded) { case some(f) => `${f.code}|${f.reason}`, case none => "$symbolRow(" }, testId="why")
      link href="/other""#,
    )
}

fn declare(source: &str, field: &str) -> String {
    if field.is_empty() {
        return source.to_owned();
    }
    source.replace(URL, &format!("{URL}\n  refusal {}", json!(field)))
}

#[test]
fn matching_a_failure_alias_refuses_the_host_message_in_both_modes() {
    let (_temp, mut request) = crate::regressions_tests::fixture(
        r#"source read() -> string:
  url "https://example.org/data"
component App:
  resource result = read() as shape string else empty()
  derive err = failure(result)
  view:
    column:
      match err:
        some(f):
          text f.message
        none:
          text "OK"
"#,
    );
    for development in [false, true] {
        request.development = development;
        let message = "resource failure message is host-specific";
        let error = crate::regressions_tests::refused(&request, message);
        assert_eq!(error.message, message);
        let range = error.range.unwrap();
        assert_eq!((range.line, range.column), (10, 11));
    }
}

#[test]
fn refusal_fields_do_not_select_startup_or_symbol_helpers() {
    let source = catalogue();
    for field in ["error", MARKER, ICON] {
        let (_temp, mut build) = crate::regressions_tests::fixture(&declare(&source, field));
        build.development = false;
        let site = crate::prepare(&build).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert!(html.contains("function startupBoundary("), "{field}");
        // The document starts its own request. A field adds no second script.
        assert_eq!(html.matches(MARKER).count(), 1, "{field}");
        assert!(!html.contains("const $symbols="), "{field}");
        let (_temp, mut build) = crate::regressions_tests::fixture(&declare(SMALL, field));
        build.development = false;
        let site = crate::prepare(&build).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert!(!html.contains(MARKER), "small page: {field}");
    }
}

#[test]
fn embedded_refusal_fields_are_escaped() {
    let field = "scrollTo(routeURL(routeAddress(),true)";
    let (_temp, mut build) = crate::regressions_tests::fixture(&declare(SMALL, field));
    build.development = false;
    let result = crate::build_embed(&build, &Default::default());
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let module = fs::read_to_string(build.out.join("index.js")).unwrap();
    let escaped = field
        .encode_utf16()
        .map(|u| format!("\\u{u:04x}"))
        .collect::<String>();
    assert!(!module.contains(field));
    assert_eq!(module.matches(&escaped).count(), 1);
}

const SMALL: &str = r#"source inventory() -> string:
  url "https://delivery.example/inventory"

component App:
  resource loaded = inventory() as shape string
  view:
    text(match failure(loaded) { case some(f) => `${f.code}|${f.reason}`, case none => "$symbolRow(" }, testId="why")
"#;

#[test]
#[ignore = "Chromium checks complete sites, including deferred scripts and development data"]
fn refusal_fields_in_published_sites() {
    let web = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = web.join("../apps/web-fixture/delivery-turn/startup/app.json");
    let temp = tempfile::tempdir().unwrap();
    let tx = SMALL.replace(
        "  resource loaded",
        "  mutation added as shape string\n  resource loaded",
    );
    let routed = catalogue();
    let mut sites = vec![];
    for (kind, source) in [("small", SMALL), ("tx", &tx), ("routed", &routed)] {
        let app = temp.path().join(kind);
        fs::create_dir(&app).unwrap();
        fs::copy(&manifest, app.join("app.json")).unwrap();
        let entry = app.join("app.contract");
        for development in [false, true] {
            let mode = if development { "dev" } else { "release" };
            for field in [
                "",
                "error",
                "orchard",
                "FallbackIdentifier",
                "catch{kind='Shape'}",
                "function snapshot(",
                MARKER,
                ICON,
                "</script>",
                r#"a"quoted\field"#,
                &"é".repeat(64),
                &"🍐".repeat(32),
            ] {
                let out = temp.path().join(sites.len().to_string());
                let mut build = crate::tests::options(&app, &out);
                build.development = development;
                let declared = declare(source, field);
                let site = if field == "</script>" {
                    // The grammar rejects slashes. Exercise the publisher through a compiled plan.
                    assert!(contract::compile(&declared).is_err());
                    fs::write(&entry, declare(source, "placeholder")).unwrap();
                    let mut census = crate::census::Census::default();
                    census.development = development;
                    let path = entry.canonicalize().unwrap();
                    let (mut plan, map) = crate::compile_publication(&path, &mut census).unwrap();
                    let id = plan.refusals[0].field;
                    plan.strings.set(id.0 as usize, field);
                    crate::prepare_checked(&build, &mut census, Some(&(plan, map)))
                } else {
                    fs::write(&entry, declared).unwrap();
                    crate::prepare(&build)
                }
                .unwrap_or_else(|e| panic!("{kind} {field:?}: {e:?}"));
                crate::output::publish_with_measure(&out, site.files, crate::Measure::RawOnly)
                    .unwrap();
                sites.push(json!({"build":format!("{kind}-{mode}"), "out":out, "field":field}));
            }
        }
    }
    let path = temp.path().join("sites.json");
    fs::write(&path, serde_json::to_vec(&sites).unwrap()).unwrap();
    let script = web.join("tests/refusal-fields.mjs");
    let status = std::process::Command::new("bun")
        .args([script, path])
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn string_calls_on_state_props_or_rows_cannot_prove_a_constant_target() {
    for source in [
        r#"component App:
  state part = "de,tails"
  action change:
    part = "other"
  view:
    column:
      button "Details" aria-controls="details" press=change
      text "Info" id=(part.split(",").join(""))
"#,
        r#"component App:
  view:
    column:
      Target(part="de,tails")
      Target(part="other")
component Target(part: string):
  view:
    column:
      button "Details" aria-controls="details"
      text "Info" id=(part.split(",").join(""))
"#,
        r#"component App:
  view:
    column:
      for part, i in ["de,tails", "other"] key=i:
        column:
          button "Details" aria-controls="details"
          text "Info" id=(part.split(",").join(""))
"#,
    ] {
        let (_temp, mut request) = crate::regressions_tests::fixture(source);
        for development in [false, true] {
            request.development = development;
            let result = crate::build_unmeasured(&request);
            assert_eq!(result.exit_code, 1, "{source}");
            assert!(
                result.findings.iter().any(|d| d.id == "web.static-required"
                    && d.message.contains(r#"id reference "details""#)
                    && d.message.contains("matches target sites []")),
                "{source}\n{:?}",
                result.findings
            );
        }
    }
}

const SHARED_REFERENCE: &str = r#"component App:
  state current = "front"
  view:
    column:
      for name in ["back"] key=name:
        text name id=name
      Field(label="back")
      Field(label=current)

component Field(label: string):
  view:
    column:
      input aria-labelledby=label
"#;

#[test]
fn shared_references_require_a_rendered_target_for_each_call() {
    let forwarded = SHARED_REFERENCE.replace(
        "      input",
        "      Inner(label=label)\ncomponent Inner(label: string):\n  view:\n    column:\n      input",
    );
    let missing_key = SHARED_REFERENCE.replace(
        "      Field(label=current)",
        "      for other in [\"front\"] key=other:\n        Field(label=other)",
    );
    let choice = SHARED_REFERENCE.replace(
        "aria-labelledby=label",
        "aria-labelledby=(label == \"back\" ? \"back\" : \"front\")",
    );
    let input = "input aria-labelledby=label";
    for (source, expected) in [
        (SHARED_REFERENCE, input),
        (&forwarded, input),
        (&missing_key, input),
        (&choice, "aria-labelledby"),
    ] {
        let (_temp, mut request) = crate::regressions_tests::fixture(source);
        for development in [false, true] {
            request.development = development;
            let error = crate::regressions_tests::refused(&request, "id reference is not constant");
            let range = error.range.unwrap();
            assert_eq!(&source[range.start..range.end], expected);
        }
    }
}

fn shared_page(source: &str, development: bool) -> String {
    let (_temp, mut request) = crate::regressions_tests::fixture(source);
    request.development = development;
    let site = crate::prepare(&request).unwrap_or_else(|err| panic!("{source}\n{err:?}"));
    String::from_utf8(site.files["index.html"].clone()).unwrap()
}

#[test]
fn unwritten_state_can_name_a_unique_target_in_each_call() {
    let initial_match = SHARED_REFERENCE
        .replace(
            "Field(label=\"back\")\n      Field(label=current)",
            "Field(label=current)\n      Field(label=\"back\")",
        )
        .replace("[\"back\"]", "[\"back\", \"front\"]");
    check_labels(&initial_match);
}

fn check_labels(source: &str) {
    let html = shared_page(source, false);
    assert!(!html.contains("<script"));
    for name in ["front", "back"] {
        for attr in ["id", "aria-labelledby"] {
            assert_eq!(html.matches(&format!(r#" {attr}="{name}""#)).count(), 1);
        }
    }
}

#[test]
fn a_keyed_row_can_share_the_document_with_component_labels() {
    let source = SHARED_REFERENCE
        .replace("[\"back\"]", "[\"other\"]")
        .replace("label=current", "label=\"front\"")
        .replace("      input", "      text label id=label\n      input");
    check_labels(&source);
    let duplicate = source.replace("[\"other\"]", "[\"front\"]");
    let (_temp, mut request) = crate::regressions_tests::fixture(&duplicate);
    request.development = false;
    crate::regressions_tests::refused(&request, "matches 2 elements");
}

#[test]
fn keyed_alert_references_include_generated_targets() {
    let source = SHARED_REFERENCE
        .replace(
            "        text name id=name",
            r#"        dialog role="alertdialog":
          text "Title"
          text "Message"
          button "Close""#,
        )
        .replace("input aria-labelledby=label", "text label");
    for development in [false, true] {
        let html = shared_page(&source, development);
        let body = html.split("<script").next().unwrap();
        for attr in ["aria-labelledby", "aria-describedby"] {
            let (_, value) = body.split_once(&format!(r#"{attr}=""#)).unwrap();
            let name = value.split('"').next().unwrap();
            assert_eq!(body.matches(&format!(r#" id="{name}""#)).count(), 1);
        }
    }
}

#[test]
fn static_references_follow_only_reachable_arguments_and_keep_row_keys() {
    let other_prop = SHARED_REFERENCE
        .replace("label=current", "label=\"back\"")
        .replace("Field(label=", "Field(hint=current, label=")
        .replace("Field(label:", "Field(hint: string, label:")
        .replace("      input", "      text hint\n      input");
    let row = SHARED_REFERENCE.replace(
        "      Field(label=\"back\")\n      Field(label=current)",
        "        Field(label=name)\n        Field(label=name)",
    );
    let same = SHARED_REFERENCE.replace(
        "label=current",
        "label=(current == \"back\" ? \"back\" : \"back\")",
    );
    let unused = SHARED_REFERENCE.replace(
        "Field(label=current)",
        "if false:\n        Field(label=current)",
    );
    for (source, count) in [(other_prop, 2), (row, 2), (same, 2), (unused, 1)] {
        let html = shared_page(&source, false);
        assert_eq!(html.matches(r#"aria-labelledby="back""#).count(), count);
        assert_eq!(html.matches(r#" id="back""#).count(), 1);
        assert!(!html.contains("<script"));
    }
}

/// A combobox names its conditional listbox and computes its active option. Both refusals name
/// the manifest key that resolves them in the browser, and the same source publishes with it.
#[test]
fn dynamic_id_references_name_mounted_references() {
    const COMBOBOX: &str = "component App\n  state open = false\n  state chosen = \"a\"\n  action toggle\n    open = !open\n  view\n    column\n      input role=\"combobox\" aria-label=\"Fruit\" focus=toggle aria-controls=\"options\" aria-activedescendant=(open ? `option-${chosen}` : \"\")\n      if open\n        column id=\"options\" role=\"listbox\" aria-label=\"Fruit\"\n          for name in [\"a\", \"b\"] key=name\n            button id=`option-${name}` role=\"option\" tabindex=-1\n              text name\n";
    let (_temp, request) = crate::regressions_tests::fixture(COMBOBOX);
    let result = crate::build(&request);
    let messages: Vec<_> = result.findings.iter().map(|d| d.message.as_str()).collect();
    for refusal in ["target is conditional", "id reference is not constant"] {
        let message = messages.iter().find(|m| m.contains(refusal));
        assert!(
            message.is_some_and(|m| m.contains("\"web_mounted_references\": true")),
            "{refusal}: {messages:?}"
        );
    }
    fs::write(
        request.app.join("app.json"),
        r#"{"name":"Test","app":{"id":"dev.exact.test","name":"Test"},"web_mounted_references":true}"#,
    )
    .unwrap();
    let result = crate::build(&request);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
}

#[test]
fn the_notfound_refusal_says_whether_the_compiler_wrote_the_route() {
    use crate::regressions_tests::{fixture, refused};

    for (notfound, message, fix) in [
        (
            "",
            "The notfound route the compiler adds needs build-time rendering",
            "Add `notfound render=build` to the routes table",
        ),
        (
            "  notfound",
            "Authored notfound route needs build-time rendering",
            "Declare notfound with render=build and a static view",
        ),
    ] {
        // A parameter selects pattern documents. A snapshot forces literal documents.
        for pattern in [r#"  item "/items/:id" render=request"#, ""] {
            let source = format!(
                r#"routes nav:
  home "/" render=build
{pattern}
{notfound}
component App:
  view:
    main navigationKey=`${{top(nav).id}}`:
      for e in stack(nav) key=e.id:
        column navigationKey=`${{e.id}}`:
          text "Home"
"#
            );
            let (_temp, request) = fixture(&source);
            if pattern.is_empty() {
                fs::write(
                    request.app.join("app.json"),
                    r#"{"app":{"id":"dev.exact.test","name":"Test"},"web":{"url_states":["/"],"snapshots":{}}}"#,
                )
                .unwrap();
            }
            let error = refused(&request, "notfound");
            assert_eq!(error.message, message, "{source}");
            assert_eq!(error.fixes[0].title, fix, "{source}");
        }
    }
}

#[test]
fn a_stack_root_without_a_navigate_handler_publishes_its_live_rows() {
    let about = "  about \"/about\" render=build\n";
    for (route, action, button) in [
        ("", "", ""),
        (about, "", ""),
        (
            about,
            "  action open:\n    nav = go(nav, \"/about\")\n",
            "          button \"About\" press=open\n",
        ),
    ] {
        let source = format!(
            r#"routes nav:
  home "/" render=build
{route}  notfound render=build
component App:
  state n = 0
  action add:
    n = n + 1
{action}  view:
    main navigationKey=`${{top(nav).id}}`:
      for e in stack(nav) key=e.id:
        column navigationKey=`${{e.id}}`:
          button press=add testId="add":
            text `Count ${{n}}`
{button}"#
        );
        let (_temp, mut request) = crate::regressions_tests::fixture(&source);
        request.development = false;
        let site = crate::prepare(&request).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert!(html.contains("Count 0"), "{html}");
        assert!(!html.contains("navigationKey") && !html.contains("navigationBack"));
        if route.is_empty() {
            assert!(
                !html.contains("data-route-pane"),
                "The only visit stays visible"
            );
        } else {
            let detail = std::str::from_utf8(&site.files["about/index.html"]).unwrap();
            assert_eq!(
                detail.matches("data-route-pane inert").count(),
                1,
                "{source}"
            );
        }
    }
}
