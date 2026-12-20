use std::process::Command;

pub(super) fn text_comparison() -> &'static str {
    let text = include_str!("../../swift/Text.swift");
    &text[text.find("func macSameUTF8(").unwrap()..text.find("struct MacLabel:").unwrap()]
}

#[test]
fn accessibility_value_reaches_the_field_once_with_or_without_an_editor() {
    let fields = include_str!("../../swift/Field.swift");
    let part = |from: &str, to: &str| &fields[fields.find(from).unwrap()..fields.find(to).unwrap()];
    let source = [
        part("import AppKit", "@MainActor func applyMacFieldBox"),
        part(
            "private let macBareLight",
            "@MainActor final class MacFieldViews",
        ),
        part("extension NSTextView {", "final class SceneTextAreaScroll:"),
        part(
            "private final class SceneSecureTextFieldCell:",
            "extension SceneTextAreaView: MacTextDraft",
        ),
        text_comparison(),
        include_str!("../../swift/ActualSize.swift"),
        include_str!("../FieldSelectionStub.swift"),
        include_str!("FieldInput.swift"),
    ]
    .join("\n");
    let output = Command::new("swift")
        .args(["-swift-version", "6", "-e", &source])
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
}
