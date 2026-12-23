#![cfg(target_os = "macos")]

//! Run the optional UIKit presenters together on Mac Catalyst with generated scene readers.

use std::fs;
use std::path::Path;
use std::process::Command;

fn compile(command: &mut Command) {
    let result = command.output().expect("run swiftc");
    assert!(
        result.status.success(),
        "swiftc failed:\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn apple_host_hot_path_parity_and_edge_cases() {
    let root = exact_apple_tool::root().join("apple");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();

    let (c_header, swift_scene) = exact_scene_images::VECTORS_ADMISSION_HEADERS;
    let header_path = dir.join("Scene.h");
    let scene_swift_path = dir.join("Scene.swift");
    let shadow_path = dir.join("ShadowWire.swift");
    fs::write(&shadow_path, exact_scene::SHADOW_SWIFT).expect("write ShadowWire.swift");
    let harness_path = dir.join("ParityMain.swift");
    fs::write(&header_path, c_header).expect("write Scene.h");
    fs::write(&scene_swift_path, swift_scene).expect("write Scene.swift");
    fs::write(&harness_path, PARITY_HARNESS).expect("write ParityMain.swift");

    let sdk_out = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .expect("xcrun --show-sdk-path");
    assert!(sdk_out.status.success(), "xcrun sdk path failed");
    let sdk = String::from_utf8(sdk_out.stdout).unwrap().trim().to_owned();
    let ios_support = Path::new(&sdk).join("System/iOSSupport");
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        other => other,
    };
    let swiftc = || {
        let mut cmd = Command::new("xcrun");
        cmd.args(["swiftc", "-O", "-parse-as-library", "-sdk", &sdk, "-target"])
            .arg(format!("{arch}-apple-ios26.0-macabi"))
            .arg("-Fsystem")
            .arg(ios_support.join("System/Library/Frameworks"))
            .arg("-L")
            .arg(ios_support.join("usr/lib"));
        cmd
    };

    let vec_obj = dir.join("ExactVectors.o");
    compile(
        swiftc()
            .args([
                "-whole-module-optimization",
                "-module-name",
                "ExactVectors",
                "-emit-module",
                "-emit-object",
                "-emit-module-path",
            ])
            .arg(dir.join("ExactVectors.swiftmodule"))
            .arg("-o")
            .arg(&vec_obj)
            .arg(root.join("vectors/swift/VectorRecord.swift"))
            .arg(root.join("vectors/swift/VectorView.swift")),
    );

    let bin = dir.join("hot_path_parity");
    compile(
        swiftc()
            .arg("-I")
            .arg(dir)
            .args(["-DBOX_PAINT", "-import-objc-header"])
            .arg(&header_path)
            .arg("-o")
            .arg(&bin)
            .arg(&shadow_path)
            .arg(&scene_swift_path)
            .arg(root.join("swift/Style.swift"))
            .arg(root.join("list-placement/ListPlacement.swift"))
            .arg(root.join("list-placement/AppliedPlacement.swift"))
            .arg(root.join("scroll-edge/ScrollEdgeHost.swift"))
            .arg(root.join("border/BorderPatterns.swift"))
            .arg(root.join("shadow/BoxShadowHost.swift"))
            .arg(root.join("motion/ShadowKeyframes.swift"))
            .arg(root.join("vectors/Host.swift"))
            .arg(&harness_path)
            .arg(&vec_obj),
    );

    let run = Command::new(&bin).output().expect("run parity harness");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success() && stdout.contains("HOT_PATH_PARITY_OK"),
        "parity harness failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

const PARITY_HARNESS: &str = r#"
import ExactVectors
import Foundation
import QuartzCore
import UIKit

typealias SceneScrollBase = UIScrollView
typealias SceneControlBase = UIControl
func isSceneScrollSurface(_ view: UIView) -> Bool { view is SceneScroll }
func isVectorViewHook(_ host: SessionView, _ view: UIView) -> Bool { view is SceneVectorView }
func hasGestureBridge(_ view: UIView) -> Bool { false }
extension SceneBox {
  func refreshScopedPaint(after _: UITraitCollection?) {}
}

struct SnapshotHeader {
  let session: UInt64 = 1
  let generation: UInt32 = 1
  let revision: UInt64 = 1
}

@MainActor func exact_snapshot_side_text(
  _ raw: UnsafeMutableRawPointer?, _ table: UInt32, _ key: UInt64,
  _ outLen: UnsafeMutablePointer<UInt32>?
) -> UnsafePointer<UInt8>? {
  guard let raw, table == SceneTable.boxshadow.rawValue,
    let data = Unmanaged<Snapshot>.fromOpaque(raw).takeUnretainedValue().sideTexts[key]
  else { return nil }
  outLen?.pointee = UInt32(data.length)
  return data.bytes.assumingMemoryBound(to: UInt8.self)
}

@MainActor func stringBytes(
  _ fetch: (UnsafeMutablePointer<UInt32>) -> UnsafePointer<UInt8>?
) -> String {
  var len: UInt32 = 0
  guard let ptr = fetch(&len), len > 0 else { return "" }
  return String(decoding: UnsafeBufferPointer(start: ptr, count: Int(len)), as: UTF8.self)
}

@MainActor func exact_session_placed(
  _ session: UnsafeMutableRawPointer, _ identity: UInt64, _ generation: UInt32,
  _ target: UnsafePointer<ExactSceneTarget>, _ sequence: UInt32, _ epoch: UInt32, _ run: UInt32,
  _ applied: Double, _ offset: Double, _ cancelled: Bool
) -> Bool {
  let host = Unmanaged<SessionView>.fromOpaque(session).takeUnretainedValue()
  host.answers.append((target.pointee.node, offset, cancelled))
  return true
}

@MainActor func mainAxis(_ scroll: UIScrollView) -> (offset: Double, maximum: Double) {
  let inset = scroll.adjustedContentInset
  let offset = Double(scroll.contentOffset.y + inset.top)
  let maximum = max(
    0, Double(scroll.contentSize.height - scroll.bounds.height + inset.top + inset.bottom))
  return (offset, maximum)
}

final class Snapshot {
  var raw: UnsafeMutableRawPointer { Unmanaged.passUnretained(self).toOpaque() }
  var sideTexts: [UInt64: NSData] = [:]
  let header = SnapshotHeader()
  var nodes: [UInt32: ExactSceneNode] = [:]
  var parents: [UInt32: Int64] = [:]
  var subtrees: [UInt32: [UInt32]] = [:]
  var clips: [UInt32: ExactSceneClipRect] = [:]
  var paints: [UInt32: ExactScenePaint] = [:]
  var pattern: ExactSceneBorderPattern?
  var placements: [UInt32: ExactSceneScrollPlacement] = [:]
  var scrollEdges: [UInt32: ExactSceneScrollEdge] = [:]
  var boxShadows: [UInt32: ExactSceneBoxShadow] = [:]
  var vectorPaints: [UInt32: ExactSceneVectorPaint] = [:]
  var subtreeCalls = 0
  var shadowReads = 0

  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func node(_ id: Int64) -> ExactSceneNode? { id >= 0 ? nodes[UInt32(id)] : nil }
  func parent(_ id: UInt32) -> Int64 { parents[id] ?? -1 }
  func children(_ id: UInt32) -> [UInt32] { [] }
  func subtree(_ ids: [UInt32]) -> [UInt32] {
    subtreeCalls += 1
    var out: [UInt32] = []
    for id in ids { out.append(contentsOf: subtrees[id] ?? [id]) }
    return out
  }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .cliprect: return clips[id] as? T
    case .paint: return paints[id] as? T
    case .borderpattern: return pattern?.node == id ? pattern as? T : nil
    case .scrollplacement: return placements[id] as? T
    case .scrolledge: return scrollEdges[id] as? T
    case .boxshadow:
      shadowReads += 1
      return boxShadows[id] as? T
    case .vectorpaint: return vectorPaints[id] as? T
    default: return nil
    }
  }
}

final class SessionView: UIView {
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(self).toOpaque() }
  var answers: [(node: UInt32, offset: Double, cancelled: Bool)] = []
  struct Report { let interactive: Bool }
  var reports = (pending: [UInt32: Report](), applying: false)
  func flushReports(finishedOnly: Bool) { fatalError("no queued scroll reports") }
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var layers: [UInt32: CALayer] = [:]
  var paintCache: [ObjectIdentifier: LayerPaint] = [:]
  var inkCache: [UInt64: UIColor] = [:]
  var paintOrderNodes = Set<UInt32>()
  var vectorCatalogue: VectorCatalogue?
  func placement(_ id: UInt32) -> (UIView, CGRect)? {
    snapshot?.node(id).map { (self, $0.frame) }
  }
  func takePooledLayer() -> CALayer? { nil }
  func poolRemovedLayer(_ layer: CALayer) { layer.removeFromSuperlayer() }
  func frameLayer(_ layer: CALayer, _ rect: CGRect) { layer.frame = rect }
  func placeLayer(_ layer: CALayer, below upper: CALayer, in parent: CALayer) {
    guard
      layer.superlayer !== parent
        || parent.sublayers.flatMap({ s in
          s.firstIndex(of: upper).map { $0 > 0 && s[$0 - 1] === layer }
        }) != true
    else { return }
    parent.insertSublayer(layer, below: upper)
  }
  func sessionError() -> String { "err" }
  func refuse(_ message: String) { fatalError(message) }
  func take() {}
}

struct WireWriter {
  var bytes: [UInt8] = []
  mutating func u8(_ v: UInt8) { bytes.append(v) }
  mutating func u16(_ v: UInt16) {
    bytes.append(UInt8(v & 0xff))
    bytes.append(UInt8((v >> 8) & 0xff))
  }
  mutating func u32(_ v: UInt32) {
    bytes.append(UInt8(v & 0xff))
    bytes.append(UInt8((v >> 8) & 0xff))
    bytes.append(UInt8((v >> 16) & 0xff))
    bytes.append(UInt8((v >> 24) & 0xff))
  }
  mutating func f(_ v: Float) { u32(v.bitPattern) }
}

func require(_ cond: Bool, _ msg: String) {
  if !cond {
    fputs("FAIL: \(msg)\n", stderr)
    exit(1)
  }
}

func makeShadowWire(
  _ specs: [(
    inset: Bool, ox: Float, oy: Float, blur: Float, spread: Float, light: UInt32, dark: UInt32
  )]
) -> NSData {
  var w = WireWriter()
  w.bytes.append(contentsOf: ShadowWire.magic)
  w.u8(ShadowWire.version)
  w.u8(UInt8(specs.count))
  for s in specs {
    w.u8(s.inset ? ShadowWire.flagInset : 0)
    w.f(s.ox)
    w.f(s.oy)
    w.f(s.blur)
    w.f(s.spread)
    w.u32(s.light)
    w.u32(s.dark)
  }
  return Data(w.bytes).base64EncodedData() as NSData
}

func encodeTestVector(
  dashed: Bool, rows: Int, capRaw: UInt8 = 1, joinRaw: UInt8 = 2, lineEnd: Float = 10
) -> Data {
  var w = WireWriter()
  w.u8(1)
  w.u8(5)
  w.u16(3)
  w.u16(UInt16(rows))
  w.f(0)
  w.f(0)
  w.f(24)
  w.f(24)
  // A line and a cubic share one closed path.
  w.u16(0xffff)
  w.u8(1)
  w.u8(8 | (dashed ? 16 : 0))
  w.u8(rows > 0 ? 4 : 1)
  if rows > 0 { w.u16(0) }
  w.u8(3)
  w.u32(0x1122_33ff)
  w.u32(0xddee_ff80)
  w.f(2.0)
  w.u8(capRaw)
  w.u8(joinRaw)
  w.f(4.0)
  if dashed {
    w.u8(2)
    w.f(4)
    w.f(2)
    w.f(1)
  }
  w.u16(4)
  w.u8(0)
  w.u8(1)
  w.u8(2)
  w.u8(3)
  w.f(2)
  w.f(2)
  w.f(lineEnd)
  w.f(2)
  w.f(14)
  w.f(6)
  w.f(18)
  w.f(10)
  w.f(20)
  w.f(20)
  // Square corners.
  w.u16(0xffff)
  w.u8(3)
  w.u8(0)
  w.u8(2)
  w.u32(0x4455_66ff)
  w.f(1)
  w.f(2)
  w.f(10)
  w.f(12)
  w.f(0)
  w.f(0)
  // Ellipse.
  w.u16(0xffff)
  w.u8(2)
  w.u8(0)
  w.u8(1)
  w.f(12)
  w.f(12)
  w.f(6)
  w.f(4)
  for r in 0..<rows {
    w.u32(UInt32(r + 1))
    w.u8(0)
  }
  return Data(w.bytes)
}

final class MeasuredScroll: UIScrollView {
  var edgeReads = 0
  var insetReads = 0
  override var topEdgeEffect: UIScrollEdgeEffect {
    edgeReads += 1
    return super.topEdgeEffect
  }
  override var adjustedContentInset: UIEdgeInsets {
    insetReads += 1
    return super.adjustedContentInset
  }
}

@MainActor func testListPlacement() {
  let host = SessionView()
  let snap = host.snapshot!

  host.noteListPlacements([1, 2, 3])
  host.applyListPlacements()
  require(host.answers.isEmpty, "idle list placement must answer nothing")

  // Placement order must be independent of registration order.
  let ids: [UInt32] = [40, 10, 30, 20]
  for id in ids {
    let s = MeasuredScroll(frame: CGRect(x: 0, y: 0, width: 320, height: 200))
    s.tag = Int(id)
    s.contentSize = CGSize(width: 320, height: 1000)
    host.views[id] = s
    var n = ExactSceneNode()
    n.generation = 1
    snap.nodes[id] = n
    snap.placements[id] = ExactSceneScrollPlacement(
      node: id, sequence: 1, input_epoch: 0, kind: 0, run: 1, total: 0)
  }
  host.noteListPlacements(ids)
  host.applyListPlacements()
  require(host.answers.map(\.node) == [10, 20, 30, 40], "sorted node order violated")
  for id in ids {
    let s = host.views[id] as! UIScrollView
    require(s.contentOffset.y == 800, "end placement offset mismatch for \(id)")
  }

  let beforeRepeat = host.answers.count
  host.applyListPlacements()
  require(host.answers.count == beforeRepeat, "already-applied sequence re-answered")

  // Reusing one node must preserve the gesture on its neighbour.
  let scroll30 = host.views[30] as! MeasuredScroll
  host.beginListGesture(scroll30)  // epoch becomes 1
  snap.nodes[20]?.generation = 2
  snap.placements[20] = ExactSceneScrollPlacement(
    node: 20, sequence: 1, input_epoch: 0, kind: 1, run: 2, total: 35)
  host.noteListPlacements([20])
  let scroll20 = host.views[20] as! UIScrollView
  scroll20.contentOffset.y = 100
  host.applyListPlacements()
  require(scroll20.contentOffset.y == 135, "bumped generation must accept fresh sequence 1")

  // A drag supersedes an earlier end placement.
  scroll30.contentOffset.y = 123
  snap.placements[30] = ExactSceneScrollPlacement(
    node: 30, sequence: 2, input_epoch: 0, kind: 0, run: 3, total: 0)
  host.noteListPlacements([30])
  scroll30.insetReads = 0
  host.applyListPlacements()
  require(scroll30.insetReads == 1, "a cancelled placement needs only the observed offset")
  require(scroll30.contentOffset.y == 123, "cancelled stale request must not move offset")
  require(
    host.answers.last?.node == 30 && host.answers.last?.cancelled == true
      && host.answers.last?.offset == 123, "stale cancel missing")
}

@MainActor func testScrollEdgeHost() {
  let host = SessionView()
  let snap = host.snapshot!

  let scrollA = MeasuredScroll(frame: CGRect(x: 0, y: 0, width: 320, height: 400))
  let textView = UITextView(frame: CGRect(x: 0, y: 0, width: 320, height: 100))
  let plain = UIView(frame: .zero)
  host.views[1] = scrollA
  host.views[2] = textView
  host.views[3] = plain

  // Non-scroll views and UITextView must never be tracked.
  snap.scrollEdges[2] = ExactSceneScrollEdge(node: 2, effect: 2, soft: 0, hard: 0, hidden: 0)
  ScrollEdgeHost.sync(2, on: host)
  ScrollEdgeHost.sync(3, on: host)
  require(ScrollEdgeHost.attached(to: host) == nil, "non-scroll sync must not attach host")

  // Logical start overrides the physical left side only in left-to-right layout.
  scrollA.semanticContentAttribute = .forceLeftToRight
  snap.scrollEdges[1] = ExactSceneScrollEdge(node: 1, effect: 0, soft: 16, hard: 8, hidden: 32)
  ScrollEdgeHost.sync(1, on: host)
  let reads = scrollA.edgeReads
  ScrollEdgeHost.sync(1, on: host)
  require(reads > 0 && scrollA.edgeReads == reads, "unchanged edge effects were read again")
  require(ScrollEdgeHost.attached(to: host)?.isTracking(1) == true, "scrollA must be tracked")
  if #available(iOS 26.0, *) {
    require(
      scrollA.leftEdgeEffect.style == .soft && !scrollA.leftEdgeEffect.isHidden, "LTR logical start"
    )
    require(scrollA.rightEdgeEffect.isHidden, "LTR logical end hidden")

    scrollA.semanticContentAttribute = .forceRightToLeft
    ScrollEdgeHost.sync(1, on: host)
    require(
      scrollA.rightEdgeEffect.style == .soft && !scrollA.rightEdgeEffect.isHidden,
      "RTL logical start")
    require(
      scrollA.leftEdgeEffect.style == .hard && scrollA.leftEdgeEffect.isHidden, "RTL logical end")

    // A fresh view at the same node must receive the same effect.
    let scrollB = UIScrollView(frame: CGRect(x: 0, y: 0, width: 320, height: 400))
    scrollB.semanticContentAttribute = .forceRightToLeft
    host.views[1] = scrollB
    ScrollEdgeHost.sync(1, on: host)
    require(
      scrollB.rightEdgeEffect.style == .soft && scrollB.leftEdgeEffect.isHidden,
      "swapped scroll view missed apply")

    snap.scrollEdges[1]?.soft = 0
    ScrollEdgeHost.sync(1, on: host)
    require(scrollB.rightEdgeEffect.style == .automatic, "changed logical style was cached")
    snap.scrollEdges[1]?.effect = 2
    ScrollEdgeHost.sync(1, on: host)
    require(scrollB.topEdgeEffect.style == .hard, "changed uniform style was cached")

    snap.scrollEdges.removeValue(forKey: 1)
    ScrollEdgeHost.sync(1, on: host)
    require(ScrollEdgeHost.attached(to: host)?.isTracking(1) == false, "row removal must untrack")
    require(
      scrollB.rightEdgeEffect.style == .automatic && !scrollB.leftEdgeEffect.isHidden,
      "row removal must reset")
  }
  ScrollEdgeHost.detach(from: host)
  require(ScrollEdgeHost.attached(to: host) == nil, "detach must clear host")
}

final class TrackCompletion: NSObject, CAAnimationDelegate {}

@MainActor func outerShadowLayers(_ view: SessionView, _ id: UInt32) -> [CALayer] {
  BoxShadowHost.attached(to: view)?.outerLayers(for: id) ?? []
}

@MainActor func testBoxShadowHost() {
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
  let snap = host.snapshot!

  host.overrideUserInterfaceStyle = .light
  host.updateTraitsIfNeeded()
  let wire1 = makeShadowWire([
    (inset: false, ox: 0, oy: 4, blur: 10, spread: 0, light: 0x1020_3080, dark: 0x8090_a0c0),
    (inset: true, ox: 0, oy: 2, blur: 6, spread: 1, light: 0x1122_3340, dark: 0xccdd_ee80),
  ])
  var node = ExactSceneNode()
  node.x = 10
  node.y = 20
  node.width = 200
  node.height = 80
  snap.nodes[7] = node
  var paint = ExactScenePaint()
  paint.node = 7
  paint.top_left_x = 12
  paint.top_right_x = 12
  paint.bottom_right_x = 12
  paint.bottom_left_x = 12
  snap.paints[7] = paint
  snap.boxShadows[7] = ExactSceneBoxShadow(
    node: 7, wire_offset: 0, wire_count: UInt32(wire1.length))
  snap.sideTexts[7] = wire1

  // The outer shadow can mount before the view. The inset needs its layer.
  host.syncBoxShadow(7)
  let shadowHost = BoxShadowHost.attached(to: host)!
  require(shadowHost.outerLayers(for: 7).count == 1, "outer layer must mount before view")

  require(snap.shadowReads == 1, "mount read the shadow row twice")

  let v = UIView(frame: CGRect(x: 10, y: 20, width: 200, height: 80))
  host.addSubview(v)
  host.views[7] = v
  host.syncBoxShadow(7)
  let outer0 = shadowHost.outerLayers(for: 7)[0]
  let inset0 = v.layer.sublayers!.first!
  require(
    outer0.shadowPath != nil && inset0.shadowPath != nil,
    "both outer and inset paths must initialize")
  require(
    inset0.shadowOffset == CGSize(width: 0, height: 2) && inset0.shadowRadius == 3,
    "late inset mount missed its offset or blur")
  require(abs(outer0.shadowOpacity - Float(0x80) / 255) < 0.001, "light outer opacity")
  let savedOuterPath = outer0.shadowPath!
  let savedInsetPath = inset0.shadowPath!

  // Translation moves the frame while preserving local shadow geometry.
  snap.nodes[7]?.y = 95
  host.syncBoxShadow(7)
  require(outer0.frame.origin.y == 95, "origin move must update outer frame")
  require(
    outer0.shadowPath === savedOuterPath && inset0.shadowPath === savedInsetPath,
    "origin move must preserve shadowPath")

  // Appearance changes the paint without changing the geometry.
  v.overrideUserInterfaceStyle = .dark
  host.overrideUserInterfaceStyle = .dark
  v.updateTraitsIfNeeded()
  host.updateTraitsIfNeeded()
  require(v.traitCollection.userInterfaceStyle == .dark, "dark trait must activate")
  host.refreshBoxShadowAppearance()
  let expectedDarkAlpha = Float(0xc0) / 255.0
  require(abs(outer0.shadowOpacity - expectedDarkAlpha) < 0.001, "dark appearance opacity mismatch")
  require(outer0.shadowPath === savedOuterPath, "appearance flip must preserve shadowPath")

  require(abs(inset0.shadowOpacity - Float(0x80) / 255) < 0.001, "dark inset opacity")
  require(outer0.shadowColor?.alpha == 1, "opacity must apply once")
  require(snap.shadowReads == 4, "each shadow sync must read its row once")

  snap.nodes[7]?.width = 260
  host.syncBoxShadow(7)
  require(outer0.shadowPath !== savedOuterPath, "size change must rebuild outer shadowPath")
  require(inset0.shadowPath !== savedInsetPath, "size change must rebuild inset shadowPath")

  let rounded = outer0.shadowPath!
  snap.paints[7] = nil
  host.syncBoxShadow(7)
  require(
    inset0.cornerRadius == 0 && outer0.shadowPath !== rounded, "stale corners after paint removal")

  // Dropping the inset must also update the surviving outer shadow.
  let wire2 = makeShadowWire([
    (inset: false, ox: 1, oy: 1, blur: 4, spread: 0, light: 0x0000_00ff, dark: 0xffff_ffff)
  ])
  snap.boxShadows[7]?.wire_count = UInt32(wire2.length)
  snap.sideTexts[7] = wire2
  host.syncBoxShadow(7)
  require(v.layer.sublayers?.isEmpty ?? true, "removed inset layer must detach from host view")
  require(
    outer0.shadowRadius == 2 && outer0.shadowOpacity == 1, "wire replacement left stale paint")

  // A shadow added during playback joins the clock of the running tracks.
  let completion = TrackCompletion()
  for path in ["opacity", "transform.translation.y", "backgroundColor"] {
    let track = CAKeyframeAnimation(keyPath: path)
    track.values = path == "backgroundColor" ? [UIColor.red.cgColor, UIColor.blue.cgColor] : [0, 1]
    track.duration = 5
    track.beginTime = 3
    track.delegate = completion
    v.layer.add(track, forKey: "exact.keyframe.0." + path)
  }
  let wire3 = makeShadowWire([
    (inset: false, ox: 1, oy: 1, blur: 4, spread: 0, light: 0x0000_00ff, dark: 0xffff_ffff),
    (inset: false, ox: 0, oy: 8, blur: 9, spread: 0, light: 0x0000_00ff, dark: 0xffff_ffff),
  ])
  snap.boxShadows[7]?.wire_count = UInt32(wire3.length)
  snap.sideTexts[7] = wire3
  host.syncBoxShadow(7)
  let joined = shadowHost.outerLayers(for: 7)
  require(joined.count == 2 && joined[0] === outer0, "the second shadow must keep the first")
  for path in ["opacity", "transform.translation.y"] {
    let track = joined[1].animation(forKey: "exact.keyframe.0." + path) as? CAKeyframeAnimation
    require(
      track?.keyPath == path && track?.beginTime == 3 && track?.duration == 5
        && track?.delegate == nil, "a shadow added during playback missed the \(path) track")
  }
  require(
    joined[1].animation(forKey: "exact.keyframe.0.backgroundColor") == nil,
    "a shadow must not animate the background")

  snap.boxShadows[7] = nil
  host.refreshBoxShadowAppearance()
  require(outer0.superlayer == nil, "removed shadow row stayed mounted")
  host.detachBoxShadowHost()
  require(BoxShadowHost.attached(to: host) == nil, "detachBoxShadowHost must clear host")
}

@MainActor func testBorderPatterns() {
  let host = SessionView()
  var p = ExactScenePaint()
  p.node = 5
  p.top = 2
  p.right = 4
  p.bottom = 2
  p.left = 4
  p.top_left_x = 10
  p.top_left_y = 10
  p.top_right_x = 10
  p.top_right_y = 10
  p.bottom_right_x = 10
  p.bottom_right_y = 10
  p.bottom_left_x = 10
  p.bottom_left_y = 10
  let size = CGSize(width: 120, height: 60)
  let widths: [CGFloat] = [2, 4, 2, 4]
  let radii: Radii = [(10, 10), (10, 10), (10, 10), (10, 10)]
  let patterns =
    SceneKernelBorderStyle.dashed.rawValue
    | (SceneKernelBorderStyle.dotted.rawValue << 8)
    | (SceneKernelBorderStyle.dashed.rawValue << 16)
    | (SceneKernelBorderStyle.dotted.rawValue << 24)
  let stroke = borderStrokeHook(host, p, patterns, size, widths, radii)!
  let basePath = CGPath(rect: CGRect(origin: .zero, size: size), transform: nil)
  var dashes: [[NSNumber]?] = []
  var caps: [CAShapeLayerLineCap] = []
  // Draw equal sides consecutively to exercise both interval reuse and replacement.
  for i in [0, 2, 1, 3] {
    let edge = CAShapeLayer()
    let clip = CAShapeLayer()
    edge.frame = CGRect(origin: .zero, size: size)
    edge.bounds = edge.frame
    edge.fillColor = UIColor.black.cgColor
    edge.path = basePath
    stroke(i, edge, clip)
    let sub = edge.sublayers!.first as! CAShapeLayer
    dashes.append(sub.lineDashPattern)
    caps.append(sub.lineCap)
    require(clip.path != nil, "rounded border edge clip must be populated")
  }
  require(
    dashes[0] == dashes[1] && dashes[2] == dashes[3] && dashes[0] != dashes[2],
    "interval cache parity failed")
  require(caps == [.butt, .butt, .round, .round], "mixed dashed/wide-dotted line caps failed")
}

@MainActor func testVectors() {
  // Unknown caps and joins clamp to square and bevel.
  let plainData = encodeTestVector(dashed: false, rows: 0, capRaw: 9, joinRaw: 9)
  let (plainRec, endPlain) = try! VectorRecord.decode(plainData)
  require(endPlain == plainData.count && plainRec.nodes.count == 3, "plain vector decode count")
  require(
    plainRec.nodes[0].shape?.cap == .square && plainRec.nodes[0].shape?.join == .bevel,
    "clamped cap/join")
  require(
    plainRec.nodes[1].shape?.path.boundingBoxOfPath == CGRect(x: 1, y: 2, width: 10, height: 12),
    "rect bounds")
  require(
    plainRec.nodes[2].shape?.path.boundingBoxOfPath.size == CGSize(width: 12, height: 8),
    "ellipse bounds")

  let dashedData = encodeTestVector(dashed: true, rows: 0)
  let (dashedRec, _) = try! VectorRecord.decode(dashedData)
  require(dashedRec.nodes[0].shape?.dashes.isEmpty == true, "baked dashes should flatten into path")

  for end in 0..<dashedData.count {
    require(
      (try? VectorRecord.decode(dashedData, range: 0..<end)) == nil, "read beyond byte \(end)")
  }
  let tooLong = encodeTestVector(dashed: true, rows: 0, lineEnd: 4000)
  require((try? VectorRecord.decodeRuntime(tooLong)) == nil, "dashed path exceeded the dash budget")

  // The first parent link activates the runtime depth check.
  let rt = try! VectorRecord.decodeRuntime(plainData)
  require(rt.nodes.count == 3, "decodeRuntime valid record")
  func nestedRecord(depth: Int) -> Data {
    var w = WireWriter()
    w.u8(0)
    w.u8(0)
    w.u16(UInt16(depth + 1))
    w.u16(0)
    for i in 0...depth {
      w.u16(i == 0 ? 0xffff : UInt16(i - 1))
      w.u8(0)
      w.u8(0)
    }
    return Data(w.bytes)
  }
  _ = try! VectorRecord.decodeRuntime(nestedRecord(depth: 8))
  do {
    _ = try VectorRecord.decodeRuntime(nestedRecord(depth: 9))
    require(false, "depth 9 must exceed runtimeMaxDepth")
  } catch VectorRecordError.budgetExceeded {
  } catch {
    require(false, "unexpected error for depth 9: \(error)")
  }

  // The first two sites share the same static drawing.
  let dynData = encodeTestVector(dashed: false, rows: 1)
  var catW = WireWriter()
  catW.u32(3)
  catW.u32(1)
  catW.u32(UInt32(plainData.count))
  catW.bytes.append(contentsOf: plainData)
  catW.u32(2)
  catW.u32(0)
  catW.u32(1)  // alias to site 1
  catW.u32(3)
  catW.u32(UInt32(dynData.count))
  catW.bytes.append(contentsOf: dynData)

  let host = SessionView()
  let snap = host.snapshot!
  host.vectorCatalogue = try! VectorCatalogue(Data(catW.bytes))

  let staticView = SceneVectorView(frame: CGRect(x: 0, y: 0, width: 24, height: 24))
  host.views[10] = staticView
  var sn = ExactSceneNode()
  sn.kind = SceneKind.svg.rawValue
  (sn.width, sn.height) = (56 / 3, 56 / 3)
  snap.nodes[10] = sn
  var clip = ExactSceneClipRect()
  (clip.width, clip.height) = (18.6875, 18.6875)
  snap.clips[10] = clip
  host.style(10)
  require(staticView.clipsToBounds && staticView.layer.mask == nil, "quantized icon kept a mask")
  var svp = ExactSceneVectorPaint()
  svp.node = 10
  svp.site = 2
  svp.current = 1
  svp.light = 0x1122_33ff
  svp.dark = 0xeeee_eeff
  snap.vectorPaints[10] = svp
  host.vectorFace(10)
  host.vectorFace(10)
  require(snap.subtreeCalls == 0, "static icon vectorFace must never walk subtree")

  // A replacement view needs the tint even when the inherited colour is unchanged.
  let oldVector = staticView.vector!
  snap.vectorPaints[10]?.site = 1
  host.vectorFace(10)
  let light = UITraitCollection(userInterfaceStyle: .light)
  let firstTint = host.vectorColour(svp.light, svp.dark).resolvedColor(with: light)
  let newTint = staticView.vector!.textColor.resolvedColor(with: light)
  require(
    staticView.vector !== oldVector && newTint == firstTint, "new site lost the inherited tint")

  // Dynamic icons still read their bound rows.
  snap.subtreeCalls = 0
  let dynView = SceneVectorView(frame: CGRect(x: 0, y: 0, width: 24, height: 24))
  host.views[20] = dynView
  snap.nodes[20] = sn
  var dvp = ExactSceneVectorPaint()
  dvp.node = 20
  dvp.site = 3
  dvp.current = 0
  snap.vectorPaints[20] = dvp
  var childVp = ExactSceneVectorPaint()
  childVp.node = 21
  childVp.site = 4
  childVp.fill = 1
  childVp.fill_light = 0x2266_aaff
  childVp.fill_dark = 0x88cc_ffff
  snap.vectorPaints[21] = childVp
  snap.subtrees[20] = [20, 21]
  snap.parents[21] = 20
  host.vectorFace(20)
  require(snap.subtreeCalls == 1, "dynamic icon row binding failed")
  let shape = dynView.vector!.layer.sublayers!.first!.sublayers!.first as! CAShapeLayer
  require(shape.fillColor?.alpha == 1, "initial bound fill was missing")
  snap.vectorPaints[21]?.fill_light = 0x2266_aa80
  snap.vectorPaints[21]?.fill_dark = 0x88cc_ff80
  host.vectorFace(20)
  require(abs((shape.fillColor?.alpha ?? 0) - 128.0 / 255) < 0.001, "bound fill kept stale alpha")
  require(host.vectorRoots([10, 21]) == Set([10, 20]), "vectorRoots failed")
  host.resetRecycledVector(10, staticView)
  require(staticView.vector == nil, "resetRecycledVector failed")
  snap.clips[10] = nil
  host.style(10)
  require(!staticView.clipsToBounds && staticView.layer.mask == nil, "recycled icon kept its clip")
  host.vectorFace(10)
  require(
    staticView.vector!.textColor.resolvedColor(with: light) == firstTint,
    "recycled icon lost the tint")
}

@main @MainActor
struct ParityMain {
  static func main() {
    testListPlacement()
    testScrollEdgeHost()
    testBoxShadowHost()
    testBorderPatterns()
    testVectors()
    print("HOT_PATH_PARITY_OK")
  }
}
"#;
