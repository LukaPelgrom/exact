import UIKit

class SceneContentBase: UIView {
  var extraLeft: CGFloat = 0
  var extraRight: CGFloat = 0
  override var safeAreaInsets: UIEdgeInsets {
    var safe = super.safeAreaInsets
    safe.left += extraLeft
    safe.right += extraRight
    return safe
  }
}

private final class SheetPage: UIViewController {
  override var presentingViewController: UIViewController? {
    navigationController?.presentingViewController
  }
}

private final class SheetPresenter: UIViewController {
  var presented: UIViewController?
  override var presentedViewController: UIViewController? { presented }
}

private final class SheetNavigation: UINavigationController {
  weak var presenter: UIViewController?
  var sheet: UISheetPresentationController?
  override var presentationController: UIPresentationController? {
    sheet ?? super.presentationController
  }
  override var presentingViewController: UIViewController? { presenter }
}

extension SessionView {
  func awaitingSheetBounds(_ route: UInt32?) -> Bool { route == 75 }
}

extension FoldHostProbeMain {
  // The medium sheet observed in LLP 1263 R9 has a smaller frame than its
  // allocation. The keyboard stays in the window as the sheet changes size.
  static func sheetInsets() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
    let list = UIScrollView(frame: window.bounds)
    let session = insetHost(list, size: window.bounds.size)
    addPane(session, 75).addSubview(list)
    session.terms.overlap.top = 20
    session.applyReportedInsets()
    check(list.contentInset.top == 0, "detached sheet borrowed the window overlap")
    window.addSubview(session)
    session.applyReportedInsets()
    check(list.contentInset.top == 20, "attached sheet dropped the overlap")
    session.removeFromSuperview()

    let host = SessionView(frame: window.bounds)
    window.addSubview(host)
    let controller = SheetPage()
    let page = SceneContent(frame: .zero)
    page.tag = 7
    controller.view = page
    host.controllers[42] = controller
    host.addSubview(page)
    page.host = host
    host.top = 0
    let dock: CGFloat = 328
    host.observed = CGRect(x: 0, y: 874 - dock, width: 402, height: dock)

    func sample() {
      let before = probe_owner_calls()
      page.layoutSubviews()
      let deadline = Date(timeIntervalSinceNow: 1)
      while probe_owner_calls() == before && Date() < deadline {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.005))
      }
      check(probe_owner_calls() > before, "missing sheet report")
    }

    func place(height: CGFloat, gap: CGFloat) {
      let scale = (402 - 2 * gap) / 402
      page.bounds = CGRect(x: 0, y: 0, width: 402, height: height)
      page.center = CGPoint(x: 201, y: 874 - gap - height * scale / 2)
      page.transform = CGAffineTransform(scaleX: scale, y: scale)
      sample()
      let report = probe_owner()
      check(report.width == 402 && report.height == Float(height), "sheet used screen size")
      check(report.safe_area.bottom == 34, "sheet changed local clearance")
      let overlap = Float((dock - gap) / scale)
      print("sheet width \(report.width), gap \(gap), keyboard \(probe_owner_keyboard())")
      check(
        abs(probe_owner_keyboard() - overlap) < 0.01, "keyboard depth outside sheet coordinates")
    }

    let medium: CGFloat = 469 + 2.0 / 3
    place(height: medium, gap: 8)
    place(height: 812, gap: 0)
    place(height: medium, gap: 8)
    host.observed = .zero
    sample()
    check(probe_owner_keyboard() == 0, "scaled sheet kept the dismissed keyboard")

    probe_cover()
    let nav = SheetNavigation(rootViewController: controller)
    nav.modalPresentationStyle = .pageSheet
    nav.sheet = nav.sheetPresentationController
    nav.sheet?.detents = [.medium(), .large()]
    defer { nav.sheet = nil }
    check(nav.sheet?.detents.count == 2, "missing sheet configuration")
    sample()
    check(probe_owner().cover == 1, "unpresented navigation cleared the covering route")
    let presenter = SheetPresenter()
    nav.presenter = presenter
    presenter.presented = UIViewController()
    sample()
    check(probe_owner().cover == 1, "embedded stack inherited a parent presentation")
    presenter.presented = nav
    sample()
    check(probe_owner().cover == 0, "presented sheet lost its own clearance")

    probe_contain()
    host.entryByNode[7]?.modal_group = 1
    sample()
    let before = probe_owner_calls()
    host.top = 12
    page.safeAreaInsetsDidChange()
    check(probe_owner_calls() == before, "sheet reported insets against the old bounds")
    var immediate = false
    host.nextTake = { immediate = flushOwnerLayout(host, Revision()) }
    page.bounds.size.height += 60
    page.setNeedsLayout()
    page.layoutIfNeeded()
    check(probe_owner_calls() == before + 1, "sheet resize waited for the next turn")
    check(probe_owner().height == Float(page.bounds.height), "sheet resize kept its old height")
    check(probe_owner().safe_area.top == 12, "sheet resize lost the new inset")
    check(immediate, "sheet acknowledgement waited for the run loop")
    check(!flushOwnerLayout(host, Revision()), "sheet resize escaped layout")

    // Folding the display can resize a sheet with only the default large stop.
    nav.sheet?.detents = [.large()]
    for width: CGFloat in [653, 374, 653] {
      let calls = probe_owner_calls()
      page.bounds.size.width = width
      page.setNeedsLayout()
      page.layoutIfNeeded()
      check(probe_owner_calls() == calls + 1, "single-stop sheet width waited for the next turn")
      check(probe_owner().width == Float(width), "single-stop sheet kept its previous width")
    }
    let calls = probe_owner_calls()
    page.bounds.size.height += 74
    page.setNeedsLayout()
    page.layoutIfNeeded()
    check(probe_owner_calls() == calls + 1, "single-stop sheet height waited for the next turn")
    check(
      probe_owner().height == Float(page.bounds.height), "single-stop sheet kept its old height")
    // The horizontal inset may settle after the last bounds change.
    probe_cover()
    let originalRight = page.safeAreaInsets.right
    for right: CGFloat in [76, 0] {
      let before = probe_owner_calls()
      page.extraRight = right
      page.safeAreaInsetsDidChange()
      check(probe_owner_calls() == before, "sheet published the inset before layout")
      page.setNeedsLayout()
      page.layoutIfNeeded()
      check(probe_owner_calls() == before + 1, "sheet missed an inset at fixed bounds")
      check(
        probe_owner().safe_area.right == Float(originalRight + right), "sheet kept the old inset")
    }
    let settled = probe_owner_calls()
    page.setNeedsLayout()
    page.layoutIfNeeded()
    check(probe_owner_calls() == settled, "unchanged sheet layout reentered the session")
    host.acknowledgement = pendingObserver()
    page.bounds.size.width -= 10
    page.setNeedsLayout()
    page.layoutIfNeeded()
    check(probe_owner_calls() == settled, "sheet resize crossed a pending acknowledgement")
    host.acknowledgement = nil
    page.setNeedsLayout()
    page.layoutIfNeeded()
    check(probe_owner_calls() == settled + 1, "sheet resize lost after acknowledgement")
    probe_contain()

    // A viewport sample can intervene between two layouts of the same sheet.
    host.modals.navigation[1] = nav
    host.modals.order = [1]
    probe_set_sample_result(1)
    let parent = FakeFoldHostView(frame: host.bounds)
    presenter.view = parent
    host.addSubview(parent)
    func publish(_ edge: CGFloat? = nil, resize: Bool = true) -> Bool {
      let prior = probe_owner_calls()
      if resize { host.frame.size.width += 1 } else { host.font = 0 }
      if let edge { parent.overrideSafeAreaInsets.right = edge }
      let takes = host.takes
      var immediate = false
      host.nextTake = {
        if let edge {
          check(probe_owner_calls() == prior + 1, "viewport missed the front sheet sample")
          let band = probe_band(2)
          check(
            band.relation == 1 && band.insets.right == Float(edge),
            "viewport kept the old presenter")
        } else {
          check(probe_owner_calls() == prior, "viewport sampled an inactive or unchanged sheet")
        }
        immediate = flushOwnerLayout(host, Revision())
      }
      host.scheduleViewportUpdate()
      host.publishPendingViewport()
      check(host.takes == takes + 1, "viewport and sheet did not publish together")
      return immediate
    }
    check(!publish(76), "unrelated viewport forced a sheet acknowledgement")
    check(!publish(resize: false), "fixed viewport forced a sheet acknowledgement")
    host.modals.boundsUpdatePending = true
    check(publish(84), "viewport blocked the next sheet layout")
    host.entryByNode[7]?.modal_group = 2
    check(!publish(), "retired page forced a viewport acknowledgement")
    host.entryByNode[7]?.modal_group = 1
    presenter.presented = nil
    check(!publish(), "detached sheet forced a viewport acknowledgement")
    presenter.presented = nav
    let beforeLayout = probe_owner_calls()
    page.extraRight = 4
    page.safeAreaInsetsDidChange()
    sampleSheetPresenter(host)
    check(probe_owner_calls() == beforeLayout, "viewport advanced a pending sheet inset")
    page.setNeedsLayout()
    page.layoutIfNeeded()
    check(probe_owner_calls() == beforeLayout + 1, "viewport swallowed the next sheet layout")

    // The presenter can change while the child and window stay still.
    host.modals.boundsUpdatePending = false
    parent.frame.size.width = 220
    let prior = probe_owner_calls()
    let takes = host.takes
    parent.overrideSafeAreaInsets.bottom = 68
    host.nextTake = {
      check(probe_owner_calls() == prior + 1, "presenter published before its child")
      check(
        probe_band(2).relation == 1 && probe_band(2).insets.bottom == 68,
        "sheet kept its previous presenter inset")
    }
    host.reportContentOwner(
      parent, rect: parent.bounds, node: 8, generation: 2,
      session: host.session!)
    check(host.takes == takes + 1, "nested sheet repeated the presenter publication")

    let other = UIViewController()
    let sibling = UIView(frame: parent.bounds)
    other.view = sibling
    host.addSubview(sibling)
    host.reportContentOwner(
      sibling, rect: sibling.bounds, node: 8, generation: 2, session: host.session!)
    check(host.takes == takes + 2, "missing unrelated owner update")
    check(probe_owner_calls() == prior + 1, "unrelated owner resampled the sheet")

    // The next page layout can arrive while a previous revision is still held.
    drainOwnerReports()
    host.acknowledgement = pendingObserver()
    sample()
    host.acknowledgement = nil
    check(!consumeSheetLayout(host), "unchanged sheet requested another update")
    func heldResize() {
      host.acknowledgement = pendingObserver()
      let before = probe_owner_calls()
      page.bounds.size.width += 10
      page.setNeedsLayout()
      page.layoutIfNeeded()
      drainOwnerReports()
      check(
        probe_owner_calls() > before && probe_owner().width == Float(page.bounds.width),
        "sheet lost the size measured during acknowledgement")
      host.acknowledgement = nil
    }
    heldResize()
    check(consumeSheetLayout(host), "acknowledgement postponed the measured sheet")
    check(!consumeSheetLayout(host), "sheet reused the same measurement twice")
    heldResize()
    presenter.presented = nil
    check(!consumeSheetLayout(host), "acknowledgement accepted a detached sheet")
    presenter.presented = nav
    check(!consumeSheetLayout(host), "sheet reused the retired measurement")
    host.modals.navigation.removeAll()
    page.host = nil
  }
}
