import UIKit

// Observe one hardware press before UIKit edits, including presses for alert-owned fields.
final class KeyWindow: UIWindow {
  weak var editing: UIView?

  override func sendEvent(_ event: UIEvent) {
    defer { super.sendEvent(event) }
    guard let keys = event as? UIPressesEvent, let screen = rootViewController as? ScreenController
    else { return }
    for press in keys.allPresses {
      guard let key = press.key else { continue }
      switch press.phase {
      case .began, .changed:
        route(key, from: press.responder, on: screen)
      case .ended, .cancelled:
        // A shortcut may present a controller or change focus before key-up.
        for host in screen.sessions { host.heldKeys[key.keyCode] = nil }
      default:
        break
      }
    }
  }

  private func route(_ key: UIKey, from source: UIResponder?, on screen: ScreenController) {
    var responder = source
    while let current = responder, !(current is any UIKeyInput) {
      responder = current.next
    }
    #if FIELD
      if let input = responder ?? editing {
        guard let field = input as? any TextInputView, let id = UInt32(exactly: field.tag),
          let host = field.textInputHost, host.views[id] === field, field.textInputIsEnabled,
          let scene = host.snapshot, !scene.fieldInert(id), let node = scene.node(id),
          node.flags & SceneFlag.disabled == 0
        else { return }
        if field.isFirstResponder {
          let captures = SceneFlag.keyCapture | SceneFlag.disabled
          guard
            node.flags & SceneFlag.fieldKey != 0
              || scene.keyPath(from: id).dropFirst().contains(where: {
                (scene.node($0)?.flags ?? 0) & captures == SceneFlag.keyCapture
              })
          else { return }
          // Keep the field as the event target so the recorder masks secure edits.
          return host.receiveKey(key, id, scene, composing: field.markedTextRange != nil)
        }
        // iPad can report an idle field as the responder. Only its page may own the shortcut.
        guard editing == nil, field.window === self, host === screen.sessions.first,
          node.kind == SceneKind.field.rawValue, !scene.inert(id)
        else { return }
        var root = id
        while let parent = UInt32(exactly: scene.parent(root)) { root = parent }
        guard host.mountedRoots == [root] else { return }
      }
    #else
      guard responder == nil else { return }
    #endif
    guard isKeyWindow, let host = screen.soleSession, let scene = host.snapshot,
      let id = keyListener(responder == nil ? source as? UIView : nil, in: host, scene: scene)
    else { return }
    host.receiveKey(key, id, scene, composing: false)
  }

  private func keyListener(_ responder: UIView?, in host: SessionView, scene: Snapshot) -> UInt32? {
    func eligible(_ id: UInt32) -> Bool {
      guard let node = scene.node(id), node.kind != SceneKind.field.rawValue,
        node.flags & (SceneFlag.fieldKey | SceneFlag.disabled) == SceneFlag.fieldKey
      else { return false }
      return !scene.inert(id)
    }
    var view = responder
    var boundary: UInt32?
    #if NAVIGATION
      if let group = host.modals.order.last {
        // A full-screen presentation can detach the session view from the window.
        guard let nav = host.modals.navigation[group], host.presentedAlone(nav),
          let page = host.settledTop(nav), let content = page.viewIfLoaded,
          content.window === self, let id = UInt32(exactly: content.tag),
          let entry = host.entryByNode[id], entry.modal_group == group,
          host.controllers[entry.visit] === page
        else { return nil }
        boundary = id
        if view?.isDescendant(of: content) != true { view = nil }
      }
      // Visit controllers own their content views outside the ordinary view table.
      func pageView(_ id: UInt32) -> UIView? {
        host.entryByNode[id].flatMap { host.controllers[$0.visit] }?.viewIfLoaded
      }
    #else
      func pageView(_ id: UInt32) -> UIView? { nil }
    #endif
    guard
      boundary != nil
        || (rootViewController?.presentedViewController == nil && host.window === self)
    else { return nil }
    while let current = view, current !== host {
      view = current.superview
      guard current.window === self, let id = UInt32(exactly: current.tag),
        host.views[id] === current || pageView(id) === current
      else { continue }
      for node in scene.keyPath(from: id) {
        if node == boundary { break }
        if eligible(node) { return node }
      }
      break
    }
    if let boundary { return eligible(boundary) ? boundary : nil }
    guard !scene.hasModal else { return nil }
    return host.mountedRoots.first(where: eligible)
  }
}

extension Snapshot {
  fileprivate func keyPath(from id: UInt32) -> some Sequence<UInt32> {
    sequence(first: id) { UInt32(exactly: self.parent($0)) }
  }
}

extension SessionView {
  fileprivate func receiveKey(_ key: UIKey, _ id: UInt32, _ scene: Snapshot, composing: Bool) {
    guard let target = scene.nativeTarget(id) else { return }
    let repeated = heldKeys[key.keyCode] == id
    let value = keyboardPayload(key, repeated: repeated, composing: composing)
    guard nativeInput(target, .key, value: value) else { return }
    heldKeys[key.keyCode] = id
  }
}

private func keyboardPayload(_ key: UIKey, repeated: Bool, composing: Bool) -> String {
  let modifiers = key.modifierFlags
  let chord = [
    (UIKeyModifierFlags.shift, "Shift+"), (.control, "Control+"),
    (.alternate, "Alt+"), (.command, "Meta+"),
  ].compactMap { modifiers.contains($0.0) ? $0.1 : nil }.joined()
  let (name, code) = keyboardNames(Int(key.keyCode.rawValue))
  let typed =
    modifiers.intersection([.command, .control]).isEmpty && !key.characters.isEmpty
    ? key.characters : key.charactersIgnoringModifiers
  return
    "\(chord)\(name ?? (typed.isEmpty ? "Unidentified" : typed))\n\(code)\n\(repeated)\n\(composing)"
}

private func keyboardNames(_ hid: Int) -> (String?, String) {
  switch hid {
  case 0x04...0x1d:
    return (nil, "Key" + String(UnicodeScalar(65 + hid - 0x04)!))
  case 0x1e...0x27:
    return (nil, "Digit\((hid - 0x1d) % 10)")
  case 0x28...0x2b:
    let name = ["Enter", "Escape", "Backspace", "Tab"][hid - 0x28]
    return (name, name)
  case 0x2c: return (" ", "Space")
  case 0x2d...0x38:
    return (
      nil,
      [
        "Minus", "Equal", "BracketLeft", "BracketRight", "Backslash", "IntlHash",
        "Semicolon", "Quote", "Backquote", "Comma", "Period", "Slash",
      ][hid - 0x2d]
    )
  case 0x39: return ("CapsLock", "CapsLock")
  case 0x3a...0x45:
    let name = "F\(hid - 0x39)"
    return (name, name)
  case 0x49...0x52:
    let name = [
      "Insert", "Home", "PageUp", "Delete", "End", "PageDown",
      "ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp",
    ][hid - 0x49]
    return (name, name)
  case 0x58: return ("Enter", "NumpadEnter")
  case 0xe0...0xe7:
    let name = ["Control", "Shift", "Alt", "Meta"][hid % 4]
    return (name, name + (hid < 0xe4 ? "Left" : "Right"))
  default: return (nil, "")
  }
}
