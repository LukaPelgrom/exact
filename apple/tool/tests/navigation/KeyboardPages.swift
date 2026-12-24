import UIKit

extension FoldHostProbeMain {
  static func keyboardPages() {
    probe_contain()
    defer { probe_cover() }
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let window = UIWindow(frame: host.frame)
    window.addSubview(host)
    host.scheduleViewportUpdate()
    host.publishPendingViewport()
    host.entryByNode[8] = ProbeEntry(visit: 43)
    host.entryByNode[9] = ProbeEntry(modal_group: 4, visit: 44)
    // A stack's page, the page of a column beside it, and a modal page that the probe refuses.
    let pages = [(7, 390), (8, 220), (9, 390)].map { tag, width in
      let controller = UIViewController()
      let page = SceneContent(frame: CGRect(x: 0, y: 0, width: width, height: 844))
      page.tag = tag
      controller.view = page
      host.controllers[UInt64(tag + 35)] = controller
      host.addSubview(page)
      page.layoutIfNeeded()
      page.host = host
      return page
    }
    var reported = [probe_owner_calls(), probe_second_calls()]
    func expect(_ count: Int32, _ message: String) {
      let now = [probe_owner_calls(), probe_second_calls()]
      check(now == reported.map { $0 + count }, message)
      reported = now
    }

    // A header search can keep the window and its pages at their size.
    host.observed = CGRect(x: 0, y: 516, width: 390, height: 328)
    for _ in 0..<2 {
      var taken = 0
      host.nextTake = {
        taken += 1
        expect(1, "a page that kept its size missed the keyboard")
        let covered = probe_last_sample().keyboard_height
        check(covered == 328, "a window that kept its size missed the keyboard")
      }
      host.publishKeyboardResize()
      check(taken == 1, "a page that kept its size waited for the next turn")
      check(host.refusals.isEmpty, "a modal page was reported with the keyboard")
      expect(1, "a page was not measured after the window's revision")
      drainOwnerReports()
      expect(0, "a page was reported twice")
    }

    // A window without pages, whose field has published a revision that still waits for its frame.
    let shown = host.controllers
    host.controllers = [:]
    var settled = 0
    let waiting = CFRunLoopObserverCreateWithHandler(nil, 0, false, 0) { _, _ in }
    host.acknowledgement = waiting
    host.acknowledgeViewport = { _, _ in
      check(!UIView.areAnimationsEnabled, "a waiting revision joined the keyboard's animation")
      settled += 1
      host.acknowledgement = nil
    }
    host.frame.size.height = 516
    host.nextTake = {
      check(host.acknowledgement == nil, "a waiting revision held the keyboard back")
      check(probe_last_sample().height == 516, "the window missed the keyboard's revision")
    }
    host.publishKeyboardResize()
    check(host.nextTake == nil && settled == 1, "the window waited for the next turn")

    // One revision moves a page and the window. The page does not change after it.
    host.controllers = shown.filter { $0.key == 42 }
    pages[0].frame.size.height = 600
    host.frame.size.height = 600
    let takes = host.takes
    host.nextTake = {
      let sizes = (probe_owner().height, probe_last_sample().height)
      check(sizes == (600, 600), "the page and the window did not share a revision")
      host.acknowledgement = waiting
      probe_cover()
    }
    host.publishKeyboardResize()
    check(host.takes == takes + 1 && settled == 1, "an unchanged page took another revision")

    // An acknowledgement that runs now cannot be entered again. The resize stays queued.
    CFRunLoopObserverInvalidate(waiting)
    probe_contain()
    host.frame.size.height = 516
    host.scheduleViewportUpdate()
    let calls = probe_owner_calls()
    host.publishKeyboardResize()
    check(settled == 1, "a running acknowledgement was entered again")
    check(
      host.viewportUpdatePending && probe_owner_calls() == calls,
      "a running acknowledgement lost the keyboard's resize")
  }
}
