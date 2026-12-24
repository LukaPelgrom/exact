// A sheet has its own responder chain, outside the document's window.
class MacInterestControl: MacChoiceBox {
  override func becomeFirstResponder() -> Bool {
    guard super.becomeFirstResponder() else { return false }
    if let host = enclosingSessionView() { host.interest.update(host, self, keyboard: true) }
    return true
  }

  override func resignFirstResponder() -> Bool {
    guard super.resignFirstResponder() else { return false }
    if let host = enclosingSessionView() { host.interest.update(host, nil, keyboard: true) }
    return true
  }

  override func keyDown(with event: NSEvent) {
    if event.keyCode == 53, let host = enclosingSessionView(), window !== host.window,
      appOpenDialogsCount(host) > 0, host.dispatchMacKeyEvent(event)
    {
      return
    }
    super.keyDown(with: event)
  }
}

// A row may be recycled between pointer entry and the end of the delay.
final class MacInterest {
  private struct Pair: Equatable {
    let source, sourceGeneration, tip, tipGeneration: UInt32

    init?(_ source: UInt32, _ snapshot: Snapshot) {
      guard let inv: ExactSceneInvocation = snapshot.row(source, .invocation),
        inv.interest != 0, let target = snapshot.node(inv.interest),
        let node = snapshot.node(source), node.flags & SceneFlag.disabled == 0,
        !snapshot.inert(source)
      else { return nil }
      (self.source, sourceGeneration) = (source, node.generation)
      (tip, tipGeneration) = (inv.interest, target.generation)
    }
  }

  private(set) weak var sheet: NSView?

  func track(_ host: SessionView, _ pane: @autoclosure () -> NSView?) {
    MainActor.assumeIsolated {
      let previous = host.pointerRoot
      sheet = pane()
      host.movePointerTracking(from: previous)
    }
  }

  private var pointer, focus: Pair?
  private var fromKeyboard = false
  private(set) var timer: Timer?
  private(set) var shown: UInt32?

  @MainActor func update(_ host: SessionView, _ hit: NSView?, keyboard: Bool) {
    guard let snapshot = host.snapshot, !host.retired else { return }
    var view = hit
    var next: Pair?
    while let v = view, v !== host {
      if macScrollIsLive(v) {
        next = nil
        break
      }
      if next == nil, let box = v as? SceneBoxView, keyboard || !box.pointerEventsNone {
        next = Pair(box.nodeId, snapshot)
      }
      view = v.superview
    }
    guard next != (keyboard ? focus : pointer) else { return }
    if keyboard { focus = next } else { pointer = next }
    if next == nil, keyboard != fromKeyboard { return }
    fromKeyboard = keyboard
    dismiss(host)
    guard let next else { return }
    let defaults = UserDefaults.standard
    let ms =
      (keyboard ? macFocusDelay : macHoverDelay)
      ?? (defaults.object(forKey: "NSInitialToolTipDelay") as? NSNumber)?.intValue ?? 1500
    timer = Timer.scheduledTimer(withTimeInterval: Double(ms) / 1000, repeats: false) {
      [weak host] _ in
      guard let host, !host.retired, let snapshot = host.snapshot,
        next == Pair(next.source, snapshot), let anchor = host.views[next.source],
        anchor.window != nil, !anchor.isHiddenOrHasHiddenAncestor, !anchor.visibleRect.isEmpty,
        let dialogs = host.dialogHostStorage as? MacDialogHost, !dialogs.isOpenDialog(next.tip)
      else { return }
      host.interest.timer = nil
      host.interest.shown = next.tip
      dialogs.showDialog(next.tip, invoker: next.source, explicit: true)
      if !dialogs.isOpenDialog(next.tip) { host.interest.shown = nil }
    }
  }

  func stale(_ id: UInt32, _ snapshot: Snapshot) -> Bool {
    guard id == shown, let pair = fromKeyboard ? focus : pointer else { return false }
    return pair != Pair(pair.source, snapshot)
  }

  func closed(_ id: UInt32) {
    if shown == id { shown = nil }
  }

  @discardableResult
  func dismiss(_ host: SessionView) -> Bool {
    timer?.invalidate()
    timer = nil
    guard let id = shown else { return false }
    (host.dialogHostStorage as? MacDialogHost)?.dismissDialog(id, notifyClose: true)
    return true
  }
}
