use super::{duo_presentations, json, Frame, Result};
use serde_json::Value;

fn near(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() <= 0.5
}

fn frame(note: &Value, key: &str) -> Frame {
    serde_json::from_value(note[key].clone()).unwrap_or_else(|_| panic!("missing {key} in {note}"))
}

fn bottom([_, y, _, height]: Frame) -> f64 {
    y + height
}

fn clears_once(note: &Value, reaches: bool) -> bool {
    let [x, _, width, _] = frame(note, "safe");
    let safe_bottom = bottom(frame(note, "safe"));
    let target = if reaches {
        bottom(frame(note, "owner"))
    } else {
        safe_bottom
    };
    let area @ [left, top, w, _] = frame(note, "frame");
    let container = frame(note, "container");
    let adjusted = frame(note, "adjusted");
    near(left, x)
        && near(w, width)
        && near(top, safe_bottom - 88.)
        && near(bottom(area), target)
        && (0..4).all(|edge| {
            let overlap = if edge == 2 { target - safe_bottom } else { 0. };
            near(container[edge] + adjusted[edge], 12. + overlap)
        })
}

#[test]
fn note_rejects_short_reach_and_duplicate_clearance() {
    let mut note = json!({
        "safe":[0, 60, 382, 584], "owner":[0, 0, 466, 678],
        "frame":[0, 556, 382, 122], "container":[12, 12, 46, 12], "adjusted":[0, 0, 0, 0]
    });
    assert!(clears_once(&note, true));
    note["adjusted"][2] = json!(34);
    assert!(!clears_once(&note, true));
    note["container"][2] = json!(12);
    assert!(clears_once(&note, true));
    note["adjusted"][2] = json!(0);
    assert!(!clears_once(&note, true));
    note["frame"][3] = json!(88);
    assert!(clears_once(&note, false));
    assert!(!clears_once(&note, true));
}

#[test]
#[ignore = "measure the native editor and both ends of its text in a mounted controller"]
fn duo_native_editor_keeps_its_text_above_the_local_edge() -> Result<()> {
    let steps = [
        json!({"note-edge":"select","wait-for-clock":"settle"}),
        json!({"press":"Stop reach","wait-for-clock":"settle"}),
        json!({"note-edge":"24","wait-for-clock":"settle"}),
        json!({"press":"Extend reach","wait-for-clock":"settle"}),
        json!({"note-edge":"0","wait-for-clock":"settle"}),
        json!({"note-edge":"end","wait-for-clock":"settle"}),
        json!({"press":"Stop reach","wait-for-clock":"settle"}),
        json!({"note-edge":"end","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("NativeViews", "/safe-areas/native-views", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    let initial = &states[1]["note"];
    let baseline = bottom(frame(initial, "safe"));
    // TextKit's caret extends above the line box. Use the same editor without reach.
    let inset = frame(&states[2]["note"], "first")[1] - frame(&states[2]["note"], "frame")[1];
    for (i, state) in states.iter().enumerate().skip(1) {
        let note = &state["note"];
        let reaches = matches!(i, 1 | 4 | 5 | 6);
        assert!(clears_once(note, reaches), "step {i} {note}");
        let edge = bottom(frame(note, "safe"));
        // The slot can stay layout-only. Read its published geometry in page coordinates.
        let slot_end: f64 = state["labels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["testId"] == "sa-native-bottom")
            .and_then(|row| row["text"].as_str())
            .and_then(|text| text.strip_prefix("Layout bottom "))
            .and_then(|number| number.parse().ok())
            .unwrap_or_else(|| panic!("step {i}: missing slot geometry"));
        assert!(
            near(slot_end + frame(note, "owner")[1], edge),
            "step {i} {note}"
        );
        let added = if matches!(i, 3 | 4) { 24. } else { 0. };
        assert!(near(edge, baseline - added), "step {i} {note}");
        assert_eq!(note["id"], initial["id"]);
        assert_eq!(note["selection"], json!([1, 3]));
        assert_eq!(note["text"], initial["text"]);
        if i <= 5 {
            let first = frame(note, "first");
            assert!(
                first[3] > 0.
                    && first[1] >= edge - 88.
                    && bottom(first) <= edge
                    && near(first[1], edge - 88. + inset),
                "step {i} {note}"
            );
        }
        if matches!(i, 6 | 8) {
            let last = frame(note, "last");
            assert!(note["offset"].as_f64().unwrap() > 0., "no travel {note}");
            assert!(
                last[3] > 0. && last[1] >= edge - 88. && bottom(last) <= edge - 11.5,
                "step {i} {note}"
            );
        }
    }
    let last_y = |i: usize| frame(&states[i]["note"], "last")[1];
    assert!(near(last_y(6), last_y(8)), "last line moved with reach");
    Ok(())
}

#[test]
#[ignore = "exercise UIKit's list regions and read the mounted guest's CSS environment"]
fn duo_native_list_and_guest_read_their_own_guides() -> Result<()> {
    let changes = [
        "start", "narrow", "1", "show", "read", "2", "show", "read", "3", "4", "0",
    ];
    let steps = changes.map(|change| json!({"guide-list":change, "wait-for-clock":"settle"}));
    let states = duo_presentations("NativeList", "/safe-areas/native-views", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for (i, reference) in [0, 0, 1, 1, 1, 2, 2, 2, 3, 4, 0].into_iter().enumerate() {
        let state = &states[i + 1];
        assert_eq!(state["reference"], reference, "step {i}");
        assert_eq!(state["listID"], states[1]["listID"]);
        assert_eq!(
            state["controllerList"], true,
            "step {i}: lost the route's native scroll view"
        );
        assert_eq!(
            state["automatic"], true,
            "step {i}: the app took over scroll adjustment"
        );
        let [x, y, width, _] = frame(state, "controllerFrame");
        let [left, top, w, _] = frame(state, "listFrame");
        assert!(
            near(x, left) && near(y, top) && near(width, w),
            "step {i}: the list no longer reaches the top and sides"
        );
    }
    let right = |i: usize| states[i]["right"].as_f64().unwrap();
    assert!(
        near(right(2), right(1) + 64.),
        "the list lost the controller's extra clearance"
    );
    let row_end = |i: usize| {
        let [x, _, w, _] = frame(&states[i], "pageRow");
        x + w
    };
    assert!(
        row_end(3) > row_end(6),
        "the safe area and unbounded rows end together"
    );
    for s in [&states[4], &states[7]] {
        let guest = &s["css"];
        assert!(
            guest["origin"].is_number(),
            "missing guest document {guest}"
        );
        assert!(guest["text"].as_str().unwrap().contains("bottom"));
        assert!(near(frame(s, "webFrame")[3], 160.));
        for (css, guide) in frame(guest, "edges").into_iter().zip(frame(s, "webGuide")) {
            assert!(
                near(css, guide),
                "CSS {guest} vs WKWebView {}",
                s["webGuide"]
            );
        }
    }
    assert_eq!(
        states[4]["css"]["origin"], states[7]["css"]["origin"],
        "changing the list region reloaded the page"
    );
    Ok(())
}
