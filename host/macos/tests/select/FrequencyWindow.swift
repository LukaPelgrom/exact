extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    guard let window, !window.isVisible, let host = sessionView, host.bounds.width == 900
    else { fatalError("expected a 900 point settings window") }
    func control(_ name: String) -> SceneSelectView {
      guard let id = host.nodeByTestId(name), let view = host.views[id] as? SceneSelectView
      else { fatalError("missing pop-up \(name)") }
      return view
    }
    let grouped = control("grouped")
    let plain = control("plain")
    let long = control("long")
    func fits(_ view: SceneSelectView) -> Bool {
      let popup = view.popup
      let title = popup.cell!.titleRect(forBounds: popup.bounds)
      return title.width >= popup.attributedTitle.size().width
    }
    for title in ["Daily", "Weekly", "Monthly"] {
      if title != "Daily" { precondition(grouped.selectValueFromScript(title)) }
      window.layoutIfNeeded()
      for view in [grouped, plain] {
        let popup = view.popup
        guard popup.title == title, popup.bounds.width >= popup.intrinsicContentSize.width,
          fits(view)
        else {
          let message = "\(title) needs \(popup.intrinsicContentSize) in \(popup.bounds)"
          FileHandle.standardError.write(Data(message.utf8))
          exit(1)
        }
      }
    }
    let pairs = ["largeFont", "besideLargeFont", "unmatched", "besideUnmatched"].map(control)
    let widths = pairs.map { $0.popup.bounds.width }
    guard widths == [97, 97, 97, 97],
      pairs.allSatisfy({ $0.popup.title == "Monthly" && fits($0) })
    else {
      let message = "Expected two 194-point rows of whole Monthly titles, got widths \(widths)"
      FileHandle.standardError.write(Data(message.utf8))
      exit(1)
    }
    precondition(fits(long) && long.popup.bounds.width >= long.popup.intrinsicContentSize.width)
    window.setContentSize(NSSize(width: 320, height: host.bounds.height))
    window.layoutIfNeeded()
    let row = long.superview!.bounds
    precondition(row.width < long.popup.intrinsicContentSize.width)
    precondition(row.contains(long.frame) && !fits(long) && fits(grouped))
  }
}
