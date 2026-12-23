import UIKit

@MainActor func observeFrameHealth(_ window: UIWindow) {
  window.addGestureRecognizer(FrameHealthTap(window))
}

// Each window owns its counters through the recognizer. The link stays passive
// so observing an idle window never schedules the next update.
private final class FrameHealthTap: UITapGestureRecognizer, UIGestureRecognizerDelegate {
  private let link: UIUpdateLink
  private var counts = UIUpdateCounts()
  private weak var reportAlert: UIAlertController?
  private var showingReport: Bool { reportAlert?.presentingViewController != nil }

  init(_ window: UIWindow) {
    link = UIUpdateLink(view: window)
    super.init(target: nil, action: nil)
    numberOfTouchesRequired = 4
    cancelsTouchesInView = false
    delaysTouchesEnded = false
    delegate = self
    addTarget(self, action: #selector(showReport))
    for phase in [
      UIUpdateActionPhase.afterCATransactionCommit, .afterLowLatencyCATransactionCommit,
    ] {
      let lowLatency = phase == .afterLowLatencyCATransactionCommit
      link.addAction(to: phase) { [weak self] _, info in
        let finish = CACurrentMediaTime()
        guard let self, !showingReport else { return }
        counts.commit(at: finish, deadline: info.completionDeadlineTime, lowLatency: lowLatency)
        counts.observerSeconds += CACurrentMediaTime() - finish
      }
    }
    link.isEnabled = true
  }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer,
    shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
  ) -> Bool { true }

  func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive event: UIEvent)
    -> Bool
  {
    event.type == .touches && event.allTouches?.isEmpty == false
  }

  @objc func showReport() {
    guard !showingReport, var presenter = (view as? UIWindow)?.rootViewController else { return }
    while let next = presenter.presentedViewController { presenter = next }
    guard !presenter.isBeingDismissed, !presenter.isBeingPresented else { return }
    let report = counts.report
    let alert = UIAlertController(
      title: "Frame Health",
      message: """
        \(counts.late) of \(counts.updates) UI updates late
        Counting time: \(counts.observerMicroseconds) µs
        """, preferredStyle: .alert)
    alert.addAction(
      UIAlertAction(title: "Copy Report", style: .default) { _ in
        UIPasteboard.general.string = report
      })
    alert.addAction(
      UIAlertAction(title: "Clear", style: .default) { [weak self] _ in
        self?.counts = UIUpdateCounts()
      })
    alert.addAction(UIAlertAction(title: "Resume", style: .cancel))
    reportAlert = alert
    presenter.present(alert, animated: true)
  }
}
