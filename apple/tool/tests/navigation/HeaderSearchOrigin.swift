import UIKit

@MainActor
private final class HeaderSearch: UISearchController {
  final class Events {
    var origin: SearchListOrigin?
  }
  let events = Events()
}

// The probe drives focus and the native clamp separately from the inset sample.
@MainActor
private final class FindField: UITextField {
  var reportsFocus = true
  override var isFirstResponder: Bool { reportsFocus }
}

private final class ResultsRoot: UIView {}

@MainActor
func searchScrollRoute(_ view: UIView) -> UInt32? {
  view is ResultsRoot ? 73 : nil
}

extension FoldHostProbeMain {
  private static func resultTitleChanges() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 466, height: 620))
    host.snapshot?.header.revision = 9
    let list = MovingList(frame: host.bounds)
    list.contentSize = CGSize(width: 466, height: 1800)
    let results = ResultsRoot(frame: host.bounds)
    host.addSubview(results)
    results.addSubview(list)
    host.views[11] = list
    host.locateScrollInset(11, under: results)
    host.terms.overlap.top = 24
    host.applyReportedInsets()
    list.contentOffset.y = 148

    for detached in [false, true] {
      // UIKit adds the title during the move, then withdraws it before
      // the result controller reports the full obstruction.
      list.contentInset.top += 58
      list.contentOffset.y = 90
      let moving = ViewportScrollInsets.Position(list)
      list.contentInset.top -= 58
      list.contentOffset.y = 148
      list.frame.size = CGSize(width: 951, height: 635)
      list.originChanges = 0
      host.terms.overlap.top = 82
      host.applyReportedInsets([11: moving])
      host.applyReportedInsets()
      check(
        list.contentOffset.y == 90 && list.adjustedContentInset.top == 82
          && list.originChanges == 1,
        "the expanded result title covered the reader")

      let open = ViewportScrollInsets.Position(list)
      list.frame.size = host.bounds.size
      list.originChanges = 0
      if detached {
        host.terms.overlap.top = 0
        host.applyReportedInsets([11: open])
        check(list.contentOffset.y == 172, "the result reader lost the intermediate edge")
        list.originChanges = 0
      }
      host.terms.overlap.top = 24
      host.applyReportedInsets(detached ? [:] : [11: open])
      check(
        list.contentOffset.y == 148 && list.adjustedContentInset.top == 24
          && list.originChanges == 1,
        "the collapsed result title moved the reader")
    }

    let resting = ViewportScrollInsets.Position(list)
    list.frame.size = CGSize(width: 951, height: 635)
    list.simulateDrag = true
    list.contentOffset.y = 163
    list.originChanges = 0
    host.terms.overlap.top = 82
    host.applyReportedInsets([11: resting])
    check(
      list.contentOffset.y == 163 && list.originChanges == 0,
      "the result title took over a drag")
  }

  static func headerSearchOrigin() {
    resultTitleChanges()
    indicatorChanges()
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let page = UIViewController()
    let search = HeaderSearch(searchResultsController: nil)
    page.navigationItem.searchController = search
    host.controllers[42] = page
    host.snapshot?.header.revision = 9
    let pane = SceneContent(frame: host.bounds)
    pane.tag = 7
    page.view = pane
    host.addSubview(pane)
    let list = UIScrollView(frame: host.bounds)
    list.contentInsetAdjustmentBehavior = .never
    list.contentSize = CGSize(width: 390, height: 2108)
    host.views[11] = list
    pane.addSubview(list)
    host.locateScrollInset(11, under: pane)
    host.applyScrollInsets(cover: true, barChanges: [])

    func apply(_ height: Float) {
      host.terms.keyboard.bottom = height
      host.applyReportedInsets()
    }
    func requestAtClamp(_ label: String, _ focus: () -> Void, from y: Float, keyboard: Float) {
      let requests = Snapshot()
      list.contentSize.width += 50
      requests.publish(host, left: 0, top: y)
      focus()
      requests.publish(host, left: 20, top: y)
      apply(keyboard)
      check(
        list.contentOffset == CGPoint(x: 20, y: CGFloat(y)),
        "\(label) lost its reader on a horizontal request")
      focus()
      // The new request reaches the same end as UIKit's clamp.
      requests.publish(host, left: 20, top: 1330)
      apply(keyboard)
      check(
        list.contentOffset == CGPoint(x: 20, y: 1330 + CGFloat(keyboard)),
        "\(label) overrode a new bottom request")
      list.contentSize.width -= 50
      list.contentOffset.x = 0
    }
    func focusAtEnd() {
      apply(0)
      list.contentInset.bottom = 86
      list.contentOffset.y = 1350
      search.events.origin = SearchListOrigin(list)
      // Moving the toolbar reduces its clearance before the keyboard arrives.
      list.contentInset.bottom = 66
      list.contentOffset.y = 1330
    }
    check(SearchListOrigin(list) == nil, "header search captured the top")
    list.contentOffset.y = 220
    check(SearchListOrigin(list) == nil, "header search captured a middle row")
    focusAtEnd()
    check(takeSearchOrigin(host, 11, UIScrollView()) == nil, "another scroller took the origin")
    apply(347)
    check(list.contentInset.bottom == 413, "search lost keyboard clearance")
    check(list.contentOffset.y == 1350, "expanding search moved the list to the keyboard")
    check(search.events.origin == nil, "search reused a consumed origin")
    list.contentOffset.y = 1677
    apply(367)
    check(list.contentOffset.y == 1697, "later resizes stopped following the bottom")
    focusAtEnd()
    list.contentOffset.y = 400
    apply(347)
    check(list.contentOffset.y == 400, "search overrode a new reading position")
    requestAtClamp("header", focusAtEnd, from: 1350, keyboard: 347)
    focusAtEnd()
    list.contentSize.height -= 48
    list.contentOffset.y = 1282
    apply(347)
    check(list.contentOffset.y == 1629, "search restored a stale list extent")
    list.contentSize.height += 48
    focusAtEnd()
    host.addSubview(list)
    apply(0)
    pane.addSubview(list)
    apply(347)
    check(
      list.contentOffset.y == 1677 && search.events.origin == nil,
      "search restored a position saved before the list left its route")
    focusAtEnd()
    host.entryByNode[7]?.visit = 43
    apply(347)
    check(list.contentOffset.y == 1677, "search reused a retired visit")

    let field = FindField(frame: CGRect(x: 20, y: 700, width: 200, height: 44))
    field.returnKeyType = .search
    field.tag = 19
    host.views[19] = field
    host.addSubview(field)
    func atEnd() {
      apply(0)
      list.contentOffset.y = 1330
      host.rememberFloatingSearch(field)
      apply(320)
    }
    atEnd()
    check(list.contentOffset.y == 1650, "search changed an overlapping list on another route")
    host.addSubview(list)
    atEnd()
    check(list.contentOffset.y == 1330, "overlaid search shifted the reader to the keyboard")
    check(list.contentInset.bottom == 386, "overlaid search lost the final row")
    list.contentOffset.y = 1650
    apply(340)
    check(list.contentOffset.y == 1670, "resize after search activation lost bottom attachment")
    // UIKit drops the home-indicator inset before the host sees the keyboard.
    func clampAtFocus() {
      apply(0)
      list.contentInset.bottom = 100
      list.contentOffset.y = 1364
      host.rememberFloatingSearch(field)
      list.contentInset.bottom = 66
      list.contentOffset.y = 1330
    }
    clampAtFocus()
    apply(320)
    check(list.contentOffset.y == 1364, "find lost the original bottom inset")
    check(host.scrollInsets.floatingSearch.isEmpty, "find left a pending origin")
    clampAtFocus()
    list.contentOffset.y = 507
    apply(320)
    check(list.contentOffset.y == 507, "find overrode a new reading position")
    requestAtClamp("find", clampAtFocus, from: 1364, keyboard: 320)
    clampAtFocus()
    list.contentSize.height -= 20
    list.contentOffset.y = 1310
    apply(320)
    check(list.contentOffset.y == 1630, "find restored a changed document")
    list.contentSize.height += 20
    clampAtFocus()
    field.reportsFocus = false
    apply(320)
    check(list.contentOffset.y == 1650, "find restored a resigned field")
    field.reportsFocus = true
    clampAtFocus()
    let other = SceneContent(frame: host.bounds)
    other.tag = 8
    host.addSubview(other)
    other.addSubview(list)
    apply(320)
    check(list.contentOffset.y == 1650, "find restored a moved list")
    host.addSubview(list)
    clampAtFocus()
    host.views[19] = FindField()
    apply(320)
    check(list.contentOffset.y == 1650, "find restored a replaced editor")
    host.views[19] = field
    field.returnKeyType = .send
    atEnd()
    check(list.contentOffset.y == 1650, "message composer detached from the last row")
    field.returnKeyType = .search
    field.frame.origin.x = 450
    atEnd()
    check(list.contentOffset.y == 1650, "search in a different pane changed the list")
    list.addSubview(field)
    field.frame.origin = CGPoint(x: 20, y: 1570)
    atEnd()
    check(list.contentOffset.y == 1650, "inline editor detached from the last row")
  }
}

// Model the native home indicator independently of the keyboard. A manual
// reader should move only when the obstruction itself changes.
@MainActor private final class KeyboardPort: UIScrollView {
  override var safeAreaInsets: UIEdgeInsets {
    UIEdgeInsets(top: 0, left: 0, bottom: 34, right: 0)
  }
  var reveals = 0
  var editing = false
}

@MainActor func prepareEditorReveal(
  _ owner: SessionView, _ scroll: UIScrollView, _ previous: CGFloat?, _ clearance: CGFloat
) -> (() -> Void)? {
  guard previous != clearance, let port = scroll as? KeyboardPort else { return nil }
  port.reveals += 1
  guard port.editing else { return nil }
  return {
    port.scrollRectToVisible(CGRect(x: 0, y: 1415, width: 180, height: 40), animated: false)
  }
}

extension FoldHostProbeMain {
  static func indicatorChanges() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let list = KeyboardPort(frame: host.bounds)
    host.addSubview(list)
    list.contentSize = CGSize(width: 390, height: 1500)
    host.snapshot?.header.revision = 9
    host.views[11] = list
    host.locateScrollInset(11, under: host)
    host.policy = .init(mode: .never)
    host.terms.keyboard.bottom = 336
    host.applyReportedInsets()
    check(
      list.reveals == 1 && list.verticalScrollIndicatorInsets.bottom == 302,
      "the keyboard must clear the home indicator once")
    list.contentOffset.y = 280
    host.policy?.automaticIndicators = false
    host.applyReportedInsets()
    check(
      list.reveals == 1 && list.contentOffset.y == 280
        && list.verticalScrollIndicatorInsets.bottom == 0,
      "changing the indicator policy reclaimed a manual scroll")
    host.policy?.automaticIndicators = true
    host.terms.keyboard.bottom = 370
    host.applyReportedInsets()
    check(
      list.reveals == 2 && list.verticalScrollIndicatorInsets.bottom == 336,
      "an unchanged indicator contribution hid a keyboard resize")
    host.terms.keyboard.bottom = 0
    host.applyReportedInsets()
    list.contentOffset.y = 656
    list.editing = true
    host.terms.keyboard.bottom = 336
    host.applyReportedInsets()
    check(list.contentOffset.y == 947, "the list carried its footer above the keyboard")
    host.terms.keyboard.bottom = 0
    host.applyReportedInsets()
    // The old column can have more travel than the mounted sheet.
    list.contentSize.height = 1900
    list.contentOffset.y = 1056
    let prior = ViewportScrollInsets.Position(list)
    list.contentSize.height = 1500
    list.contentOffset.y = 656
    host.terms.keyboard.bottom = 336
    host.applyReportedInsets([11: prior])
    check(list.contentOffset.y == 947, "the old column pushed the field above the keyboard")
  }
}
