use super::{close, duo_presentations, frame, json, label, Result, Value};

const BUTTONS: [(&str, &str); 3] = [
    ("reach-plain", "Teal"),
    ("reach-stop", "Orange"),
    ("reach-border", "Indigo"),
];

pub(in super::super) fn capture(
    device: &super::super::Simulator,
    identifier: &str,
    record: &Value,
    i: usize,
    shot: &str,
    access: bool,
) -> Result<Option<std::path::PathBuf>> {
    use super::super::super::paint_capture::{near, Screenshot};
    let state = &record["walk"][i];
    if access {
        check_access(device, identifier, state)?;
    }
    let path = device.screenshot(shot)?;
    let image = Screenshot::open(&path);
    let scale = record["scale"].as_f64().unwrap();
    for (id, _) in BUTTONS {
        let [x, y, w, h] = frame(&state["artLayout"][id]);
        // Stay off the caption, stroke and tab bar.
        let sample_x = match id {
            "reach-plain" => x + 8.,
            "reach-border" => x + w - 8.,
            _ => x + w / 2.,
        };
        let sample = |dy| image.at_point([sample_x, y + dy], scale);
        let inside = sample(8.);
        let below = sample(h + 3.);
        if near(inside, below) != extends(i, id) {
            return Err(format!("step {i} {id}: inside {inside:?}, below {below:?}").into());
        }
    }
    Ok(Some(path))
}

fn extends(i: usize, id: &str) -> bool {
    id != "reach-stop" && !matches!(i, 3 | 5)
}

fn check_access(device: &super::super::Simulator, identifier: &str, state: &Value) -> Result<()> {
    let mut source = format!(
        r#"import XCTest
final class Observe: XCTestCase {{
  @MainActor func testReach() {{
    let app = XCUIApplication(bundleIdentifier: "{identifier}")
    func check(_ name: String, _ expected: CGRect) {{
      let button = app.buttons[name]
      XCTAssertTrue(button.waitForExistence(timeout: 5), name)
      XCTAssertTrue(button.isHittable, name)
      let actual = button.frame
      XCTAssertEqual(actual.minX, expected.minX, accuracy: 0.5, name)
      XCTAssertEqual(actual.minY, expected.minY, accuracy: 0.5, name)
      XCTAssertEqual(actual.width, expected.width, accuracy: 0.5, name)
      XCTAssertEqual(actual.height, expected.height, accuracy: 0.5, name)
    }}
"#
    );
    for (id, name) in BUTTONS {
        let [x, y, w, h] = frame(&state["artLayout"][id]);
        source.push_str(&format!(
            r#"    check("{name}", CGRect(x: {x}, y: {y}, width: {w}, height: {h}))
"#
        ));
    }
    source.push_str("  }\n}\n");
    super::super::drag_ui::run_xctest(device, "testReach", &source)
}

#[test]
#[ignore = "compares surface paint, controls and scrolling with the mounted safe guide"]
fn duo_reach_keeps_paint_out_of_hit_targets_and_geometry() -> Result<()> {
    let steps = [
        json!({"check-edge-art":"yes","wait-for-clock":"settle"}),
        json!({"press":"Teal","wait-for-clock":"settle","check-reach":"access"}),
        json!({"press":"Open gap","wait-for-clock":"settle"}),
        json!({"press":"Close gap","wait-for-clock":"settle","check-reach":"paint"}),
        json!({"press":"Stop paint","wait-for-clock":"settle"}),
        json!({"press":"Extend paint","wait-for-clock":"settle","check-reach":"paint"}),
        json!({"press":"Indigo","wait-for-clock":"settle","check-reach":"paint"}),
        json!({"observe-wake-pair":"yes","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("Reach", "/safe-areas/reach", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for (i, s) in states.iter().enumerate().skip(1) {
        let m = &s["artLayout"];
        let [left, y, width, h] = frame(&m["safe"]);
        let [_, top, _, height] = frame(&m["owner"]);
        let bottom = y + h - if i == 3 { 16. } else { 0. };
        let [sx, sy, sw, sh] = frame(&m["reach-scroll"]);
        let [vx, vy, vw, vh] = frame(&m["reach-visible"]);
        assert!(
            close(sx, left) && close(sw, width) && close(sy, top) && close(sy + sh, bottom - 56.),
            "{i} {m}"
        );
        assert!(
            close(vx, left) && close(vw, width) && close(vy, y) && close(vy + vh, bottom - 56.),
            "{i} {m}"
        );
        assert!(
            super::first_row(frame(&m["safe"]), frame(&m["reach-first"])),
            "{i} {m}"
        );
        assert!(close(m["reach-adjusted"].as_f64().unwrap(), y - top));
        let read = |id| label(s, id)["text"].as_str().unwrap();
        assert!(close(read("reach-top").parse().unwrap(), y - top));
        let bottoms: Vec<f64> = read("reach-bottoms")
            .split_whitespace()
            .map(|n| n.parse().unwrap())
            .collect();
        assert_eq!(bottoms.len(), 3);
        assert!(
            bottoms.iter().all(|b| close(*b, bottom - top)),
            "{i} {bottoms:?}"
        );
        for (id, name) in BUTTONS {
            if matches!(i, 1 | 3 | 5 | 6) {
                let caption = label(s, &format!("reach-caption-{name}"));
                assert!(caption["ink"].as_u64().unwrap() > 20, "{i} {caption}");
            }
            let rect = frame(&m[id]);
            let fill = frame(&m[format!("{id}-fill")]);
            let extended = extends(i, id);
            let end = if extended { top + height } else { bottom };
            assert!(
                close(rect[1] + rect[3], bottom) && close(rect[3], 56.),
                "{i} {m}"
            );
            assert!(
                close(fill[1], rect[1]) && close(fill[1] + fill[3], end),
                "{i} {m}"
            );
            assert_eq!(m[format!("{id}-tap")], true, "{i} {m}");
            assert_eq!(m[format!("{id}-outside")], false, "{i} {m}");
        }
        assert_eq!(label(s, "reach-observed")["text"], "0 0 0");
        if i >= 2 {
            assert_eq!(
                label(s, "reach-picked")["text"],
                if i >= 7 { "Indigo" } else { "Teal" }
            );
        }
    }
    assert_eq!(states[8]["clockWakes"], 0);
    assert_eq!(states[8]["clockRevision"], states[7]["clockRevision"]);
    Ok(())
}
