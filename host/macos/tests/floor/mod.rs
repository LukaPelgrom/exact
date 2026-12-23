use super::{fs, workspace_root, Command, Path, PathBuf};

pub(super) fn build_floor_app(out_dir: &Path) -> (PathBuf, PathBuf) {
    let ws = workspace_root();
    let sdk = exact_apple_tool::sdk_tool(
        "xcrun",
        &exact_apple_tool::strings(&["--sdk", "macosx", "--show-sdk-path"]),
    )
    .unwrap();
    let work = out_dir.join("floor-work");
    fs::create_dir_all(&work).unwrap();
    let clock_o = work.join("Clock.o");
    let st = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "clang",
            "-target",
            "arm64-apple-macos14.0",
            "-isysroot",
            &sdk,
            "-O2",
            "-I",
            ws.join("apple/include").to_str().unwrap(),
            "-c",
            ws.join("apple/swift/Clock.c").to_str().unwrap(),
            "-o",
            clock_o.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(st.success());

    let bundle = out_dir.join("Floor.app");
    let _ = fs::remove_dir_all(&bundle);
    let macos = bundle.join("Contents/MacOS");
    fs::create_dir_all(&macos).unwrap();
    let exec = macos.join("Floor");
    let bridge = work.join("FloorBridge.h");
    fs::write(&bridge, "#include \"Clock.h\"\n").unwrap();
    let st = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "swiftc",
            "-parse-as-library",
            "-swift-version",
            "5",
            "-Osize",
            "-whole-module-optimization",
            "-target",
            "arm64-apple-macos14.0",
            "-sdk",
            &sdk,
            "-import-objc-header",
            bridge.to_str().unwrap(),
            "-I",
            ws.join("apple/include").to_str().unwrap(),
            "-framework",
            "AppKit",
            ws.join("host/macos/tests/floor.swift").to_str().unwrap(),
            clock_o.to_str().unwrap(),
            "-o",
            exec.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(st.success());
    let _ = Command::new("/usr/bin/strip")
        .args(["-x", exec.to_str().unwrap()])
        .status();
    fs::write(
        bundle.join("Contents/Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>Floor</string>
  <key>CFBundleIdentifier</key><string>com.exact.floor</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>"#,
    )
    .unwrap();
    let _ = Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&bundle)
        .status();
    (bundle, exec)
}

pub(super) fn zip_bytes(bundle: &Path, out_zip: &Path) -> u64 {
    let _ = fs::remove_file(out_zip);
    let st = Command::new("/usr/bin/ditto")
        .args(["-c", "-k", "--keepParent"])
        .arg(bundle)
        .arg(out_zip)
        .status()
        .unwrap();
    assert!(st.success());
    fs::metadata(out_zip).unwrap().len()
}
