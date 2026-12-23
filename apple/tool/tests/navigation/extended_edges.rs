use super::{close, duo_presentations, frame, json, label, Result};

#[test]
#[ignore = "compares a live route's extended edges and scroll placement with UIKit"]
fn duo_extended_edges_keep_the_first_line_at_the_guide() -> Result<()> {
    let steps = [
        json!({"check-edge-art":"yes","wait-for-clock":"settle"}),
        json!({"press":"None","wait-for-clock":"settle"}),
        json!({"press":"Top","wait-for-clock":"settle"}),
        json!({"press":"Under opaque bars","wait-for-clock":"settle"}),
        json!({"press":"All","wait-for-clock":"settle"}),
        json!({"press":"Under opaque bars","wait-for-clock":"settle"}),
        json!({"observe-wake-pair":"yes","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("ExtendedEdges", "/safe-areas/extended-layout", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    let start = &states[1]["artLayout"];
    let [_, y, _, h] = frame(&start["window"]);
    let line = frame(&start["extended-line"])[1];
    let safe = frame(&start["safe"]);
    assert!(start["pageID"].is_string() && start["scrollID"].is_string());
    for (i, s) in states.iter().enumerate().skip(1) {
        let a = &s["artLayout"];
        let [_, top, _, height] = frame(&a["owner"]);
        let [_, safe_top, _, safe_height] = frame(&a["safe"]);
        let under_top = i != 2;
        let under_bottom = !matches!(i, 2..=4);
        assert_eq!(a["underTop"], under_top, "{i} {a}");
        assert_eq!(a["underBottom"], under_bottom, "{i} {a}");
        assert_eq!(a["opaque"], matches!(i, 4 | 5), "{i} {a}");
        assert_eq!(a["pageID"], start["pageID"]);
        assert_eq!(a["scrollID"], start["scrollID"]);
        assert!(safe_top > y && safe_top + safe_height < y + h, "{i} {a}");
        assert!(close(top, if under_top { y } else { safe_top }), "{i} {a}");
        let bottom = if under_bottom {
            y + h
        } else {
            safe_top + safe_height
        };
        assert!(close(top + height, bottom), "{i} {a}");
        assert!(close(frame(&a["extended-first"])[1], safe_top), "{i} {a}");
        assert!(close(frame(&a["extended-line"])[1], line), "{i} {a}");
        assert!(
            close(safe_top, safe[1]) && close(safe_height, safe[3]),
            "{i} {a}"
        );
        assert_eq!(
            label(s, "extended-bounds")["text"],
            format!("Page in window {:.0} to {:.0} pt", top, top + height),
            "{i} {a}"
        );
        for edge in ["top", "right", "bottom", "left"] {
            assert_eq!(
                label(s, &format!("extended-root-{edge}-verdict"))["text"],
                "holds",
                "{i} {a}"
            );
        }
    }
    assert_eq!(states[7]["clockWakes"], 0);
    assert_eq!(states[7]["clockRevision"], states[6]["clockRevision"]);
    Ok(())
}
