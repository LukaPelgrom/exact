use super::{
    build, fixture, json, prepare_native, walk_with_capture, Options, PathBuf, Result, Simulator,
};

fn source(fit: &str, paint: bool) -> PathBuf {
    let mut contract = String::from("routes nav\n  home \"/\"\n");
    for i in 1..8 {
        contract += &format!("{}r{i} \"/r{i}\"\n", "  ".repeat(i + 1));
    }
    let viewport = if fit.is_empty() {
        String::new()
    } else {
        format!(" viewport-fit=\"{fit}\"")
    };
    let fill = if paint {
        " background-color=\"#f4d5a2\""
    } else {
        ""
    };
    contract += &format!(
        r#"component App
  view
    main width="100%" height="100%"{viewport}{fill}
      for entry in stack(nav) key=entry.id
        column navigationBack="" width="100%" height="100%" position="absolute" inset=0
          column navigationKey=`${{entry.id}}` navigationBar="none" width="100%" height="100%"
            text entry.name
      for item in [1, 2, 3, 4, 5, 6, 7, 8] key=item
        column width=1 height=1 position="absolute"
"#
    );
    fixture(&format!("viewport-work-{fit}-{paint}"), &contract)
}

#[test]
#[ignore = "counts cover flag reads in UIKit at one and eight placed outlets"]
fn viewport_cover_reads_follow_placed_outlets() -> Result<()> {
    prepare_native()?;
    let mut device = Simulator::named(&format!("viewport-work-{}", std::process::id()))?;
    let mut failures = Vec::new();
    for fit in ["", "auto", "cover"] {
        for paint in [false, true] {
            let source = source(fit, paint);
            let mut counterpart = Vec::new();
            for development in [true, false] {
                let app = format!("viewport-work-{fit}-{paint}");
                let product = build::build_app_from(
                    Options {
                        simulator: true,
                        development,
                        reference: false,
                    },
                    &app,
                    &source,
                )?;
                let mut visible = Vec::new();
                for (cold, live, sizes) in [("/", "/r7", [1, 2]), ("/r7", "/", [2, 1])] {
                    let mut steps = vec![json!({"open":live})];
                    if development {
                        steps.extend(
                            [1, 8].map(|n| json!({"measure-viewport-outlets":n.to_string()})),
                        );
                    }
                    let seeds = if development && !fit.is_empty() {
                        &["", "repeats-cover-read"][..]
                    } else {
                        &[""]
                    };
                    for seed in seeds {
                        let row = walk_with_capture(
                            &mut device,
                            &product,
                            cold,
                            &steps,
                            seed,
                            &["--viewport-cover-work", "yes"],
                            |_, _, _, _, _| Ok(None),
                        )?;
                        let states = row["walk"].as_array().unwrap();
                        for (state, size) in states.iter().zip(sizes) {
                            let context = format!("fit={fit:?} paint={paint} development={development} {cold}->{live} outlets={size} seed={seed:?}");
                            let outlets = state["outlets"].as_u64();
                            if outlets != Some(size) || !state["stack"]["frame"].is_array() {
                                failures.push(format!("{context}: wanted {size} mounted outlets and a frame, got {outlets:?} and {}", state["stack"]));
                            }
                            if seed.is_empty() {
                                let frame = &state["stack"]["frame"];
                                let viewport = &row["sessions"][0]["viewport"];
                                if fit == "cover" && frame != viewport {
                                    failures.push(format!(
                                        "{context}: stack frame {frame}, assigned {viewport}"
                                    ));
                                }
                                visible.push(frame.clone());
                            }
                            if development {
                                let work = |name| state["work"][name].as_u64().unwrap_or(0);
                                let placed = work("placed-outlets");
                                let reads = work("cover-flag-reads");
                                let expected = if fit.is_empty() { 0 } else { placed };
                                eprintln!(
                                    "{context}: {reads} reads / {placed} placements, {} ms",
                                    state["milliseconds"]
                                );
                                if placed < size || (reads <= expected) != seed.is_empty() {
                                    failures.push(format!("{context}: {reads} cover-flag reads and {placed} placements, bound {expected}"));
                                }
                                if !seed.is_empty() && reads > expected {
                                    eprintln!(
                                        "{context}: refused by cover-flag read bound {expected}"
                                    );
                                }
                            }
                        }
                        if development {
                            for (state, size) in states[2..].iter().zip([1, 8]) {
                                let sample = &state["viewport-work"];
                                let placed = sample["placed-outlets"].as_u64();
                                let reads = sample["cover-flag-reads"].as_u64();
                                let bound = if fit.is_empty() { 0 } else { size };
                                eprintln!("fit={fit:?} paint={paint} {cold}->{live} seed={seed:?}: {sample}");
                                if placed != Some(size)
                                    || reads.is_none_or(|n| (n <= bound) != seed.is_empty())
                                {
                                    failures.push(format!("fit={fit:?} paint={paint} {cold}->{live} seed={seed:?}: wanted {size} placements, read bound {bound}; got {sample}"));
                                }
                            }
                        }
                    }
                }
                if visible.len() != 4 || visible[0] != visible[3] || visible[1] != visible[2] {
                    failures.push(format!("fit={fit:?} paint={paint} development={development}: cold and live frames {visible:?}"));
                }
                if development {
                    counterpart = visible;
                } else if visible != counterpart {
                    failures.push(format!("fit={fit:?} paint={paint}: release frames {visible:?}, development frames {counterpart:?}"));
                }
            }
        }
    }
    device.delete()?;
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

#[test]
#[ignore = "checks the window and sheet controller preferences on an owned simulator"]
fn system_bars_follow_the_visible_route_and_presentation() -> Result<()> {
    prepare_native()?;
    let scoped = include_str!("system_bars.contract");
    // A local colour scheme selects scene admission. Exercise the plain native link too.
    let plain = scoped.replace(
        r#"color-scheme="dark" status-bar-style="auto""#,
        r#"status-bar-style="light-content""#,
    );
    assert_ne!(plain, scoped);
    let mut device = Simulator::named(&format!("system-bars-{}", std::process::id()))?;
    let result = check_bars(&mut device, "system-bars", &plain)
        .and_then(|_| check_bars(&mut device, "system-bars-scoped", scoped));
    device.delete()?;
    result
}

fn follows_guide(tops: &[[f64; 2]], end: f64) -> bool {
    tops.last()
        .is_some_and(|[guide, _]| (guide - end).abs() < 0.5)
        && tops
            .iter()
            .all(|[guide, button]| (guide - button).abs() < 0.5)
}

#[test]
fn status_bar_samples_refuse_a_late_or_missing_move() {
    assert!(follows_guide(&[[20., 20.], [0., 0.]], 0.));
    assert!(follows_guide(&[[62., 62.]], 62.));
    assert!(!follows_guide(&[[20., 20.], [0., 20.], [0., 0.]], 0.));
    assert!(!follows_guide(&[[0., 0.], [20., 0.], [20., 20.]], 20.));
    assert!(!follows_guide(&[[20., 20.]], 0.));
    assert!(!follows_guide(&[], 20.));
}

fn check_bars(device: &mut Simulator, app: &str, contract: &str) -> Result<()> {
    let source = fixture(app, contract);
    let product = build::build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        app,
        &source,
    )?;
    let toggle = json!({"press":"Toggle","check-safe-top":"Detail","wait-for-clock":"yes"});
    let steps = [
        toggle.clone(),
        toggle,
        json!({"press":"Detail"}),
        json!({"press":"Sheet"}),
        json!({"press":"Close"}),
        json!({"press":"Home"}),
    ];
    let record = walk_with_capture(device, &product, "/", &steps, "", &[], |_, _, _, _, _| {
        Ok(None)
    })?;
    let states = record["walk"].as_array().unwrap();
    // UIKit raw values for darkContent and lightContent.
    let (dark, light) = (3, 1);
    let expected = [dark, light, dark, light, light, light, dark];
    assert_eq!(states.len(), expected.len());
    let visible = |index: usize, name: &str| -> [f64; 4] {
        let frame = &states[index]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["text"] == name && item["shown"] == true)
            .unwrap_or_else(|| panic!("{app} step {index}: {name} not visible"))["frame"];
        serde_json::from_value(frame.clone()).unwrap()
    };
    let check = |i, guide: &super::Value, top, bottom| {
        let [x, y, w, h]: [f64; 4] = serde_json::from_value(guide.clone()).unwrap();
        let first = visible(i, top);
        let last = visible(i, bottom);
        assert!(w > 0. && h > 0.);
        for [left, _, width, _] in [first, last] {
            assert!(
                (left - x).abs() < 0.5 && (left + width - x - w).abs() < 0.5,
                "{app} step {i}: {top}/{bottom} sides {first:?} {last:?} vs {guide}"
            );
        }
        assert!(
            (first[1] - y).abs() < 0.5 && (last[1] + last[3] - y - h).abs() < 0.5,
            "{app} step {i}: {top}/{bottom} edges {first:?} {last:?} vs {guide}"
        );
    };
    for i in [0, 1, 2, 6] {
        check(i, &states[i]["stack"]["contentFrame"], "Detail", "Toggle");
    }
    for i in [3, 4, 5] {
        check(i, &states[i]["stack"]["contentFrame"], "Sheet", "Home");
    }
    check(4, &states[4]["sheetContentFrame"], "In sheet", "Close");
    // The walk records the transition on the checkpoint before the tap.
    for i in 0..2 {
        let tops: Vec<[f64; 2]> = serde_json::from_value(states[i]["safeTops"].clone()).unwrap();
        let stack = &states[i + 1]["stack"];
        let end = stack["contentFrame"][1].as_f64().unwrap() - stack["frame"][1].as_f64().unwrap();
        assert!(
            follows_guide(&tops, end),
            "{app} toggle {i}: guide and button {tops:?}, final guide {end}"
        );
    }
    for label in ["Detail", "Toggle"] {
        let home = visible(0, label);
        assert_eq!(visible(2, label), home, "restoring the bars moved {label}");
        assert_eq!(visible(6, label), home, "returning home moved {label}");
    }
    for (i, (state, style)) in states.iter().zip(expected).enumerate() {
        assert_eq!(state["refusal"], "", "step {i}");
        assert_eq!(state["statusStyle"], style, "step {i}");
        assert_eq!(state["barsHidden"], i == 1, "step {i}");
        assert_eq!(
            state["sheetBarsHidden"].as_bool(),
            (i == 4).then_some(true),
            "step {i}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "checks the mounted Duo Lab scroll view and controller on a simulator"]
fn duo_scroll_policies_follow_the_controller_guide() -> Result<()> {
    let product = build::build_app(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "duo-lab",
    )?;
    let route = "/safe-areas/scroll-policies";
    // Button, UIKit adjustment raw value, authored margin, automatic indicators.
    let samples = [
        ("launch", 0, 0., true),
        ("never", 2, 0., true),
        ("Add 20 points per edge", 2, 20., true),
        ("Indicators automatic", 2, 20., false),
        ("always", 3, 20., false),
        ("Indicators fixed", 3, 20., true),
        ("scrollable-axes", 1, 20., true),
        ("Indicators automatic", 1, 20., false),
        ("automatic", 0, 20., false),
        ("Indicators fixed", 0, 20., true),
        ("Add 20 points per edge", 0, 0., true),
    ];
    let steps: Vec<_> = samples[1..]
        .iter()
        .map(|(label, ..)| json!({"press": label}))
        .collect();
    let mut device = Simulator::named(&format!(
        "fs-ios-duo-safe-area-parity-{}",
        std::process::id()
    ))?;
    let record = super::walk(&mut device, &product, route, &steps, "");
    device.delete()?;
    let record = record?;
    let states = record["walk"].as_array().unwrap();
    assert_eq!(states.len(), samples.len());
    for (state, (button, mode, extra, automatic)) in states.iter().zip(samples) {
        assert_eq!(state["url"], route);
        let port: ContentScroll = serde_json::from_value(state["contentScroll"].clone()).unwrap();
        let guide = serde_json::from_value(state["stack"]["contentFrame"].clone()).unwrap();
        let page = serde_json::from_value(state["stack"]["frame"].clone()).unwrap();
        eprintln!("{button} guide {guide:?}, {port:?}");
        assert_eq!(port.mode, mode, "{button}");
        assert_eq!(port.automatic, automatic, "{button}");
        assert_eq!(port.vertical, [0., 0.], "{button}");
        assert!(
            port.follows_guide(page, guide, extra),
            "{button}: {page:?} {guide:?} {port:?}"
        );
        assert!(
            state["labels"].as_array().unwrap().iter().any(|label| {
                label["text"] == "as expected"
                    && label["shown"] == true
                    && label["ink"].as_u64().unwrap_or(0) > 0
            }),
            "{button}: missing visible verdict"
        );
    }
    Ok(())
}

#[derive(Debug, serde::Deserialize)]
struct ContentScroll {
    frame: [f64; 4],
    adjusted: [f64; 2],
    offset: f64,
    mode: u8,
    automatic: bool,
    vertical: [f64; 2],
}

impl ContentScroll {
    fn follows_guide(
        &self,
        [_, page_top, _, page_height]: [f64; 4],
        [_, safe_top, _, safe_height]: [f64; 4],
        margin: f64,
    ) -> bool {
        let [_, top, _, height] = self.frame;
        let [start, end] = self.adjusted;
        let near = |a: f64, b: f64| (a - b).abs() <= 0.5;
        near(top, page_top)
            && near(height, page_height)
            && near(self.offset, -start)
            && near(top + start, safe_top + margin)
            && near(top + height - end, safe_top + safe_height - margin)
    }
}

#[test]
fn duo_scroll_rejects_missing_or_repeated_clearance() {
    let guide = [0., 82., 382., 562.];
    let page = [0., 0., 466., 678.];
    let mut port = ContentScroll {
        frame: page,
        adjusted: [102., 54.],
        offset: -102.,
        mode: 2,
        automatic: true,
        vertical: [0.; 2],
    };
    assert!(port.follows_guide(page, guide, 20.));
    port.offset = -82.;
    assert!(!port.follows_guide(page, guide, 20.));
    for adjusted in [[82., 54.], [102., 34.], [184., 54.], [102., 88.]] {
        port.adjusted = adjusted;
        port.offset = -adjusted[0];
        assert!(!port.follows_guide(page, guide, 20.), "{adjusted:?}");
    }
}

#[test]
#[ignore = "checks a selected UIKit list under a large title and the iOS 27 navigation item policy"]
fn moving_edge_applies_bar_settings_and_moves_the_first_row_once() -> Result<()> {
    let product = build::build_app(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "duo-lab",
    )?;
    let route = "/safe-areas/moving-edge";
    let steps = [
        json!({"press":"Minimize the bar on scroll"}),
        json!({"press":"Keep safe area fixed"}),
        json!({"press":"Stop minimizing the bar"}),
        json!({"press":"Adjust safe area with bar"}),
        json!({"scroll":"-60"}),
        json!({"scroll":"0"}),
        json!({"scroll":"50"}),
        json!({"scroll":"100"}),
    ];
    let mut device = Simulator::named(&format!("fs-ios-moving-edge-{}", std::process::id()))?;
    let record = super::walk(&mut device, &product, route, &steps, "");
    device.delete()?;
    let record = record?;
    let states = record["walk"].as_array().unwrap();
    assert_eq!(states.len(), steps.len() + 1);
    // UIKit raw values for never/onScrollDown and enabled/disabled.
    let runtime = exact_apple_tool::simulator::pin().runtime;
    let (major, _) = runtime
        .split_once("iOS-")
        .unwrap()
        .1
        .split_once('-')
        .unwrap();
    let supports_policy = major.parse::<u32>().unwrap() >= 27;
    let policies = [[1, 1], [2, 1], [2, 2], [1, 2], [1, 1]];
    let mut rest = None;
    let mut previous_top = 0.;
    for (i, state) in states.iter().enumerate() {
        assert_eq!(state["url"], route);
        if supports_policy {
            assert_eq!(state["barPolicy"], json!(policies[i.min(4)]));
        } else {
            assert!(state.get("barPolicy").is_none());
        }
        let port: ContentScroll = serde_json::from_value(state["contentScroll"].clone()).unwrap();
        assert_eq!(port.mode, 0);
        assert!(port.automatic);
        if i < policies.len() {
            assert!((port.offset + port.adjusted[0]).abs() <= 0.5);
        } else {
            let requested: f64 = steps[i - 1]["scroll"].as_str().unwrap().parse().unwrap();
            // UIKit preserves distance from the adjusted top when the
            // requested offset collapses the large title during the write.
            let travel = port.offset + port.adjusted[0];
            assert!((travel - (requested + previous_top)).abs() <= 0.5);
        }
        previous_top = port.adjusted[0];
        let row = state["labels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["text"] == "Row 1")
            .unwrap();
        let y = row["frame"][1].as_f64().unwrap();
        let document_y = y + port.offset;
        let original = *rest.get_or_insert(document_y);
        assert!(
            (document_y - original).abs() <= 0.5,
            "step {i} row {row} {port:?}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "present and dismiss the full-screen Duo Lab route on an iOS simulator"]
fn duo_fullscreen_clears_the_window_and_restores_the_presenter() -> Result<()> {
    let route = "/safe-areas/fullscreen";
    let open = "Open full screen";
    let states = duo_presentations(
        "fullscreen",
        route,
        &[json!({"press": open}), json!({"press": "Done"})],
    )?;
    assert_eq!(states.len(), 3);
    let presenter = &states[0]["labels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|label| label["text"] == "Content edges")
        .unwrap()["node"];
    for (index, state) in states.iter().enumerate() {
        let covered = index == 1;
        let labels = state["labels"].as_array().unwrap();
        assert!(labels.iter().any(|label| &label["node"] == presenter
            && label["text"] == "Content edges"
            && label["shown"] == !covered));
        let verdicts = labels
            .iter()
            .filter(|label| label["shown"] == true && label["text"] == "holds")
            .count();
        assert_eq!(verdicts, if covered { 8 } else { 4 }, "step {index}");
        let (scroll, guide) = if covered {
            assert_eq!(state["url"], "/safe-areas/fullscreen/cover");
            assert_eq!(state["hits"]["Done"], "Done");
            assert_ne!(state["hits"][open], open);
            (&state["sheetScrollFrame"], &state["sheetContentFrame"])
        } else {
            assert_eq!(state["url"], route);
            assert_eq!(state["hits"][open], open);
            (
                &state["contentScroll"]["frame"],
                &state["stack"]["contentFrame"],
            )
        };
        check_guide(index, scroll, guide);
    }
    assert_eq!(
        states[0]["contentScroll"]["frame"],
        states[2]["contentScroll"]["frame"]
    );
    Ok(())
}

fn duo_presentations(name: &str, route: &str, steps: &[super::Value]) -> Result<Vec<super::Value>> {
    let product = build::build_app(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "duo-lab",
    )?;
    let mut device = Simulator::named(&format!("duo-{name}-{}", std::process::id()))?;
    let record = super::walk(&mut device, &product, route, steps, "");
    device.delete()?;
    Ok(serde_json::from_value(record?["walk"].take()).unwrap())
}

fn check_guide(index: usize, scroll: &super::Value, guide: &super::Value) {
    let actual: [f64; 4] = serde_json::from_value(scroll.clone()).unwrap();
    let expected: [f64; 4] = serde_json::from_value(guide.clone()).unwrap();
    assert!(actual[2] > 0. && actual[3] > 0.);
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() <= 0.5),
        "step {index}: {scroll} vs {guide}"
    );
}

#[test]
#[ignore = "compare each Duo Lab sheet to its UIKit presenter and layout guide"]
fn duo_nested_sheets_follow_the_immediate_presenter() -> Result<()> {
    let route = "/safe-areas/sheet-nested";
    let taps = [
        "Open the outer sheet",
        "Open the inner sheet",
        "Close inner",
        "Close outer",
    ];
    let press = |index: usize| json!({"press": taps[index]});
    let steps = [
        press(0),
        press(1),
        json!({"outer-insets": "17"}),
        json!({"outer-insets": "0"}),
        press(2),
        press(3),
    ];
    let states = duo_presentations("nested", route, &steps)?;
    assert_eq!(states.len(), steps.len() + 1);
    for (index, state) in states.iter().enumerate() {
        let depth = [0, 1, 2, 2, 2, 1, 0][index];
        assert_eq!(state["modalDepth"], depth);
        let suffix = ["", "/outer", "/outer/inner"][depth];
        assert_eq!(state["url"], format!("{route}{suffix}"));
        let labels = state["labels"].as_array().unwrap();
        assert_eq!(
            labels.iter().filter(|l| l["text"] == "holds").count(),
            4 + depth * 6,
            "step {index}"
        );
        let button = taps[depth];
        assert_eq!(state["hits"][button], button, "step {index}");
        if depth == 0 {
            check_guide(
                index,
                &state["contentScroll"]["frame"],
                &state["stack"]["contentFrame"],
            );
            continue;
        }
        assert_eq!(state["largeFirst"], true, "default sheet at step {index}");
        assert_eq!(state["stopCount"], 1, "default sheet at step {index}");
        assert_eq!(state["hasGrabber"], false, "default sheet at step {index}");
        assert_ne!(state["hits"][taps[depth - 1]], taps[depth - 1]);
        check_guide(
            index,
            &state["sheetScrollFrame"],
            &state["sheetContentFrame"],
        );
        let edges: [f64; 4] = serde_json::from_value(state["presenterInsets"].clone()).unwrap();
        let expected = format!(
            "{} presenter {} {} {} {}",
            if depth == 1 { "Outer" } else { "Inner" },
            edges[0].round(),
            edges[1].round(),
            edges[2].round(),
            edges[3].round()
        );
        assert!(
            labels.iter().any(|l| l["shown"] == true
                && l["text"]
                    .as_str()
                    .is_some_and(|t| t.split_whitespace().eq(expected.split_whitespace()))),
            "step {index} expected {expected}"
        );
        assert!(!labels
            .iter()
            .any(|l| l["text"] == "differs" || l["text"] == "Waiting for measurements"));
    }
    for (edge, growth) in [(0, 17.), (2, 34.)] {
        let inset = |step: usize| states[step]["presenterInsets"][edge].as_f64().unwrap();
        assert!((inset(3) - inset(2) - growth).abs() <= 0.5);
        assert_eq!(inset(2), inset(4));
    }
    assert_eq!(states[1]["sheetScrollFrame"], states[5]["sheetScrollFrame"]);
    Ok(())
}

#[test]
#[ignore = "check Duo Lab page sheet and document sizes against UIKit"]
fn duo_page_sheet_keeps_the_document_allocation() -> Result<()> {
    let route = "/safe-areas/sheet-page";
    let remember = "Remember the viewport";
    let open = "Open the page sheet";
    let steps = [
        json!({"press": remember}),
        json!({"press": open}),
        json!({"press": "Done"}),
    ];
    let states = duo_presentations("page", route, &steps)?;
    assert_eq!(states.len(), 4);
    let document = &states[0]["stack"]["frame"];
    for (index, state) in states.iter().enumerate() {
        let labels = state["labels"].as_array().unwrap();
        let check_size = |title: &str, bounds: &super::Value| {
            let value = labels
                .iter()
                .filter_map(|l| l["text"].as_str())
                .find_map(|s| s.strip_prefix(title))
                .unwrap();
            let (width, height) = value.split_once(" × ").unwrap();
            for (axis, text) in [(2, width), (3, height)] {
                let expected = bounds[axis].as_f64().unwrap();
                assert!(
                    (text.parse::<f64>().unwrap() - expected).abs() <= 0.5,
                    "step {index} {title}{value} vs {bounds}"
                );
            }
        };
        check_size("Viewport ", document);
        check_size("Document ", document);
        if index > 0 {
            check_size("Saved ", document);
        }
        let count = labels.iter().filter(|l| l["text"] == "holds").count();
        assert_eq!(count, [4, 5, 11, 5][index], "step {index}");
        if index == 2 {
            assert_eq!(state["url"], "/safe-areas/sheet-page/sheet");
            assert_eq!(state["modalDepth"], 1);
            assert_ne!(state["hits"][open], open);
            assert_ne!(state["hits"][remember], remember);
            assert_eq!(state["hits"]["Done"], "Done");
            assert_eq!(state["pageSheet"], true);
            let sheet = &state["sheetBounds"];
            check_size("Sheet ", sheet);
            check_size("Window ", document);
            assert!(sheet[3].as_f64().unwrap() < document[3].as_f64().unwrap());
            check_guide(
                index,
                &state["sheetScrollFrame"],
                &state["sheetContentFrame"],
            );
        } else {
            assert_eq!(state["url"], route);
            assert_eq!(state["modalDepth"], 0);
            assert_eq!(state["hits"][open], open);
            check_guide(
                index,
                &state["contentScroll"]["frame"],
                &state["stack"]["contentFrame"],
            );
        }
    }
    assert_eq!(
        states[0]["contentScroll"]["frame"],
        states[3]["contentScroll"]["frame"]
    );
    Ok(())
}

#[test]
#[ignore = "compare the Duo Lab form sheet to its UIKit window and layout guide"]
fn duo_form_sheet_follows_the_window_edge() -> Result<()> {
    let route = "/safe-areas/sheet-form";
    let open = "Open the form sheet";
    let steps = [json!({"press": open}), json!({"press": "Done"})];
    let states = duo_presentations("form", route, &steps)?;
    assert_eq!(states.len(), 3);
    for (index, state) in states.iter().enumerate() {
        let labels = state["labels"].as_array().unwrap();
        assert!(
            !labels.iter().any(|l| l["text"] == "differs"),
            "step {index}: {state}"
        );
        let count = labels.iter().filter(|l| l["text"] == "holds").count();
        if index == 1 {
            assert_eq!(state["url"], "/safe-areas/sheet-form/sheet");
            assert_eq!(state["modalDepth"], 1);
            assert_eq!(state["formSheet"], true);
            assert_ne!(state["hits"][open], open);
            assert_eq!(state["hits"]["Done"], "Done");
            let edge = |field: &str| {
                let frame = &state[field];
                frame[1].as_f64().unwrap() + frame[3].as_f64().unwrap()
            };
            let window = state["windowBottom"].as_f64().unwrap();
            let gap = edge("windowBounds") - edge("sheetFrame");
            let clear = gap > 0.5 && edge("sheetFrame") <= edge("windowBounds") - window + 0.5;
            let placement = if clear {
                "Clear of the bottom band"
            } else {
                "At the bottom edge"
            };
            assert!(labels
                .iter()
                .any(|l| l["text"] == placement && l["shown"] == true));
            let bottom = if clear { 0. } else { window };
            assert!((state["sheetBottom"].as_f64().unwrap() - bottom).abs() <= 0.5);
            assert_eq!(count, 9);
            check_guide(
                index,
                &state["sheetScrollFrame"],
                &state["sheetContentFrame"],
            );
        } else {
            assert_eq!(state["url"], route);
            assert_eq!(state["modalDepth"], 0);
            assert_eq!(state["hits"][open], open);
            assert_eq!(count, 4);
            check_guide(
                index,
                &state["contentScroll"]["frame"],
                &state["stack"]["contentFrame"],
            );
        }
    }
    assert_eq!(
        states[0]["contentScroll"]["frame"],
        states[2]["contentScroll"]["frame"]
    );
    Ok(())
}

#[test]
#[ignore = "compare the Duo Lab detents and presenter interaction to the UIKit sheet"]
fn duo_sheet_detents_follow_the_live_presentation() -> Result<()> {
    let route = "/safe-areas/sheet-detents";
    let behind = "Press behind the sheet";
    let steps = [
        json!({"press": "Open the 300 / large sheet"}),
        json!({"press": behind}),
        json!({"press": "Done"}),
        json!({"press": "Open the medium / large sheet"}),
        json!({"press": "Done"}),
    ];
    let states = duo_presentations("detents", route, &steps)?;
    assert_eq!(states.len(), 6);
    for (index, state) in states.iter().enumerate() {
        let labels = state["labels"].as_array().unwrap();
        assert!(
            !labels.iter().any(|l| l["text"] == "differs"),
            "step {index}: {labels:?}"
        );
        let custom = matches!(index, 1 | 2);
        if custom || index == 4 {
            assert_eq!(state["modalDepth"], 1);
            check_guide(
                index,
                &state["sheetScrollFrame"],
                &state["sheetContentFrame"],
            );
            assert_eq!(state["stopCount"], 2);
            assert_eq!(state["hasGrabber"], true);
            assert_eq!(state["edgeAttached"], true);
            assert_eq!(state["scrollExpands"], !custom);
            assert_eq!(state["widthFollows"], custom);
            if custom {
                // UIKit adds the window band to the detent. The floating page can
                // have a smaller local inset and a transform in window coordinates.
                let bottom = state["windowBottom"].as_f64().unwrap();
                let local = state["sheetBottom"].as_f64().unwrap();
                let page = state["sheetBounds"][3].as_f64().unwrap();
                let scroll = state["sheetScrollFrame"][3].as_f64().unwrap();
                assert!(
                    (page - bottom - 300.).abs() <= 0.5,
                    "step {index}: {page}, {bottom}"
                );
                assert!((scroll + local - page).abs() <= 0.5);
                assert!(state["undimmed"].is_string());
                assert_eq!(state["undimmed"], state["firstStop"]);
                let reported = labels
                    .iter()
                    .find_map(|l| {
                        l["text"]
                            .as_str()?
                            .strip_prefix("Content height ")?
                            .parse::<f64>()
                            .ok()
                    })
                    .unwrap();
                assert!((reported - scroll).abs() <= 0.5);
                assert_eq!(state["hits"][behind], behind);
            } else {
                assert!(state["undimmed"].is_null());
                assert_ne!(state["hits"][behind], behind);
            }
        } else {
            assert_eq!(state["url"], route);
            assert_eq!(state["modalDepth"], 0);
            check_guide(
                index,
                &state["contentScroll"]["frame"],
                &state["stack"]["contentFrame"],
            );
        }
        let expect = |id: &str, text: &str| {
            let found = labels.iter().find(|l| l["testId"] == id);
            assert_eq!(
                found.and_then(|l| l["text"].as_str()),
                Some(text),
                "step {index}: {id}"
            );
        };
        if custom {
            expect("sheet-detents-selected", "300");
            expect("sheet-detents-300-tall-verdict", "holds");
        } else if index == 4 {
            expect("sheet-detents-medium-selected", "medium");
        }
        if index != 4 {
            expect("sheet-detents-taps", if index < 2 { "0" } else { "1" });
        }
    }
    Ok(())
}

#[test]
#[ignore = "select the native sheet stops and check local layout and presenter input"]
fn duo_sheet_buttons_move_the_same_controller() -> Result<()> {
    for (name, open, lower) in [
        ("custom", "Open the 300 / large sheet", "300"),
        ("medium", "Open the medium / large sheet", "Medium"),
    ] {
        let custom = name == "custom";
        let steps = [
            json!({"press":open}),
            json!({"press":"Large","wait-for-clock":"settle"}),
            json!({"press":lower,"wait-for-clock":"settle"}),
            json!({"press":"Done"}),
        ];
        let states = duo_presentations(name, "/safe-areas/sheet-detents", &steps)?;
        assert_eq!(states.len(), 5);
        let height = |i: usize| states[i]["sheetBounds"][3].as_f64().unwrap();
        assert!(height(2) > height(1) + 100., "{name}: {states:?}");
        assert!((height(3) - height(1)).abs() <= 0.5);
        for (i, s) in states.iter().enumerate().take(4).skip(1) {
            assert_eq!(s["modalDepth"], 1);
            assert_eq!(s["url"], states[1]["url"]);
            assert_eq!(s["sheetIdentity"], states[1]["sheetIdentity"]);
            assert!(s["sheetIdentity"].is_string());
            check_guide(i, &s["sheetScrollFrame"], &s["sheetContentFrame"]);
            assert_eq!(
                s["hits"]["Press behind the sheet"] == "Press behind the sheet",
                custom && i != 2,
                "{name} {i}"
            );
            let labels = s["labels"].as_array().unwrap();
            assert!(!labels.iter().any(|l| l["text"] == "differs"), "{name} {i}");
        }
        assert_eq!(states[4]["modalDepth"], 0);
    }
    Ok(())
}

#[test]
#[ignore = "toggle one-stop and resizable UIKit sheet grabbers without replaying the height"]
fn duo_sheet_grabber_preserves_the_native_stop() -> Result<()> {
    let page = duo_presentations(
        "grabber-page",
        "/safe-areas/sheet-page",
        &[
            json!({"press": "Open the page sheet"}),
            json!({"press": "Auto grabber"}),
            json!({"press": "Show grabber"}),
        ],
    )?;
    let stops = duo_presentations(
        "grabber-stops",
        "/safe-areas/sheet-detents",
        &[
            json!({"press": "Open the 300 / large sheet"}),
            json!({"sheet-large": "yes", "wait-for-clock": "settle"}),
            json!({"press": "Hide grabber"}),
            json!({"press": "Auto grabber"}),
            json!({"press": "300", "wait-for-clock": "settle"}),
        ],
    )?;
    let height = |i: usize| stops[i]["sheetBounds"][3].as_f64().unwrap();
    assert!(height(2) > height(1) + 100.);
    assert!((height(5) - height(1)).abs() <= 0.5);
    for (states, first, count) in [(&page, 1, 1), (&stops, 2, 2)] {
        for (i, visible) in [true, false, true].into_iter().enumerate() {
            let s = &states[first + i];
            assert_eq!(s["hasGrabber"], visible, "step {i} with {count} stops");
            assert_eq!(s["stopCount"], count);
            assert_eq!(s["sheetIdentity"], states[first]["sheetIdentity"]);
            assert_eq!(s["sheetBounds"], states[first]["sheetBounds"]);
            check_guide(i, &s["sheetScrollFrame"], &s["sheetContentFrame"]);
        }
    }
    Ok(())
}
