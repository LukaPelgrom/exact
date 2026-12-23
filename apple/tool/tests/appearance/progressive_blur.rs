#![cfg(target_os = "macos")]

//! `ProgressiveBlur.swift`, rendered over a scroll view on this Mac.

use super::solid_direct_corner_radius::{compile_scene, BOX_HOST};
use exact_apple_tool::root;
use std::fs;
use std::process::Command;

/// Runs `ProgressiveBlurProbe.swift` against `blur`, the text of `ProgressiveBlur.swift`.
fn progressive_blur_probe(blur: &str) -> std::process::Output {
    let temp = tempfile::tempdir().unwrap();
    let harness = temp.path().join("Probe.swift");
    let source = temp.path().join("ProgressiveBlur.swift");
    fs::write(
        &harness,
        [BOX_HOST, include_str!("ProgressiveBlurProbe.swift")].concat(),
    )
    .unwrap();
    // The probe has no app, so it has neither the setting nor a window.
    let blur = blur
        .replace(
            "UIAccessibility.isReduceTransparencyEnabled",
            "ProgressiveBlurProbe.system.reduced",
        )
        .replace(".window != nil", ".superview != nil");
    fs::write(&source, blur).unwrap();
    let bin = temp.path().join("progressive_blur");
    compile_scene(
        &[
            &root().join("apple/swift/Style.swift"),
            &root().join("apple/glass/GlassHost.swift"),
            &source,
            &harness,
        ],
        &bin,
        true,
        true,
    );
    Command::new(bin).output().unwrap()
}

#[test]
fn progressive_blur_fades_behind_a_sharp_foreground() {
    let blur = include_str!("../../../glass/ProgressiveBlur.swift");
    let run = progressive_blur_probe(blur);
    let error = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{error}");
    assert!(String::from_utf8_lossy(&run.stdout).contains("PROGRESSIVE_BLUR_PASSED"));

    for (find, replace, expected) in [
        (
            "top * (1 - Float($0) / last)",
            "top + 0 * Float($0)",
            "the bottom row is not clear",
        ),
        (
            "top * (1 - Float($0) / last)",
            "top * (1 - (Float($0) + 0.5) / Float(height))",
            "a strong blur reached the bottom row",
        ),
        (
            "blur.opaque = false",
            "blur.rechecking = false",
            "a new radius made the opaque box clear",
        ),
        (
            "if child === target { return true }",
            "if child === target { target.render(in: context); return true }",
            "the foreground leaked into its backdrop",
        ),
        (
            "self?.view?.setNeedsLayout()",
            "_ = self",
            "the blur kept the frame before the scroll",
        ),
        ("guard !drawing else", "guard true else", "exclusive access"),
        (
            "if looks <= 3 {",
            "if looks <= .max {",
            "looks in the time of",
        ),
        (
            "if looks <= 3 { refresh() }",
            "if looks <= 3 { refresh(); lookAgain() }",
            "looks at rest",
        ),
        (
            "if backdrop.moving { lookAgain() }",
            "",
            "looks at an animation",
        ),
        (
            "let animated = layer.animationKeys() != nil",
            "let animated = layer.animationKeys() != nil && !path.contains { $0 === layer }",
            "the blur stayed where its box rests",
        ),
        (
            "context.setFillColor(effect.standIn",
            "context.setFillColor(UIColor.clear",
            "the blur lost the glass under it",
        ),
    ] {
        assert_eq!(blur.matches(find).count(), 1, "{find}");
        let run = progressive_blur_probe(&blur.replace(find, replace));
        let error = String::from_utf8_lossy(&run.stderr);
        assert!(!run.status.success(), "{expected}: the seed passed");
        assert!(error.contains(expected), "{expected}: {error}");
    }
}
