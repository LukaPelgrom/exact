#![cfg(target_os = "macos")]

//! Run the UIKit field and textarea sources on the pinned simulator (LLP 1245.000 S2).
//! Only temporary copies of those sources carry the failing mutations.

use exact_apple_tool::{
    build::{
        scene_headers, text_input_hints, HEADER_SELECTION, TEXT_INPUT_ALIGNMENT,
        TEXT_INPUT_DIRECTION,
    },
    run_swift_in, sdk_tool,
    simulator::simctl_output,
    strings,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const WITNESS: &str = "textarea-collapses-bidi-selection";

#[path = "support/automation.rs"]
mod automation;

#[test]
fn failed_startup_and_assertions_keep_the_cleanup_error_and_retry_deletion() {
    automation::check_cleanup(
        textarea_shared_protocol_ime_readonly_and_w1_seeds_on_simulator_1245_s2,
    );
}

// Build one additional copy for all writer mutations. Every launch chooses one
// mutation, and the same copy with no mutation must pass the same checks as the clean build.
fn seeded_sources(
    dir: &Path,
    sources: &[PathBuf],
) -> (Vec<PathBuf>, BTreeMap<&'static str, String>) {
    let copies = dir.join("mutations");
    fs::create_dir(&copies).unwrap();
    let mut inputs = sources.to_vec();
    let mut cases = BTreeMap::new();
    let mut condition = |name: &'static str, expected: &str| {
        assert!(cases.insert(name, expected.to_owned()).is_none());
        format!("(CommandLine.arguments.last == \"{name}\")")
    };
    let mut change = |file: &str, anchor: &str, replacement: &str, active: String| {
        let path = inputs.iter_mut().find(|path| path.ends_with(file)).unwrap();
        let text = fs::read_to_string(&*path).unwrap();
        assert_eq!(
            text.matches(anchor).count(),
            1,
            "ambiguous or missing {anchor}"
        );
        assert!(replacement.contains("$active"));
        let changed = text.replace(anchor, &replacement.replace("$active", &active));
        *path = copies.join(file);
        fs::write(&*path, changed).unwrap();
    };
    let mut seed =
        |name: &'static str, file: &str, anchor: &str, replacement: &str, expected: &str| {
            change(file, anchor, replacement, condition(name, expected));
        };
    seed(
        "missing-completion",
        "CompositionEnd.swift",
        "guard let mark = previous,",
        "guard !$active, let mark = previous,",
        "expected one mixed textarea completion",
    );
    seed(
        "missing-mark",
        "Field.swift",
        "if marked && sendMarkedInput",
        "if !$active && marked && sendMarkedInput",
        "expected one mixed textarea edit before echo",
    );
    seed(
        "missing-range",
        "FieldCommands.swift",
        "case 73: selectRange",
        "case 73: if $active { break }; selectRange",
        "UTF16 selection",
    );
    seed(
        "stale-range",
        "FieldRangeUIKit.swift",
        "guard snapshot?.header.revision == (",
        "guard $active || snapshot?.header.revision == (",
        "selection followed focus into a newer scene",
    );
    seed(
        "skip-acknowledgement",
        "FieldCommands.swift",
        "if var ack {",
        "if var ack, !$active {",
        "missing acknowledged selection command",
    );
    seed(
        "skip-direct",
        "FieldCommands.swift",
        "return takeFieldCommands(owner, buffer, receive)",
        "return $active ? 0 : takeFieldCommands(owner, buffer, receive)",
        "missing direct selection command",
    );
    seed(
        "select-replacement",
        "ReplaceText.swift",
        "if let next = field.textInputRange(edit.selection) { field.selectedTextRange = next }",
        "if $active && field is UITextView {
            field.selectedTextRange = field.textInputRange(NSRange(location: edit.target.location, length: text.utf16.count))
        } else if let next = field.textInputRange(edit.selection) { field.selectedTextRange = next }",
        "replace a UTF-16 range and move to its end",
    );
    seed(
        "forget-undo",
        "ReplaceText.swift",
        "field.replace(target, withText: text)",
        "field.replace(target, withText: text)
        if $active { field.undoManager?.removeAllActions() }",
        "undo the multiline replacement in one step",
    );
    seed(
        "retired",
        "SelectEditorText.swift",
        "views[id] === editor,",
        "($active || views[id] === editor),",
        "selection reached a field retired during focus",
    );
    seed(
        "header-double-commit",
        "SearchEvents.swift",
        "host.textInputDidChangeSelection(field)",
        "if $active { host.textFieldDidChangeSelection(field) } else { host.textInputDidChangeSelection(field) }",
        "header must report the committed caret once",
    );
    seed(
        "early-header-selection",
        "TextAreaSelection.swift",
        "host.textInputDidChangeSelection(field)",
        "if !$active { host.textInputDidChangeSelection(field) }",
        "header must report only the deferred replacement",
    );
    seed(
        "selection-after-blur",
        "TextAreaSelection.swift",
        "host.views[id] === input, input.isFirstResponder,",
        "host.views[id] === input, ($active || input.isFirstResponder),",
        "textarea published a selection after blur",
    );
    seed(
        "unobserved-field",
        "Links.swift",
        "r.editor_events & 1 == 0 ?",
        "r.editor_events & 1 == 0 && !$active ?",
        "plain observed a selection without a listener",
    );
    seed(
        "silent-assignment",
        "Field.swift",
        "if let observer, before != input.textInputSelection",
        "if !$active, let observer, before != input.textInputSelection",
        "plain must report the replacement caret once with edits=false",
    );
    seed(
        "field-selection-commit",
        "TextAreaSelection.swift",
        "let id = UInt32(clamping: input.tag)",
        "if $active && input is UITextField && !input.textInputIsSecure { return }\n    let id = UInt32(clamping: input.tag)",
        "missing single-line selection after composition",
    );
    seed(
        "field-selection-units",
        "Field.swift",
        "length: offset(from: range.start, to: range.end)",
        "length: $active && self is UITextField ? (text(in: range)?.count ?? 0) : offset(from: range.start, to: range.end)",
        "wrong UTF-16 selection at 1..<3 in a right-to-left field",
    );
    seed(
        "secure-selection",
        "TextAreaSelection.swift",
        "input.textInputIsSecure ?",
        "input.textInputIsSecure && !$active ?",
        "secure selection exposed text or lost its range",
    );
    seed(
        "missed-selection",
        "Field.swift",
        "revealInputCaret(field)",
        "if !$active { revealInputCaret(field) }",
        "selection waited for a keystroke",
    );
    seed(
        "direction",
        "Typography.swift",
        "return raw - 1 == SceneKernelDirection.rtl.rawValue",
        "return !$active && raw - 1 == SceneKernelDirection.rtl.rawValue",
        "textarea lost its RTL direction",
    );
    seed(
        "field-direction",
        "Links.swift",
        "switch writingDirection(id) {",
        "switch $active && input is UITextField ? NSWritingDirection.leftToRight : writingDirection(id) {",
        "field lost its RTL direction",
    );
    seed(
        "traits",
        "TextArea.swift",
        "area.sceneTraits = traits",
        "if $active { area.accessibilityTraits = traits } else { area.sceneTraits = traits }",
        "scene replaced native editor traits",
    );
    seed(
        "readonly",
        "TextArea.swift",
        "let canEdit = enabled && editable && !readonly",
        "let canEdit = enabled && editable && ($active || !readonly)",
        "readonly textarea must set UITextView.isEditable = false",
    );
    seed(
        "no-dismissal",
        "TextArea.swift",
        "syncTextAreaDismissal(self, reset: false)",
        "if !$active { syncTextAreaDismissal(self, reset: false) }",
        "short textarea must accept a dismissal drag",
    );
    seed(
        "sticky-dismissal",
        "TextAreaDismissal.swift",
        "applyKeyboardDismissal(area, row)",
        "if !$active || row != nil { applyKeyboardDismissal(area, row) }",
        "removing dismissal must restore a fitting composer",
    );
    seed(
        "restyled",
        "GrowingTextArea.swift",
        "guard markedTextRange == nil else { return }",
        "guard $active || markedTextRange == nil else { return }",
        "restyled marked textarea text",
    );
    seed(
        "missed-style",
        "GrowingTextArea.swift",
        "if line != next {",
        "if line != next, !$active || next == nil {",
        "the next style pass missed the new line height",
    );
    seed(
        "captured",
        "Material.swift",
        "hostView.insertSubview(ev, at: 0)",
        "let children = hostView.subviews
         hostView.insertSubview(ev, at: 0)
         if $active { for child in children { ev.contentView.addSubview(child) } }",
        "material captured editor content",
    );
    seed(
        "drifting",
        "Material.swift",
        "effect.frame = editor.bounds",
        "if !$active { effect.frame = editor.bounds }",
        "the material scrolled with the editor",
    );
    let caret = condition(
        "overwrite-caret",
        "scene assignment overwrote the textarea mark at the caret",
    );
    // A shared guard can fail for just one editor. Select its concrete UIKit type
    // so a textarea failure cannot stand in for exercising the single-line writer.
    let mut editor = |file: &str,
                      view: &str,
                      anchor: &str,
                      replacement: &str,
                      area: (&'static str, &str),
                      field: (&'static str, &str)| {
        let multiline = condition(area.0, area.1);
        let single = condition(field.0, field.1);
        let active = format!(
            "(({multiline} && {view} is UITextView) || ({single} && {view} is UITextField))"
        );
        change(file, anchor, replacement, active);
    };
    editor(
        "Links.swift",
        "self.views[id]",
        "textAlignment($0.alignment - 1)",
        "($active ? .left : textAlignment($0.alignment - 1))",
        ("alignment", "textarea lost its right alignment"),
        ("field-alignment", "field lost its right alignment"),
    );
    editor(
        "Links.swift",
        "input",
        "field_returnkey(r.returnkey)",
        "($active ? .default : field_returnkey(r.returnkey))",
        ("hints", "textarea missed the Done return key"),
        ("field-hints", "field missed the Done return key"),
    );
    editor(
        "Links.swift",
        "input",
        "case .rightToLeft: input.semanticContentAttribute = .forceRightToLeft",
        "case .rightToLeft: input.semanticContentAttribute = $active && input.markedTextRange != nil ? .forceLeftToRight : .forceRightToLeft",
        ("marked-direction", "textarea lost its RTL direction after echo"),
        ("field-marked-direction", "field lost its RTL direction after echo"),
    );
    editor(
        "Field.swift",
        "input",
        "let marked = input.markedTextRange != nil\n    let postponed =",
        &format!(
            "let marked = !$active && !({caret} && input is UITextView && input.selectedTextRange?.isEmpty == true)
              && input.markedTextRange != nil
            let postponed ="
        ),
        ("overwrite", "scene assignment overwrote the textarea mark"),
        (
            "field-overwrite",
            "scene assignment overwrote the single-line mark",
        ),
    );
    editor(
        "Field.swift",
        "input",
        "if postponed {",
        "if postponed {
          if $active { input.unmarkText() }",
        ("unmark", "scene assignment ended textarea composition"),
        (
            "field-unmark",
            "scene assignment ended single-line composition",
        ),
    );
    let postpone =
        "composingFields[id, default: FieldComposition()].atAssignment = readTextInput(id, input)";
    editor(
        "Field.swift",
        "input",
        postpone,
        &format!(
            "{postpone}
            if $active, let start = input.selectedTextRange?.start {{
              input.selectedTextRange = input.textRange(from: start, to: start)
            }}"
        ),
        ("move", "scene assignment moved the textarea selection"),
        (
            "field-move",
            "scene assignment moved the single-line selection",
        ),
    );
    let assignment =
        "let postponed = marked && composingFields[id]?.candidate?.utf8.elementsEqual(value.utf8) != true";
    editor(
        "Field.swift",
        "input",
        assignment,
        &format!(
            "{assignment}
            if $active, !postponed, let start = input.selectedTextRange?.start {{
              input.selectedTextRange = input.textRange(from: start, to: start)
            }}"
        ),
        (
            WITNESS,
            "A😀אבגZ after echo expected UTF-16 selection {4, 1}, got {4, 0}",
        ),
        (
            "field-selection",
            "single-line selection changed after echo",
        ),
    );
    editor(
        "Field.swift",
        "input",
        "guard !live.utf8.elementsEqual(value.utf8) else { return }",
        "let rewrite = $active && live.utf8.elementsEqual(value.utf8)
        guard rewrite || !live.utf8.elementsEqual(value.utf8) else { return }
        let source: FieldUpdate = rewrite ? .composition : source",
        ("rewrite", "rewrote the mixed textarea value on commit"),
        (
            "field-rewrite",
            "rewrote the mixed single-line value on commit",
        ),
    );
    editor(
        "Field.swift",
        "input",
        "!live.utf8.elementsEqual(value.utf8)",
        "($active ? live != value : !live.utf8.elementsEqual(value.utf8))",
        (
            "kana",
            "normalizing kana must select X at 1..<2 in editor 2",
        ),
        (
            "field-kana",
            "normalizing kana must select X at 1..<2 in editor 1",
        ),
    );
    editor(
        "Field.swift",
        "input",
        "if repeated { return }",
        "if repeated && !$active { return }",
        ("duplicate", "commit repeated the mixed textarea edit"),
        (
            "field-duplicate",
            "commit repeated the mixed single-line edit",
        ),
    );
    // Canonically equivalent strings can carry different bytes from a newer edit.
    editor(
        "Field.swift",
        "input",
        "known?.utf8.elementsEqual(live.utf8) == false",
        "($active ? known != nil && known != live : known?.utf8.elementsEqual(live.utf8) == false)",
        ("spelling", "a newer spelling was overwritten in editor 2"),
        (
            "field-spelling",
            "a newer spelling was overwritten in editor 1",
        ),
    );
    editor(
        "Field.swift",
        "input",
        "if !equivalent, fieldCompletion(input, .cancel)",
        "if $active || !equivalent, fieldCompletion(input, .cancel)",
        (
            "kana-blur",
            "textarea lost events on blur during normalization",
        ),
        (
            "kana-return",
            "field lost events on enter during normalization",
        ),
    );
    editor(
        "Field.swift",
        "input",
        "dirtyFields[id]?.source = .assignment",
        "dirtyFields[id]?.source = .assignment
        if $active { dirtyFields[id]?.text = nil }",
        (
            "kana-overlap",
            "textarea lost the newer spelling or its caret",
        ),
        (
            "field-kana-overlap",
            "field lost the newer spelling or its caret",
        ),
    );
    let commit = "writeTextInput(id, field, value, from: edit.text, source: edit.source)";
    editor(
        "Field.swift",
        "field",
        commit,
        &format!(
            "let live = field.textInputText
            {commit}
            if $active && live == value {{
              let start = field.beginningOfDocument
              field.selectedTextRange = field.textRange(from: start, to: start)
            }}"
        ),
        ("caret", "textarea commit expected caret {4, 0}, got {0, 0}"),
        (
            "field-caret",
            "single-line commit expected caret {4, 0}, got {0, 0}",
        ),
    );
    (inputs, cases)
}

// Include the header's editor binding and composition observer without the navigation stack.
fn search_events(dir: &Path) -> PathBuf {
    let header = include_str!("../../swift/HeaderSearch.swift");
    let section = |from: &str, to: &str| {
        let text = &header[header.find(from).unwrap()..];
        &text[..text.find(to).unwrap()]
    };
    let source = [
        section("import ObjectiveC", "  func searchBarShouldBeginEditing"),
        section(
            "  func searchBarTextDidEndEditing",
            "  func searchBarCancelButtonClicked",
        ),
        "}\n",
        section(
            "@MainActor\nfunc searchFieldOwner",
            "// Moving the navigation controller",
        ),
        HEADER_SELECTION,
        include_str!("s2_textarea/InputSelection.swift"),
    ]
    .concat();
    let file = dir.join("SearchEvents.swift");
    fs::write(&file, source).unwrap();
    file
}

fn material_source(dir: &Path) -> PathBuf {
    let glass = include_str!("../../glass/GlassHost.swift");
    let section = |from: &str, to: &str| {
        assert_eq!(glass.matches(from).count(), 1);
        assert_eq!(glass.matches(to).count(), 1);
        &glass[glass.find(from).unwrap()..glass.find(to).unwrap()]
    };
    let effect = section("private final class GlassEffectView", "/// Opt-in UIKit");
    let install = section("let ev = GlassEffectView(effect: nil)", "effect = ev");
    let material = dir.join("Material.swift");
    let source = format!(
        r#"import UIKit
private typealias GlassPress = UIGestureRecognizer
{effect}
@MainActor func installMaterial(_ hostView: UIView) -> UIVisualEffectView {{
    let isGroup = false
    let id: UInt32 = 8
    {install}
    return ev
}}"#
    );
    fs::write(&material, source).unwrap();
    material
}

#[test]
#[ignore = "runs on a reserved iOS simulator in the textarea defect unit"]
fn textarea_shared_protocol_ime_readonly_and_w1_seeds_on_simulator_1245_s2() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let swift = manifest.join("../swift");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let harness = manifest.join("tests/s2_textarea/Harness.swift");
    let (header, scene) = scene_headers(false, false, true, true, false, false);
    let bridge = dir.join("Scene.h");
    fs::write(&bridge, header).unwrap();
    fs::write(dir.join("Scene.swift"), scene).unwrap();
    let applier = include_str!("../../swift/Applier.swift");
    let start = applier
        .find("@MainActor func applyKeyboardDismissal")
        .unwrap();
    let (dismissal, _) = applier[start..]
        .split_once("#if SCROLL && VIEWPORT")
        .unwrap();
    let links = dir.join("Links.swift");
    let methods = [
        text_input_hints(true).as_str(),
        TEXT_INPUT_ALIGNMENT,
        TEXT_INPUT_DIRECTION,
    ]
    .concat();
    fs::write(
        &links,
        format!("import UIKit\n{dismissal}\nextension SessionView {{\n{methods}}}\n"),
    )
    .unwrap();
    let sdk = sdk_tool(
        "xcrun",
        &strings(&["--sdk", "iphonesimulator", "--show-sdk-path"]),
    )
    .unwrap();
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    let target = format!("{arch}-apple-ios16.0-simulator");
    let compile = |name: &str, canvas: bool, sources: &[PathBuf]| {
        let bin = dir.join(name);
        let mut args = strings(&[
            "swiftc",
            "-parse-as-library",
            "-whole-module-optimization",
            "-sdk",
            &sdk,
            "-target",
            &target,
            "-swift-version",
            "5",
            "-D",
            "FIELD",
            "-D",
            "NATIVE_HINTS",
            "-import-objc-header",
            bridge.to_str().unwrap(),
            "-D",
            "FIELD_POLICY",
            "-D",
            "FIELD_INPUT",
            "-D",
            "FIELD_CHANGE",
            "-D",
            "CAPTURED_SHOWN",
            "-D",
            "TEXT_STYLES",
            "-D",
            "TYPOGRAPHY",
        ]);
        if canvas {
            args.extend(strings(&["-D", "CANVAS_FIELD_EVENTS", "-D", "SCROLL"]));
        }
        args.extend(sources.iter().map(|path| path.display().to_string()));
        args.extend([
            harness.display().to_string(),
            "-o".to_owned(),
            bin.display().to_string(),
        ]);
        run_swift_in(dir, &args, dir).unwrap();
        bin
    };
    let mut sources = [
        "Field.swift",
        "MarkedInput.swift",
        "CompositionEnd.swift",
        "FieldCommands.swift",
        "FieldCompletion.swift",
        "FieldSubmit.swift",
        "FieldRangeUIKit.swift",
        "FieldFocus.swift",
        "ReplaceText.swift",
        "SelectEditorText.swift",
        "TextArea.swift",
        "TextAreaDismissal.swift",
        "TextAreaSelection.swift",
        "MarkdownMenu.swift",
        "InsetTextField.swift",
        "GrowingTextArea.swift",
        "Typography.swift",
        "TextStyle.swift",
    ]
    .map(|file| swift.join(file))
    .to_vec();
    sources.push(manifest.join("tests/s2_textarea/Normalization.swift"));
    sources.push(manifest.join("tests/s2_textarea/Scrolling.swift"));
    sources.push(manifest.join("../selection/TextReplacement.swift"));
    sources.push(manifest.join("../selection/MarkdownEdit.swift"));
    sources.push(dir.join("Scene.swift"));
    sources.push(links);
    sources.push(material_source(dir));
    sources.push(search_events(dir));
    let unobserved = compile("unobserved", false, &sources);
    sources.push(swift.join("FieldEvents.swift"));
    let canvas = compile("canvas", true, &sources);
    let core = compile("core", false, &sources);
    let (inputs, seeds) = seeded_sources(dir, &sources);
    let mutated = compile("mutated", true, &inputs);

    let refused = automation::with_simulator("textarea", |sim| {
        let run = |bin: &Path, name: &str, limit| {
            simctl_output(&["spawn", &sim.id, bin.to_str().unwrap(), name], limit).unwrap()
        };
        // Keyboard services can still be starting on the second launch.
        // Share the startup allowance across the clean launches.
        let start = Instant::now();
        for (bin, direction, seconds) in [
            (&canvas, "--ltr", 120),
            (&core, "--ltr", 150),
            (&canvas, "--rtl", 160),
            (&core, "--rtl", 170),
            (&mutated, "--ltr", 180),
        ] {
            let remaining = Duration::from_secs(seconds).saturating_sub(start.elapsed());
            let output = run(bin, direction, remaining);
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success()
                    && stdout.lines().any(|line| line == "S2_TEXTAREA_SIM_PASSED"),
                "{} {direction}: {output:?}",
                bin.display()
            );
        }
        let refuse = |bin: &Path, name: &str, expected: &str| {
            let output = run(bin, name, Duration::from_secs(30));
            assert_eq!(output.status.code(), Some(2), "{name}: {output:?}");
            let stderr = String::from_utf8_lossy(&output.stderr);
            let observed = stderr
                .lines()
                .find_map(|line| line.strip_prefix("FAIL: "))
                .unwrap_or_else(|| panic!("{name}: {output:?}"));
            assert_eq!(observed, expected, "{name}");
            eprintln!("{name} refused: {observed}");
            observed.to_owned()
        };
        refuse(
            &unobserved,
            "unobserved",
            "single-line field must deliver only the subscribed focus event",
        );
        let mut witness = None;
        for (name, expected) in seeds {
            let observed = refuse(&mutated, name, &expected);
            if name == WITNESS {
                witness = Some(observed);
            }
        }
        witness.unwrap()
    });
    eprintln!("seed refused: textarea-collapses-bidi-selection :: {refused}");
}
