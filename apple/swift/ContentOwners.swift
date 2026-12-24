import ObjectiveC
import UIKit

// Only mounted owners need a pending report. Keep the mount identity here
// and leave geometry with UIKit until the layout callbacks have settled.
@MainActor
private final class OwnerReport {
  static let key = unsafeBitCast(OwnerReport.self, to: UnsafeRawPointer.self)
  weak var host: SessionView?
  var lastLayout: (CGSize, UIEdgeInsets)?
  var pending: (node: UInt32, generation: UInt32, visit: UInt64, route: UInt32)?

  func deliver(
    _ content: SceneContent, withParent: Bool = false,
    publish: @MainActor (SessionView) -> Void = { $0.take() }
  ) {
    guard let mount = pending else { return }
    // Applying a new scene can itself cause the next layout.
    pending = nil
    guard let host, content.host === host,
      let session = host.session, content.window != nil, content.tag == Int(mount.node),
      host.controllers[mount.visit]?.viewIfLoaded === content,
      let current = host.entryByNode[mount.node], current.visit == mount.visit,
      current.route == mount.route, acceptsOwner(host, current.route),
      host.snapshot?.node(mount.node)?.generation == mount.generation
    else { return }
    let layout = (content.bounds.size, content.safeAreaInsets)
    let resizedSheet = current.modal_group != 0 && (lastLayout.map { $0 != layout } ?? false)
    lastLayout = layout
    host.reportContentOwner(
      content, rect: host.entryContent(current), insets: layout.1, node: mount.node,
      generation: mount.generation,
      session: session, withParent: withParent, resizedSheet: resizedSheet, publish: publish)
    // A bottom inset can change without moving the route or resizing its content.
    refreshFitOwner(host, mount.node)
  }

  static func forContent(_ content: SceneContent) -> OwnerReport {
    if let report = objc_getAssociatedObject(content, key) as? OwnerReport { return report }
    let report = OwnerReport()
    watchOwnerEdge(content) { [weak content] in
      if let content { content.host?.scheduleOwnerReport(content) }
    }
    objc_setAssociatedObject(content, key, report, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return report
  }
}

// UIKit supplies the animation and the destination size together. A plain
// layout pass still waits for safe-area callbacks to settle.
@MainActor func resizingWindowOwner(_ host: SessionView) -> Bool {
  host.rotatingFrom != nil && host.bounds.size != host.viewport
    && UIView.inheritedAnimationDuration > 0
}

@MainActor func animatingSheetResize(_ host: SessionView) -> Bool {
  host.modals.resizingSheet && UIView.inheritedAnimationDuration > 0
}

@MainActor private func settledSheet(_ nav: UINavigationController) -> Bool {
  nav.presentedViewController == nil && !nav.isBeingPresented && !nav.isBeingDismissed
    && nav.transitionCoordinator == nil && nav.topViewController?.inPresentedSheet == true
}

@MainActor private func frontSheet(_ host: SessionView) -> SceneContent? {
  guard let group = host.modals.order.last,
    let nav = host.modals.navigation[group], let page = nav.topViewController,
    let content = page.viewIfLoaded as? SceneContent, content.host === host, content.window != nil,
    let node = UInt32(exactly: content.tag), let entry = host.entryByNode[node],
    entry.modal_group == group, host.controllers[entry.visit] === page,
    acceptsOwner(host, entry.route)
  else { return nil }
  return settledSheet(nav) ? content : nil
}

// The presenter can settle after its sheet’s local layout. Read its current
// insets with the window or presenting page before publishing either measurement.
@MainActor func sampleSheetPresenter(_ host: SessionView) {
  guard readsNativeHierarchy(host), let content = frontSheet(host) else { return }
  host.scheduleOwnerReport(content, withParent: true)
}

// A window revision can still be held when UIKit delivers the last sheet layout.
@MainActor func consumeSheetLayout(_ host: SessionView) -> Bool {
  guard let content = host.modals.heldSheetLayout else { return false }
  host.modals.heldSheetLayout = nil
  return frontSheet(host) === content
}

@MainActor func flushWindowOwner(_ host: SessionView) {
  guard resizingWindowOwner(host), host.navigation.count == 1,
    let nav = host.navigation.values.first, nav.viewIfLoaded?.superview === host,
    let content = nav.topViewController?.viewIfLoaded as? SceneContent,
    content.bounds.size == host.bounds.size, content.host === host
  else { return }
  OwnerReport.forContent(content).deliver(content)
}

// A page that keeps its size can still read the keyboard. Modal pages keep their own path.
@MainActor func reportKeyboardPages(_ host: SessionView) -> Bool {
  var changed = false
  for page in host.controllers.values {
    guard let content = page.viewIfLoaded as? SceneContent, content.window != nil,
      let node = UInt32(exactly: content.tag), host.entryByNode[node]?.modal_group == 0
    else { continue }
    host.scheduleOwnerReport(content)
    OwnerReport.forContent(content).deliver(content) { _ in changed = true }
  }
  return changed
}

// The window revision can replace the stacks. Measure the pages it mounted
// together, after the engine has supplied the new column widths.
@MainActor func flushResizedPages(_ host: SessionView) {
  host.layoutEntries(containersOnly: true)
  host.layoutIfNeeded()
  var changed = false
  for page in host.controllers.values {
    guard let content = page.viewIfLoaded as? SceneContent, content.window != nil else { continue }
    OwnerReport.forContent(content).deliver(content) { _ in changed = true }
  }
  if changed {
    host.acknowledgeViewport?(host.acknowledgement, .beforeWaiting)
    host.take()
  }
}

@MainActor func flushOwnerLayout(_ host: SessionView, _ revision: Revision) -> Bool {
  for entry in revision.entries {
    guard let page = host.controllers[entry.visit], host.isPushing(page),
      let content = page.viewIfLoaded as? SceneContent
    else { continue }
    OwnerReport.forContent(content).deliver(content)
  }
  // Window and presenter revisions can intervene between two layouts of the front sheet.
  return host.pendingPushOwner != nil || host.modals.resizingSheet
    || (host.modals.boundsUpdatePending && frontSheet(host) != nil)
}

@MainActor func refreshPresentedRoute(_ host: SessionView, _ nav: UINavigationController) {
  guard let content = nav.topViewController?.viewIfLoaded as? SceneContent,
    content.window != nil
  else { return }
  host.scheduleOwnerReport(content)
}

extension SessionView {
  // Coalesce layout and safe-area callbacks for the same mount during apply.
  func scheduleOwnerReport(
    _ content: SceneContent, layout: Bool = false, withParent: Bool = false
  ) {
    guard content.host === self, let node = UInt32(exactly: content.tag),
      let entry = entryByNode[node],
      acceptsOwner(self, entry.route), let generation = snapshot?.node(node)?.generation
    else { return }
    let report = OwnerReport.forContent(content)
    // Only page layout can advance the sheet’s own bounds or insets.
    if withParent {
      guard let last = report.lastLayout, last == (content.bounds.size, content.safeAreaInsets)
      else { return }
    }
    let idle = report.pending == nil
    report.host = self
    report.pending = (node, generation, entry.visit, entry.route)
    if withParent { return report.deliver(content, withParent: true) }
    // UIKit lays out the returning page after willShow posts Back but before
    // the scene removes the departing visit. Take both changes in this layout.
    if layout, !postedPops.isEmpty, entry.modal_group == 0,
      let last = report.lastLayout, last.0 != content.bounds.size,
      acknowledgement == nil, !installing,
      let page = content.next as? UIViewController, let nav = page.navigationController,
      nav.topViewController === page, postedPops[ObjectIdentifier(nav)] != nil
    {
      return report.deliver(content)
    }
    // UIKit can change a sheet’s insets before or after its bounds.
    if layout, entry.modal_group != 0, let old = report.lastLayout,
      old != (content.bounds.size, content.safeAreaInsets),
      acknowledgement == nil, !installing, !modals.resizingSheet,
      let page = content.next as? UIViewController, let nav = page.navigationController,
      nav.topViewController === page, settledSheet(nav)
    {
      modals.resizingSheet = true
      defer { modals.resizingSheet = false }
      return report.deliver(content)
    }
    guard idle else { return }
    DispatchQueue.main.async { [weak content] in
      guard let content else { return }
      // UIKit can queue page layout before the new window insets arrive.
      // Yield once to the queued resize, keeping the same pending mount.
      if let host = report.host, host.viewportUpdatePending, host.bounds.size != host.viewport,
        host.rotatingFrom == nil
      {
        DispatchQueue.main.async { [weak content] in
          if let content { report.deliver(content) }
        }
      } else {
        report.deliver(content)
      }
    }
  }

  func reportContentOwner(
    _ content: UIView, rect: CGRect, insets: UIEdgeInsets? = nil, node: UInt32, generation: UInt32,
    session: UnsafeMutableRawPointer, withParent: Bool = false, resizedSheet: Bool = false,
    publish: @MainActor (SessionView) -> Void = { $0.take() }
  ) {
    guard !rect.isEmpty, let controller = content.next as? UIViewController,
      controller.viewIfLoaded === content
    else { return }
    let cover = viewportCover
    guard
      let result = submitControllerSample(
        controller, content, node, generation, session, safe: insets ?? content.safeAreaInsets,
        guide: cover || rect == content.bounds ? nil : rect,
        cover: cover && !controller.inPresentedSheet)
    else { return }
    guard result >= 0 else { return refuse(sessionError()) }
    // The caller samples view geometry and publishes both reports together.
    if withParent { return }
    if result > 0, let group = modals.order.last,
      let presenter = modals.navigation[group]?.presentingViewController,
      presenter === controller || presenter === controller.navigationController
    {
      sampleSheetPresenter(self)
    }
    let measured = sampleViewGeometry(self)
    if result > 0, acknowledgement != nil {
      if isPushing(controller) {
        pendingPushOwner = controller
      } else if resizedSheet, frontSheet(self) === content {
        modals.heldSheetLayout = content
      }
    }
    if result > 0 || measured { publish(self) }
    // Cover can change only the inset terms, with no new scene to take.
    if result == 0 { refreshScrollTerms(self, within: content) }
  }
}

@inline(__always) private func sampleViewGeometry<T: UIView>(_: T) -> Bool { false }
@inline(__always) private func refreshFitOwner(_: some UIView, _: UInt32) {}
@inline(__always) private func readsNativeHierarchy(_: some UIView) -> Bool { false }
