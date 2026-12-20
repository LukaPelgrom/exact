import QuartzCore

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let host = sessionView, let window else { fatalError("missing gradient window") }
    window.layoutIfNeeded()
    window.displayIfNeeded()
    CATransaction.flush()
    func view(_ id: String) -> NSView {
      guard let node = host.testIds.first(where: { $0.value == id }),
        let item = host.views[node.key]
      else { fatalError("missing \(id)") }
      return item
    }
    for radius in [0, 10, 20] {
      let box = view("shade-\(radius)")
      box.displayIfNeeded()
      guard let layer = box.layer, let child = view("child-\(radius)").layer else {
        fatalError("missing host layers")
      }
      guard child.superlayer === layer, child.zPosition < 0 else {
        fatalError("missing negative child at radius \(radius)")
      }
      guard let background = layer.sublayers?.first(where: { $0 !== child }) else {
        fatalError("missing background at radius \(radius)")
      }
      let gradient = radius == 0 ? background : background.sublayers?.first
      guard gradient is CAGradientLayer, gradient?.frame == layer.bounds else {
        fatalError("missing fitted gradient at radius \(radius)")
      }
      if radius == 20 { precondition(background is CAShapeLayer && gradient?.mask != nil) }
      guard background.zPosition < child.zPosition else {
        fatalError("gradient covered a negative child at radius \(radius)")
      }
    }
  }
}
