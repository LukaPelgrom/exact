use super::{finding, finding_sites, run};

#[test]
fn android_check_locates_rotation_outside_the_canvas_presenter() {
    let source = br#"component App:
  state on = false
  state angle = "45deg"
  state distance = 1
  view:
    column:
      text "Turn" rotate="45deg"
      text "Reverse" rotate="0 0 -1 30deg"
      text "Turn" rotate=(on ? "180deg" : "0deg")
      text "Tilt" rotate=(on ? "x 30deg" : "0deg")
      input aria-label="Name" rotate=(on ? "45deg" : "none")
      text "Unbounded" rotate=angle
      text "Tilt" rotate="x 30deg"
      input aria-label="Title" rotate="45deg"
      column rotate=(on ? "90deg" : "none"):
        text "Child"
      text "Photo" rotate=(distance * 5)
      column rotate=(distance * 5):
        text "Child"
"#;
    let (out, _) = run("exact check android", &[("app.contract", source)]);
    for key in ["style.rotate", "style.rotate_axis"] {
        assert!(finding(&out, key).is_none(), "{:?}", out.findings);
    }
    for key in ["value.style.rotate", "value.style.rotate_axis"] {
        assert_eq!(
            finding_sites(&out, key),
            [10, 11, 12, 13, 14, 15, 18].map(|line| ("app.contract", line))
        );
        let hint = finding(&out, key).unwrap().expected.as_deref().unwrap();
        assert!(
            hint.contains("z axis")
                && hint.contains("no children")
                && hint.contains("choose")
                && hint.contains("degrees"),
            "{hint}"
        );
    }
}

#[test]
fn android_checks_only_selected_module_manifests() {
    let mut files: [(&str, &[u8]); 5] = [
        (
            "app.json",
            br#"{"app":{"id":"example.recorder","name":"Recorder"},"packages":["local/recorder"]}"#,
        ),
        (
            "app.contract",
            br#"use start from "local/recorder"
component App:
  mutation started as shape string
  action record:
    send started = start()
  view:
    button "Record" press=record
"#,
        ),
        (
            "modules/recorder/module.contract",
            b"module:\n  present start() -> string\n",
        ),
        (
            "modules/recorder/android/Recorder.kt",
            b"package exact.local.recorder\n",
        ),
        (
            "modules/recorder/android/AndroidManifest.xml",
            br#"<manifest xmlns:android="http://schemas.android.com/apk/res/android">
            <application><service android:name="example.RecorderService"/></application>
        </manifest>"#,
        ),
    ];
    for command in [
        "exact check android",
        "exact check android --strict",
        "exact build android --profile app-drop --plan",
    ] {
        let (out, _) = run(command, &files);
        assert_eq!(out.exit_code, 1, "{command}: {:?}", out.findings);
        let message = &out.findings[0].message;
        for detail in [
            "local/recorder -> AndroidManifest.xml",
            "application/service example.RecorderService",
            "LLP 1172.008.003 D2–D3",
        ] {
            assert!(message.contains(detail), "{command}: {message}");
        }
    }
    let mut unused = files;
    unused[1].1 = b"component App:\n  view:\n    text \"Ready\"\n";
    let (out, _) = run("exact check android --strict", &unused);
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);

    // A source check must also work on a machine without the packaging tools.
    files[4].1 = b"<manifest><application/></manifest>";
    let app = super::Scratch::new(&files);
    let check = std::process::Command::new(env!("CARGO_BIN_EXE_exact"))
        .current_dir(&app.0)
        .env("PATH", &app.0)
        .args(["check", "android", "--strict"])
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
}

#[test]
fn android_check_admits_dialog_detents_and_refuses_non_dialog_targets() {
    let valid = br#"component App:
  state compact = false
  view:
    column:
      dialog id="sheet" closedby="any" navigationDetent=(compact ? "240" : "medium large") navigationGrabber=(compact ? "visible" : "auto"):
        text "Sheet"
"#;
    let (ok, _) = run(
        "exact check android app.contract",
        &[("app.contract", valid)],
    );
    assert_eq!(ok.exit_code, 0, "{:?}", ok.findings);
    assert!(ok.findings.is_empty(), "{:?}", ok.findings);

    let non_dialog = br#"component App:
  view:
    column navigationDetent="medium large" navigationGrabber="hidden":
      text "Not a dialog"
"#;
    let (bad, _) = run(
        "exact check android app.contract",
        &[("app.contract", non_dialog)],
    );
    assert_ne!(bad.exit_code, 0, "{:?}", bad.findings);
    for key in ["prop.navigationDetent", "prop.navigationGrabber"] {
        assert!(
            finding(&bad, key).is_some(),
            "missing {key}: {:?}",
            bad.findings
        );
    }
}

const ROUTED: &str = r#"routes nav:
  home "/" render=build:
    sheet "/sheet" modal render=build
  notfound render=build
component App:
  view:
    main navigationKey=`${top(nav).id}`:
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          text e.name
"#;

fn run_app(command: &str, source: &str) -> exact_op::Envelope {
    run(
        command,
        &[
            ("app.contract", source.as_bytes()),
            (
                "app.json",
                br#"{"app":{"id":"org.exact.test","name":"Test"}}"#,
            ),
        ],
    )
    .0
}

#[test]
fn android_locates_range_inputs_and_accepts_buttons_for_the_same_action() {
    let source = r#"component App:
  state level = 3
  action update(value: number):
    level = value
  view:
    column:
      text `Level ${level}`
      button "Set seven" press=update(7)
      input type="range" min=0 max=10 step=1 value=level input=update aria-label="Level"
      input type="range" bind=level aria-label="Other level"
"#;
    let (buttons, _) = source.split_once("      input").unwrap();
    for command in [
        "exact check android --strict",
        "exact build android --profile app-drop --plan",
    ] {
        let out = run_app(command, source);
        assert_eq!(out.exit_code, 1, "{command}: {:?}", out.findings);
        assert_eq!(
            finding_sites(&out, "input.range"),
            [("app.contract", 9), ("app.contract", 10)]
        );
        let issue = finding(&out, "input.range").unwrap();
        assert!(issue.expected.as_deref().unwrap().contains("button"));
        let fixed = run_app(command, buttons);
        assert_eq!(fixed.exit_code, 0, "{command}: {:?}", fixed.findings);
    }
    for command in ["exact check ios", "exact check web"] {
        let other = run_app(command, source);
        assert_eq!(other.exit_code, 0, "{command}: {:?}", other.findings);
    }
}

#[test]
fn android_locates_both_refresh_attributes_and_accepts_the_button_alone() {
    let source = r#"keyframes breathe:
  0%, 100% opacity=1
  50% opacity=0.4

component App:
  state count = 0
  action reload:
    count = count + 1
  view:
    column:
      button "Refresh" press=reload -exact-press-opacity=0.5
      scroll height=120 refresh=reload refreshing=false:
        text `Refreshed ${count}` animation="breathe 1s infinite"
      list height=120 refreshing=false:
        text "Items"
"#;
    let fixed = source
        .replace(" refresh=reload", "")
        .replace(" refreshing=false", "");
    for command in [
        "exact check android --strict",
        "exact build android --profile app-drop --plan",
    ] {
        let out = run_app(command, source);
        assert_eq!(out.exit_code, 1, "{command}: {:?}", out.findings);
        let issue = finding(&out, "host.android.pull-to-refresh").unwrap();
        let sites = issue
            .range
            .iter()
            .chain(issue.related.iter().map(|r| &r.range))
            .map(|r| (r.line, &source[r.start..r.end]))
            .collect::<Vec<_>>();
        assert_eq!(
            sites,
            [(12, "refresh"), (12, "refreshing"), (14, "refreshing")]
        );
        assert!(issue.expected.as_deref().unwrap().contains("button"));
        let ok = run_app(command, &fixed);
        assert_eq!(ok.exit_code, 0, "{command}: {:?}", ok.findings);
    }
    let ios = run_app("exact check ios --strict", source);
    assert_eq!(ios.exit_code, 0, "{:?}", ios.findings);
}

#[test]
fn route_detent_refusal_gives_a_working_android_repair() {
    let attr = r#"navigationDetent="medium large" "#;
    let source = ROUTED.replace("column ", &format!("column {attr}"));
    let key = "prop.navigationDetent";
    let bad = run_app("exact check android", &source);
    assert_eq!(bad.exit_code, 1);
    assert_eq!(finding_sites(&bad, key), [("app.contract", 9)]);
    let issue = finding(&bad, key).unwrap();
    let hint = issue.expected.as_deref().unwrap();
    assert!(
        hint.contains("Remove `navigationDetent`") && hint.contains("dialog"),
        "{hint}"
    );
    assert!(!issue.message.contains("`detents`"), "{}", issue.message);

    let fixed = source.replace(attr, "");
    for command in [
        "exact check android",
        "exact build android --profile app-drop --plan",
    ] {
        let ok = run_app(command, &fixed);
        assert_eq!(ok.exit_code, 0, "{:?}", ok.findings);
        assert!(ok.findings.is_empty(), "{:?}", ok.findings);
    }
    let ios = run_app("exact check ios", &source);
    assert!(finding(&ios, key)
        .unwrap()
        .message
        .contains("declare `detents`"));
    assert!(run_app("exact check web", &source).findings.is_empty());
}

#[test]
fn route_detents_warn_only_on_android_and_keep_the_build_admitted() {
    let source = ROUTED.replace("modal", r#"modal detents="medium large""#);
    let shared = source.replace("modal", r#"modal android.detents="50%,large""#);
    for (source, field) in [(&source, "detents"), (&shared, "android.detents")] {
        let checked = run_app("exact check android", source);
        assert_eq!(checked.exit_code, 0, "{:?}", checked.findings);
        assert_eq!(checked.result["errors"], 0);
        let [warning] = checked.findings.as_slice() else {
            panic!("expected one warning, got {:?}", checked.findings);
        };
        assert_eq!(warning.severity, exact_diag::Severity::Warning);
        assert!(warning
            .message
            .contains("Android does not yet apply the sheet heights"));
        let range = warning.range.as_ref().unwrap();
        assert_eq!(&source[range.start..range.end], field);
    }

    let build = run_app(
        "exact build android --profile app-drop --plan --strict",
        &source,
    );
    assert_eq!(build.exit_code, 0, "{:?}", build.findings);
    for command in ["exact check ios", "exact check web", "exact check"] {
        let other = run_app(command, &source);
        assert!(other.findings.is_empty(), "{command}: {:?}", other.findings);
    }

    let both = source
        .replace("modal", "modal-on-compact")
        .replace("column ", r#"column navigationDetent="medium" "#);
    let mixed = run_app("exact check android", &both);
    assert_eq!(mixed.exit_code, 1);
    assert_eq!(mixed.result["errors"], 1);
    assert_eq!(
        finding_sites(&mixed, "route.detents"),
        [("app.contract", 3)]
    );
    assert_eq!(
        finding_sites(&mixed, "prop.navigationDetent"),
        [("app.contract", 9)]
    );
}

#[test]
fn check_and_build_locate_unplayed_transitions_and_patterned_borders() {
    let source = r##"component App:
  state on = false
  action flip:
    on = !on
  view:
    column:
      button "Flip" press=flip
      view gesture="pan" translate=(on ? "240px 0px" : "0px 0px") transition="translate 3000ms linear"
      view gesture="pan" opacity=(on ? 0.1 : 1) transition="opacity 3000ms linear"
      view border-width=3 border-style="dashed" border-color="#ffffff"
      view scale=1.25 transition="scale 150ms ease"
      view gesture="pan" transition="scale 150ms ease, opacity 1s linear"
      view border-top-style=(on ? "dotted" : "solid") border-top-color="#ffffff"
      view border="1px solid #ffffff"
      view border-left="1px dashed #ffffff"
      text "Turn" rotate=(on ? "180deg" : "0deg") transition="rotate 200ms ease"
      view transform-origin="top left" scale=(on ? 1.2 : 1) transition="translate 300ms"
      view transform-origin="left top" scale=1.25 transition="scale 200ms, translate 300ms"
"##;
    let files = [("app.contract", source.as_bytes())];
    for command in [
        "exact check android",
        "exact build android --profile app-drop --plan",
    ] {
        let (out, _) = run(command, &files);
        assert_eq!(out.exit_code, 1, "{command}");
        let check = |key, lines: &[usize], attr, fix: &str| {
            let sites = finding_sites(&out, key);
            assert_eq!(
                sites.iter().map(|s| s.1).collect::<Vec<_>>(),
                lines,
                "{key}"
            );
            let issue = finding(&out, key).unwrap();
            let range = issue.range.as_ref().unwrap();
            assert_eq!(&source[range.start..range.end], attr);
            assert!(issue.expected.as_deref().unwrap().contains(fix));
        };
        check(
            "host.android.transition.translate",
            &[8, 17, 18],
            "transition",
            "translate",
        );
        check(
            "host.android.transition.opacity",
            &[9, 12],
            "transition",
            "opacity",
        );
        check(
            "host.android.transition.rotate",
            &[16],
            "transition",
            "rotate",
        );
        check(
            "host.android.border-pattern",
            &[10, 13, 15],
            "border-style",
            "solid",
        );
    }
    let (ios, _) = run("exact check ios", &files);
    assert_eq!(ios.exit_code, 0, "{:?}", ios.findings);
}

#[test]
fn immediate_changes_and_played_timings_pass() {
    let source = br##"component App:
  state on = false
  view:
    column:
      view translate=(on ? "240px 0px" : "0px 0px") opacity=(on ? 0.1 : 1)
      view translate=(on ? "50% 0px" : "0px 0px") opacity=(on ? 0.1 : 1) transition="opacity 1s, translate -exact-spring()"
      view scale=1.25 transition="scale 150ms ease" -exact-layout-transition="200ms linear"
      view transition="opacity 1s, opacity 0s, translate 0s"
      text "Turn" rotate=(on ? "180deg" : "0deg") transition="rotate 1s, rotate 0s"
      view transition="none" border-style=(on ? "solid" : "none") border-color="#ffffff"
"##;
    let (out, _) = run("exact check android", &[("app.contract", source)]);
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);
}

#[test]
fn android_and_preview_admit_open_url_without_a_reply() {
    let check = |host: &str, args: &str, manifest: &[u8]| {
        let source = format!(
            "component App:\n  action go:\n    openURL(\"https://example.org\")\n    openURL({args})\n  view:\n    button id=\"status\" press=go:\n      text \"Settings\"\n"
        );
        run(
            &format!("exact check {host}"),
            &[("app.contract", source.as_bytes()), ("app.json", manifest)],
        )
        .0
    };
    let app = br#"{"app":{"id":"org.exact.settings","name":"Settings"}}"#;
    for host in ["android", "--strict"] {
        let open = check(host, "\"app-settings:\"", app);
        assert_eq!(open.verdict, super::Verdict::Pass, "{:?}", open.findings);
        let reply = check(host, "\"https://example.com\", \"status\"", app);
        let key = "command.openURL.reply";
        assert_eq!(finding_sites(&reply, key), [("app.contract", 4)]);
        assert!(
            finding(&reply, key)
                .and_then(|d| d.expected.as_deref())
                .is_some_and(|hint| hint.contains("Call openURL(url)")),
            "{:?}",
            reply.findings
        );
    }
    let world = check(
        "android",
        "\"app-settings:\"",
        br#"{"app":{"id":"org.exact.game","name":"Game"},"worlds":{"world":"game"}}"#,
    );
    assert!(
        finding(&world, "command.openURL").is_some(),
        "{:?}",
        world.findings
    );
}

#[test]
fn android_checks_http_imports_in_reachable_packages() {
    let source = br#"component App:
  mutation saved as shape string
  action persist:
    send saved = save()
  view:
    button "Save" press=persist
"#;
    let files: super::Files = &[
        ("app.contract", source),
        (
            "app.ts",
            br#"import { fetch } from "save";
export const grants = "net.fetch https://api.example.test";
export function save() { return fetch("https://api.example.test", "POST"); }"#,
        ),
        (
            "node_modules/save/package.json",
            br#"{"name":"save","exports":"./index.ts"}"#,
        ),
        (
            "node_modules/save/index.ts",
            br#"export { fetch } from "exact:http";"#,
        ),
    ];
    let (out, _) = run("exact check android", files);
    assert_ne!(out.exit_code, 0, "{:?}", out.findings);
    assert!(out
        .findings
        .iter()
        .any(|d| d.message.contains("exact:http")));
}

#[test]
fn check_accepts_initial_end_only_on_the_standalone_host() {
    let source =
        include_bytes!("../../../android/hybrid/tests/fixtures/list-placement/app.contract");
    let (checked, _) = run("exact check android", &[("app.contract", source)]);
    assert_eq!(checked.exit_code, 0, "{:?}", checked.findings);
    let origin = include_str!("../../../contract/corpus/origin-collection.contract")
        .replace("virtualized=true", "virtualized=true scroll-start=\"end\"");
    let (refused, _) = run(
        "exact check android",
        &[("app.contract", origin.as_bytes())],
    );
    assert!(
        refused.exit_code != 0
            && refused
                .findings
                .iter()
                .any(|d| d.message.contains("lower-collection-port")),
        "{:?}",
        refused.findings
    );
}

#[test]
fn show_modal_needs_a_dialog_even_beside_a_valid_panel_opener() {
    for role in ["", r#" role="dialog""#] {
        let app = format!(
            r#"component App
  action open
    showModal("m")
  view
    column
      button "Open" press=open
      button "Panel" popovertarget="m"
      column id="m" popover="auto"{role} aria-label="Choices"
        text "Item"
"#
        );
        for host in ["android", "ios", "macos"] {
            let (out, _) = run(
                &format!("exact check {host}"),
                &[("app.contract", app.as_bytes())],
            );
            let key = "command.showModal.target";
            assert_eq!(
                finding_sites(&out, key),
                [("app.contract", 8)],
                "{host} {role}: {:?}",
                out.findings
            );
            assert!(finding(&out, key)
                .unwrap()
                .expected
                .as_deref()
                .unwrap()
                .contains("dialog"));
        }
    }
}

#[test]
fn inactive_dialog_cannot_mask_an_ordinary_popover() {
    let source = br#"component App:
  action go:
    showModal("m")
  state show = false
  view:
    main:
      button "Go" press=go
      if show:
        dialog id="m":
          text "Dialog"
      else:
        column id="m" popover="auto":
          text "X"
"#;
    for host in ["android", "macos", "ios"] {
        let (out, _) = run(&format!("exact check {host}"), &[("app.contract", source)]);
        assert_eq!(
            finding_sites(&out, "command.showModal.target"),
            [("app.contract", 12)],
            "{host}"
        );
    }
}

#[test]
fn android_paint_diagnostics_point_to_the_literal_and_leave_open_values_to_the_reader() {
    for (property, fix, expected) in [
        ("border-width", "0.5px", "border-width=0.5"),
        ("z-index", "1", "integer"),
    ] {
        let source = |value: &str| {
            format!("component App:\n  state n = 1\n  view:\n    view {property}={value}\n")
        };
        for value in [r#""0.5""#, r#"(n == 1 ? "0.5" : "0")"#] {
            let source = source(value);
            let out = run_app("exact check android", &source);
            let issue = finding(&out, "[lower-attr-value]").unwrap();
            let range = issue.range.as_ref().unwrap();
            assert_eq!(&source[range.start..range.end], r#""0.5""#);
            assert!(issue.message.contains(expected), "{}", issue.message);
            let repaired = source.replace("0.5", fix);
            let ok = run_app("exact check android", &repaired);
            assert_eq!(ok.exit_code, 0, "{:?}", ok.findings);
        }
        let open = run_app("exact check android", &source("`0.${n}`"));
        assert_eq!(open.exit_code, 0, "{:?}", open.findings);
    }
}

#[test]
fn android_check_and_build_admit_field_caret_colours() {
    let source = r##"component App:
  view:
    column caret-color="light-dark(#123456, #abcdef)":
      input aria-label="Name"
      textarea aria-label="Body" caret-color="transparent"
"##;
    for command in [
        "exact check android --strict",
        "exact build android --profile app-drop --plan",
    ] {
        let out = run_app(command, source);
        assert_eq!(out.exit_code, 0, "{command}: {:?}", out.findings);
    }
}

#[test]
fn android_refuses_system_colours_in_caret_color_and_reads_open_values() {
    let app = |theme: &str, caret: &str| {
        format!(
            r##"{theme}component App:
  state ink = "#abc"
  action set(next: string):
    ink = next
  view:
    column accent-color="#a92d21":
      input aria-label="Name" value=ink change=set caret-color={caret}
"##
        )
    };
    let role = "theme:\n  brand = \"AccentColor\"\n\n";
    let fixed = "theme:\n  AccentColor = \"#a92d21\"\n\n";
    let kept = r#"  let colour = next == "auto" ? "auto" : "AccentColor"
    ink = colour"#;
    let choose = "fn choose(s: string, other: string) -> string = s == \"\" ? other : s\n\n";
    let press = "      button press=set(\"AccentColor\"):\n        text \"Tint\"\n";
    let canvas = "theme:\n  CanvasText = \"#a92d21\"\n\n";
    let alias = "theme:\n  brand = \"AccentColor\"\n  AccentColor = \"#a92d21\"\n\n";
    let settled =
        app(fixed, "tint").replace("  action", "  derive tint = \"accentcolor\"\n  action");
    let refused = [
        settled,
        app(choose, r#"(choose(ink, "AccentColor"))"#),
        app(canvas, "ink").replace("#abc", "canvastext"),
        app("", "ink").replace("      input", &format!("{press}      input")),
        app("", r#""AccentColor""#),
        app("", r#"(ink == "" ? "auto" : "CanvasText")"#),
        app("", r#"(ink == "" ? "AccentColor" : ink)"#),
        app("", r#"(ink == "" ? none : "AccentColor")"#),
        app(role, r#""brand""#),
        app("", "ink").replace("\"#abc\"", "\"AccentColor\""),
        app("", "ink").replace("= next", r#"= next == "auto" ? "auto" : "AccentColor""#),
        app("", "ink").replace("  ink = next", kept),
        app(fixed, "ink").replace("#abc", "accentcolor"),
    ];
    for source in refused {
        let out = run_app("exact check android", &source);
        let key = "host.android.caret-role";
        let line = source
            .lines()
            .position(|l| l.contains("caret-color"))
            .unwrap()
            + 1;
        assert_eq!(
            finding_sites(&out, key),
            [("app.contract", line)],
            "{source}"
        );
        let repair = finding(&out, key).unwrap().expected.as_deref().unwrap();
        assert!(repair.contains("light-dark"), "{repair}");
    }
    let admitted = [
        app("", "ink"),
        app(fixed, r#""AccentColor""#),
        app(alias, "ink").replace("#abc", "brand"),
        app("", "ink").replace("= next", r##"= next == "AccentColor" ? "#a92d21" : next"##),
    ];
    for source in admitted {
        let out = run_app("exact check android", &source);
        assert_eq!(out.exit_code, 0, "{source}: {:?}", out.findings);
    }
}

#[test]
fn native_checks_explain_how_to_omit_picture_in_picture() {
    let source = r#"component App:
  state status = "Inline"
  action start:
    requestPictureInPicture("clip")
  action stop:
    exitPictureInPicture()
  action entered:
    status = "Floating"
  action left:
    status = "Inline"
  action refused(reason: string):
    status = reason
  view:
    column:
      video "/clip.mp4" id="clip" playsinline=true enterpictureinpicture=entered leavepictureinpicture=left pictureinpictureerror=refused
      button "Start" press=start
      button "Stop" press=stop
      text status
"#;
    for host in ["ios", "android", "macos", "linux"] {
        let check = |src: &str| {
            run(
                &format!("exact check {host}"),
                &[("app.contract", src.as_bytes())],
            )
            .0
        };
        let out = check(source);
        if host == "linux" {
            assert_eq!(out.findings.len(), 1, "{:?}", out.findings);
            let error = finding(&out, "node.video").unwrap();
            assert!(error.range.is_some() && error.expected.as_deref().unwrap().contains("Omit"));
            assert!(error.message.contains("requestPictureInPicture"));
            assert!(!error.message.contains('{'));
            let fixed = check("component App:\n  view:\n    text \"Film\"\n");
            assert_eq!(fixed.exit_code, 0, "{host}: {:?}", fixed.findings);
            continue;
        }
        for key in [
            "command.requestPictureInPicture",
            "command.exitPictureInPicture",
            "handlers.event.enterpictureinpicture",
            "handlers.event.leavepictureinpicture",
            "handlers.event.pictureinpictureerror",
        ] {
            let error = finding(&out, key).unwrap();
            assert!(
                error.range.is_some() && error.message.contains("inline"),
                "{host}: {error:?}"
            );
        }
        let fixed = check("component App:\n  view:\n    video \"/clip.mp4\" playsinline=true\n");
        assert_eq!(fixed.exit_code, 0, "{host}: {:?}", fixed.findings);
    }
}

#[test]
fn linux_reports_only_the_failed_admission_step_for_video() {
    let source = b"component App:\n  view:\n    video \"/clip.mp4\"\n";
    let manifest = br#"{"app":{"id":"org.Test.Movie","name":"Movie"}}"#;
    let (out, _) = run(
        "exact check linux",
        &[("app.contract", source), ("app.json", manifest)],
    );
    assert_eq!(out.findings.len(), 1, "{:?}", out.findings);
    assert!(out.findings[0].message.contains("lowercase"));
    let (plain, _) = run("exact check linux", &[("app.contract", source)]);
    assert_eq!(plain.findings.len(), 1, "{:?}", plain.findings);
    assert!(finding(&plain, "node.video").unwrap().range.is_some());
    let mixed = br#"component App:
  view:
    column:
      audio "/song.mp3"
      video "/clip.mp4"
"#;
    let (out, _) = run("exact check linux", &[("app.contract", mixed)]);
    assert_eq!(finding_sites(&out, "node.video"), [("app.contract", 5)]);
}

#[test]
fn mobile_paragraphs_admit_text_runs_and_locate_a_non_text_arm() {
    let source = r#"component App:
  state names = ["Hel", "Bay"]
  state edited = true
  view:
    column:
      text line-clamp=2:
        for name in names key=name:
          text name href=("https://example.com/" + name)
        if edited:
          text "(edited)" font-weight=700
"#;
    let bad = format!(
        r#"{source}        else:
          image "https://example.com/icon.png" width=16 height=16
          image "https://example.com/flag.png" width=16 height=16
"#
    );
    for command in ["exact check ios", "exact check android"] {
        let check = |src: &str| run(command, &[("app.contract", src.as_bytes())]).0;
        let rejected = check(&bad);
        let key = "regions.container";
        assert_eq!(
            finding_sites(&rejected, key),
            [("app.contract", 12), ("app.contract", 13)]
        );
        let issue = finding(&rejected, key).unwrap();
        assert!(issue.message.contains("2 occurrences"), "{issue:?}");
        assert!(issue.message.contains("paragraph"));
        let accepted = check(source);
        assert_eq!(accepted.exit_code, 0, "{accepted:?}");
    }
}

#[test]
fn a_refused_paragraph_run_keeps_the_sibling_region_binding_error() {
    let source = br#"component App:
  state on = false
  view:
    column:
      text:
        if on:
          image "https://example.com/icon.png" width=16 height=16
      if on:
        text "Lake" filter=(on ? "none" : "blur(65px)")
"#;
    let (out, _) = run("exact check android", &[("app.contract", source)]);
    assert_eq!(
        finding_sites(&out, "regions.container"),
        [("app.contract", 7)]
    );
    assert!(
        finding(&out, "regions.style-binding.computed").is_some(),
        "{out:?}"
    );
}

#[test]
fn android_checks_animation_strings_before_a_hidden_view_can_mount() {
    let source = r#"keyframes wiggle:
  from rotate="0deg"
  to rotate="10deg"

component App:
  state open = false
  state delay = 1200
  action show:
    open = true
  view:
    main:
      button "Show" press=show
      if open:
        view animation=VALUE
"#;
    let focus = source.replace("component App:", "type Page = { hasFocus: bool }\ncomponent App:\n  resource page = exactPage() as shape Page");
    for guard in ["page.hasFocus", "!page.hasFocus"] {
        let src = focus.replace("VALUE", &format!(r#"({guard} ? "wiggle 5s" : "none")"#));
        let out = run_app("exact check android", &src);
        assert_eq!(out.exit_code, 0, "{:?}", out.findings);
    }
    for parent in ["main:", "main opacity=(delay / 2000):"] {
        let source = source.replace("main:", parent);
        for command in [
            "exact check android",
            "exact build android --profile app-drop --plan",
        ] {
            for value in [
                "`wiggle 5s ${delay}ms infinite`",
                r#"(open ? `wiggle 5s ${delay}ms` : "none")"#,
            ] {
                let src = source.replace("VALUE", value);
                let out = run_app(command, &src);
                assert_eq!(out.exit_code, 1, "{command} {src}");
                let issue = finding(&out, "host.android.animation").unwrap();
                let site = issue.range.as_ref().unwrap();
                assert_eq!(&src[site.start..site.end], "animation");
                assert!(issue.expected.as_deref().unwrap().contains("literal"));
            }
            for value in [
                r#""wiggle 5s 1200ms infinite""#,
                r#"(delay == 1200 ? "wiggle 5s 1200ms" : "none")"#,
            ] {
                let out = run_app(command, &source.replace("VALUE", value));
                assert_eq!(out.exit_code, 0, "{:?}", out.findings);
            }
        }
    }
}
