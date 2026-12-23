import UIKit

@MainActor func sheetOpener(_ host: SessionView, _ target: ExactSceneTarget) -> SheetOpener {
  ListOpener(host, target) ?? SheetOpener(target)
}

@MainActor func settleSheetReturn(_ host: SessionView, _ accepted: Bool) {
  let dialogs = host.dialogues
  if accepted { dialogs.waitingForRow?.restore(dialogs) } else { dialogs.waitingForRow = nil }
}

@MainActor private final class ListOpener: SheetOpener {
  private let anchor: UnsafeMutableRawPointer
  private let session: (UInt64, UInt32)
  private weak var sheet: UIView?
  private weak var host: SessionView?
  private var requested = false

  init?(_ host: SessionView, _ target: ExactSceneTarget) {
    var mount = target
    guard let raw = host.session, let header = host.snapshot?.header,
      let anchor = exact_clock_shown_list_anchor(raw, &mount)
    else { return nil }
    self.host = host
    self.anchor = anchor
    session = (header.session, header.generation)
    super.init(target)
  }

  deinit { exact_clock_shown_release_anchor(anchor) }

  override func dismissing(_ view: UIView) {
    sheet = view
    NotificationCenter.default.addObserver(
      self, selector: #selector(focusMoved), name: UIAccessibility.elementFocusedNotification,
      object: nil)
  }

  @objc private func focusMoved(_ note: Notification) {
    var element = note.userInfo?[UIAccessibility.focusedElementUserInfoKey]
    var seen = Set<ObjectIdentifier>()
    while let item = element as? UIAccessibilityElement,
      seen.insert(ObjectIdentifier(item)).inserted
    {
      element = item.accessibilityContainer
    }
    guard let host, let view = element as? UIView, view.window === host.window,
      sheet.map({ view.isDescendant(of: $0) }) != true
    else { return }
    self.host = nil
    if host.dialogues.waitingForRow === self { host.dialogues.waitingForRow = nil }
  }

  override func restore(_ dialogs: DialogHost, superseded: Bool) {
    guard !superseded else { return }
    dialogs.waitingForRow = nil
    guard let host, let raw = host.session, let scene = host.snapshot,
      session == (scene.header.session, scene.header.generation)
    else { return }
    guard host.acknowledgement == nil else {
      dialogs.waitingForRow = self
      return
    }
    var target = mount
    var top = Double.nan
    guard exact_clock_shown_resolve_anchor(raw, anchor, &target, &top),
      scene.header.revision == target.revision,
      scene.node(target.node)?.generation == target.generation, !scene.inert(target.node),
      let view = host.views[target.node], view.window != nil, !view.isHidden
    else { return }
    guard top.isFinite else { return dialogs.returnFocus(view) }
    guard !requested, let scroll = view as? UIScrollView else { return }
    requested = true
    scroll.scrollRectToVisible(CGRect(x: 0, y: top, width: 1, height: 1), animated: false)
    host.flushReports(finishedOnly: true)
    if host.acknowledgement != nil { dialogs.waitingForRow = self }
  }
}
