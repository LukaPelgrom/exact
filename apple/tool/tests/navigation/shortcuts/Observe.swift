import XCTest

final class Observe: XCTestCase {
  @MainActor func testFullscreenKeys() {
    let app = XCUIApplication(bundleIdentifier: "org.exact.shortcuts")
    app.launch()
    let count = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Count '"))
      .firstMatch
    app.buttons["Study"].tap()
    app.typeKey(XCUIKeyboardKey.rightArrow, modifierFlags: [])
    XCTAssertEqual(count.label, "Count 1 Home 0")
    app.typeKey(XCUIKeyboardKey.rightArrow, modifierFlags: [])
    XCTAssertEqual(count.label, "Count 2 Home 0")
    app.buttons["Help"].tap()
    app.typeKey(XCUIKeyboardKey.rightArrow, modifierFlags: [])
    app.alerts.buttons["Done"].tap()
    XCTAssertEqual(count.label, "Count 2 Home 0")
    app.buttons["Edit"].tap()
    let answer = app.textFields["Answer"]
    answer.tap()
    answer.typeKey(XCUIKeyboardKey.rightArrow, modifierFlags: [])
    XCTAssertEqual(count.label, "Count 2 Home 0")
    app.buttons["Close"].tap()
    app.typeKey(XCUIKeyboardKey.rightArrow, modifierFlags: [])
    app.buttons["Study"].tap()
    XCTAssertEqual(count.label, "Count 2 Home 1")
    app.buttons["Close"].tap()
  }

  @MainActor func testFocusedShortcuts() {
    let app = XCUIApplication(bundleIdentifier: "org.exact.shortcuts")
    if #available(iOS 27, *) { XCUIDevice.shared.press(.home) }
    app.launch()
    XCTAssertTrue(app.navigationBars.buttons["Share"].exists)
    app.textFields["Editor"].tap()
    let status = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Share '"))
      .firstMatch
    func press(_ expected: String, _ message: String) {
      app.typeKey("s", modifierFlags: [.command, .shift])
      XCTAssertEqual(status.label, expected, message)
    }
    func checkMenu(_ expected: [String], activate: Bool = false) {
      guard #available(iOS 27, *) else { return }
      let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
      system.statusBars.staticTexts["Shortcuts"].tap()
      system.statusBars.buttons["Shortcuts"].tap()
      let rows = system.collectionViews.buttons
      XCTAssertTrue(rows.firstMatch.exists)
      let commands = rows.matching(
        NSPredicate(format: "label MATCHES %@", "(Share|Body|Popup)(,.*)?"))
      // SpringBoard appends the key to the label only when the menu shows the shortcut.
      let matches = commands.allElementsBoundByIndex
      XCTAssertEqual(matches.map(\.label), expected)
      if activate, let row = matches.first {
        row.tap()
        return
      }
      let outside = app.coordinate(withNormalizedOffset: CGVector(dx: 0.8, dy: 0.65))
      outside.tap()
      if system.statusBars.buttons["Shortcuts"].exists { outside.tap() }
    }
    press("Share 1 Body 0 Field 1", "missing header key command")
    if #available(iOS 27, *) {
      checkMenu(["Share, , s"], activate: true)
      XCTAssertEqual(status.label, "Share 2 Body 0 Field 1")
    }
    app.buttons["Use body"].tap()
    checkMenu(["Body, , s"])
    press("Share 0 Body 1 Field 2", "missing body key command")
    checkMenu([])
    press("Share 0 Body 1 Field 3", "disabled command fired")
    if #available(iOS 27, *) {
      app.buttons["Open sheet"].tap()
      XCTAssertTrue(app.buttons["Popup"].exists)
      // Find Next owns Command-G. It must leave the other menu shortcuts available.
      checkMenu(["Popup, , p"], activate: true)
      app.buttons["Dismiss"].tap()
      XCTAssertEqual(status.label, "Share 1 Body 1 Field 3")
      checkMenu([])
    }
  }
}
