//! Admission and live UIKit (`macabi`) lifecycle verification for opt-in iOS
//! element hatches (`apple/native-views/HatchHost.swift`, `LLP 1075.003.000`).
use std::fs;
use std::path::Path;
use std::process::Command;

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

#[test]
fn ios_admission_checks_hatch_only_module_directory_validity_and_non_standalone_refusal() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"HatchApp","app":{"id":"dev.exact.hatch","name":"HatchApp"},"hatches":{"marker":["ios"]}}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        "component App:\n  view:\n    column hatch=\"marker\":\n      text \"Hi\"\n",
    )
    .unwrap();
    let plan = contract::compile_path(&app.join("app.contract")).unwrap();
    // Absent modules/apple is allowed on standalone and origin (zero-cost P9 no-op).
    assert!(exact_apple_tool::admit_ios_plan(&plan, &app, false).is_ok());
    assert!(exact_apple_tool::admit_ios_plan(&plan, &app, true).is_ok());

    // Valid modules/apple/Hatch.swift passes standalone admission and refuses origin.
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(app.join("modules/apple/Hatch.swift"), "").unwrap();
    assert!(exact_apple_tool::admit_ios_plan(&plan, &app, false).is_ok());
    let origin_err = exact_apple_tool::admit_ios_plan(&plan, &app, true).unwrap_err();
    assert!(
        origin_err
            .iter()
            .any(|e| e.key.as_deref() == Some("host.ios.hatches.standalone")),
        "origin must refuse provided hatches: {origin_err:?}"
    );

    // Origin plans without hatches must preserve existing origin admission bypass even with
    // unrelated native views whose modules/apple directory is absent.
    let origin_no_hatch = temp.path().join("origin-no-hatch");
    fs::create_dir(&origin_no_hatch).unwrap();
    fs::write(
        origin_no_hatch.join("app.json"),
        r#"{"name":"OriginPlain","app":{"id":"dev.exact.originplain","name":"OriginPlain"},"modules":["sample-panel"]}"#,
    )
    .unwrap();
    fs::write(
        origin_no_hatch.join("app.contract"),
        "component App:\n  view:\n    sample-panel\n",
    )
    .unwrap();
    let origin_plan = contract::compile_path(&origin_no_hatch.join("app.contract")).unwrap();
    assert!(
        exact_apple_tool::admit_ios_plan(&origin_plan, &origin_no_hatch, true).is_ok(),
        "origin plan without hatches must not be rejected by hatch admission check"
    );
    assert!(
        exact_apple_tool::admit_ios_plan(&origin_plan, &origin_no_hatch, false).is_err(),
        "standalone plan with missing module must still fail admission"
    );

    // Invalid modules/apple file (e.g. symlink) must fail with discovery error on BOTH modes.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(app.join("app.json"), app.join("modules/apple/Bad.swift"))
            .unwrap();
        for is_origin in [false, true] {
            let err = exact_apple_tool::admit_ios_plan(&plan, &app, is_origin).unwrap_err();
            assert!(
                err.iter()
                    .any(|e| e.key.as_deref() == Some("host.ios.native-views.configuration")),
                "symlink discovery error must be preserved (is_origin={is_origin}): {err:?}"
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn uikit_hatch_lifecycle_reentrancy_transforms_and_teardown_probe() {
    let temp = tempfile::tempdir().unwrap();
    let sdk_out = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .expect("xcrun macosx sdk path");
    assert!(sdk_out.status.success());
    let sdk = String::from_utf8(sdk_out.stdout).unwrap();
    let ios = Path::new(sdk.trim()).join("System/iOSSupport");
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };

    let (hatch_c_header, hatch_swift_header) =
        exact_scene::optional_headers((false, true, true, false, false, false));
    let scene_h = temp.path().join("Scene.h");
    let bridge_h = temp.path().join("Bridge.h");
    let scene_swift = temp.path().join("Scene.swift");
    let access_swift = temp.path().join("SceneAccessibility.swift");
    let links = temp.path().join("Links.swift");
    let harness = repo_root().join("apple/tool/tests/hatches/HatchProbe.swift");
    let tab_trait_harness = repo_root().join("apple/tool/tests/hatches/HatchProbeTabTrait.swift");
    let edge_harness = repo_root().join("apple/tool/tests/hatches/HatchProbeEdgeCases.swift");
    let shim_c = temp.path().join("Shim.c");
    let probe = temp.path().join("HatchProbe");

    fs::write(&scene_h, hatch_c_header).unwrap();
    fs::write(
        &bridge_h,
        "#pragma once\n#include <stdint.h>\n#include <stddef.h>\n#include <stdbool.h>\n#include \"Scene.h\"\n\
         struct ExactIdentifierCursor;\n\
         typedef void (*ExactIdentifierReceive)(void *, uint32_t, uint32_t, const uint8_t *, size_t);\n\
         const uint8_t *exact_snapshot_side_text(const void *raw, uint32_t table, uint64_t key, size_t *count);\n\
         void exact_session_free(void *raw);\n\
         void *exact_session_take(void *session);\n\
         bool exact_session_acknowledge(void *session, const ExactSceneAcknowledgement *ack);\n\
         bool exact_session_refuse(void *session, const ExactSceneAcknowledgement *ack);\n\
         bool exact_session_press(void *session, const ExactSceneTarget *target);\n\
         bool exact_session_run(void *session);\n\
         struct ExactIdentifierCursor *exact_session_identifiers(void *session, struct ExactIdentifierCursor *cursor, void *context, ExactIdentifierReceive receive);\n\
         void exact_identifier_cursor_free(struct ExactIdentifierCursor *cursor);\n",
    )
    .unwrap();
    fs::write(
        &shim_c,
        r#"#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#include "Scene.h"
struct ExactIdentifierCursor;
typedef void (*ExactIdentifierReceive)(void *, uint32_t, uint32_t, const uint8_t *, size_t);
extern const uint8_t *exact_test_side_text(const void *raw, uint32_t table, uint64_t key, size_t *count);
extern void exact_test_session_free(void *raw);
extern void *exact_test_session_take(void *session);
extern bool exact_test_session_acknowledge(void *session, const ExactSceneAcknowledgement *ack);
extern bool exact_test_session_refuse(void *session, const ExactSceneAcknowledgement *ack);
extern bool exact_test_session_press(void *session, const ExactSceneTarget *target);
extern bool exact_test_session_run(void *session);
extern struct ExactIdentifierCursor *exact_test_session_identifiers(void *session, struct ExactIdentifierCursor *cursor, void *context, ExactIdentifierReceive receive);
extern void exact_test_identifier_cursor_free(struct ExactIdentifierCursor *cursor);
const uint8_t *exact_snapshot_side_text(const void *raw, uint32_t table, uint64_t key, size_t *count) {
  return exact_test_side_text(raw, table, key, count);
}
void exact_session_free(void *raw) {
  exact_test_session_free(raw);
}
void *exact_session_take(void *session) {
  return exact_test_session_take(session);
}
bool exact_session_acknowledge(void *session, const ExactSceneAcknowledgement *ack) {
  return exact_test_session_acknowledge(session, ack);
}
bool exact_session_refuse(void *session, const ExactSceneAcknowledgement *ack) {
  return exact_test_session_refuse(session, ack);
}
bool exact_session_press(void *session, const ExactSceneTarget *target) {
  return exact_test_session_press(session, target);
}
bool exact_session_run(void *session) {
  return exact_test_session_run(session);
}
struct ExactIdentifierCursor *exact_session_identifiers(void *session, struct ExactIdentifierCursor *cursor, void *context, ExactIdentifierReceive receive) {
  return exact_test_session_identifiers(session, cursor, context, receive);
}
void exact_identifier_cursor_free(struct ExactIdentifierCursor *cursor) {
  exact_test_identifier_cursor_free(cursor);
}
"#,
    )
    .unwrap();
    fs::write(&scene_swift, hatch_swift_header).unwrap();
    fs::write(&access_swift, exact_scene::ACCESSIBILITY_SWIFT).unwrap();
    let generated_frame_view = exact_apple_tool::build::TRANSFORM_FRAME_VIEW_HOOK;
    let header_search_src =
        fs::read_to_string(repo_root().join("apple/swift/HeaderSearch.swift")).unwrap();
    let gate_anchor = "@MainActor\nfunc applySearchGate(";
    let gate_start = header_search_src
        .find(gate_anchor)
        .expect("applySearchGate in HeaderSearch.swift");
    let gate_end = header_search_src[gate_start..]
        .find("\n}\n")
        .expect("end of applySearchGate in HeaderSearch.swift")
        + gate_start
        + 3;
    let gate_fn = &header_search_src[gate_start..gate_end];
    let restore_anchor = "@MainActor\nfunc restoreSearchEditorAfterHatchEnd(";
    let restore_fn = &header_search_src[header_search_src
        .find(restore_anchor)
        .expect("restoreSearchEditorAfterHatchEnd in HeaderSearch.swift")..];
    let applier_src = fs::read_to_string(repo_root().join("apple/swift/Applier.swift")).unwrap();
    let sched_anchor = "    func scheduleAppearanceRefresh() {\n";
    let sched_start = applier_src
        .find(sched_anchor)
        .expect("scheduleAppearanceRefresh in Applier.swift");
    let sched_end = applier_src[sched_start..]
        .find("\n    }\n")
        .expect("end of scheduleAppearanceRefresh in Applier.swift")
        + sched_start
        + 7;
    let schedule_appearance_fn = &applier_src[sched_start..sched_end];
    let prompt_anchor = "#if ALERTS && FIELD\n  @MainActor func isAdoptedPromptFieldHook(";
    let prompt_start = applier_src
        .find(prompt_anchor)
        .expect("prompt field restore hooks in Applier.swift");
    let prompt_end = applier_src[prompt_start..]
        .find("\n#endif\nprivate func closeMaterialHost")
        .expect("end of prompt field restore hooks in Applier.swift")
        + prompt_start
        + 8;
    let prompt_hooks_fn = &applier_src[prompt_start..prompt_end];
    let write_links = |path: &Path, sched_fn: &str, search_restore_fn: &str, prompt_fn: &str| {
        fs::write(
            path,
            format!(
                "import UIKit\n\
                 extension SessionView {{\n\
                 {generated_frame_view}\n\
                 {sched_fn}\n\
                 }}\n\
                 {}\
                 @MainActor func disposeNativeViews(_ view: SessionView) {{ view.disposeMockNativeContainers(); AppModuleHost.detach(from: view) }}\n\
                 @MainActor func completeModuleCommands(_ view: SessionView, _ ok: Bool) {{ view.onCompleteCommands?(ok) }}\n\
                 @MainActor func observeLaunchCommit(_ view: SessionView, _ revision: UInt64) {{}}\n\
                 @MainActor func settleBarSelection(_ view: SessionView, _ accepted: Bool) {{}}\n\
                 @MainActor func syncNativeAccessoryMaskHook(_: SessionView, _: UIView, _: Bool) -> Bool {{ false }}\n\
                 @MainActor func updateTabBarTestIdentifierHook(_ view: SessionView, _ id: UInt32, _ identifier: String?) {{ view.updateTabBarTestIdentifier(id, identifier) }}\n\
                 @MainActor func paragraphOwner(_: SessionView, _: UInt32) -> Bool {{ false }}\n\
                 func labelInk(_: ExactSceneTextColour?) -> UIColor {{ .label }}\n\
                 {gate_fn}\n\
                 {search_restore_fn}\n\
                 {prompt_fn}\n",
                exact_apple_tool::build::native_views::HATCH_HOOKS
            ),
        )
        .unwrap();
    };
    write_links(&links, schedule_appearance_fn, restore_fn, prompt_hooks_fn);

    let shim_o = temp.path().join("Shim.o");
    let cc = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "clang",
            "-target",
            &format!("{arch}-apple-ios17.0-macabi"),
            "-I",
        ])
        .arg(temp.path())
        .arg("-c")
        .arg(&shim_c)
        .arg("-o")
        .arg(&shim_o)
        .output()
        .expect("compile shim");
    assert!(
        cc.status.success(),
        "shim compile failed:\n{}",
        String::from_utf8_lossy(&cc.stderr)
    );

    let real_test_ids = repo_root().join("apple/swift/TestIdentifiers.swift");
    let real_applier_take = repo_root().join("apple/swift/ApplierTake.swift");
    let compile_probe = |providers_swift: &Path,
                         hatch_host_swift: &Path,
                         test_ids_swift: &Path,
                         applier_take_swift: &Path,
                         links_swift: &Path,
                         out_bin: &Path| {
        Command::new("xcrun")
            .args([
                "--sdk",
                "macosx",
                "swiftc",
                "-parse-as-library",
                "-swift-version",
                "5",
                "-D",
                "APPEARANCE",
                "-D",
                "ALERTS",
                "-D",
                "FIELD",
                "-D",
                "ACCESSIBILITY",
                "-D",
                "TEST_IDENTIFIERS",
                "-target",
                &format!("{arch}-apple-ios17.0-macabi"),
                "-I",
            ])
            .arg(temp.path())
            .arg("-Fsystem")
            .arg(ios.join("System/Library/Frameworks"))
            .arg("-L")
            .arg(ios.join("usr/lib"))
            .arg("-import-objc-header")
            .arg(&bridge_h)
            .arg(&scene_swift)
            .arg(&access_swift)
            .arg(repo_root().join("modules/apple-runtime/ExactAppModules.swift"))
            .arg(providers_swift)
            .arg(repo_root().join("apple/native-views/ExactHatchProvider.swift"))
            .arg(hatch_host_swift)
            .arg(test_ids_swift)
            .arg(applier_take_swift)
            .arg(repo_root().join("apple/swift/RowRecycle.swift"))
            .arg(repo_root().join("apple/tabs/TabBarHost.swift"))
            .arg(links_swift)
            .arg(&harness)
            .arg(&tab_trait_harness)
            .arg(&edge_harness)
            .arg(&shim_o)
            .arg("-o")
            .arg(out_bin)
            .output()
            .expect("compile hatch probe")
    };

    let real_providers = repo_root().join("apple/native-views/NativeProviders.swift");
    let real_hatch_host = repo_root().join("apple/native-views/HatchHost.swift");
    let build = compile_probe(
        &real_providers,
        &real_hatch_host,
        &real_test_ids,
        &real_applier_take,
        &links,
        &probe,
    );
    assert!(
        build.status.success(),
        "hatch probe compile failed:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&probe).output().expect("run hatch probe");
    assert!(
        run.status.success(),
        "hatch probe failed:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );

    // Seeded failure checks: omitting the shared abandoned-context close() in NativeProviders.swift
    // must fail BOTH the direct-detach and reentrant-loser initializer scenarios independently.
    let providers_src = fs::read_to_string(&real_providers).unwrap();
    let abandoned_needle =
        "    if closed || modules[id] != nil {\n      instance.context.close()\n      instance.destroy()\n      return closed ? nil : modules[id]\n    }";
    assert!(
        providers_src.contains(abandoned_needle),
        "missing seeded anchor in NativeProviders.swift"
    );
    let seeded_providers = temp.path().join("SeededProviders.swift");
    fs::write(
        &seeded_providers,
        providers_src.replacen(
            abandoned_needle,
            &abandoned_needle.replace("      instance.context.close()\n", ""),
            1,
        ),
    )
    .unwrap();
    let seeded_probe = temp.path().join("hatch_probe_seeded");
    let sb = compile_probe(
        &seeded_providers,
        &real_hatch_host,
        &real_test_ids,
        &real_applier_take,
        &links,
        &seeded_probe,
    );
    assert!(
        sb.status.success(),
        "seeded hatch probe compile failed:\n{}",
        String::from_utf8_lossy(&sb.stderr)
    );
    for (flag, expected_err) in [
        (
            "--only-abandoned=direct",
            "direct-detach abandoned context.close()",
        ),
        (
            "--only-abandoned=reentrant",
            "reentrant-loser abandoned context.close()",
        ),
    ] {
        let sr = Command::new(&seeded_probe)
            .arg(flag)
            .output()
            .expect("run seeded hatch probe");
        assert!(
            !sr.status.success() && String::from_utf8_lossy(&sr.stderr).contains(expected_err),
            "seeded omission ({flag}) must fail with `{expected_err}`, got status={:?} stderr={}",
            sr.status,
            String::from_utf8_lossy(&sr.stderr)
        );
    }

    // Seeded check: disassociating AppModuleHost before close() must fail teardown-reentry check.
    let detach_needle = "    guard let host = attached(to: owner), !host.closed else { return }\n    host.close()\n    if attached(to: owner) === host {\n      objc_setAssociatedObject(owner, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)\n    }";
    assert!(
        providers_src.contains(detach_needle),
        "missing detach barrier anchor in NativeProviders.swift"
    );
    let seeded_detach = temp.path().join("SeededDetachProviders.swift");
    fs::write(
        &seeded_detach,
        providers_src.replacen(
            detach_needle,
            "    guard let host = attached(to: owner) else { return }\n    objc_setAssociatedObject(owner, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)\n    host.close()",
            1,
        ),
    )
    .unwrap();
    let seeded_detach_bin = temp.path().join("hatch_probe_seeded_detach");
    assert!(compile_probe(
        &seeded_detach,
        &real_hatch_host,
        &real_test_ids,
        &real_applier_take,
        &links,
        &seeded_detach_bin
    )
    .status
    .success());
    let sdr = Command::new(&seeded_detach_bin).output().unwrap();
    assert!(
        !sdr.status.success()
            && String::from_utf8_lossy(&sdr.stderr)
                .contains("teardown reentry must block second module cache"),
        "seeded pre-close disassociation must fail teardown-reentry check: {:?}",
        String::from_utf8_lossy(&sdr.stderr)
    );

    // Seeded check: projecting inside TestIdentifiers FFI callback must fail cursor-UAF guard.
    let test_ids_src = fs::read_to_string(&real_test_ids).unwrap();
    let ffi_append_needle = "    if pending.last != id { pending.append(id) }\n";
    assert!(
        test_ids_src.contains(ffi_append_needle),
        "missing pending append anchor in TestIdentifiers.swift"
    );
    let seeded_ids = temp.path().join("SeededTestIdentifiers.swift");
    fs::write(
        &seeded_ids,
        test_ids_src.replacen(ffi_append_needle, "    updateTestIdentifier(id)\n", 1),
    )
    .unwrap();
    let seeded_ids_bin = temp.path().join("hatch_probe_seeded_ids");
    let sidb = compile_probe(
        &real_providers,
        &real_hatch_host,
        &seeded_ids,
        &real_applier_take,
        &links,
        &seeded_ids_bin,
    );
    assert!(
        sidb.status.success(),
        "seeded TestIdentifiers compile failed:\n{}",
        String::from_utf8_lossy(&sidb.stderr)
    );
    let sidr = Command::new(&seeded_ids_bin).output().unwrap();
    assert!(
        !sidr.status.success()
            && String::from_utf8_lossy(&sidr.stderr)
                .contains("cursor freed while exact_session_identifiers is active"),
        "seeded immediate projection in FFI callback must fail cursor-UAF check: {:?}",
        String::from_utf8_lossy(&sidr.stderr)
    );

    // Seeded failure checks for each ApplierTake.swift session-alive guard.
    let take_src = fs::read_to_string(&real_applier_take).unwrap();
    for (tag, needle, replacement, expected_err) in [
        (
            "take_empty_cmd_guard",
            "      completeModuleCommands(self, error.isEmpty)\n      guard hatchSessionAlive(self, session) else { return }\n",
            "      completeModuleCommands(self, error.isEmpty)\n",
            "empty take disposal in completeModuleCommands must skip syncTestIdentifiers",
        ),
        (
            "take_empty_id_guard",
            "        syncTestIdentifiers(session)\n        guard hatchSessionAlive(self, session) else { return }\n",
            "        syncTestIdentifiers(session)\n",
            "empty take disposal in syncTestIdentifiers must skip drainWorldCommands",
        ),
        (
            "take_rev_id_guard",
            "    syncTestIdentifiers(session)\n    guard hatchSessionAlive(self, session) else { return }\n",
            "    syncTestIdentifiers(session)\n",
            "revision take must not synchronously register acknowledgement observer",
        ),
    ] {
        assert!(
            take_src.contains(needle),
            "missing seeded anchor `{tag}` in ApplierTake.swift"
        );
        let seeded_take = temp.path().join(format!("SeededApplierTake_{tag}.swift"));
        fs::write(&seeded_take, take_src.replacen(needle, replacement, 1)).unwrap();
        let seeded_bin = temp.path().join(format!("hatch_probe_seeded_{tag}"));
        let stb = compile_probe(
            &real_providers,
            &real_hatch_host,
            &real_test_ids,
            &seeded_take,
            &links,
            &seeded_bin,
        );
        assert!(
            stb.status.success(),
            "seeded `{tag}` compile failed:\n{}",
            String::from_utf8_lossy(&stb.stderr)
        );
        let strun = Command::new(&seeded_bin).output().unwrap();
        assert!(
            !strun.status.success()
                && String::from_utf8_lossy(&strun.stderr).contains(expected_err),
            "seeded `{tag}` must fail with `{expected_err}`, got status={:?} stderr={}",
            strun.status,
            String::from_utf8_lossy(&strun.stderr)
        );
    }

    // Seeded failure checks for scoped (Applier.swift) and prompt accessibility regressions.
    let sched_needle = "      scheduleHatchAppearanceRefresh(self)\n";
    assert!(
        schedule_appearance_fn.contains(sched_needle),
        "missing seeded anchor in Applier.swift scheduleAppearanceRefresh()"
    );
    let seeded_links = temp.path().join("SeededLinks.swift");
    write_links(
        &seeded_links,
        &schedule_appearance_fn.replacen(sched_needle, "", 1),
        restore_fn,
        prompt_hooks_fn,
    );
    let seeded_route_probe = temp.path().join("hatch_probe_seeded_route");
    assert!(compile_probe(
        &real_providers,
        &real_hatch_host,
        &real_test_ids,
        &real_applier_take,
        &seeded_links,
        &seeded_route_probe,
    )
    .status
    .success());
    let srr = Command::new(&seeded_route_probe).output().unwrap();
    assert!(
        !srr.status.success()
            && String::from_utf8_lossy(&srr.stderr)
                .contains("released route override updates provider once"),
        "seeded omission of scheduleHatchAppearanceRefresh must fail route check: {}",
        String::from_utf8_lossy(&srr.stderr)
    );

    let search_access_needle =
        "  #if ACCESSIBILITY\n    if host.accessPathHidden(id, in: scene, covered: nil) {\n      editor.accessibilityElementsHidden = true\n    }\n  #endif\n";
    assert!(
        restore_fn.contains(search_access_needle),
        "missing seeded search accessibility anchor in HeaderSearch.swift"
    );
    let seeded_search_links = temp.path().join("SeededSearchLinks.swift");
    write_links(
        &seeded_search_links,
        schedule_appearance_fn,
        &restore_fn.replacen(search_access_needle, "", 1),
        prompt_hooks_fn,
    );
    let seeded_search_bin = temp.path().join("hatch_probe_seeded_search_access");
    assert!(compile_probe(
        &real_providers,
        &real_hatch_host,
        &real_test_ids,
        &real_applier_take,
        &seeded_search_links,
        &seeded_search_bin,
    )
    .status
    .success());
    let ssr = Command::new(&seeded_search_bin).output().unwrap();
    assert!(
        !ssr.status.success()
            && String::from_utf8_lossy(&ssr.stderr)
                .contains("retained search editor must preserve authored accessibility hiding"),
        "seeded omission of search editor authored hiding must fail hidden-search check: {}",
        String::from_utf8_lossy(&ssr.stderr)
    );

    let prompt_access_needle =
        "      field.accessibilityElementsHidden =\n        inert || host.accessPathHidden(id, in: scene, covered: nil)\n";
    assert!(
        prompt_hooks_fn.contains(prompt_access_needle),
        "missing seeded prompt accessibility anchor in Applier.swift"
    );
    let seeded_prompt_links = temp.path().join("SeededPromptLinks.swift");
    write_links(
        &seeded_prompt_links,
        schedule_appearance_fn,
        restore_fn,
        &prompt_hooks_fn.replacen(
            prompt_access_needle,
            "      field.accessibilityElementsHidden = inert\n",
            1,
        ),
    );
    let seeded_prompt_bin = temp.path().join("hatch_probe_seeded_prompt_access");
    assert!(compile_probe(
        &real_providers,
        &real_hatch_host,
        &real_test_ids,
        &real_applier_take,
        &seeded_prompt_links,
        &seeded_prompt_bin,
    )
    .status
    .success());
    let spr = Command::new(&seeded_prompt_bin).output().unwrap();
    assert!(
        !spr.status.success()
            && String::from_utf8_lossy(&spr.stderr).contains(
                "adopted alert prompt accessibility visibility must match authored state"
            ),
        "seeded inert-only prompt visibility must fail hidden-prompt check: {}",
        String::from_utf8_lossy(&spr.stderr)
    );

    let host_src = fs::read_to_string(&real_hatch_host).unwrap();
    for (tag, needle, replacement, expected_err) in [
        (
            "unscoped",
            "      HatchHost.of(host).armAppearance()\n",
            "",
            "released unscoped route override updates provider once",
        ),
        (
            "prompt_loss",
            "    if isAdoptedPromptFieldHook(owner, id, view) { return false }\n",
            "",
            "adopted alert prompt field must be excluded from hatch-loss",
        ),
        (
            "frame_differs",
            "    return s.settledRect.map { $0 != rect } ?? false\n",
            "    return s.live.map { ($0.lastFrame ?? .zero) != rect } ?? false\n",
            "unchanged tab layout after A->B switch must stay silent",
        ),
        (
            "first_bind_baseline",
            "        if s.settledRect == nil && s.notice == nil && s.view.superview != nil {\n          let size = s.view.bounds.size\n          s.settledRect = CGRect(\n            x: s.view.center.x - size.width / 2, y: s.view.center.y - size.height / 2,\n            width: size.width, height: size.height\n          )\n        }\n",
            "",
            "first resize on face-bound pruned accessory must deliver frame from zero",
        ),
        (
            "abandon_nil",
            "      guard alive() else { return }\n      guard let provider else {\n        (s.goal, s.notice) = (.none, nil)\n        finishUnbound()\n        return\n      }\n",
            "      guard let provider else {\n        (s.goal, s.notice) = (.none, nil)\n        finishUnbound()\n        return\n      }\n      guard alive() else { return }\n",
            "abandoned init returning nil must not clear winning successor",
        ),
        (
            "blocked_retry",
            "        if s.retry?.source === b.token { s.retry = saved.retry }\n",
            "",
            "throwing nested scope must restore parent blocked retry",
        ),
        (
            "saved_blocked_forward",
            "    for saved in b.savedBlocked.reversed() {\n",
            "    for saved in b.savedBlocked {\n",
            "committed grandchild retry 260 must survive middle throw",
        ),
        (
            "hatch_face_idempotent",
            "      if !b.forcedFaces.contains(id), let live = s.live, liveKey(live) == next.key, s.goal == next {\n        continue\n      }\n",
            "",
            "identical hatchFace must not re-run updateHatch",
        ),
        (
            "hatch_face_invalidate",
            "      if !b.forcedFaces.contains(id), let live = s.live, liveKey(live) == next.key, s.goal == next {\n",
            "      if let live = s.live, liveKey(live) == next.key, s.goal == next {\n",
            "invalidateHatchFace must re-run updateHatch",
        ),
    ] {
        assert!(
            host_src.contains(needle),
            "missing seeded anchor `{tag}` in HatchHost.swift"
        );
        let seeded_host = temp.path().join(format!("SeededHatchHost_{tag}.swift"));
        fs::write(&seeded_host, host_src.replacen(needle, replacement, 1)).unwrap();
        let seeded_bin = temp.path().join(format!("hatch_probe_seeded_{tag}"));
        let sb = compile_probe(
            &real_providers,
            &seeded_host,
            &real_test_ids,
            &real_applier_take,
            &links,
            &seeded_bin,
        );
        assert!(
            sb.status.success(),
            "seeded `{tag}` compile failed:\n{}",
            String::from_utf8_lossy(&sb.stderr)
        );
        let sr = Command::new(&seeded_bin).output().unwrap();
        assert!(
            !sr.status.success() && String::from_utf8_lossy(&sr.stderr).contains(expected_err),
            "seeded `{tag}` must fail with `{expected_err}`, got status={:?} stderr={}",
            sr.status,
            String::from_utf8_lossy(&sr.stderr)
        );
    }
}
