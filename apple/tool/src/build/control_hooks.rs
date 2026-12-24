use super::{swift, SwiftHooks, SwiftSource};
use std::fmt::Write;

pub fn text_input_hints(selection: bool) -> String {
    let mut out = r#"  func applyTextInputHints(_ id: UInt32, _ input: TextInputView) -> Bool {
    guard let snapshot, let r: ExactSceneFieldHints = snapshot.row(id, .fieldhints) else { return false }
"#.to_owned();
    out.when(selection, r"    if let field = input as? UITextField {
      let observer = r.editor_events & 1 == 0 ? nil : textAreaSelections
      objc_setAssociatedObject(field, TextAreaSelections.key, observer, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
");
    out += r"    let value = stringBytes { count in exact_snapshot_side_text(snapshot.raw, SceneTable.fieldhints.rawValue, UInt64(id), count) }
    let colour = r.coloured != 0 ? packedControlColour(r.light, r.dark) : nil
    input.textInputSetPlaceholder(value, colour: colour)
    var keyboard = field_keyboard(r.keyboard)
    var correction: UITextAutocorrectionType = r.correction_off != 0 ? .no : .default
    if let field = input as? UITextField { searchKeyboardDefaults(field, &keyboard, &correction) }
    return input.textInputApplyTraits(
      field_capitalization(r.capitalization),
      r.keyboard == 1 ? UIView(frame: .zero) : nil, keyboard,
      field_returnkey(r.returnkey), fieldContent(r.content),
      correction, r.spelling_off != 0 ? .no : .default,
      r.secure != 0)
  }
";
    out
}

pub const HEADER_SELECTION: &str = r"extension SearchClear {
  @MainActor @objc func textFieldDidChangeSelection(_ field: UITextField) {
    original?.textFieldDidChangeSelection?(field)
    selectionObserver(field)?.observe(field)
  }
}
";

pub(crate) const NO_SELECTION: &str =
    "struct TextAreaSelections { @inline(__always) func observe(_ area: TextInputView) {} }\n";

pub fn standalone_search_hooks(padded_fields: bool) -> String {
    let hooks = SwiftHooks {
        field: true,
        search_field: true,
        padded_fields,
        alerts: true,
        ..SwiftHooks::default()
    };
    let hints = text_input_hints(false);
    let mut out = format!("import UIKit\nextension SessionView {{\n{hints}}}\n{NO_SELECTION}");
    hooks.emit_control_hooks(&mut out);
    out
}

impl SwiftHooks {
    pub(super) fn emit_control_hooks(&self, out: &mut String) {
        out.when(self.header_search && self.field_selection, HEADER_SELECTION);
        out.when(
            self.window_tint,
            r#"@MainActor private let appAccent: UIColor? = {
  guard let value = Bundle.main.object(forInfoDictionaryKey: "ExactAccentColor") else { return nil }
  guard let pair = value as? [UInt32], pair.count == 2 else {
    preconditionFailure("Rebuild the app with a light and dark ExactAccentColor pair")
  }
  return controlColour(pair[0], pair[1])
}()
@MainActor func applyWindowAccent(_ window: UIWindow) {
  if let appAccent { window.tintColor = appAccent }
}
"#,
        );
        if self.radio_segments {
            methods! { out, "@MainActor ";
                self.window_tint, "applySegmentAccent(_ control: UISegmentedControl)" => r#"
    guard appAccent != nil else { return }
    control.selectedSegmentTintColor = .tintColor
    let ink = UIColor { UIColor.tintColor.contrastingForeground(with: $0) }
    control.setTitleTextAttributes([.foregroundColor: ink], for: .selected)
  "#;
            }
        }
        let flag =
            |name, value| format!("@inline(__always) func links{name}() -> Bool {{ {value} }}\n");
        swift_sources! { out;
            self.file_picker => [&flag("FileCancel", self.file_cancel)];
            self.slider => [&flag("SliderText", self.slider_text)];
            self.select_control => [&flag("LiveOptions", self.live_options)];
            self.radio_segments && self.scroll_touch => ["extension RadioSegments: SceneTapTarget {}\n"];
            !self.radio_segments => [r#"struct RadioGroups {
  @inline(__always) func dispose() {}
}
"#];
        }
        if self.select_control {
            let deliver = if self.captured_shown || self.canvas_field_events {
                "guard let shown = snapshot.shown(target) else { return }; var t = shown.target; var queued = false; let ok = Array(value.utf8).withUnsafeBufferPointer { exact_session_text(session, &t, shown.authority.raw, $0.baseAddress, $0.count, &queued) }; if !ok { refuse(sessionError()) }; if queued { runPosted(shown: true) }"
            } else {
                "var t = target; let ok = Array(value.utf8).withUnsafeBufferPointer { exact_session_text(session, &t, $0.baseAddress, $0.count) }; if !ok { refuse(sessionError()) }; runPosted()"
            };
            let _ = writeln!(
                out,
                "@MainActor @inline(__always) func resetRecycledSelectHook(_ view: SessionView, _ child: UIView) {{ view.resetRecycledSelect(child) }}\n                 extension SessionView {{ func deliverSelectValue(_ id: UInt32, _ value: String) {{ guard let session, let snapshot, let n = snapshot.node(id), !snapshot.inert(n.node), n.flags & SceneFlag.disabled == 0 else {{ return }}; let target = ExactSceneTarget(revision: snapshot.header.revision, node: n.node, generation: n.generation); {deliver} }} }}"
            );
        }
        enum Face {
            View,
            Control,
            Picker,
        }
        use Face::*;
        let system = Some("type: .system");
        let controls = [
            (self.images, "image", "ImageView", None, View),
            (self.vectors, "svg", "VectorView", None, View),
            (self.button, "button", "Button", system, View),
            (self.slider, "range", "Slider", None, Control),
            (self.select_control, "select", "Select", system, Control),
            (self.switch_control, "switch", "Switch", Some(""), Control),
            (self.file_picker, "file", "FilePicker", None, Picker),
            (self.date_picker.day, "date", "DatePicker", None, Picker),
            (self.date_picker.time, "time", "TimePicker", None, Picker),
        ];
        let mut types = String::new();
        let mut factories = String::new();
        let mut faces = String::new();
        let mut pickers = Vec::new();
        for (_, kind, class, args, face) in controls.into_iter().filter(|row| row.0) {
            let case = format!("  case SceneKind.{kind}.rawValue:");
            let _ = writeln!(types, "{case} return Scene{class}.self");
            if let Some(args) = args {
                let _ = writeln!(
                    factories,
                    "  if type == Scene{class}.self {{
    let control = Scene{class}({args})
    control.host = view
    return control
  }}"
                );
            }
            let call = match face {
                Picker => {
                    pickers.push(format!("child is Scene{class}"));
                    format_args!("(view.views[id] as? Scene{class})?.apply(view, id)")
                }
                Control => format_args!("view.sync{class}Face(id)"),
                View => continue,
            };
            let _ = writeln!(faces, "{case} {call}");
        }
        if self.text_controls {
            types.push_str("  case SceneKind.text.rawValue: return node.flags & SceneFlag.pressable != 0 ? TextControl.self : nil\n");
            faces.push_str("  case SceneKind.text.rawValue: (view.views[id] as? TextControl)?.apply(view, id)\n");
        }
        if self.field {
            types.push_str("  case SceneKind.field.rawValue:\n");
            let base = swift(self.growing_textarea, "GrowingTextArea", "SceneTextArea");
            if self.textarea && self.markdown {
                let _ = writeln!(out, "typealias MarkdownTextAreaBase = {base}");
            }
            out.push_str("@MainActor func installEditor(_ view: SessionView, _ child: UIView) {\n  if let field = child as? UITextField { view.installField(field) }\n");
            if self.textarea {
                let area = swift(self.markdown, "MarkdownTextArea", base);
                let _ = writeln!(
                    types,
                    "    if node.flags & SceneFlag.fieldMultiline != 0 {{ return {area}.self }}"
                );
                out.push_str(
                    "  if let area = child as? SceneTextArea { view.installTextArea(area) }\n",
                );
            }
            out.push_str("}\n");
            swift_sources! { out;
                self.search_field && !self.padded_fields => ["extension SessionView { typealias PlatformSearchField = UISearchTextField }\n"];
            }
            swift_sources! { types;
                self.search_field && self.alerts => ["    if view.adoptedPromptFields.contains(node.node), let prompt = view.views[node.node] { return type(of: prompt) }\n"];
                self.search_field => ["    return singleLineFieldType(view, node)\n"]
                    else "    return (view.views[node.node] as? UITextField).map { Swift.type(of: $0) } ?? SessionView.PlatformTextField.self\n";
            }
        }
        if !types.is_empty() {
            let _ = writeln!(out, "@MainActor func selectedViewType(_ view: SessionView, _ node: ExactSceneNode) -> UIView.Type? {{
  switch node.kind {{
{types}  default: return nil
  }}
}}");
        }
        if !factories.is_empty() {
            let _ = writeln!(out, "@MainActor func makeControlView(_ view: SessionView, _ type: UIView.Type) -> UIView? {{
{factories}  return nil
}}");
        }
        if !faces.is_empty() {
            let _ = writeln!(out, "@MainActor func applyControlFace(_ view: SessionView, _ id: UInt32, _ kind: UInt32) {{
  switch kind {{
{faces}  default: break
  }}
}}");
        }
        return_if!(pickers.is_empty());
        let picker = pickers.join(" || ");
        let _ = writeln!(out, "@MainActor @inline(__always) func isSystemPicker(_ view: SessionView, _ child: UIView) -> Bool {{ {picker} }}");
    }
}

pub(crate) fn markdown_source(plan: &exact_plan::Plan, textarea: bool, reloadable: bool) -> bool {
    textarea && (reloadable || crate::selection::markdown_menu(plan))
}

pub(crate) fn link_markdown(
    markdown: bool,
    sources: &mut Vec<std::path::PathBuf>,
    header: &mut String,
) {
    if markdown {
        sources.push(crate::root().join("apple/selection/MarkdownEdit.swift"));
        sources.push(crate::root().join("apple/swift/MarkdownMenu.swift"));
        header.push_str(include_str!("../../../include/Markdown.h"));
    }
}

#[cfg(test)]
#[path = "control_hooks/tests.rs"]
mod tests;
