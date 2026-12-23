#![cfg(target_os = "macos")]

//! Automated iOS Simulator tests for whole-face `UIButton` measurement on symbol buttons
//! (`Button.swift`, `ButtonConfiguration.swift`, `ButtonSymbol.swift`, `ImageHost.swift`).
//! Verifies on real UIKit that:
//! 1. A `padding=0` shrink-to-fit symbol+text button (`clock.arrow.circlepath` at 12 pt + 13 pt
//!    wrapping caption) reports its true `UIButton.sizeThatFits` width (> naive 179 pt estimate),
//!    and lays out on a single line at that width without wrapping—even if measured while currently
//!    framed narrower and wrapped.
//! 2. Authored `padding` edges are subtracted from `sizeThatFits` so layout does not double-pad,
//!    while partial overrides preserve UIKit's automatic insets on unauthored edges and omitted
//!    padding/gap reports UIKit's automatic `sizeThatFits` verbatim.
//! 3. Unmounted buttons defer measurement until `didMoveToWindow()`, button-face sizes flush
//!    synchronously via `flushButtonFaceSizes()` (calling `take()` once), repeat unchanged updates
//!    emit zero duplicate reports, title edits re-report updated widths (both growing and
//!    shrinking), symbol removal or failure sends `(0, 0)` against the child's current source to
//!    clear stale layout width (without sending `(0, 0)` for a nonempty non-symbol image), and
//!    recycling resets `reportedFace`.
//! 4. P9: compiling `Button.swift` without `-D IMAGES` emits no `didMoveToWindow` override.
//! 5. Paired W1 negative controls fail on real UIKit.

use exact_apple_tool::simulator::Simulator;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn compile_swift(files: &[&Path], out_bin: &Path) {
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
    let mut args = vec![
        "swiftc".to_owned(),
        "-parse-as-library".to_owned(),
        "-sdk".to_owned(),
        sdk,
        "-target".to_owned(),
        triple.to_owned(),
        "-D".to_owned(),
        "IMAGES".to_owned(),
        "-D".to_owned(),
        "BUTTON".to_owned(),
    ];
    for f in files {
        args.push(f.to_str().unwrap().to_owned());
    }
    args.push("-o".to_owned());
    args.push(out_bin.to_str().unwrap().to_owned());
    let out = Command::new("xcrun")
        .args(&args)
        .output()
        .expect("run swiftc");
    assert!(
        out.status.success(),
        "swiftc failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

const BUTTON_FACE_HARNESS: &str = r##"
import Foundation
import UIKit

typealias SceneButtonBase = UIButton

enum SceneTable: UInt32 {
  case slop = 1, imagesource = 2, imagestyle = 3, textstyle = 4
}
enum SceneKind: UInt32 { case button = 3, text = 2, image = 4 }
enum SceneFlag {
  static let disabled: UInt32 = 1 << 0
  static let layoutRtl: UInt32 = 1 << 1
  static let imageLazy: UInt32 = 1 << 2
}
struct ExactSceneHeader { var session: UInt64 = 7; var revision: UInt64 = 1; var generation: UInt32 = 1 }
struct ExactSceneNode {
  var node: UInt32 = 0; var generation: UInt32 = 1; var kind: UInt32 = 3; var flags: UInt32 = 0
  var frame = CGRect.zero
  var x: CGFloat { frame.minX }
  var y: CGFloat { frame.minY }
}
struct ExactSceneSlop { var top: Float = 0; var left: Float = 0; var bottom: Float = 0; var right: Float = 0 }
struct ExactSceneImageSource { var kind: UInt32 = 0 }
struct ExactSceneImageStyle {
  var fit: UInt32 = 0; var tint: UInt32 = 0; var light: UInt32 = 0; var dark: UInt32 = 0; var extend: UInt32 = 0
}
struct ExactSceneTextStyle { var weight: UInt32 = 0 }
struct ExactSceneNaturalImageSize {
  var session: UInt64; var revision: UInt64; var node: UInt32; var generation: UInt32
  var width: Float; var height: Float; var source_offset: UInt32; var source_count: UInt32
}

func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var count = 0
  guard let ptr = read(&count), count > 0 else { return "" }
  return String(decoding: UnsafeBufferPointer(start: ptr, count: count), as: UTF8.self)
}
func packedControlColour(_ light: UInt32, _ dark: UInt32) -> UIColor { .label }
func listSymbolConfiguration(_ snapshot: Snapshot, _ id: UInt32) -> UIImage.SymbolConfiguration? { nil }

enum ImagePriority: Equatable { case visible, lookahead, behind }
func classifyImagePriority(frame: CGRect, contentRect: CGRect, inWindow: Bool) -> ImagePriority { .visible }
final class ImageLoader {
  var flights: [Int: Int] = [:]
  var priorityRebalancePending = false
  weak var landing: UIScrollView?
  var landingBounds = CGRect.zero
}
final class SceneImageView: UIView {
  var checks = 0
  var hasDeferredLazyLoad: Bool {
    checks += 1
    return false
  }
  var hasActiveImageInterest = false
  var recycledImage = false
  var listSymbol = false
  var preferredSymbolConfiguration: UIImage.SymbolConfiguration?
  var imageEdges: UInt32 = 0
  var loadedKind: UInt32 = 0
  func setImagePriority(_ p: ImagePriority) {}
  func resetRecycledImage() {}
  func configure(
    source: String, kind: UInt32, fit: UInt32, tint: UIColor?, label: String,
    loader: ImageLoader, initialSize: CGSize?, lazy: Bool, symbolFont: UIFont?,
    onNatural: @escaping (CGSize?) -> Void
  ) {}
}

func exact_images_snapshot_source(
  _ raw: UnsafeRawPointer?, _ id: UInt32, _ count: UnsafeMutablePointer<Int>?
) -> UnsafePointer<UInt8>? {
  guard let raw else { count?.pointee = 0; return nil }
  let snap = Unmanaged<Snapshot>.fromOpaque(raw).takeUnretainedValue()
  guard let bytes = snap.sourceBytes[id], !bytes.isEmpty else { count?.pointee = 0; return nil }
  count?.pointee = bytes.count
  return bytes.withUnsafeBufferPointer { $0.baseAddress }
}

@MainActor func exact_images_sizes(
  _ session: UnsafeMutableRawPointer?, _ rows: UnsafePointer<ExactSceneNaturalImageSize>?,
  _ count: Int, _ arena: UnsafePointer<UInt8>?, _ arenaCount: Int
) -> Bool {
  guard let session, let rows else { return true }
  let host = Unmanaged<SessionView>.fromOpaque(session).takeUnretainedValue()
  var batch: [(UInt32, UInt32, Float, Float, String)] = []
  for i in 0..<count {
    let r = rows[i]
    let src: String
    if let arena, r.source_count > 0, Int(r.source_offset + r.source_count) <= arenaCount {
      src = String(
        decoding: UnsafeBufferPointer(
          start: arena.advanced(by: Int(r.source_offset)), count: Int(r.source_count)),
        as: UTF8.self)
    } else {
      src = ""
    }
    batch.append((r.node, r.generation, r.width, r.height, src))
  }
  host.reportedBatches.append(batch)
  return true
}

final class Snapshot {
  var raw: UnsafeMutableRawPointer { Unmanaged.passUnretained(self).toOpaque() }
  var header = ExactSceneHeader()
  var nodes: [UInt32: ExactSceneNode] = [:]
  var childrenMap: [UInt32: [UInt32]] = [:]
  var titles: [UInt32: String] = [:]
  var fonts: [UInt32: UIFont] = [:]
  var faces: [UInt32: ButtonFaceOverride] = [:]
  var imageSources: [UInt32: ExactSceneImageSource] = [:]
  var sourceBytes: [UInt32: [UInt8]] = [:]

  func setSymbol(_ id: UInt32, gen: UInt32 = 1, source: String, font: UIFont? = nil) {
    nodes[id] = ExactSceneNode(node: id, generation: gen, kind: SceneKind.image.rawValue)
    imageSources[id] = ExactSceneImageSource(kind: 2)
    sourceBytes[id] = Array(source.utf8)
    fonts[id] = font
  }

  func subtree(_ roots: [UInt32]) -> [UInt32] {
    var out: [UInt32] = []
    for r in roots {
      out.append(r)
      out.append(contentsOf: childrenMap[r] ?? [])
    }
    return out
  }
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func parent(_ id: UInt32) -> Int64 { -1 }
  func pixelRect(_ box: CGRect, in parent: Int64) -> CGRect { box }
  func name(_ id: UInt32) -> String { "" }
  func font(_ id: UInt32) -> Float? { fonts[id].map { Float($0.pointSize) } }
  func buttonCaption(_ ids: [UInt32]) -> (first: UInt32?, title: String) {
    for id in ids.dropFirst() {
      if let title = titles[id] { return (id, title) }
    }
    return (nil, "")
  }
  func buttonTitleInk(_ caption: UInt32?, button: UInt32) -> (light: UInt32, dark: UInt32)? { nil }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .imagesource: return imageSources[id] as? T
    default: return nil
    }
  }
}

final class SessionView: UIView {
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(self).toOpaque() }
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var contentRect = CGRect(x: 0, y: 0, width: 402, height: 874)
  let imageLoader = ImageLoader()
  var pendingImageSizes: [UInt32: (ExactSceneNaturalImageSize, String)] = [:]
  var imageSizePosted = false
  var buttonFaceSizePending = false
  var flushingButtonFaceSizes = false
  var reportedBatches: [[(UInt32, UInt32, Float, Float, String)]] = []
  var takeCount = 0

  func platformFont(_ id: UInt32) -> UIFont {
    snapshot?.fonts[id] ?? .systemFont(ofSize: 17)
  }
  func symbolImage(_ key: String) -> UIImage? {
    UIImage(systemName: key, compatibleWith: traitCollection)
  }
  func controlFace(_ id: UInt32) { buttonFace(id, symbolUpdate: buttonSymbolUpdate) }
  func configureImageMountProbe(_ view: SceneImageView) {}
  func sessionError() -> String { "" }
  func refuse(_ msg: String) {}
  func take() { takeCount += 1 }
}

@MainActor func sceneButtonFace(_ s: Snapshot, _ id: UInt32) -> ButtonFaceOverride? { s.faces[id] }
// PRODUCTION_HOOKS_PLACEHOLDER

@main
@MainActor
struct ButtonFaceSizeMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
    let host = SessionView(frame: window.bounds)
    window.addSubview(host)
    window.isHidden = false
    let snap = host.snapshot!

    let prior = SessionView()
    let photo = SceneImageView()
    prior.views[1] = photo
    prior.imageLoader.flights[1] = 1
    prior.scheduleImagePriorityRebalance()
    check(prior.imageLoader.priorityRebalancePending, "active image reprioritization was skipped")
    prior.imageLoader.flights.removeAll()
    prior.scheduleImagePriorityRebalance()
    check(photo.checks == 0, "repeated scroll scanned a view before its pending update")

    // Case 1: padding=0, gap=4, font-size=12 clock.arrow.circlepath + 13.005pt wrapping caption.
    let btn1 = SceneButton(type: .system)
    btn1.host = host
    btn1.tag = 10
    host.views[10] = btn1
    snap.nodes[10] = ExactSceneNode(node: 10, generation: 1, kind: SceneKind.button.rawValue)
    snap.childrenMap[10] = [11, 12]
    snap.setSymbol(11, gen: 1, source: "clock.arrow.circlepath", font: .systemFont(ofSize: 12))
    snap.nodes[12] = ExactSceneNode(node: 12, generation: 1, kind: SceneKind.text.rawValue)
    snap.titles[12] = "Last full check 7 hours ago"
    snap.fonts[12] = .systemFont(ofSize: 13.005)
    snap.faces[10] = ButtonFaceOverride(
      style: 1, controlSize: 0, imagePlacement: 0, flags: 0x1F, imagePadding: 4,
      insetTop: 0, insetRight: 0, insetBottom: 0, insetLeft: 0,
      cornerStyle: 6, cornerRadius: 0, textAlign: 1, lineBreak: 2)

    // Configure before adding to window: must defer measurement until mounted in window.
    host.controlFace(10)
    check(host.pendingImageSizes.isEmpty, "unmounted button must defer face measurement until window mount")
    check(!host.buttonFaceSizePending, "unmounted button must not arm button-face flush")

    // Mounting into window triggers didMoveToWindow() -> queues exact UIKit face size.
    host.addSubview(btn1)
    check(host.buttonFaceSizePending, "didMoveToWindow must arm button-face flush for symbol button")
    let takesBefore = host.takeCount
    check(host.flushButtonFaceSizes(), "flushButtonFaceSizes must synchronously submit queued button face")
    check(host.takeCount == takesBefore + 1, "flushButtonFaceSizes must synchronously trigger take() once")
    check(!host.flushButtonFaceSizes(), "immediate repeat flushButtonFaceSizes must return false")
    check(host.takeCount == takesBefore + 1, "repeat empty flush must not trigger another take()")
    check(!host.buttonFaceSizePending, "flushButtonFaceSizes must clear pending flag")
    check(host.reportedBatches.count == 1 && host.reportedBatches[0].count == 1, "expected 1 face report batch")
    let report1 = host.reportedBatches[0][0]
    check(report1.0 == 11 && report1.1 == 1 && report1.4 == "clock.arrow.circlepath", "report must target symbol child")
    check(report1.2 > 180.0, "reported face width (\(report1.2)) must exceed naive 179pt estimate")

    // Frame button to reported width: must render on 1 single line (no wrapping).
    btn1.frame = CGRect(x: 16, y: 100, width: CGFloat(report1.2), height: max(20, CGFloat(report1.3)))
    btn1.layoutIfNeeded()
    let singleLineH = btn1.titleLabel?.frame.height ?? 0
    check(singleLineH > 10 && singleLineH < 22, "button at reported width \(report1.2) must stay single-line, got title height \(singleLineH)")

    // Frame button narrower (120pt -> wraps onto 2 lines), then verify measuredButtonFace still returns unwrapped width!
    btn1.frame = CGRect(x: 16, y: 100, width: 120, height: 60)
    btn1.layoutIfNeeded()
    let wrappedH = btn1.titleLabel?.frame.height ?? 0
    check(wrappedH > 26, "control sanity: 120pt width must wrap caption, got \(wrappedH)")
    let remeasured = host.measuredButtonFace(10, btn1)
    check(
      remeasured != nil && abs(Float(remeasured!.width) - report1.2) < 0.5,
      "measuredButtonFace on wrapped button must still return unwrapped width \(report1.2), got \(String(describing: remeasured))")

    // Unchanged repeat buttonFace must emit zero duplicate reports.
    host.controlFace(10)
    check(host.pendingImageSizes.isEmpty, "unchanged repeat buttonFace must not emit duplicate face report")

    // Title shrink must re-measure and report a narrower width.
    snap.titles[12] = "Sync"
    host.controlFace(10)
    check(host.flushButtonFaceSizes(), "shrunk title must report updated face")
    let shrunk = host.reportedBatches.last![0]
    check(shrunk.2 < report1.2 - 80.0, "shrunk title width \(shrunk.2) must be much narrower than \(report1.2)")

    // Case 2: symbol removal (empty source, kind=0) must queue (0, 0) against the child's current source to clear stale face.
    snap.imageSources[11] = ExactSceneImageSource(kind: 0)
    snap.sourceBytes[11] = []
    host.controlFace(10)
    check(host.flushButtonFaceSizes(), "removing symbol must flush clearing (0, 0) report")
    let clearEmpty = host.reportedBatches.last![0]
    check(
      clearEmpty.0 == 11 && clearEmpty.1 == 1 && clearEmpty.2 == 0 && clearEmpty.3 == 0 && clearEmpty.4 == "",
      "removing symbol must send (0, 0) with empty source, got \(clearEmpty)")

    // Case 3: failed/unresolvable symbol (kind=2) must also clear a previously reported face.
    snap.setSymbol(11, gen: 2, source: "clock.arrow.circlepath", font: .systemFont(ofSize: 12))
    host.controlFace(10)
    check(host.flushButtonFaceSizes(), "restoring symbol must report face again")
    snap.setSymbol(11, gen: 2, source: "not.a.real.symbol.name", font: .systemFont(ofSize: 12))
    host.controlFace(10)
    check(host.flushButtonFaceSizes(), "failed symbol must flush clearing (0, 0) report")
    let clearFailed = host.reportedBatches.last![0]
    check(
      clearFailed.0 == 11 && clearFailed.1 == 2 && clearFailed.2 == 0 && clearFailed.3 == 0
        && clearFailed.4 == "not.a.real.symbol.name",
      "failed symbol must send (0, 0) with current generation and source, got \(clearFailed)")

    // Case 4: switching symbol child to a nonempty non-symbol image (kind=0) must NOT send (0, 0).
    snap.setSymbol(11, gen: 3, source: "clock.arrow.circlepath", font: .systemFont(ofSize: 12))
    host.controlFace(10)
    check(host.flushButtonFaceSizes(), "symbol before bitmap switch must report face")
    snap.imageSources[11] = ExactSceneImageSource(kind: 0)
    snap.sourceBytes[11] = Array("https://example.com/icon.png".utf8)
    host.controlFace(10)
    check(host.pendingImageSizes.isEmpty, "switching to nonempty non-symbol must not queue (0, 0) face clear")

    // Case 4b: recycled node number with a newer generation must NOT receive a stale clear from an
    // off-window button returning via didMoveToWindow().
    snap.setSymbol(11, gen: 4, source: "clock.arrow.circlepath", font: .systemFont(ofSize: 12))
    host.controlFace(10)
    check(host.flushButtonFaceSizes(), "symbol at generation 4 must report face")
    btn1.removeFromSuperview()
    snap.imageSources[11] = ExactSceneImageSource(kind: 0)
    snap.sourceBytes[11] = []
    host.controlFace(10) // off-window: clears symbol from button, defers reportButtonFace to didMoveToWindow
    // Node number 11 is now reused by a new mount (generation 5) with a symbol source.
    snap.setSymbol(11, gen: 5, source: "star.fill", font: .systemFont(ofSize: 12))
    host.addSubview(btn1)
    check(
      host.pendingImageSizes[11] == nil,
      "stale generation clear must not overwrite or refuse a recycled node number at a newer generation")

    // Case 5: authored padding=16 on all 4 edges -> subtracts 32pt horizontal & 32pt vertical (no double padding).
    let btn2 = SceneButton(type: .system)
    btn2.host = host
    btn2.tag = 20
    host.views[20] = btn2
    snap.nodes[20] = ExactSceneNode(node: 20, generation: 1, kind: SceneKind.button.rawValue)
    snap.childrenMap[20] = [21, 22]
    snap.setSymbol(21, gen: 1, source: "clock.arrow.circlepath", font: .systemFont(ofSize: 12))
    snap.nodes[22] = ExactSceneNode(node: 22, generation: 1, kind: SceneKind.text.rawValue)
    snap.titles[22] = "Refresh"
    snap.fonts[22] = .systemFont(ofSize: 15)
    snap.faces[20] = ButtonFaceOverride(
      style: 6, controlSize: 0, imagePlacement: 0, flags: 0x0F, imagePadding: 0,
      insetTop: 16, insetRight: 16, insetBottom: 16, insetLeft: 16)
    host.addSubview(btn2)
    host.controlFace(20)
    check(host.flushButtonFaceSizes(), "padded symbol button must report content box")
    let padReport = host.reportedBatches.last![0]
    let fullFit2 = btn2.sizeThatFits(CGSize(width: 4096, height: 4096))
    check(
      abs((CGFloat(padReport.2) + 32.0) - fullFit2.width) <= 1.0
        && abs((CGFloat(padReport.3) + 32.0) - fullFit2.height) <= 1.0,
      "authored padding must be subtracted once so content+padding equals sizeThatFits (reported=\(padReport.2)x\(padReport.3), fit=\(fullFit2))")

    // Case 6: glass style (style=9) with authored padding=0 vs padding=16 -> verifies UIKit honors
    // custom contentInsets on glass configurations and subtracting authored padding leaves exact fit.
    btn2.reportedFace = nil
    snap.faces[20] = ButtonFaceOverride(
      style: 9, controlSize: 0, imagePlacement: 0, flags: 0x0F, imagePadding: 0,
      insetTop: 0, insetRight: 0, insetBottom: 0, insetLeft: 0)
    host.controlFace(20)
    check(host.flushButtonFaceSizes(), "glass zero-padded symbol button must report face")
    let glassZeroFit = btn2.sizeThatFits(CGSize(width: 4096, height: 4096))
    btn2.reportedFace = nil
    snap.faces[20] = ButtonFaceOverride(
      style: 9, controlSize: 0, imagePlacement: 0, flags: 0x0F, imagePadding: 0,
      insetTop: 16, insetRight: 16, insetBottom: 16, insetLeft: 16)
    host.controlFace(20)
    check(host.flushButtonFaceSizes(), "glass padded symbol button must report content box")
    let glassReport = host.reportedBatches.last![0]
    let fullFitGlass = btn2.sizeThatFits(CGSize(width: 4096, height: 4096))
    check(
      fullFitGlass.width >= glassZeroFit.width + 30.0
        && abs((CGFloat(glassReport.2) + 32.0) - fullFitGlass.width) <= 1.0
        && abs(CGFloat(glassReport.2) - glassZeroFit.width) <= 1.5,
      "glass style with authored padding=16 must match zero-padded content box (zero=\(glassZeroFit), padded=\(fullFitGlass), reported=\(glassReport.2)x\(glassReport.3))")

    // Case 7: partial padding-left=20 only -> subtracts only 20pt from width, preserves automatic trailing/top/bottom.
    snap.faces[20] = ButtonFaceOverride(
      style: 6, controlSize: 0, imagePlacement: 0, flags: 0x08, imagePadding: 0,
      insetTop: 0, insetRight: 0, insetBottom: 0, insetLeft: 20)
    host.controlFace(20)
    check(host.flushButtonFaceSizes(), "partial padded button must report updated content box")
    let partialReport = host.reportedBatches.last![0]
    let fullFitPartial = btn2.sizeThatFits(CGSize(width: 4096, height: 4096))
    check(
      abs((CGFloat(partialReport.2) + 20.0) - fullFitPartial.width) <= 1.0
        && abs(CGFloat(partialReport.3) - fullFitPartial.height) <= 1.0,
      "partial padding-left=20 must subtract only 20pt horizontally and 0pt vertically (reported=\(partialReport.2)x\(partialReport.3), fit=\(fullFitPartial))")

    // Case 8: omitted padding and omitted gap (100% UIKit automatic defaults) -> reports fit verbatim.
    snap.faces.removeValue(forKey: 20)
    host.controlFace(20)
    check(host.flushButtonFaceSizes(), "automatic default symbol button must report full UIKit sizeThatFits")
    let autoReport = host.reportedBatches.last![0]
    let fullFitAuto = btn2.sizeThatFits(CGSize(width: 4096, height: 4096))
    check(
      abs(CGFloat(autoReport.2) - fullFitAuto.width) <= 1.0
        && abs(CGFloat(autoReport.3) - fullFitAuto.height) <= 1.0,
      "omitted padding/gap must report UIKit automatic sizeThatFits verbatim (reported=\(autoReport.2)x\(autoReport.3), fit=\(fullFitAuto))")

    // Case 9: recycle clears reportedFace so reused button reports again cleanly.
    host.resetRecycledButton(btn2)
    check(btn2.reportedFace == nil, "resetRecycledButton must clear reportedFace")
    host.controlFace(20)
    check(host.flushButtonFaceSizes(), "reused recycled button must report its face again")

    print("PASS: all iOS UIButton whole-face sizing invariants verified")
  }
}
"##;

fn extract_production_button_hooks(root: &Path) -> String {
    let hooks_src = fs::read_to_string(root.join("apple/tool/src/build/swift_hooks.rs")).unwrap();
    let needle = "@MainActor @inline(__always) func buttonSymbolIdentityHook(";
    let start = hooks_src
        .find(needle)
        .expect("buttonSymbolIdentityHook in swift_hooks.rs");
    let rest = &hooks_src[start..];
    let end = rest
        .find("\"\n            ];")
        .expect("end of button hooks literal in swift_hooks.rs");
    rest[..end]
        .replace("\\n\\\n                 ", "\n")
        .replace("\\n", "\n")
}

#[test]
fn p9_button_without_images_omits_did_move_to_window_and_hooks_match() {
    let root = repo_root();
    let hooks = extract_production_button_hooks(&root);
    assert!(
        hooks.contains("func buttonSymbolIdentityHook(")
            && hooks.contains("func queueButtonFaceSizeHook("),
        "extracted production hooks incomplete:\n{hooks}"
    );

    let tmp = tempfile::tempdir().unwrap();
    let stub = tmp.path().join("Stub.swift");
    fs::write(
        &stub,
        r#"
import UIKit
typealias SceneButtonBase = UIButton
struct ExactSceneSlop { var top: Float; var left: Float; var bottom: Float; var right: Float }
struct ExactSceneNode { var flags: UInt32 }
enum SceneTable: UInt32 { case slop = 1 }
enum SceneFlag { static let layoutRtl: UInt32 = 1 }
final class Snapshot {
  func subtree(_ ids: [UInt32]) -> [UInt32] { ids }
  func row<T>(_ id: UInt32, _ t: SceneTable) -> T? { nil }
  func node(_ id: UInt32) -> ExactSceneNode? { nil }
  func buttonCaption(_ ids: [UInt32]) -> (first: UInt32?, title: String) { (nil, "") }
  func font(_ id: UInt32) -> Float? { nil }
  func buttonTitleInk(_ c: UInt32?, button: UInt32) -> (light: UInt32, dark: UInt32)? { nil }
}
final class SessionView: UIView {
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  func controlFace(_ id: UInt32) {}
  func platformFont(_ id: UInt32) -> UIFont { .systemFont(ofSize: 17) }
}
func packedControlColour(_ light: UInt32, _ dark: UInt32) -> UIColor { .label }
"#,
    )
    .unwrap();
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
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    let target = format!("{arch}-apple-ios17.0-simulator");
    let cfg_path = root.join("apple/glass/ButtonConfiguration.swift");

    let emit_symbols = |name: &str, button_path: &Path| -> String {
        let obj = tmp.path().join(format!("{name}.o"));
        let out = Command::new("xcrun")
            .args([
                "swiftc",
                "-parse-as-library",
                "-emit-object",
                "-Osize",
                "-whole-module-optimization",
                "-sdk",
                &sdk,
                "-target",
                &target,
                button_path.to_str().unwrap(),
                cfg_path.to_str().unwrap(),
                stub.to_str().unwrap(),
                "-o",
                obj.to_str().unwrap(),
            ])
            .output()
            .expect("swiftc no-images Button.swift");
        assert!(
            out.status.success(),
            "swiftc no-images ({name}) failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let nm = Command::new("nm")
            .args(["-m", obj.to_str().unwrap()])
            .output()
            .expect("nm");
        assert!(nm.status.success(), "nm failed");
        String::from_utf8_lossy(&nm.stdout).into_owned()
    };

    // Control: production Button.swift without -D IMAGES omits didMoveToWindow.
    let button_src = fs::read_to_string(root.join("apple/swift/Button.swift")).unwrap();
    let symbols = emit_symbols("prod", &root.join("apple/swift/Button.swift"));
    assert!(
        !symbols.contains("didMoveToWindow"),
        "P9 violated: Button.swift without IMAGES must not emit didMoveToWindow:\n{symbols}"
    );

    // W1 seed: an unguarded didMoveToWindow override must be caught by nm.
    let anchor = "  var faceSignature: ButtonFaceSignature?";
    assert_eq!(button_src.matches(anchor).count(), 1);
    let seeded_path = tmp.path().join("SeededButton.swift");
    fs::write(
        &seeded_path,
        button_src.replacen(
            anchor,
            "  override func didMoveToWindow() { super.didMoveToWindow() }\n  var faceSignature: ButtonFaceSignature?",
            1,
        ),
    )
    .unwrap();
    let seeded_symbols = emit_symbols("seeded", &seeded_path);
    assert!(
        seeded_symbols.contains("didMoveToWindow"),
        "W1 P9 seed must emit didMoveToWindow in nm output:\n{seeded_symbols}"
    );
}

#[test]
#[ignore = "runs production and seeded button face sizing probes on an owned ephemeral iOS simulator"]
fn ios_button_face_sizing_and_w1_negative_controls() -> exact_apple_tool::Result<()> {
    let sim = Simulator::fresh_named("button-face-size")?;
    let root = repo_root();
    let button_src = fs::read_to_string(root.join("apple/swift/Button.swift")).unwrap();
    let host_src = fs::read_to_string(root.join("apple/swift/ImageHost.swift")).unwrap();
    let cfg_path = root.join("apple/glass/ButtonConfiguration.swift");
    let sym_path = root.join("apple/image-pipeline/ButtonSymbol.swift");
    let tmp = tempfile::tempdir().unwrap();
    let harness_path = tmp.path().join("Harness.swift");
    let hooks = extract_production_button_hooks(&root);
    fs::write(
        &harness_path,
        BUTTON_FACE_HARNESS.replacen("// PRODUCTION_HOOKS_PLACEHOLDER", &hooks, 1),
    )
    .unwrap();

    let run = |name: &str, btn_src: &str, img_host_src: &str| -> (bool, String) {
        let btn_path = tmp.path().join(format!("{name}_Button.swift"));
        let host_path = tmp.path().join(format!("{name}_ImageHost.swift"));
        let bin_path = tmp.path().join(name);
        fs::write(&btn_path, btn_src).unwrap();
        fs::write(&host_path, img_host_src).unwrap();
        compile_swift(
            &[&btn_path, &cfg_path, &sym_path, &host_path, &harness_path],
            &bin_path,
        );
        let out = Command::new("xcrun")
            .args(["simctl", "spawn", &sim.id, bin_path.to_str().unwrap()])
            .output()
            .expect("simctl spawn");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.success(), combined)
    };

    // Control: production Button.swift + ImageHost.swift must pass every invariant.
    let (ok, out) = run("control", &button_src, &host_src);
    assert!(ok, "production Button.swift failed:\n{out}");

    // W1 seed 1: dropping reportButtonFace from didMoveToWindow fails window-mount reporting.
    let mount_call = "if host.views[id] === self { host.reportButtonFace(id, self) }";
    assert_eq!(button_src.matches(mount_call).count(), 1);
    let seed_no_mount = button_src.replacen(mount_call, "", 1);
    let (ok, out) = run("seed_no_mount", &seed_no_mount, &host_src);
    assert!(
        !ok && out.contains("didMoveToWindow must arm button-face flush"),
        "W1 seed dropping didMoveToWindow report must fail:\n{out}"
    );

    // W1 seed 2: omitting authored-inset subtraction causes double padding.
    let inset_check = "if let face = sceneButtonFace(snapshot, id) {";
    assert_eq!(button_src.matches(inset_check).count(), 1);
    let seed_double_pad = button_src.replacen(
        inset_check,
        "if false, let face = sceneButtonFace(snapshot, id) {",
        1,
    );
    let (ok, out) = run("seed_double_pad", &seed_double_pad, &host_src);
    assert!(
        !ok && out.contains("authored padding must be subtracted once"),
        "W1 seed omitting inset subtraction must fail:\n{out}"
    );

    // W1 seed 3: dropping the nil clearing report leaves a stale face after symbol removal.
    let clear_call =
        "queueButtonFaceSizeHook(self, previous.node, previous.generation, previous.source, nil)";
    assert_eq!(button_src.matches(clear_call).count(), 2);
    let seed_no_clear = button_src.replacen(clear_call, "", 1);
    let (ok, out) = run("seed_no_clear", &seed_no_clear, &host_src);
    assert!(
        !ok && out.contains("removing symbol must flush clearing (0, 0) report"),
        "W1 seed dropping clearing report must fail:\n{out}"
    );

    // W1 seed 4: omitting the generation match in reportButtonFaceSize lets an off-window clear
    // clobber a recycled node number at a newer generation.
    let gen_guard = "guard snapshot.node(node)?.generation == gen else { return }\n    let current = currentImageSource(snapshot, node)\n    let isSymbol = (snapshot.row(node, .imagesource) as ExactSceneImageSource?)?.kind == 2\n    if current.isEmpty || isSymbol {\n      queueImageSize(h.session, h.revision, node, gen, current, .zero, buttonFace: true)\n    }";
    assert_eq!(host_src.matches(gen_guard).count(), 1);
    let seed_stale_gen = host_src.replacen(
        gen_guard,
        "guard let child = snapshot.node(node) else { return }\n    let current = currentImageSource(snapshot, node)\n    let isSymbol = (snapshot.row(node, .imagesource) as ExactSceneImageSource?)?.kind == 2\n    if current.isEmpty || isSymbol {\n      queueImageSize(h.session, h.revision, node, child.generation, current, .zero, buttonFace: true)\n    }",
        1,
    );
    let (ok, out) = run("seed_stale_gen", &button_src, &seed_stale_gen);
    assert!(
        !ok && out.contains("stale generation clear must not overwrite"),
        "W1 seed dropping generation check must fail:\n{out}"
    );

    Ok(())
}
