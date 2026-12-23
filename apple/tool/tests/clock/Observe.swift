import XCTest

final class MutationClock: XCTestCase {
  func testMutationContinuation() {
    continueAfterFailure = false
    let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.mutation-clock.development")
    app.launchArguments = ["--transport-origin", mutationOrigin]
    app.launch()
    XCTAssertTrue(app.staticTexts["No reply"].waitForExistence(timeout: 5))
    app.buttons["Send mutation"].tap()
    XCTAssertTrue(
      app.staticTexts["Reply settled"].waitForExistence(timeout: 8), "mutation reply did not settle"
    )
    XCTAssertTrue(
      app.staticTexts["Continued"].waitForExistence(timeout: 2),
      "timer-free mutation continuation did not fire after its reply")
  }
}

final class IdleClock: XCTestCase {
  func testDevelopmentTimeAdvances() {
    assertTimeAdvances("development")
  }

  func testReleaseTimeAdvances() {
    assertTimeAdvances("release")
  }

  private func assertTimeAdvances(_ flavor: String) {
    continueAfterFailure = false
    let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.idle-clock.\(flavor)")
    app.launch()
    XCTAssertTrue(app.staticTexts["Idle clock"].waitForExistence(timeout: 6))
    let time = app.staticTexts.matching(NSPredicate(format: "label CONTAINS ':'")).firstMatch
    XCTAssertTrue(time.waitForExistence(timeout: 3))
    let initial = time.label
    XCTAssertTrue(initial.contains(":"), "expected a formatted elapsed time, found \(initial)")
    let changed = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "label != %@", initial), object: time)
    XCTAssertEqual(
      XCTWaiter.wait(for: [changed], timeout: 4), .completed,
      "the idle timer-free \(flavor) product stayed at \(initial)")
    let settled = time.label
    XCTAssertTrue(settled.contains(":"), "expected a formatted elapsed time, found \(settled)")
    print("Idle clock \(flavor): \(initial) -> \(settled)")
  }
}

final class FrameHealth: XCTestCase {
  func testHiddenUpdates() throws {
    continueAfterFailure = false
    let app = XCUIApplication(bundleIdentifier: "org.exact.frame-health")
    app.launch()
    XCTAssertTrue(app.windows.firstMatch.waitForExistence(timeout: 6))
    let report = app.alerts["Frame Health"]
    XCTAssertFalse(report.exists)
    for action in ["Clear", "Copy Report"] {
      let content = try XCTUnwrap(app.windows.firstMatch.otherElements.allElementsBoundByIndex.last)
      content.tap(withNumberOfTaps: 1, numberOfTouches: 4)
      XCTAssertTrue(report.waitForExistence(timeout: 5))
      let result = report.staticTexts.matching(
        NSPredicate(format: "label CONTAINS 'UI updates'")
      ).firstMatch.label
      print("Hidden capture: \(result)")
      XCTAssertTrue(result.contains("late"))
      XCTAssertTrue(result.contains("Counting time"))
      XCTAssertFalse(result.contains("of 0 UI updates"))
      report.buttons[action].tap()
      XCTAssertTrue(report.waitForNonExistence(timeout: 5))
    }
  }
}

private final class ReportPresenter: UIViewController {
  var attempts = 0
  var shown: XCTestExpectation?

  override func present(
    _ controller: UIViewController, animated: Bool, completion: (() -> Void)? = nil
  ) {
    attempts += 1
    guard let shown else { return }
    super.present(controller, animated: false) { shown.fulfill() }
  }
}

extension FrameHealth {
  @MainActor func testInterruptedPresentation() async throws {
    let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
    let window = UIWindow(windowScene: scene)
    defer { window.windowScene = nil }
    let root = ReportPresenter()
    window.rootViewController = root
    window.makeKeyAndVisible()
    let tap = FrameHealthTap(window)
    window.addGestureRecognizer(tap)
    tap.showReport()
    tap.showReport()
    XCTAssertEqual(root.attempts, 2, "a refused report must allow another attempt")

    let next = FrameHealthTap(window)
    window.addGestureRecognizer(next)
    let shown = expectation(description: "report appeared")
    root.shown = shown
    next.showReport()
    await fulfillment(of: [shown], timeout: 3)
    let dismissed = expectation(description: "app dismissed report")
    root.dismiss(animated: false) { dismissed.fulfill() }
    await fulfillment(of: [dismissed], timeout: 3)
    XCTAssertNil(root.presentedViewController)
    root.shown = nil
    let before = root.attempts
    next.showReport()
    XCTAssertEqual(root.attempts, before + 1, "external dismissal must allow another report")
  }
}
