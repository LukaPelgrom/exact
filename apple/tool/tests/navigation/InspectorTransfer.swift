import UIKit

@MainActor func engineSplitColumnFrames(_ host: SessionView, activeCols: [UInt32], height: CGFloat)
  -> [CGRect]
{
  host.reportedColumns
}

// Model the visit covered by the mounted result controller.
private final class ResultsOverSelection: UIViewController {}

@MainActor func searchDetailBase(_ controller: UIViewController?) -> UInt64? {
  controller is ResultsOverSelection ? 2 : nil
}

// Ending a search edit can lay out the split during the move.
final class ReenteringSidebar: UINavigationController {
  var onRemoval: (() -> Void)?

  override func willMove(toParent parent: UIViewController?) {
    if parent == nil, let reenter = onRemoval {
      onRemoval = nil
      reenter()
    }
    super.willMove(toParent: parent)
  }
}

private final class InspectorField: UITextField {
  var refreshedInSheet = false

  override func reloadInputViews() {
    super.reloadInputViews()
    if isFirstResponder, window != nil,
      sequence(first: self as UIResponder, next: { $0.next }).contains(where: {
        ($0 as? UINavigationController)?.presentingViewController != nil
      })
    {
      refreshedInSheet = true
    }
  }
}

extension SessionView {
  func checkDetailEditor(
    _ home: ExactSceneEntry, _ library: UIViewController, _ check: (Bool, String) -> Void
  ) {
    final class Delegate: NSObject, UITextViewDelegate {
      var ended = 0
      func textViewDidEndEditing(_ textView: UITextView) { ended += 1 }
    }
    let columns = SplitHost()
    let folder = ExactSceneEntry(visit: 6, node: 60, outlet: 100, column: 1)
    var edit = ExactSceneEntry(visit: 7, node: 70, outlet: 100, column: 2)
    let page = modalEntryController(edit)
    func resize(_ width: CGFloat) {
      let wide = width >= 960
      edit.column = wide ? 2 : 1
      edit.order = wide ? 0 : 1
      reportedColumns = [CGRect(x: 0, y: 0, width: 220, height: 700)]
      if wide { reportedColumns.append(CGRect(x: 220, y: 0, width: 280, height: 700)) }
      let x: CGFloat = wide ? 500 : 220
      reportedColumns.append(CGRect(x: x, y: 0, width: width - x, height: 700))
      _ = columns.syncColumns(
        self, outlet: 100, entries: [home, folder, edit],
        buildController: { $0.visit == home.visit ? library : self.modalEntryController($0) },
        makeNavController: { _ in UINavigationController() })
      window?.layoutIfNeeded()
      check(
        columns.nav(outlet: 100, column: edit.column)?.topViewController === page,
        "wrong editor column at \(width)")
    }
    resize(1100)
    let editor = UITextView(frame: CGRect(x: 0, y: 0, width: 300, height: 140))
    let delegate = Delegate()
    editor.delegate = delegate
    page.view.addSubview(editor)
    check(editor.becomeFirstResponder(), "detail editor did not focus")
    let selection = NSRange(location: 1, length: 1)
    editor.setMarkedText("かな", selectedRange: selection)
    func checkEditor(_ width: CGFloat) {
      check(
        editor.isFirstResponder && editor.superview === page.view && editor.window === window
          && delegate.ended == 0, "lost detail editing at \(width)")
      check(editor.markedTextRange.map { editor.text(in: $0) } == "かな", "lost mark at \(width)")
      check(editor.selectedRange == selection, "lost selection at \(width)")
    }
    checkEditor(1100)
    for width: CGFloat in [800, 1100] {
      resize(width)
      checkEditor(width)
    }
    editor.insertText("仮名")
    check(editor.text == "仮名" && editor.markedTextRange == nil, "failed to convert marked text")
    columns.teardownSecondaryColumns(outlet: 100)
    check(delegate.ended == 1, "detail editor did not end on teardown")
  }

  func checkColumnPush(_ home: ExactSceneEntry, _ check: (Bool, String) -> Void) {
    split = SplitHost()
    columns = 2
    let root = ExactSceneEntry(visit: 6, node: 60, outlet: 100, column: 1)
    let child = ExactSceneEntry(visit: 7, node: 70, outlet: 100, order: 1, column: 1)
    let other = ExactSceneEntry(visit: 8, node: 80, outlet: 100, column: 1)
    func show(_ pages: [ExactSceneEntry], animate: Bool = true) {
      let entries = [home] + pages
      snapshot?.entries = entries
      snapshot?.all = [100] + entries.map(\.node)
      entryByNode = Dictionary(uniqueKeysWithValues: entries.map { ($0.node, $0) })
      UIView.performWithoutAnimation { try! presentEntries(animatePush: animate) }
    }
    show([root])
    guard let nav = split?.nav(outlet: 100, column: 1) else {
      check(false, "missing secondary stack")
      return
    }
    secondary = nav
    check(nav.transitionCoordinator == nil, "animated initial split selection")
    show([other, child])
    check(nav.transitionCoordinator == nil, "animated a replaced split root")
    show([root])
    show([root, child], animate: false)
    check(nav.transitionCoordinator == nil, "animated a suppressed split push")
    show([root])
    let previous = nav.topViewController
    show([root, child])
    let transition = nav.transitionCoordinator
    check(
      transition?.isAnimated == true && transition?.viewController(forKey: .from) === previous
        && transition?.viewController(forKey: .to) === controllers[child.visit],
      "missing native push in the detail column")
    check(navigation[100]?.viewControllers.count == 1, "split push changed the sidebar")
  }

  func checkColumnPop(_ check: (Bool, String) -> Void) {
    guard let snapshot, let nav = secondary, let sidebar = navigation[100],
      let leaving = snapshot.entries.last, let source = nav.topViewController,
      let destination = nav.viewControllers.dropLast().last
    else {
      check(false, "missing column pop source")
      return
    }
    let primary = sidebar.topViewController
    let child = UIView(frame: CGRect(x: 0, y: 0, width: 40, height: 40))
    source.view.addSubview(child)
    snapshot.entries.removeLast()
    snapshot.all.removeAll { $0 == leaving.node }
    entryByNode[leaving.node] = nil
    retainDepartingLayers([leaving.visit], replacing: [], with: snapshot, animated: false)
    check(departingLayers.isEmpty, "suppressed split pop retained its source")
    retainDepartingLayers([leaving.visit], replacing: [], with: snapshot)
    check(retireNavigationView(child), "split pop released outgoing content")
    UIView.performWithoutAnimation { try! presentEntries(animatePush: true) }
    check(nav.topViewController === source, "split pop replaced its source before commit")
    let deferred = deferPendingNavigationBarHidden(self, outlet: 100, column: 1, hidden: true)
    let sidebarDeferred = deferPendingNavigationBarHidden(self, outlet: 100, hidden: false)
    check(deferred && !sidebarDeferred && !nav.isNavigationBarHidden, "incorrect split bar owner")
    clearDepartingLayers()
    finishPendingPops()
    check(nav.isNavigationBarHidden && pendingBarHidden.isEmpty, "split bar change was lost")
    let transition = nav.transitionCoordinator
    check(
      transition?.isAnimated == true && transition?.viewController(forKey: .from) === source
        && transition?.viewController(forKey: .to) === destination,
      "missing native pop in the detail column")
    check(
      sidebar.topViewController === primary && nav.topViewController === destination,
      "split pop used the wrong controller")
  }

  @available(iOS 26, *)
  func checkEmptyDetail(
    _ home: ExactSceneEntry, _ detail: ExactSceneEntry, _ leading: CGRect, _ trailing: CGRect,
    _ check: (Bool, String) -> Void
  ) {
    guard let sidebar = navigation[100], let parent = sidebar.parent else {
      check(false, "missing primary before selection")
      return
    }
    let columns = SplitHost()
    let primaryPage = sidebar.viewControllers[0]
    primaryPage.view.tag = Int(home.node)
    entryByNode[home.node] = home
    traitOverrides.horizontalSizeClass = .compact
    updateTraitsIfNeeded()
    check(splitPreference(self) == 1 << 30, "missing compact split preference")
    traitOverrides.horizontalSizeClass = .regular
    updateTraitsIfNeeded()
    check(splitPreference(self) == 0, "regular width retained compact split preference")
    traitOverrides.remove(UITraitHorizontalSizeClass.self)
    parent.traitOverrides.horizontalSizeClass = .regular
    parent.view.layoutIfNeeded()
    reportedColumns = [leading, trailing]
    columns.layoutColumns(self, outlet: 100)
    check(columns.columnCount(outlet: 100) == 0, "ordinary route became a sidebar")
    splitSpecs = [home.route: (320, 0, 0)]
    columns.layoutColumns(self, outlet: 100)
    let empty = columns.nav(outlet: 100, column: 1)
    func hasSidebarItem() -> Bool {
      guard let empty, empty.viewControllers.count == 1, let page = empty.topViewController else {
        return false
      }
      return !empty.isNavigationBarHidden && empty.navigationBar.topItem === page.navigationItem
    }
    let blank = empty?.topViewController
    check(
      hasSidebarItem() && empty?.splitViewController != nil
        && sidebar.splitViewController === empty?.splitViewController,
      "empty detail lost native sidebar")
    columns.layoutColumns(self, outlet: 100)
    check(
      columns.nav(outlet: 100, column: 1) === empty && empty?.topViewController === blank,
      "recreated empty detail")
    let selected = UIViewController()
    func select(_ entries: [ExactSceneEntry]) {
      _ = columns.syncColumns(
        self, outlet: 100, entries: entries,
        buildController: { $0.column == 0 ? primaryPage : selected },
        makeNavController: { _ in UINavigationController() })
      columns.layoutColumns(self, outlet: 100)
    }
    select([home])
    final class SidebarSearch: UISearchController {
      override var isActive: Bool {
        get { searching }
        set { searching = newValue }
      }
      var searching = false
    }
    let search = SidebarSearch(searchResultsController: nil)
    primaryPage.navigationItem.searchController = search
    search.isActive = true
    let shared = sidebar.splitViewController
    columns.layoutColumns(self, outlet: 100)
    check(shared?.viewController(for: .compact) == nil, "blank detail displaced search")
    reportedColumns = []
    columns.layoutColumns(self, outlet: 100)
    check(
      shared != nil && sidebar.splitViewController === shared
        && columns.nav(outlet: 100, column: 1) === empty,
      "fold replaced the active search split")
    reportedColumns = [leading, trailing]
    columns.layoutColumns(self, outlet: 100)
    check(sidebar.splitViewController === shared, "expansion replaced the search split")
    select([home, detail])
    check(shared?.viewController(for: .compact) === empty, "selection lost its compact stack")
    let results = ResultsOverSelection()
    empty?.setViewControllers([results], animated: false)
    columns.layoutColumns(self, outlet: 100)
    check(shared?.viewController(for: .compact) == nil, "covered selection displaced search")
    reportedColumns = []
    parent.traitOverrides.horizontalSizeClass = .compact
    parent.view.layoutIfNeeded()
    select([home])
    check(
      sidebar.splitViewController === shared && columns.nav(outlet: 100, column: 1) === empty,
      "collapse discarded the secondary owned by the split")
    parent.traitOverrides.horizontalSizeClass = .regular
    parent.view.layoutIfNeeded()
    reportedColumns = [leading, trailing]
    select([home, detail])
    empty?.setViewControllers([results, selected], animated: false)
    columns.layoutColumns(self, outlet: 100)
    check(shared?.viewController(for: .compact) === empty, "results covered the pushed detail")
    empty?.setViewControllers([selected], animated: false)
    search.isActive = false
    primaryPage.navigationItem.searchController = nil
    check(
      columns.nav(outlet: 100, column: 1) === empty && empty?.topViewController === selected
        && empty?.viewControllers.count == 1 && blank?.navigationController == nil,
      "selection replaced empty detail")
    empty?.setNavigationBarHidden(true, animated: false)
    select([home])
    check(
      columns.nav(outlet: 100, column: 1) === empty && hasSidebarItem()
        && selected.navigationController == nil && sidebar.splitViewController != nil,
      "clearing selection replaced the split")
    reportedColumns = [leading, trailing.offsetBy(dx: 1, dy: 0)]
    columns.layoutColumns(self, outlet: 100)
    check(
      columns.columnCount(outlet: 100) == 0 && sidebar.parent === parent,
      "empty detail crossed hinge")
    reportedColumns = [leading, trailing]
    columns.layoutColumns(self, outlet: 100)
    reportedColumns = []
    columns.layoutColumns(self, outlet: 100)
    check(
      columns.columnCount(outlet: 100) == 0 && sidebar.parent === parent
        && sidebar.viewControllers == [primaryPage] && posts == 0,
      "empty detail changed route on fold")
    reportedColumns = [leading, trailing]
    select([home, detail])
    let lastSplit = sidebar.splitViewController
    primaryPage.navigationItem.searchController = search
    search.isActive = true
    columns.nav(outlet: 100, column: 1)?.setViewControllers([results], animated: false)
    columns.layoutColumns(self, outlet: 100)
    parent.traitOverrides.horizontalSizeClass = .compact
    parent.view.layoutIfNeeded()
    reportedColumns = []
    select([home])
    search.isActive = false
    var folded = detail
    folded.column = 0
    select([home, folded])
    check(
      sidebar.splitViewController === lastSplit && lastSplit?.parent === parent,
      "compact navigation removed its primary")
    columns.teardownSecondaryColumns(outlet: 100)
    check(
      lastSplit?.parent == nil && sidebar.parent === parent,
      "compact dismissal left a split over the selection")
    primaryPage.navigationItem.searchController = nil
    splitSpecs = [:]
    parent.traitOverrides.remove(UITraitHorizontalSizeClass.self)
  }

  @available(iOS 26, *)
  func checkInspectorTransfer(
    _ info: ExactSceneEntry, _ check: (Bool, String) -> Void, wait: (() -> Bool) async -> Bool
  ) async {
    guard let original = secondary, let parent = window?.rootViewController,
      let controller = controllers[info.visit], let entries = snapshot?.entries
    else {
      check(false, "missing inspector before transfer")
      return
    }
    let replacement = UINavigationController(rootViewController: UIViewController())
    let split = makeColumnContainer(self, replacement) as! UISplitViewController
    split.traitOverrides.horizontalSizeClass = .regular
    parent.addChild(split)
    addSubview(split.view)
    split.view.frame = CGRect(x: 0, y: 0, width: 1050, height: 700)
    split.didMove(toParent: parent)
    split.view.layoutIfNeeded()
    guard let (panel, _) = inspectorChrome(self) else {
      check(false, "missing panel before transfer")
      return
    }
    paintProbe.implicit_backgrounds = 1
    refreshInspectorPaint(self, panel, info)
    func checkFills() {
      let clear = ExactScenePaint(background_light: 0, background_dark: 0)
      check(
        paintProbe.applied[info.node] == clear
          && paintProbe.applied[paintProbe.scroll] == paintProbe.paint,
        "transfer erased authored scroll or covered route")
    }
    checkFills()
    let field = InspectorField(frame: CGRect(x: 20, y: 80, width: 160, height: 44))
    var ended = 0
    field.addAction(UIAction { _ in ended += 1 }, for: .editingDidEnd)
    controller.view.addSubview(field)
    check(field.becomeFirstResponder(), "inspector field did not focus")
    field.setMarkedText("かな", selectedRange: NSRange(location: 1, length: 1))
    func checkEdit() {
      check(field.isFirstResponder && ended == 0, "inspector transfer lost focus")
      check(field.window === window, "inspector transfer left the window")
      check(field.superview === controller.view, "inspector transfer lost the field")
      check(
        field.markedTextRange.flatMap { field.text(in: $0) } == "かな"
          && field.selectedTextRange.flatMap { field.text(in: $0) } == "な",
        "inspector transfer lost composition")
    }
    checkEdit()

    secondary = replacement
    check(syncInspector(self, entries) == info.visit, "replacement inspector unavailable")
    checkFills()
    checkEdit()
    secondary = original
    check(mountedInspector(self) == nil, "previous split retained inspector")
    check(syncInspector(self, entries) == info.visit, "inspector did not return to original split")
    split.willMove(toParent: nil)
    split.view.removeFromSuperview()
    split.removeFromParent()
    checkFills()
    checkEdit()
    guard let owner = original.splitViewController else {
      check(false, "missing split for inspector sheet")
      return
    }
    owner.traitOverrides.horizontalSizeClass = .compact
    owner.view.layoutIfNeeded()
    check(await wait { owner.isCollapsed && owner.transitionCoordinator == nil }, "did not fold")
    var compact = info
    compact.column = 0
    compact.modal_group = 2
    compact.presentation = ScenePresentation.sheet.rawValue
    snapshot?.entries = entries.map { $0.visit == info.visit ? compact : $0 }
    entryByNode[info.node] = compact
    _ = syncInspector(self, snapshot!.entries)
    check(modals.holdsEditor(field, under: controller.view), "mounted in a detached sheet")
    presentWaitingModals(animated: false)
    let shown = await wait {
      self.modals.navigation[2]?.topViewController === controller
        && controller.view.window === self.window && controller.transitionCoordinator == nil
    }
    check(shown, "missing compact inspector sheet")
    check(await wait { field.refreshedInSheet }, "inspector keyboard stayed suspended")
    checkEdit()
    let outgoing = modals.navigation[2]?.presentationController?.containerView
    check(outgoing?.window != nil && outgoing?.isHidden == false, "missing sheet surface")
    compact.presentation = ScenePresentation.inspector.rawValue
    snapshot?.entries = entries.map { $0.visit == info.visit ? compact : $0 }
    entryByNode[info.node] = compact
    owner.traitOverrides.horizontalSizeClass = .regular
    owner.view.layoutIfNeeded()
    let transferred = await wait {
      self.modals.navigation[2] == nil
        && controller.navigationController === inspectorChrome(self)?.0
    }
    check(
      transferred && (outgoing?.window == nil || outgoing?.isHidden == true),
      "empty sheet covered the expanded inspector")
    let reopened = await wait {
      !owner.isCollapsed && owner.transitionCoordinator == nil
        && mountedInspector(self) == info.visit
        && self.modals.navigation[2] == nil && controller.view.window === self.window
    }
    check(reopened, "missing expanded inspector")
    check(await wait { outgoing?.window == nil }, "inspector sheet stayed attached")
    snapshot?.entries = entries
    entryByNode[info.node] = info
    checkEdit()
    field.insertText("仮名")
    check(field.text == "仮名" && field.markedTextRange == nil, "inspector conversion failed")
    // Close the visit between the collapse callback and sheet presentation.
    _ = owner.delegate?.splitViewController?(
      owner, topColumnForCollapsingToProposedTopColumn: .secondary)
    check(field.isFirstResponder && ended == 0, "inspector ended before sheet presentation")
    snapshot?.entries = entries.filter { $0.visit != info.visit }
    entryByNode[info.node] = nil
    _ = syncInspector(self, snapshot!.entries)
    check(
      ended == 1 && field.window == nil && modals.inspectorEdit == nil,
      "closed inspector kept an editor")
    field.removeFromSuperview()
    snapshot?.entries = entries
    entryByNode[info.node] = info
    check(syncInspector(self, entries) == info.visit, "could not reattach inspector")
    check(
      controller.navigationController === inspectorChrome(self)?.0
        && controller.view.backgroundColor == .clear && !controller.view.isOpaque,
      "old panel restored the attached inspector")
  }
}
