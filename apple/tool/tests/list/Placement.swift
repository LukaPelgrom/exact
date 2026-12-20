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
  let header = (session: UInt64(1), generation: UInt32(1), revision: UInt64(1))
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
  func take() {}
}
var answers = [(sequence: UInt32, offset: Double, cancelled: Bool)]()
@MainActor func exact_session_placed(
  _ session: UnsafeMutableRawPointer, _ identity: UInt64, _ generation: UInt32,
  _ target: UnsafePointer<ExactSceneTarget>, _ sequence: UInt32, _ epoch: UInt32, _ run: UInt32,
  _ applied: Double, _ offset: Double, _ cancelled: Bool
) -> Bool {
  answers.append((sequence, offset, cancelled))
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
  func place(_ sequence: UInt32, kind: UInt32 = 0, run: UInt32 = 1) {
    view.snapshot!.row = ExactSceneScrollPlacement(
      sequence: sequence, kind: kind, input_epoch: 0, run: run)
    noteListPlacementsHook(view, Revision())
    applyListPlacementsHook(view)
  }

  scroll.isDragging = true
  beginListGestureHook(view, scroll)
  place(1, kind: 1)
  check(scroll.contentOffset.y == 0, "a drag must defer the correction")
  scroll.isDragging = false
  resumeListPlacementsHook(view, scroll)
  snapshot.mounted = Snapshot.Node(generation: 2)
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
  check(answers.count == started + 1, "the active gesture never ended")

  view.snapshot = Snapshot()
  scroll.contentOffset.y = 0
  scroll.isTracking = true
  place(1)
  check(scroll.contentOffset.y == 500, "a resting touch has no drag-end callback")
  scroll.isTracking = false
  scroll.contentOffset.y = 200
  place(2, kind: 1)
  place(2, kind: 1)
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
    resumeListPlacementsHook(view, scroll)
    DispatchQueue.main.drain()
    check(mainAxis(scroll).offset == expected, "the top inset changed the anchor decision")
    check(answers.last?.sequence == 2, "the latest correction was not answered")
    check(answers.last?.offset == Double(expected), "the answer used the raw origin")
    check(answers.last?.cancelled == (abs(distance) > 100), "the wrong run was retired")
  }
  move(40, 0, by: 90, expected: 415)
  move(0, 40, by: 110, expected: 410)
  move(40, 0, by: 100, expected: 425)
  move(0, 40, by: -90, expected: 235)
  move(40, 0, by: -110, expected: 190)
  move(0, 40, by: -100, expected: 225)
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
