use super::{check_guide, duo_presentations, json, ContentScroll, Frame, Result};
use serde_json::Value;

fn label<'a>(state: &'a Value, id: &str) -> &'a Value {
    state["labels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["testId"] == id)
        .unwrap_or_else(|| panic!("{} missing {id}", state["url"]))
}

fn frame(value: &Value) -> Frame {
    serde_json::from_value(value.clone()).unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.5
}

fn first_row([x, y, w, _]: Frame, [left, top, width, height]: Frame) -> bool {
    height > 0. && close(left, x + 16.) && close(top, y + 16.) && close(width, w - 32.)
}

#[test]
fn navigation_row_rejects_a_second_title_and_a_covered_side() {
    let guide = [0., 82., 382., 562.];
    assert!(first_row(guide, [16., 98., 350., 41.]));
    assert!(!first_row(guide, [16., 156., 350., 41.]));
    assert!(!first_row(guide, [16., 98., 434., 41.]));
}

pub(super) fn titles_follow_the_controller() -> Result<()> {
    let steps = [
        json!({"open": "/safe-areas/nav-inline","wait-for-clock":"settle","check-search":"yes"}),
        json!({"open": "/safe-areas/nav-large", "wait-for-clock": "settle"}),
        json!({"scroll": "400", "wait-for-clock": "settle"}),
        json!({"open": "/safe-areas/nav-large/inline", "wait-for-clock": "settle"}),
        json!({"back": "yes", "wait-for-clock":"settle"}),
        json!({"wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("Titles", "/safe-areas/nav-search", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    let guide = |i: usize| frame(&states[i]["stack"]["contentFrame"]);
    for (i, prefix) in [
        (0, "nav-search"),
        (1, "nav-inline"),
        (2, "nav-large"),
        (3, "nav-large"),
        (4, "nav-large-pushed"),
        (6, "nav-large"),
    ] {
        let state = &states[i];
        let stack = &state["stack"];
        let bar = frame(&stack["bar"]);
        let port: ContentScroll = serde_json::from_value(state["contentScroll"].clone())?;
        let [_, top, _, height] = guide(i);
        assert_eq!(stack["barHidden"], false);
        assert!(close(bar[1] + bar[3], top), "step {i}: {bar:?} vs {top}");
        assert_eq!(port.mode, 0);
        assert!(port.automatic);
        assert!(close(port.frame[1] + port.adjusted[0], top));
        assert!(close(
            port.frame[1] + port.frame[3] - port.adjusted[1],
            top + height
        ));
        if !matches!(i, 3 | 6) {
            assert!(port.follows_guide(frame(&stack["frame"]), guide(i), 0.));
            let row = label(state, &format!("{prefix}-intro"));
            assert!(
                first_row(guide(i), frame(&row["frame"])),
                "step {i}: {row} vs {:?}",
                guide(i)
            );
        }
        for suffix in [
            "root-top",
            "root-right",
            "root-bottom",
            "root-left",
            "first-top",
            "first-observes",
        ] {
            let id = format!("{prefix}-{suffix}-verdict");
            assert_eq!(label(state, &id)["text"], "holds", "step {i} {id}");
        }
    }
    assert!(guide(2)[1] > guide(3)[1]);
    let row = |i: usize| &label(&states[i], "nav-large-row-5")["frame"];
    let offset = |i: usize| states[i]["contentScroll"]["offset"].as_f64().unwrap();
    assert!(offset(3) > 0. && frame(row(3))[3] > 0.);
    assert!(close(
        frame(row(2))[1] + offset(2),
        frame(row(3))[1] + offset(3)
    ));
    // Back can reattach the scroll view one sample before its inset report.
    // The readout must hold its place through both samples.
    for i in [5, 6] {
        check_guide(i, row(3), row(i));
        assert!(close(offset(3), offset(i)));
    }
    let [_, y, w, h] = frame(&states[0]["searchField"]);
    assert!(w > 0. && h > 0. && y + h <= guide(0)[1] + 0.5);
    Ok(())
}

pub(super) fn toolbar_follows_the_controller() -> Result<()> {
    let steps = [
        json!({"scroll":"end", "wait-for-clock":"settle", "check-toolbar":"yes"}),
        json!({"back":"yes", "wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("Toolbar", "/safe-areas/nav-toolbar", &steps)?;
    assert_eq!(states.len(), 3);
    let mut edge = 0.;
    for (i, state) in states[..2].iter().enumerate() {
        assert_eq!(state["toolbarHidden"], false);
        assert_eq!(state["tools"], json!(["", "Press"]));
        let port: ContentScroll = serde_json::from_value(state["contentScroll"].clone())?;
        let stack = &state["stack"];
        let guide = frame(&stack["contentFrame"]);
        assert!(port.automatic && port.mode == 0);
        if i == 0 {
            assert!(port.follows_guide(frame(&stack["frame"]), guide, 0.));
            edge = guide[1] + guide[3];
        } else {
            assert!(port.offset > 0. && close(edge, guide[1] + guide[3]));
        }
        assert!(close(
            port.frame[1] + port.frame[3] - port.adjusted[1],
            edge
        ));
        assert_eq!(
            label(state, "nav-toolbar-root-bottom-verdict")["text"],
            "holds"
        );
    }
    let last = label(&states[1], "nav-toolbar-last-observes-verdict");
    assert_eq!(last["text"], "holds");
    let [_, y, _, h] = frame(&last["frame"]);
    assert!(y > 0. && close(y + h + 16., edge));
    assert_eq!(states[2]["toolbarHidden"], true);
    Ok(())
}

pub(super) fn vertical_bar_follows_the_controller() -> Result<()> {
    let steps = [
        json!({"press":"Disable the vertical bar","check-vertical":"yes","wait-for-clock":"settle"}),
        json!({"press-bar":"Compression","wait-for-clock":"settle"}),
        json!({"press-bar":"Compression","wait-for-clock":"settle"}),
        json!({"press":"Allow the vertical bar","wait-for-clock":"settle"}),
        json!({"press-bar":"Compression","wait-for-clock":"settle"}),
        json!({"press":"Disable the vertical bar","wait-for-clock":"settle"}),
        json!({"back":"yes","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("Vertical", "/safe-areas/vertical-bar", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for (i, index) in [0, 0, 1, 2, 2, 0, 0].into_iter().enumerate() {
        let s = &states[i];
        let disabled = matches!(i, 1..=3 | 6);
        assert_eq!(
            label(s, "vertical-bar-behavior")["text"],
            if disabled { "disabled" } else { "automatic" }
        );
        assert_eq!(
            label(s, "vertical-bar-compression")["text"],
            ["automatic", "prefers-bar-items", "prefers-tab-bar"][index]
        );
        let guide = frame(&s["stack"]["contentFrame"]);
        assert!(first_row(
            guide,
            frame(&label(s, "vertical-bar-intro")["frame"])
        ));
        for edge in ["top", "right", "bottom", "left"] {
            assert_eq!(
                label(s, &format!("vertical-bar-root-{edge}-verdict"))["text"],
                "holds"
            );
        }
        assert_eq!(label(s, "vertical-bar-side-verdict")["text"], "holds");
        if s["verticalDisabled"].is_null() {
            assert_eq!(label(s, "vertical-bar-edge")["text"], "unavailable");
        } else {
            assert_eq!(s["verticalDisabled"], disabled);
            let native = states[0]["nativeCompression"][index].as_u64().unwrap();
            assert_eq!(s["compression"], native);
            let expected = if disabled {
                json!(0)
            } else {
                states[0]["verticalEdge"].clone()
            };
            assert_eq!(s["verticalEdge"], expected);
            assert_eq!(
                label(s, "vertical-bar-edge")["text"],
                ["unspecified", "leading", "trailing"][expected.as_u64().unwrap() as usize]
            );
            if !disabled {
                check_guide(
                    i,
                    &states[0]["stack"]["contentFrame"],
                    &s["stack"]["contentFrame"],
                );
            }
        }
    }
    assert_eq!(states[7]["url"], "/combos");
    assert_eq!(states[7]["verticalDisabled"], states[0]["verticalDisabled"]);
    assert_eq!(states[7]["verticalEdge"], states[0]["verticalEdge"]);
    Ok(())
}

fn clears_sides([x, _, w, _]: Frame, [left, right]: [f64; 2], guide: Frame) -> bool {
    close(x + left, guide[0]) && close(x + w - right, guide[0] + guide[2])
}

#[test]
fn side_strip_counts_each_edge_once() {
    let page = [0., 0., 466., 678.];
    let guide = [84., 82., 382., 562.];
    assert!(clears_sides(page, [84., 0.], guide));
    assert!(!clears_sides(page, [0., 84.], guide));
    assert!(!clears_sides(page, [0., 0.], guide));
    assert!(!clears_sides(guide, [84., 0.], guide));
}

pub(super) fn strips_follow_the_controller() -> Result<()> {
    let steps = [
        json!({"scroll":"end","wait-for-clock":"settle","check-strip":"yes"}),
        json!({"open":"/safe-areas/carousel","wait-for-clock":"settle"}),
        json!({"rail":"end","wait-for-clock":"settle"}),
        json!({"rail":"start","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("Strips", "/safe-areas/strip", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for (i, state) in states.iter().enumerate() {
        let strip = i < 2;
        let name = if strip { "strip" } else { "carousel" };
        let stack = &state["stack"];
        let page = frame(&stack["frame"]);
        let guide = frame(&stack["contentFrame"]);
        let port = &state[if strip {
            "strip-scroll"
        } else {
            "carousel-rail"
        }];
        let bounds = frame(&port["frame"]);
        assert_eq!(port["automatic"], true);
        assert!(
            close(bounds[0], page[0]) && close(bounds[2], page[2]),
            "step {i}: {port} vs {page:?}"
        );
        if strip {
            let scroll: ContentScroll = serde_json::from_value(state["contentScroll"].clone())?;
            check_guide(i, &state["stack"]["contentFrame"], &port["accessible"]);
            if i == 0 {
                assert!(scroll.follows_guide(page, guide, 0.));
                assert!(first_row(
                    guide,
                    frame(&label(state, "strip-intro")["frame"])
                ));
                assert!(clears_sides(
                    frame(&state["strip-row"]),
                    [-16., -16.],
                    guide
                ));
            } else {
                assert!(scroll.offset > 0.);
            }
        } else {
            assert!(
                clears_sides(
                    bounds,
                    serde_json::from_value(port["sides"].clone())?,
                    guide
                ),
                "step {i}: {port} vs {guide:?}"
            );
            assert!(bounds[1] >= guide[1] && close(bounds[1] + bounds[3], guide[1] + guide[3]));
            let end = i == 3;
            assert_eq!(port["x"].as_f64().unwrap() > 0., end);
            assert_eq!(
                state[if end {
                    "carousel-name-11"
                } else {
                    "carousel-name-0"
                }],
                true
            );
            // UIKit can leave the default frame unset until accessibility is active.
            // An extended rail always supplies an explicit visible frame.
            let accessible = frame(&port["accessible"]);
            if !close(page[2], guide[2]) || accessible != [0.; 4] {
                check_guide(
                    i,
                    &json!([guide[0], bounds[1], guide[2], bounds[3]]),
                    &port["accessible"],
                );
            }
            let [x, _, w, h] = frame(
                &state[if end {
                    "carousel-card-11"
                } else {
                    "carousel-card-0"
                }],
            );
            assert!(w > 0. && h > 0.);
            assert!(
                if end {
                    close(x + w, guide[0] + guide[2])
                } else {
                    close(x, guide[0])
                },
                "step {i}: {x} {w} vs {guide:?}"
            );
        }
        let extra = if strip { "row-observes" } else { "rail" };
        for edge in [
            "root-top",
            "root-left",
            "root-right",
            "root-bottom",
            &format!("{extra}-left"),
            &format!("{extra}-right"),
        ] {
            let id = format!("{name}-{edge}-verdict");
            assert_eq!(label(state, &id)["text"], "holds", "step {i}: {id}");
        }
    }
    Ok(())
}

pub(super) fn check_regions(s: &Value, name: &str, i: usize, prefix: &str, source: &str) {
    let expected: Vec<String> = serde_json::from_value(s[source].clone()).unwrap();
    let labels = s["labels"].as_array().unwrap();
    let count = if expected == ["Unavailable"] {
        "Unavailable".to_owned()
    } else {
        expected.len().to_string()
    };
    assert!(
        labels
            .iter()
            .any(|label| label["testId"] == format!("{prefix}-regions")
                && label["text"] == format!("Reserved regions {count}")),
        "{name} {i} {source}"
    );
    let mut actual: Vec<_> = labels
        .iter()
        .filter(|l| {
            l["testId"]
                .as_str()
                .is_some_and(|id| id.starts_with(&format!("{prefix}-region-")))
        })
        .map(|l| {
            let words: Vec<_> = l["text"].as_str().unwrap().split_whitespace().collect();
            format!("{} {}", words[0], words[2])
        })
        .collect();
    actual.sort();
    if expected == ["Unavailable"] {
        assert!(actual.is_empty());
    } else {
        assert_eq!(actual, expected, "{name} {i} {source}");
    }
}

pub(super) fn regions_follow_the_controller() -> Result<()> {
    let steps = [
        json!({"open":"/safe-areas/segments","check-regions":"yes","check-panes":"yes","check-margins":"yes","check-ancestors":"yes","wait-for-clock":"settle"}),
        json!({"open":"/safe-areas/panes","wait-for-clock":"settle"}),
        json!({"press":"250 pt","wait-for-clock":"settle"}),
        json!({"press":"200 pt","wait-for-clock":"settle"}),
        json!({"open":"/safe-areas/margins","wait-for-clock":"settle"}),
        json!({"press":"Swap margins","wait-for-clock":"settle"}),
        json!({"press":"Swap margins","wait-for-clock":"settle"}),
        json!({"open":"/safe-areas/ancestors","wait-for-clock":"settle"}),
        json!({"press":"Show sheet","check-safe-frame":"sa-anc-sheet-scroll","wait-for-clock":"settle"}),
        json!({"outer-insets":"17","check-safe-frame":"sa-anc-sheet-scroll","wait-for-clock":"settle"}),
        json!({"outer-insets":"0","check-safe-frame":"sa-anc-sheet-scroll","wait-for-clock":"settle"}),
        json!({"press":"Close sheet","check-safe-frame":"sa-anc-scroll","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("Regions", "/safe-areas/camera", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    fitted_panes(&states[2..5]);
    check_ancestors(&states[8..]);
    for state in &states[5..8] {
        view_margins(state);
    }
    let guide = |i: usize| frame(&states[i]["viewRegions"]["sa-margins-guide"]);
    assert_ne!(guide(5), guide(6), "directional margins stayed fixed");
    assert_eq!(guide(5), guide(7), "original guide did not return");
    for (i, name) in ["camera", "segments"].into_iter().enumerate() {
        let state = &states[i];
        check_regions(state, name, i, name, "pageRegions");
        for edge in ["top", "left", "bottom", "right"] {
            let key = format!("{name}-root-{edge}-verdict");
            assert_eq!(label(state, &key)["text"], "holds", "{key}");
        }
    }
    let regions = states[0]["pageRegions"].as_array().unwrap();
    let expected = if regions == &[json!("Unavailable")] {
        "unavailable"
    } else if regions
        .iter()
        .any(|r| r.as_str().unwrap().starts_with("occlusion "))
    {
        "listed"
    } else {
        "not listed"
    };
    assert_eq!(
        label(&states[0], "camera-occlusion-value")["text"],
        expected
    );
    if !states[1]["pageRegions"]
        .as_array()
        .unwrap()
        .contains(&json!("division active"))
    {
        for name in ["first-end", "second-start"] {
            assert_eq!(
                label(&states[1], &format!("segments-{name}-value"))["text"],
                "7"
            );
        }
    }
    for name in ["first-end", "second-start"] {
        assert_eq!(
            label(&states[1], &format!("segments-{name}-verdict"))["text"],
            "holds"
        );
    }
    Ok(())
}

fn fits_lower_pane(upper: &Value, lower: &Value, content: f64) -> bool {
    let [_, y, _, h] = frame(&upper["frame"]);
    let [_, top, _, actual] = frame(&lower["frame"]);
    close(y + h, top)
        && upper["bottom"].as_f64() == Some(0.)
        && lower["bottom"]
            .as_f64()
            .is_some_and(|bottom| close(actual, content + bottom))
}

#[test]
fn fitted_pane_rejects_equal_split_double_clearance_and_stale_content() {
    let upper = json!({"frame":[0,0,466,444],"bottom":0});
    let lower = json!({"frame":[0,444,466,234],"bottom":34});
    assert!(fits_lower_pane(&upper, &lower, 200.));
    assert!(!fits_lower_pane(&upper, &lower, 250.));
    let equal = json!({"frame":[0,339,466,339],"bottom":34});
    assert!(!fits_lower_pane(
        &json!({"frame":[0,0,466,339],"bottom":0}),
        &equal,
        200.
    ));
    assert!(!fits_lower_pane(
        &upper,
        &json!({"frame":[0,444,466,268],"bottom":34}),
        200.
    ));
    assert!(!fits_lower_pane(
        &json!({"frame":[0,0,466,444],"bottom":34}),
        &lower,
        200.
    ));
}

fn fitted_panes(states: &[Value]) {
    for (state, height) in states.iter().zip([200., 250., 200.]) {
        let lower = &state["panes-bottom"];
        assert_eq!(
            label(state, "panes-content-root-height-verdict")["text"],
            "holds"
        );
        assert_eq!(
            label(state, "panes-bottom-height-read")["text"],
            height.to_string()
        );
        assert_eq!(lower["content"].as_f64(), Some(height));
        if state["nativePanes"] != true {
            continue;
        }
        assert!(
            fits_lower_pane(&state["panes-top"], lower, height),
            "{height} pt: {lower}"
        );
        for id in ["allocation-height", "top-clear-bottom"] {
            assert_eq!(
                label(state, &format!("panes-{id}-verdict"))["text"],
                "holds"
            );
        }
    }
}

fn matches_edges(text: &str, edges: Frame) -> bool {
    let mut words = text.split_whitespace();
    edges.into_iter().all(|edge| {
        words
            .next()
            .and_then(|n| n.parse::<f64>().ok())
            .is_some_and(|n| close(n, edge))
    }) && words.next().is_none()
}

#[test]
fn local_margins_reject_controller_defaults_swapped_edges_and_missing_values() {
    let actual = [82., 84., 0., 20.];
    assert!(matches_edges("82  84  0  20", actual));
    assert!(!matches_edges("0 89 0 30", [0., 89., 0., 59.5]));
    assert!(!matches_edges("82 84 0 0", [82., 84., 0., 2.333]));
    for wrong in ["82 84 0 0", "82 20 0 84", "82 84 0", "unavailable"] {
        assert!(!matches_edges(wrong, actual));
    }
}

fn view_margins(state: &Value) {
    let native = &state["viewRegions"];
    for name in [
        "route",
        "plain",
        "preserving",
        "readable",
        "guide",
        "corners",
    ] {
        let id = format!("sa-margins-{name}");
        let text = label(state, &format!("{id}-value"))["text"]
            .as_str()
            .unwrap();
        let expected = frame(&native[&id]);
        assert!(matches_edges(text, expected), "{id} {text} != {expected:?}");
        if name != "guide" {
            let plain = frame(&native["sa-margins-plain"]);
            let verdict = if name == "corners"
                && close(plain[1], expected[1])
                && close(plain[3], expected[3])
            {
                "no extra inset"
            } else {
                "as expected"
            };
            assert_eq!(
                label(state, &format!("{id}-verdict"))["text"],
                verdict,
                "{id}"
            );
        }
        if matches!(name, "plain" | "preserving" | "readable") {
            let [x, _, width, _] = frame(&native[format!("{id}-frame")]);
            let [left, _, w, _] = frame(&label(state, &format!("{id}-text"))["frame"]);
            assert!(
                close(left - x, expected[3]) && close(x + width - left - w, expected[1]),
                "{id} {left} {w} {expected:?}"
            );
        }
    }
}

fn matches_ancestor(text: &str, width: f64, native: Option<Frame>) -> bool {
    match native {
        Some(edges) => matches_edges(text, edges) && close(width, edges[0]),
        None => text == "Unavailable" && close(width, 1.),
    }
}

#[test]
fn absent_ancestor_uses_fallback_but_measured_zero_does_not() {
    let edges = [0., 84., 34., 0.];
    assert!(matches_ancestor("Unavailable", 1., None));
    assert!(matches_ancestor("0 84 34 0", 0., Some(edges)));
    assert!(!matches_ancestor("0 84 34 0", 1., Some(edges)));
    assert!(!matches_ancestor("0 84 34 0", 0., None));
    assert!(!matches_ancestor("Unavailable", 1., Some(edges)));
    assert!(!matches_ancestor("82 84 34 0", 82., Some(edges)));
}

fn check_ancestors(states: &[Value]) {
    let [page, sheet, raised, reset, returned] = states else {
        panic!("missing ancestor transitions");
    };
    for state in [page, returned] {
        assert_eq!(state["url"], "/safe-areas/ancestors");
        ancestors(state, false);
    }
    for state in [sheet, raised, reset] {
        assert_eq!(state["url"], "/safe-areas/ancestors/sheet");
        ancestors(state, true);
        assert_eq!(
            state["controllerEdges"]["sa-anc-sheet-presenter"],
            sheet["presenterInsets"]
        );
    }
    let parent = |state: &Value| frame(&state["controllerEdges"]["sa-anc-sheet-parent"]);
    let [top, right, bottom, left] = parent(sheet);
    assert_eq!(parent(raised), [top + 17., right, bottom + 34., left]);
    assert_eq!(parent(reset), parent(sheet));
}

fn ancestors(state: &Value, sheet: bool) {
    let prefix = if sheet { "sa-anc-sheet-" } else { "sa-anc-" };
    let native = state["controllerEdges"].as_object().unwrap();
    assert!(native.contains_key(&format!("{prefix}owner")));
    assert_eq!(native.contains_key(&format!("{prefix}presenter")), sheet);
    let check = |id: &str| {
        let text = label(state, &format!("{id}-insets"))["text"]
            .as_str()
            .unwrap();
        let width = state["controllerBars"][format!("{id}-bar")]
            .as_f64()
            .unwrap_or_else(|| panic!("missing {id} bar"));
        let expected = native.get(id).map(frame);
        assert!(
            matches_ancestor(text, width, expected),
            "{id} {text} width {width} expected {expected:?}"
        );
    };
    for key in [
        "owner",
        "parent",
        "navigation",
        "tab",
        "split",
        "column",
        "presenter",
        "session",
        "root",
        "window",
        "tab-content",
    ] {
        check(&format!("{prefix}{key}"));
    }
    let numbered = format!("{prefix}native-");
    let count = native
        .keys()
        .filter(|key| key.starts_with(&numbered))
        .count();
    assert!(count >= 2);
    for index in 1..=count {
        check(&format!("{numbered}{index}"));
    }
    assert!(state["controllerBars"][format!("{numbered}{}-bar", count + 1)].is_null());
}

fn follows_keys(field: Frame, safe: Frame, keyboard: Frame, resting_gap: f64) -> bool {
    let floor = safe[1] + safe[3];
    let top = if keyboard[1] < floor {
        keyboard[1]
    } else {
        floor - resting_gap
    };
    field[3] > 0. && close(field[1] + field[3], top)
}

fn composer_edges(
    owner: Frame,
    safe: Frame,
    bar: Frame,
    list: Frame,
    accessible: Frame,
    last: Frame,
) -> bool {
    let right = |r: Frame| r[0] + r[2];
    close(right(list), right(owner))
        && close(bar[0], safe[0])
        && close(right(bar), right(safe))
        && ((close(right(safe), right(owner)) && accessible == [0.; 4])
            || (close(accessible[0], list[0]) && close(right(accessible), right(safe))))
        && close(last[0], list[0] + 12.)
        && close(right(last), right(safe) - 12.)
}

#[test]
fn composer_keeps_only_the_scroll_surface_under_the_side_strip() {
    let owner = [0., 0., 466., 678.];
    let safe = [0., 82., 382., 562.];
    let bar = [0., 322., 382., 52.];
    let list = [76., 132., 390., 190.];
    let readable = [76., 132., 306., 190.];
    let last = [88., 290., 282., 20.];
    let fits = |scroll, visible, text| composer_edges(owner, safe, bar, scroll, visible, text);
    assert!(fits(list, readable, last));
    assert!(!fits(readable, readable, last));
    assert!(!fits(list, list, last));
    assert!(!fits(list, readable, [88., 290., 366., 20.]));
}

#[test]
fn composer_rejects_double_clearance_the_previous_keyboard_and_a_lost_gap() {
    let safe = [0., 82., 382., 562.];
    let keys = [0., 376., 466., 302.];
    let rest = [0., 644., 466., 34.];
    let field = |bottom: f64| [16., bottom - 36., 250., 36.];
    assert!(follows_keys(field(376.), safe, keys, 8.));
    assert!(!follows_keys(field(342.), safe, keys, 8.));
    assert!(follows_keys(field(636.), safe, rest, 8.));
    assert!(!follows_keys(field(376.), safe, rest, 8.));
    assert!(!follows_keys(field(644.), safe, rest, 8.));
    assert!(follows_keys(field(644.), safe, rest, 0.));
}

#[test]
#[ignore = "compares the mounted fields, list and tracking constraints with UIKit"]
fn duo_composers_follow_the_keyboard_guide() -> Result<()> {
    let steps = [
        json!({"check-keyboard-layout":"yes","wait-for-clock":"settle"}),
        json!({"focus":"Tracking field","wait-for-clock":"settle"}),
        json!({"editor":"Tracking field","edit":"Duo","wait-for-clock":"settle"}),
        json!({"press":"Hide","wait-for-clock":"settle"}),
        json!({"open":"/safe-areas/composer","wait-for-clock":"settle"}),
        json!({"focus":"Message","wait-for-clock":"settle"}),
        json!({"editor":"Message","edit":"Fold","wait-for-clock":"settle"}),
        json!({"press":"Mine","wait-for-clock":"settle"}),
        json!({"scroll":"end","wait-for-clock":"settle"}),
        json!({"press":"Send","wait-for-clock":"settle"}),
        json!({"press":"Done","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("KeyboardTracking", "/safe-areas/keyboard-tracking", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for (i, state) in states.iter().enumerate().skip(1) {
        let native = &state["keyboardLayout"];
        let safe = frame(&native["safe"]);
        let keys = frame(&native["keyboard"]);
        let active = matches!(i, 2 | 3 | 6..=10);
        assert_eq!(native["focused"], active, "step {i}");
        assert_eq!(keys[1] < safe[1] + safe[3], active, "keyboard at step {i}");
        let text = |id: &str| label(state, id)["text"].as_str().unwrap();
        if i < 5 {
            assert!(follows_keys(
                frame(&native["sa-tracking-field"]),
                safe,
                keys,
                8.
            ));
            assert_eq!(text("sa-tracking-field-verdict"), "holds");
            assert_eq!(native["text"], if i >= 3 { "Duo" } else { "" });
            let [x, y, w, h] = frame(&native["owner"]);
            let guide = if active {
                [keys[0] - x, keys[1] - y, keys[2], keys[3]]
            } else {
                [0., h, w, 0.]
            };
            assert!(matches_edges(text("sa-tracking-guide"), guide));
            assert_eq!(
                text("sa-tracking-docked"),
                if active { "Docked Yes" } else { "Docked No" }
            );
            for group in ["near", "away"] {
                let flags = text(&format!("sa-tracking-{group}"));
                assert!(!flags.contains("unavailable"));
                for (index, side) in ["top", "right", "bottom", "left"].iter().enumerate() {
                    assert_eq!(native[group][index], flags.contains(side), "{group} {side}");
                }
            }
            let caption = frame(&native["sa-tracking-caption"]);
            let mode = frame(&native["sa-tracking-mode"]);
            assert_eq!(native["near"][2], close(caption[1], mode[1]));
        } else {
            let [x, y, w, h] = frame(&native["sa-composer-field"]);
            let send = frame(&native["sa-composer-send"]);
            let done = frame(&native["sa-composer-done"]);
            let trailing = send[0] + send[2];
            assert!(close(trailing, done[0] + done[2]));
            assert!(close(x + w + 8., send[0]));
            // UIKit may flatten the row. Measure its padded extent from the mounted controls.
            let bar = [x - 8., y - 8., trailing - x + 16., h + 16.];
            let list = frame(&native["sa-composer-list"]);
            let all = frame(&native["sa-composer-all"]);
            let filter = frame(&native["sa-composer-filter"]);
            let last = frame(&native["sa-composer-message-23"]);
            assert_eq!(native["automatic"], true);
            assert!(
                composer_edges(
                    frame(&native["owner"]),
                    safe,
                    bar,
                    list,
                    frame(&native["accessible"]),
                    last
                ),
                "step {i}: {native}"
            );
            assert!(close(all[1], safe[1] + 8.));
            assert!(close(list[1], all[1] + all[3] + 8.));
            assert!(close(list[0], filter[0] + filter[2] + 8.));
            assert!(follows_keys(bar, safe, keys, 0.));
            assert!(close(list[1] + list[3], bar[1]));
            assert_eq!(text("sa-composer-list-verdict"), "holds");
            assert_eq!(text("sa-composer-composer-verdict"), "holds");
            assert_eq!(text("sa-composer-controls-insets"), "0 0 0 0");
            assert_eq!(text("sa-composer-pane-insets"), "0 0 0 0");
            assert_eq!(
                native["text"],
                if (7..=9).contains(&i) { "Fold" } else { "" }
            );
            assert_eq!(
                text("sa-composer-filter"),
                if i < 8 { "All" } else { "Mine" }
            );
            if i == 9 {
                assert!(close(last[1] + last[3] + 12., bar[1]));
            }
        }
    }
    Ok(())
}

fn resize_bottoms(owner: Frame, safe: Frame, keys: Frame, actual: [f64; 4]) -> bool {
    let end = owner[1] + owner[3];
    let band = safe[1] + safe[3];
    let key = if keys[1] < band { keys[1] } else { end };
    [key.min(band), key, band, end]
        .into_iter()
        .zip(actual)
        .all(|(a, b)| close(a, b))
}

fn note_visible(field: Frame, safe: Frame, keys: Frame, end: f64) -> bool {
    close(end, keys[1].min(safe[1] + safe[3]))
        && field[3] > 0.
        && field[1] >= safe[1] - 0.5
        && field[1] + field[3] <= end + 0.5
}

#[test]
fn keyboard_rejects_a_hidden_note_double_insets_and_ignored_siblings() {
    let owner = [0., 0., 466., 678.];
    let safe = [0., 82., 382., 562.];
    let keys = [0., 374., 466., 304.];
    let rest = [0., 644., 466., 34.];
    let field = [16., 322., 350., 36.];
    assert!(note_visible(field, safe, keys, 374.));
    assert!(!note_visible([16., 350., 350., 36.], safe, keys, 374.));
    assert!(!note_visible([16., 75., 350., 36.], safe, keys, 374.));
    assert!(!note_visible(field, safe, keys, 340.));
    let up = [374., 374., 644., 678.];
    let down = [644., 678., 644., 678.];
    assert!(resize_bottoms(owner, safe, rest, down));
    assert!(resize_bottoms(owner, safe, keys, up));
    assert!(!resize_bottoms(owner, safe, rest, up));
    for i in 0..4 {
        let mut wrong = up;
        wrong[i] = if i < 2 { 644. } else { 374. };
        assert!(!resize_bottoms(owner, safe, keys, wrong));
    }
}

#[test]
#[ignore = "needs the software keyboard and a UIKit scrolling route"]
fn duo_keyboard_list_reveals_the_note_and_resize_preserves_the_document() -> Result<()> {
    let steps = [
        json!({"check-keyboard-layout":"yes","wait-for-clock":"settle"}),
        json!({"press-bar":"Show Keyboard","wait-for-clock":"settle"}),
        json!({"editor":"Note","edit":"Hello","wait-for-clock":"settle"}),
        json!({"press-bar":"Hide","wait-for-clock":"settle"}),
        json!({"scroll":"end","wait-for-clock":"settle"}),
        json!({"open":"/safe-areas/keyboard-resize","wait-for-clock":"settle"}),
        json!({"focus":"Resize field","wait-for-clock":"settle"}),
        json!({"editor":"Resize field","edit":"Draft","wait-for-clock":"settle"}),
        json!({"press-bar":"Hide","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("KeyboardList", "/safe-areas/keyboard", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for (i, state) in states.iter().enumerate().skip(1) {
        let k = &state["keyboardLayout"];
        let safe = frame(&k["safe"]);
        let keys = frame(&k["keyboard"]);
        let owner = frame(&k["owner"]);
        let active = matches!(i, 2 | 3 | 7 | 8);
        assert_eq!(k["focused"], active, "step {i}");
        assert_eq!(keys[1] < safe[1] + safe[3], active, "step {i}");
        let text = |id: &str| label(state, id)["text"].as_str().unwrap();
        if i < 6 {
            let port = frame(&k["sa-keyboard-list"]);
            let inset = frame(&k["adjusted"]);
            let field = frame(&k["sa-keyboard-field"]);
            let end = port[1] + port[3] - inset[2];
            assert_eq!(k["automatic"], true);
            assert!(close(port[1] + port[3], owner[1] + owner[3]));
            assert!(close(port[1] + inset[0], safe[1]));
            assert!(field[0] >= safe[0] && field[0] + field[2] <= safe[0] + safe[2] + 0.5);
            if i == 1 {
                assert!(
                    field[1] + field[3] > end,
                    "the note must start below the fold"
                );
            }
            assert!(close(end, keys[1].min(safe[1] + safe[3])));
            assert_eq!(text("sa-keyboard-list-verdict"), "holds");
            assert_eq!(k["text"], if i >= 3 { "Hello" } else { "" });
            if active || i == 5 {
                assert!(note_visible(field, safe, keys, end), "step {i}: {k}");
            }
            let reported = |id| {
                text(id)
                    .split_whitespace()
                    .last()
                    .unwrap()
                    .parse::<f64>()
                    .unwrap()
            };
            let depth = if active {
                owner[1] + owner[3] - keys[1]
            } else {
                0.
            };
            for id in [
                "sa-keyboard-depth",
                "sa-keyboard-docked",
                "sa-keyboard-undocked",
            ] {
                assert!(close(reported(id), depth), "{id} at step {i}");
            }
            assert!(close(
                reported("sa-keyboard-guide"),
                owner[1] + owner[3] - end
            ));
        } else {
            assert_eq!(k["text"], if i >= 8 { "Draft" } else { "" });
            let window = frame(&k["window"]);
            let dims: Vec<_> = text("sa-resize-viewport")
                .split_whitespace()
                .filter_map(|s| s.parse::<f64>().ok())
                .collect();
            assert_eq!(dims, window[2..]);
            let field = frame(&k["sa-resize-field"]);
            assert!(note_visible(
                field,
                safe,
                keys,
                keys[1].min(safe[1] + safe[3])
            ));
            let content = text("sa-resize-content")
                .split_whitespace()
                .last()
                .unwrap()
                .parse::<f64>()
                .unwrap();
            let bottoms = ["neither", "container", "keyboard", "both"].map(|name| {
                let rect = frame(&k[format!("sa-resize-{name}")]);
                rect[1] + rect[3]
            });
            assert!(resize_bottoms(owner, safe, keys, bottoms), "step {i}: {k}");
            assert!(close(content, bottoms[0]));
            assert!(matches_edges(text("sa-resize-bottoms"), bottoms));
        }
    }
    Ok(())
}

fn edge_picture(owner: Frame, safe: Frame, hero: Frame, body: Frame, foot: Frame) -> bool {
    let [x, y, w, h] = owner;
    let [left, top, width, height] = safe;
    close(hero[0], x)
        && close(hero[1], y)
        && close(hero[2], w)
        && close(hero[1] + hero[3], top + 200.)
        && close(body[0], left)
        && close(body[1], top + 200.)
        && close(body[2], width)
        && close(body[1] + body[3], top + height - 24.)
        && close(foot[0], x)
        && close(foot[2], w)
        && close(foot[1], top + height - 24.)
        && close(foot[1] + foot[3], y + h)
}

fn bottom_pair(owner: Frame, safe: Frame, fill: Frame, fixed: Frame) -> bool {
    let end = owner[1] + owner[3];
    close(fill[1] + fill[3], end)
        && fill[1] < safe[1] + safe[3]
        && close(fixed[1] + fixed[3], end)
        && close(fixed[3], 44.)
        && close(fill[0], safe[0])
        && close(fill[0] + fill[2], fixed[0])
        && close(fixed[0] + fixed[2], safe[0] + safe[2])
}

#[test]
fn edge_art_rejects_clipped_paint_double_clearance_and_a_stretched_aligned_box() {
    let owner = [0., 0., 466., 678.];
    let safe = [0., 82., 382., 562.];
    let art = |hero, body, foot| edge_picture(owner, safe, hero, body, foot);
    let hero = [0., 0., 466., 282.];
    let body = [0., 282., 382., 338.];
    let foot = [0., 620., 466., 58.];
    assert!(art(hero, body, foot));
    assert!(!art([0., 82., 382., 200.], body, foot));
    assert!(!art([0., 0., 382., 282.], body, foot));
    assert!(!art(hero, [0., 364., 382., 256.], foot));
    assert!(!art(hero, body, [0., 620., 466., 24.]));
    let fill = [0., 600., 294., 78.];
    assert!(bottom_pair(owner, safe, fill, [294., 634., 88., 44.]));
    assert!(!bottom_pair(owner, safe, fill, [294., 600., 88., 78.]));
    assert!(!bottom_pair(owner, safe, fill, [294., 600., 88., 44.]));
}

#[test]
#[ignore = "compares mounted edge art, labels and aligned fills with UIKit"]
fn duo_art_and_edge_choices_follow_the_page() -> Result<()> {
    let steps = [
        json!({"check-edge-art":"yes","wait-for-clock":"settle","observe-wake-pair":"yes"}),
        json!({"open":"/safe-areas/edge-art","wait-for-clock":"settle"}),
        json!({"open":"/safe-areas/ignore","wait-for-clock":"settle"}),
        json!({"back":"yes","wait-for-clock":"settle"}),
        json!({"wait-for-clock":"settle"}),
        json!({"back":"yes","wait-for-clock":"settle"}),
        json!({"wait-for-clock":"settle","observe-wake-pair":"yes"}),
    ];
    let states = duo_presentations("EdgeArt", "/safe-areas/nav-inline", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for (i, state) in states.iter().enumerate().skip(1) {
        if matches!(i, 1 | 6 | 7) {
            assert_eq!(state["url"], "/safe-areas/nav-inline");
            assert_eq!(state["contentScroll"]["automatic"], true);
            for key in ["frame", "adjusted", "offset"] {
                assert_eq!(state["contentScroll"][key], states[1]["contentScroll"][key]);
            }
            assert_eq!(
                label(state, "nav-inline-first-top-verdict")["text"],
                "holds"
            );
            continue;
        }
        let layout = &state["artLayout"];
        let owner = frame(&layout["owner"]);
        let safe = frame(&layout["safe"]);
        let [x, y, w, h] = owner;
        let [left, top, width, height] = safe;
        let raw = [
            top - y,
            x + w - left - width,
            y + h - top - height,
            left - x,
        ];
        let edges = |id: &str, expected: Frame| {
            let text = label(state, id)["text"].as_str().unwrap();
            assert!(
                matches_edges(text, expected),
                "{id}: {text} vs {expected:?}"
            );
        };
        let get = |id: &str| frame(&layout[id]);
        let number = |id: &str| {
            label(state, id)["text"]
                .as_str()
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        if i == 3 {
            edges("sa-ignore-raw", raw);
            edges("sa-ignore-band", raw);
            edges("sa-ignore-strip", [raw[0], 0., 0., 0.]);
            edges("sa-ignore-row", [0., raw[1], 0., raw[3]]);
            edges("sa-ignore-fill", [0., 0., raw[2], 0.]);
            assert!(close(get("sa-ignore-top")[1], y));
            let caption = get("sa-ignore-top-text");
            assert!(close(number("sa-ignore-start"), caption[1]));
            assert!(close(number("sa-ignore-height"), 44.));
            assert!(
                close(caption[0], left + 16.)
                    && close(caption[1], top + 8.)
                    && close(caption[2], width - 32.)
            );
            let row = get("sa-ignore-sides");
            assert!(close(row[0], x) && close(row[2], w));
            let label = get("sa-ignore-sides-text");
            assert!(close(label[0], left + 16.) && close(label[2], width - 32.));
            assert!(bottom_pair(
                owner,
                safe,
                get("sa-ignore-bottom"),
                get("sa-ignore-aligned")
            ));
            let text = get("sa-ignore-bottom-text");
            assert!(text[1] + text[3] <= top + height);
        } else {
            assert_eq!(layout["loaded"], true);
            let ground = get("sa-art-title-ground");
            for (actual, target) in ground.into_iter().zip([x, y, w, raw[0]]) {
                assert!(close(actual, target));
            }
            assert!(close(number("sa-art-height"), 200. + raw[0]));
            assert!(close(number("sa-art-start"), 200. + raw[0]));
            assert_eq!(layout["cover"], true);
            edges("sa-art-raw", raw);
            edges("sa-art-insets", [0., raw[1], raw[2], raw[3]]);
            assert!(edge_picture(
                owner,
                safe,
                get("sa-art-hero"),
                get("sa-art-body"),
                get("sa-art-foot")
            ));
            assert!(first_row(get("sa-art-body"), get("sa-art-caption")));
        }
    }
    Ok(())
}

#[test]
#[ignore = "compares local padding and its removal with mounted UIKit frames"]
fn duo_padding_is_local_and_reversible() -> Result<()> {
    let steps = [
        json!({"check-edge-art":"yes","wait-for-clock":"settle"}),
        json!({"press":"Remove padding","wait-for-clock":"settle"}),
        json!({"press":"Restore padding","wait-for-clock":"settle"}),
        json!({"wait-for-clock":"settle","observe-wake-pair":"yes"}),
    ];
    let states = duo_presentations("Padding", "/safe-areas/padding", &steps)?;
    assert_eq!(states.len(), 5);
    for (i, state) in states.iter().enumerate().skip(1) {
        let layout = &state["artLayout"];
        let get = |id: &str| frame(&layout[id]);
        let [x, y, w, h] = get("owner");
        let [left, top, width, height] = get("safe");
        let raw = [
            top - y,
            x + w - left - width,
            y + h - top - height,
            left - x,
        ];
        let row = get("sa-padding-row-text");
        assert!(close(row[0] - x, raw[3].max(16.)));
        assert!(close(x + w - row[0] - row[2], raw[1].max(16.)));
        let [x0, y0, w0, h0] = get("sa-padding-auto");
        let [x1, y1, w1, h1] = get("sa-padding-label");
        let native = get("verticalPadding");
        assert!(native[0] > 0. && native[2] > 0.);
        let [above, right, below, left] = if i == 2 { [0.; 4] } else { native };
        assert!(close(x1 - x0, left) && close(x0 + w0 - x1 - w1, right));
        assert!(close(y1 - y0, above) && close(y0 + h0 - y1 - h1, below));
        let pad = if i == 2 { 0. } else { 20. };
        let [a, b, c, d] = get("sa-padding-padded");
        let port = get("sa-padding-scroll");
        assert!(close(b - port[1], 16.), "first box {b} in {port:?}");
        let inner = get("sa-padding-inner");
        let strip = get("sa-padding-taker");
        assert!(close(inner[0] - a, pad) && close(inner[1] - b, pad));
        assert!(close(inner[2], c - pad * 2.));
        assert!(close(strip[0], a) && close(strip[2], c));
        assert!(close(strip[1] + strip[3], b + d) && close(strip[3], 24. + pad));
        for (name, expected) in [
            ("sa-padding-own", [0.; 4]),
            ("sa-padding-child", [0.; 4]),
            ("sa-padding-band", [0., pad, pad, pad]),
            ("sa-padding-raw", raw),
        ] {
            let actual = label(state, name)["text"].as_str().unwrap();
            assert!(
                matches_edges(actual, expected),
                "{name} {actual} vs {expected:?}"
            );
        }
        assert_eq!(layout["safe"], states[1]["artLayout"]["safe"]);
    }
    assert_eq!(states[3]["clockRevision"], states[4]["clockRevision"]);
    assert_eq!(states[4]["clockWakes"], 0);
    Ok(())
}

#[test]
#[ignore = "compares signed local adjustments with the mounted controller and child"]
fn duo_additional_insets_leave_the_box_on_the_controller_edge() -> Result<()> {
    let steps = [
        json!({"check-edge-art":"yes","wait-for-clock":"settle"}),
        json!({"press":"Add 20 points","wait-for-clock":"settle"}),
        json!({"press":"Subtract 20 points","wait-for-clock":"settle"}),
        json!({"press":"Remove adjustment","wait-for-clock":"settle"}),
        json!({"press":"Add 20 at top","wait-for-clock":"settle"}),
        json!({"press":"Subtract 20 at top","wait-for-clock":"settle"}),
        json!({"press":"Remove adjustment","wait-for-clock":"settle"}),
        json!({"wait-for-clock":"settle","observe-wake-pair":"yes"}),
    ];
    let states = duo_presentations("Additional", "/safe-areas/additional", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    let baseline = &states[1]["artLayout"];
    let initial = frame(&baseline["safe"])[1];
    for (state, (delta, route)) in states.iter().skip(1).zip([
        (0., 0.),
        (20., 0.),
        (-20., 0.),
        (0., 0.),
        (0., 20.),
        (0., -20.),
        (0., 0.),
        (0., 0.),
    ]) {
        let layout = &state["artLayout"];
        let get = |id: &str| frame(&layout[id]);
        let [x, y, w, h] = get("owner");
        let [left, top, width, height] = get("safe");
        let bottom = y + h - top - height;
        let expected = (bottom + delta).max(0.);
        let [_, by, _, bh] = get("sa-additional-box");
        let [_, my, _, mh] = get("sa-additional-mark");
        assert!(close(by + bh, y + h));
        assert!(close(y + h - my - mh, expected + 8.));
        assert_eq!(layout["owner"], baseline["owner"]);
        assert!(
            close(top, initial + route),
            "native top {top}, expected {}",
            initial + route
        );
        let [marker, line, length, _] = get("sa-additional-probe");
        assert!(close(line, top));
        assert!(close(length, 32.) && close(marker + length, left + width - 16.));
        if route == 0. {
            assert_eq!(layout["safe"], baseline["safe"]);
        }
        assert_eq!(
            layout["sa-additional-box"],
            states[1]["artLayout"]["sa-additional-box"]
        );
        assert_eq!(get("sa-additional-child"), get("sa-additional-box"));
        for (name, edges) in [
            (
                "sa-additional-raw",
                [top - y, x + w - left - width, bottom, left - x],
            ),
            ("sa-additional-own", [0., 0., bottom, 0.]),
            ("sa-additional-reading", [0., 0., expected, 0.]),
        ] {
            let actual = label(state, name)["text"].as_str().unwrap();
            assert!(matches_edges(actual, edges), "{name} {actual} vs {edges:?}");
        }
    }
    assert_eq!(states[7]["clockRevision"], states[8]["clockRevision"]);
    assert_eq!(states[8]["clockWakes"], 0);
    Ok(())
}

#[test]
#[ignore = "compares page-relative units and viewport readings with mounted UIKit views"]
fn duo_geometry_uses_the_mounted_page_and_settles() -> Result<()> {
    let steps = [
        json!({"check-edge-art":"yes","wait-for-clock":"settle"}),
        json!({"press":"Measure positions","wait-for-clock":"settle"}),
        json!({"press":"Start growing","wait-for-clock":"settle"}),
        json!({"press":"Continue","wait-for-clock":"settle"}),
        json!({"wait-for-clock":"settle","observe-wake-pair":"yes"}),
        json!({"press":"Reset","wait-for-clock":"settle"}),
        json!({"scroll":"0","wait-for-clock":"settle"}),
        json!({"press":"Measure positions","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("Geometry", "/safe-areas/geometry", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for (i, state) in states.iter().enumerate().skip(1) {
        let layout = &state["artLayout"];
        let [left, top, w, h] = frame(&layout["safe"]);
        let [x, y, width, height] = frame(&layout["sa-geometry-units"]);
        assert!(close(x, left + 16.));
        if i < 7 {
            assert!(close(y, top + 16.));
        } else {
            assert!(y < top, "tile y {y} did not scroll under the bar at {top}");
        }
        assert!(close(width, w / 2.) && close(height, h / 10.));
        let [a, b, ..] = frame(&layout["sa-geometry-chip-Folds"]);
        let [c, d, ..] = frame(&layout["sa-geometry-chip-Bands"]);
        assert_eq!((c > a, d > b), (w >= 500., w < 500.));
        for id in ["sa-geometry-units-verdict", "sa-geometry-spaces-verdict"] {
            assert_eq!(label(state, id)["text"], "as expected", "{id}");
        }
        for edge in ["top", "right", "bottom", "left"] {
            let id = format!("sa-geometry-root-{edge}-verdict");
            assert_eq!(label(state, &id)["text"], "holds", "{id} step {i}");
        }
        if i == 2 || i == 8 {
            let [cx, cy, ..] = frame(&layout["sa-geometry-caption"]);
            let text = label(state, "sa-geometry-window")["text"].as_str().unwrap();
            let values: Vec<_> = text
                .split_whitespace()
                .filter_map(|v| v.trim_end_matches(',').parse::<f64>().ok())
                .collect();
            assert_eq!(values.len(), 4, "{text}");
            for (observed, actual) in values.into_iter().zip([x, y, cx - x, cy - y]) {
                assert!(close(observed, actual), "{text} vs {actual}");
            }
        }
        if (3..=5).contains(&i) {
            assert_eq!(
                frame(&layout["sa-geometry-grower"])[2],
                if i == 3 { 9. } else { 17. }
            );
        }
    }
    assert!(states[6]["artLayout"]["sa-geometry-grower"].is_null());
    assert_eq!(states[4]["clockRevision"], states[5]["clockRevision"]);
    assert_eq!(states[5]["clockWakes"], 0);
    Ok(())
}

#[test]
#[ignore = "compares a mounted popover with UIKit and its presenting controller"]
fn duo_popover_moves_between_anchors_without_inheriting_the_presenter() -> Result<()> {
    let steps = [
        json!({"check-edge-art":"yes","wait-for-clock":"settle"}),
        json!({"press":"Open below","wait-for-clock":"settle"}),
        json!({"press":"Close panel","wait-for-clock":"settle"}),
        json!({"press":"Open above","wait-for-clock":"settle"}),
        json!({"wait-for-clock":"settle","observe-wake-pair":"yes"}),
    ];
    let states = duo_presentations("Popover", "/safe-areas/popover", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for i in [1, 3] {
        assert!(states[i]["artLayout"]["popover-content"].is_null());
        assert_eq!(
            label(&states[i], "popover-content-presenter")["text"],
            "Panel presenter Unavailable"
        );
    }
    for (index, anchor, direction) in [(2, "popover-open-stays", 1), (4, "popover-open-above", 2)] {
        let state = &states[index];
        let layout = &state["artLayout"];
        let content = frame(&layout["popover-content"]);
        let safe = frame(&layout["safe"]);
        assert!(
            content.into_iter().zip(safe).all(|(a, b)| close(a, b)),
            "{content:?} vs {safe:?}"
        );
        assert!(close(content[2], 320.) && close(content[3], 288.));
        assert_eq!(layout["arrow"], direction);
        assert_eq!(frame(&layout["anchor"]), frame(&layout[anchor]));
        let [_, top, _, height] = frame(&layout[anchor]);
        assert!(if index == 2 {
            content[1] >= top + height
        } else {
            content[1] + content[3] <= top
        });
        for edge in ["top", "right", "bottom", "left"] {
            for root in ["popover", "popover-content"] {
                let id = format!("{root}-root-{edge}-verdict");
                assert_eq!(label(state, &id)["text"], "holds", "{id}");
            }
        }
        let text = label(state, "popover-content-presenter")["text"]
            .as_str()
            .unwrap();
        let readings: Vec<_> = text
            .split_whitespace()
            .filter_map(|w| w.parse::<f64>().ok())
            .collect();
        assert_eq!(readings.len(), 4, "{text}");
        let presenter = frame(&layout["presenter"]);
        assert!(presenter.iter().any(|&v| v > 0.));
        assert!(
            readings
                .into_iter()
                .zip(presenter)
                .all(|(a, b)| close(a, b)),
            "{text} vs {presenter:?}"
        );
        for edge in ["top", "bottom"] {
            let id = format!("popover-content-presenter-{edge}-read-verdict");
            assert_eq!(label(state, &id)["text"], "holds", "{id}");
        }
    }
    assert_eq!(states[4]["clockRevision"], states[5]["clockRevision"]);
    assert_eq!(states[5]["clockWakes"], 0);
    Ok(())
}

fn extended_photo(photo: Frame, sharp: Frame, paint: Frame, expected: Frame, band: Frame) -> bool {
    [(photo, expected), (sharp, expected), (paint, band)]
        .into_iter()
        .all(|(actual, target)| actual.into_iter().zip(target).all(|(a, b)| close(a, b)))
}

#[test]
fn extending_the_photo_preserves_both_boxes_and_covers_the_band() {
    let sharp = [8., 82., 380., 160.];
    let band = [8., 0., 380., 242.];
    assert!(extended_photo(sharp, sharp, band, sharp, band));
    assert!(!extended_photo(band, sharp, band, sharp, band));
    assert!(!extended_photo(sharp, band, band, sharp, band));
    assert!(!extended_photo(sharp, sharp, sharp, sharp, band));
}

#[test]
#[ignore = "compares both image extensions with the live controller on push and return"]
fn duo_extension_keeps_the_photo_inside_the_safe_guide() -> Result<()> {
    let steps = [
        json!({"check-edge-art":"yes","wait-for-clock":"settle"}),
        json!({"open":"/safe-areas/edge-art","wait-for-clock":"settle","check-photo":"yes"}),
        json!({"back":"yes","wait-for-clock":"settle"}),
        json!({"wait-for-clock":"settle","observe-wake-pair":"yes"}),
    ];
    let states = duo_presentations("Extend", "/safe-areas/extend", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for index in [1, 3, 4] {
        let state = &states[index];
        let layout = &state["artLayout"];
        let [_, y, _, h] = frame(&layout["owner"]);
        let [left, top, width, height] = frame(&layout["safe"]);
        let bottom = top + height;
        assert!(top > y && bottom < y + h);
        for (key, start, size, edge, end) in [
            ("sa-extend-picture", top, 160., y, top + 160.),
            ("sa-extend-foot", bottom - 120., 120., bottom - 120., y + h),
        ] {
            assert_eq!(layout[format!("{key}-outside")], false);
            let outer = frame(&layout[key]);
            let sharp = frame(&layout[format!("{key}-sharp")]);
            let paint = frame(&layout[format!("{key}-paint")]);
            assert!(
                extended_photo(
                    outer,
                    sharp,
                    paint,
                    [left, start, width, size],
                    [left, edge, width, end - edge]
                ),
                "{key} {layout}"
            );
            assert_eq!(layout[format!("{key}-single")], true, "{key} {layout}");
        }
    }
    assert_eq!(states[2]["artLayout"]["loaded"], true);
    assert_eq!(states[3]["clockRevision"], states[4]["clockRevision"]);
    assert_eq!(states[4]["clockWakes"], 0);
    Ok(())
}

#[test]
#[ignore = "checks a compact adaptive sheet and a fixed panel against their UIKit controllers"]
fn duo_adaptive_popover_follows_the_granted_sheet() -> Result<()> {
    let steps = [
        json!({"check-edge-art":"yes","wait-for-clock":"settle"}),
        json!({"press":"Open adaptive panel","wait-for-clock":"settle"}),
        json!({"wait-for-clock":"settle","observe-wake-pair":"yes"}),
        json!({"press":"Close adaptive panel","wait-for-clock":"settle"}),
        json!({"press":"Open below","wait-for-clock":"settle"}),
    ];
    let states = duo_presentations("AdaptivePanel", "/safe-areas/popover", &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for state in &states[2..=3] {
        let layout = &state["artLayout"];
        assert_eq!(layout["compact"], true);
        assert_eq!(layout["noArrow"], true, "{layout}");
        assert_eq!(layout["mediumLarge"], true);
        assert_eq!(layout["grabber"], true);
        assert_eq!(layout["medium"], true, "{layout}");
        let [_, y, _, height] = frame(&layout["owner"]);
        let safe = frame(&layout["safe"]);
        let window = frame(&layout["window"]);
        let bottom = layout["windowBottom"].as_f64().unwrap();
        assert!(
            height > 350. && height < window[3] * 0.75 && y + height >= window[3] - bottom,
            "{layout}"
        );
        let edges = frame(&layout["panelEdges"]);
        assert!(bottom > 0. && close(edges[2], bottom), "{layout}");
        let band = label(state, "popover-adaptive-band")["text"]
            .as_str()
            .unwrap();
        assert!(
            matches_edges(band.strip_prefix("Controller").unwrap(), edges),
            "{band} vs {edges:?}"
        );
        assert!(
            frame(&layout["popover-adaptive"])
                .into_iter()
                .zip(safe)
                .all(|(x, y)| close(x, y)),
            "{layout}"
        );
        for edge in ["top", "right", "bottom", "left"] {
            let id = format!("popover-adaptive-root-{edge}-verdict");
            assert_eq!(label(state, &id)["text"], "holds", "{id}");
        }
    }
    assert_eq!(states[2]["clockRevision"], states[3]["clockRevision"]);
    assert_eq!(states[3]["clockWakes"], 0);
    assert!(states[4]["artLayout"]["popover-adaptive"].is_null());
    let panel = &states[5]["artLayout"];
    assert_eq!(panel["arrow"], 1);
    assert_eq!(frame(&panel["safe"])[2..], [320., 288.]);
    Ok(())
}

#[path = "document_layers.rs"]
mod document_layers;

#[path = "extended_edges.rs"]
mod extended_edges;

#[path = "capture_owner.rs"]
mod capture_owner;

#[path = "feedback.rs"]
mod feedback;

#[path = "reach.rs"]
pub(super) mod reach;

#[path = "pinned_bars.rs"]
mod pinned_bars;
