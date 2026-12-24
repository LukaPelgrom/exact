import XCTest

final class Observe: XCTestCase {
  @MainActor func testBackLabel() throws {
    let app = XCUIApplication(bundleIdentifier: "org.exact.native-bars")
    for (language, expected) in [("ja", "戻る"), ("ar", "رجوع")] {
      let rtl = language == "ar" ? "YES" : "NO"
      app.launchArguments = [
        "-AppleLanguages", "(\(language))", "-AppleTextDirection", rtl,
        "-NSForceRightToLeftWritingDirection", rtl, "hosted-label",
      ]
      app.launch()
      defer { app.terminate() }
      let buttons = app.navigationBars.buttons
      let system = buttons.element.label
      let identifier = buttons.element.identifier
      XCTAssertEqual(system, expected)
      app.buttons["Change"].tap()
      let back = buttons["authored-back"]
      XCTAssertEqual(buttons.count, 1)
      XCTAssertEqual(back.label, system)
      print("Back label \(language) system \(system), replacement \(back.label)")
      try checkDirection(back, right: language == "ar")
      app.buttons["Change"].tap()
      XCTAssertEqual(buttons.count, 1)
      XCTAssertEqual(back.label, "Return to Library")
      try checkDirection(back, right: language == "ar")
      app.buttons["Change"].tap()
      XCTAssertEqual(buttons.count, 1)
      XCTAssertEqual(buttons.element.identifier, identifier)
      XCTAssertEqual(buttons.element.label, system)
    }
  }

  // The centre of the chevron points toward the leading edge.
  @MainActor private func checkDirection(_ button: XCUIElement, right: Bool) throws {
    let image = try XCTUnwrap(button.screenshot().image.cgImage)
    let size = 44
    var pixels = [UInt8](repeating: 0, count: size * size * 4)
    try pixels.withUnsafeMutableBytes { bytes in
      let context = try XCTUnwrap(
        CGContext(
          data: bytes.baseAddress, width: size, height: size, bitsPerComponent: 8,
          bytesPerRow: size * 4, space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
      context.draw(image, in: CGRect(x: 0, y: 0, width: size, height: size))
    }
    let ink = stride(from: 0, to: pixels.count, by: 4).filter {
      pixels[$0 + 1] < 110
    }
    let xs = ink.map { $0 / 4 % size }
    let centre = ink.filter { abs($0 / 4 / size - size / 2) <= 2 }.map { $0 / 4 % size }
    guard let left = xs.min(), let last = xs.max() else { return XCTFail("No chevron") }
    let mid = left + last
    XCTAssertFalse(centre.isEmpty)
    XCTAssertTrue(centre.allSatisfy { right ? 2 * $0 > mid : 2 * $0 < mid })
  }
}
