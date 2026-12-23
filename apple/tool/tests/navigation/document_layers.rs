use super::{close, duo_presentations, frame, json, label, Result};

#[test]
#[ignore = "checks the document layers against the mounted session and its hit targets"]
fn duo_document_dialog_and_banner_follow_the_session() -> Result<()> {
    let steps = [
        json!({"check-edge-art":"yes","wait-for-clock":"settle"}),
        json!({"press":"Open the centered dialog","wait-for-clock":"settle"}),
        json!({"press":"Close dialog","wait-for-clock":"settle"}),
        json!({"press":"Show the banner","wait-for-clock":"settle"}),
        json!({"wait-for-clock":"settle","observe-wake-pair":"yes"}),
        json!({"press":"Hide banner","wait-for-clock":"settle"}),
        json!({"press":"Show the banner","wait-for-clock":"settle"}),
        json!({"press":"Show the banner","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("DocumentLayers", "/safe-areas/dialog", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for (i, state) in states.iter().enumerate().skip(1) {
        let a = &state["artLayout"];
        let card = i == 2;
        let banner = matches!(i, 4 | 5 | 7);
        assert_eq!(!a["dialog-centred"].is_null(), card, "{i} {a}");
        assert_eq!(!a["dialog-banner"].is_null(), banner, "{i} {a}");
        assert_eq!(a["openerHittable"], !card, "{i} {a}");
        if !(card || banner) {
            continue;
        }
        let [x, y, w, h] = frame(&a["document"]);
        let edge = a["documentTop"].as_f64().unwrap();
        let holds = |id| assert_eq!(label(state, id)["text"], "holds", "{i} {id} {a}");
        if card {
            assert_eq!(a["modal"], true, "{a}");
            let [left, top, width, height] = frame(&a["dialog-centred"]);
            assert!(
                close(left + width / 2., x + w / 2.) && close(top + height / 2., y + h / 2.),
                "{a}"
            );
            assert!(top > y + edge && close(width, 280.) && height > 0., "{a}");
            holds("dialog-centred-top-verdict");
            holds("dialog-centred-bottom-verdict");
        } else {
            let [left, top, width, height] = frame(&a["dialog-banner"]);
            assert!(
                close(left, x) && close(top, y) && close(width, w) && height > edge,
                "{a}"
            );
            let raw = label(state, "dialog-banner-insets")["text"]
                .as_str()
                .unwrap();
            let read = raw
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse::<f64>()
                .unwrap();
            assert!(edge > 0. && close(read, edge), "{raw} {a}");
            holds("dialog-banner-top-verdict");
        }
    }
    assert_eq!(states[5]["clockWakes"], 0);
    assert_eq!(states[4]["clockRevision"], states[5]["clockRevision"]);
    Ok(())
}
