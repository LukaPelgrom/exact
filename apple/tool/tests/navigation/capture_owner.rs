use super::{close, duo_presentations, frame, json, label, Result};

#[test]
#[ignore = "changes the source controller while its sheet stays open"]
fn duo_captures_follow_the_declaring_view_across_a_sheet() -> Result<()> {
    let steps = [
        json!({"check-capture":"yes","wait-for-clock":"settle"}),
        json!({"press":"Read in sheet","wait-for-clock":"settle"}),
        json!({"outer-insets":"17","wait-for-clock":"settle"}),
        json!({"capture-top":"23","wait-for-clock":"settle"}),
        json!({"capture-top":"0","wait-for-clock":"settle"}),
        json!({"outer-insets":"0","wait-for-clock":"settle"}),
        json!({"observe-wake-pair":"yes","wait-for-clock":"settle"}),
        json!({"press":"Close sheet","wait-for-clock":"settle"}),
        json!({"press":"Read in sheet","wait-for-clock":"settle"}),
        json!({"press":"Close sheet","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("CaptureOwner", "/safe-areas/captures", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    let base = &states[1]["capture"];
    let nav = base["capture-strip-navigation"].as_f64().unwrap();
    let sheet = &states[2]["capture"];
    for (i, s) in states.iter().enumerate().skip(1) {
        let m = &s["capture"];
        let page = m["capture-strip-top"].as_f64().unwrap();
        let current = m["capture-strip-navigation"].as_f64().unwrap();
        assert!(
            close(current, nav + if i == 4 { 23. } else { 0. }),
            "{i} {m}"
        );
        assert_eq!(m["capture-strip-id"], base["capture-strip-id"]);
        assert!(
            page > 0. && close(frame(&m["capture-held"])[3], page),
            "{i} {m}"
        );
        assert_eq!(
            label(s, "capture-local-verdict")["text"],
            "holds",
            "{i} {m}"
        );
        if matches!(i, 1 | 8 | 10) {
            assert!(m["capture-sheet"].is_null(), "{i} {m}");
            continue;
        }
        if i <= 7 {
            assert_eq!(m["capture-sheet-id"], sheet["capture-sheet-id"]);
        }
        let own = m["capture-sheet-top"].as_f64().unwrap();
        assert!(close(frame(&m["capture-across"])[3], current), "{i} {m}");
        assert!(close(frame(&m["capture-source"])[3], page), "{i} {m}");
        assert!(close(frame(&m["capture-own"])[3], own), "{i} {m}");
    }
    assert_ne!(
        sheet["capture-sheet-top"],
        states[3]["capture"]["capture-sheet-top"]
    );
    assert_eq!(
        sheet["capture-sheet-top"],
        states[6]["capture"]["capture-sheet-top"]
    );
    assert_eq!(states[7]["clockWakes"], 0);
    assert_eq!(states[6]["clockRevision"], states[7]["clockRevision"]);
    Ok(())
}
