//! `NativeAppearance.swift` with `FieldFocus.swift`: which views take hits and which editors
//! take focus, including a view whose node left the snapshot.
use super::{acquire_simulator, compile_swift, repo_root, run_on_sim};
use std::fs;

const NATIVE_APPEARANCE_HARNESS: &str = include_str!("NativeAppearanceProbe.swift");

#[test]
fn native_appearance_respects_header_search_and_removed_nodes() {
    let src = fs::read_to_string(repo_root().join("apple/swift/NativeAppearance.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let na_path = tmp.path().join("NativeAppearance.swift");
    let focus_path = repo_root().join("apple/swift/FieldFocus.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let bin = tmp.path().join("na_fix");
    fs::write(&na_path, &src).unwrap();
    fs::write(&harness_path, NATIVE_APPEARANCE_HARNESS).unwrap();
    compile_swift(&[&na_path, &focus_path, &harness_path], &[], &bin);

    // W1 negative control: restoring force-unwrap in cssCanTraverse must trap/fail.
    let seeded_traverse = src.replacen(
        "  guard let node = s.node(id) else { return false }\n  let effect: ExactSceneEffect? = s.row(id, .effect)\n  return effect?.interactive == 0 && !s.inert(id) && node.flags & SceneFlag.disabled == 0",
        "  let effect: ExactSceneEffect? = s.row(id, .effect)\n  return effect?.interactive == 0 && !s.inert(id) && s.node(id)!.flags & SceneFlag.disabled == 0",
        1,
    );
    assert_ne!(
        seeded_traverse, src,
        "W1 cssCanTraverse anchor must exist in NativeAppearance.swift"
    );
    let seeded_t_path = tmp.path().join("NativeAppearanceSeedT.swift");
    let seeded_t_bin = tmp.path().join("na_seed_traverse");
    fs::write(&seeded_t_path, &seeded_traverse).unwrap();
    compile_swift(
        &[&seeded_t_path, &focus_path, &harness_path],
        &[],
        &seeded_t_bin,
    );

    // W1 negative control: restoring force-unwrap in cssCanReceive must trap/fail.
    let seeded_receive = src.replacen(
        "guard let node = s.node(id) else { return false }\n  let effect: ExactSceneEffect? = s.row(id, .effect)\n  guard effect?.interactive != 0",
        "let node = s.node(id)!\n  let effect: ExactSceneEffect? = s.row(id, .effect)\n  guard effect?.interactive != 0",
        1,
    );
    assert_ne!(
        seeded_receive, src,
        "W1 cssCanReceive anchor must exist in NativeAppearance.swift"
    );
    let seeded_r_path = tmp.path().join("NativeAppearanceSeedR.swift");
    let seeded_r_bin = tmp.path().join("na_seed_receive");
    fs::write(&seeded_r_path, &seeded_receive).unwrap();
    compile_swift(
        &[&seeded_r_path, &focus_path, &harness_path],
        &[],
        &seeded_r_bin,
    );

    let covered = src.replacen(
        "return s.acceptsTarget(id, generation: node.generation)",
        "return !s.inert(id)",
        1,
    );
    assert_ne!(covered, src);
    let covered_path = tmp.path().join("CoveredSeed.swift");
    let covered_bin = tmp.path().join("na_seed_cover");
    fs::write(&covered_path, covered).unwrap();
    compile_swift(
        &[&covered_path, &focus_path, &harness_path],
        &[],
        &covered_bin,
    );

    let ungated = src.replacen("!nativeSearchField(view) && ", "", 1);
    assert_ne!(ungated, src);
    let search_path = tmp.path().join("SearchSeed.swift");
    let search_bin = tmp.path().join("na_seed_search");
    fs::write(&search_path, ungated).unwrap();
    compile_swift(
        &[&search_path, &focus_path, &harness_path],
        &[],
        &search_bin,
    );

    // Each edit breaks one side of the focus rule.
    let rule = "return cssCanTraverse(view) && !(view is UITextInput)";
    let refusals = [
        (
            rule,
            "return false",
            "a pass-through ancestor refused focus",
        ),
        (
            rule,
            "return !(view is UITextInput)",
            "a disabled ancestor accepted focus",
        ),
        (
            "&& !s.inert(id) && node.flags & SceneFlag.disabled == 0\n}\n///",
            "&& !s.inert(id)\n}\n///",
            "a disabled pass-through ancestor accepted focus",
        ),
        (
            rule,
            "return cssCanTraverse(view)",
            "an editor that takes no input accepted focus",
        ),
        (
            "return !view.isHidden",
            "return cssCanTraverse(view)",
            "a container fading in refused focus",
        ),
        (
            ", host.views[id] === view else",
            ", id > 0, host.window != nil else",
            "a disabled native container accepted focus",
        ),
    ]
    .map(|(from, to, failure)| {
        assert_eq!(src.matches(from).count(), 1);
        let name = failure.replace(' ', "_");
        let path = tmp.path().join(format!("{name}.swift"));
        fs::write(&path, src.replacen(from, to, 1)).unwrap();
        let bin = tmp.path().join(name);
        compile_swift(&[&path, &focus_path, &harness_path], &[], &bin);
        (bin, failure)
    });

    let Some(sim) = acquire_simulator() else {
        eprintln!("no simulator runtime; verified compilation only");
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("NATIVE_APPEARANCE_SAFE_NODE_PASSED"),
        "NativeAppearance nil-node hitTest failed:\nstatus={:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        res.status
    );
    for (bin, failure) in refusals {
        let refused = run_on_sim(&sim, &bin);
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr).contains(failure));
    }
    let swallowed = run_on_sim(&sim, &covered_bin);
    assert!(!swallowed.status.success());
    assert!(String::from_utf8_lossy(&swallowed.stderr)
        .contains("header cover swallowed the search hit"));
    let missed = run_on_sim(&sim, &search_bin);
    assert!(!missed.status.success());
    assert!(String::from_utf8_lossy(&missed.stderr)
        .contains("header search lost interaction after an edit"));
    let res_t = run_on_sim(&sim, &seeded_t_bin);
    assert!(
        !res_t.status.success(),
        "W1 seeded cssCanTraverse force-unwrap MUST crash/fail"
    );
    let res_r = run_on_sim(&sim, &seeded_r_bin);
    assert!(
        !res_r.status.success(),
        "W1 seeded cssCanReceive force-unwrap MUST crash/fail"
    );
}
