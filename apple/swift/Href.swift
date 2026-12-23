import UIKit

extension SessionView {
  @discardableResult func followHref(_ id: UInt32) -> Bool {
    guard let s = snapshot, let r: ExactSceneHref = s.row(id, .href) else { return false }
    let destination = s.hrefValue(id)
    if r.external == 0 {
      if let target = s.nativeTarget(id) { nativeInput(target, .navigate, value: destination) }
    } else {
      guard let url = URL(string: destination) else {
        refuse("href is not a URL; include its scheme")
        return true
      }
      UIApplication.shared.open(url, options: [:]) { [weak self] opened in
        guard let self = self else { return }
        if !opened { self.refuse("external href was refused; use a URL the system can open") }
        self.notifyExternalHrefCompleted(destination, opened)
      }
    }
    return true
  }
  func hrefFace(_ id: UInt32) {
    guard let link = views[id] as? LinkFeedbackControl, let s = snapshot else { return }
    link.dimsLink =
      s.row(id, .href) as ExactSceneHref? != nil
      && s.row(id, .pressfeedback) as ExactScenePressFeedback? == nil
  }
}

extension Snapshot {
  func hrefValue(_ id: UInt32) -> String {
    stringBytes { exact_snapshot_side_text(raw, SceneTable.href.rawValue, UInt64(id), $0) }
  }
}
