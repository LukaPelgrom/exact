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
