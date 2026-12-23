struct ExactContentOwnerId {
  var node: UInt32
  var generation: UInt32
}

struct ExactSafeAreaInsets {
  var top, right, bottom, left: Float
}

struct ExactOwnerSample {
  var width, height: Float
  var safe_area: ExactSafeAreaInsets
  var cover: UInt32
}

final class Snapshot {
  var generation: UInt32 = 1
  func node(_ id: UInt32) -> ExactContentOwnerId? {
    ExactContentOwnerId(node: id, generation: generation)
  }
}

final class DeliverySheet: NSWindow {
  weak var presenter: NSWindow?
  override var sheetParent: NSWindow? { presenter }
}

final class SessionView: NSView {
  var routeOwners = AppRouteOwners()
  var viewport: SessionView { self }
  var cover = false
  var takes = 0
  var refreshed: [UInt32] = []
  func take() { takes += 1 }
  let retired = false
  let snapshot: Snapshot? = Snapshot()
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(self).toOpaque() }
  var full = false
  var result: Int32 = 1
  var received: [Float?] = []
  var samples: [ExactOwnerSample] = []
}

let macCoreOffMain = false
@MainActor func refreshNavigationInsets(_ host: SessionView, route: UInt32) {
  host.refreshed.append(route)
}

func exact_session_update_owner(
  _ session: UnsafeMutableRawPointer, _ id: ExactContentOwnerId,
  _ value: UnsafePointer<ExactOwnerSample>?
) -> Int32 {
  let host = Unmanaged<SessionView>.fromOpaque(session).takeUnretainedValue()
  precondition(host.snapshot?.generation == id.generation)
  guard !host.full else { return -2 }
  host.received.append(value?.pointee.width)
  if let value { host.samples.append(value.pointee) }
  return host.result
}

@MainActor func checkDelivery() {
  _ = NSApplication.shared
  let host = SessionView()
  func window() -> DeliverySheet {
    DeliverySheet(
      contentRect: NSMakeRect(0, 0, 400, 300), styleMask: .borderless, backing: .buffered,
      defer: false)
  }
  let document = window()
  document.contentView = host
  defer { document.contentView = nil }
  let outer = window()
  let sheet = window()
  outer.presenter = host.window
  sheet.presenter = outer
  let snapshot = host.snapshot!
  let pane = AppRoutePane(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
  sheet.contentView = pane
  var owner = snapshot.node(7)!
  host.routeOwners.mount(pane, for: owner)
  func update(_ width: CGFloat?) -> Int32? {
    if let width { sheet.setContentSize(CGSize(width: width, height: 300)) }
    return host.routeOwners.update(host, owner, content: width == nil ? nil : pane)
  }
  func refuse(_ width: CGFloat?) {
    host.full = true
    precondition(update(width) == -2)
  }
  func retry() {
    host.full = false
    host.routeOwners.retry(host)
  }
  precondition(host.reportRoute(owner, content: pane))
  precondition(host.takes == 1 && host.refreshed.isEmpty)
  host.full = true
  precondition(update(410) == -2 && update(420) == -2)
  retry()
  precondition(host.received == [400, 420])
  host.full = true
  precondition(update(440) == -2 && update(420) == nil)
  retry()
  precondition(host.received == [400, 420])
  host.full = true
  precondition(host.reportRoute(owner, content: nil))
  precondition(host.takes == 1 && host.refreshed.isEmpty)
  retry()
  precondition(update(420) == 1 && update(420) == nil)
  precondition(host.received == [400, 420, nil, 420])
  refuse(nil)
  snapshot.generation += 1
  host.routeOwners.retainMounted(snapshot)
  retry()
  precondition(update(nil) == nil && update(420) == nil)
  owner = snapshot.node(7)!
  host.routeOwners.mount(pane, for: owner)
  precondition(update(420) == 1)
  precondition(host.received == [400, 420, nil, 420, 420])
  // An idle answer can change scroll clearance without changing the scene.
  host.result = 0
  precondition(update(460) == 0 && update(460) == nil)
  precondition(host.reportRoute(owner, content: nil) && host.refreshed == [owner.node])
  precondition(!host.reportRoute(owner, content: nil) && host.takes == 1)
  precondition(host.received == [400, 420, nil, 420, 420, 460, nil])

  // AppKit can change the pane between a rejected report and the next layout callback.
  refuse(475)
  sheet.setContentSize(CGSize(width: 520, height: 320))
  pane.additionalSafeAreaInsets = NSEdgeInsets(top: 17, left: 0, bottom: 9, right: 44)
  pane.layoutSubtreeIfNeeded()
  precondition(pane.safeAreaInsets.right == 44, "missing AppKit inset")
  retry()
  let latest = host.samples.last!
  precondition(latest.width == 520 && latest.height == 320, "replayed old sheet size")
  precondition(
    latest.safe_area.top == 17 && latest.safe_area.right == 44
      && latest.safe_area.bottom == 9 && latest.safe_area.left == 0, "replayed old sheet insets")

  let count = host.received.count
  // A later callback for the same layout, and a resize back to the last
  // admitted size before retry, each cost zero owner writes.
  precondition(host.routeOwners.update(host, owner, content: pane) == nil)
  refuse(575)
  sheet.setContentSize(CGSize(width: 520, height: 320))
  retry()
  precondition(host.received.count == count)
  // Inset-only changes can switch sides while a resize is waiting.
  refuse(575)
  host.routeOwners.retry(host)
  pane.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 44, bottom: 9, right: 0)
  pane.layoutSubtreeIfNeeded()
  retry()
  let moved = host.samples.last!
  precondition(host.received.count == count + 1 && moved.width == 575)
  precondition(moved.safe_area.left == 44 && moved.safe_area.right == 0 && moved.safe_area.top == 0)
  // A covered page stays mounted but the next sample belongs to the pushed page.
  refuse(577)
  host.routeOwners.stopMeasuring(owner)
  retry()
  precondition(host.received.count == count + 1, "replayed a covered page")
  // The child can stay connected to its sheet while its ancestor detaches.
  refuse(578)
  outer.presenter = nil
  retry()
  precondition(host.received.count == count + 1, "measured a detached sheet")
  outer.presenter = host.window
  // A different pane can host the same live generation.
  refuse(580)
  let other = AppRoutePane(frame: pane.frame)
  let replacement = window()
  replacement.presenter = outer
  replacement.contentView = other
  precondition(pane.window === sheet && other.window === replacement)
  host.routeOwners.mount(other, for: owner)
  retry()
  precondition(host.received.count == count + 1, "replayed a replaced pane")
  precondition(host.routeOwners.update(host, owner, content: other) == 0)
  precondition(host.samples.last!.safe_area.left == 0)
  refuse(nil)
  host.routeOwners.mounts[owner.node] = nil
  outer.presenter = nil
  host.routeOwners.stopMeasuring(owner)
  retry()
  precondition(host.received.count == count + 3 && host.received.last! == nil)

  // A session refusal must leave the same measurement eligible for delivery.
  outer.presenter = host.window
  host.routeOwners.mount(other, for: owner)
  host.result = -1
  precondition(host.reportRoute(owner, content: other))
  precondition(host.received.count == count + 4)
  precondition(host.takes == 1 && host.refreshed == [owner.node])
  host.result = 1
  precondition(host.reportRoute(owner, content: other))
  precondition(host.takes == 2 && host.refreshed == [owner.node])

  // An inset change can refresh the clip without publishing a new scene.
  host.result = 0
  other.additionalSafeAreaInsets.top = 17
  precondition(host.routeOwners.topInsetChanged(owner.node))
  precondition(host.reportRoute(owner, content: other))
  precondition(!host.routeOwners.topInsetChanged(owner.node))
  precondition(!host.reportRoute(owner, content: other))
  precondition(host.samples.last!.safe_area.top == 17)
  precondition(host.takes == 2 && host.refreshed == [owner.node, owner.node])
  precondition(host.reportRoute(owner, content: nil))
  precondition(!host.reportRoute(owner, content: nil))
  precondition(host.takes == 2 && host.refreshed == [owner.node, owner.node, owner.node])

  // The split follows the document. A dialog follows its own window.
  let column = AppRoutePane(frame: host.bounds)
  column.splitOwner = owner
  host.addSubview(column)
  host.routeOwners.mount(column, for: owner)
  for cover in [true, false] {
    host.cover = cover
    precondition(host.reportRoute(owner, content: column))
    precondition(host.samples.last?.cover == (cover ? 1 : 0))
    precondition(!host.reportRoute(owner, content: column))
  }
  host.cover = true
  other.dialog = true
  host.routeOwners.mount(other, for: owner)
  precondition(host.reportRoute(owner, content: other))
  precondition(host.samples.last?.cover == 0)

  // A detached dialog can reopen before the worker accepts its withdrawal.
  let before = host.received.count
  host.routeOwners.mounts[owner.node] = nil
  refuse(nil)
  precondition(host.routeOwners.clearing)
  pane.dialog = true
  host.routeOwners.mount(pane, for: owner)
  precondition(!host.routeOwners.clearing, "reopening still blocks sheet presentation")
  pane.additionalSafeAreaInsets.top = pane.bounds.height
  pane.layoutSubtreeIfNeeded()
  precondition(!host.reportRoute(owner, content: pane))
  retry()
  precondition(host.received.count == before, "a late withdrawal cleared a reopened pane")
  pane.additionalSafeAreaInsets.top = 23
  pane.layoutSubtreeIfNeeded()
  precondition(host.reportRoute(owner, content: pane))
  precondition(!host.reportRoute(owner, content: pane))
  precondition(host.received.count == before + 1 && host.samples.last?.safe_area.top == 23)

  // A nonempty guide can lie entirely outside the pane during a resize.
  for view in [column, other] {
    host.routeOwners.mount(view, for: owner)
    let size = view.bounds.size
    let last = host.samples.count
    host.full = true
    view.additionalSafeAreaInsets.top = 29
    precondition(host.routeOwners.update(host, owner, content: view) == -2)
    for edges in [
      NSEdgeInsets(top: size.height, left: 0, bottom: -20, right: 0),
      NSEdgeInsets(top: 0, left: -20, bottom: 0, right: size.width + 1),
    ] {
      view.additionalSafeAreaInsets = edges
      view.layoutSubtreeIfNeeded()
      precondition(
        !view.safeAreaRect.isEmpty && view.bounds.intersection(view.safeAreaRect).isEmpty)
      retry()
      precondition(host.samples.count == last, "retried an empty pane")
      precondition(!host.reportRoute(owner, content: view), "submitted an empty pane \(edges)")
    }
    precondition(host.samples.count == last)
    view.additionalSafeAreaInsets.right = size.width - 1
    view.layoutSubtreeIfNeeded()
    precondition(view.bounds.intersection(view.safeAreaRect).width == 1)
    precondition(host.reportRoute(owner, content: view))
    precondition(!host.reportRoute(owner, content: view))
    let sample = host.samples.last!
    precondition(sample.safe_area.left == -20 && sample.safe_area.right == Float(size.width - 1))
    precondition(host.samples.count == last + 1)
  }
}
MainActor.assumeIsolated { checkDelivery() }
