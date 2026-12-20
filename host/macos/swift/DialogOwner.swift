import AppKit

@MainActor func dialogPane(_ host: SessionView, _ opening: MacDialogOpening, _ frame: NSRect)
  -> NSView
{
  let pane = AppRoutePane(frame: frame)
  let id = ExactContentOwnerId(node: opening.node, generation: opening.generation)
  pane.dialog = true
  host.routeOwners.mounts[id.node] = .init(generation: id.generation, pane: pane)
  let observation = pane.observe(\.safeAreaInsets) { view, _ in view.needsLayout = true }
  let presenter = opening.surface?.window.map { pane.observeHeight(of: $0) }
  var queued = false
  pane.onLayout = { [weak host, weak pane, weak opening] in
    guard !queued else { return }
    queued = true
    DispatchQueue.main.async { [weak host, weak pane, weak opening] in
      queued = false
      guard let host, !host.retired, let pane,
        host.routeOwners.pane(id.node, id.generation) === pane
      else {
        return
      }
      // Bottom clearance can change without moving or resizing a single scene node.
      if let opening, let window = pane.window,
        let snapshot = host.snapshot, opening.matches(snapshot), let node = snapshot.node(id.node)
      {
        (host.dialogHostStorage as? MacDialogHost)?.resizeSheet(
          window, opening, content: CGFloat(node.height))
      }
      // AppKit can stretch the root when resizing without a corresponding scene delta.
      if host.reportRoute(id, content: pane), let scene = host.snapshot,
        let view = host.views[id.node],
        host.routeOwners.pane(id.node, id.generation) === pane
      {
        host.placeDialog(view, id.node, scene, pane)
      }
    }
  }
  opening.detach = { [weak host, weak pane] in
    observation.invalidate()
    presenter?.invalidate()
    guard let host, let pane, host.routeOwners.pane(id.node, id.generation) === pane else { return }
    pane.onLayout = nil
    host.routeOwners.mounts[id.node] = nil
    host.routeOwners.stopMeasuring(id)
    // Close can run during scene application. A reopen may already own the same node.
    DispatchQueue.main.async { [weak host] in
      guard let host, host.routeOwners.pane(id.node, id.generation) == nil else { return }
      if let snapshot = host.snapshot { host.routeOwners.retainMounted(snapshot) }
      host.reportRoute(id, content: nil)
    }
  }
  return pane
}
