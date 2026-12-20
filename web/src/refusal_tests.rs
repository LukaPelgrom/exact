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
fn refusal_fields_do_not_select_startup_or_symbol_helpers() {
    let source = catalogue();
    for field in ["error", MARKER, ICON] {
        let (_temp, mut build) = crate::regressions_tests::fixture(&declare(&source, field));
        build.development = false;
        let site = crate::prepare(&build).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert!(html.contains("function startupBoundary("), "{field}");
        assert!(!html.contains(MARKER), "{field}");
        assert!(!html.contains("const $symbols="), "{field}");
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
