use super::{close, duo_presentations, frame, json, label, Result};

#[test]
#[ignore = "compares a wrapping inset reader with the stationary strip and UIKit"]
fn duo_feedback_tracks_the_line_that_owns_the_inset() -> Result<()> {
    let steps = [
        json!({"check-edge-art":"yes","wait-for-clock":"settle"}),
        json!({"press":"Wrap","wait-for-clock":"settle"}),
        json!({"observe-wake-pair":"yes","wait-for-clock":"settle"}),
        json!({"press":"Reset","wait-for-clock":"settle"}),
        json!({"observe-wake-pair":"yes","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("Feedback", "/safe-areas/feedback", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for (i, s) in states.iter().enumerate().skip(1) {
        let m = &s["artLayout"];
        let [x, y, width, _] = frame(&m["feedback-strip"]);
        let [left, safe_y, safe_width, _] = frame(&m["safe"]);
        let top = safe_y - y;
        let chip = frame(&m["feedback-chip"]);
        let wrapped = matches!(i, 2 | 3);
        assert!(
            close(x, left) && close(width, safe_width) && close(chip[0], x),
            "{i} {m}"
        );
        assert_eq!(label(s, "feedback-top")["text"], format!("Strip {top} pt"));
        let observed = if wrapped { 0. } else { top };
        assert_eq!(
            label(s, "feedback-chip-top")["text"],
            format!("{observed} pt")
        );
        assert!(
            top > 0. && close(frame(&m["feedback-top"])[1], y + top + 16.),
            "{i} {m}"
        );
        assert!(
            close(chip[1], y + if wrapped { 220. } else { 0. }),
            "{i} {m}"
        );
        assert!(
            close(chip[2], width * if wrapped { 0.4 } else { 1. }),
            "{i} {m}"
        );
        assert_eq!(label(s, "feedback-inside")["text"], "Inside 0 pt");
        assert_eq!(label(s, "feedback-verdict")["text"], "holds", "{i} {m}");
        if matches!(i, 3 | 5) {
            assert_eq!(s["clockWakes"], 0);
            assert_eq!(s["clockRevision"], states[i - 1]["clockRevision"]);
        }
    }
    Ok(())
}
