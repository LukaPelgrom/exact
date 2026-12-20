//! The delegate pins one generation for all windows, including the embedded fallback.

use exact_apple_tool::swift_sources;

pub(super) fn emit(swift: &mut String, delivery: bool, ibex: bool, framed: bool) {
    swift.push_str(crate::bundle_plan::reader(delivery || framed));
    swift_sources!(swift; ibex => [r#"
private final class MacIbcSlot {}
private let ibcKey = unsafeBitCast(MacIbcSlot.self, to: UnsafeRawPointer.self)
extension ExactMacAppDelegate {
  var macDeliveryIbc: Data? { objc_getAssociatedObject(self, ibcKey) as? Data }
  func pinBytecode(_ bytes: Data) {
    objc_setAssociatedObject(self, ibcKey, bytes as NSData, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
}
"#]);
    swift.push_str(
        "@MainActor func loadMacLaunchPlan(_ app: ExactMacAppDelegate, embedded: Data) -> Data {\n",
    );
    if delivery {
        swift.push_str(
            r#"  if let host = DeliveryHost.launchBundled() {
    DeliveryHost.attach(host, to: app)
"#,
        );
        swift_sources!(swift; ibex => [r#"    if let pair = DeliveryHost.loadPlanAndAsset(attachedTo: app, planName: "plan.bin", assetName: "app.ibc") {
      app.pinBytecode(pair.asset)
      return host.runsStaged ? pair.plan : embedded
    }
"#] else r#"    if let plan = DeliveryHost.loadPlan(attachedTo: app, name: "plan.bin") {
      return host.runsStaged ? plan : embedded
    }
"#);
        swift.push_str("    DeliveryHost.detach(from: app)\n  }\n");
    }
    swift_sources!(swift; ibex => [r#"  if let url = Bundle.main.url(forResource: "app", withExtension: "ibc"),
    let bytes = try? Data(contentsOf: url, options: .mappedIfSafe) { app.pinBytecode(bytes) }
"#]);
    swift.push_str("  return embedded\n}\n");
    swift_sources!(swift; delivery => [r#"@MainActor func macDeliveryFirstFrame() {
  guard let app = NSApp.delegate as? ExactMacAppDelegate else { return }
  DeliveryHost.attached(to: app)?.notifyFirstPixelAndScheduleHealth()
}
@MainActor func macDeliveryRefused() {
  guard let app = NSApp.delegate as? ExactMacAppDelegate,
    let host = DeliveryHost.attached(to: app) else { return }
  defer { DeliveryHost.detach(from: app) }
  do { try host.markAbnormalExit(nowMs: DispatchTime.now().uptimeNanoseconds / 1_000_000) }
  catch { NSLog("ExactDelivery: %@", error.localizedDescription) }
}
@MainActor func closeMacUpdates(_ app: ExactMacAppDelegate) {
  if let host = DeliveryHost.attached(to: app) {
    do { try host.markCleanExit() }
    catch { NSLog("ExactDelivery: %@", error.localizedDescription) }
    DeliveryHost.detach(from: app)
  }
}
"#] else r#"@inline(__always) func macDeliveryFirstFrame() {}
@inline(__always) func macDeliveryRefused() {}
@inline(__always) func closeMacUpdates(_ app: ExactMacAppDelegate) {}
"#);
}
