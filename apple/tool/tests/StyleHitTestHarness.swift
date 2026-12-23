import Foundation
import UIKit

typealias SceneScrollBase = UIScrollView
typealias SceneControlBase = UIControl
extension SceneBox { func refreshScopedPaint(after _: UITraitCollection?) {} }
func isSceneScrollSurface(_ view: UIView) -> Bool { view is SceneScroll }
func hasGestureBridge(_ view: UIView) -> Bool { false }
@MainActor func hasMenuInteraction(_ view: UIView) -> Bool {
  view.interactions.contains { $0 is UIContextMenuInteraction || $0 is UIEditMenuInteraction }
}

struct ExactScenePaintOrder {
  var node: UInt32 = 0
  var rank: Int32 = 0
}
struct ExactSceneClipRect {
  var x: Float = 0
  var y: Float = 0
  var width: Float = 0
  var height: Float = 0
}
struct ExactSceneSlop {
  var top: Float = 0
  var left: Float = 0
  var bottom: Float = 0
  var right: Float = 0
}
struct ExactSceneTextColour {
  var light: UInt32 = 0
  var dark: UInt32 = 0
}
struct ExactScenePaint {
  var background_light: UInt32 = 0
  var background_dark: UInt32 = 0
  var top: Float = 0
  var right: Float = 0
  var bottom: Float = 0
  var left: Float = 0
  var top_light: UInt32 = 0
  var top_dark: UInt32 = 0
  var right_light: UInt32 = 0
  var right_dark: UInt32 = 0
  var bottom_light: UInt32 = 0
  var bottom_dark: UInt32 = 0
  var left_light: UInt32 = 0
  var left_dark: UInt32 = 0
  var top_left_x: Float = 0
  var top_left_y: Float = 0
  var top_right_x: Float = 0
  var top_right_y: Float = 0
  var bottom_right_x: Float = 0
  var bottom_right_y: Float = 0
  var bottom_left_x: Float = 0
  var bottom_left_y: Float = 0
}
enum SceneTable { case paintorder, cliprect, slop, textcolour, paint }
enum SceneFlag {
  static let pressable: UInt32 = 1 << 0
  static let editable: UInt32 = 1 << 1
  static let stickyTopHeader: UInt32 = 1 << 30
}
struct ExactSceneNode {
  var node: UInt32
  var flags: UInt32
  var frame: CGRect
}
final class Snapshot {
  var nodes: [UInt32: ExactSceneNode] = [:]
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  var ranks: [UInt32: ExactScenePaintOrder] = [:]
  var parents: [UInt32: Int64] = [:]
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    table == .paintorder ? ranks[id] as? T : nil
  }
  func parent(_ id: UInt32) -> Int64 { parents[id] ?? -1 }
  func children(_ id: UInt32) -> [UInt32] { parents.keys.filter { parents[$0] == Int64(id) } }
}
@MainActor func outerShadowLayers(_ host: SessionView, _ id: UInt32) -> [CALayer] {
  host.shadows[id] ?? []
}
@MainActor func prunesHits(_ view: UIView) -> Bool {
  var parent: UIView? = view
  while let here = parent {
    if let session = here as? SessionView {
      session.childTests += 1
      return session.prunesHits
    }
    parent = here.superview
  }
  return true
}
@MainActor func resultParent(_ host: SessionView, _ id: UInt32) -> UIView? {
  host.resultsRoot == id ? host : nil
}
final class SessionView: UIView {
  var resultsRoot: UInt32?
  var prunesHits = true
  var childTests = 0
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var shadows: [UInt32: [CALayer]] = [:]
  var layers: [UInt32: CALayer] = [:]
  var paintCache: [ObjectIdentifier: LayerPaint] = [:]
  var inkCache: [UInt64: UIColor] = [:]
  var paintOrderNodes = Set<UInt32>()
  func placement(_ id: UInt32) -> (UIView, CGRect)? { nil }
  func takePooledLayer() -> CALayer? { nil }
  func poolRemovedLayer(_ layer: CALayer) {}
  func frameLayer(_ layer: CALayer, _ rect: CGRect) { layer.frame = rect }
  func placeLayer(_ layer: CALayer, below: CALayer, in parent: CALayer) {}
  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    sceneHit(self, point, event)
  }
}

@main
@MainActor
struct StyleHitTestMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 200, height: 200))

    // 1. Sibling with higher layer.zPosition added EARLIER in subviews must win hitTest.
    let elevated = SceneControl(frame: CGRect(x: 20, y: 20, width: 100, height: 100))
    elevated.tag = 1
    elevated.layer.zPosition = 10

    let lower = SceneControl(frame: CGRect(x: 20, y: 20, width: 100, height: 100))
    lower.tag = 2
    lower.layer.zPosition = 0

    host.addSubview(elevated)
    host.addSubview(lower)

    let hit1 = host.hitTest(CGPoint(x: 60, y: 60), with: nil)
    check(hit1 === elevated, "higher zPosition child must win hitTest; got tag=\(hit1?.tag ?? -1)")

    // 2. Negative zPosition behind default (0) loses even when added LATER.
    let negative = SceneControl(frame: CGRect(x: 20, y: 20, width: 100, height: 100))
    negative.tag = 3
    negative.layer.zPosition = -5
    host.addSubview(negative)
    elevated.layer.zPosition = 0
    let hit2 = host.hitTest(CGPoint(x: 60, y: 60), with: nil)
    check(
      hit2 === lower,
      "zPosition 0 must beat later sibling with zPosition -5; got tag=\(hit2?.tag ?? -1)")

    // 3. Equal zPosition preserves reverse subview order (later sibling wins).
    negative.layer.zPosition = 5
    elevated.layer.zPosition = 5
    let hit3 = host.hitTest(CGPoint(x: 60, y: 60), with: nil)
    check(
      hit3 === negative, "equal zPosition must prefer later subview; got tag=\(hit3?.tag ?? -1)")

    // 4. All zPosition == 0 fast path preserves reverse subview order.
    elevated.layer.zPosition = 0
    lower.layer.zPosition = 0
    negative.layer.zPosition = 0
    let hit4 = host.hitTest(CGPoint(x: 60, y: 60), with: nil)
    check(
      hit4 === negative, "all zero zPosition must prefer later subview; got tag=\(hit4?.tag ?? -1)")

    // Count ordering reads separately because UIKit can read depth when converting a point.
    for count in [1, 8, 80] {
      var reads = Array(repeating: 0, count: count)
      _ = sceneHitOrder(count) { i in
        reads[i] += 1
        return i == 0 ? 1 : 0
      }
      let expected = count == 1 ? 0 : 1
      check(
        reads.allSatisfy { $0 == expected }, "unexpected depth reads for \(count) rows: \(reads)")
    }
    check(sceneHitOrder(80) { _ in 0 } == nil, "zero depths need no ordering array")

    // 5. The later sibling wins a tie at the highest depth in a long list.
    let list = SessionView(frame: host.bounds)
    let rows = (0..<80).map { i -> SceneControl in
      let row = SceneControl(frame: CGRect(x: 20, y: 20, width: 100, height: 100))
      row.tag = 100 + i
      list.addSubview(row)
      return row
    }
    rows[30].layer.zPosition = 2
    rows[50].layer.zPosition = 2
    rows[70].layer.zPosition = 1
    rows[79].layer.zPosition = -1
    let hit5 = list.hitTest(CGPoint(x: 60, y: 60), with: nil)
    check(hit5 === rows[50], "later of two raised rows must win; got tag=\(hit5?.tag ?? -1)")
    rows[50].isHidden = true
    rows[30].isHidden = true
    let hit6 = list.hitTest(CGPoint(x: 60, y: 60), with: nil)
    check(
      hit6 === rows[70], "next depth must win when raised rows hide; got tag=\(hit6?.tag ?? -1)")
    rows[70].isHidden = true
    let hit7 = list.hitTest(CGPoint(x: 60, y: 60), with: nil)
    check(
      hit7 === rows[78], "last zero-depth row must beat a lowered one; got tag=\(hit7?.tag ?? -1)")

    // Two transparent wrappers have no UIView. The nested input must paint
    // with the positioned wrapper above the earlier sibling and take its tap.
    let scene = host.snapshot!
    scene.nodes[1] = ExactSceneNode(node: 1, flags: 0, frame: elevated.frame)
    scene.nodes[2] = ExactSceneNode(node: 2, flags: 0, frame: lower.frame)
    host.views = [1: elevated, 2: lower]
    scene.parents = [2: 3, 3: 4]
    scene.ranks = [1: .init(node: 1, rank: 1), 4: .init(node: 4, rank: 1)]
    host.paintOrderNodes = [1, 4]
    host.style(1)
    host.style(2)
    check(lower.layer.zPosition == 1, "positioned wrapper lost its paint rank")
    check(host.hitTest(CGPoint(x: 60, y: 60), with: nil) === lower, "nested input lost its tap")
    let backing = CALayer()
    host.layers[2] = backing
    host.applyPaintOrder(2, scene)
    check(backing.zPosition == 1, "backing layer lost its paint rank")
    host.resultsRoot = 4
    host.applyPaintOrder(2, scene)
    check(
      lower.layer.zPosition == 0 && backing.zPosition == 0,
      "the result root covered the system preview")
    host.resultsRoot = nil
    host.applyPaintOrder(2, scene)
    check(lower.layer.zPosition == 1 && backing.zPosition == 1, "the released root lost its rank")
    host.views[3] = UIView()
    host.applyPaintOrder(2, scene)
    check(lower.layer.zPosition == 0 && backing.zPosition == 0, "rank crossed a mounted parent")
    host.views[3] = nil
    scene.ranks[2] = .init(node: 2, rank: -2)
    host.paintOrderNodes.insert(2)
    host.resultsRoot = 4
    host.style(2)
    host.resultsRoot = nil
    check(lower.layer.zPosition == -2, "explicit child rank changed")
    scene.ranks = [:]
    host.paintOrderNodes.removeAll()
    host.style(2)
    check(lower.layer.zPosition == 0, "removed rank survived")

    if #available(iOS 26.0, *) {
      // A positive sublayer zPosition paints through UIKit's own scroll edge.
      let scroll = SceneScroll(frame: host.bounds)
      host.addSubview(scroll)
      scroll.addSubview(lower)
      scroll.addSubview(elevated)
      host.views[5] = scroll
      host.layers[2] = backing
      scene.parents = [1: 5, 2: 3, 3: 4, 4: 5]
      check(host.applyPaintOrder(1, scene) == 0, "ordinary content changed native edge sampling")
      scene.ranks[4] = .init(node: 4, rank: 1)
      host.paintOrderNodes.insert(4)
      _ = host.preparePaintOrder(scene, changed: nil)
      let plain = host.applyPaintOrder(1, scene)
      let positioned = host.applyPaintOrder(2, scene)
      check(positioned == 0, "positioned content obscures the native scroll edge")
      check(plain < positioned && backing.zPosition == positioned, "scroll order lost a layer")
      scroll.host = host
      scroll.tag = 5
      scroll.layer.insertSublayer(backing, below: lower.layer)
      let shadows = [CALayer(), CALayer()]
      host.shadows[2] = shadows
      for shadow in shadows { scroll.layer.insertSublayer(shadow, below: backing) }
      let edge = CALayer()
      scroll.layer.insertSublayer(edge, at: 0)
      let views = scroll.subviews
      let offset = scroll.contentOffset
      scroll.lowerBarContent()
      let expected = shadows + [backing, lower.layer, elevated.layer, edge]
      check(
        scroll.layer.sublayers!.filter(expected.contains) == expected,
        "shadow or edge order changed")
      check(scroll.subviews == views && scroll.contentOffset == offset, "bar layout moved content")
      check(
        scroll.hitTest(CGPoint(x: 60, y: 60), with: nil) === lower, "scroll content lost its tap")
      scene.ranks[1] = .init(node: 1, rank: -2)
      host.paintOrderNodes.insert(1)
      check(host.applyPaintOrder(1, scene) < plain, "negative scroll rank moved forward")
      scene.ranks[1]?.rank = 200
      _ = host.preparePaintOrder(scene, changed: [5])
      let front = host.applyPaintOrder(1, scene)
      check(
        front == 0 && host.applyPaintOrder(2, scene) < front,
        "scroll order did not follow a new maximum")
      check(
        scroll.hitTest(CGPoint(x: 60, y: 60), with: nil) === elevated, "tap ignored the new maximum"
      )
      host.views[3] = UIView()
      check(host.applyPaintOrder(2, scene) == 0, "scroll rank crossed a mounted parent")
      host.paintOrderNodes.removeAll()
      scene.ranks.removeAll()
      check(
        host.preparePaintOrder(scene, changed: [5]).contains(5),
        "unchanged siblings skipped after removal")
      check(host.applyPaintOrder(1, scene) == 0, "removed elevation shifted ordinary content")
      print("STYLE_SCROLL_EDGE_CHECKED")
    }

    // A non-pressable view hosting a UIEditMenuInteraction or UIContextMenuInteraction receives hits.
    final class MenuDelegate: NSObject, UIContextMenuInteractionDelegate {
      func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction, configurationForMenuAtLocation location: CGPoint
      ) -> UIContextMenuConfiguration? { nil }
    }
    let menuHost = SceneBox(frame: CGRect(x: 130, y: 130, width: 50, height: 50))
    menuHost.host = host
    menuHost.tag = 6
    scene.nodes[6] = ExactSceneNode(node: 6, flags: 0, frame: menuHost.frame)
    host.addSubview(menuHost)
    check(
      menuHost.hitTest(CGPoint(x: 20, y: 20), with: nil) == nil,
      "plain non-pressable SceneBox must not intercept hits"
    )
    let editMenu = UIEditMenuInteraction(delegate: nil)
    menuHost.addInteraction(editMenu)
    check(
      menuHost.hitTest(CGPoint(x: 20, y: 20), with: nil) === menuHost
        && host.hitTest(CGPoint(x: 150, y: 150), with: nil) === menuHost,
      "SceneBox with UIEditMenuInteraction must receive hits"
    )
    menuHost.removeInteraction(editMenu)
    let menuDelegate = MenuDelegate()
    let contextMenu = UIContextMenuInteraction(delegate: menuDelegate)
    menuHost.addInteraction(contextMenu)
    check(
      menuHost.hitTest(CGPoint(x: 20, y: 20), with: nil) === menuHost
        && host.hitTest(CGPoint(x: 150, y: 150), with: nil) === menuHost,
      "SceneBox with UIContextMenuInteraction must receive hits"
    )
    menuHost.removeInteraction(contextMenu)
    withExtendedLifetime(menuDelegate) {}

    checkPrunedHits()
    print("STYLE_ZPOSITION_HITTEST_PASSED")
    exit(0)
  }

  // Pruning children whose reach misses the point must find the same view as the full walk.
  static func checkPrunedHits() {
    var seed: UInt64 = 0x9e37_79b9_7f4a_7c15
    func next() -> UInt64 {
      seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
      return seed >> 33
    }
    func roll(_ n: Int) -> Int { Int(next() % UInt64(n)) }
    func span(_ lo: CGFloat, _ hi: CGFloat) -> CGFloat {
      lo + (hi - lo) * CGFloat(roll(1000)) / 1000
    }
    final class Generous: UIView {
      override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        bounds.insetBy(dx: -40, dy: -40).contains(point)
      }
    }
    final class Grabby: SceneBox {
      override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        bounds.insetBy(dx: -20, dy: -20).contains(point) ? self : super.hitTest(point, with: event)
      }
    }
    class Honest: UIView {
      @objc var sceneHitArea: CGRect { bounds }
      override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        sceneHitArea.contains(point)
      }
    }
    final class Fibber: Honest {
      override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        bounds.insetBy(dx: -20, dy: -20).contains(point)
      }
    }
    class Wide: UIView {
      @objc var sceneHitArea: CGRect { bounds.insetBy(dx: -20, dy: -20) }
      override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        bounds.insetBy(dx: -20, dy: -20).contains(point)
      }
    }
    final class Narrow: Wide {
      override var sceneHitArea: CGRect { bounds }
    }
    func grow(_ host: SessionView, _ parent: UIView, _ depth: Int) {
      for _ in 0..<(depth > 4 ? 0 : roll(4)) {
        let w = span(0, 120)
        let h = span(0, 120)
        let frame = CGRect(
          x: span(-40, parent.bounds.width), y: span(-40, parent.bounds.height), width: w, height: h
        )
        let view: UIView
        switch roll(10) {
        case 7: view = Grabby(frame: frame)
        case 8: view = Fibber(frame: frame)
        case 9 where depth < 3:
          let nested = SessionView(frame: frame)
          parent.addSubview(nested)
          grow(nested, nested, depth + 1)
          continue
        case 0:
          let control = SceneControl(frame: frame)
          control.slop = UIEdgeInsets(
            top: -span(0, 20), left: -span(0, 20), bottom: -span(0, 20), right: -span(0, 20))
          view = control
        case 1:
          let scroll = SceneScroll(frame: frame)
          scroll.clipsToBounds = roll(2) == 0
          scroll.contentSize = CGSize(width: w * 2, height: h * 3)
          scroll.contentOffset = CGPoint(x: span(0, w), y: span(0, h * 2))
          view = scroll
        case 2: view = UIView(frame: frame)
        case 3: view = Generous(frame: frame)
        case 4:
          let label = UILabel(frame: frame)
          label.isUserInteractionEnabled = true
          view = label
        default: view = SceneBox(frame: frame)
        }
        if !(view is UIScrollView) && roll(3) == 0 { view.tag = 1 + roll(500) }
        if roll(4) == 0 { view.clipsToBounds = true }
        if roll(5) == 0 { view.layer.zPosition = CGFloat(roll(5)) - 2 }
        if roll(6) == 0 {
          view.transform = CGAffineTransform(rotationAngle: span(-1, 1)).scaledBy(
            x: roll(4) == 0 ? 0 : span(0.5, 1.5), y: span(0.5, 1.5))
        }
        if roll(12) == 0 { view.isHidden = true }
        if roll(6) == 0 {
          let mask = CAShapeLayer()
          let box = CGRect(
            x: span(-30, w), y: span(-30, h), width: span(0, w + 30), height: span(0, h + 30))
          mask.path = UIBezierPath(roundedRect: box, cornerRadius: span(0, 20)).cgPath
          mask.frame = CGRect(x: span(-10, 10), y: span(-10, 10), width: w, height: h)
          view.layer.mask = mask
        }
        (view as? SceneBox)?.host = host
        (view as? SceneScroll)?.host = host
        parent.addSubview(view)
        grow(host, view, depth + 1)
      }
    }
    func everything(_ root: UIView) -> [UIView] {
      var all: [UIView] = []
      var pending = root.subviews
      while let view = pending.popLast() {
        all.append(view)
        pending += view.subviews
      }
      return all
    }
    // UIKit can repeat the same point within one event.
    func hits(_ host: SessionView, pruned: Bool) -> [UIView?] {
      for case let session as SessionView in [host] + everything(host) {
        session.prunesHits = pruned
      }
      var found: [UIView?] = []
      for x in stride(from: CGFloat(-60), through: 320, by: 3.5) {
        for y in stride(from: CGFloat(-60), through: 320, by: 3.5) {
          found.append(host.hitTest(CGPoint(x: x, y: y), with: nil))
          found.append(host.hitTest(CGPoint(x: x, y: y), with: nil))
        }
      }
      return found
    }
    func same(_ full: [UIView?], _ pruned: [UIView?], _ round: Int, _ phase: String) {
      for (i, (a, b)) in zip(full, pruned).enumerated() where a !== b {
        check(
          false,
          "pruned hit differs in round \(round) \(phase) at point \(i): \(String(describing: a)) vs \(String(describing: b))"
        )
      }
    }
    do {
      let host = SessionView(frame: CGRect(x: 0, y: 0, width: 260, height: 260))
      let box = SceneBox(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
      let scroll = SceneScroll(frame: CGRect(x: 0, y: 0, width: 50, height: 50))
      scroll.clipsToBounds = false
      let control = SceneControl(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
      box.host = host
      scroll.host = host
      host.addSubview(box)
      box.addSubview(scroll)
      scroll.addSubview(control)
      check(host.hitTest(CGPoint(x: 140, y: 140), with: nil) === host, "empty corner took a hit")
      scroll.contentOffset = CGPoint(x: -130, y: -130)
      check(
        host.hitTest(CGPoint(x: 140, y: 140), with: nil) === control,
        "scrolled content lost its tap")
    }
    do {
      let host = SessionView(frame: CGRect(x: 0, y: 0, width: 260, height: 260))
      let scroll = SceneScroll(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
      scroll.clipsToBounds = true
      scroll.contentSize = CGSize(width: 100, height: 300)
      let row = SceneBox(frame: .zero)
      let control = SceneControl(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
      scroll.host = host
      row.host = host
      host.addSubview(scroll)
      scroll.addSubview(row)
      row.addSubview(control)
      check(host.hitTest(CGPoint(x: 60, y: 60), with: nil) !== control, "empty row took a hit")
      // A list lays rows out again as it scrolls.
      scroll.contentOffset = CGPoint(x: 0, y: 30)
      control.frame.origin = CGPoint(x: 60, y: 90)
      check(
        host.hitTest(CGPoint(x: 60, y: 60), with: nil) === control,
        "clipped list layout lost its tap")
    }
    do {
      let host = SessionView(frame: CGRect(x: 0, y: 0, width: 260, height: 260))
      let grabby = Grabby(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
      grabby.clipsToBounds = true
      let fibber = Fibber(frame: CGRect(x: 100, y: 0, width: 20, height: 20))
      fibber.tag = 7
      fibber.clipsToBounds = true
      let box = SceneBox(frame: CGRect(x: 0, y: 100, width: 20, height: 20))
      let flat = SceneControl(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
      flat.transform = CGAffineTransform(scaleX: 0, y: 1)
      box.host = host
      host.addSubview(grabby)
      host.addSubview(fibber)
      host.addSubview(box)
      box.addSubview(flat)
      check(
        host.hitTest(CGPoint(x: 30, y: 10), with: nil) === grabby,
        "an overriding hit test lost its tap")
      check(
        host.hitTest(CGPoint(x: 130, y: 10), with: nil) === fibber,
        "a control's own point(inside:) lost its tap")
      let full: UIView? = {
        host.prunesHits = false
        defer { host.prunesHits = true }
        return host.hitTest(CGPoint(x: 85, y: 110), with: nil)
      }()
      check(
        host.hitTest(CGPoint(x: 85, y: 110), with: nil) === full, "a flattened child lost its tap")
    }
    do {
      let host = SessionView(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
      let inner = SessionView(frame: host.bounds)
      let front = SceneControl(frame: CGRect(x: 120, y: 0, width: 20, height: 20))
      let box = SceneBox(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
      let control = SceneControl(frame: box.bounds)
      host.addSubview(inner)
      host.addSubview(front)
      inner.addSubview(box)
      box.addSubview(control)
      let p = CGPoint(x: 85, y: 10)
      let q = CGPoint(x: 125, y: 10)
      func hit(_ target: UIView, _ message: String) {
        check(host.hitTest(p, with: nil) === target, message)
      }
      hit(inner, "empty corner intercepted")
      control.frame.origin.x = 80
      hit(control, "moved control lost its tap")
      control.layer.position.x -= 80
      hit(inner, "control held a stale tap")
      check(host.hitTest(q, with: nil) === front, "front sibling lost its tap")
      control.layer.position.x += 80
      hit(control, "nested session lost its tap after a layer move")
      control.removeFromSuperview()
      hit(inner, "removed control intercepted")
      box.addSubview(control)
      hit(control, "inserted control lost its tap")
      box.clipsToBounds = true
      hit(inner, "clipped control intercepted")
      box.clipsToBounds = false
      hit(control, "unclipped control lost its tap")
      control.frame.origin.x = 0
      hit(inner, "control intercepted before slop")
      control.slop.right = -80
      hit(control, "widened control lost its tap")

      let mask = CAShapeLayer()
      mask.frame = CGRect(x: 80, y: 0, width: 20, height: 20)
      mask.path = UIBezierPath(rect: mask.bounds).cgPath
      box.layer.mask = mask
      hit(control, "offset mask lost its tap")
      mask.frame = CGRect(x: 0, y: 0, width: 100, height: 100)
      mask.path = UIBezierPath(rect: mask.bounds).cgPath
      mask.setAffineTransform(CGAffineTransform(scaleX: 0, y: 1))
      hit(control, "flattened mask lost its tap")
      let narrow = Narrow(frame: CGRect(x: 50, y: 0, width: 20, height: 20))
      narrow.tag = 7
      narrow.clipsToBounds = true
      host.addSubview(narrow)
      hit(narrow, "an inherited point test lost its tap")
    }
    do {
      let host = SessionView(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
      var parent: UIView = host
      for _ in 0..<12 {
        let child = SceneBox(frame: CGRect(x: 1, y: 0, width: 20, height: 20))
        parent.addSubview(child)
        parent = child
      }
      let control = SceneControl(frame: CGRect(x: 80, y: 0, width: 20, height: 20))
      parent.addSubview(control)
      check(
        host.hitTest(CGPoint(x: 95, y: 10), with: nil) === control, "deep overflow lost its tap")
    }
    do {
      let host = SessionView(frame: CGRect(x: 0, y: 0, width: 320, height: 480))
      let button = SceneControl(frame: CGRect(x: 0, y: 0, width: 100, height: 44))
      host.addSubview(button)
      for i in 1...20 {
        let row = SceneBox(frame: CGRect(x: 0, y: 44 * i, width: 320, height: 44))
        row.addSubview(SceneBox(frame: CGRect(x: 0, y: 44, width: 320, height: 1)))
        host.addSubview(row)
      }
      for pruning in [true, false] {
        host.prunesHits = pruning
        host.childTests = 0
        check(host.hitTest(CGPoint(x: 10, y: 10), with: nil) === button, "row intercepted the tap")
        check(host.childTests == (pruning ? 21 : 41), "unexpected separator hit tests")
      }
    }
    for round in 0..<40 {
      let host = SessionView(frame: CGRect(x: 0, y: 0, width: 260, height: 260))
      grow(host, host, 0)
      _ = hits(host, pruned: true)
      same(hits(host, pruned: false), hits(host, pruned: true), round, "at rest")
      let all = everything(host)
      // Scrolling an unclipped list moves what reaches past it.
      for case let scroll as SceneScroll in all {
        scroll.contentOffset = CGPoint(x: span(-120, 120), y: span(-120, 120))
      }
      let scrolled = hits(host, pruned: true)
      same(hits(host, pruned: false), scrolled, round, "after scrolling")
      // Move views without applying a scene revision.
      for view in all where roll(3) == 0 { view.center.x += span(-60, 60) }
      let moved = hits(host, pruned: true)
      same(hits(host, pruned: false), moved, round, "after moving")
    }
    print("STYLE_PRUNED_HITS_MATCH")
  }
}
