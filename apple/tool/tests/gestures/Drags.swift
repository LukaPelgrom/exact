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
    let start = CGPoint(x: frame.minX + frame.width * 0.95, y: frame.midY)
    // Cross the page midpoint before the second touch stops the pager.
    let flick = CGPoint(x: start.x - 320, y: start.y)
    let stop = CGPoint(x: start.x + drag.dx, y: start.y + drag.dy)
    try touches([[(start, 0), (flick, 0.1)], [(start, 0.15), (stop, 0.25)]])
  }

  func testTextAreaDismissal() throws {
    let app = XCUIApplication(bundleIdentifier: "PRODUCT_IDENTIFIER")
    app.launch()
    defer { app.terminate() }
    let editor = app.textViews.firstMatch
    let keyboard = app.keyboards.firstMatch
    XCTAssertTrue(editor.waitForExistence(timeout: 10))
    for (lines, marker) in [(0, "7"), (48, "8")] {
      editor.tap()
      XCTAssertTrue(keyboard.waitForExistence(timeout: 10))
      app.typeText(String(repeating: "1\n", count: lines) + marker)
      let value = try XCTUnwrap(editor.value as? String)
      XCTAssertEqual(value.filter { $0 == "\n" }.count, lines)
      XCTAssertTrue(value.contains(marker))

      let frame = keyboard.frame
      let start = CGPoint(x: editor.frame.midX, y: frame.minY - 130)
      let partial = CGPoint(x: start.x, y: frame.minY + frame.height * 0.42)
      try touches([[(start, 0), (partial, 0.45), (start, 0.9)]])
      XCTAssertTrue(keyboard.exists)
      app.typeText("2")
      XCTAssertEqual(
        editor.value as? String, value.replacingOccurrences(of: marker, with: marker + "2"))

      let end = CGPoint(x: start.x, y: frame.maxY - 14)
      try touches([[(start, 0), (end, 0.45)]])
      XCTAssertTrue(keyboard.waitForNonExistence(timeout: 5))
      print("UIKIT FIELD dismissal lines=\(lines + 1)")
    }
  }

  private func touches(_ paths: [[(CGPoint, Double)]]) throws {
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
    let event = record(blank, named, "drag", 1).takeRetainedValue()
    for points in paths {
      let (start, time) = try XCTUnwrap(points.first)
      let raw = try allocate("XCPointerEventPath")
      let (touch, begin) = try method(raw, "initForTouchAtPoint:offset:", Point.self)
      let path = begin(raw, touch, start, time).takeRetainedValue()
      let (step, move) = try method(path, "moveToPoint:atOffset:", Move.self)
      for (point, offset) in points.dropFirst() { move(path, step, point, offset) }
      let (end, lift) = try method(path, "liftUpAtOffset:", Lift.self)
      lift(path, end, try XCTUnwrap(points.last).1)
      _ = event.perform(NSSelectorFromString("addPointerEventPath:"), with: path)
    }
    let (send, synthesize) = try method(event, "synthesizeWithError:", Send.self)
    XCTAssertTrue(synthesize(event, send, nil), "XCTest refused the touches")
  }
}
