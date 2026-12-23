#![cfg(target_os = "macos")]

//! Box paint and style changes in the production UIKit reader.
//!
//! The pattern probe checks retained layers offscreen on Mac Catalyst.
//! The simulator probe compiles the production `apple/swift/Style.swift` for `iphonesimulator` and verifies that a
//! borderless `SceneBox` with uniform `border-radius` and no `ClipRect` retains its layer
//! `cornerRadius` and clears it when paint is removed or replaced by a bordered painted layer,
//! paired with a W1 negative-control seed. A third probe dims an accent paint with the tint
//! of its view and refuses the style that never asks the accent reader.

use exact_apple_tool::{
    root,
    simulator::{simctl, Simulator},
};
use std::fs;
use std::path::Path;
use std::process::Command;

fn target(catalyst: bool) -> String {
    let swift_arch = if std::env::consts::ARCH == "aarch64" {
        "arm64"
    } else {
        "x86_64"
    };
    if catalyst {
        format!("{swift_arch}-apple-ios17.0-macabi")
    } else {
        format!("{swift_arch}-apple-ios16.0-simulator")
    }
}

pub(super) fn compile_swift(files: &[&Path], out: &Path, catalyst: bool) {
    compile_scene(files, out, catalyst, false);
}

pub(super) fn compile_scene(files: &[&Path], out: &Path, catalyst: bool, native: bool) {
    compile_scene_with_defines(files, out, catalyst, native, &[]);
}

fn compile_scene_with_defines(
    files: &[&Path],
    out: &Path,
    catalyst: bool,
    native: bool,
    defines: &[&str],
) {
    let platform = if catalyst {
        "macosx"
    } else {
        "iphonesimulator"
    };
    let sdk = String::from_utf8(
        Command::new("xcrun")
            .args(["--sdk", platform, "--show-sdk-path"])
            .output()
            .expect("xcrun --show-sdk-path")
            .stdout,
    )
    .unwrap();
    let target = target(catalyst);
    let header = out.with_extension("h");
    let scene = out.with_extension("swift");
    let (c, swift) = if defines.contains(&"COLOUR_SCOPES") {
        exact_scene::scene_headers(true, false, true, false, false)
    } else if native {
        (exact_scene::NATIVE_C_HEADER, exact_scene::NATIVE_SWIFT)
    } else {
        (exact_scene::C_HEADER, exact_scene::SWIFT)
    };
    fs::write(&header, c).unwrap();
    fs::write(&scene, swift).unwrap();
    let mut cmd = Command::new("xcrun");
    cmd.args([
        "swiftc",
        "-sdk",
        sdk.trim(),
        "-target",
        &target,
        "-parse-as-library",
        "-o",
        out.to_str().unwrap(),
    ]);
    if catalyst {
        let ios = Path::new(sdk.trim()).join("System/iOSSupport");
        cmd.arg("-Fsystem")
            .arg(ios.join("System/Library/Frameworks"));
        cmd.arg("-L").arg(ios.join("usr/lib"));
    }
    if native {
        cmd.arg("-DAPPEARANCE");
    }
    for def in defines {
        cmd.arg(format!("-D{def}"));
    }
    cmd.args(["-DBOX_PAINT", "-import-objc-header"])
        .arg(header)
        .arg(scene)
        .args(files);
    let res = cmd.output().expect("swiftc");
    assert!(
        res.status.success(),
        "swiftc failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
}

pub(super) const BOX_HOST: &str = r#"
import Foundation
import UIKit

typealias SceneScrollBase = UIScrollView
typealias SceneControlBase = UIControl
func isSceneScrollSurface(_ view: UIView) -> Bool { view is SceneScroll }
func hasGestureBridge(_ view: UIView) -> Bool { false }

#if !COLOUR_SCOPES
  extension SceneBox {
    func refreshScopedPaint(after _: UITraitCollection?) {}
  }
#endif
final class Snapshot {
  var nodes: [UInt32: ExactSceneNode] = [:]
  var clips: [UInt32: ExactSceneClipRect] = [:]
  var paints: [UInt32: ExactScenePaint] = [:]
  #if APPEARANCE
    var materials: [UInt32: ExactSceneMaterial] = [:]
    var effects: [UInt32: ExactSceneEffect] = [:]
    var transform: ExactSceneTransform?
  #endif
  #if COLOUR_SCOPES
    var scopes: [UInt32: ExactSceneColourScope] = [:]
  #endif
  var accents: [UInt32: ExactSceneBorderPattern] = [:]
  var pattern: ExactSceneBorderPattern?
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    #if APPEARANCE
      case .material: return materials[id] as? T
      case .effect: return effects[id] as? T
      case .transform: return transform as? T
    #endif
    #if COLOUR_SCOPES
      case .colourscope: return scopes[id] as? T
    #endif
    case .cliprect: return clips[id] as? T
    case .paint: return paints[id] as? T
    case .borderpattern: return (pattern?.node == id ? pattern : accents[id]) as? T
    default: return nil
    }
  }
  func parent(_ id: UInt32) -> Int64 { -1 }
  var childIDs: [UInt32: [UInt32]] = [:]
  func children(_ id: UInt32) -> [UInt32] { childIDs[id] ?? [] }
  func firstChild(_ id: UInt32) -> UInt32? { children(id).first }
}
final class SessionView: UIView {
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var layers: [UInt32: CALayer] = [:]
  var paintCache: [ObjectIdentifier: LayerPaint] = [:]
  var inkCache: [UInt64: UIColor] = [:]
  var paintOrderNodes = Set<UInt32>()
  var recyclePool: AnyObject?
  var installedColourScopes = Set<UInt32>()
  var mountedRoots: [UInt32] = []
  var viewportGroundUpdates = 0
  func placement(_ id: UInt32) -> (UIView, CGRect)? {
    snapshot?.node(id).map { (self, $0.frame) }
  }
  #if !COLOUR_SCOPES
    func takePooledLayer() -> CALayer? { nil }
    func poolRemovedLayer(_ layer: CALayer) { layer.removeFromSuperlayer() }
  #endif
  func frameLayer(_ layer: CALayer, _ rect: CGRect) { layer.frame = rect }
  func placeLayer(_ layer: CALayer, below: CALayer, in parent: CALayer) {
    parent.insertSublayer(layer, below: below)
  }
}

"#;

const SOLID_DIRECT_HARNESS: &str = r#"
@main
@MainActor
struct SolidDirectCornerMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 300, height: 300))
    let s = host.snapshot!

    let box = SceneBox(frame: CGRect(x: 0, y: 0, width: 120, height: 80))
    box.host = host
    box.tag = 1
    host.views[1] = box
    host.addSubview(box)
    var node = ExactSceneNode()
    node.node = 1
    node.width = 120
    node.height = 80
    s.nodes[1] = node

    var rounded = ExactScenePaint()
    rounded.background_light = 0x153f6aff
    rounded.background_dark = 0x153f6aff
    rounded.top_left_x = 16; rounded.top_left_y = 16
    rounded.top_right_x = 16; rounded.top_right_y = 16
    rounded.bottom_right_x = 16; rounded.bottom_right_y = 16
    rounded.bottom_left_x = 16; rounded.bottom_left_y = 16
    s.paints[1] = rounded
    host.style(1)

    check(
      box.layer.cornerRadius == 16 && box.layer.cornerCurve == .circular,
      "unclipped solidDirect SceneBox must preserve cornerRadius=16; got \(box.layer.cornerRadius)"
    )

    // Transitioning from solidDirect to a bordered painted CALayer clears view.layer.cornerRadius.
    var bordered = rounded
    bordered.top = 1; bordered.right = 1; bordered.bottom = 1; bordered.left = 1
    bordered.top_light = 0x000000ff; bordered.top_dark = 0x000000ff
    bordered.right_light = 0x000000ff; bordered.right_dark = 0x000000ff
    bordered.bottom_light = 0x000000ff; bordered.bottom_dark = 0x000000ff
    bordered.left_light = 0x000000ff; bordered.left_dark = 0x000000ff
    s.paints[1] = bordered
    host.style(1)
    check(
      box.layer.cornerRadius == 0,
      "bordered painted SceneBox without ClipRect must clear view.layer.cornerRadius; got \(box.layer.cornerRadius)"
    )

    // Restoring solidDirect reapplies cornerRadius=16, and removing paint clears it back to 0.
    s.paints[1] = rounded
    host.style(1)
    check(box.layer.cornerRadius == 16, "restored solidDirect SceneBox must have cornerRadius=16")
    s.paints[1] = nil
    host.style(1)
    check(box.layer.cornerRadius == 0, "removing paint must clear SceneBox cornerRadius")

    print("SOLID_DIRECT_CORNER_RADIUS_PASSED")
    exit(0)
  }
}
"#;

#[test]
fn opacity_composites_box_paint_and_contents_once() {
    let temp = tempfile::tempdir().unwrap();
    let harness = temp.path().join("Probe.swift");
    let link = include_str!("../../../controls/LinkFeedbackControl.swift");
    let reorder = include_str!("../../../motion/AppleReorder.swift");
    let preview = &reorder[reorder
        .find("@MainActor final class ReorderPreview")
        .unwrap()
        ..reorder
            .find("  func cancel(_ session: GestureSessionHost)")
            .unwrap()];
    let host = BOX_HOST.replace(
        "SceneControlBase = UIControl",
        "SceneControlBase = LinkFeedbackControl",
    );
    let probe = include_str!("OpacityProbe.swift");
    fs::write(&harness, format!("{link}\n{host}{preview}}}\n{probe}")).unwrap();
    let bin = temp.path().join("opacity");
    compile_scene_with_defines(
        &[
            &root().join("apple/swift/Style.swift"),
            &root().join("apple/swift/NativeAppearance.swift"),
            &root().join("apple/swift/GroupOpacity.swift"),
            &root().join("apple/swift/FitSheet.swift"),
            &root().join("apple/transform/TransitionTiming.swift"),
            &root().join("apple/transform/TransformHost.swift"),
            &harness,
        ],
        &bin,
        true,
        true,
        &["VISUAL_STYLE"],
    );
    let run = Command::new(bin).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn only_the_pressed_glass_gets_room_outside_the_scroll_clip() {
    let temp = tempfile::tempdir().unwrap();
    let harness = temp.path().join("Probe.swift");
    fs::write(
        &harness,
        [BOX_HOST, include_str!("GlassScrollProbe.swift")].concat(),
    )
    .unwrap();
    let bin = temp.path().join("glass_scroll");
    compile_scene(
        &[
            &root().join("apple/swift/Style.swift"),
            &root().join("apple/glass/GlassHost.swift"),
            &harness,
        ],
        &bin,
        true,
        true,
    );
    let run = Command::new(bin).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn native_clip_uses_published_size_before_placement() {
    let temp = tempfile::tempdir().unwrap();
    let harness = temp.path().join("Probe.swift");
    let style = root().join("apple/swift/Style.swift");
    let bin = temp.path().join("native_clip");
    fs::write(
        &harness,
        [
            BOX_HOST,
            r#"
final class NativeContainer: UIView {}
@MainActor func isNativeViewHook(_ host: SessionView, _ view: UIView) -> Bool {
  view is NativeContainer
}
@main @MainActor struct Probe {
  static func main() {
    let host = SessionView()
    let scene = host.snapshot!
    let view = NativeContainer()
    host.views[1] = view
    host.addSubview(view)
    var node = ExactSceneNode()
    node.node = 1
    var paint = ExactScenePaint()
    paint.top_left_x = 15
    paint.top_left_y = 15
    paint.bottom_right_x = 15
    paint.bottom_right_y = 15
    scene.paints[1] = paint
    var clip = ExactSceneClipRect()
    for width in [200, 90] {
      node.width = Float(width)
      node.height = 80
      scene.nodes[1] = node
      clip.width = node.width
      clip.height = node.height
      scene.clips[1] = clip
      let old = view.bounds
      host.style(1)
      let expected = CGRect(origin: old.origin, size: node.frame.size)
      guard let mask = view.layer.mask as? CAShapeLayer, let path = mask.path,
        mask.frame == expected, view.bounds == old,
        !path.contains(CGPoint(x: 1, y: 1)),
        !path.contains(CGPoint(x: expected.width - 1, y: 79)),
        path.contains(CGPoint(x: 20, y: 20))
      else {
        fputs("native clip missed published bounds", stderr)
        exit(2)
      }
      view.bounds = CGRect(x: 3, y: 4, width: width, height: 80)
    }
    scene.clips[1] = nil
    host.style(1)
    precondition(view.layer.mask == nil)
  }
}
"#,
        ]
        .concat(),
    )
    .unwrap();
    compile_swift(&[&style, &harness], &bin, true);
    let run = Command::new(&bin).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let source = fs::read_to_string(style).unwrap();
    let seeded = source.replacen(" || isNativeViewHook(self, view)", "", 1);
    assert_ne!(source, seeded);
    let path = temp.path().join("Stale.swift");
    fs::write(&path, seeded).unwrap();
    compile_swift(&[&path, &harness], &bin, true);
    let run = Command::new(&bin).output().unwrap();
    assert_eq!(run.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run.stderr).contains("native clip missed published bounds"));
}

#[test]
fn border_patterns_paint_and_reset_on_a_retained_layer() {
    let temp = tempfile::tempdir().unwrap();
    let harness = temp.path().join("Probe.swift");
    let bin = temp.path().join("border_patterns");
    fs::write(
        &harness,
        [BOX_HOST, include_str!("PatternedBorderProbe.swift")].concat(),
    )
    .unwrap();
    compile_swift(
        &[
            &root().join("apple/swift/Style.swift"),
            &root().join("apple/border/BorderPatterns.swift"),
            &harness,
        ],
        &bin,
        true,
    );
    let run = Command::new(bin).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
#[ignore = "runs the production and seeded styles on the pinned iOS simulator"]
fn solid_direct_borderless_scene_box_preserves_corner_radius_with_w1_seed() {
    let style_src = fs::read_to_string(root().join("apple/swift/Style.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let style_path = tmp.path().join("Style.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let bin = tmp.path().join("solid_direct_corner_radius");

    fs::write(&style_path, &style_src).unwrap();
    fs::write(&harness_path, [BOX_HOST, SOLID_DIRECT_HARNESS].concat()).unwrap();
    compile_swift(&[&style_path, &harness_path], &bin, false);

    let seeded_style = style_src.replacen(
        "directBackground(dynamicColor(p.background_light, p.background_dark), r)",
        "directBackground(dynamicColor(p.background_light, p.background_dark))",
        1,
    );
    assert_ne!(
        seeded_style, style_src,
        "W1 solidDirect cornerRadius anchor must exist"
    );
    let seeded_path = tmp.path().join("StyleSeed.swift");
    let seeded_bin = tmp.path().join("solid_direct_corner_radius_seed");
    fs::write(&seeded_path, &seeded_style).unwrap();
    compile_swift(&[&seeded_path, &harness_path], &seeded_bin, false);

    let sim = Simulator::named("solid-direct-radius").expect("pinned simulator");
    let run = |path: &Path| simctl(&["spawn", &sim.id, path.to_str().unwrap()]);
    let stdout = run(&bin).expect("a solid box keeps its rounded corners");
    assert!(
        stdout.contains("SOLID_DIRECT_CORNER_RADIUS_PASSED"),
        "missing pass marker in {stdout}"
    );
    let failure = run(&seeded_bin)
        .expect_err("the previous style must clear the radius")
        .to_string();
    assert!(
        failure.contains("exit status: 2")
            && failure.contains("unclipped solidDirect SceneBox must preserve cornerRadius=16"),
        "unexpected failure in the seeded style: {failure}"
    );
}

const ACCENT_HARNESS: &str = r#"
@main
@MainActor
struct AccentPaintMain {
  static let bright = [0, 136, 255, 255]

  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func bytes(_ color: CGColor?) -> [Int] {
    guard let color else { return [] }
    var (r, g, b, a) = (CGFloat(0), CGFloat(0), CGFloat(0), CGFloat(0))
    guard UIColor(cgColor: color).getRed(&r, green: &g, blue: &b, alpha: &a) else { return [] }
    return [r, g, b, a].map { Int(($0 * 255).rounded()) }
  }

  // UIKit's dimmed tint has lost the hue of the accent.
  static func dimmed(_ colour: CGColor?) -> Bool {
    let c = bytes(colour)
    return c.count == 4 && c != bright && c[..<3].max()! - c[..<3].min()! <= 64
  }

  static func main() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
    let host = SessionView(frame: window.bounds)
    // A presented sheet has its own hierarchy beside the page that presents it.
    let sheet = UIView(frame: window.bounds)
    window.addSubview(host)
    window.addSubview(sheet)
    let s = host.snapshot!

    var fill = ExactScenePaint()
    fill.background_light = 0x0088ffff
    fill.background_dark = 0x0091ffff
    var bordered = fill
    bordered.top = 2; bordered.right = 2; bordered.bottom = 2; bordered.left = 2
    bordered.top_light = 0x0088ffff; bordered.top_dark = 0x0091ffff
    bordered.right_light = 0x0088ffff; bordered.right_dark = 0x0091ffff
    bordered.bottom_light = 0x0088ffff; bordered.bottom_dark = 0x0091ffff
    bordered.left_light = 0x0088ffff; bordered.left_dark = 0x0091ffff

    var boxes: [UInt32: SceneBox] = [:]
    let rows: [(UInt32, ExactScenePaint, UIView)] = [
      (1, fill, host), (2, bordered, host), (3, fill, host), (4, fill, sheet), (5, fill, host),
    ]
    for (id, paint, parent) in rows {
      let box = SceneBox(frame: CGRect(x: 0, y: CGFloat(id) * 50, width: 120, height: 40))
      box.host = host
      box.tag = Int(id)
      boxes[id] = box
      host.views[id] = box
      parent.addSubview(box)
      var node = ExactSceneNode()
      node.node = id
      node.y = Float(id) * 50
      node.width = 120
      node.height = 40
      s.nodes[id] = node
      s.paints[id] = paint
      if id != 3 {
        let mask: UInt32 = id == 2 ? 31 : 1
        s.accents[id] = ExactSceneBorderPattern(node: id, styles: mask << 27)
      }
      host.style(id)
    }
    let direct = { (id: UInt32) in boxes[id]!.layer.backgroundColor }
    check(bytes(direct(1)) == bright, "accent fill must start in its pair; got \(bytes(direct(1)))")
    check(host.layers[2] != nil, "a bordered box paints its sibling layer")
    check(bytes(host.layers[2]?.backgroundColor) == bright, "bordered accent fill must start bright")

    // UIKit sets this mode on the presenting hierarchy and tells each view before the setter
    // returns. The scene and its Paint rows stay as they are, and nothing styles a node again.
    host.tintAdjustmentMode = .dimmed
    check(dimmed(direct(1)), "accent fill kept its bright pair behind a presentation")
    let shown = bytes(direct(1))
    check(dimmed(host.layers[2]?.backgroundColor), "bordered accent fill kept its bright pair")
    check(dimmed(host.layers[2]?.borderColor), "accent border kept its bright pair")
    check(bytes(direct(3)) == bright, "a literal with the accent's pair must stay bright")
    check(bytes(direct(4)) == bright, "an accent fill inside the sheet must stay bright")

    // A scene change behind the sheet keeps the dimmed tint.
    host.style(1)
    check(dimmed(direct(1)), "a restyle behind the presentation restored the bright pair")

    host.tintAdjustmentMode = .automatic
    check(bytes(direct(1)) == bright, "dismissal must restore the accent fill")
    check(bytes(host.layers[2]?.backgroundColor) == bright, "dismissal must restore the layer fill")
    check(bytes(host.layers[2]?.borderColor) == bright, "dismissal must restore the accent border")

    // A node that stops painting the accent leaves no marker and no longer dims.
    s.accents[1] = nil
    host.style(1)
    check(boxes[1]!.subviews.isEmpty, "a literal paint must drop the accent marker")
    host.tintAdjustmentMode = .dimmed
    check(bytes(direct(1)) == bright, "a paint that became literal must stay bright")
    check(dimmed(host.layers[2]?.backgroundColor), "the second presentation must dim again")

    // Glass moves a box's subviews into its effect view, where the marker hears the same tint.
    // Retiring that view takes the marker along, and the next style of the box attaches it again.
    host.tintAdjustmentMode = .automatic
    let glass = UIVisualEffectView()
    if #available(iOS 26, *) { glass.effect = UIGlassEffect() }
    glass.frame = boxes[5]!.bounds
    let marker = boxes[5]!.subviews.first
    boxes[5]!.subviews.forEach { glass.contentView.addSubview($0) }
    boxes[5]!.addSubview(glass)
    host.style(5)
    check(marker?.superview === glass.contentView, "a marker inside the box's effect view must stay there")
    glass.removeFromSuperview()
    host.style(5)
    check(boxes[5]!.subviews.first === marker, "a reused box must attach its accent marker again")
    host.tintAdjustmentMode = .dimmed
    check(dimmed(direct(5)), "a reattached marker missed the presentation")

    // A retained view can lose its paint entirely and later regain it.
    let mark = s.accents.removeValue(forKey: 5)
    s.paints[5] = nil
    host.style(5)
    check(boxes[5]!.subviews.isEmpty, "a view without paint kept its accent marker")
    check(direct(5) == nil, "a view without paint kept its accent fill")
    s.paints[5] = fill
    s.accents[5] = mark
    host.style(5)
    check(boxes[5]!.subviews.count == 1 && dimmed(direct(5)), "restoring paint missed the tint")
    host.tintAdjustmentMode = .automatic
    check(bytes(direct(5)) == bright, "restored paint missed the return to normal tint")

    print("ACCENT_PAINT_PASSED dimmed \(shown)")
    exit(0)
  }
}
"#;

#[test]
#[ignore = "runs the production and seeded styles on the pinned iOS simulator"]
fn accent_paint_follows_the_tint_of_its_view_and_refuses_the_seed() {
    let style_src = fs::read_to_string(root().join("apple/swift/Style.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let style_path = tmp.path().join("Style.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let reader = root().join("apple/accent/AccentPaint.swift");
    let bin = tmp.path().join("accent_paint");
    fs::write(&style_path, &style_src).unwrap();
    fs::write(&harness_path, [BOX_HOST, ACCENT_HARNESS].concat()).unwrap();
    compile_scene(&[&style_path, &reader, &harness_path], &bin, false, true);

    let seeded_style = style_src.replacen("    dimAccent(self, id, &p)\n", "", 1);
    assert_ne!(seeded_style, style_src, "W1 accent anchor must exist");
    let seeded_path = tmp.path().join("StyleSeed.swift");
    let seeded_bin = tmp.path().join("accent_paint_seed");
    fs::write(&seeded_path, &seeded_style).unwrap();
    compile_scene(
        &[&seeded_path, &reader, &harness_path],
        &seeded_bin,
        false,
        true,
    );

    let sim = Simulator::named("accent-paint").expect("pinned simulator");
    let run = |path: &Path| simctl(&["spawn", &sim.id, path.to_str().unwrap()]);
    let stdout = run(&bin).expect("an accent paint follows the tint of its view");
    assert!(
        stdout.contains("ACCENT_PAINT_PASSED"),
        "missing pass marker in {stdout}"
    );
    eprintln!("{}", stdout.trim());
    let failure = run(&seeded_bin)
        .expect_err("a style that skips the reader must keep the bright pair")
        .to_string();
    assert!(
        failure.contains("exit status: 2")
            && failure.contains("accent fill kept its bright pair behind a presentation"),
        "unexpected failure in the seeded style: {failure}"
    );
}

const DYNAMIC_DIRECT_HARNESS: &str = r#"
struct Revision {
  struct Header { var whole: UInt8 = 0 }
  struct Replace { var from: UInt32 = 0; var node: UInt32 = 0 }
  struct Removal { var table: UInt32 = 0; var key: UInt64 = 0 }
  var header = Header()
  var replaces: [Replace] = []
  var nodes: [ExactSceneNode] = []
  var children: UnsafeBufferPointer<UInt32> = UnsafeBufferPointer(start: nil, count: 0)
  var scopes: [ExactSceneColourScope] = []
  var removals: [Removal] = []
}
extension Snapshot {
  func subtree(_ roots: [UInt32]) -> [UInt32] {
    var out: [UInt32] = []
    var stack = Array(roots.reversed())
    while let id = stack.popLast() {
      out.append(id)
      stack.append(contentsOf: children(id).reversed())
    }
    return out
  }
}
@MainActor func paintGroupedLines(_ host: SessionView, _ id: UInt32) {
  guard let sep = host.groupedSeparators[id], let view = host.views[id] else { return }
  sep.fillColor = UIColor.separator.resolvedColor(with: view.traitCollection).cgColor
}
@MainActor func resetRecycledMotion(_ host: SessionView, _ id: UInt32, _ view: UIView) {
  // Mirrors MotionHost.resetRecycled(id, view:on:) clearing layer.backgroundColor.
  view.layer.backgroundColor = nil
}
@MainActor func refreshGradient(_ view: UIView) {}
@MainActor func routeScopeRoot(_ host: SessionView, _ visit: UInt32) -> UIView? { nil }
extension SessionView {
  var entryByNode: [UInt32: (node: UInt32, visit: UInt32)] { [:] }
  var groupedSeparators: [UInt32: CAShapeLayer] {
    get { (objc_getAssociatedObject(self, Self.sepKey) as? [UInt32: CAShapeLayer]) ?? [:] }
    set { objc_setAssociatedObject(self, Self.sepKey, newValue, .OBJC_ASSOCIATION_RETAIN_NONATOMIC) }
  }
  private static let sepKey = unsafeBitCast(CAShapeLayer.self, to: UnsafeRawPointer.self)
  var containerAccess: Set<ObjectIdentifier> {
    get { [] }
    set {}
  }
  func packedControlColour(_ light: UInt32, _ dark: UInt32) -> UIColor { dynamicColor(light, dark) }
  func updateViewportGround() { viewportGroundUpdates += 1 }
  func isPoolableView(_ vt: UIView.Type) -> Bool { vt == SceneBox.self }
  func canPoolLayer(_ layer: CALayer) -> Bool { true }
  func viewShapeFlags() -> UInt32 { 0 }
  func resetRecycledAccess(_ id: UInt32, _ view: UIView) {}
  func resetRecycledHover(_ view: UIView) {}
  func resetRecycledGesture(_ view: UIView) {}
  func resetRecycledGlyphText(_ view: UIView) {}
  func resetRecycledImage(_ id: UInt32, _ view: UIView) {}
  func resetRecycledScroll(_ id: UInt32, _ view: UIView) {}
  func resetRecycledButton(_ view: UIView) {}
  func resetRecycledVector(_ id: UInt32, _ view: UIView) {}
  func resetRecycledInput(_ id: UInt32, _ view: UIView) {}
  func detachRecycledLayer(_ id: UInt32) -> CALayer? { nil }
  func adoptRecycledLayer(_ id: UInt32, _ layer: CALayer) {}
  func adoptRecycledTestIdentifier(_ id: UInt32, _ view: UIView) {}
  func worked(_ name: String, _ id: UInt32) {}
}

@main
@MainActor
struct DynamicDirectMain {
  static let lightBytes = [255, 255, 255, 255]
  static let darkBytes = [28, 28, 30, 255]

  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func bytes(_ color: CGColor?) -> [Int] {
    guard let color else { return [] }
    var (r, g, b, a) = (CGFloat(0), CGFloat(0), CGFloat(0), CGFloat(0))
    guard UIColor(cgColor: color).getRed(&r, green: &g, blue: &b, alpha: &a) else { return [] }
    return [r, g, b, a].map { Int(($0 * 255).rounded()) }
  }

  static func refresh(_ view: UIView) {
    if #available(iOS 17, *) { view.updateTraitsIfNeeded() }
  }

  static func main() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
    window.overrideUserInterfaceStyle = .dark
    refresh(window)
    let host = SessionView(frame: window.bounds)
    window.addSubview(host)
    let s = host.snapshot!

    var card = ExactScenePaint()
    card.background_light = 0xffffffff
    card.background_dark = 0x1c1c1eff
    card.top_left_x = 18; card.top_left_y = 18
    card.top_right_x = 18; card.top_right_y = 18
    card.bottom_right_x = 18; card.bottom_right_y = 18
    card.bottom_left_x = 18; card.bottom_left_y = 18

    // 1. Dynamic SceneBox styled while detached resolves via UIKit upon mount into a dark window
    //    and keeps its rounded fill on view.layer with no sibling ScopedPaintLayer.
    let box = SceneBox(frame: CGRect(x: 0, y: 0, width: 200, height: 120))
    box.host = host
    box.tag = 1
    host.views[1] = box
    var node = ExactSceneNode()
    node.node = 1; node.width = 200; node.height = 120
    s.nodes[1] = node
    s.paints[1] = card
    host.style(1)

    check(
      host.layers[1] == nil,
      "dynamic borderless SceneBox must not allocate a sibling ScopedPaintLayer"
    )
    check(box.backgroundColor != nil, "dynamic SceneBox must install UIView.backgroundColor")
    check(
      box.layer.cornerRadius == 18 && box.layer.cornerCurve == .circular,
      "dynamic SceneBox must keep cornerRadius=18 directly on view.layer; got \(box.layer.cornerRadius)"
    )

    // 2. FitSheet assigns the dynamic UIColor itself when opaque in both schemes so the sheet
    //    ground tracks later appearance flips automatically without re-running applyFitSheetGround,
    //    and falls back to resolved color when opaque in only one scheme.
    let sheetContent = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 240))
    window.addSubview(sheetContent)
    sheetContent.overrideUserInterfaceStyle = .light
    refresh(sheetContent)
    var flatCard = card
    flatCard.top_left_x = 0; flatCard.top_left_y = 0
    flatCard.top_right_x = 0; flatCard.top_right_y = 0
    flatCard.bottom_right_x = 0; flatCard.bottom_right_y = 0
    flatCard.bottom_left_x = 0; flatCard.bottom_left_y = 0
    s.paints[1] = flatCard
    host.style(1)
    applyFitSheetGround(sheetContent, CGRect(x: 0, y: 0, width: 200, height: 120), box.layer)
    check(
      bytes(sheetContent.layer.backgroundColor) == lightBytes,
      "FitSheet must start in light sheet traits; got \(bytes(sheetContent.layer.backgroundColor))"
    )
    sheetContent.overrideUserInterfaceStyle = .dark
    refresh(sheetContent)
    check(
      bytes(sheetContent.layer.backgroundColor) == darkBytes,
      "FitSheet dynamic ground must track dark flip without restyle; got \(bytes(sheetContent.layer.backgroundColor))"
    )
    var halfOpaque = flatCard
    halfOpaque.background_dark = 0x1c1c1e80
    s.paints[1] = halfOpaque
    host.style(1)
    sheetContent.backgroundColor = .clear
    applyFitSheetGround(sheetContent, CGRect(x: 0, y: 0, width: 200, height: 120), box.layer)
    check(
      sheetContent.backgroundColor == .clear,
      "FitSheet must preserve clear material when dark fill is translucent"
    )
    // A route root pinned dark via overrideUserInterfaceStyle keeps dark ground on a light sheet,
    // even while detached from a window.
    s.paints[1] = flatCard
    host.style(1)
    box.overrideUserInterfaceStyle = .dark
    sheetContent.overrideUserInterfaceStyle = .light
    refresh(sheetContent)
    applyFitSheetGround(sheetContent, CGRect(x: 0, y: 0, width: 200, height: 120), box.layer)
    check(
      bytes(sheetContent.layer.backgroundColor) == darkBytes,
      "FitSheet must honor route overrideUserInterfaceStyle while detached; got \(bytes(sheetContent.layer.backgroundColor))"
    )
    box.overrideUserInterfaceStyle = .unspecified
    sheetContent.removeFromSuperview()
    s.paints[1] = card
    host.style(1)

    host.addSubview(box)
    check(
      bytes(box.layer.backgroundColor) == darkBytes,
      "mounting dynamic SceneBox into dark window must resolve dark fill; got \(bytes(box.layer.backgroundColor))"
    )

    // 3. Moving between light/dark color scopes and overriding directly updates automatically,
    //    and real ColourScopes.swift SceneBox.refreshScopedPaint recolors grouped separators.
    let separator = CAShapeLayer()
    host.groupedSeparators[1] = separator
    let lightSep = bytes(UIColor.separator.resolvedColor(with: UITraitCollection(userInterfaceStyle: .light)).cgColor)
    let darkSep = bytes(UIColor.separator.resolvedColor(with: UITraitCollection(userInterfaceStyle: .dark)).cgColor)
    let scope = UIView(frame: host.bounds)
    scope.overrideUserInterfaceStyle = .light
    host.addSubview(scope)
    refresh(scope)
    scope.addSubview(box)
    check(
      bytes(box.layer.backgroundColor) == lightBytes,
      "moving dynamic SceneBox into light scope must resolve light fill; got \(bytes(box.layer.backgroundColor))"
    )
    check(
      bytes(separator.fillColor) == lightSep,
      "grouped separator must recolor to light on scope change; got \(bytes(separator.fillColor))"
    )
    scope.overrideUserInterfaceStyle = .dark
    refresh(scope)
    check(
      bytes(box.layer.backgroundColor) == darkBytes,
      "flipping scope to dark must resolve dark fill; got \(bytes(box.layer.backgroundColor))"
    )
    check(
      bytes(separator.fillColor) == darkSep,
      "grouped separator must recolor to dark on scope flip; got \(bytes(separator.fillColor))"
    )
    scope.overrideUserInterfaceStyle = .unspecified
    window.overrideUserInterfaceStyle = .light
    refresh(window)
    window.layoutIfNeeded()
    check(
      bytes(box.layer.backgroundColor) == lightBytes,
      "inheriting light window must resolve light fill; got \(bytes(box.layer.backgroundColor))"
    )
    box.overrideUserInterfaceStyle = .dark
    refresh(box)
    check(
      bytes(box.layer.backgroundColor) == darkBytes,
      "direct box dark override must resolve dark fill; got \(bytes(box.layer.backgroundColor))"
    )
    box.overrideUserInterfaceStyle = .unspecified
    refresh(box)

    // 3b. presentColourScopes refreshes direct-painted SceneBox roots (separator + viewport ground).
    host.mountedRoots = [1]
    var darkScope = ExactSceneColourScope()
    darkScope.node = 1
    darkScope.scheme = SceneScopeScheme.dark.rawValue
    darkScope.accent = SceneScopeAccent.inherit.rawValue
    s.scopes[1] = darkScope
    var scopeRev = Revision()
    scopeRev.scopes = [darkScope]
    let groundBefore = host.viewportGroundUpdates
    host.presentColourScopes(scopeRev, mounted: [])
    check(
      bytes(box.layer.backgroundColor) == darkBytes,
      "presentColourScopes must resolve direct SceneBox dark fill; got \(bytes(box.layer.backgroundColor))"
    )
    check(
      bytes(separator.fillColor) == darkSep,
      "presentColourScopes must recolor direct SceneBox separator; got \(bytes(separator.fillColor))"
    )
    check(
      host.viewportGroundUpdates == groundBefore + 1,
      "presentColourScopes must update viewport ground for direct root SceneBox; got \(host.viewportGroundUpdates - groundBefore)"
    )
    s.scopes[1] = nil
    var clearScopeRev = Revision()
    clearScopeRev.removals = [
      Revision.Removal(table: SceneTable.colourscope.rawValue, key: 1)
    ]
    host.presentColourScopes(clearScopeRev, mounted: [])
    check(
      bytes(box.layer.backgroundColor) == lightBytes,
      "removing scope via presentColourScopes must restore light fill; got \(bytes(box.layer.backgroundColor))"
    )
    host.mountedRoots = []

    // 4. In-place row recycling with MotionHost clearing layer.backgroundColor must still restore
    //    the new row's identical dynamic fill when style(new) runs.
    var node3 = ExactSceneNode()
    node3.node = 3; node3.width = 200; node3.height = 120
    s.nodes[3] = node3
    s.paints[3] = card
    let detached = host.detachRecycledViews([(old: 1, new: 3)])
    host.adoptRecycledViews(detached)
    host.style(3)
    check(
      bytes(box.layer.backgroundColor) == lightBytes,
      "in-place recycled dynamic SceneBox after MotionHost reset must restore fill; got \(bytes(box.layer.backgroundColor))"
    )
    // Restore node 1 mapping for the remaining checks.
    let restore = host.detachRecycledViews([(old: 3, new: 1)])
    host.adoptRecycledViews(restore)
    host.style(1)

    // 5. Transitioning to a bordered paint clears view.backgroundColor so dark flips never resurrect it.
    var bordered = card
    bordered.top = 1; bordered.right = 1; bordered.bottom = 1; bordered.left = 1
    bordered.top_light = 0x112233ff; bordered.top_dark = 0x445566ff
    bordered.right_light = 0x112233ff; bordered.right_dark = 0x445566ff
    bordered.bottom_light = 0x112233ff; bordered.bottom_dark = 0x445566ff
    bordered.left_light = 0x112233ff; bordered.left_dark = 0x445566ff
    s.paints[1] = bordered
    host.style(1)
    check(host.layers[1] != nil, "bordered SceneBox must use ScopedPaintLayer")
    check(box.backgroundColor == nil && box.layer.backgroundColor == nil, "bordered SceneBox must clear view.backgroundColor")
    window.overrideUserInterfaceStyle = .dark
    refresh(window)
    window.layoutIfNeeded()
    check(box.layer.backgroundColor == nil, "dark flip must not resurrect cleared SceneBox backgroundColor")

    // 6. Pooling a dynamic SceneBox clears view.backgroundColor so reuse never resurrects old color.
    s.paints[1] = card
    host.style(1)
    check(box.backgroundColor != nil, "restored dynamic SceneBox must set view.backgroundColor")
    let pooled = host.poolRemovedView(1, box)
    check(pooled, "SceneBox must enter recycle pool")
    host.addSubview(box)
    window.overrideUserInterfaceStyle = .light
    refresh(window)
    window.overrideUserInterfaceStyle = .dark
    refresh(window)
    window.layoutIfNeeded()
    check(
      box.layer.backgroundColor == nil,
      "pooled SceneBox must not resurrect dynamic background on trait change; got \(bytes(box.layer.backgroundColor))"
    )

    // 7. Dynamic UILabel under COLOUR_SCOPES stays on ScopedPaintLayer so layer.backgroundColor stays non-nil.
    let label = UILabel(frame: CGRect(x: 0, y: 140, width: 120, height: 24))
    label.tag = 2
    host.views[2] = label
    host.addSubview(label)
    var labelNode = ExactSceneNode()
    labelNode.node = 2; labelNode.y = 140; labelNode.width = 120; labelNode.height = 24
    s.nodes[2] = labelNode
    s.paints[2] = card
    host.style(2)
    check(host.layers[2] != nil, "dynamic UILabel under COLOUR_SCOPES must keep ScopedPaintLayer")
    check(bytes(host.layers[2]?.backgroundColor) == darkBytes, "dynamic UILabel layer must resolve dark fill")

    // A grouped sheet links colour scopes even when no scope is installed.
    // New controls are styled before insertion into the app's overridden window.
    for (id, control): (UInt32, UIControl) in [(4, SceneControl()), (5, UITextField())] {
      let dark = control.traitCollection.userInterfaceStyle != .dark
      window.overrideUserInterfaceStyle = dark ? .dark : .light
      refresh(window)
      control.tag = Int(id)
      host.views[id] = control
      node.node = id
      s.nodes[id] = node
      s.paints[id] = card
      host.style(id)
      host.addSubview(control)
      refresh(control)
      let layer = host.layers[id]
      check(
        bytes(layer?.backgroundColor) == (dark ? darkBytes : lightBytes),
        "\(type(of: control)) kept the device fill after mounting"
      )

      scope.overrideUserInterfaceStyle = dark ? .light : .dark
      refresh(scope)
      scope.addSubview(control)
      host.style(id)
      check(
        bytes(layer?.backgroundColor) == (dark ? lightBytes : darkBytes),
        "\(type(of: control)) ignored its local appearance"
      )
    }

    print("DYNAMIC_DIRECT_SCENE_BOX_PASSED")
    exit(0)
  }
}
"#;

#[test]
#[ignore = "runs production Style, ColourScopes, FitSheet, and RowRecycle under COLOUR_SCOPES on iOS simulator"]
fn dynamic_scene_box_paints_directly_under_colour_scopes_with_w1_seeds() {
    let style_src = fs::read_to_string(root().join("apple/swift/Style.swift")).unwrap();
    let scopes_src = fs::read_to_string(root().join("apple/swift/ColourScopes.swift")).unwrap();
    let recycle_src = fs::read_to_string(root().join("apple/swift/RowRecycle.swift")).unwrap();
    let fit_sheet = root().join("apple/swift/FitSheet.swift");
    let tmp = tempfile::tempdir().unwrap();
    let style_path = tmp.path().join("Style.swift");
    let scopes_path = tmp.path().join("ColourScopes.swift");
    let recycle_path = tmp.path().join("RowRecycle.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let bin = tmp.path().join("dynamic_direct");
    let defines = ["COLOUR_SCOPES"];

    fs::write(&style_path, &style_src).unwrap();
    fs::write(&scopes_path, &scopes_src).unwrap();
    fs::write(&recycle_path, &recycle_src).unwrap();
    fs::write(&harness_path, [BOX_HOST, DYNAMIC_DIRECT_HARNESS].concat()).unwrap();
    compile_scene_with_defines(
        &[
            &style_path,
            &scopes_path,
            &recycle_path,
            &fit_sheet,
            &harness_path,
        ],
        &bin,
        false,
        true,
        &defines,
    );

    // W1 seed 1: revert SceneBox dynamic direct paint back to sibling ScopedPaintLayer.
    let seeded_style = style_src.replacen(
        "let solidDirect = p.background_light == p.background_dark || views[id] is SceneBox",
        "let solidDirect = p.background_light == p.background_dark",
        1,
    );
    assert_ne!(
        seeded_style, style_src,
        "W1 dynamic SceneBox solidDirect anchor must exist"
    );
    let seeded_style_path = tmp.path().join("StyleSeed.swift");
    let seeded_style_bin = tmp.path().join("dynamic_direct_style_seed");
    fs::write(&seeded_style_path, &seeded_style).unwrap();
    compile_scene_with_defines(
        &[
            &seeded_style_path,
            &scopes_path,
            &recycle_path,
            &fit_sheet,
            &harness_path,
        ],
        &seeded_style_bin,
        false,
        true,
        &defines,
    );

    // W1 seed 2: skip clearing view.backgroundColor in resetRecycledCommon (B1 + pooled resurrection).
    let seeded_recycle = recycle_src.replacen(
        "    if view.backgroundColor != nil { view.backgroundColor = nil }\n",
        "",
        1,
    );
    assert_ne!(
        seeded_recycle, recycle_src,
        "W1 RowRecycle view.backgroundColor clear anchor must exist"
    );
    let seeded_recycle_path = tmp.path().join("RowRecycleSeed.swift");
    let seeded_recycle_bin = tmp.path().join("dynamic_direct_recycle_seed");
    fs::write(&seeded_recycle_path, &seeded_recycle).unwrap();
    compile_scene_with_defines(
        &[
            &style_path,
            &scopes_path,
            &seeded_recycle_path,
            &fit_sheet,
            &harness_path,
        ],
        &seeded_recycle_bin,
        false,
        true,
        &defines,
    );

    // W1 seed 3: freeze FitSheet ground to resolved CGColor instead of returning dynamic UIColor (B2).
    let seeded_ground = style_src.replacen(
        "if light.alpha == 1 && dark.alpha == 1 { return bg }",
        "if false && light.alpha == 1 && dark.alpha == 1 { return bg }",
        1,
    );
    assert_ne!(
        seeded_ground, style_src,
        "W1 opaqueGroundColor dynamic anchor must exist"
    );
    let seeded_ground_path = tmp.path().join("StyleGroundSeed.swift");
    let seeded_ground_bin = tmp.path().join("dynamic_direct_ground_seed");
    fs::write(&seeded_ground_path, &seeded_ground).unwrap();
    compile_scene_with_defines(
        &[
            &seeded_ground_path,
            &scopes_path,
            &recycle_path,
            &fit_sheet,
            &harness_path,
        ],
        &seeded_ground_bin,
        false,
        true,
        &defines,
    );

    // W1 seed 4: skip paintGroupedLines in refreshDirectPaint (B3).
    let seeded_grouped = style_src.replacen("    paintGroupedLines(self, id)\n", "", 1);
    assert_ne!(
        seeded_grouped, style_src,
        "W1 refreshDirectPaint grouped-lines anchor must exist"
    );
    let seeded_grouped_path = tmp.path().join("StyleGroupedSeed.swift");
    let seeded_grouped_bin = tmp.path().join("dynamic_direct_grouped_seed");
    fs::write(&seeded_grouped_path, &seeded_grouped).unwrap();
    compile_scene_with_defines(
        &[
            &seeded_grouped_path,
            &scopes_path,
            &recycle_path,
            &fit_sheet,
            &harness_path,
        ],
        &seeded_grouped_bin,
        false,
        true,
        &defines,
    );

    // W1 seed 5: skip direct-box refresh branch inside ColourScopes.presentColourScopes.
    let seeded_scopes = scopes_src.replacen(
        "if let box = views[id] as? SceneBox, layers[id] == nil {",
        "if false, let box = views[id] as? SceneBox, layers[id] == nil {",
        1,
    );
    assert_ne!(
        seeded_scopes, scopes_src,
        "W1 presentColourScopes direct SceneBox anchor must exist"
    );
    let seeded_scopes_path = tmp.path().join("ColourScopesSeed.swift");
    let seeded_scopes_bin = tmp.path().join("dynamic_direct_scopes_seed");
    fs::write(&seeded_scopes_path, &seeded_scopes).unwrap();
    compile_scene_with_defines(
        &[
            &style_path,
            &seeded_scopes_path,
            &recycle_path,
            &fit_sheet,
            &harness_path,
        ],
        &seeded_scopes_bin,
        false,
        true,
        &defines,
    );

    let sim = Simulator::named("dynamic-direct-box").expect("pinned simulator");
    let run = |path: &Path| simctl(&["spawn", &sim.id, path.to_str().unwrap()]);
    let stdout = run(&bin).expect("dynamic SceneBox must paint directly under COLOUR_SCOPES");
    assert!(
        stdout.contains("DYNAMIC_DIRECT_SCENE_BOX_PASSED"),
        "missing pass marker in {stdout}"
    );
    let style_failure = run(&seeded_style_bin)
        .expect_err("reverting solidDirect must fail on sibling ScopedPaintLayer")
        .to_string();
    assert!(
        style_failure.contains("exit status: 2")
            && style_failure.contains(
                "dynamic borderless SceneBox must not allocate a sibling ScopedPaintLayer"
            ),
        "unexpected failure in seeded Style.swift: {style_failure}"
    );
    let recycle_failure = run(&seeded_recycle_bin)
        .expect_err("omitting view.backgroundColor clear in RowRecycle must lose in-place fill")
        .to_string();
    assert!(
        recycle_failure.contains("exit status: 2")
            && recycle_failure.contains(
                "in-place recycled dynamic SceneBox after MotionHost reset must restore fill"
            ),
        "unexpected failure in seeded RowRecycle.swift: {recycle_failure}"
    );
    let ground_failure = run(&seeded_ground_bin)
        .expect_err("freezing FitSheet ground to CGColor must miss dark flip")
        .to_string();
    assert!(
        ground_failure.contains("exit status: 2")
            && ground_failure
                .contains("FitSheet dynamic ground must track dark flip without restyle"),
        "unexpected failure in seeded opaqueGroundColor: {ground_failure}"
    );
    let grouped_failure = run(&seeded_grouped_bin)
        .expect_err("omitting paintGroupedLines in refreshDirectPaint must keep stale separator")
        .to_string();
    assert!(
        grouped_failure.contains("exit status: 2")
            && grouped_failure.contains("grouped separator must recolor to light on scope change"),
        "unexpected failure in seeded refreshDirectPaint: {grouped_failure}"
    );
    let scopes_failure = run(&seeded_scopes_bin)
        .expect_err("skipping direct-box branch in presentColourScopes must miss viewport ground")
        .to_string();
    assert!(
        scopes_failure.contains("exit status: 2")
            && scopes_failure.contains(
                "presentColourScopes must update viewport ground for direct root SceneBox"
            ),
        "unexpected failure in seeded ColourScopes.swift: {scopes_failure}"
    );
}

const HALF_OPAQUE_SHEET_HARNESS: &str = r#"
struct InspectorModalProbe {
  var inspectorFills: (owner: ObjectIdentifier?, route: UInt32, scroll: UInt32) = (nil, 0, 0)
}
struct ChromeProbe {
  var implicit_backgrounds: UInt32 = 1
  var scroll: UInt32 = 0
}
extension SessionView {
  var modals: InspectorModalProbe {
    get { (objc_getAssociatedObject(self, Self.modalsKey) as? Box<InspectorModalProbe>)?.value ?? InspectorModalProbe() }
    set { objc_setAssociatedObject(self, Self.modalsKey, Box(newValue), .OBJC_ASSOCIATION_RETAIN_NONATOMIC) }
  }
  var entryByNode: [UInt32: ExactSceneEntry] {
    get { (objc_getAssociatedObject(self, Self.entryKey) as? Box<[UInt32: ExactSceneEntry]>)?.value ?? [:] }
    set { objc_setAssociatedObject(self, Self.entryKey, Box(newValue), .OBJC_ASSOCIATION_RETAIN_NONATOMIC) }
  }
  var controllers: [UInt64: UIViewController] {
    get { (objc_getAssociatedObject(self, Self.ctrlKey) as? Box<[UInt64: UIViewController]>)?.value ?? [:] }
    set { objc_setAssociatedObject(self, Self.ctrlKey, Box(newValue), .OBJC_ASSOCIATION_RETAIN_NONATOMIC) }
  }
  func chrome(_ id: UInt32) -> ChromeProbe? { ChromeProbe() }
  private final class ModalsKey {}
  private final class EntryKey {}
  private final class CtrlKey {}
  private static let modalsKey = unsafeBitCast(ModalsKey.self, to: UnsafeRawPointer.self)
  private static let entryKey = unsafeBitCast(EntryKey.self, to: UnsafeRawPointer.self)
  private static let ctrlKey = unsafeBitCast(CtrlKey.self, to: UnsafeRawPointer.self)
}
final class Box<T> {
  var value: T
  init(_ value: T) { self.value = value }
}

@main
@MainActor
struct HalfOpaqueSheetMain {
  static let lightBytes = [242, 242, 247, 255]

  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func bytes(_ color: UIColor?, in traits: UITraitCollection) -> [Int] {
    guard let color else { return [] }
    var (r, g, b, a) = (CGFloat(0), CGFloat(0), CGFloat(0), CGFloat(0))
    guard color.resolvedColor(with: traits).getRed(&r, green: &g, blue: &b, alpha: &a) else {
      return []
    }
    return [r, g, b, a].map { Int(($0 * 255).rounded()) }
  }

  static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
    host.overrideUserInterfaceStyle = .light
    host.updateTraitsIfNeeded()
    let s = host.snapshot!

    let box = SceneBox(frame: CGRect(x: 0, y: 0, width: 320, height: 240))
    box.host = host
    box.tag = 1
    host.views[1] = box
    host.addSubview(box)
    var node = ExactSceneNode()
    node.node = 1; node.width = 320; node.height = 240
    s.nodes[1] = node

    var halfOpaque = ExactScenePaint()
    halfOpaque.background_light = 0xf2f2f7ff
    halfOpaque.background_dark = 0x1c1c1e80
    s.paints[1] = halfOpaque
    host.style(1)

    let vc = UIViewController()
    let content = UIView(frame: CGRect(x: 0, y: 0, width: 320, height: 320))
    vc.view = content
    content.overrideUserInterfaceStyle = .light
    content.updateTraitsIfNeeded()
    var entry = ExactSceneEntry()
    entry.node = 1
    entry.visit = 7
    entry.modal_group = 1
    entry.presentation = UInt32(ScenePresentation.sheet.rawValue)
    host.entryByNode[1] = entry
    host.controllers[7] = vc

    let body = CGRect(x: 0, y: 0, width: 320, height: 240)
    let lightTraits = UITraitCollection(userInterfaceStyle: .light)

    // Light baseline: both FitSheet and InspectorPaint apply the opaque light fill.
    applyFitSheetGround(content, body, box.layer, traits: host.traitCollection)
    check(
      bytes(content.backgroundColor, in: lightTraits) == lightBytes,
      "FitSheet light baseline must match opaque light fill"
    )
    content.backgroundColor = .systemBackground
    paintInspectorSheet(host, 1)
    check(
      bytes(content.backgroundColor, in: lightTraits) == lightBytes,
      "InspectorPaint light baseline must match opaque light fill"
    )

    // Session flips dark BEFORE sheet content traits update (still .light).
    host.overrideUserInterfaceStyle = .dark
    host.updateTraitsIfNeeded()
    applyFitSheetGround(content, body, box.layer, traits: host.traitCollection)
    check(
      content.backgroundColor == .systemBackground,
      "FitSheet must use session traits when dark fill is translucent; got \(bytes(content.backgroundColor, in: lightTraits))"
    )
    content.backgroundColor = UIColor(red: 242 / 255, green: 242 / 255, blue: 247 / 255, alpha: 1)
    paintInspectorSheet(host, 1)
    check(
      content.backgroundColor == .systemBackground,
      "InspectorPaint must use session traits when dark fill is translucent; got \(bytes(content.backgroundColor, in: lightTraits))"
    )

    // Sheet catches up to .dark, then session flips back to .light BEFORE sheet updates.
    content.overrideUserInterfaceStyle = .dark
    content.updateTraitsIfNeeded()
    host.overrideUserInterfaceStyle = .light
    host.updateTraitsIfNeeded()
    applyFitSheetGround(content, body, box.layer, traits: host.traitCollection)
    check(
      bytes(content.backgroundColor, in: lightTraits) == lightBytes,
      "FitSheet must restore opaque light fill using session traits while sheet is still dark"
    )
    content.backgroundColor = .systemBackground
    paintInspectorSheet(host, 1)
    check(
      bytes(content.backgroundColor, in: lightTraits) == lightBytes,
      "InspectorPaint must restore opaque light fill using session traits while sheet is still dark"
    )
    print("HALF_OPAQUE_SHEET_PASSED")
    exit(0)
  }
}
"#;

#[test]
fn half_opaque_sheet_ground_uses_session_traits_without_colour_scopes_and_refuses_seeds() {
    let style = root().join("apple/swift/Style.swift");
    let fit_src = fs::read_to_string(root().join("apple/swift/FitSheet.swift")).unwrap();
    let inspector_src =
        fs::read_to_string(root().join("apple/swift/InspectorPaint.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let fit_path = tmp.path().join("FitSheet.swift");
    let inspector_path = tmp.path().join("InspectorPaint.swift");
    let harness_path = tmp.path().join("Harness.swift");
    fs::write(&fit_path, &fit_src).unwrap();
    fs::write(&inspector_path, &inspector_src).unwrap();
    fs::write(
        &harness_path,
        [BOX_HOST, HALF_OPAQUE_SHEET_HARNESS].concat(),
    )
    .unwrap();

    let bin = tmp.path().join("half_opaque_sheet");
    compile_scene(
        &[&style, &fit_path, &inspector_path, &harness_path],
        &bin,
        true,
        true,
    );
    let run = Command::new(&bin).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );

    let fit_seed = fit_src.replacen(
        "traits ?? content.traitCollection",
        "content.traitCollection",
        1,
    );
    assert_ne!(fit_seed, fit_src, "W1 FitSheet traits anchor must exist");
    let fit_seed_path = tmp.path().join("FitSheetSeed.swift");
    fs::write(&fit_seed_path, &fit_seed).unwrap();
    compile_scene(
        &[&style, &fit_seed_path, &inspector_path, &harness_path],
        &bin,
        true,
        true,
    );
    let run = Command::new(&bin).output().unwrap();
    assert_eq!(run.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run.stderr)
        .contains("FitSheet must use session traits when dark fill is translucent"));

    let inspector_seed = inspector_src.replacen(
        "sheetGroundTraits(host, content)",
        "content.traitCollection",
        1,
    );
    assert_ne!(
        inspector_seed, inspector_src,
        "W1 InspectorPaint traits anchor must exist"
    );
    let inspector_seed_path = tmp.path().join("InspectorPaintSeed.swift");
    fs::write(&inspector_seed_path, &inspector_seed).unwrap();
    compile_scene(
        &[&style, &fit_path, &inspector_seed_path, &harness_path],
        &bin,
        true,
        true,
    );
    let run = Command::new(&bin).output().unwrap();
    assert_eq!(run.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run.stderr)
        .contains("InspectorPaint must use session traits when dark fill is translucent"));
}
