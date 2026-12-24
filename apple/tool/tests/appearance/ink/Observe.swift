import XCTest

final class Observe: XCTestCase {
  func testInk() throws {
    let device = XCUIDevice.shared
    device.orientation = .portrait
    defer { device.orientation = .portrait }
    let app = XCUIApplication(bundleIdentifier: "PRODUCT_IDENTIFIER")
    app.launch()
    let canvas = app.descendants(matching: .any)["ink"].firstMatch
    XCTAssertTrue(canvas.waitForExistence(timeout: 10), app.debugDescription)

    func frame(_ guide: Int, drawn: Bool = true) throws {
      XCTAssertTrue(app.staticTexts["Guide \(guide) taps 0"].waitForExistence(timeout: 5))
      let size = canvas.frame.size
      XCTAssertEqual(size.width, 220, accuracy: 0.5)
      XCTAssertEqual(size.height, 160, accuracy: 0.5)
      let shot = canvas.screenshot()
      let attachment = XCTAttachment(screenshot: shot)
      attachment.lifetime = .keepAlways
      add(attachment)
      let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
      let context = try XCTUnwrap(
        CGContext(
          data: nil, width: 220, height: 160, bitsPerComponent: 8, bytesPerRow: 880,
          space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
      // UIImage applies the orientation of a landscape screenshot.
      context.translateBy(x: 0, y: 160)
      context.scaleBy(x: 1, y: -1)
      UIGraphicsPushContext(context)
      shot.image.draw(in: CGRect(x: 0, y: 0, width: 220, height: 160))
      UIGraphicsPopContext()
      defer { withExtendedLifetime(context) {} }
      let pixels = try XCTUnwrap(context.data).assumingMemoryBound(to: UInt8.self)
      func check(_ x: Int, _ y: Int, _ channel: Int) {
        let i = (y * 220 + x) * 4
        let color = [pixels[i], pixels[i + 1], pixels[i + 2]]
        XCTAssertTrue(
          color[channel] > 180 && color.reduce(0, { $0 + Int($1) }) - Int(color[channel]) < 100,
          "Guide \(guide), (\(x), \(y)) expected channel \(channel), saw \(color)")
      }
      for (index, x) in [72, 148].enumerated() {
        let under = guide == index ? 0 : 1
        check(x, 30, under)
        check(x, 56, drawn ? 2 : under)
        check(x, 116, drawn ? 2 : under)
      }
      check(44, 56, drawn ? 2 : 1)
    }

    try frame(0, drawn: false)
    let corner = canvas.coordinate(withNormalizedOffset: .zero)
    corner.withOffset(CGVector(dx: 36, dy: 30)).tap()
    for y in [56, 116] {
      let start = corner.withOffset(CGVector(dx: 24, dy: y))
      start.press(
        forDuration: 0.1, thenDragTo: start.withOffset(CGVector(dx: 172, dy: 0)),
        withVelocity: 220, thenHoldForDuration: 0)
    }
    try frame(0)
    for guide in [1, 2, 0] {
      app.buttons["Change guide"].tap()
      try frame(guide)
    }
    device.orientation = .landscapeLeft
    XCTAssertGreaterThan(app.frame.width, app.frame.height)
    try frame(0)
  }
}
