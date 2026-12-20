import AppKit

final class WheelWindow {
  var isKeyWindow = true
}

final class WheelEventDouble {
  typealias Phase = NSEvent.Phase
  static let isSwipeTrackingFromScrollEventsEnabled = true
  let locationInWindow = NSPoint(x: 5, y: 6)
  var hasPreciseScrollingDeltas = true
  var scrollingDeltaX: CGFloat = 8
  var scrollingDeltaY: CGFloat = 0
  var phase: Phase = .began
  var momentumPhase: Phase = []
  weak var window: WheelWindow?
  func belongs(to receiver: WheelWindow) -> Bool { window === receiver }

  typealias Callback = (CGFloat, Phase, Bool, UnsafeMutablePointer<Bool>) -> Void
  var callback: Callback?
  func trackSwipeEvent(
    options: NSEvent.SwipeTrackingOptions, dampenAmountThresholdMin: CGFloat, max: CGFloat,
    usingHandler: @escaping Callback
  ) {
    precondition(options.contains(.lockDirection))
    callback = usingHandler
  }

  @discardableResult func track(_ amount: CGFloat, _ phase: Phase) -> Bool {
    var stop = false
    callback!(amount, phase, phase.isEmpty, &stop)
    return stop
  }
}

struct ExactSceneTarget {
  let revision: UInt64
  let node: UInt32
  let generation: UInt32
}

struct ExactScenePointerTarget {
  var wheel = 1
  var history = 3
  let historyVisit: UInt64 = 17
}

enum SceneNativeEvent: UInt32 { case wheel, historyswipe }
enum Table { case pointertarget }
enum SceneFlag { static let disabled = 1 }

@MainActor final class SceneBoxView: NSView {
  let nodeId: UInt32 = 1
  let pointerEventsNone = false
}

@MainActor final class SceneTextView: NSView {
  var wheelNode: UInt32? = 2
}

@MainActor final class Clip: NSView {
  var movable = false
}

@MainActor func macWheelScroll(_ view: NSView, _ dx: CGFloat, _ dy: CGFloat, _ choosing: Bool)
  -> (UInt32?, Bool)
{
  (nil, choosing && (view as? Clip)?.movable == true)
}

func macFieldNodeId(_ view: NSView) -> UInt32? { nil }
func macFormControlNodeId(_ view: NSView) -> UInt32? { nil }
func macMouseModifiers(_ event: WheelEventDouble) -> Int { 5 }

final class Snapshot {
  var target = ExactScenePointerTarget()
  var generation: UInt32 = 1
  let flags = 0
  let revision: UInt64 = 1
  var header: Snapshot { self }
  var nodeReads = 0
  func node(_ id: UInt32) -> Snapshot? {
    nodeReads += 1
    return self
  }
  func row(_ id: UInt32, _ table: Table) -> ExactScenePointerTarget? { target }
  func inert(_ id: UInt32) -> Bool { false }
}

@MainActor final class SessionView {
  let root = NSView()
  let outer = Clip()
  let inner = Clip()
  let box = SceneBoxView()
  let snapshot: Snapshot? = Snapshot()
  let label = SceneTextView()
  var views: [UInt32: NSView] { [1: box, 2: label] }
  var session: SessionView? { self }
  var retired = false
  var wheel: [String] = []
  var runs: [UInt64] = []
  var history: [String] = []
  init() {
    root.addSubview(box)
    box.addSubview(outer)
    outer.addSubview(inner)
  }
  func activePointerRoot(in window: WheelWindow) -> NSView? { root }
  func contentHit(at point: NSPoint) -> NSView? { label.superview == nil ? inner : label }
  func flushPendingFocusOut() {}
  func take() {}
}

@MainActor func postAppNativeEventWithRequest(
  _ host: SessionView, _ target: ExactSceneTarget, _ kind: UInt32, _ request: UInt64,
  _ value: String, _ snapshot: Snapshot
) -> Bool {
  if kind == SceneNativeEvent.wheel.rawValue {
    host.wheel.append(value)
    host.runs.append(request)
  } else {
    precondition(request == 17)
    host.history.append(value)
  }
  return true
}

@MainActor func exercise() {
  let first = MacWheelInput()
  let second = MacWheelInput()
  let a = SessionView()
  let b = SessionView()
  let window = WheelWindow()
  let event = WheelEventDouble()
  event.window = window
  func route(_ phase: NSEvent.Phase, _ momentum: NSEvent.Phase = []) -> Bool {
    event.phase = phase
    event.momentumPhase = momentum
    return first.route(a, event, window)
  }
  a.snapshot!.target = ExactScenePointerTarget(wheel: 0, history: 0)
  precondition(!route([]) && a.snapshot!.nodeReads == 0)
  a.snapshot!.target = ExactScenePointerTarget()
  a.inner.movable = true
  precondition(!route(.began))
  a.inner.movable = false
  precondition(!route(.changed) && !route(.ended))
  precondition(!route([], .began) && !route([], .changed) && !route([], .ended))
  precondition(a.wheel.isEmpty && event.callback == nil)
  a.outer.movable = true
  precondition(!route(.began))
  a.outer.movable = false
  precondition(!route(.changed))
  event.scrollingDeltaY = 7
  precondition(!route(.began))
  event.scrollingDeltaY = 0
  precondition(!route(.changed))
  window.isKeyWindow = false
  precondition(!route(.began))
  window.isKeyWindow = true
  a.snapshot!.target.wheel = 2
  precondition(route(.began) && route([]) && route(.ended) && route([], .changed))
  precondition(event.callback == nil)
  a.snapshot!.target.wheel = 1
  precondition(route(.began))
  event.track(0.1, .began)
  event.track(0.3, .changed)
  event.track(0.3, .changed)
  event.track(0.4, .ended)
  precondition(event.track(1, []))
  precondition(route(.began))
  event.track(0.1, .began)
  event.track(-0.2, .changed)
  event.track(0, .cancelled)
  event.scrollingDeltaX = -12
  precondition(second.route(b, event, window))
  event.track(-0.2, .began)
  first.cancel()
  event.track(-0.5, .ended)
  precondition(route(.began))
  event.track(-0.1, .began)
  first.cancel()
  precondition(event.track(-0.6, .ended))
  let stale = SessionView()
  precondition(!second.route(stale, event, WheelWindow()))
  event.phase = []
  precondition(!second.route(stale, event, window))
  stale.snapshot!.generation += 1
  precondition(a.history.isEmpty && b.history.isEmpty)
  let input = MacWheelInput()
  let ticks = SessionView()
  event.scrollingDeltaX = 0
  for phase: NSEvent.Phase in [
    .changed, .changed, .mayBegin, .changed, [], [], .changed, .stationary, .changed,
  ] {
    event.phase = phase
    precondition(!input.route(ticks, event, window))
  }
  let plain = SessionView()
  plain.root.addSubview(plain.label)
  plain.snapshot!.target.wheel = 2
  event.phase = []
  precondition(input.route(plain, event, window), "plain text must veto its wheel")
  let mouse = SessionView()
  event.hasPreciseScrollingDeltas = false
  event.phase = []
  for tick in 1...256 {
    event.scrollingDeltaY = CGFloat(tick)
    precondition(!input.route(mouse, event, window))
  }
  precondition(mouse.wheel.isEmpty)
  event.phase = .mayBegin
  precondition(!input.route(mouse, event, window))
  event.phase = []
  precondition(!input.route(mouse, event, window))
  DispatchQueue.main.async {
    precondition(
      a.wheel.prefix(6).map { $0.split(separator: ",").suffix(2).joined(separator: ",") }
        == ["began,0", "changed,0", "ended,0", "began,1", "changed,1", "ended,1"])
    precondition(
      a.history.map { $0.split(separator: ",").suffix(3).joined(separator: ",") }
        == [
          "0.1,began,back", "0.3,changed,back", "0.4,ended,back", "0.1,began,back",
          "0.0,changed,back", "0.0,cancelled,back", "0.1,began,forward", "0.0,cancelled,forward",
        ])
    precondition(b.history.count == 2 && b.history.last!.hasSuffix("0.5,ended,forward"))
    precondition(stale.wheel.isEmpty)
    precondition(plain.wheel.count == 1)
    precondition(ticks.runs.count == 8)
    precondition(ticks.runs[0] == ticks.runs[1])
    precondition(Set(ticks.runs.dropFirst()).count == 7)
    precondition(mouse.runs.count == 257 && Set(mouse.runs.prefix(256)).count == 1)
    precondition(mouse.runs.last != mouse.runs.first)
    for (index, value) in mouse.wheel.prefix(256).enumerated() {
      precondition(value.hasSuffix(",-\(index + 1).0,1,5,none,0"))
    }
    exit(0)
  }
}

MainActor.assumeIsolated { exercise() }
RunLoop.main.run(until: Date(timeIntervalSinceNow: 5))
fatalError("queued wheel events did not drain")
