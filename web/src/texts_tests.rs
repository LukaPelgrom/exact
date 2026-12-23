const _: &str = include_str!("../ratchets/texts.toml");
use std::fs;

fn install_tables(app: &std::path::Path) {
    let fixture = crate::expr_tests::repository().join("apps/web-fixture/texts/strings");
    let strings = app.join("strings");
    fs::create_dir(&strings).unwrap();
    for file in ["en.json", "de.json", "de-AT.json"] {
        fs::copy(fixture.join(file), strings.join(file)).unwrap();
    }
}

fn publish(request: &crate::Build) -> String {
    let result = crate::build(request);
    assert_eq!(
        result.verdict,
        exact_op::Verdict::Pass,
        "{:?}",
        result.findings
    );
    fs::read_to_string(request.out.join("index.html")).unwrap()
}

#[test]
fn unused_tables_leave_the_page_byte_identical() {
    let (_temp, mut request) =
        crate::regressions_tests::fixture("component App:\n  view:\n    text \"Hello\"\n");
    request.development = false;
    let plain = publish(&request);
    install_tables(&request.app);
    request.out = request.out.with_file_name("with-tables");
    assert_eq!(plain, publish(&request));
    assert!(!request.out.join("exact-texts").exists());
}

#[test]
fn localized_text_byte_row_and_separate_translation_assets() {
    let app = crate::expr_tests::repository().join("apps/web-fixture/texts");
    let source = fs::read_to_string(app.join("app.contract")).unwrap();
    for route in ["", crate::expr_tests::days::BUILD_ROUTE] {
        let source = format!("{route}{source}");
        let (_temp, mut request) = crate::regressions_tests::fixture(&source);
        request.development = false;
        install_tables(&request.app);
        let html = publish(&request);
        assert!(html.contains(">1 items<") && html.contains(">Add<"));
        if route.is_empty() {
            let failures = crate::expr_tests::bytes("texts", &html);
            assert!(failures.is_empty(), "{}", failures.join("\n"));
        }
        assert!(!html.contains("Dinge") && !html.contains("Sachen"));
        let asset =
            |locale| fs::read_to_string(request.out.join(format!("exact-texts/{locale}.json")));
        assert_eq!(
            asset("de").unwrap(),
            r#"{"add":"Mehr","count":"{n} Dinge"}"#
        );
        assert_eq!(asset("de-AT").unwrap(), r#"{"count":"{n} Sachen"}"#);
        assert!(asset("en").is_err());
    }
}

/// A page with translations asks for the reader's language as it opens, so even a long page
/// starts without waiting for input.
#[test]
fn a_long_page_with_translations_starts_as_it_opens() {
    let app = crate::expr_tests::repository().join("apps/web-fixture/texts");
    let source = fs::read_to_string(app.join("app.contract")).unwrap();
    let rows: String = (0..320)
        .map(|i| {
            format!(
                "      if count > {i}:\n        text `Row {i} of a long page, now ${{count}}`\n"
            )
        })
        .collect();
    let source = format!("{}{source}{rows}", crate::expr_tests::days::BUILD_ROUTE);
    for (translated, waits) in [(false, true), (true, false)] {
        let (_temp, mut request) = crate::regressions_tests::fixture(&source);
        request.development = false;
        install_tables(&request.app);
        if !translated {
            for file in ["de.json", "de-AT.json"] {
                fs::remove_file(request.app.join("strings").join(file)).unwrap();
            }
        }
        assert_eq!(publish(&request).contains("function _boot("), waits);
    }
}
