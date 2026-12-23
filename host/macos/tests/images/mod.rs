use super::*;

fn check_app_files(program: &str) -> std::process::Output {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.swift");
    fs::write(&source, program).unwrap();
    let header = dir.path().join("Scene.h");
    fs::write(&header, exact_scene_images::C_HEADER).unwrap();
    Command::new("xcrun")
        .args(["swift", "-import-objc-header"])
        .arg(header)
        .arg(source)
        .env("EXACT_IMAGE_TEST_DIR", dir.path())
        .output()
        .unwrap()
}

#[test]
#[ignore = "compiles the AppKit image loader once for each seeded mutation"]
fn seeded_app_image_files_are_read_afresh_inside_their_roots() {
    let mut program = exact_apple_tool::build::image_data_swift(false);
    program.push_str(concat!(
        include_str!("../../../../apple/image-pipeline/ExactAppFiles.swift"),
        include_str!("../../../../apple/image-pipeline/ImagePixels.swift"),
        include_str!("../../swift/ActualSize.swift"),
        include_str!("../../swift/IdentifiedView.swift"),
        include_str!("../../swift/Borders.swift"),
        include_str!("../../swift/Images.swift"),
        include_str!("AppImageFiles.swift"),
        "MainActor.assumeIsolated { try! MacImageLoader.checkAppFiles() }\n",
    ));
    let unmutated = check_app_files(&program);
    assert!(
        unmutated.status.success(),
        "{}",
        String::from_utf8_lossy(&unmutated.stderr)
    );
    let seeds = [
        (
            "bundle lookup",
            "let appFile = relPath.utf8.starts(with: \"app:/\".utf8)",
            "let appFile = false",
            "could not load app:/",
        ),
        (
            "shared pending read",
            r#"appFile ? "app:/\(UUID())" : relPath"#,
            "relPath",
            "a replaced file stayed cached",
        ),
        (
            "recycled app file",
            "      !source.utf8.starts(with: \"app:/\".utf8),\n",
            "",
            "a recycled row kept a file the app can replace",
        ),
        (
            "unresolved root",
            "realpath(root.base, nil)",
            "strdup(root.base)",
            "could not load app:/",
        ),
        (
            "link inside the root",
            " | O_NOFOLLOW_ANY",
            "",
            "inside.png was not refused",
        ),
        (
            "parent component",
            "$0 != \"..\"",
            "true",
            "was not refused with NSCocoaErrorDomain 258",
        ),
        (
            "an image's limit on a player's file",
            "== mode_t(S_IFREG)\n",
            "== mode_t(S_IFREG), info.st_size <= 16 << 20\n",
            "a player has the size limit of an image",
        ),
    ];
    std::thread::scope(|scope| {
        let runs = seeds.map(|(seed, from, to, refusal)| {
            assert_eq!(program.matches(from).count(), 1, "{seed}");
            let mutated = program.replacen(from, to, 1);
            let run = scope.spawn(move || check_app_files(&mutated));
            (seed, refusal, run)
        });
        for (seed, refusal, run) in runs {
            let output = run.join().unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !output.status.success() && stderr.contains(refusal),
                "{seed}: {stderr}"
            );
        }
    });
}

const SHAPE: &str = r#"<svg viewBox="-2 -1 12 8" fill="currentColor"><path fill-rule="evenodd" d="M0 0h7v6H0ZM1 1h4v4H1Z"/><path fill-rule="evenodd" d="M8 0h1v2H8Z"/><path fill-rule="evenodd" d="M8 0h1v2H8Z"/></svg>"#;
const FORMA: &str =
    "forma app\n\ntheme\n  ink = #000000\n\nicons\n  icon.shape = icon(svg \"shape.svg\")\n";

#[test]
fn macos_links_the_icon_reader_only_for_a_named_icon() {
    let app = tempfile::tempdir().unwrap();
    let dir = app.path();
    fs::create_dir(dir.join("assets")).unwrap();
    fs::write(dir.join("assets/shape.svg"), SHAPE).unwrap();
    fs::write(dir.join("app.forma"), FORMA).unwrap();
    for (symbol, linked) in [("icon.shape", true), ("search", false)] {
        let source =
            format!("component App:\n  view:\n    image \"symbol:{symbol}\" aria-label=\"Icon\"\n");
        fs::write(dir.join("app.contract"), source).unwrap();
        let (plan, _) = exact_macos::build::compile_app_plan(dir).unwrap();
        let config = exact_macos::MacosAppConfig::defaults_for("Icon");
        let selected = exact_macos::select::select_for_plan(&plan, &config, true);
        let (_, swift) = exact_macos::build::emit_links(&selected);
        assert_eq!(swift.contains("let templateIcons"), linked, "{symbol}");
        assert_eq!(selected.template_icons, linked, "{symbol}");
        assert_eq!(
            exact_apple_stamp::vectors::needed(&plan),
            linked,
            "{symbol}"
        );
    }
}

#[test]
#[ignore = "draws a named icon in a page, buttons, the toolbar and the menu bar"]
fn named_icons_draw_wherever_a_symbol_does() {
    // Equal drawings share a record, which the icon reader has to step over.
    let drawing =
        "          svg width=8 height=8 viewBox=\"0 0 8 8\":\n            path d=\"M0 0H8V8H0Z\"\n";
    for drawings in [String::new(), drawing.repeat(2)] {
        let app = tempfile::tempdir().unwrap();
        let dir = app.path();
        fs::create_dir(dir.join("assets")).unwrap();
        fs::write(dir.join("assets/shape.svg"), SHAPE).unwrap();
        fs::write(dir.join("app.forma"), FORMA).unwrap();
        fs::write(
            dir.join("app.json"),
            r#"{"app":{"name":"Named","id":"org.example.named"},"host":{"macos":{"workerEngine":false}}}"#,
        )
        .unwrap();
        fs::write(
            dir.join("app.contract"),
            format!(
                r##"routes nav:
  home "/"
component App:
  state count = 0
  action add:
    count = count + 1
  view:
    main navigationKey=`${{top(nav).id}}` width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${{e.id}}` navigationBar="auto" position="absolute" inset=0 align-items="flex-start":
          header:
            h1 "Icons"
            button aria-label="Bar" press=add:
              image "symbol:icon.shape"
          image "symbol:icon.shape" testId="natural" font-size=30
          image "symbol:icon.shape" testId="red" color="#ff0000" width=24 height=16
          image "symbol:icon.shape" testId="layers" color="#ff0000" -exact-symbol-rendering="hierarchical" width=24 height=16
          button appearance="auto" aria-label="Native" testId="native" press=add:
            image "symbol:icon.shape" font-size=18
          button appearance="auto" aria-label="Blue" testId="blue" press=add:
            image "symbol:icon.shape" font-size=18 -exact-tint-color="#0000ff"
          button appearance="auto" aria-label="Veil" testId="veil" press=add:
            image "symbol:icon.shape" font-size=18 -exact-tint-color="#0000ff80"
          button -exact-menu="status" aria-label="Status" press=add:
            image "symbol:icon.shape"
{drawings}"##
            ),
        )
        .unwrap();
        exercise_window(
            dir,
            &workspace_root().join("target/macos-named-icons"),
            "Named",
            include_str!("NamedIcons.swift"),
            false,
        );
    }
}
