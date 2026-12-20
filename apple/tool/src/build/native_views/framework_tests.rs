use super::*;

/// Exercise the production graph for a simulator slice.
fn link_frameworks(app_dir: &Path, bundle: &Path) -> Result<Vec<String>, String> {
    let mut graph = sdk::Graph::default();
    graph.frameworks(&app_dir.join("modules/apple"), "iphonesimulator")?;
    let mut args = Vec::new();
    graph.link(bundle, "arm64-apple-ios17.0-simulator", &mut args)?;
    Ok(args)
}

#[test]
fn swift_package_sources_stay_out_of_the_app_module() {
    let app = tempfile::tempdir().unwrap();
    let base = app.path().join("modules/apple");
    let package = base.join("SDK/Tiles");
    fs::create_dir_all(package.join("Sources")).unwrap();
    fs::write(package.join("Package.swift"), "").unwrap();
    fs::write(package.join("Sources/Tiles.swift"), "").unwrap();
    fs::write(base.join("View.swift"), "").unwrap();
    assert_eq!(
        discover_swift_sources(app.path()).unwrap(),
        [base.join("View.swift").canonicalize().unwrap()]
    );
}

#[test]
fn only_link_the_selected_sdk_and_copy_its_resources() {
    let app = tempfile::tempdir().unwrap();
    let bundle = tempfile::tempdir().unwrap();
    let base = app.path().join("modules/apple/Frameworks");
    for sdk in ["iphoneos", "iphonesimulator"] {
        let dir = base.join(sdk).join("Tiles.framework");
        fs::create_dir_all(dir.join("Tiles.bundle")).unwrap();
        fs::write(dir.join("Tiles"), b"!<arch>\n").unwrap();
        fs::write(dir.join("Tiles.bundle/icon"), sdk).unwrap();
        fs::write(dir.join("internal.swift"), "").unwrap();
    }
    assert!(discover_swift_sources(app.path()).unwrap().is_empty());
    let args = link_frameworks(app.path(), bundle.path()).unwrap();
    assert!(args.ends_with(&["-framework".into(), "Tiles".into()]));
    assert_eq!(
        fs::read_to_string(bundle.path().join("Tiles.bundle/icon")).unwrap(),
        "iphonesimulator"
    );
    let duplicate = base.join("iphonesimulator/Other.framework/Tiles.bundle");
    fs::create_dir_all(&duplicate).unwrap();
    fs::write(duplicate.parent().unwrap().join("Other"), b"!<arch>\n").unwrap();
    assert!(link_frameworks(app.path(), bundle.path()).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn versioned_archives_own_resources_only_at_their_real_version() {
    use std::os::unix::fs::symlink;
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let base = root.join("Frameworks/macosx/StaticMap.framework");
    let version = base.join("Versions/A");
    let target = root.join("Contents/Resources");
    fs::create_dir_all(version.join("Resources/Map.bundle")).unwrap();
    fs::write(version.join("Resources/Map.bundle/marker"), "map").unwrap();
    fs::write(version.join("StaticMap"), b"!<arch>\n").unwrap();
    symlink("A", base.join("Versions/Current")).unwrap();
    symlink("Versions/Current/StaticMap", base.join("StaticMap")).unwrap();
    let link = || {
        let mut graph = sdk::Graph::default();
        graph.frameworks(root, "macosx")?;
        graph.link(&target, "arm64-apple-macos14", &mut vec![])
    };
    symlink("Versions/A/Resources", base.join("Resources")).unwrap();
    assert!(link().is_err());
    fs::remove_file(base.join("Resources")).unwrap();
    symlink("Versions/Current/Resources", base.join("Resources")).unwrap();
    link().unwrap();
    assert!(target.join("Map.bundle/marker").is_file());
    assert!(!root.join("Contents/Frameworks").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn sdk_rejects_an_unloadable_framework_and_embeds_only_the_requested_slice() {
    use std::process::Command;
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let framework = "modules/apple/Frameworks/iphonesimulator/Tiles.framework";
    let dir = root.join(framework);
    let bundle = root.join("Demo.app");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("Info.plist"),r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleExecutable</key><string>Tiles</string><key>CFBundleIdentifier</key><string>dev.tiles</string><key>CFBundlePackageType</key><string>FMWK</string><key>CFBundleVersion</key><string>1</string></dict></plist>"#).unwrap();
    fs::write(root.join("tiles.c"), "int tiles(void) {return 7;}").unwrap();
    let output = format!("{framework}/Tiles");
    let binary = root.join(&output);
    let xcrun = |args: &[&str]| crate::run_in(root, "xcrun", &crate::strings(args)).unwrap();
    let sim = "iphonesimulator";
    let compile = |sdk, triple, id, dependency: Option<&str>| {
        let mut args = vec!["--sdk", sdk, "clang", "-target", triple, "-dynamiclib"];
        args.extend(["-install_name", id, "-o", &output, "tiles.c"]);
        if let Some(peer) = dependency {
            args.extend(["-Xlinker", "-needed_library", "-Xlinker", peer]);
        }
        xcrun(&args);
    };
    let link = || link_frameworks(root, &bundle);
    let id = "@rpath/Tiles.framework/Tiles";
    let triple = "arm64-apple-ios17.0-simulator";
    fs::write(
        root.join("Async.swift"),
        "public func load() async { await Task.yield() }",
    )
    .unwrap();
    let mut swift_args = vec![
        "--sdk",
        sim,
        "swiftc",
        "-target",
        "arm64-apple-ios13.0-simulator",
    ];
    swift_args.extend(["-emit-library", "-Xlinker", "-install_name", "-Xlinker", id]);
    swift_args.extend(["Async.swift", "-o", &output]);
    xcrun(&swift_args);
    link().unwrap();
    fs::remove_dir_all(bundle.join("Frameworks")).unwrap();
    compile(sim, triple, "/tmp/Tiles", None);
    assert!(link().unwrap_err().contains("@rpath"));
    compile("iphoneos", "arm64-apple-ios17.0", id, None);
    assert!(link().unwrap_err().contains("IOSSIMULATOR"));
    compile(sim, "arm64-apple-ios26.0-simulator", id, None);
    assert!(link().unwrap_err().contains("minimum"));
    for dependency in [
        "@rpath/Peer.framework/Peer",
        "@rpath/libswift_Concurrency.dylib",
    ] {
        compile(sim, triple, dependency, None);
        fs::rename(&binary, root.join("Peer")).unwrap();
        compile(sim, triple, id, Some("Peer"));
        assert!(link().unwrap_err().contains(dependency));
    }
    compile(sim, "x86_64-apple-ios17.0-simulator", id, None);
    assert!(link().unwrap_err().contains("no arm64 slice"));
    fs::rename(&binary, root.join("intel")).unwrap();
    compile(sim, triple, id, None);
    xcrun(&["lipo", "-create", &output, "intel", "-output", &output]);
    fs::create_dir_all(dir.join("Nested.framework")).unwrap();
    assert!(link().unwrap_err().contains("Nested.framework"));
    fs::remove_dir(dir.join("Nested.framework")).unwrap();
    fs::create_dir_all(dir.join("Icons.bundle")).unwrap();
    fs::write(dir.join("Icons.bundle/label"), "marker").unwrap();
    let args = link().unwrap();
    assert!(args.iter().any(|a| a == "@executable_path/Frameworks"));
    assert!(!bundle.join("Icons.bundle").exists());
    let staged = "Demo.app/Frameworks/Tiles.framework";
    let embedded = root.join(staged);
    assert!(embedded.join("Tiles").is_file());
    assert_eq!(
        xcrun(&["lipo", "-archs", &format!("{staged}/Tiles")]),
        "arm64"
    );
    assert_eq!(
        fs::read_to_string(embedded.join("Icons.bundle/label")).unwrap(),
        "marker"
    );
    sign_frameworks(&bundle, "-", false).unwrap();
    let verify = || {
        Command::new("/usr/bin/codesign")
            .arg("--verify")
            .arg(&embedded)
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(verify());
    fs::write(embedded.join("Icons.bundle/label"), "changed").unwrap();
    assert!(!verify());
    super::super::publication::prepare_bundle(&bundle).unwrap();
    assert!(!embedded.exists());
}
