import XCTest

final class Observe: XCTestCase {
  func testListKeepsItsDrag() throws { try drive([]) }
  func testSeededListLosesItsDrag() throws {
    try drive(["--applier-seed", "coasting-pager-keeps-touch"])
  }

  private func drive(_ arguments: [String]) throws {
    let app = XCUIApplication(bundleIdentifier: "PRODUCT_IDENTIFIER")
    app.launchArguments = arguments
    app.launch()
    defer { app.terminate() }
    let up = CGVector(dx: 0, dy: -150)
    let cases = [
      ("paged", up, 360.0), ("snapped", up, 360), ("dismissing", up, 360), ("refreshing", up, 360),
      ("resized", up, 300), ("diagonal", CGVector(dx: -120, dy: -120), 720),
      ("sideways", CGVector(dx: -150, dy: -40), 720),
    ]
    func status(_ name: String) -> String {
      let named = NSPredicate(format: "label BEGINSWITH %@", "\(name):")
      return app.staticTexts.matching(named).firstMatch.label
    }
    for (name, drag, page) in cases {
      let pager = app.scrollViews[name].firstMatch
      XCTAssertTrue(pager.waitForExistence(timeout: 8), "\(name) is missing")
      try interrupt(pager.frame, with: drag)
      let settled = NSPredicate { _, _ in
        self.numbers(status(name)).suffix(3) == [page, page, 1]
      }
      let arrival = XCTNSPredicateExpectation(predicate: settled, object: nil)
      let outcome = XCTWaiter.wait(for: [arrival], timeout: 8)
      let label = status(name)
      let values = numbers(label)
      XCTAssertTrue(values[0] > 0 && values[0] < 360, "the pager was at rest: \(label)")
      XCTAssertEqual(
        values[1], name == "sideways" ? 0 : 1, "the wrong scroller took the drag: \(label)")
      XCTAssertEqual(outcome, .completed, "expected one end at \(page): \(label)")
    }
    // Every pager has been at rest since its own case, so a second end would show by now.
    for (name, _, _) in cases {
      XCTAssertEqual(numbers(status(name)).last, 1, "\(name) ended twice")
    }
  }

  private func numbers(_ label: String) -> [Double] {
    label.split { !"0123456789.-".contains($0) }.compactMap { Double($0) }
  }

  /// Flicks to the next page and starts `drag` while the pager coasts. One recorded event holds
  /// both touches because XCTest waits for the app to settle between separate gestures.
  private func interrupt(_ frame: CGRect, with drag: CGVector) throws {
    typealias Point = @convention(c) (AnyObject, Selector, CGPoint, Double) -> Unmanaged<AnyObject>
    typealias Move = @convention(c) (AnyObject, Selector, CGPoint, Double) -> Void
    typealias Lift = @convention(c) (AnyObject, Selector, Double) -> Void
    typealias Record = @convention(c) (AnyObject, Selector, NSString, Int) -> Unmanaged<AnyObject>
    typealias Send = @convention(c) (AnyObject, Selector, UnsafeMutableRawPointer?) -> Bool
    func method<T>(_ object: AnyObject, _ name: String, _: T.Type) throws -> (Selector, T) {
      let selector = NSSelectorFromString(name)
      return (selector, unsafeBitCast(try XCTUnwrap(object.method(for: selector)), to: T.self))
    }
    func allocate(_ name: String) throws -> AnyObject {
      let type = try XCTUnwrap(NSClassFromString(name)) as AnyObject
      return try XCTUnwrap(type.perform(NSSelectorFromString("alloc"))).takeUnretainedValue()
    }
    let blank = try allocate("XCSynthesizedEventRecord")
    let (named, record) = try method(blank, "initWithName:interfaceOrientation:", Record.self)
    let event = record(blank, named, "settling pager", 1).takeRetainedValue()
    let start = CGPoint(x: frame.minX + frame.width * 0.95, y: frame.midY)
    // XCTest fills in the points between a touch and its one move. The flick crosses most of the
    // page, so the pager is past the midpoint when the second touch stops it.
    for (travel, time) in [(CGVector(dx: -320, dy: 0), 0.0), (drag, 0.15)] {
      let raw = try allocate("XCPointerEventPath")
      let (touch, begin) = try method(raw, "initForTouchAtPoint:offset:", Point.self)
      let path = begin(raw, touch, start, time).takeRetainedValue()
      let (step, move) = try method(path, "moveToPoint:atOffset:", Move.self)
      move(path, step, CGPoint(x: start.x + travel.dx, y: start.y + travel.dy), time + 0.1)
      let (end, lift) = try method(path, "liftUpAtOffset:", Lift.self)
      lift(path, end, time + 0.1)
      _ = event.perform(NSSelectorFromString("addPointerEventPath:"), with: path)
    }
    let (send, synthesize) = try method(event, "synthesizeWithError:", Send.self)
    XCTAssertTrue(synthesize(event, send, nil), "XCTest refused the touches")
  }
}
