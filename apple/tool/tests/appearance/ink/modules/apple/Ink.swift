import PencilKit
import UIKit

let exactModule: ExactModule.Type = InkModule.self

final class InkModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    [
      "ink-canvas": ExactNativeFactory(for: Self.self) { _, _, events in
        InkInstance(events: events)
      }
    ]
  }
}

private final class InkInstance: ExactNativeInstance {
  private let canvas = PKCanvasView()
  override var view: UIView { canvas }

  override init(events: ExactNativeEvents) {
    super.init(events: events)
    canvas.isOpaque = false
    canvas.backgroundColor = .clear
    canvas.drawingPolicy = .anyInput
    canvas.tool = PKInkingTool(.pen, color: .blue, width: 16)
    canvas.accessibilityIdentifier = "ink"
  }
}
