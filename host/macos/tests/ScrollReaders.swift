import AppKit

struct ExactContentOwnerId {
  var node: UInt32 = 0
  var generation: UInt32 = 1
}

struct ExactSafeAreaInsets {
  var top, right, bottom, left: Float
}

struct ExactSegmentRect {
  var x, y, width, height: Float
}

struct ExactScrollMeasurement {
  var adjusted = ExactSafeAreaInsets(top: 0, right: 0, bottom: 0, left: 0)
  var frame = ExactSegmentRect(x: 0, y: 0, width: 0, height: 0)
  var content = ExactSegmentRect(x: 0, y: 0, width: 0, height: 0)
}

final class SceneScrollView {
  var window: Bool? = true
  var reads = 0
  var top: CGFloat = 0
  var contentView: SceneScrollView { self }
  var contentInsets: NSEdgeInsets {
    reads += 1
    return NSEdgeInsets(top: top, left: 0, bottom: 0, right: 0)
  }
  var bounds: CGRect { fatalError("unrequested frame") }
  var document: NSView?
  var documentView: NSView? {
    guard let document else { fatalError("unrequested content") }
    return document
  }
}

let macCoreOffMain = true
@MainActor final class SessionView {
  let geometry = MacScrollGeometry()
  let retired = false
  var session: SessionView? { self }
  var snapshot: SessionView? { self }
  var header: SessionView { self }
  var revision: UInt64 = 1
  var generation: UInt32 = 1
  var views: [UInt32: AnyObject] = [:]
  var targets = Array(UInt32(1)...128)
  var visits = 0
  var fields: UInt8 = 1
  var content: ExactSegmentRect?
  var full = false
  var reports: [UInt32: Float] = [:]

  func node(_ id: UInt32) -> ExactContentOwnerId? {
    ExactContentOwnerId(node: id, generation: generation)
  }
  func take() { fatalError("worker") }
  func port(_ id: UInt32) -> SceneScrollView { views[id] as! SceneScrollView }

  func drain() {
    var done = false
    DispatchQueue.main.async { done = true }
    while !done { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.001)) }
  }
}

@MainActor func nextMacScrollGeometry(
  _ h: SessionView, _ cursor: inout Int, _ id: inout ExactContentOwnerId, _ fields: inout UInt8,
  _ prior: inout ExactScrollMeasurement
) -> Int32 {
  guard cursor < h.targets.count else { return 0 }
  id = h.node(h.targets[cursor])!
  fields = h.fields
  prior = ExactScrollMeasurement()
  cursor += 1
  h.visits += 1
  return 2
}

@MainActor func exact_session_update_scroll_geometry(
  _ h: SessionView, _ revision: UInt64, _ id: ExactContentOwnerId,
  _ value: UnsafePointer<ExactScrollMeasurement>?
) -> Int32 {
  precondition(revision == h.revision && id.generation == h.generation)
  if h.full { return -2 }
  h.content = value?.pointee.content
  h.reports[id.node] = value?.pointee.adjusted.top ?? -1
  return 1
}

@MainActor func checkScrollReaders() {
  let h = SessionView()
  for id in h.targets { h.views[id] = SceneScrollView() }
  h.geometry.schedule(h)
  h.drain()
  precondition(h.reports.isEmpty && h.visits == 128)
  for id in h.targets {
    precondition(h.port(id).reads == 1)
    h.port(id).reads = 0
  }
  h.visits = 0
  h.geometry.schedule(h, node: 3, fields: 4)
  h.drain()
  precondition(h.port(3).reads == 0, "an inset reader followed the document")
  h.port(3).top = 8
  h.geometry.schedule(h, node: 3)
  h.port(3).top = 8.5
  h.geometry.schedule(h, node: 3)
  h.port(127).top = 12
  h.geometry.schedule(h, node: 127)
  h.drain()
  precondition(h.reports == [3: 8.5, 127: 12])
  let reads = h.targets.reduce(0) { $0 + h.port($1).reads }
  precondition(reads == 2 && h.visits == 0, "read \(reads) clips and visited \(h.visits) targets")

  h.reports.removeAll()
  h.port(127).top = 15
  h.full = true
  h.geometry.schedule(h, node: 127)
  h.drain()
  h.full = false
  h.port(127).top = 16
  h.geometry.retry(h)
  h.drain()
  precondition(h.reports == [127: 16] && h.port(3).reads == 1 && h.visits == 0)

  h.reports.removeAll()
  h.geometry.schedule(h, node: 127)
  h.geometry.schedule(h, node: 129)
  h.drain()
  precondition(h.reports.isEmpty && h.visits == 0)

  h.geometry.schedule(h, node: 3)
  h.revision += 1
  h.generation += 1
  h.targets = [127]
  h.views[127] = SceneScrollView()
  h.port(127).top = 7
  h.geometry.schedule(h)
  h.drain()
  precondition(h.reports == [127: 7] && h.port(3).reads == 1 && h.visits == 1)
  h.port(127).window = nil
  h.geometry.schedule(h, node: 127)
  h.drain()
  precondition(h.reports == [127: -1])

  let document = NSView(frame: NSMakeRect(0, 0, 320, 480))
  h.port(127).window = true
  h.port(127).document = document
  for axis: UInt8 in [0, 32, 64, 96] {
    h.revision += 1
    h.fields = 4 | axis
    h.geometry.schedule(h)
    h.drain()
    let origin = document.frame.origin
    h.content = nil
    document.setFrameOrigin(NSPoint(x: origin.x + 0.5, y: origin.y - 2))
    h.geometry.schedule(h, node: 127, fields: 4)
    h.drain()
    precondition((h.content == nil) == (axis == 0), "size reader followed the document origin")
    document.setFrameSize(NSSize(width: 320, height: document.frame.height + 0.5))
    h.geometry.schedule(h, node: 127, fields: 4)
    h.drain()
    let frame = document.frame
    precondition(h.content?.height == Float(frame.height))
    precondition(h.content?.x == (axis & 32 == 0 ? 0 : Float(frame.minX)))
    precondition(h.content?.y == (axis & 64 == 0 ? 0 : Float(frame.minY)))
  }
}

MainActor.assumeIsolated { checkScrollReaders() }
