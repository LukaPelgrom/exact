import CoreGraphics
import Foundation
import QuartzCore

// Drive the actual placement hooks with a scroll view and the main queue under test control.
@MainActor enum DispatchQueue {
  static let main = Queue()
  final class Queue {
    var work = [() -> Void]()
    func async(_ block: @escaping () -> Void) { work.append(block) }
    func drain() {
      while !work.isEmpty { work.removeFirst()() }
    }
  }
}

class UIView {
  let layer = CALayer()
  let tag: Int
  init(_ tag: Int) { self.tag = tag }
}
final class UIScrollView: UIView {
  var subviews: [UIView] = []
  var isDragging = false, isTracking = false, isDecelerating = false
  var contentOffset = CGPoint.zero
  var contentSize = CGSize(width: 200, height: 600) {
    didSet { if !isDragging { clamp() } }
  }
  func clamp() {
    let end = contentSize.height - bounds.height + adjustedContentInset.bottom
    contentOffset.y = min(contentOffset.y, max(-adjustedContentInset.top, end))
  }
  let bounds = CGRect(x: 0, y: 0, width: 200, height: 100)
  var adjustedContentInset = (top: CGFloat(0), bottom: CGFloat(0))
  var didScroll: (() -> Void)?
  func setContentOffset(_ point: CGPoint, animated: Bool) {
    contentOffset = point
    didScroll?()
  }
}
func mainAxis(_ scroll: UIScrollView) -> (offset: Double, maximum: Double) {
  let inset = scroll.adjustedContentInset
  return (
    Double(scroll.contentOffset.y + inset.top),
    Double(scroll.contentSize.height - scroll.bounds.height + inset.top + inset.bottom)
  )
}

struct ExactSceneTarget {
  let revision: UInt64
  let node: UInt32
  let generation: UInt32
}
struct ExactSceneScrollPlacement {
  let sequence: UInt32
  let kind: UInt32
  let input_epoch: UInt32
  let run: UInt32
  var total: Float = 25
}
struct Revision { let presented: [UInt32] = [7] }
enum Table { case scrollplacement }
final class Snapshot {
  struct Node { var generation: UInt32 = 1 }
  var header = (session: UInt64(1), generation: UInt32(1), revision: UInt64(1))
  var mounted: Node? = Node()
  var row: ExactSceneScrollPlacement?
  var size = CGSize(width: 200, height: 600)
  func node(_ id: UInt32) -> Node? { mounted }
  func row(_ id: UInt32, _ table: Table) -> ExactSceneScrollPlacement? { row }
}
@MainActor final class SessionView {
  let session = UnsafeMutableRawPointer(bitPattern: 1)
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [7: UIScrollView(7)]
  func sessionError() -> String { "unexpected refusal" }
  func refuse(_ message: String) { fatalError(message) }
  struct Report { var interactive = false }
  struct Reports {
    var pending = [UInt32: Report]()
    var applying = false
  }
  var reports = Reports()
  var holding = false
  var removeAtTake = false
  var recycleOnFlush = false
  func flushReports(finishedOnly: Bool) {
    if finishedOnly && reports.pending[7]?.interactive == true { return }
    guard reports.pending.removeValue(forKey: 7) != nil else { return }
    if recycleOnFlush {
      snapshot?.mounted = Snapshot.Node(generation: 2)
      return
    }
    removeAtTake = true
    take()
  }
  func take() {
    guard !holding else { return }
    if removeAtTake {
      removeAtTake = false
      snapshot?.row = nil
      noteListPlacementsHook(self, Revision())
      applyListPlacementsHook(self)
      return
    }
    finishListRestHook(self)
  }
}
var answers = [(sequence: UInt32, run: UInt32, offset: Double, cancelled: Bool)]()
@MainActor func exact_session_placed(
  _ session: UnsafeMutableRawPointer, _ identity: UInt64, _ generation: UInt32,
  _ target: UnsafePointer<ExactSceneTarget>, _ sequence: UInt32, _ epoch: UInt32, _ run: UInt32,
  _ applied: Double, _ offset: Double, _ cancelled: Bool
) -> Bool {
  answers.append((sequence, run, offset, cancelled))
  return true
}

@MainActor func exact_session_list_coast(
  _ session: UnsafeMutableRawPointer, _ id: UInt32, _ lo: inout Double, _ hi: inout Double
) -> Bool {
  (lo, hi) = (-.infinity, 888.9)
  return true
}

@MainActor func check(_ condition: Bool, _ reason: String) {
  if !condition {
    print(reason)
    exit(1)
  }
}

@MainActor func exercise() {
  let view = SessionView()
  let scroll = view.views[7] as! UIScrollView
  let snapshot = view.snapshot!
  func hasGesture() -> Bool { listGestureHook(view, 7, snapshot.mounted!.generation) }
  func place(_ sequence: UInt32, kind: UInt32 = 0, run: UInt32 = 1) {
    view.snapshot!.row = ExactSceneScrollPlacement(
      sequence: sequence, kind: kind, input_epoch: 0, run: run)
    noteListPlacementsHook(view, Revision())
    applyListPlacementsHook(view)
  }

  check(!hasGesture(), "idle prefetch lost its lead")
  scroll.isDragging = true
  beginListGestureHook(view, scroll)
  check(hasGesture(), "travel before the first request included prefetch lead")
  check(!listCoastHook(view, 7, 2, 890, 0), "recycled list used a previous gesture")
  check(!listCoastHook(view, 7, 1, 890, 1125), "a projection consumed the coast report")
  check(!listCoastHook(view, 7, 1, 880, 0), "reported inside the coast interval")
  check(listCoastHook(view, 7, 1, 890, 0), "missed the first slow sample outside the interval")
  check(!listCoastHook(view, 7, 1, 900, 0), "an unchanged revision triggered a second report")
  snapshot.header.revision += 1
  check(listCoastHook(view, 7, 1, 900, 0), "a new revision lost its coast report")
  place(1, kind: 1)
  check(scroll.contentOffset.y == 0, "a drag must defer the correction")
  scroll.isDragging = false
  resumeListPlacementsHook(view, scroll)
  check(hasGesture(), "the final drag sample included prefetch lead")
  snapshot.mounted = Snapshot.Node(generation: 2)
  check(!hasGesture(), "a replacement inherited the previous drag")
  place(1)
  check(scroll.contentOffset.y == 500, "a reused node inherited a stale gesture epoch")

  beginListGestureHook(view, scroll)
  let before = answers.count
  DispatchQueue.main.drain()
  check(answers.count == before, "a recycled view ended a new gesture")
  resumeListPlacementsHook(view, scroll)
  beginListGestureHook(view, scroll)
  let started = answers.count
  DispatchQueue.main.drain()
  check(answers.count == started, "a previous gesture ended the active one")
  resumeListPlacementsHook(view, scroll)
  DispatchQueue.main.drain()
  check(!hasGesture(), "a completed drag still held back prefetch")
  check(answers.count == started + 1, "the active gesture never ended")

  view.snapshot = Snapshot()
  scroll.contentOffset.y = 0
  scroll.isTracking = true
  place(1)
  check(scroll.contentOffset.y == 500, "a resting touch has no drag-end callback")
  scroll.isTracking = false
  scroll.contentOffset.y = 200
  var synchronous = 0
  scroll.didScroll = {
    synchronous += 1
    check(view.reports.applying, "the delegate could report an offset before its answer")
  }
  place(2, kind: 1)
  place(2, kind: 1)
  scroll.didScroll = nil
  check(synchronous == 1 && !view.reports.applying, "the write did not restore scroll reporting")
  check(scroll.contentOffset.y == 225, "a deferred offset crossed mounts or a sequence ran twice")

  beginListGestureHook(view, scroll)
  scroll.isDecelerating = true
  place(3, kind: 1, run: 2)
  check(scroll.contentOffset.y == 225, "deceleration must defer a correction")
  scroll.contentOffset.y = 50
  place(4, kind: 1, run: 3)
  scroll.isDecelerating = false
  resumeListPlacementsHook(view, scroll)
  DispatchQueue.main.drain()
  check(scroll.contentOffset.y == 75, "a fresh run inherited the previous anchor")

  // A revision awaiting acknowledgement can hide a cancellation in core.
  // The old acknowledgement can also schedule its take behind the rest callback.
  for held in [false, true] {
    view.snapshot = Snapshot()
    scroll.contentOffset.y = 40
    beginListGestureHook(view, scroll)
    place(1, kind: 1)
    view.holding = held
    if held { view.removeAtTake = true } else { view.reports.pending[7] = .init() }
    resumeListPlacementsHook(view, scroll)
    DispatchQueue.main.drain()
    if held {
      applyListPlacementsHook(view)
      view.holding = false
      view.take()
    }
    check(scroll.contentOffset.y == 40, "applied a correction retired while the finger was down")
    check(!view.removeAtTake, "the outstanding revision was never taken")
  }

  view.snapshot = Snapshot()
  beginListGestureHook(view, scroll)
  place(1, kind: 1)
  view.holding = true
  resumeListPlacementsHook(view, scroll)
  DispatchQueue.main.drain()
  beginListGestureHook(view, scroll)
  view.holding = false
  view.take()
  applyListPlacementsHook(view)
  check(scroll.contentOffset.y == 40, "the prior rest interrupted a new gesture")
  resumeListPlacementsHook(view, scroll)
  DispatchQueue.main.drain()
  check(scroll.contentOffset.y == 65, "a surviving correction never landed")

  view.snapshot = Snapshot()
  beginListGestureHook(view, scroll)
  view.reports.pending[7] = .init(interactive: true)
  view.recycleOnFlush = true
  let count = answers.count
  resumeListPlacementsHook(view, scroll)
  DispatchQueue.main.drain()
  check(view.reports.pending[7] == nil, "the last scroll sample did not reach the list")
  check(answers.count == count, "a recycled node answered for the previous mount")
  view.recycleOnFlush = false

  // The edit happened at 300. Delivery can lag by 75 points and a
  // reversal can travel 125 points from there without leaving the anchor.
  view.snapshot = Snapshot()
  scroll.contentOffset.y = 300
  beginListGestureHook(view, scroll)
  scroll.contentOffset.y = 375
  place(1, kind: 1)
  scroll.contentOffset.y = 250
  resumeListPlacementsHook(view, scroll)
  DispatchQueue.main.drain()
  check(scroll.contentOffset.y == 275, "a reversal inside the anchor window lost its correction")
  check(answers.last?.cancelled == false, "delivery became a second travel origin")

  // The controller can change its top inset before a drag settles. The list
  // reports distance from its adjusted origin throughout the gesture.
  func move(_ from: CGFloat, _ to: CGFloat, by distance: CGFloat, expected: CGFloat) {
    view.snapshot = Snapshot()
    scroll.adjustedContentInset.top = from
    scroll.contentOffset.y = 300 - from
    beginListGestureHook(view, scroll)
    place(1, kind: 1)
    scroll.adjustedContentInset.top = to
    scroll.contentOffset.y = 300 + distance - to
    place(2, kind: 1)
    check(mainAxis(scroll).offset == 300 + distance, "placement interrupted the drag")
    // Model the withdrawal exercised by the engine's adjusted-origin test.
    let withdrew = abs(distance) > 100
    view.removeAtTake = withdrew
    let before = answers.count
    resumeListPlacementsHook(view, scroll)
    DispatchQueue.main.drain()
    let rest = answers[before]
    check(rest.sequence == 0 && rest.offset == Double(300 + distance), "rest used the raw origin")
    check(mainAxis(scroll).offset == expected, "the top inset changed the anchor decision")
    check(answers.last?.sequence == (withdrew ? 0 : 2), "answered a withdrawn correction")
    check(answers.last?.offset == Double(expected), "the answer used the raw origin")
    check(answers.last?.cancelled == false, "delivery overrode the placement decision")
  }
  move(40, 0, by: 90, expected: 415)
  move(0, 40, by: 110, expected: 410)
  move(40, 0, by: 100, expected: 425)
  move(0, 40, by: -90, expected: 235)
  move(40, 0, by: -110, expected: 190)
  move(0, 40, by: -100, expected: 225)

  // A synchronous delegate can present another edit before the first write returns.
  view.snapshot = Snapshot()
  scroll.contentOffset.y = 200
  scroll.didScroll = {
    scroll.didScroll = nil
    place(2, kind: 1, run: 5)
  }
  let recorded = answers.count
  place(1, kind: 1, run: 4)
  let replies = answers.dropFirst(recorded).sorted { $0.sequence < $1.sequence }
  check(replies.map(\.sequence) == [1, 2], "the newer edit replaced an outstanding answer")
  check(replies.map(\.run) == [4, 5], "an answer named the wrong displacement run")
  check(scroll.contentOffset.y == 250, "a nested placement lost a correction")
}
exercise()

@MainActor func shrink(duringDrag: Bool, recycle: Bool = false) {
  let view = SessionView()
  let scroll = view.views[7] as! UIScrollView
  let snapshot = view.snapshot!
  let row = UIView(8)
  let indicator = UIView(0)
  view.views[8] = row
  scroll.subviews = [row, indicator]
  indicator.layer.position.y = 510
  scroll.contentOffset.y = 450
  if duringDrag {
    scroll.isDragging = true
    beginListGestureHook(view, scroll)
    // Measurements above and below the reader can offset each other.
    snapshot.row = ExactSceneScrollPlacement(
      sequence: 1, kind: 1, input_epoch: 1, run: 1, total: -10)
    noteListPlacementsHook(view, Revision())
    row.layer.position.y = 460
    scroll.contentSize = listSizeHook(view, scroll, 7, snapshot.size)
    stageListPlacementsHook(view)
    applyListPlacementsHook(view)
    check(row.layer.position.y == 470, "a measurement moved the row before the resize")
  } else {
    scroll.contentOffset.y += 30
  }

  // Remove 200 points above the reader and append 40 below.
  snapshot.size.height = 440
  snapshot.row = ExactSceneScrollPlacement(
    sequence: 2, kind: 1, input_epoch: 1, run: 1, total: -200)
  noteListPlacementsHook(view, Revision())
  row.layer.position.y = 270
  scroll.contentSize = listSizeHook(view, scroll, 7, snapshot.size)
  stageListPlacementsHook(view)
  check(row.layer.position.y == 470, "the frame before acknowledgement lost the reading row")
  applyListPlacementsHook(view)
  if duringDrag {
    check(scroll.contentOffset.y == 450, "the replacement interrupted a drag")
    check(
      CATransform3DIsIdentity(scroll.layer.sublayerTransform) && indicator.layer.position.y == 510,
      "the resize moved UIKit's scroll indicator")
    check(row.layer.position.y == 470, "the reading row left the screen during the drag")
    if recycle {
      snapshot.mounted = Snapshot.Node(generation: 2)
      snapshot.row = nil
      noteListPlacementsHook(view, Revision())
      check(row.layer.position.y == 270, "a new mount inherited displaced rows")
      return
    }
    noteListPlacementsHook(view, Revision())
    stageListPlacementsHook(view)
    applyListPlacementsHook(view)
    check(row.layer.position.y == 470, "a second revision moved the reading row twice")
    scroll.contentOffset.y += 30
    scroll.isDragging = false
    scroll.clamp()
    resumeListPlacementsHook(view, scroll)
    DispatchQueue.main.drain()
  }
  check(
    scroll.contentOffset.y == 280, "a shorter list lost its reader at \(scroll.contentOffset.y)")
  check(row.layer.position.y == 270, "the drag left rows displaced")
  check(scroll.contentSize == snapshot.size, "the old end remained reachable")
  check(answers.last?.offset == 280 && answers.last?.cancelled == false, "the anchor was cancelled")
}
shrink(duringDrag: true)
shrink(duringDrag: false)
shrink(duringDrag: true, recycle: true)
