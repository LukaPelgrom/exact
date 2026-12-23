import XCTest

final class Observe: XCTestCase {
  func testTextButton() throws {
    for id in ["plain-text-button", "linked-text-button"] {
      let app = XCUIApplication(bundleIdentifier: id)
      app.launch()
      defer { app.terminate() }
      let button = app.buttons["action"]
      XCTAssertEqual(button.label, "Press 0", id)
      let image = try XCTUnwrap(button.screenshot().image.cgImage)
      let width = Int(button.frame.width)
      let height = Int(button.frame.height)
      var pixels = [UInt8](repeating: 0, count: width * height * 4)
      try pixels.withUnsafeMutableBytes { bytes in
        let context = try XCTUnwrap(
          CGContext(
            data: bytes.baseAddress, width: width, height: height, bitsPerComponent: 8,
            bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
      }
      let ink = stride(from: 0, to: pixels.count, by: 4).filter {
        pixels[$0] > 150 && pixels[$0 + 1] < 100 && pixels[$0 + 2] < 150
      }
      XCTAssertGreaterThan(ink.count, 20, id)
      button.coordinate(withNormalizedOffset: CGVector(dx: 0.1, dy: 0.5)).tap()
      XCTAssertTrue(button.wait(for: \.label, toEqual: "Press 1", timeout: 5), id)
    }
  }
}
