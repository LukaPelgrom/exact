import AppKit

extension SessionView {
  /// Publish a placement request for `node`, as core's scene table carries it. Without an
  /// epoch it follows every gesture the host began.
  func publish(_ node: UInt32, kind: UInt32, total: Double = 0, epoch: UInt32 = .max) {
    guard let snapshot else { return }
    sequence += 1
    let row = ExactSceneScrollPlacement(
      node: node, sequence: sequence, input_epoch: epoch, kind: kind, run: kind == 1 ? run : 0,
      total: Float(total))
    snapshot.placements[node] = (snapshot.generation, row)
  }
}

// The session records each answer and gesture notice as the host sends it.
func appListPlaced(
  _ raw: UnsafeMutableRawPointer, _ identity: UInt64, _ generation: UInt32,
  _ target: UnsafePointer<ExactSceneTarget>, _ sequence: UInt32, _ epoch: UInt32, _ run: UInt32,
  _ applied: Double, _ offset: Double, _ cancelled: Bool
) -> Bool {
  let host = Unmanaged<SessionView>.fromOpaque(raw).takeUnretainedValue()
  if host.placedFull { return false }
  host.wire.append("placed \(sequence)")
  host.placed.append(
    MacPlaced(
      node: target.pointee.node, sequence: sequence, epoch: epoch, run: run, applied: applied,
      offset: offset, cancelled: cancelled))
  return true
}
struct MacPlaced: Equatable {
  let node, sequence, epoch, run: UInt32
  let applied, offset: Double
  let cancelled: Bool
}

// Two 40-point rows arrive during a drag in a 200-point viewport.
MainActor.assumeIsolated {
  let cases: [(CGFloat, CGFloat, Double)] = [
    (100, 0, 80), (100, 1, 81), (0, 0, 0), (200, 0, 80), (201, 0, 0),
  ]
  for (atEdit, release, expected) in cases {
    let host = SessionView()
    let list = SceneScrollView(nodeId: 8, frame: NSMakeRect(0, 0, 320, 200))
    list.host = host
    host.views[8] = list
    host.rowCount = 200
    list.updateExtent(CGSize(width: 320, height: 8000))
    list.contentView.scrollToPosition(CGPoint(x: 0, y: 100))
    host.flushMacScrollReports()
    NotificationCenter.default.post(
      name: NSScrollView.willStartLiveScrollNotification, object: list)
    list.contentView.scrollToPosition(CGPoint(x: 0, y: atEdit))
    host.anchorShift = 80
    host.rowCount += 2
    list.updateExtent(CGSize(width: 320, height: 8080))
    host.flushMacScrollReports()
    precondition(list.mainAxis().offset == atEdit)
    precondition(host.placed.allSatisfy { $0.sequence == 0 })
    list.contentView.scrollToPosition(CGPoint(x: 0, y: release))
    if atEdit > 200 {
      // Core withdraws the request on the report that leaves the edit window.
      host.onTake = {
        guard host.changes.last == release else { return }
        host.onTake = nil
        host.snapshot?.placements[8] = nil
        host.snapshot?.header.revision += 1
      }
    }
    NotificationCenter.default.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
    host.flushMacScrollReports()
    let rest = list.mainAxis().offset
    precondition(
      rest == expected,
      "edit at \(atEdit), release at \(release), rested at \(rest), expected \(expected)")
    let answers = host.placed.filter { $0.sequence != 0 }
    if atEdit > 200 {
      precondition(host.onTake == nil && answers.isEmpty)
    } else {
      precondition(answers.count == 1 && answers[0].sequence == host.sequence)
      precondition(answers[0].offset == expected && !answers[0].cancelled)
    }
  }
}

// The scene's placement requests are the only writer of a list's keyed displacement
// and of the end a list opens at or follows (LLP 1172.002.001). Each request is
// applied at most once per sequence of a node generation and answered with the
// offset a report of that position carries.
MainActor.assumeIsolated {
  let host = SessionView()
  let list = SceneScrollView(nodeId: 8, frame: NSMakeRect(0, 0, 320, 200))
  list.host = host
  host.views[8] = list
  host.endSlack = 1
  let center = NotificationCenter.default
  var epoch: UInt32 = 0
  func update(_ rows: Int) {
    host.rowCount = rows
    list.updateExtent(CGSize(width: 320, height: CGFloat(rows * 20)))
  }
  func move(_ offset: CGFloat) { list.contentView.scrollToPosition(CGPoint(x: 0, y: offset)) }
  func offset() -> Double { list.mainAxis().offset }
  func answers() -> [MacPlaced] {
    host.flushMacScrollReports()
    defer { host.placed.removeAll() }
    return host.placed
  }
  func answer(_ sequence: UInt32, run: UInt32 = 0, applied: Double = 0, cancelled: Bool = false)
    -> MacPlaced
  {
    MacPlaced(
      node: 8, sequence: sequence, epoch: epoch, run: run, applied: applied, offset: offset(),
      cancelled: cancelled)
  }
  // A movement outside a gesture is the reader's: it begins an epoch before its report.
  func moveAway(_ to: CGFloat) {
    move(to)
    epoch += 1
    let sent = answers()
    precondition(sent == [answer(0)], "a movement sent \(sent)")
  }

  // A chat opens at its end once core has measured it, including its first fill.
  update(0)
  update(14)
  precondition(offset() == 0, "a following list moved to its end without a request")
  host.publish(8, kind: 0)
  update(14)
  precondition(offset() == 80, "the measured end was not applied")
  precondition(answers() == [answer(host.sequence)], "the end was not answered once")
  // An idle reveal that changes whether appends follow must reach Core
  // even when the destination is inside the quiet interval.
  for y: CGFloat in [40, 80] {
    list.revealPosition(CGPoint(x: 0, y: y))
    epoch += 1
    precondition(answers() == [answer(0)] && host.changes.last == y, "lost reveal at \(y)")
  }
  moveAway(40)
  update(14)
  precondition(offset() == 40, "an answered end was applied again")
  precondition(answers().isEmpty)
  // Several movements before their report send one notice.
  move(30)
  move(20)
  epoch += 1
  precondition(answers() == [answer(0)], "each movement sent its own notice")

  // An unrelated revision can land between a wheel step and its report.
  host.changes.removeAll()
  move(10)
  host.snapshot?.header.revision += 1
  epoch += 1
  precondition(answers() == [answer(0)])
  precondition(host.changes == [10], "a revision dropped the wheel report")
  moveAway(5)

  // At the end, a full worker can take the notice but refuse the report.
  host.full = true
  moveAway(80)
  host.full = false
  flushAppScrollReports(host)
  precondition(host.changes == [10, 5, 80], "the worker lost the wheel step at the end")
  moveAway(20)

  // Appends follow only on request: the host keeps no second end writer.
  moveAway(80)
  update(16)
  precondition(offset() == 80, "an append followed the end without a request")
  host.publish(8, kind: 0, epoch: epoch)
  update(16)
  precondition(offset() == 120, "an append lost the requested end")
  _ = answers()

  // AppKit can move the clip at mouse-up without a drag. Only movement
  // along a held scrollbar cancels the end requested during an append.
  let window = NSWindow(
    contentRect: list.frame, styleMask: [.titled], backing: .buffered, defer: false)
  for drag in [false, true] {
    let saved = list.verticalScroller
    if drag { list.verticalScroller = HeldScroller(frame: NSMakeRect(0, 0, 12, 200)) }
    knobEvent(.leftMouseDown, in: window)
    center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
    epoch += 1
    _ = answers()
    knobEvent(.leftMouseDragged, in: window)
    host.publish(8, kind: 0, epoch: epoch)
    update(drag ? 18 : 17)
    precondition(offset() == (drag ? 140 : 120))
    knobEvent(.leftMouseUp, in: window, at: CGPoint(x: 0, y: drag ? 10 : 0))
    move(80)
    center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
    precondition(offset() == (drag ? 80 : 140), "wrong appended end on release, drag=\(drag)")
    precondition(answers().contains(answer(host.sequence, cancelled: drag)))
    if drag { list.verticalScroller = saved }
  }

  // A run's totals of 20 then 35 move the reader 35 points, whichever snapshots arrive.
  update(20)
  moveAway(100)
  host.anchorShift = 20
  host.anchorShift = 35
  update(20)
  precondition(offset() == 135, "a skipped snapshot lost part of the run")
  precondition(answers() == [answer(host.sequence, run: 1, applied: 35)])
  host.anchorShift = 50
  update(20)
  precondition(offset() == 150, "the applied total was not subtracted")
  _ = answers()

  // A gesture begins an input epoch and defers a displacement to rest.
  center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  epoch += 1
  precondition(answers() == [answer(0)], "the gesture did not report its epoch")
  host.anchorShift = 70
  update(20)
  precondition(offset() == 150, "a displacement moved a live clip")
  precondition(answers().isEmpty, "a deferred request was answered during the gesture")
  move(140)
  center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(offset() == 160, "rest lost the deferred displacement")
  let rest = host.placed
  host.placed.removeAll()
  precondition(
    rest == [answer(0), answer(host.sequence, run: 1, applied: 70)],
    "rest must end the epoch before answering the deferred request")

  // An end published before the gesture began is cancelled, not deferred.
  center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  _ = answers()
  host.publish(8, kind: 0, epoch: epoch)
  epoch += 1
  update(20)
  precondition(offset() == 160, "a stale end moved a live clip")
  precondition(answers() == [answer(host.sequence, run: 1, applied: 70, cancelled: true)])
  // One published during the gesture waits for rest.
  host.publish(8, kind: 0, epoch: epoch)
  update(20)
  precondition(offset() == 160, "an end moved a live clip")
  center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(offset() == 200, "rest lost the requested end")
  _ = answers()

  // An aligned reveal supersedes a live end, including when its target is visible.
  var reveal = MacReveal()
  host.snapshot?.parents[11] = 8
  host.snapshot?.frames[11] = NSMakeRect(0, 220, 320, 40)
  for (align, expected) in [(UInt32(15), 160.0), (14, 60.0), (12, 200.0)] {
    moveAway(160)
    center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
    epoch += 1
    _ = answers()
    host.publish(8, kind: 0, epoch: epoch)
    update(20)
    reveal.apply(host, 11, align)
    precondition(offset() == expected)
    let reply = answer(host.sequence, run: 1, applied: 70, cancelled: expected != 200)
    precondition(answers() == [reply], "only a reveal away from the end cancels it")
    center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
    precondition(offset() == expected, "rest reclaimed a superseded end")
    _ = answers()
    if expected != 200 { moveAway(200) }
  }

  // The final position lets core withdraw a displacement before delivery at rest.
  update(40)
  moveAway(20)
  center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  host.anchorShift = 90
  update(40)
  move(300)
  _ = answers()
  host.onTake = {
    guard host.changes.last == 300 else { return }
    host.onTake = nil
    host.snapshot?.placements[8] = nil
    host.snapshot?.header.revision += 1
    update(40)
  }
  center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(offset() == 300, "a departed reader received the displacement")
  precondition(host.onTake == nil && host.placed.allSatisfy { $0.sequence == 0 })
  host.placed.removeAll()

  // A full worker queue keeps a gesture's notices. The list's reports wait behind
  // them, so its rest report cannot reach core before the epoch it belongs to.
  host.placedFull = true
  host.changes.removeAll()
  center.post(name: NSScrollView.willStartLiveScrollNotification, object: list)
  move(200)
  move(300)
  center.post(name: NSScrollView.didEndLiveScrollNotification, object: list)
  precondition(
    host.placed.isEmpty && host.changes.isEmpty,
    "a report overtook its epoch notice: \(host.changes)")
  host.placedFull = false
  host.wire.removeAll()
  // The worker's wake after a drain sends both in the order they happened.
  flushAppScrollReports(host)
  precondition(
    host.wire == ["placed 0", "placed 0", "report 8"], "a drain sent \(host.wire)")
  precondition(host.changes == [300], "the deferred report carried \(host.changes)")
  host.placed.removeAll()

  // A replacement starts a new generation: an earlier run is not replayed.
  host.snapshot?.generation += 1
  update(40)
  precondition(offset() == 300, "a replacement inherited the old run")
  host.anchorShift = 110
  update(40)
  precondition(offset() == 320, "a new generation lost its first displacement")
  _ = answers()

  // Recycling the view retires answers it still owed.
  host.anchorShift = 120
  update(40)
  list.resetForRecycle(oldId: 8, newId: 9, host: host)
  host.views.removeValue(forKey: 8)
  host.views[9] = list
  precondition(answers().isEmpty, "a recycled view answered for its old node")
}

// Let the worker finish the reader's last report before applying the
// displacement in an older snapshot, even when the worker returns no scene.
@MainActor func macEditsSettled(_ host: SessionView, includingModules: Bool = true) -> Bool {
  host.settleChecks += 1
  return !host.workerBusy
}

MainActor.assumeIsolated {
  enum Outcome: CaseIterable {
    case returned, finalStep, lateStep, retained, refused, nextDrag, recycled
    case slowWorker, unreadRetired, unreadRetained, reversal, reversalNearStart
  }
  for outcome in Outcome.allCases {
    let host = SessionView()
    let list = SceneScrollView(nodeId: 8, frame: NSMakeRect(0, 0, 320, 200))
    list.host = host
    host.views[8] = list
    host.rowCount = 400
    let size = CGSize(width: 320, height: 8000)
    func move(_ offset: CGFloat) { list.contentView.scrollToPosition(CGPoint(x: 0, y: offset)) }
    func offset() -> Double { list.mainAxis().offset }
    func retire() {
      host.snapshot?.placements[8] = nil
      host.snapshot?.header.revision += 1
      list.updateExtent(size)
    }
    list.updateExtent(size)
    move(outcome == .reversalNearStart ? 200 : 1800)
    host.flushMacScrollReports()
    list.beginScrollGesture()
    if outcome == .finalStep || outcome == .reversal { move(1950) }
    host.flushMacScrollReports()
    // The request can arrive between the first drag sample and its report.
    if outcome == .reversalNearStart { move(350) }
    func deliver() {
      host.anchorShift = 3040
      list.updateExtent(size)
    }
    if outcome == .unreadRetired || outcome == .unreadRetained {
      host.onTake = {
        host.onTake = nil
        deliver()
      }
    } else {
      deliver()
    }
    switch outcome {
    case .returned:
      move(2001)
      host.enqueueMacScroll(list, allowQuiet: false, interactive: true)
      host.flushMacScrollReports()
      move(1800)
    case .reversal:
      move(1700)
    case .reversalNearStart:
      move(100)
    case .finalStep:
      // Core started the correction at 1800, before the host received it.
      move(2050)
      host.onTake = { if host.changes.last == 2050 { retire() } }
    default:
      move(1840)
    }
    host.full = outcome == .refused
    host.workerBusy = outcome != .finalStep
    let reader = offset()
    host.placed.removeAll()
    list.finishScrollSettle()
    host.onTake = nil
    precondition(offset() == reader, "\(outcome) applied a stale displacement at \(offset())")
    if outcome == .finalStep {
      precondition(!list.isLiveScrolling && host.changes.last == reader)
      continue
    }
    precondition(list.isLiveScrolling)
    if host.full {
      host.full = false
      flushAppScrollReports(host)
    }
    precondition(host.changes.last == reader && host.reportModes.last == true)
    switch outcome {
    case .returned, .unreadRetired: retire()
    case .lateStep:
      move(2050)
      host.onTake = { if host.changes.last == 2050 { retire() } }
    case .slowWorker:
      let timeout = Date().addingTimeInterval(2)
      while host.settleChecks < 3 && Date() < timeout {
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.025))
      }
      precondition(host.settleChecks >= 3, "settlement stopped while the worker was busy")
      precondition(list.isLiveScrolling && offset() == reader)
    case .nextDrag: list.beginScrollGesture()
    case .recycled:
      list.resetForRecycle(oldId: 8, newId: 9, host: host)
      host.views.removeValue(forKey: 8)
    default: break
    }
    host.workerBusy = false
    let deadline = Date().addingTimeInterval(2)
    repeat {
      _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
    } while list.isLiveScrolling && outcome != .nextDrag && Date() < deadline
    host.onTake = nil
    if outcome == .nextDrag {
      precondition(list.isLiveScrolling && offset() == reader)
    } else if outcome == .recycled {
      precondition(!list.isLiveScrolling && host.placed.allSatisfy { $0.sequence == 0 })
    } else {
      let cancelled = outcome == .returned || outcome == .lateStep || outcome == .unreadRetired
      let expected = outcome == .lateStep ? 2050 : (cancelled ? reader : reader + 3040)
      precondition(
        !list.isLiveScrolling && offset() == expected, "\(outcome) rested at \(offset())")
      host.flushMacScrollReports()
      let replies = host.placed.filter { $0.sequence != 0 }
      precondition(replies.count == (cancelled ? 0 : 1))
    }
  }
}

enum ScenePresentation: UInt32 { case inspector = 1 }
struct ExactSceneChrome { let scroll: UInt32 }
struct ExactContentOwnerId { let node, generation: UInt32 }
struct InspectorEntry {
  var node: UInt32 = 1, presentation = ScenePresentation.inspector.rawValue, modal_group: UInt32 = 0
  var visit: UInt64 = 1
}

// A taller pane temporarily takes 220 points of the inspector's travel.
// An end replaces the held position. A prepend shifts it by the same amount as the rows.
MainActor.assumeIsolated {
  enum Change: CaseIterable { case prepend, end, endOnResize, wheel, pending, key, prependOnResize }
  for width: CGFloat in [240, 320] {
    var offsets: [Double] = []
    for change in Change.allCases {
      let host = SessionView()
      host.snapshot?.entries = [InspectorEntry()]
      let list = SceneScrollView(nodeId: 8, frame: NSMakeRect(0, 0, width, 200))
      list.host = host
      host.views[8] = list
      host.rowCount = 30
      func resize(_ width: CGFloat, _ height: CGFloat) {
        let pane = CGSize(width: width, height: height)
        let bottom: CGFloat = change == .prependOnResize && height == 500 ? 10 : 0
        let document = CGSize(width: width, height: CGFloat(host.rowCount * 20) + bottom)
        list.updateExtent(document, paneSize: pane) { list.setFrameSize(pane) }
        // A named inspector list gets its final range with the navigation insets.
        list.setNavigationInsets(
          primary: true, creditLimit: NSEdgeInsets(),
          padding: NSEdgeInsets(top: 0, left: 0, bottom: bottom, right: 0),
          readsInset: change == .prependOnResize)
      }
      resize(width, 200)
      list.contentView.scrollToPosition(CGPoint(x: 0, y: 320))
      if change != .pending { host.flushMacScrollReports() }
      if change == .prependOnResize {
        host.rowCount += 1
        host.anchorShift = 20
      }
      resize(240, 500)
      let limit: Double = change == .prependOnResize ? 130 : 100
      precondition(list.mainAxis().offset == limit, "inspector did not clamp \(list.mainAxis())")
      switch change {
      case .end, .endOnResize:
        host.publish(8, kind: 0)
        resize(240, change == .end ? 500 : 420)
        if change == .endOnResize {
          precondition(list.mainAxis().offset == 180, "the end did not follow the new range")
        }
      case .prependOnResize: break
      case .prepend:
        host.rowCount += 1
        host.anchorShift = 20
      case .wheel, .pending, .key:
        // Leave the clamp and return without live-scroll notifications.
        for y: CGFloat in [60, 100] {
          let point = CGPoint(x: 0, y: y)
          if change == .key {
            list.revealPosition(point)
          } else {
            list.contentView.scrollToPosition(point)
          }
          if change != .pending { host.flushMacScrollReports() }
          precondition(list.mainAxis().offset == y)
        }
      }
      resize(width, 200)
      host.flushMacScrollReports()
      offsets.append(list.mainAxis().offset)
      if [.prepend, .prependOnResize, .end, .endOnResize].contains(change) {
        precondition(host.placed.last?.sequence == host.sequence)
      }
    }
    precondition(
      offsets == [340, 100, 180, 100, 100, 100, 340],
      "inspector offsets from width \(width): \(offsets)"
    )
  }
}

// A worker can publish between a relative scroll and the run loop's flush.
MainActor.assumeIsolated {
  let host = SessionView()
  let strip = SceneScrollView(nodeId: 5, frame: NSMakeRect(0, 0, 240, 60))
  strip.host = host
  host.views[5] = strip
  strip.updateExtent(CGSize(width: 720, height: 60))
  strip.revealPosition(CGPoint(x: 368, y: 0))
  host.flushMacScrollReports()
  host.changes.removeAll()
  strip.revealPosition(CGPoint(x: 480, y: 0))
  strip.revealPosition(CGPoint(x: 432, y: 0))
  host.snapshot?.header.revision += 1
  host.flushMacScrollReports()
  precondition(host.changes == [432], "a revision dropped the current strip position")

  strip.revealPosition(CGPoint(x: 400, y: 0))
  let jump = host.scrollReports.pending[5]
  strip.revealPosition(CGPoint(x: 380, y: 0))
  host.scrollReports.pending[5] = jump
  host.snapshot?.header.revision += 1
  host.flushMacScrollReports()
  precondition(host.changes == [432], "a superseded jump sent a scroll event")

  strip.revealPosition(CGPoint(x: 320, y: 0))
  host.scrollReports.pending[5]?.completed = true
  host.snapshot?.header.revision += 1
  host.full = true
  host.flushMacScrollReports()
  host.full = false
  precondition(flushAppScrollReports(host))
  precondition(
    host.changes == [432, 320] && host.ends.isEmpty, "retry must send only the position")
}
