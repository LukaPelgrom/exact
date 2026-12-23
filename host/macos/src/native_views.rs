//! Link the AppKit module hooks only for selected app capabilities.
use crate::select::SelectedPlan;
use exact_apple_tool::swift_sources;
use std::fmt::Write;

pub(crate) fn emit(selected: &SelectedPlan, header: &mut String, swift: &mut String) {
    use exact_apple_tool::build::native_views::calls::{HEADER, VIEW_ONLY_ACK};
    let modules = selected.archive_plan.app_modules;
    if modules && selected.worker_engine {
        header.push_str(&HEADER.replace("exact_app_modules_", "exact_worker_app_modules_"));
        for entry in ["take", "live", "publish", "reply"] {
            let name = format_args!("app_modules_{entry}");
            writeln!(swift, "let exact_{name} = exact_worker_{name}").unwrap();
        }
    } else if modules {
        header.push_str(HEADER);
    }
    swift_sources! { swift;
        !modules => ["@inline(__always) func activateNativeModules(_ view: SessionView) {}\n",
            if selected.native_views { VIEW_ONLY_ACK } else { "@inline(__always) func completeModuleCommands(_ view: SessionView, _ accepted: Bool) {}\n" }];
        selected.native_views => [include_str!("../swift/NativeViews.swift")];
        !selected.native_views => [
            if modules { "extension SessionView { func disposeAllNativeViews() { AppModuleHost.detach(from: self) } }\n" }
            else { "extension SessionView { @inline(__always) func disposeAllNativeViews() {} }\n" },
            r#"
@inline(__always) func macNativeView(_ kind: UInt32, _ old: NSView?) -> NSView? { nil }
@inline(__always) func placeNewMacNativeView(_ view: NSView, _ frame: CGRect, _ id: UInt32, _ snapshot: Snapshot) -> Bool { false }
@inline(__always) func configureMacNativeView(_ view: NSView, _ host: SessionView, _ node: ExactSceneNode, _ blocked: Bool) throws -> Bool { false }
@inline(__always) func retireMacNativeView(_ view: NSView) {}
extension SessionView { @inline(__always) var nativeViewWorkPending: Bool { false } }
"#];
    }
}
