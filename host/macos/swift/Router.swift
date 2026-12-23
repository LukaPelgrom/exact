import AppKit
import Foundation

/// Entries are keyed by visit. A route needs a view even when its root has no
/// paint, so AppKit can hide every descendant while retaining local state.
final class AppRouteRoots {
  private var nodes = Set<UInt32>()
  private typealias Mount = (id: UInt32, generation: UInt32)
  private typealias ReturnFocus = (page: Mount, target: Mount)
  private var coveredFocus: [UInt32: ReturnFocus] = [:]
  private var returning: ReturnFocus?

  @MainActor func restoreFocus(_ host: SessionView) {
    guard let focus = returning, !host.retired, !host.routeSheets.transitioning,
      !waitingForDialog(host)
    else {
      return
    }
    returning = nil
    guard let snapshot = host.snapshot, visible.contains(focus.page.id),
      snapshot.node(focus.page.id)?.generation == focus.page.generation,
      snapshot.node(focus.target.id)?.generation == focus.target.generation,
      let root = host.views[focus.page.id], let view = host.views[focus.target.id],
      view.isDescendant(of: root), let owner = root.window,
      owner === macInputWindow(host),
      owner.firstResponder === owner || owner.firstResponder === host
    else { return }
    host.focusMacNodeById(focus.target.id, notifyEngine: false)
  }

  private(set) var visible = Set<UInt32>()
  private(set) var toolbarRoutes = Set<UInt32>()
  private(set) var showBack = false
  private(set) var backAllowed = true
  private(set) var backRoute: UInt32?

  func contains(_ node: UInt32) -> Bool { nodes.contains(node) }

  func hides(_ node: UInt32) -> Bool { nodes.contains(node) && !visible.contains(node) }

  @MainActor func update(
    _ host: SessionView, _ snapshot: Snapshot, _ revision: Revision
  ) -> Set<UInt32> {
    update(
      host, snapshot, entriesChanged: revision.header.whole != 0 || !revision.entries.isEmpty,
      removals: revision.removals)
  }

  @MainActor func update(
    _ host: SessionView, _ snapshot: Snapshot, entriesChanged: Bool,
    removals: UnsafeBufferPointer<ExactSceneRemoval>
  ) -> Set<UInt32> {
    // A delta replacing a generation must remove the old node, even if its entry is unchanged.
    guard
      entriesChanged
        || removals.contains(where: { row in
          row.table == SceneTable.entry.rawValue
            || (row.table == SceneTable.node.rawValue
              && nodes.contains(UInt32(truncatingIfNeeded: row.key)))
        })
    else { return [] }
    let entries = snapshot.entries
    let before = visible
    select(entries, sheets: host.routeSheets) { page in
      guard before.contains(page), let root = host.views[page],
        let target = host.activeFocusedMacNodeId(), let view = host.views[target],
        view.isDescendant(of: root), let node = snapshot.node(target),
        let parent = snapshot.node(page)
      else { return }
      saveMacFieldEdit(view)
      if host.fieldFocus?.node == target { host.fieldFocus = nil }
      coveredFocus[page] = (page: (page, parent.generation), target: (target, node.generation))
    }
    host.routeOwners.retainMounted(snapshot)
    let next = Set(entries.map(\.node).filter { $0 != 0 })
    var changed = nodes.symmetricDifference(next)
    nodes = next
    for id in changed where !next.contains(id) {
      coveredFocus[id] = nil
    }
    // An edit can reach an inert field on the worker without changing its frame on return.
    for page in visible where !before.contains(page) {
      guard let focus = coveredFocus.removeValue(forKey: page) else { continue }
      returning = focus
      changed.insert(focus.target.id)
    }
    return changed.union(before.symmetricDifference(visible))
  }

  // A split shows one page per column,
  // but the window has a single toolbar for its foreground stack.
  private func select(
    _ entries: [ExactSceneEntry], sheets: AppRouteSheets, covering: (UInt32) -> Void
  ) {
    struct SlotKey: Hashable {
      let outlet: UInt32
      let column: UInt32
    }
    backAllowed = !entries.contains(where: entryBackWithheld)
    let tabbed = entries.contains { entryPresentedStack($0) != 0 }
    var columns: [SlotKey: UInt32] = [:]
    var stacks: [UInt32: (top: UInt32, pushed: Bool)] = [:]
    var modals: [UInt32: [ExactSceneEntry]] = [:]
    for e in entries where !tabbed || entryPresentedStack(e) != 0 {
      if e.modal_group == 0 {
        // On collapse, a retained detail covers the page before it in the same column.
        let key = SlotKey(outlet: e.outlet, column: e.column)
        if let page = columns.updateValue(e.node, forKey: key), nodes.contains(e.node) {
          covering(page)
        }
        if e.column != 3 {
          stacks[e.outlet] = (e.node, stacks[e.outlet] != nil)
        }
      } else {
        modals[e.modal_group, default: []].append(e)
      }
    }
    let groups = modals.keys.sorted().compactMap { modals[$0] }
    let firstSheet = sheets.prepare(groups)
    visible = Set(columns.values)
    var previous: UInt32?
    for pages in groups {
      guard let root = pages.first, let top = pages.last else { continue }
      let inDocument = firstSheet.map { root.modal_group < $0 } ?? true
      if root.presentation == ScenePresentation.fullscreen.rawValue {
        // Hide the previous content even when the new page is transparent.
        if inDocument {
          for page in visible { covering(page) }
          visible.removeAll()
        } else if let previous {
          covering(previous)
          visible.remove(previous)
        }
      }
      if inDocument {
        stacks = [root.modal_group: (top.node, pages.count > 1)]
      }
      visible.insert(top.node)
      previous = top.node
    }
    visible.remove(0)
    toolbarRoutes = Set(stacks.values.map(\.top))
    let pushed = stacks.values.filter(\.pushed)
    showBack = !pushed.isEmpty
    backRoute = pushed.count == 1 ? pushed.first?.top : nil
  }
}

extension SessionView {
  func performNavigationBack() -> Bool {
    guard let session, routeRoots.backAllowed, !routeSheets.transitioning else { return false }
    let button = appToolbarBack(self)
    let generation = button.flatMap { snapshot?.node($0.id)?.generation }
    flushPendingFocusOut()
    guard self.session == session, routeRoots.backAllowed else { return false }
    if let button {
      guard let generation, let current = appToolbarBack(self), current.id == button.id,
        current.enabled, snapshot?.node(button.id)?.generation == generation
      else { return false }
      // Confirming marked text can disable or remove Back. A worker may
      // publish that change later, so this invocation only confirms the edit.
      guard prepareAppBackEdit(self) else { return false }
      if finishAppFieldComposition(self) { return true }
    }
    guard postAppBack(session) else { return false }
    take()
    return true
  }
}
