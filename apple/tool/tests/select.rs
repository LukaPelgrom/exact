//! Exercise the UIKit button, menu and trait updates without booting a simulator.
#![cfg(target_os = "macos")]

use std::{fs, path::Path, process::Command};

#[test]
fn select_uses_the_native_popup_and_resets_on_reuse() {
    let apple = exact_apple_tool::root().join("apple");
    let dir = tempfile::tempdir().unwrap();
    let probe = dir.path().join("SelectProbe");
    let sdk = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .unwrap();
    assert!(sdk.status.success());
    let sdk = String::from_utf8(sdk.stdout).unwrap();
    let ios = Path::new(sdk.trim()).join("System/iOSSupport");
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    let header = dir.path().join("Scene.h");
    let scene = dir.path().join("Scene.swift");
    fs::write(&header, exact_scene::NATIVE_C_HEADER).unwrap();
    fs::write(&scene, exact_scene::NATIVE_SWIFT).unwrap();
    let build = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "swiftc",
            "-parse-as-library",
            "-target",
            &format!("{arch}-apple-ios17.0-macabi"),
        ])
        .arg("-Fsystem")
        .arg(ios.join("System/Library/Frameworks"))
        .arg("-L")
        .arg(ios.join("usr/lib"))
        .arg("-import-objc-header")
        .arg(header)
        .arg(scene)
        .arg(apple.join("swift/Select.swift"))
        .arg(apple.join("tool/tests/select/Probe.swift"))
        .arg("-o")
        .arg(&probe)
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    for mode in ["--fixed", "--live"] {
        let run = Command::new(&probe).arg(mode).output().unwrap();
        assert!(
            run.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
}
