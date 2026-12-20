import UIKit

final class SessionView: UIView {
  func project(_ controller: UIViewController) { projectNativeNavigationItem(self, controller) }
}
@inline(__always) private func projectNativeNavigationItem<T: UIView>(_: T, _: UIViewController) {}

class Observer: ExactModule, ExactNavigationItemObserver {
  var calls = 0
  var closed = false
  var onUpdate: (() -> Void)?
  override func destroy() { closed = true }
  func updateNavigationItem(for controller: UIViewController) {
    precondition(!closed)
    calls += 1
    controller.navigationItem.prompt = "seen"
    onUpdate?()
  }
}
final class Second: Observer {}

@main @MainActor struct Run {
  static func main() {
    let a = SessionView()
    let b = SessionView()
    let first = UIViewController()
    let second = UIViewController()
    a.project(first)
    precondition(AppModuleHost.attached(to: a) == nil)
    let host = AppModuleHost.owned(by: a)
    _ = host.module(ExactModule.self)
    let other = AppModuleHost.owned(by: b).module(Observer.self) as! Observer
    a.project(first)
    precondition(first.navigationItem.prompt == nil && other.calls == 0)
    let observer = host.module(Observer.self) as! Observer
    a.project(first)
    precondition(first.navigationItem.prompt == "seen" && observer.calls == 1 && other.calls == 0)
    let next = host.module(Second.self) as! Second
    observer.onUpdate = { AppModuleHost.detach(from: a) }
    next.onUpdate = observer.onUpdate
    a.project(first)
    precondition(observer.calls + next.calls == 2 && observer.closed && next.closed)
    a.project(first)
    precondition(AppModuleHost.attached(to: a) == nil)
    b.project(second)
    precondition(second.navigationItem.prompt == "seen" && other.calls == 1 && !other.closed)
    AppModuleHost.detach(from: b)
    precondition(other.closed)
  }
}
