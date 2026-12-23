use super::{close, duo_presentations, frame, json, label, Result};

#[test]
#[ignore = "measure the stacked controls and native edge interaction on the route's list"]
fn duo_bars_follow_the_controller_and_list() -> Result<()> {
    let steps = [
        json!({"check-edge-art":"yes","wait-for-clock":"settle"}),
        json!({"press":"Expand","wait-for-clock":"settle"}),
        json!({"press":"Hide bar","wait-for-clock":"settle"}),
        json!({"press":"Trailing rail","wait-for-clock":"settle"}),
        json!({"press":"Opaque","wait-for-clock":"settle"}),
        json!({"press":"Translucent","wait-for-clock":"settle"}),
        json!({"press":"Leading rail","wait-for-clock":"settle"}),
        json!({"press":"Show bar","wait-for-clock":"settle"}),
        json!({"press":"Collapse","wait-for-clock":"settle"}),
        json!({"scroll":"90","wait-for-clock":"settle"}),
        json!({"press":"Expand","wait-for-clock":"settle"}),
        json!({"press":"Collapse","wait-for-clock":"settle"}),
        json!({"scroll":"end","wait-for-clock":"settle"}),
        json!({"observe-wake-pair":"yes","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("Bars", "/safe-areas/bars", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for (i, s) in states.iter().enumerate().skip(1) {
        let m = &s["artLayout"];
        let [x, y, w, h] = frame(&m["safe"]);
        let check = |name: &str, wanted: [f64; 4]| {
            let actual = frame(&m[name]);
            assert!(
                actual.into_iter().zip(wanted).all(|(a, b)| close(a, b)),
                "{i} {name} expected {wanted:?} {m}"
            );
        };
        let depth = if (2..=8).contains(&i) || i == 11 {
            88.
        } else {
            52.
        };
        let rail = if (4..=6).contains(&i) { 36. } else { 12. };
        check("bars-filters", [x, y, w, depth]);
        let toolbar = frame(&m["bars-toolbar"])[3];
        let mut end = y + h - toolbar;
        check("bars-toolbar", [x, end, w, toolbar]);
        if !(3..=7).contains(&i) {
            let [_, _, sw, sh] = frame(&m["bars-second"]);
            assert!(sw < w);
            check("bars-second", [x + (w - sw) / 2., end - sh, sw, sh]);
            end -= sh + 8.;
        }
        let reverse = (4..=6).contains(&i);
        let start = if reverse { x } else { x + rail };
        check(
            "bars-side",
            [
                if reverse { x + w - rail } else { x },
                y + depth,
                rail,
                end - y - depth,
            ],
        );
        check("bars-list", [start, y, w - rail, end - y]);
        for key in ["track", "adjusted"] {
            assert!(close(m[key].as_f64().unwrap(), depth), "{i} {key} {m}");
        }
        if i <= 9 {
            assert!(
                close(frame(&m["bars-first"])[1], y + depth + 16.),
                "{i} {m}"
            );
        } else if i <= 12 {
            assert!(close(m["offset"].as_f64().unwrap(), 90.), "{i} {m}");
        } else {
            let [_, last, _, height] = frame(&m["bars-last"]);
            assert!(close(last + height, end - 16.), "{i} {m}");
        }
        check("visible", [start, y + depth, w - rail, end - y - depth]);
        let reading = |id| {
            label(s, id)["text"]
                .as_str()
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        assert!(close(reading("bars-port"), end - y - depth), "{i} {m}");
        assert!(close(reading("bars-height"), depth));
        assert!(close(
            reading("bars-bottom"),
            y + h - toolbar - frame(&m["owner"])[1]
        ));
        assert_eq!(m["scrollID"], states[1]["artLayout"]["scrollID"]);
        if i == 5 {
            assert_eq!(m["links"], 0);
        } else {
            assert_eq!(m["links"], 1, "{i} {m}");
            assert_eq!(m["target"], m["scrollID"]);
            assert_eq!(m["top"], true);
            assert_eq!(
                m["link"],
                states[if i < 5 { 1 } else { 6 }]["artLayout"]["link"]
            );
        }
    }
    assert_eq!(states[14]["clockWakes"], 0);
    assert_eq!(states[14]["clockRevision"], states[13]["clockRevision"]);
    Ok(())
}
