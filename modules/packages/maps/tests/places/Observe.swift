import XCTest

final class Observe: XCTestCase {
  func testMapCamera() {
    let app = XCUIApplication(bundleIdentifier: "PRODUCT_IDENTIFIER")
    app.launch()
    defer { app.terminate() }

    XCTAssertTrue(app.staticTexts["Ready"].waitForExistence(timeout: 10))
    let start = app.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.25))
    start.press(forDuration: 0.1, thenDragTo: start.withOffset(CGVector(dx: -130, dy: 0)))
    XCTAssertTrue(app.staticTexts["Panned"].waitForExistence(timeout: 10))
    app.buttons["Filter"].tap()
    XCTAssertTrue(app.buttons["Filtered"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["Panned"].exists)
    app.buttons["Recenter"].tap()
    XCTAssertTrue(app.staticTexts["Ready"].waitForExistence(timeout: 10))
    app.buttons["Cross"].tap()
    XCTAssertTrue(app.staticTexts["Date line"].waitForExistence(timeout: 10))
  }
}
