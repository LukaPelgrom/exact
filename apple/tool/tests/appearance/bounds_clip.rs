#![cfg(target_os = "macos")]

//! Whole-box clips with square corners or one circular radius can use the layer's bounds.
//! A shape mask can cost an offscreen pass on every frame the view moves.

use super::solid_direct_corner_radius::{compile_swift, BOX_HOST};
use exact_apple_tool::root;
use std::fs;
use std::process::Command;

#[test]
fn whole_box_clip_uses_the_layer_bounds() {
    let temp = tempfile::tempdir().unwrap();
    let harness = temp.path().join("Probe.swift");
    let style = root().join("apple/swift/Style.swift");
    let bin = temp.path().join("bounds_clip");
    fs::write(
        &harness,
        [
            BOX_HOST,
            r#"
@main @MainActor struct Probe {
  static func paint(_ r: [(Float, Float)]) -> ExactScenePaint {
    var p = ExactScenePaint()
    (p.background_light, p.background_dark) = (0x153f6aff, 0x153f6aff)
    (p.top_left_x, p.top_left_y, p.top_right_x, p.top_right_y) = (r[0].0, r[0].1, r[1].0, r[1].1)
    (p.bottom_right_x, p.bottom_right_y) = (r[2].0, r[2].1)
    (p.bottom_left_x, p.bottom_left_y) = (r[3].0, r[3].1)
    return p
  }
  static func main() {
    let host = SessionView()
    let scene = host.snapshot!
    let box = SceneBox(frame: CGRect(x: 0, y: 0, width: 120, height: 80))
    box.host = host
    box.tag = 1
    host.views[1] = box
    host.addSubview(box)
    var node = ExactSceneNode()
    node.node = 1
    node.width = 120
    node.height = 80
    scene.nodes[1] = node
    var clip = ExactSceneClipRect()
    (clip.width, clip.height) = (120, 80)
    scene.clips[1] = clip
    let all: CACornerMask = [
      .layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner,
    ]
    func bounded(_ radius: CGFloat, _ corners: CACornerMask, _ step: String) {
      let l = box.layer
      guard l.mask == nil, l.masksToBounds, l.cornerRadius == radius,
        radius == 0 || (l.maskedCorners == corners && l.cornerCurve == .circular)
      else {
        fputs("whole-box clip kept a shape mask: \(step)", stderr)
        exit(2)
      }
    }
    func shaped(_ step: String) {
      guard box.layer.mask is CAShapeLayer, !box.layer.masksToBounds,
        box.layer.maskedCorners == all, box.layer.cornerRadius == 0
      else {
        fputs("shape clip lost its mask: \(step)", stderr)
        exit(3)
      }
    }
    host.style(1)
    bounded(0, all, "square")
    scene.paints[1] = paint(Array(repeating: (16, 16), count: 4))
    host.style(1)
    bounded(16, all, "uniform")
    scene.paints[1] = paint([(15, 15), (0, 0), (15, 15), (0, 0)])
    host.style(1)
    bounded(15, [.layerMinXMinYCorner, .layerMaxXMaxYCorner], "two corners")
    // Only the two rounded corners exclude the child.
    let child = UIControl(frame: box.bounds)
    box.addSubview(child)
    for (point, hits) in [
      (CGPoint(x: 1, y: 1), false), (CGPoint(x: 119, y: 1), true),
      (CGPoint(x: 119, y: 79), false), (CGPoint(x: 1, y: 79), true),
      (CGPoint(x: 60, y: 40), true),
    ] where (box.hitTest(point, with: nil) === child) != hits {
      fputs("cut corner hit: \(point)", stderr)
      exit(5)
    }
    child.removeFromSuperview()
    scene.paints[1] = paint([(41, 41), (0, 0), (0, 0), (0, 0)])
    host.style(1)
    shaped("one corner exceeds half the height")
    scene.paints[1] = paint([(10, 10), (20, 20), (10, 10), (10, 10)])
    host.style(1)
    shaped("unequal radii")
    scene.paints[1] = paint(Array(repeating: (10, 20), count: 4))
    host.style(1)
    shaped("elliptical radii")
    scene.paints[1] = paint(Array(repeating: (16, 16), count: 4))
    (clip.x, clip.width) = (4, 112)
    scene.clips[1] = clip
    host.style(1)
    shaped("inset clip")
    scene.paints[1] = nil
    (clip.x, clip.width) = (0, 119.9375)
    scene.clips[1] = clip
    host.style(1)
    shaped("one sixteenth inset at the trailing edge")
    scene.paints[1] = paint([(16, 16), (0, 0), (16, 16), (0, 0)])
    (clip.x, clip.width) = (0, 120)
    scene.clips[1] = clip
    host.style(1)
    bounded(16, [.layerMinXMinYCorner, .layerMaxXMaxYCorner], "back to the whole box")
    scene.clips[1] = nil
    scene.paints[1] = paint(Array(repeating: (16, 16), count: 4))
    host.style(1)
    guard box.layer.mask == nil, !box.layer.masksToBounds, box.layer.maskedCorners == all,
      box.layer.cornerRadius == 16
    else {
      fputs("removed clip still clips", stderr)
      exit(4)
    }
    // Clip rectangles come in sixteenths of a point; frames come in device pixels.
    scene.paints[1] = nil
    (node.width, node.height) = (56 / 3, 56 / 3)
    scene.nodes[1] = node
    (clip.width, clip.height) = (18.6875, 18.6875)
    scene.clips[1] = clip
    host.style(1)
    bounded(0, all, "quantized clip")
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
    let seeded = source.replacen("if boundsClipping {", "if view is UILabel {", 1);
    assert_ne!(source, seeded);
    let path = temp.path().join("Masked.swift");
    fs::write(&path, seeded).unwrap();
    compile_swift(&[&path, &harness], &bin, true);
    let run = Command::new(&bin).output().unwrap();
    assert_eq!(run.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run.stderr).contains("whole-box clip kept a shape mask"));
    let seeded = source.replacen("?? inBoundsClipCutout(view.layer, point)", "?? false", 1);
    assert_ne!(source, seeded);
    fs::write(&path, seeded).unwrap();
    compile_swift(&[&path, &harness], &bin, true);
    let run = Command::new(&bin).output().unwrap();
    assert_eq!(run.status.code(), Some(5));
    assert!(String::from_utf8_lossy(&run.stderr).contains("cut corner hit"));
}
