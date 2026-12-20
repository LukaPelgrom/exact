import AppKit

// Resolve the declared height against the current presenter.
// Once AppKit or the user has chosen another height, keep that choice.
struct MacRouteHeight {
  private var request: (detent: MacSheetHeight, height: CGFloat)?
  private var observation: NSKeyValueObservation?

  @MainActor private func limit(_ parent: NSWindow) -> CGFloat {
    min(
      parent.contentView?.frame.height ?? parent.contentLayoutRect.height,
      parent.contentLayoutRect.height)
  }

  @MainActor mutating func open(_ route: UInt32, _ height: CGFloat, _ parent: NSWindow) -> CGFloat {
    guard let detent = routeDetent(route) else { return height }
    let value = detent.resolve(content: height, available: limit(parent))
    let initial = PixelGrid(scale: parent.backingScaleFactor).snap(value)
    request = (detent, initial)
    return initial
  }

  @MainActor mutating func fit(
    _ sheet: MacRouteSheet, _ pane: AppRoutePane, _ id: ExactContentOwnerId
  ) {
    guard let (detent, last) = request, let parent = sheet.presenter, let host = sheet.host,
      let node = host.snapshot?.node(id.node), node.generation == id.generation
    else { return }
    guard pane.bounds.height == last else {
      self = MacRouteHeight()
      return
    }
    if observation == nil { observation = pane.observeHeight(of: parent) }
    let safe = pane.safeAreaInsets
    let cover = host.window?.styleMask.contains(.fullSizeContentView) == true
    let value = detent.resolve(
      content: CGFloat(node.height), available: limit(parent),
      clearance: cover ? 0 : safe.top + safe.bottom)
    let next = PixelGrid(scale: sheet.backingScaleFactor).snap(value)
    guard next != last else { return }
    request = (detent, next)
    sheet.setContentSize(CGSize(width: pane.bounds.width, height: next))
  }

  var followsContent: Bool {
    if case .fit = request?.detent { return true }
    return false
  }
}

@MainActor func fitRouteContent(_ host: SessionView, _ parent: NSView, _ node: UInt32) {
  guard let pane = parent as? AppRoutePane, let sheet = pane.window as? MacRouteSheet,
    sheet.host === host, sheet.route == node,
    sheet.sizing.followsContent
  else { return }
  sheet.measure()
}
