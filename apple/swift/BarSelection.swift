import UIKit

// UIKit can open the returning bar before the Back revision arrives. Resolve the menu
// immediately, but hold a selection until the same visit owns the scene again.
@MainActor
struct BarPop {
  private static let token = NSObject()
  private static let key = UnsafeRawPointer(Unmanaged.passUnretained(token).toOpaque())
  private weak var controller: UIViewController?
  private let from, to: UInt64

  init?(_ host: SessionView, _ controller: UIViewController) {
    guard let nav = controller.navigationController, let entries = host.popStack(nav)?.1,
      let top = entries.last, let previous = entries.dropLast().last,
      host.controllers[previous.visit] === controller
    else { return nil }
    (self.controller, from, to) = (controller, top.visit, previous.visit)
  }

  func select(_ host: SessionView, _ action: @escaping @MainActor (SessionView) -> Void) {
    guard let controller, let nav = controller.navigationController,
      nav.topViewController === controller, host.controllers[to] === controller,
      let entries = host.popStack(nav)?.1, let top = entries.last?.visit,
      top == to || (top == from && entries.dropLast().last?.visit == to)
    else { return }
    if top == to && host.acknowledgement == nil { return action(host) }
    let retry: @MainActor (SessionView) -> Void = { select($0, action) }
    objc_setAssociatedObject(host, Self.key, retry, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  static func settle(_ host: SessionView, _ accepted: Bool) {
    guard let retry = objc_getAssociatedObject(host, key) as? @MainActor (SessionView) -> Void
    else { return }
    objc_setAssociatedObject(host, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    if accepted { retry(host) }
  }
}
