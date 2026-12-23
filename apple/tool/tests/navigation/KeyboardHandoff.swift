import XCTest

final class Observe: XCTestCase {
  @MainActor func testKeyboardHandoff() {
    continueAfterFailure = false
    let app = XCUIApplication(bundleIdentifier: "PRODUCT_IDENTIFIER")
    app.launchArguments = ["--url", "exact3:///keyboard"]
    app.launch()
    func item(_ id: String) -> XCUIElement {
      app.descendants(matching: .any).matching(identifier: id).firstMatch
    }
    let push = item("keyboard-open-handoff")
    let editor = item("keyboard-editor")
    let target = item("keyboard-return")
    let keyboard = app.keyboards.firstMatch
    func openEditor() {
      XCTAssertTrue(item("keyboard-open-editor").waitForExistence(timeout: 10))
      for _ in 0..<4 {
        if push.exists && push.isHittable { break }
        app.swipeUp(velocity: .slow)
      }
      push.tap()
      XCTAssertTrue(editor.waitForExistence(timeout: 5))
      XCTAssertTrue(keyboard.waitForExistence(timeout: 3))
    }
    openEditor()
    let backs = app.buttons.matching(identifier: "BackButton")
    let top = editor.frame.minY
    XCTAssertEqual(backs.count, 1)
    app.typeText("abc")
    XCTAssertEqual(editor.value as? String, "abc")

    let window = app.windows.firstMatch
    func swipe(to fraction: CGFloat, velocity: XCUIGestureVelocity, hold: TimeInterval) {
      let start = window.coordinate(withNormalizedOffset: CGVector(dx: 0.002, dy: 0.32))
      let end = window.coordinate(withNormalizedOffset: CGVector(dx: fraction, dy: 0.32))
      start.press(
        forDuration: 0.08, thenDragTo: end, withVelocity: velocity, thenHoldForDuration: hold)
    }
    swipe(to: min(0.28, 125 / window.frame.width), velocity: .slow, hold: 0.8)
    XCTAssertTrue(editor.exists && keyboard.exists)
    XCTAssertEqual(backs.count, 1)
    XCTAssertEqual(editor.frame.minY, top, accuracy: 0.5)
    app.typeText("d")
    XCTAssertEqual(editor.value as? String, "abcd")

    // Start a new visit so the completed swipe is independent of gesture recovery.
    app.terminate()
    app.launch()
    openEditor()
    swipe(to: 0.91, velocity: .fast, hold: 0.25)
    XCTAssertTrue(target.waitForExistence(timeout: 5))
    XCTAssertTrue(keyboard.exists)
    XCTAssertEqual(backs.count, 1)
    app.typeText("xyz")
    XCTAssertEqual(target.value as? String, "xyz")
  }
}
