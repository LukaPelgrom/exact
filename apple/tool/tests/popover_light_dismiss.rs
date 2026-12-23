#![cfg(target_os = "macos")]

//! Automated iOS Simulator tests for `DialogHost` popover light-dismissal (`Dialogs.swift`).
//! Builds a real minimal `UIApplication` probe bundling production `apple/swift/Dialogs.swift`
//! and verifies on a real iOS simulator that:
//! 1. `presentationControllerShouldDismiss(_:)` allows light-dismissal for `popover="auto"`
//!    (`kind == 3`, `closedby == 2`) while denying it for `closedby="closerequest"` (`closedby == 1`),
//!    `popover="manual"` (`closedby == 0`), `.pageSheet` (`kind == 1`), and popovers with an active
//!    programmatic dismissal.
//! 2. Retired or untracked popovers allow dismissal so they cannot trap the presenting window.
//! 3. `.pageSheet` still routes `presentationControllerDidAttemptToDismiss(_:)` to `.requestclose`.
//! 4. `presentationControllerWillDismiss(_:)` detaches and retires a light-dismissed popover before
//!    the dismissal animation ends so a mid-dismissal `show` is never clobbered by a late `.close`.
//! 5. `presentationControllerDidDismiss(_:)` reconciles any remaining detached popover, drains queued
//!    `pendingShows`, and notifies waiting modals.
//! 6. Check the sheet tap's delegate and target for `closedby="any"`. The nested sheet in
//!    `dialog_access` covers real touch delivery through UIKit.
//! 7. Paired W1 negative controls fail on the real simulator.

#[path = "navigation/applier_helpers.rs"]
mod applier_helpers;

use exact_apple_tool::simulator::Simulator;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn build_app_bundle(dir: &Path, name: &str, bundle_id: &str, files: &[&Path]) -> PathBuf {
    let sdk = String::from_utf8(
        Command::new("xcrun")
            .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
            .output()
            .expect("xcrun sdk")
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    let triple = if cfg!(target_arch = "aarch64") {
        "arm64-apple-ios17.0-simulator"
    } else {
        "x86_64-apple-ios17.0-simulator"
    };
    let app_dir = dir.join(format!("{name}.app"));
    fs::create_dir_all(&app_dir).unwrap();
    let bin_path = app_dir.join(name);
    let mut args = vec![
        "swiftc".to_owned(),
        "-parse-as-library".to_owned(),
        "-module-name".to_owned(),
        "PopoverProbe".to_owned(),
        "-sdk".to_owned(),
        sdk,
        "-target".to_owned(),
        triple.to_owned(),
        "-D".to_owned(),
        "DIALOG_COMMANDS".to_owned(),
        "-D".to_owned(),
        "NAVIGATION".to_owned(),
    ];
    for f in files {
        args.push(f.to_str().unwrap().to_owned());
    }
    args.push("-o".to_owned());
    args.push(bin_path.to_str().unwrap().to_owned());
    let out = Command::new("xcrun")
        .args(&args)
        .output()
        .expect("run swiftc");
    assert!(
        out.status.success(),
        "swiftc failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>{name}</string>
  <key>CFBundleIdentifier</key><string>{bundle_id}</string>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>MinimumOSVersion</key><string>17.0</string>
  <key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
  <key>UILaunchScreen</key><dict/>
  <key>UIApplicationSceneManifest</key><dict>
    <key>UIApplicationSupportsMultipleScenes</key><false/>
    <key>UISceneConfigurations</key><dict>
      <key>UIWindowSceneSessionRoleApplication</key><array><dict>
        <key>UISceneConfigurationName</key><string>Exact</string>
        <key>UISceneClassName</key><string>UIWindowScene</string>
        <key>UISceneDelegateClassName</key><string>PopoverProbe.SceneDelegate</string>
      </dict></array>
    </dict>
  </dict>
</dict></plist>"#
    );
    fs::write(app_dir.join("Info.plist"), plist).unwrap();
    let sign = Command::new("codesign")
        .args(["--force", "--sign", "-", app_dir.to_str().unwrap()])
        .output()
        .expect("codesign");
    assert!(sign.status.success(), "codesign failed");
    app_dir
}

fn run_app_probe(udid: &str, app_dir: &Path, bundle_id: &str) -> (bool, String) {
    let install = Command::new("xcrun")
        .args(["simctl", "install", udid, app_dir.to_str().unwrap()])
        .output()
        .expect("simctl install");
    assert!(
        install.status.success(),
        "simctl install failed:\n{}",
        String::from_utf8_lossy(&install.stderr)
    );
    let container = String::from_utf8(
        Command::new("xcrun")
            .args(["simctl", "get_app_container", udid, bundle_id, "data"])
            .output()
            .expect("get_app_container")
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    let result_path = PathBuf::from(&container).join("Documents/result.txt");
    let _ = fs::remove_file(&result_path);
    let launch = Command::new("xcrun")
        .args(["simctl", "launch", udid, bundle_id])
        .output()
        .expect("simctl launch");
    assert!(
        launch.status.success(),
        "simctl launch failed:\n{}",
        String::from_utf8_lossy(&launch.stderr)
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Ok(text) = fs::read_to_string(&result_path) {
            let _ = Command::new("xcrun")
                .args(["simctl", "terminate", udid, bundle_id])
                .output();
            let ok = text.starts_with("PASS:");
            return (ok, text);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = Command::new("xcrun")
        .args(["simctl", "terminate", udid, bundle_id])
        .output();
    (
        false,
        "FAIL: probe timed out without writing result.txt".into(),
    )
}

const POPOVER_DISMISS_HARNESS: &str = r##"
import Foundation
import UIKit
import UIKit.UIGestureRecognizerSubclass

enum SceneTable: UInt32 { case dialog = 1, dialogpart = 2, invocation = 3, paint = 4 }
struct ExactScenePaint {
  var background_light: UInt32 = 0
  var background_dark: UInt32 = 0
}
enum SceneKind: UInt32 { case box = 1, text = 2, button = 3, field = 4 }
enum SceneFlag { static let disabled: UInt32 = 1 << 0 }
enum SceneNativeEvent: UInt32 { case activate = 1, close = 2, requestclose = 3 }
struct ExactSceneHeader { var session: UInt64 = 1; var revision: UInt64 = 1; var generation: UInt32 = 1 }
struct ExactSceneTarget { var revision: UInt64 = 1; var node: UInt32 = 1; var generation: UInt32 = 1 }
struct NativeTarget { var target: ExactSceneTarget }
struct ExactSceneAcknowledgement { var session: UInt64 = 1; var revision: UInt64 = 1; var generation: UInt32 = 1 }
struct ExactSceneNode {
  var frame: CGRect { CGRect(x: 0, y: 0, width: CGFloat(width), height: CGFloat(height)) }
  var node: UInt32 = 0; var generation: UInt32 = 1; var kind: UInt32 = 1; var flags: UInt32 = 0
  var width: Float = 200; var height: Float = 160
}
struct ExactSceneDialog {
  var node: UInt32 = 0; var kind: UInt32 = 0; var commanded: UInt32 = 1
  var closedby: UInt32 = 1; var has_detents: UInt32 = 0; var grabber: UInt32 = 0
}
struct ExactSceneDialogPart { var node: UInt32 = 0; var owner: UInt32 = 0; var part: UInt32 = 0; var style: UInt32 = 0 }
struct ExactSceneInvocation { var target: UInt32 = 0; var command: UInt32 = 0 }
struct ExactSceneNativeDecision { var request: UInt64 = 0; var node: UInt32 = 0; var generation: UInt32 = 0; var allowed: UInt32 = 0 }
final class SceneContent: UIView { weak var host: SessionView? }

func exact_snapshot_side_text(
  _ r: UnsafeRawPointer?, _ t: UInt32, _ k: UInt64, _ n: UnsafeMutablePointer<Int>?
) -> UnsafePointer<UInt8>? {
  n?.pointee = 0
  return nil
}
func exact_session_native_decision(
  _ s: UnsafeMutableRawPointer?, _ o: UnsafeMutablePointer<ExactSceneNativeDecision>?
) -> Bool { false }
func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String { "" }

@MainActor var publishedStacks: [[UInt32]] = []
@MainActor func publishDialogStack(
  _ session: UnsafeMutableRawPointer, _ ids: UnsafePointer<UInt32>?, _ count: Int
) {
  let values = ids.map { Array(UnsafeBufferPointer(start: $0, count: count)) } ?? []
  publishedStacks.append(values)
}
typealias DialogCommandSink = @convention(c) (
  UnsafeMutableRawPointer?, UInt32, UInt32, UInt32, UInt32, UInt32
) -> Void
func takeDialogCommands(
  _ session: UnsafeMutableRawPointer, _ ack: inout ExactSceneAcknowledgement,
  _ context: UnsafeMutableRawPointer?, _ send: DialogCommandSink
) -> Bool { true }

final class Snapshot {
  let raw = UnsafeMutableRawPointer.allocate(byteCount: 1, alignment: 1)
  deinit { raw.deallocate() }
  var header = ExactSceneHeader()
  var all: [UInt32] = []
  var dialogs: [UInt32: ExactSceneDialog] = [:]
  var parts: [UInt32: ExactSceneDialogPart] = [:]
  func subtree(_ roots: [UInt32]) -> [UInt32] { [] }
  func parent(_ id: UInt32) -> Int64 { -1 }
  func node(_ id: UInt32) -> ExactSceneNode? {
    ExactSceneNode(node: id, generation: 1, width: 200, height: 120)
  }
  func name(_ id: UInt32) -> String { "Popover" }
  func text(_ id: UInt32) -> String { "Details" }
  func inert(_ id: UInt32) -> Bool { false }
  func nativeTarget(_ id: UInt32) -> NativeTarget? {
    NativeTarget(target: ExactSceneTarget(revision: 1, node: id, generation: 1))
  }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .dialog: return dialogs[id] as? T
    case .dialogpart: return parts[id] as? T
    case .invocation, .paint: return nil
    }
  }
}

final class ModalTracker {
  func isRetiring(_ vc: UIViewController) -> Bool { false }
}

final class SessionView: UIView {
  var session: UnsafeMutableRawPointer? = UnsafeMutableRawPointer(bitPattern: 1)
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var navigation: [UInt32: UINavigationController] = [:]
  var departingLayers = Set<CALayer>()
  let modals = ModalTracker()
  lazy var dialogues = DialogHost(self)
  var nativeEvents: [(UInt32, SceneNativeEvent)] = []
  var waitingModalChecks = 0

  func worked(_ name: String, _ id: UInt32) {}
  func refuse(_ msg: String) {}
  func attachStack(_ nav: UINavigationController, to target: UIView, owner: UIViewController) {}
  func presentWaitingModals() { waitingModalChecks += 1 }
  @discardableResult func nativeInput(
    _ t: NativeTarget, _ k: SceneNativeEvent, request: UInt64 = 0, value: String = "",
    reportError: Bool = true
  ) -> Bool {
    nativeEvents.append((t.target.node, k))
    return true
  }
}

extension DialogHost {
  func allowsRetiredAlertHandler() -> Bool { false }
  func auditDialogDetached(_ host: SessionView) {}
  func auditDialogInnerCover(_ content: SceneContent) {}
  func auditDialogFocus(_ phase: String, _ labels: [String]) {}
}

@main
@MainActor
final class PopoverProbeDelegate: UIResponder, UIApplicationDelegate {
  func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
  ) -> Bool { true }
}

@MainActor
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?
  var failures: [String] = []

  func check(_ cond: Bool, _ msg: String) {
    if !cond { failures.append(msg) }
  }

  func finish() {
    let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    let text = failures.isEmpty ? "PASS: all popover light-dismissal invariants verified"
      : "FAIL:\n" + failures.joined(separator: "\n")
    try? text.write(to: docs.appendingPathComponent("result.txt"), atomically: true, encoding: .utf8)
  }

  func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession,
    options connectionOptions: UIScene.ConnectionOptions
  ) {
    guard let windowScene = scene as? UIWindowScene else { return }
    let win = UIWindow(windowScene: windowScene)
    let rootVC = UIViewController()
    let host = SessionView(frame: win.bounds)
    rootVC.view = host
    win.rootViewController = rootVC
    win.makeKeyAndVisible()
    window = win

    let invoker = UIButton(frame: CGRect(x: 40, y: 120, width: 140, height: 32))
    host.addSubview(invoker)
    host.views[99] = invoker

    let snap = Snapshot()
    snap.all = [1, 2, 3, 4, 5, 6]
    snap.dialogs[1] = ExactSceneDialog(node: 1, kind: 3, commanded: 1, closedby: 2) // popover="auto"
    snap.dialogs[2] = ExactSceneDialog(node: 2, kind: 3, commanded: 1, closedby: 0) // popover="manual"
    snap.dialogs[3] = ExactSceneDialog(node: 3, kind: 1, commanded: 1, closedby: 1) // .pageSheet
    snap.dialogs[4] = ExactSceneDialog(node: 4, kind: 3, commanded: 1, closedby: 2) // queued popover="auto"
    snap.dialogs[5] = ExactSceneDialog(node: 5, kind: 3, commanded: 1, closedby: 1) // closedby="closerequest"
    snap.dialogs[6] = ExactSceneDialog(node: 6, kind: 1, commanded: 1, closedby: 2) // .pageSheet closedby="any"
    host.snapshot = snap
    host.dialogues.refresh(replaced: [], animated: false)

    DispatchQueue.main.async {
      self.runChecks(rootVC: rootVC, host: host, snap: snap)
    }
  }

  func waitUntil(_ condition: @escaping () -> Bool, then next: @escaping () -> Void, attempts: Int = 60) {
    if condition() || attempts <= 0 {
      next()
      return
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.02) {
      self.waitUntil(condition, then: next, attempts: attempts - 1)
    }
  }

  func runChecks(rootVC: UIViewController, host: SessionView, snap: Snapshot) {
    // 1. Present popover="auto" (id=1, closedby=2).
    host.dialogues.show(1, invoker: 99, animated: false)
    waitUntil({
      guard let vc = host.dialogues.controllers[1] else { return false }
      return vc.presentingViewController != nil && !vc.isBeingPresented
    }) {
      guard let autoVC = host.dialogues.controllers[1],
        let autoPop = autoVC.popoverPresentationController
      else {
        self.check(false, "popover=auto controller missing")
        return self.finish()
      }
      self.check(
        host.dialogues.presentationControllerShouldDismiss(autoPop) == true,
        "popover=auto must allow UIKit light-dismissal")

      // 2. Retired popover (removed from snapshot) still allows dismissal so it cannot trap UIKit.
      snap.dialogs.removeValue(forKey: 1)
      self.check(
        host.dialogues.presentationControllerShouldDismiss(autoPop) == true,
        "retired popover must allow dismissal")
      snap.dialogs[1] = ExactSceneDialog(node: 1, kind: 3, commanded: 1, closedby: 2)

      // 3. Begin animated dismissal of popover 1, fire presentationControllerWillDismiss as UIKit
      //    does at dismissal start, verify Close posts immediately before a mid-dismissal show(1)
      //    queues, and verify presentationControllerDidDismiss re-presents 1 without a duplicate or
      //    post-reopen Close.
      let stacksBefore = publishedStacks.count
      let waitsBefore = host.waitingModalChecks
      host.nativeEvents.removeAll()
      rootVC.dismiss(animated: true) {
        let closeCountBeforeDid = host.nativeEvents.filter { $0.0 == 1 && $0.1 == .close }.count
        host.dialogues.presentationControllerDidDismiss(autoPop)
        let closeCountAfterDid = host.nativeEvents.filter { $0.0 == 1 && $0.1 == .close }.count
        self.check(
          closeCountBeforeDid == 1 && closeCountAfterDid == 1,
          "willDismiss must post Close once before reopen without a late duplicate in didDismiss")
        self.check(
          host.dialogues.controllers[1]?.presentingViewController != nil,
          "mid-dismissal show(1) must re-present in didDismiss via retryPendingShows()")
        self.check(
          publishedStacks.count > stacksBefore,
          "popover=auto light-dismissal must publish updated dialog stack")
        self.check(
          host.waitingModalChecks > waitsBefore,
          "popover=auto light-dismissal must call presentWaitingModals()")
        self.waitUntil({
          host.dialogues.controllers[1]?.presentingViewController != nil
            && host.dialogues.controllers[1]?.isBeingPresented == false
        }) {
          self.checkFallbackDidDismiss(rootVC: rootVC, host: host, snap: snap)
        }
      }
      host.dialogues.presentationControllerWillDismiss(autoPop)
      self.check(
        host.nativeEvents.contains(where: { $0.0 == 1 && $0.1 == .close }),
        "willDismiss must post Close immediately when light-dismissal starts")
      // Queue show(1) while popover 1 is mid-dismissal; it must reopen cleanly once dismissal ends.
      host.dialogues.show(1, invoker: 99, animated: false)
    }
  }

  func checkFallbackDidDismiss(rootVC: UIViewController, host: SessionView, snap: Snapshot) {
    // 4. Verify didDismiss also reconciles + drains a queued show(4) if called directly, and
    //    check active programmatic dismiss denies concurrent light-dismiss.
    guard let autoVC = host.dialogues.controllers[1],
      let autoPop = autoVC.popoverPresentationController
    else {
      self.check(false, "reopened popover=auto missing")
      return self.finish()
    }
    host.nativeEvents.removeAll()
    rootVC.dismiss(animated: true) {
      host.dialogues.presentationControllerDidDismiss(autoPop)
      self.check(
        host.nativeEvents.contains(where: { $0.0 == 1 && $0.1 == .close }),
        "didDismiss must reconcile and post Close when willDismiss did not detach")
      self.check(
        host.dialogues.controllers[4]?.presentingViewController != nil,
        "popover=auto light-dismissal must drain queued pendingShows via retryPendingShows()")
      self.waitUntil({
        host.dialogues.controllers[4]?.presentingViewController != nil
          && host.dialogues.controllers[4]?.isBeingPresented == false
      }) {
        self.checkManualCloseRequestAndSheet(rootVC: rootVC, host: host, snap: snap)
      }
    }
    host.dialogues.show(4, invoker: 99, animated: false)
  }

  final class Touch: UITouch {
    let target: UIView
    init(_ target: UIView) { self.target = target }
    override var view: UIView? { target }
  }

  func outsideTaps(_ presentation: UIPresentationController) -> [UITapGestureRecognizer] {
    (presentation.containerView?.gestureRecognizers ?? []).compactMap {
      $0.delegate === presentation.presentedViewController ? $0 as? UITapGestureRecognizer : nil
    }
  }

  func tapOutside(_ presentation: UIPresentationController) {
    guard let container = presentation.containerView,
      let dimmed = container.hitTest(CGPoint(x: container.bounds.midX, y: 1), with: nil),
      let sheet = presentation.presentedView, !dimmed.isDescendant(of: sheet)
    else { return check(false, "the page above the sheet takes no touch") }
    let taps = outsideTaps(presentation)
    guard taps.count == 1, let tap = taps.first, let delegate = tap.delegate else {
      return check(false, "closedby=any needs one outside tap recognizer")
    }
    let content = presentation.presentedViewController.view!
    check(
      delegate.gestureRecognizer?(tap, shouldReceive: Touch(content)) == false,
      "a touch in the pageSheet must not count as a tap outside")
    func shares(_ other: UIGestureRecognizer) -> Bool {
      delegate.gestureRecognizer?(tap, shouldRecognizeSimultaneouslyWith: other) == true
    }
    let other = UITapGestureRecognizer()
    container.window?.addGestureRecognizer(other)
    check(!shares(other), "a window tap must not share the outside tap")
    dimmed.addGestureRecognizer(other)
    defer { dimmed.removeGestureRecognizer(other) }
    check(shares(other), "the dimming view's tap must share the outside tap")
    other.numberOfTapsRequired = 2
    check(!shares(other), "a double tap must not share the outside tap")
    check(!shares(UILongPressGestureRecognizer()), "a long press must not share the outside tap")
    if delegate.gestureRecognizer?(tap, shouldReceive: Touch(dimmed)) == true {
      tap.state = .ended
    }
  }

  func checkOutsideTap(host: SessionView) {
    // 9. .pageSheet closedby="any" (closedby == 2) asks to close on a tap outside, as a swipe does.
    host.dialogues.show(6, invoker: 99, animated: false)
    waitUntil({
      guard let vc = host.dialogues.controllers[6] else { return false }
      return vc.presentingViewController != nil && !vc.isBeingPresented
    }) {
      guard let sheetVC = host.dialogues.controllers[6],
        let sheetPres = sheetVC.presentationController, let container = sheetPres.containerView
      else {
        self.check(false, "closedby=any pageSheet controller missing")
        return self.finish()
      }
      self.check(
        host.dialogues.presentationControllerShouldDismiss(sheetPres) == false,
        "closedby=any pageSheet must keep returning false so Cancel answers first")
      self.check(self.outsideTaps(sheetPres).count == 1, "missing tap on presentation")
      host.snapshot?.dialogs[6]?.closedby = 0
      host.dialogues.refresh(replaced: [], animated: false)
      self.check(self.outsideTaps(sheetPres).isEmpty, "changing closedby to none must remove the tap")
      host.snapshot?.dialogs[6]?.closedby = 2
      host.dialogues.refresh(replaced: [], animated: false)
      host.dialogues.refresh(replaced: [], animated: false)
      host.nativeEvents.removeAll()
      self.tapOutside(sheetPres)
      self.waitUntil({ !host.nativeEvents.isEmpty }) {
        self.check(
          host.nativeEvents.map(\.0) == [6] && host.nativeEvents.first?.1 == .requestclose,
          "a tap outside a closedby=any pageSheet must post .requestclose once")
        host.dialogues.close(6)
        self.waitUntil({ sheetVC.presentingViewController == nil }) {
          host.dialogues.show(6, invoker: 99, animated: false)
          self.waitUntil({ sheetVC.presentingViewController != nil && !sheetVC.isBeingPresented }) {
            let current = sheetVC.presentationController
            self.check(current.map(self.outsideTaps)?.count == 1, "missing tap after reopening")
            if current?.containerView !== container {
              self.check(
                container.gestureRecognizers?.contains { $0.delegate === sheetVC } != true,
                "the previous container still has the tap")
            }
            host.dialogues.close(6)
            self.finish()
          }
        }
      }
    }
  }

  func checkManualCloseRequestAndSheet(rootVC: UIViewController, host: SessionView, snap: Snapshot) {
    rootVC.dismiss(animated: false) {
      if let pop4 = host.dialogues.controllers[4]?.popoverPresentationController {
        host.dialogues.presentationControllerDidDismiss(pop4)
      }
      // 5. Reopen popover 1 and verify active programmatic close denies concurrent light-dismiss.
      host.dialogues.show(1, invoker: 99, animated: false)
      self.waitUntil({
        guard let vc = host.dialogues.controllers[1] else { return false }
        return vc.presentingViewController != nil && !vc.isBeingPresented
      }) {
        guard let autoVC = host.dialogues.controllers[1],
          let autoPop = autoVC.popoverPresentationController
        else {
          self.check(false, "popover=auto reopen failed")
          return self.finish()
        }
        UIView.setAnimationsEnabled(true)
        host.dialogues.close(1)
        self.check(
          host.dialogues.presentationControllerShouldDismiss(autoPop) == false,
          "active programmatic dismiss on popover=auto must refuse concurrent light-dismiss")
        self.waitUntil({ autoVC.presentingViewController == nil }) {
          // 6. closedby="closerequest" (closedby == 1) must refuse outside-tap light-dismissal.
          host.dialogues.show(5, invoker: 99, animated: false)
          self.waitUntil({
            guard let vc = host.dialogues.controllers[5] else { return false }
            return vc.presentingViewController != nil && !vc.isBeingPresented
          }) {
            guard let crVC = host.dialogues.controllers[5],
              let crPop = crVC.popoverPresentationController
            else {
              self.check(false, "closedby=closerequest controller missing")
              return self.finish()
            }
            self.check(
              host.dialogues.presentationControllerShouldDismiss(crPop) == false,
              "closedby=closerequest popover must refuse outside-tap light-dismissal")
            host.dialogues.close(5)
            self.waitUntil({ crVC.presentingViewController == nil }) {
              // 7. popover="manual" (closedby == 0) must refuse outside-tap light-dismissal.
              host.dialogues.show(2, invoker: 99, animated: false)
              self.waitUntil({
                guard let vc = host.dialogues.controllers[2] else { return false }
                return vc.presentingViewController != nil && !vc.isBeingPresented
              }) {
                guard let manualVC = host.dialogues.controllers[2],
                  let manualPop = manualVC.popoverPresentationController
                else {
                  self.check(false, "popover=manual controller missing")
                  return self.finish()
                }
                self.check(
                  host.dialogues.presentationControllerShouldDismiss(manualPop) == false,
                  "popover=manual must refuse outside-tap light-dismissal")
                host.dialogues.close(2)
                self.waitUntil({ manualVC.presentingViewController == nil }) {
                  // 8. .pageSheet (kind == 1) must keep returning false and route didAttemptToDismiss -> .requestclose.
                  host.dialogues.show(3, invoker: 99, animated: false)
                  self.waitUntil({
                    guard let vc = host.dialogues.controllers[3] else { return false }
                    return vc.presentingViewController != nil && !vc.isBeingPresented
                  }) {
                    guard let sheetVC = host.dialogues.controllers[3],
                      let sheetPres = sheetVC.presentationController
                    else {
                      self.check(false, "pageSheet controller missing")
                      return self.finish()
                    }
                    self.check(
                      host.dialogues.presentationControllerShouldDismiss(sheetPres) == false,
                      "pageSheet must keep returning false so swipe-down runs Cancel negotiation")
                    host.nativeEvents.removeAll()
                    self.check(
                      self.outsideTaps(sheetPres).isEmpty,
                      "a closedby=closerequest pageSheet must not watch outside taps")
                    host.dialogues.presentationControllerDidAttemptToDismiss(sheetPres)
                    self.check(
                      host.nativeEvents.contains(where: { $0.0 == 3 && $0.1 == .requestclose }),
                      "pageSheet didAttemptToDismiss must still post .requestclose")
                    host.dialogues.close(3)
                    self.waitUntil({ sheetVC.presentingViewController == nil }) {
                      self.checkOutsideTap(host: host)
                    }
                  }
                }
              }
            }
          }
        }
      }
    }
  }
}
"##;

#[test]
#[ignore = "runs a UIWindowScene probe on an owned ephemeral simulator to verify popover light-dismissal, closerequest and manual refusal, sheet Cancel preservation, taps outside a sheet, mid-dismiss reopen, queue draining, and W1 seeds"]
fn popover_light_dismissal_and_w1_negative_controls() -> exact_apple_tool::Result<()> {
    let sim = Simulator::fresh_named("popover-light-dismiss")?;
    let root = repo_root();
    let dialogs_src = fs::read_to_string(root.join("apple/swift/Dialogs.swift")).unwrap();
    let applier_src = fs::read_to_string(root.join("apple/swift/Applier.swift")).unwrap();
    let helpers_src = applier_helpers::extract_applier_animation_helpers(&applier_src);
    let tmp = tempfile::tempdir().unwrap();
    let helpers_path = tmp.path().join("ApplierHelpers.swift");
    let harness_path = tmp.path().join("Harness.swift");
    fs::write(&helpers_path, &helpers_src).unwrap();
    fs::write(&harness_path, POPOVER_DISMISS_HARNESS).unwrap();

    let run = |name: &str, src: &str| -> (bool, String) {
        let dialogs_path = tmp.path().join(format!("{name}_Dialogs.swift"));
        fs::write(&dialogs_path, src).unwrap();
        let bundle_id = format!("dev.exact.probe.popover.{name}");
        let app_dir = build_app_bundle(
            tmp.path(),
            name,
            &bundle_id,
            &[&helpers_path, &dialogs_path, &harness_path],
        );
        run_app_probe(&sim.id, &app_dir, &bundle_id)
    };

    // Control: production Dialogs.swift must pass every invariant.
    let (ok, out) = run("control", &dialogs_src);
    assert!(ok, "production Dialogs.swift failed:\n{out}");

    // W1 seed 1: unconditional false in presentationControllerShouldDismiss traps popover="auto".
    let should_block = "  func presentationControllerShouldDismiss(_ presentation: UIPresentationController) -> Bool {\n    guard presentation is UIPopoverPresentationController else { return false }\n    let vc = presentation.presentedViewController\n    guard let id = controllerIDs[ObjectIdentifier(vc)], let dialog = row(id) else { return true }\n    return dialog.kind == 3 && dialog.closedby == 2 && !hasActiveDismiss(vc)\n  }";
    assert_eq!(dialogs_src.matches(should_block).count(), 1);
    let seed_always_false = dialogs_src.replacen(
        should_block,
        "  func presentationControllerShouldDismiss(_: UIPresentationController) -> Bool { false }",
        1,
    );
    let (ok, out) = run("seed_always_false", &seed_always_false);
    assert!(
        !ok && out.contains("popover=auto must allow UIKit light-dismissal"),
        "W1 seed always-false must fail on popover=auto:\n{out}"
    );

    // W1 seed 2: unconditional true breaks closerequest, popover="manual", and .pageSheet Cancel.
    let seed_always_true = dialogs_src.replacen(
        should_block,
        "  func presentationControllerShouldDismiss(_: UIPresentationController) -> Bool { true }",
        1,
    );
    let (ok, out) = run("seed_always_true", &seed_always_true);
    assert!(
        !ok && out
            .contains("closedby=closerequest popover must refuse outside-tap light-dismissal")
            && out.contains("popover=manual must refuse outside-tap light-dismissal")
            && out.contains("pageSheet must keep returning false"),
        "W1 seed always-true must fail on closerequest, popover=manual, and pageSheet:\n{out}"
    );

    for (name, from, to, failure) in [
        (
            "no_watch",
            "self.row(id)?.closedby == 2",
            "false",
            "missing tap on presentation",
        ),
        (
            "any_closedby",
            "enabled ? configuredSheet?.containerView : nil",
            "configuredSheet?.containerView",
            "a closedby=closerequest pageSheet must not watch outside taps",
        ),
        (
            "stale_policy",
            "controller.watchOutside(row.closedby == 2)",
            "controller.watchOutside(true)",
            "changing closedby to none must remove the tap",
        ),
        (
            "stale_container",
            "if let tap = outsideTap { tap.view?.removeGestureRecognizer(tap) }",
            "",
            "the previous container still has the tap",
        ),
        (
            "every_touch",
            "touch.view?.isDescendant(of: sheet) == false",
            "sheet.window != nil",
            "a touch in the pageSheet must not count as a tap outside",
        ),
        (
            "alone",
            "other.view?.isDescendant(of: container) == true",
            "false",
            "the dimming view's tap must share the outside tap",
        ),
        (
            "window_tap",
            "other.view?.isDescendant(of: container) == true",
            "container.window != nil",
            "a window tap must not share the outside tap",
        ),
        (
            "double_tap",
            "(other as? UITapGestureRecognizer)?.numberOfTapsRequired == 1",
            "other is UITapGestureRecognizer",
            "a double tap must not share the outside tap",
        ),
    ] {
        assert_eq!(dialogs_src.matches(from).count(), 1, "{name}");
        let (ok, out) = run(&format!("seed_{name}"), &dialogs_src.replace(from, to));
        assert!(
            !ok && out.contains(failure),
            "{name} must fail on {failure}:\n{out}"
        );
    }

    // W1 seed: dropping presentationControllerWillDismiss leaves Close unposted at dismissal start.
    let will_block = "  func presentationControllerWillDismiss(_ presentation: UIPresentationController) {\n    let vc = presentation.presentedViewController\n    guard presentation is UIPopoverPresentationController, !hasActiveDismiss(vc),\n      vc.transitionCoordinator?.isInteractive != true,\n      let id = controllerIDs[ObjectIdentifier(vc)], pending?.1 != id, let target = detach(id)\n    else { return }\n    reportStack()\n    retire(target)\n  }";
    assert_eq!(dialogs_src.matches(will_block).count(), 1);
    let seed_no_will = dialogs_src.replacen(
        will_block,
        "  func presentationControllerWillDismiss(_: UIPresentationController) {}",
        1,
    );
    let (ok, out) = run("seed_no_will", &seed_no_will);
    assert!(
        !ok && out.contains("willDismiss must post Close immediately"),
        "W1 seed dropping willDismiss must fail:\n{out}"
    );

    // W1 seed: dropping retryPendingShows() + presentWaitingModals() stalls queued presentations.
    let did_block = "  func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {\n    reconcilePresented(report: true)\n    retryPendingShows()\n    #if NAVIGATION\n      host?.presentWaitingModals()\n    #endif\n  }";
    assert_eq!(dialogs_src.matches(did_block).count(), 1);
    let seed_no_drain = dialogs_src.replacen(
        did_block,
        "  func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {\n    reconcilePresented(report: true)\n  }",
        1,
    );
    let (ok, out) = run("seed_no_drain", &seed_no_drain);
    assert!(
        !ok && out.contains("presentWaitingModals") && out.contains("retryPendingShows"),
        "W1 seed dropping drain must fail:\n{out}"
    );

    Ok(())
}
