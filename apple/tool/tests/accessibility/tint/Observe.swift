import XCTest

final class Observe: XCTestCase {
  func testAppTint() throws {
    let app = XCUIApplication(bundleIdentifier: "BUNDLE_ID")
    app.launch()
    defer { app.terminate() }
    let first = app.buttons["One"]
    let second = app.buttons["Two"]
    XCTAssertTrue(first.waitForExistence(timeout: 5), app.debugDescription)
    let filled = app.buttons["Filled"]
    let plain = app.buttons["Plain"]
    let progress = app.descendants(matching: .any)["Progress"]
    let local = app.buttons["Local"]
    func check(_ selected: XCUIElement, _ accent: Int, _ title: Int, _ localTint: Int) throws {
      XCTAssertTrue(selected.wait(for: \.isSelected, toEqual: true, timeout: 5))
      let image = try XCTUnwrap(XCUIScreen.main.screenshot().image.cgImage)
      let scale = CGFloat(image.width) / app.frame.width
      func matches(_ frame: CGRect, _ rgb: Int) throws -> Int {
        let rect = frame.applying(CGAffineTransform(scaleX: scale, y: scale))
        let crop = try XCTUnwrap(image.cropping(to: rect))
        let width = crop.width
        let height = crop.height
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        let context = try XCTUnwrap(
          CGContext(
            data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 4 * width,
            space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(crop, in: CGRect(x: 0, y: 0, width: width, height: height))
        defer { withExtendedLifetime(context) {} }
        let bytes = try XCTUnwrap(context.data).assumingMemoryBound(to: UInt8.self)
        return stride(from: 0, to: 4 * width * height, by: 4).reduce(0) { count, i in
          let close =
            abs(Int(bytes[i]) - (rgb >> 16)) <= 16
            && abs(Int(bytes[i + 1]) - ((rgb >> 8) & 255)) <= 16
            && abs(Int(bytes[i + 2]) - (rgb & 255)) <= 16
          return close ? count + 1 : count
        }
      }
      for control in [selected, filled, plain, progress] {
        XCTAssertGreaterThan(try matches(control.frame, accent), 8, control.label)
      }
      // The button frame extends beyond the pill into the page background.
      let frame = selected.frame
      let text = CGRect(x: frame.midX - 16, y: frame.midY - 8, width: 32, height: 16)
      XCTAssertGreaterThan(try matches(text, title), 8, selected.label)
      XCTAssertGreaterThan(try matches(local.frame, localTint), 8, local.label)
    }
    try check(first, 0xc8102e, 0xffffff, 0x147640)
    second.tap()
    try check(second, 0xff453a, 0x000000, 0x33cc77)
  }
}
