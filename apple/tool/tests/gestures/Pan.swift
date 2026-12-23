private final class PanTouch: UITouch {
  var point = CGPoint(x: 83, y: 170)
  weak var target: UIView?
  override var view: UIView? { target }
  override func location(in view: UIView?) -> CGPoint { point }
}

private final class TestPan: LayoutPan {
  let touch = PanTouch()
  // Outside event delivery UIKit immediately returns to .possible.
  var refused = false
  override var state: UIGestureRecognizer.State {
    willSet { if newValue == .failed { refused = true } }
  }
  override func location(in view: UIView?) -> CGPoint { touch.point }
  override func velocity(in view: UIView?) -> CGPoint {
    policy & 3 == 2 ? CGPoint(x: 600, y: 1) : CGPoint(x: 1, y: 600)
  }
}

@main struct PanProbe {
  @MainActor static func checkSelection() {
    let card = UIView()
    let text = UITextView()
    text.isEditable = false
    text.isScrollEnabled = false
    text.text = "Select a word"
    card.addSubview(text)
    let hit = UIView()
    text.addSubview(hit)
    var events: [String] = []
    let pan = TestPan { sample in
      switch sample {
      case .move: events.append("move")
      case .release: events.append("release")
      case .cancel: events.append("cancel")
      }
    }
    card.addGestureRecognizer(pan)
    let drag = CGPoint(x: 90, y: 0)
    pan.touch.point = drag
    let word = NSRange(location: 9, length: 4)
    for axis: UInt32 in [0, 3] {
      pan.policy = axis | 4 | 8 | 16
      pan.touchDown(.zero, on: hit)
      text.selectedRange = word
      precondition(!pan.accepts(drag), "a long press claimed the drag before recognition")
      pan.reset()

      pan.touchDown(.zero, on: card)
      precondition(pan.accepts(drag), "selection must stay local to its text")
      pan.reset()

      text.isEditable = true
      text.selectedRange = word
      pan.touchDown(.zero, on: hit)
      precondition(pan.accepts(drag), "editing has its own gesture policy")
      pan.reset()

      text.isEditable = false
      text.selectedRange = NSRange()
      pan.touchDown(.zero, on: hit)
      precondition(pan.accepts(drag), "a fresh swipe must reach the card")
      pan.track(.began, translation: drag, velocity: .zero)
      text.selectedRange = word
      pan.track(.changed, translation: .zero, velocity: .zero)
      text.selectedRange = NSRange()
      pan.track(.ended, translation: drag, velocity: .zero)
      precondition(events == ["move", "cancel"], "selection must interrupt the pan once")
      events.removeAll()
      pan.reset()
    }
  }

  @MainActor static func checkScrollPolicy() {
    let event = UIEvent()
    for axis: UInt32 in [2, 3] {
      let handle = UIScrollView(frame: CGRect(x: 0, y: 0, width: 300, height: 300))
      handle.contentSize = CGSize(width: 600, height: 600)
      let strip = UIScrollView(frame: CGRect(x: 80, y: 160, width: 100, height: 100))
      let row = UIView(frame: strip.bounds)
      handle.addSubview(strip)
      strip.addSubview(row)
      strip.contentSize = strip.bounds.size
      let pan = TestPan { _ in }
      handle.addGestureRecognizer(pan)
      let finger = pan.touch
      finger.target = row
      pan.policy = axis | 4
      pan.touchesBegan([finger], with: event)
      let component = axis == 3 ? \CGPoint.y : \CGPoint.x
      let across = axis == 3 ? \CGPoint.x : \CGPoint.y
      finger.point[keyPath: across] -= 12
      finger.point[keyPath: component] += 2
      pan.touchesMoved([finger], with: event)
      precondition(!pan.refused)
      precondition(
        pan.gestureRecognizerShouldBegin(pan), "total travel outweighs a last sideways movement")
      if axis == 3 {
        strip.contentSize.width = 240
        precondition(
          !pan.gestureRecognizerShouldBegin(pan), "the strip keeps the drag outside its bounds")
        pan.policy = 1 | 4
        precondition(pan.gestureRecognizerShouldBegin(pan), "none blocks scrolling")
        pan.policy = axis | 4
        strip.isScrollEnabled = false
        precondition(pan.gestureRecognizerShouldBegin(pan))
      }
      pan.reset()

      pan.touchesBegan([finger], with: event)
      finger.point[keyPath: component] -= 3.75
      pan.touchesMoved([finger], with: event)
      precondition(!pan.refused, "allow small movements before choosing an axis")
      finger.point[keyPath: component] -= 0.25
      pan.touchesMoved([finger], with: event)
      precondition(pan.refused, "yield to scrolling at four points")
    }
  }

  @MainActor static func checkVerticalCard() {
    let card = UIView()
    let list = UIScrollView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    list.contentSize = CGSize(width: 100, height: 240)
    card.addSubview(list)
    var samples: [LayoutPan.Sample] = []
    let pan = TestPan { samples.append($0) }
    card.addGestureRecognizer(pan)
    pan.policy = 2 | 4 | 8
    func drag(from offset: CGFloat, by dy: CGFloat, bounces: Bool = true) {
      pan.reset()
      samples.removeAll()
      list.bounces = bounces
      list.contentOffset.y = offset
      let step = CGPoint(x: 0, y: dy)
      let velocity = CGPoint(x: 0, y: dy * 20)
      pan.touchDown(.zero, on: list)
      pan.touch.point = step
      precondition(pan.gestureRecognizerShouldBegin(pan), "pan-x keeps vertical drags over a list")
      pan.track(.began, translation: step, velocity: velocity)
      pan.track(.ended, translation: CGPoint(x: 0, y: 2 * dy), velocity: velocity)
      guard samples.count == 3, case .move(step) = samples[0], case .move(step) = samples[1],
        case .release(velocity) = samples[2]
      else { preconditionFailure("expected two vertical moves and one release") }
    }
    drag(from: 0, by: -12)
    drag(from: 20, by: 12)
    drag(from: 0, by: 12)
    drag(from: 140, by: -12, bounces: false)
  }

  @MainActor static func main() {
    checkVerticalCard()
    checkScrollPolicy()
    checkSelection()
    var moves: [CGPoint] = []
    var releases: [CGPoint] = []
    var cancellations = 0
    let gate = LayoutPan { sample in
      switch sample {
      case .move(let point): moves.append(point)
      case .release(let point): releases.append(point)
      case .cancel: cancellations += 1
      }
    }
    gate.policy = 3 | 4 | 8
    let scroll = UIScrollView()
    precondition(gate.canPrevent(scroll.panGestureRecognizer))
    precondition(gate.accepts(CGPoint(x: -20, y: 8)))
    precondition(!gate.accepts(CGPoint(x: 4, y: -9)))
    gate.policy = 2 | 4 | 8
    precondition(!gate.accepts(CGPoint(x: -20, y: 8)))
    precondition(gate.accepts(CGPoint(x: 4, y: -9)))
    func sample(_ state: UIGestureRecognizer.State, _ x: CGFloat, _ y: CGFloat) {
      gate.track(state, translation: CGPoint(x: x, y: y), velocity: CGPoint(x: -612, y: 2))
    }
    sample(.failed, 0, 0)
    precondition(releases.isEmpty)
    let handle = UIView()
    handle.addGestureRecognizer(gate)
    gate.touchDown(CGPoint(x: 84, y: 155), on: handle)
    sample(.began, 86, 170)
    sample(.changed, 88, 173)
    sample(.ended, 87, 177)
    gate.reset()
    precondition(moves == [CGPoint(x: 2, y: 15), CGPoint(x: 2, y: 3), CGPoint(x: -1, y: 4)])
    precondition(releases == [CGPoint(x: -612, y: 2)])
    sample(.began, 0, 0)
    sample(.changed, 0, -17)
    sample(.cancelled, 0, -100)
    sample(.ended, 0, -100)
    precondition(moves.count == 4 && moves.last == CGPoint(x: 0, y: -17))
    precondition(releases.count == 2 && releases.last == .zero)
    gate.reset()
    gate.touchDown(CGPoint(x: -4.25, y: 83), on: handle)
    sample(.began, 1.5, 80)
    sample(.failed, 1.5, 78)
    sample(.cancelled, 1.5, 77)
    precondition(moves.last == CGPoint(x: 5.75, y: -3))
    precondition(releases == [CGPoint(x: -612, y: 2), .zero, .zero])
    gate.reset()
    gate.policy = 4 | 8 | 16
    sample(.failed, 0, 0)
    precondition(cancellations == 0)
    sample(.began, 0, 0)
    sample(.cancelled, 0, 30)
    sample(.ended, 0, 30)
    precondition(cancellations == 1 && releases.count == 3 && moves.count == 5)
    gate.reset()
    let childHandle = UIView()
    handle.addSubview(childHandle)
    let child = LayoutPan { _ in }
    childHandle.addGestureRecognizer(child)
    precondition(gate.gestureRecognizer(gate, shouldRequireFailureOf: child))
    precondition(!child.gestureRecognizer(child, shouldRequireFailureOf: gate))
    precondition(!gate.gestureRecognizer(gate, shouldRecognizeSimultaneouslyWith: child))
    gate.policy = 4
    gate.reset()
    let outer = UIScrollView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    let inner = UIScrollView(frame: outer.bounds)
    let row = UIView(frame: inner.bounds)
    handle.addSubview(outer)
    outer.addSubview(inner)
    inner.addSubview(row)
    for list in [outer, inner] {
      list.contentSize = CGSize(width: 100, height: 240)
      list.contentInset.top = 12
      list.contentOffset.y = -12
    }
    let down = CGPoint(x: 1, y: 20)
    gate.touchDown(.zero, on: row)
    precondition(gate.accepts(down))
    precondition(!gate.accepts(CGPoint(x: 0, y: -20)), "the list owns an upward drag at its top")
    outer.contentOffset.y = 0
    precondition(!gate.accepts(down), "the outer list still has content above the row")
    outer.isScrollEnabled = false
    precondition(gate.accepts(down))
    inner.contentOffset.y = 3
    precondition(!gate.accepts(down), "the inner list owns a downward drag below its inset")
    let sideways = CGPoint(x: 30, y: 2)
    precondition(gate.accepts(sideways))
    inner.contentSize.width = 240
    precondition(!gate.accepts(sideways), "the horizontal scroller owns a sideways drag")
    row.removeFromSuperview()
    precondition(!gate.accepts(down))
    gate.reset()
    gate.touchDown(.zero, on: handle)
    sample(.began, 2, 0)
    sample(.ended, 2, 0)
    precondition(moves.count == 6 && releases.count == 3)
    sample(.began, 0, 0)
    gate.retire()
    sample(.ended, 4, 3)
    precondition(moves.count == 6 && releases.count == 3)
    print("incremental pan passed")
  }
}
