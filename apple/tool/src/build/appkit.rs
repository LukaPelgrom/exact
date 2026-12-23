//! AppKit bindings for the selected Apple session archive. Direct sessions and both
//! origin products share the input calls. Only archives with native events publish dialogs.
use super::{account_origin::Account, origin_product};

pub const DIRECT_INPUTS: &str = r#"
@inline(__always) func refreshShownAuthority(_ session: UnsafeMutableRawPointer, _ snapshot: Snapshot) {}
func postAppPress(_ session: UnsafeMutableRawPointer, _ target: ExactSceneTarget, _ snapshot: Snapshot) -> Bool {
  var t = target
  return exact_session_press(session, &t) && exact_session_run(session)
}
func postAppText(_ session: UnsafeMutableRawPointer, _ target: ExactSceneTarget, _ value: String, _ snapshot: Snapshot) -> Bool {
  var t = target
  return Array(value.utf8).withUnsafeBufferPointer {
    exact_session_text(session, &t, $0.baseAddress, $0.count)
  } && exact_session_run(session)
}
"#;

/// A worker post returns before dispatch. Check the displayed picker without borrowing Core.
pub fn emit_picker_check(header: &mut String, swift: &mut String, worker_picker: bool) {
    crate::swift_sources!(header; worker_picker => [
        "bool exact_worker_picker_accepts(uint32_t, const ExactSceneFormControl *, const uint8_t *, size_t);\n"
    ]);
    crate::swift_sources!(swift; worker_picker => [r#"@MainActor func macPickerAccepts(_ node: ExactSceneNode, _ snapshot: Snapshot, _ value: String) -> Bool {
  var bounds: ExactSceneFormControl = snapshot.row(node.node, .formcontrol) ?? ExactSceneFormControl()
  var text = value
  return text.withUTF8 { exact_worker_picker_accepts(node.kind, &bounds, $0.baseAddress, $0.count) }
}
"#] else "@inline(__always) func macPickerAccepts(_ node: ExactSceneNode, _ snapshot: Snapshot, _ value: String) -> Bool { true }\n");
}

pub const PLAIN_ACK: &str = r#"func acknowledgeAppRevision(_ host: SessionView, _ session: UnsafeMutableRawPointer, _ ack: inout ExactSceneAcknowledgement) -> Bool {
  exact_session_acknowledge(session, &ack)
}
@inline(__always) func publishAppDialogStack(_ session: UnsafeMutableRawPointer, _ open: [UInt32]) -> Bool { true }
"#;

pub fn emit_dialog_ack(header: &mut String, swift: &mut String, prefix: &str) {
    super::captured_inputs::dialog_header(header, prefix);
    swift.push_str(&format!(
        r#"func acknowledgeAppRevision(_ host: SessionView, _ session: UnsafeMutableRawPointer, _ ack: inout ExactSceneAcknowledgement) -> Bool {{
  var commands: [MacDialogCommand] = []
  let ok = withUnsafeMutablePointer(to: &commands) {{ buf in
    {prefix}acknowledge_dialogs(session, &ack, buf) {{ ctx, node, action, generation, source, mount in
      ctx!.assumingMemoryBound(to: [MacDialogCommand].self).pointee.append(MacDialogCommand(target: node, action: action, generation: generation, source: source, sourceGeneration: mount))
    }}
  }}
  if ok && !commands.isEmpty {{
    applyAppDialogCommands(host, commands)
  }}
  return ok
}}
func publishAppDialogStack(_ session: UnsafeMutableRawPointer, _ open: [UInt32]) -> Bool {{
  open.withUnsafeBufferPointer {{ {prefix}set_presented_dialogs(session, $0.baseAddress, $0.count) }}
  return true
}}
"#
    ));
}

/// Bind the view entries from exactly one origin archive.
pub fn origin(
    header: &mut String,
    swift: &mut String,
    account: Option<&Account>,
    clock: bool,
    identifiers: bool,
    native: bool,
) {
    if let Some(account) = account {
        account.appkit_links(header, swift);
    } else {
        origin_product::origin_session_links(header, swift, clock);
        if identifiers {
            origin_product::identifiers(header, swift);
        }
        *swift += r#"let queryAppScrollQuiet = exact_origin_view_scroll_quiet
@inline(__always) func setAppScrollInteractive(_ session: UnsafeMutableRawPointer, _ active: Bool) {}
func createAppSession(_ b: UnsafePointer<UInt8>?, _ n: Int, _ id: UInt64, _ w: Float, _ h: Float, _ font: Float, _ openAtCreation: Bool = true) -> UnsafeMutableRawPointer? { nil }
"#;
    }
    if native {
        header.push_str(
            "bool exact_origin_view_native(void *, const ExactSceneTarget *, uint32_t, uint64_t, const uint8_t *, size_t);\n\
             bool exact_origin_view_native_decision(void *, ExactSceneNativeDecision *);\n",
        );
        emit_dialog_ack(header, swift, "exact_origin_view_");
        swift.push_str("let exact_session_native_decision = exact_origin_view_native_decision\n");
        swift.push_str(
            r#"func postAppNativeEventWithRequest(_ session: UnsafeMutableRawPointer, _ target: ExactSceneTarget, _ kind: UInt32, _ request: UInt64, _ value: String, _ snapshot: Snapshot) -> Bool {
  var t = target
  return Array(value.utf8).withUnsafeBufferPointer {
    exact_origin_view_native(session, &t, kind, request, $0.baseAddress, $0.count)
  } && exact_session_run(session)
}
"#,
        );
    } else {
        swift.push_str(PLAIN_ACK);
    }
    swift.push_str(
        r#"let postAppScrolled = exact_session_scrolled
@inline(__always) func postAppFieldSubmit(_ session: UnsafeMutableRawPointer, _ target: ExactSceneTarget, _ snapshot: Snapshot) -> Bool { false }
@inline(__always) func postAppBack(_ session: UnsafeMutableRawPointer) -> Bool { false }
@inline(__always) func installAppInputs(_ session: UnsafeMutableRawPointer) -> Bool { true }
"#,
    );
}
