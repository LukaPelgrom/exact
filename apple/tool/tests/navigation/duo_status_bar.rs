use super::{check_guide, check_scroll_transitions, duo_presentations, json, Result};

pub(super) fn toggle_follows_the_controller_guide() -> Result<()> {
    let route = "/safe-areas/status-bar";
    let hide = "Hide the status bar";
    let show = "Show the status bar";
    let toggle = |button: &str, id: &str| json!({"press": button, "check-safe-frame": id, "wait-for-clock": "yes", "check-controllers": "yes"});
    let [hide_bar, show_bar] = [hide, show].map(|b| toggle(b, "status-bar-scroll"));
    let states = duo_presentations(
        "status",
        route,
        &[
            hide_bar.clone(),
            show_bar.clone(),
            json!({"back":"yes"}),
            json!({"scroll":"end","wait-for-clock":"settle"}),
            json!({"press":"Status bar"}),
            hide_bar,
            show_bar,
            json!({"back":"yes"}),
            json!({"scroll":"end","wait-for-clock":"settle"}),
            json!({"press":"Controller insets"}),
            toggle(hide, "more-scroll"),
            toggle(show, "more-scroll"),
        ],
    )?;
    assert_eq!(states.len(), 13);
    assert_eq!(states[3]["url"], "/combos");
    let original = &states[0]["contentScroll"]["frame"];
    for visit in [&states[..3], &states[5..8]] {
        check_scroll_transitions(visit);
        assert_eq!(&visit[0]["contentScroll"]["frame"], original);
        assert_eq!(&visit[2]["contentScroll"]["frame"], original);
        for (index, state) in visit.iter().enumerate() {
            let hidden = index == 1;
            let button = if hidden { show } else { hide };
            let requested = if hidden { "hidden" } else { "shown" };
            assert_eq!(state["url"], route);
            assert_eq!(state["barsHidden"], hidden, "step {index}");
            assert_eq!(state["hits"][button], button, "step {index}");
            let labels = state["labels"].as_array().unwrap();
            let visible = |text: &str| {
                labels
                    .iter()
                    .filter(|label| label["shown"] == true && label["text"] == text)
                    .count()
            };
            assert_eq!(visible(requested), 1, "step {index}");
            assert_eq!(visible("holds"), 4, "step {index}");
            check_guide(
                index,
                &state["contentScroll"]["frame"],
                &state["stack"]["contentFrame"],
            );
        }
    }
    let more = &states[10..];
    check_scroll_transitions(more);
    for (index, state) in more.iter().enumerate() {
        assert_eq!(state["url"], "/safe-areas/more");
        assert_eq!(state["barsHidden"], index == 1);
        check_guide(
            index,
            &state["contentScroll"]["frame"],
            &state["stack"]["contentFrame"],
        );
        let label = |id: &str| {
            state["labels"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["testId"] == id && row["shown"] == true)
                .unwrap_or_else(|| panic!("step {index}: missing {id}"))["text"]
                .as_str()
                .unwrap()
        };
        for edge in ["top", "right", "bottom", "left"] {
            assert_eq!(label(&format!("more-root-{edge}-verdict")), "holds");
        }
        for kind in ["navigation", "tab"] {
            let expected = &state[kind];
            let entry = expected["entry"].as_u64().unwrap();
            assert_eq!(label(&format!("more-{kind}-entry")), entry.to_string());
            let raw: [f64; 4] = serde_json::from_value(expected["insets"].clone()).unwrap();
            let text = label(&format!("more-{kind}-insets"));
            let values = text
                .split_whitespace()
                .map(|s| s.parse::<f64>().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(values.len(), 4);
            for (measured, reference) in values.into_iter().zip(raw) {
                assert!(
                    (measured - reference).abs() <= 0.5,
                    "{kind} step {index}: {text} vs {raw:?}"
                );
            }
            for edge in ["top", "bottom"] {
                assert_eq!(label(&format!("more-{kind}-{edge}-read-verdict")), "holds");
            }
        }
    }
    Ok(())
}
