use super::{matches_guide, Frame};
use serde_json::Value;

fn attached(window: Frame, safe: Frame, page: Frame) -> bool {
    let bottom = window[1] + window[3];
    page[1] <= safe[1] + 0.5 && matches_guide([[safe[0], page[1], safe[2], bottom - page[1]], page])
}

#[test]
fn compact_attachment_requires_safe_width_and_the_window_bottom() {
    let window = [0., 0., 874., 402.];
    let safe = [62., 0., 750., 382.];
    assert!(attached(window, safe, [62., -2., 750., 404.]));
    assert!(!attached(window, safe, window));
    assert!(!attached(window, safe, safe));
    assert!(!attached(window, safe, [62., 201., 750., 201.]));
    assert!(!attached(window, safe, [124., -2., 626., 404.]));
}

pub(super) fn check_medium(states: &[Value]) {
    let [opening, opened, landscape, large, medium, portrait, expanded, restored] = states else {
        panic!("expected two portrait observations and three stops in each orientation");
    };
    let frame = |s: &Value, key: &str| -> Frame { serde_json::from_value(s[key].clone()).unwrap() };
    let page = |s: &Value| frame(s, "sheetFrame");
    assert!(opened["sheetIdentity"].is_string());
    for s in states {
        assert_eq!(s["sheetIdentity"], opened["sheetIdentity"]);
        assert_eq!(s["hits"]["Done"], "Done");
        let labels = s["labels"].as_array().unwrap();
        for edge in ["left", "right", "top", "bottom"] {
            let id = format!("sheet-detents-medium-root-{edge}-verdict");
            assert!(
                labels
                    .iter()
                    .any(|l| l["testId"] == id && l["text"] == "holds"),
                "{id}"
            );
        }
    }
    for (requested, group) in [
        (
            "medium",
            &[opening, opened, landscape, medium, portrait, restored][..],
        ),
        ("large", &[large, expanded][..]),
    ] {
        for s in group {
            assert!(s["labels"].as_array().unwrap().iter().any(|label| {
                label["testId"] == "sheet-detents-medium-selected" && label["text"] == requested
            }));
        }
    }
    for s in [landscape, large, medium] {
        assert_eq!(s["compactHeight"], true);
        let window = frame(s, "windowBounds");
        let safe = frame(s, "windowGuide");
        assert!(window[2] > window[3] && safe[2] < window[2]);
        assert!(
            attached(window, safe, page(s)),
            "{window:?} {safe:?} {:?}",
            page(s)
        );
        assert!(matches_guide([page(large), page(s)]));
    }
    // Medium is inactive in compact height. The same request takes effect on return.
    for s in [opening, opened, portrait, expanded, restored] {
        assert_eq!(s["compactHeight"], false);
        let bounds = frame(s, "windowBounds");
        assert!(bounds[3] > bounds[2]);
    }
    assert!(page(expanded)[3] > page(opened)[3] + 100.);
    assert!(matches_guide([page(opened), page(portrait)]));
    assert!(matches_guide([page(opened), page(restored)]));
}

pub(super) fn type_note(device: &super::Simulator, identifier: &str) -> super::Result<()> {
    let source = format!(
        r#"import XCTest
final class Observe: XCTestCase {{
  @MainActor func testSheetNote() {{
    let app = XCUIApplication(bundleIdentifier: "{identifier}")
    let field = app.textFields["Note"].firstMatch
    XCTAssertTrue(field.waitForExistence(timeout: 5))
    field.tap()
    XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
    field.typeText("Duo")
    XCTAssertEqual(field.value as? String, "Duo")
  }}
}}"#
    );
    super::drag_ui::run_xctest(device, "testSheetNote", &source)
}

pub(super) fn check_keyboard(before: &Value, typing: &Value, dismissed: &Value) {
    let frame = |v: &Value| -> Frame { serde_json::from_value(v.clone()).unwrap() };
    let keyboard = frame(&typing["windowKeyboard"]);
    assert!(keyboard[3] > typing["windowBottom"].as_f64().unwrap());
    assert_eq!(typing["sheetIdentity"], before["sheetIdentity"]);
    assert!(frame(&typing["sheetFrame"])[3] > frame(&before["sheetFrame"])[3]);
    for (name, guide, scroll) in [
        (
            "sheet-detents",
            &typing["stack"]["contentFrame"],
            &typing["contentScroll"]["frame"],
        ),
        (
            "sheet-detents-medium",
            &typing["sheetContentFrame"],
            &typing["sheetScrollFrame"],
        ),
    ] {
        let mut clear = frame(guide);
        assert!(keyboard[1] < clear[1] + clear[3]);
        clear[3] = keyboard[1] - clear[1];
        assert!(
            matches_guide([clear, frame(scroll)]),
            "{name} {clear:?} {scroll}"
        );
        let id = format!("{name}-root-bottom-verdict");
        assert!(
            typing["labels"]
                .as_array()
                .unwrap()
                .iter()
                .any(|l| l["testId"] == id && l["text"] == "holds"),
            "{id}"
        );
    }
    assert_eq!(dismissed["modalDepth"], 0);
    assert_eq!(
        before["contentScroll"]["frame"],
        dismissed["contentScroll"]["frame"]
    );
}

pub(super) fn sheet_readings<'a>(state: &'a Value, prefix: &str) -> Vec<&'a Value> {
    // Inactive presentations keep their labels. The current sheet can also extend below the fold.
    state["labels"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|label| {
            label["shown"] == true
                || label["testId"]
                    .as_str()
                    .is_some_and(|id| id.starts_with(prefix))
        })
        .collect()
}

#[test]
fn sheet_readings_keep_offscreen_checks_but_exclude_other_presentations() {
    use serde_json::json;

    let rows = [
        json!({"shown":false, "testId":"popover-content-root-left-verdict", "text":"differs"}),
        json!({"shown":false, "testId":"dialog-banner-top-verdict", "text":"holds"}),
        json!({"shown":false, "testId":"sheet-detents-300-tall-verdict", "text":"differs"}),
        json!({"shown":true, "text":"Waiting for measurements"}),
    ];
    let state = json!({"labels":rows});
    assert_eq!(
        sheet_readings(&state, "sheet-detents-"),
        [&rows[2], &rows[3]]
    );
}
