use super::{finding, finding_sites, run, Files, Verdict};

#[test]
fn text_export_grant_locates_only_callable_text_saves() {
    let source = r#"component App:
  action unused:
    saveFile("draft", text="Draft", suggestedName="Draft.txt")
  action save:
    saveFile("path", "app:/data/tea.tsv", "Tea.tsv")
    saveFile("export", text="Tea", suggestedName="Tea.md")
    saveFile("other", text="Coffee", suggestedName="Coffee.md")
  view:
    button "Export" press=save
"#;
    let files: Files = &[
        ("app.contract", source.as_bytes()),
        (
            "app.json",
            br#"{"app":{"id":"org.example.export","name":"Export"}}"#,
        ),
    ];
    let (mac, _) = run("exact check macos", files);
    let key = "command.saveFile.text";
    assert_eq!(
        finding_sites(&mac, key),
        [("app.contract", 6), ("app.contract", 7)]
    );
    let grant = finding(&mac, key).unwrap();
    let range = grant.range.as_ref().unwrap();
    assert_eq!(&source[range.start..range.end], "saveFile");
    assert!(grant.message.contains("fs.write doc:/"));
    assert_eq!(
        finding_sites(&mac, "command.saveFile"),
        [("app.contract", 5)]
    );
    let (ios, _) = run("exact check ios", files);
    assert_eq!(
        finding_sites(&ios, "command.saveFile"),
        [3, 5, 6, 7].map(|line| ("app.contract", line))
    );
}

#[test]
fn macos_apple_sign_in_plans_require_an_external_profile() {
    let files: Files = &[
        ("app.json", br#"{"app":{"id":"test.probe","name":"Probe"},"packages":["local/probe"],"grants":["signin.apple"]}"#),
        ("modules/probe/module.contract", b"module:\n  requires signin.apple\n  async read() -> string\n"),
        ("modules/probe/macos/Probe.swift", b""),
        ("app.contract", br#"use read from "local/probe"
component App:
  mutation answer as shape string
  action start:
    send answer = read()
  view:
    button "Read" press=start
"#),
    ];
    for flags in [
        "",
        "--release",
        "--release --sign-identity Example",
        "--release --sign-identity Example --notary-profile Local --dmg",
    ] {
        let (plan, dir) = run(&format!("exact build macos --plan {flags}"), files);
        assert_eq!(plan.result["state"], "blocked", "{plan:?}");
        let why = plan.result["blockers"][0].as_str().unwrap();
        assert!(
            why.contains("--unsigned") && why.contains("Developer ID"),
            "{why}"
        );
        assert!(!dir.0.join(".exact/build/macos").exists());
        if cfg!(target_os = "macos") {
            let (build, _) = run(
                &format!("exact build macos --out app.contract {flags}"),
                files,
            );
            assert_eq!(build.findings[0].id, "build.signing-unavailable");
            assert_eq!(build.findings[0].message, why);
            let fix = serde_json::to_value(&build.findings[0].fixes[0]).unwrap();
            let args = fix["action"]["argv"].as_array().unwrap();
            assert!(args.iter().any(|a| a == "--unsigned"));
            assert_eq!(
                args.iter().any(|a| a == "--release"),
                flags.contains("--release")
            );
        }
    }
    for flags in [
        "--unsigned",
        "--release --unsigned",
        "--release --unsigned --dmg",
    ] {
        let (plan, dir) = run(&format!("exact build macos --plan {flags}"), files);
        assert_eq!(plan.result["state"], "prepared", "{plan:?}");
        let step = plan.result["steps"][0].as_str().unwrap();
        assert!(
            step.contains("embed") && step.contains("provisioning profile"),
            "{step}"
        );
        assert!(plan.result["entitlements"]
            .as_str()
            .unwrap()
            .contains("com.apple.developer.applesignin"));
        assert!(!dir.0.join(".exact/build/macos").exists());
    }
    let mut unused = files.to_vec();
    unused.last_mut().unwrap().1 = b"component App:\n  view:\n    text \"Hello\"\n";
    unused[0].1 = br#"{"app":{"id":"test.probe","name":"Probe"},"packages":["local/probe"],"grants":["signin.apple"],"host":{"macos":{"resources":[{"from":"missing.txt","to":"Resources/hello.txt"}]}}}"#;
    let (plan, _) = run("exact build macos --plan", &unused);
    assert_eq!(plan.result["state"], "prepared");
    assert!(plan.result.get("entitlements").is_none());
    assert!(plan.result.get("steps").is_none());
}

#[test]
fn frame_sizing_is_specific_to_web_previews() {
    let source = r#"component App:
  state count = 0
  action pick(e: MouseEvent):
    count = e.detail
  view:
    column:
      iframe src="https://preview.example/message" sandbox="" frame-sizing="content-height"
      iframe src="https://preview.example/message" sandbox="" frame-sizing="auto"
      dialog aria-label="Message":
        ::backdrop:
          background-color="red"
        button "Open" press=pick
"#;
    let files: Files = &[
        ("app.contract", source.as_bytes()),
        (
            "app.json",
            br#"{"app":{"id":"org.example.reader","name":"Reader"}}"#,
        ),
    ];
    let (web, _) = run("exact check web --strict", files);
    assert_eq!(web.exit_code, 0, "{:?}", web.findings);
    for host in ["macos", "ios", "android", "linux"] {
        let (out, _) = run(&format!("exact check {host}"), files);
        assert_eq!(out.exit_code, 1, "{host}");
        let mut lines = Vec::new();
        for error in &out.findings {
            if error.message.contains("Omit `frame-sizing` or target web") {
                assert_eq!(error.actual.as_deref(), Some("[lower-attr-tag]"));
                let range = error.range.as_ref().unwrap();
                assert_eq!(&source[range.start..range.end], "frame-sizing");
                lines.push(range.line);
            }
        }
        assert_eq!(lines, [7, 8], "{host} {:?}", out.findings);
        assert!(out
            .findings
            .iter()
            .any(|e| e.message.contains("::backdrop")));
        assert_eq!(
            finding(&out, "[mouse-detail-target]").is_some(),
            host != "macos"
        );
    }
}

#[test]
fn press_detail_requires_a_host_that_counts_clicks() {
    let app = br#"component App:
  state count = 0
  action pick(e: MouseEvent):
    count = e.detail
  view:
    button "Talk" press=pick
"#;
    let files: Files = &[
        (
            "app.json",
            br#"{"name":"Talk","app":{"name":"Talk","id":"org.example.talk"}}"#,
        ),
        ("app.contract", app),
    ];
    for cmd in ["exact check web", "exact check macos"] {
        let (out, _) = run(cmd, files);
        assert_eq!(out.verdict, Verdict::Pass, "{cmd} {:?}", out.findings);
    }
    for cmd in ["exact check ios", "exact check android"] {
        let (out, _) = run(cmd, files);
        assert_eq!(
            finding_sites(&out, "[mouse-detail-target]"),
            [("app.contract", 4)]
        );
        let point = std::str::from_utf8(app)
            .unwrap()
            .replace("e.detail", "e.clientX");
        let (out, _) = run(cmd, &[("app.contract", point.as_bytes())]);
        assert_eq!(out.verdict, Verdict::Pass, "{cmd} {:?}", out.findings);
    }
}

#[test]
fn macos_locates_unpresented_roles_and_field_types_before_packaging() {
    let source = r##"component App:
  state hex = "#7C5CFF"
  action picked(next: string):
    hex = next
  view:
    column role="marquee" aria-label="Steps":
      input type="color" value=hex aria-label="Text color" change=picked
      column role=(hex == "" ? "group" : "marquee"):
        text hex
      input type="file" aria-label="Upload"
      input type="radio" aria-label="Pick"
      input type="datetime-local" aria-label="Start"
      if hex == "":
        input type="file" role="marquee" aria-label="Conditional upload"
"##;
    let files: Files = &[("app.contract", source.as_bytes())];
    let (check, _) = run("exact check macos --strict", files);
    let keys = [
        ("host.macos.unpresented-role.marquee", &[6, 8, 14][..]),
        ("host.macos.unpresented-field.color", &[7][..]),
        ("host.macos.unpresented-control.file", &[10, 14][..]),
        ("host.macos.unpresented-control.radio", &[11][..]),
        ("host.macos.unpresented-control.datetime-local", &[12][..]),
    ];
    assert_eq!(check.exit_code, 1, "{check:?}");
    for (key, lines) in keys {
        let expected: Vec<_> = lines.iter().map(|&line| ("app.contract", line)).collect();
        assert_eq!(finding_sites(&check, key), expected);
        let diagnostic = finding(&check, key).unwrap();
        assert!(diagnostic.expected.is_some());
        if let Some(word) = key.strip_prefix("host.macos.unpresented-control.") {
            assert_eq!(
                diagnostic.message,
                format!("AppKit cannot present input type={word:?}")
            );
        }
    }
    if cfg!(target_os = "macos") {
        let (build, scratch) = run("exact build macos --unsigned", files);
        assert_eq!(build.exit_code, 1, "{build:?}");
        for (key, _) in keys {
            let actual = finding(&build, key).unwrap();
            let expected = finding(&check, key).unwrap();
            assert_eq!(actual.range, expected.range);
            assert_eq!(actual.related, expected.related);
            assert_eq!(actual.message, expected.message);
            assert_eq!(actual.expected, expected.expected);
        }
        assert!(!scratch.0.join(".exact/build/macos").exists());
    }
    let shown = source
        .replace("marquee", "group")
        .replace("type=\"file\"", "type=\"checkbox\"")
        .replace("type=\"radio\"", "type=\"date\"")
        .replace("type=\"datetime-local\"", "type=\"time\"");
    for ty in ["text", "email", "password"] {
        let app = shown.replace("type=\"color\"", &format!("type=\"{ty}\""));
        let (out, _) = run(
            "exact check macos --strict",
            &[("app.contract", app.as_bytes())],
        );
        assert_eq!(out.exit_code, 0, "{ty}: {:?}", out.findings);
    }
}

#[test]
fn macos_check_and_build_locate_the_vector_catalogue_refusal() {
    let bound_points = r#"component App:
  state pts = "0,0 4,4"
  view:
    svg(width=24, height=24):
      polyline(points=pts)
"#;
    let key = "host.macos.vector";
    let check = |command: &str, text: &str, token: &str, repair: &str| {
        let (out, scratch) = run(command, &[("app.contract", text.as_bytes())]);
        assert_ne!(out.exit_code, 0, "{command}");
        let issue = finding(&out, key).unwrap_or_else(|| panic!("{command}: {:?}", out.findings));
        let span = issue.range.as_ref().unwrap();
        assert_eq!(span.line, 5);
        assert_eq!(
            span.column,
            if token == "stroke-miterlimit" { 16 } else { 7 }
        );
        assert_eq!(&text[span.start..span.end], token);
        let fix = issue.expected.as_deref().unwrap();
        assert!(
            fix.contains(repair) && issue.message.contains(fix),
            "{issue:?}"
        );
        let rendered = exact_cli::render::envelope(&out);
        assert!(rendered.contains(&issue.message), "{rendered}");
        assert_eq!(exact_diag::render(issue).matches(fix).count(), 1);
        assert!(!scratch.0.join(".exact/build/macos").exists());
    };
    let bound_path = r#"component App:
  state d = "M0 0L4 4"
  view:
    svg(width=24, height=24):
      path(d=d)
"#;
    let invalid = bound_path.replace("d=d", r#"d="M0 0Lbroken""#);
    let command = "exact check macos --strict";
    let check_refusals = |cmd| {
        let refused = bound_points.replace(
            "points=pts",
            r#"stroke-miterlimit=(pts == "" ? 3 : 4), points=pts"#,
        );
        check(cmd, &refused, "stroke-miterlimit", "Write a literal number");
        check(cmd, &invalid, "path", "Correct the path data");
    };
    check_refusals(command);
    if cfg!(target_os = "macos") {
        check_refusals("exact build macos --unsigned");
    }
    let literal = bound_path.replace("d=d", r#"d="M0 0L4 4", stroke=(d == "" ? "red" : "blue")"#);
    for (host, text) in [
        (command, bound_path),
        (command, bound_points),
        (command, literal.as_str()),
        ("exact check ios", bound_path),
    ] {
        let (out, _) = run(host, &[("app.contract", text.as_bytes())]);
        assert_eq!(out.exit_code, 0, "{host}: {:?}", out.findings);
    }
}

#[test]
fn macos_window_dimensions_are_manifest_findings() {
    for (width, height) in [(300, 300), (400, 200)] {
        let manifest = serde_json::json!({
            "app": {"id": "org.example.small", "name": "Probe"},
            "host": {"macos": {"window": {"width": width, "height": height}}}
        })
        .to_string();
        let files: Files = &[
            ("app.json", manifest.as_bytes()),
            (
                "app.contract",
                b"component App:\n  view:\n    text \"One\"\n",
            ),
        ];
        let (check, _) = run("exact check macos", files);
        assert_eq!(check.verdict, Verdict::Findings, "{check:?}");
        assert_eq!(check.exit_code, 1);
        assert_eq!(check.findings[0].id, "check.finding");
        let message = &check.findings[0].message;
        assert!(
            message.contains("host.macos.window minWidth/minHeight"),
            "{message}"
        );
        assert!(message.contains("fix app.json"));
        if cfg!(target_os = "macos") {
            let (build, scratch) = run("exact build macos --unsigned", files);
            assert_eq!(build.verdict, check.verdict, "{build:?}");
            assert_eq!(build.exit_code, 1);
            assert_eq!(build.findings[0].id, "check.finding");
            assert_eq!(&build.findings[0].message, message);
            assert!(!scratch.0.join(".exact/build/macos").exists());
        }
    }
}

#[test]
fn check_admits_video_controls_and_refuses_audio() {
    let app = br#"component App:
  state shown = false
  view:
    column:
      video src="https://media.example/clip.mp4" controls=shown width=320 height=180
      video src="https://media.example/clip.mp4" controls=false width=320 height=180
"#;
    let files: Files = &[("app.contract", app)];
    let (mac, _) = run("exact check macos", files);
    assert_eq!(mac.verdict, Verdict::Pass, "{:?}", mac.findings);
    let audio =
        b"component App:\n  view:\n    audio \"https://media.example/clip.mp3\" controls=true\n";
    let (refused, _) = run("exact check macos", &[("app.contract", audio)]);
    assert!(
        finding(&refused, "node.Audio").is_some(),
        "{:?}",
        refused.findings
    );
}

#[test]
fn macos_workspace_refusals_locate_the_authored_declaration() {
    let source = include_str!("../../../host/macos/tests/words/app.contract");
    let manifest = include_str!("../../../host/macos/tests/words/app.json");
    let duplicate = source.replace("id=\"last\"", "id=\"reads\"");
    let missing = manifest.replace("\"vocabulary\"", "\"absent\"");
    let wrong = manifest.replace("\"vocabulary\"", "[\"vocabulary\"]");
    let unknown = manifest.replace(
        "\"vocabulary\"",
        "\"vocabulary\", \"sortColumn\": \"absent\"",
    );
    let syntax = source.replace(" key=w.id", "");
    for (code, json, file, token) in [
        (duplicate.as_str(), manifest, "app.contract", "th"),
        (source, &missing, "app.json", "\"absent\""),
        (source, &wrong, "app.json", "[\"vocabulary\"]"),
        (source, &unknown, "app.json", "\"sortColumn\""),
        (syntax.as_str(), manifest, "app.contract", ":"),
    ] {
        let files: Files = &[
            ("app.json", json.as_bytes()),
            ("app.contract", code.as_bytes()),
        ];
        let mut expected = None;
        for cmd in [
            "exact check macos",
            "exact build macos --release --unsigned",
        ] {
            if cmd.contains("build") && !cfg!(target_os = "macos") {
                continue;
            }
            let (out, dir) = run(cmd, files);
            assert_eq!(out.exit_code, 1, "{out:?}");
            let issue = &out.findings[0];
            let span = issue.range.as_ref().unwrap_or_else(|| panic!("{issue:?}"));
            assert_eq!(span.file, file);
            let text = if file == "app.json" { json } else { code };
            assert_eq!(&text[span.start..span.end], token);
            if token == "th" {
                assert_eq!(
                    span.start,
                    duplicate.rfind("th scope=\"col\" id=\"reads\"").unwrap()
                );
            }
            assert_eq!(expected.get_or_insert(span.clone()), span);
            assert!(!dir.0.join(".exact/build/macos").exists());
        }
    }
}

#[test]
fn workspace_type_selection_refusals_name_the_attribute_and_remedy() {
    let files: Files = &[
        (
            "app.json",
            br#"{"name":"Words","app":{"name":"Words","id":"org.example.words"}}"#,
        ),
        (
            "app.contract",
            b"component App:\n  view:\n    button \"Word\" -exact-type-select=\"kyou\"\n",
        ),
    ];
    for host in ["macos", "ios", "android", "linux", "web"] {
        let (out, _) = run(&format!("exact check {host}"), files);
        assert_eq!(out.exit_code, 1, "{host}: {:?}", out.findings);
        assert!(
            out.findings
                .iter()
                .any(|d| d.message.contains("-exact-type-select")
                    && (d.message.contains("visible search text")
                        || d.expected
                            .as_deref()
                            .is_some_and(|s| s.contains("visible search text")))),
            "{host}: {:?}",
            out.findings
        );
    }
}
