import Foundation
import UIKit

enum SceneTable { case effect }
enum SceneFlag {
  static let disabled: UInt32 = 1 << 0
  static let editable: UInt32 = 1 << 1
}
struct ExactSceneEffect {
  var opacity: Float = 1
  var interactive: UInt32 = 1
  var disabled_styled: UInt32 = 0
}
struct ExactSceneNode {
  var flags: UInt32 = 0
  var generation: UInt32 = 1
}

final class Snapshot {
  var nodes: [UInt32: ExactSceneNode] = [:]
  var effects: [UInt32: ExactSceneEffect] = [:]
  var inertNodes: Set<UInt32> = []
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  var acceptedEditor: (UInt32, UInt32)?
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool {
    acceptedEditor?.0 == id && acceptedEditor?.1 == generation
  }
  func inert(_ id: UInt32) -> Bool { inertNodes.contains(id) }
  func fieldInert(_ id: UInt32) -> Bool { inert(id) }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    effects[id] as? T
  }
}

func nativeSearchField(_ view: UIView?) -> Bool { view is UISearchTextField }
func applyTextAreaGate(_: SessionView, _: UIView, enabled: Bool, node: ExactSceneNode) {}

final class SceneBox: UIView { weak var host: SessionView? }
final class SceneScroll: UIScrollView { weak var host: SessionView? }

final class SessionView: UIView {
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var layers: [UInt32: CALayer] = [:]
  func isNonInteractiveTextView(_ view: UIView) -> Bool { view is UILabel }
}

protocol TextInputView: UIView, UITextInput {
  var textInputHost: SessionView? { get }
  var textInputIsEnabled: Bool { get }
}
final class Editor: UITextField, TextInputView {
  weak var textInputHost: SessionView?
  var textInputIsEnabled: Bool { isEnabled }
  override var canBecomeFirstResponder: Bool { true }
  override func becomeFirstResponder() -> Bool { true }
}
final class KeyWindow: UIWindow { override var isKeyWindow: Bool { true } }
enum KeyboardHost {
  static func firstResponder(in _: UIView) -> UIView? { nil }
  static func owns(_: UIView, in _: SessionView) -> Bool { false }
}

@main
@MainActor
struct NativeAppearanceMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
    let s = host.snapshot!

    // Present node 1: interactive enabled box with pointer-events: none wrapper node 2.
    s.nodes[1] = ExactSceneNode(flags: 0)
    s.effects[1] = ExactSceneEffect(opacity: 1, interactive: 1, disabled_styled: 0)
    let box1 = SceneBox(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    box1.host = host
    box1.tag = 1
    host.views[1] = box1
    host.addSubview(box1)
    check(cssCanTraverse(box1) == true, "present interactive node must traverse")
    check(cssCanReceive(box1) == true, "present interactive node must receive")

    // Departing/stale view: still referenced in views[id], but node was removed from snapshot!
    s.nodes[2] = nil
    s.effects[2] = ExactSceneEffect(opacity: 1, interactive: 0, disabled_styled: 0)
    let departingTraverse = SceneBox(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    departingTraverse.host = host
    departingTraverse.tag = 2
    departingTraverse.isUserInteractionEnabled = false
    host.views[2] = departingTraverse
    host.addSubview(departingTraverse)

    let traverseResult = cssCanTraverse(departingTraverse)
    check(
      traverseResult == false,
      "removed node must return false from cssCanTraverse instead of crashing")

    s.nodes[3] = nil
    s.effects[3] = ExactSceneEffect(opacity: 1, interactive: 1, disabled_styled: 0)
    let departingReceive = SceneBox(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    departingReceive.host = host
    departingReceive.tag = 3
    host.views[3] = departingReceive
    host.addSubview(departingReceive)

    let receiveResult = cssCanReceive(departingReceive)
    check(
      receiveResult == false,
      "removed node must return false from cssCanReceive instead of crashing")

    // The navigation header covers its document subtree. Only the search gate
    // can disable the editor, even when a bound edit touches its appearance.
    let bar = UISearchBar()
    let editor = bar.searchTextField
    s.nodes[4] = ExactSceneNode(flags: SceneFlag.editable, generation: 7)
    s.acceptedEditor = (4, 7)
    s.inertNodes.insert(4)
    host.views[4] = editor
    editor.tag = 4
    host.addSubview(bar)
    let child = UIView()
    editor.addSubview(child)
    host.applyNativeAppearances([4], [])
    check(editor.isUserInteractionEnabled, "header search lost interaction after an edit")
    check(cssCanReceive(editor) && cssCanReceive(child), "header cover swallowed the search hit")
    s.effects[4] = ExactSceneEffect(interactive: 0)
    check(!cssCanReceive(child), "search bypassed pointer-events")
    s.effects[4] = nil
    s.acceptedEditor = nil
    check(!cssCanReceive(child), "search bypassed an unrelated cover")
    s.acceptedEditor = (4, 7)
    editor.isEnabled = false
    s.nodes[4]?.flags |= SceneFlag.disabled
    s.inertNodes.remove(4)
    host.applyNativeAppearances([4], [4])
    check(!editor.isEnabled, "appearance overrode the disabled search gate")
    check(!cssCanReceive(child), "disabled search took the hit")

    let ordinary = UITextField()
    s.nodes[5] = ExactSceneNode()
    s.inertNodes.insert(5)
    host.views[5] = ordinary
    host.applyNativeAppearances([5], [])
    check(!ordinary.isUserInteractionEnabled, "an inert document field accepted interaction")

    // A floating bar passes touches through its margins and still holds a live editor.
    let window = KeyWindow(frame: host.bounds)
    window.isHidden = false
    window.addSubview(host)
    let (bar6, panel7, field8) = (SceneBox(), SceneBox(), Editor())
    for (id, view) in [(6, bar6), (7, panel7), (8, field8)] as [(UInt32, UIView)] {
      s.nodes[id] = ExactSceneNode(generation: 1)
      (host.views[id], view.tag) = (view, Int(id))
    }
    (bar6.host, panel7.host, field8.textInputHost) = (host, host, host)
    let native = UIView()
    host.addSubview(bar6)
    bar6.addSubview(native)
    native.addSubview(panel7)
    panel7.addSubview(field8)
    func focuses() -> Bool {
      host.applyNativeAppearances([6, 7, 8], [])
      return host.focusEditor(8)
    }
    check(focuses(), "an ordinary editor refused focus")
    host.alpha = 0
    check(focuses(), "a container fading in refused focus")
    host.alpha = 1
    s.effects[6] = ExactSceneEffect(interactive: 0)
    check(focuses() && !bar6.isUserInteractionEnabled, "a pass-through ancestor refused focus")
    s.nodes[7]?.flags = SceneFlag.disabled
    check(!focuses(), "a disabled ancestor accepted focus")
    s.nodes[7]?.flags = 0
    s.nodes[6]?.flags = SceneFlag.disabled
    check(!focuses(), "a disabled pass-through ancestor accepted focus")
    s.nodes[6]?.flags = 0
    for covered: UInt32 in [6, 7] {
      s.inertNodes.insert(covered)
      check(!focuses(), "an inert ancestor accepted focus")
      s.inertNodes.remove(covered)
    }
    bar6.isHidden = true
    check(!focuses(), "a hidden ancestor accepted focus")
    bar6.isHidden = false
    for container in [host, native] {
      container.isUserInteractionEnabled = false
      check(!focuses(), "a disabled native container accepted focus")
      container.isUserInteractionEnabled = true
    }
    s.effects[8] = ExactSceneEffect(interactive: 0)
    check(!focuses(), "an editor that takes no input accepted focus")

    print("NATIVE_APPEARANCE_SAFE_NODE_PASSED")
    exit(0)
  }
}
