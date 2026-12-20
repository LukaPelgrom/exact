struct ExactSceneTarget {
  let revision: UInt64, node: UInt32, generation: UInt32
}
enum SceneNativeEvent: UInt32 { case refresh = 28 }
enum SceneTable { case paint, scrollplacement, chrome, refresh }
struct ExactSceneRefresh { let flags: UInt32 }

extension SessionView {
  var retired: Bool { false }
}

@MainActor func postAppNativeEvent(
  _ session: UnsafeMutableRawPointer, _ target: ExactSceneTarget, _ kind: UInt32, _ value: String,
  _ scene: Snapshot
) -> Bool {
  guard kind == SceneNativeEvent.refresh.rawValue else { return false }
  let host = Unmanaged<SessionView>.fromOpaque(session).takeUnretainedValue()
  precondition(scene === host.snapshot && target.revision == scene.header.revision)
  precondition(target.node == 55 && target.generation == scene.generation)
  precondition(kind == SceneNativeEvent.refresh.rawValue && value.isEmpty)
  host.changes.append(1)
  return true
}

@MainActor func checkRefresh(in root: NSView) {
  let host = SessionView()
  let snapshot = host.snapshot!
  let scroll = SceneScrollView(nodeId: 55, frame: NSRect(x: 0, y: 0, width: 200, height: 100))
  root.addSubview(scroll)
  defer { scroll.removeFromSuperview() }
  scroll.host = host
  host.views[55] = scroll
  scroll.updateExtent(CGSize(width: 200, height: 500))
  root.layoutSubtreeIfNeeded()
  func publish(_ flags: UInt32) {
    snapshot.refresh = ExactSceneRefresh(flags: flags)
    MacRefreshControl.sync(scroll, 55, snapshot)
  }
  func wheel(_ phase: CGScrollPhase, _ y: Int32 = 0, x: Int32 = 0) {
    let raw = CGEvent(
      scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2,
      wheel1: y, wheel2: x, wheel3: 0)!
    raw.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(phase.rawValue))
    scroll.scrollWheel(with: NSEvent(cgEvent: raw)!)
  }
  publish(2)
  wheel(.began, 4)
  wheel(.ended)
  wheel(.began, 100)
  wheel(.cancelled)
  wheel(.began, 100, x: 200)
  wheel(.ended)
  wheel(.began, 100)
  snapshot.generation += 1
  wheel(.ended)
  publish(3)
  wheel(.began, 100)
  wheel(.ended)
  precondition(host.changes.isEmpty)
  publish(2)
  wheel(.began)
  wheel(.changed, 40)
  wheel(.changed, 40)
  wheel(.ended)
  wheel(.ended)
  precondition(host.changes == [1])
  publish(0)
  precondition(scroll.pull == nil)
}
