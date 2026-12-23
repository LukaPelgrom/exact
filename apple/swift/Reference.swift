import UIKit

typealias WindowScreen = LaunchScreen

final class SessionView: UIView {
  let identity: UInt64
  let label = UILabel()
  private var laidOut: CGFloat = 0
  // The scene and screen construct and call every app's session alike; a hand-built screen
  // has one window, no shared app and nothing to restore.
  init(
    frame: CGRect, identity: UInt64, openAtCreation: Bool = true,
    exactApp: UnsafeMutableRawPointer? = nil, isPrimary: Bool = true, rooted: Bool = false
  ) {
    self.identity = identity
    super.init(frame: frame)
    backgroundColor = .systemBackground
    label.font = .preferredFont(forTextStyle: .body)
    label.adjustsFontForContentSizeCategory = true
    label.textColor = .label
    label.numberOfLines = 0
    label.text = "Hello world"
    layOut()
    addSubview(label)
  }
  required init?(coder: NSCoder) { fatalError("create a reference view with a viewport") }
  func open(_ location: String, launching: Bool = false) {}
  func exportWindowRestorationActivity() -> NSUserActivity? { nil }
  func restoreWindowActivity(_ activity: NSUserActivity) -> Bool { false }
  func syncWindowAuthFence() {}
  func isWindowAtURL(_ location: String) -> Bool { false }
  func dispose() { label.removeFromSuperview() }
  // A hand-built screen lays its label out again when its size or text size changes.
  func resize(_ frame: CGRect) -> Bool {
    guard frame != self.frame || label.font.pointSize != laidOut else { return false }
    self.frame = frame
    layOut()
    return true
  }
  private func layOut() {
    laidOut = label.font.pointSize
    let size = label.sizeThatFits(bounds.size)
    label.frame = CGRect(x: 0, y: 0, width: bounds.width, height: size.height)
  }
  #if OBSERVATION
    func observation() -> [String: Any] {
      [
        "session": identity, "revision": 1, "viewport": rect(frame),
        "nodes": [
          [
            "class": "UILabel", "frame": rect(label.frame), "text": label.text ?? "",
            "fontSize": label.font.pointSize,
          ]
        ],
      ]
    }
  #endif
}
