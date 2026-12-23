import UIKit

@MainActor
final class LayoutPan: PanSelection {
  enum Sample {
    case move(CGPoint)
    case release(CGPoint)
    case cancel
  }

  private var deliver: ((Sample) -> Void)?
  private var previous: CGPoint?
  private var contact: CGPoint?
  private weak var touchedView: UIView?

  init(deliver: @escaping (Sample) -> Void) {
    self.deliver = deliver
    super.init(target: nil, action: nil)
    #if !os(tvOS)
      maximumNumberOfTouches = 1
    #endif
    addTarget(self, action: #selector(changed))
  }

  func touchDown(_ point: CGPoint, on view: UIView?) {
    guard contact == nil else { return }
    contact = point
    touchedView = view
    captureSelection(at: view)
  }

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
    if deliver != nil, let first = touches.first {
      touchDown(first.location(in: nil), on: first.view)
    }
    super.touchesBegan(touches, with: event)
  }

  override func reset() {
    super.reset()
    clearContact()
  }

  private func clearContact() {
    captureSelection(at: nil)
    touchedView = nil
    contact = nil
    previous = nil
  }

  override func retire() {
    deliver = nil
    clearContact()
  }

  @objc func changed() {
    // Translation omits the distance travelled before UIKit recognized the pan.
    let point = contact == nil ? translation(in: nil) : location(in: nil)
    track(state, translation: point, velocity: velocity(in: nil))
  }

  // Window points stay stable when the handler moves the view under the finger.
  func track(_ phase: UIGestureRecognizer.State, translation point: CGPoint, velocity: CGPoint) {
    if phase == .began { previous = contact ?? .zero }
    guard let last = previous else { return }
    let cancelled = phase == .cancelled || phase == .failed || selecting
    let finished = cancelled || phase == .ended
    previous = finished ? nil : point
    if !cancelled && point != last {
      deliver?(.move(CGPoint(x: point.x - last.x, y: point.y - last.y)))
    }
    if cancelled && policy & 16 != 0 {
      deliver?(.cancel)
    } else if finished && policy & 8 != 0 {
      deliver?(.release(cancelled ? .zero : velocity))
    }
  }

  func travel(to point: CGPoint) -> CGPoint? {
    guard policy & 2 != 0, let contact else { return nil }
    return CGPoint(x: point.x - contact.x, y: point.y - contact.y)
  }

  override func accepts(_ direction: CGPoint) -> Bool {
    if selecting { return false }
    if policy & 3 == 0 { return layoutPanCanBegin(direction, at: touchedView, within: view) }
    let delta = scrollDirection(direction)
    guard super.accepts(delta) else { return false }
    guard policy & 3 == 3, contact != nil else { return true }
    return layoutPanCanBegin(delta, at: touchedView, within: view, includingHandle: false)
  }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer, shouldRequireFailureOf other: UIGestureRecognizer
  ) -> Bool {
    if other is UIScreenEdgePanGestureRecognizer { return true }
    guard let child = other as? LayoutPan,
      let parent = view, let descendant = child.view
    else { return false }
    return descendant !== parent && descendant.isDescendant(of: parent)
  }

  override func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer,
    shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
  ) -> Bool {
    !canPrevent(other)
      && !(other is LayoutPan || other is UIScreenEdgePanGestureRecognizer)
  }
}
