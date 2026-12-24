use super::{run, Envelope};

const BROWSER: &[&str] = &[
    r#"poster="https://example.com/cover.jpg""#,
    r#"preload="metadata""#,
    r#"crossorigin="anonymous""#,
    r#"controlslist="nodownload""#,
    "disableremoteplayback=true",
    "disablepictureinpicture=off",
    "preservesPitch=false",
    "playbackVisibilityThreshold=0.5",
];

const PLAYER: &[&str] = &[
    "preferredPeakBitRate=2000",
    "preferredForwardBufferDuration=2",
    "automaticallyWaitsToMinimizeStalling=false",
    "requiresLinearPlayback=true",
    "showsTimecodes=off",
    "allowsVideoFrameAnalysis=false",
    "exitsFullScreenWhenPlaybackEnds=true",
    "canStartPictureInPictureAutomaticallyFromInline=true",
    "preventsDisplaySleepDuringVideoPlayback=false",
];

fn check(host: &str, options: &[&str]) -> Envelope {
    let mut source = String::from("component App:\n  state off = false\n  view:\n    column:\n");
    for option in options {
        source.push_str(&format!(
            "      video src=\"https://example.com/movie.mp4\" controls=true width=320 height=180 {option}\n"
        ));
    }
    run(
        &format!("exact check {host} --strict"),
        &[
            ("app.contract", source.as_bytes()),
            (
                "app.json",
                br#"{"app":{"id":"org.example.player","name":"Player"}}"#,
            ),
        ],
    )
    .0
}

fn refused(host: &str, options: &[&str]) {
    let out = check(host, options);
    assert_eq!(out.exit_code, 1, "{host}: {:?}", out.findings);
    assert_eq!(
        out.findings.len(),
        options.len(),
        "{host}: {:?}",
        out.findings
    );
    for (index, option) in options.iter().enumerate() {
        let name = option.split_once('=').unwrap().0;
        let finding = out
            .findings
            .iter()
            .find(|f| f.message.contains(name))
            .unwrap_or_else(|| panic!("{host}: {name}: {:?}", out.findings));
        assert_eq!(
            finding.range.as_ref().unwrap().line,
            index + 5,
            "{finding:?}"
        );
        assert!(
            finding.message.contains("Remove")
                || finding.fixes.iter().any(|fix| fix.title.contains("Remove")),
            "{finding:?}"
        );
    }
}

#[test]
fn native_video_checks_every_unsupported_binding() {
    let options = [BROWSER, PLAYER].concat();
    for host in ["ios", "macos", "android"] {
        refused(host, &options);
        let playback = "muted=true loop=true playsinline=true autoplay=true paused=off volume=0.5 playbackRate=1.25 currentTime=2";
        let out = check(host, &[playback]);
        assert_eq!(out.exit_code, 0, "{host}: {:?}", out.findings);
    }
}

#[test]
fn apple_video_accepts_only_a_fixed_picture_in_picture_opt_out() {
    for host in ["ios", "macos"] {
        let out = check(host, &["disablepictureinpicture=true"]);
        assert_eq!(out.exit_code, 0, "{host}: {:?}", out.findings);
        refused(host, &["disablepictureinpicture=false"]);
    }
}

#[test]
fn web_video_checks_player_options_and_keeps_browser_attributes() {
    refused("web", PLAYER);
    let out = check("web", BROWSER);
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);
}

const POSTER: super::Files = &[
    (
        "app.contract",
        br#"component App:
  view:
    video src="https://example.com/movie.mp4" poster="https://example.com/cover.jpg" controls=true width=320 height=180
"#,
    ),
    ("app.json", br#"{"app":{"id":"org.example.player","name":"Player"}}"#),
];

#[test]
fn ios_video_stamp_separates_player_settings_from_host_support() {
    let source = std::str::from_utf8(POSTER[0].1).unwrap();
    for sdk in ["simulator", "device"] {
        let command = format!("exact build ios --sdk {sdk} --plan");
        for (option, repair) in [
            ("", None),
            ("disablepictureinpicture=true", None),
            ("disablepictureinpicture=false", Some("or set it to `true`")),
            (BROWSER[0], Some("Remove `poster`")),
        ] {
            let video = source.replace(BROWSER[0], option);
            let (plan, _) = run(&command, &[("app.contract", video.as_bytes()), POSTER[1]]);
            assert_eq!(plan.exit_code, 0, "{:?}", plan.findings);
            assert_eq!(
                plan.result["stampable"],
                sdk == "simulator" && repair.is_none()
            );
            let reasons = plan.result["native_reasons"].as_array().unwrap();
            let missing_player = reasons.iter().filter(|r| r["kind"] == "video_unsupported");
            assert_eq!(
                missing_player.count(),
                usize::from(sdk == "device"),
                "{reasons:?}"
            );
            assert!(!plan.text.contains("does not yet link"), "{}", plan.text);
            if let Some(repair) = repair {
                let setting = reasons
                    .iter()
                    .find(|r| r["kind"] == "video_setting_unsupported")
                    .unwrap_or_else(|| panic!("{reasons:?}"));
                let detail = setting["detail"].as_str().unwrap();
                assert!(detail.starts_with("app.contract:3:47: "), "{detail}");
                assert!(
                    detail.contains(repair) && plan.text.contains(detail),
                    "{detail}"
                );
            } else {
                assert!(!plan.text.contains("Remove"), "{}", plan.text);
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_video_build_keeps_the_binding_and_product_refusals() {
    let pruned = br#"component App:
  view:
    column:
      Episode(show=false)
component Episode:
  props:
    show: bool
  view:
    if show:
      video src="https://example.com/movie.mp4" poster="https://example.com/cover.jpg"
    else:
      text "Episode"
"#;
    let border = br#"component App:
  view:
    column border-top-style="solid":
      video src="https://example.com/movie.mp4" poster="https://example.com/cover.jpg"
"#;
    for (source, missing_border) in [
        (pruned.as_slice(), false),
        (border, true),
        (POSTER[0].1, false),
    ] {
        let files = &[("app.contract", source), POSTER[1]];
        let (check, _) = run("exact check macos", files);
        let (build, _) = run("exact build macos --unsigned", files);
        assert_eq!(build.exit_code, 1, "{:?}", build.findings);
        let refused = super::finding(&build, "video.poster")
            .unwrap_or_else(|| panic!("{:?}", build.findings));
        let expected = super::finding(&check, "video.poster").unwrap();
        assert!(refused.range.is_some());
        assert_eq!(refused.range, expected.range);
        assert_eq!(refused.message, expected.message);
        assert_eq!(
            super::finding(&build, "paint.border-current-colour").is_some(),
            missing_border,
            "{:?}",
            build.findings
        );
        for f in &build.findings {
            assert!(f.fixes.iter().any(|fix| matches!(&fix.action,
                exact_diag::Action::Command { argv } if argv == &["exact", "check", "macos", "--json"]
            )), "{f:?}");
        }
    }
}
