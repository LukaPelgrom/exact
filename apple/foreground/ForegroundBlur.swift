import CoreImage
import ObjectiveC.runtime
import UIKit

@MainActor private let blurContextKey = unsafeBitCast(
  BlurredTextLabel.self, to: UnsafeRawPointer.self)

@MainActor func replacesBlurLabel(_: SessionView, _ old: UIView, _ next: UIView.Type) -> Bool {
  old is ForegroundBlurSurface || next is ForegroundBlurSurface.Type
}

extension SessionView {
  func blurLabelType(_ id: UInt32, _ base: UIView.Type) -> UIView.Type {
    guard let _: ExactSceneForegroundBlur = snapshot?.row(id, .foregroundblur) else { return base }
    if base == PlatformBox.self { return BlurredFill.self }
    return base is UILabel.Type ? BlurredTextLabel.self : foregroundGlyphType(base)
  }

  private var blurRenderer: CIContext {
    if let existing = objc_getAssociatedObject(self, blurContextKey) as? CIContext {
      return existing
    }
    let context = CIContext(options: [.cacheIntermediates: false])
    objc_setAssociatedObject(self, blurContextKey, context, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return context
  }

  func configureBlurLabel(_ id: UInt32) {
    let row: ExactSceneForegroundBlur? = snapshot?.row(id, .foregroundblur)
    let radius = CGFloat(row?.radius ?? 0)
    if let image = views[id] as? ImageBlurSurface {
      guard radius != (image.imageBlur?.radius ?? 0) else { return }
      guard radius > 0 else {
        image.imageBlur = nil
        return
      }
      let renderer = blurRenderer
      image.imageBlur = (radius, { renderer.blurred($0, size: $1, mode: $2, radius: radius) })
    } else if let view = views[id] as? ForegroundBlurSurface {
      (view as? BlurredFill)?.updateCorner()
      let ink = view.foregroundInk
      if radius > 0 && ink.renderer == nil { ink.renderer = blurRenderer }
      ink.updateRadius(radius, in: view)
    }
  }
}

@MainActor protocol ImageBlurSurface: AnyObject {
  var imageBlur: (radius: CGFloat, render: (UIImage, CGSize, UIView.ContentMode) -> UIImage?)? {
    get set
  }
}

extension CIContext {
  fileprivate func blurred(
    _ image: UIImage, size: CGSize, mode: UIView.ContentMode, radius: CGFloat
  ) -> UIImage? {
    guard let bitmap = image.cgImage else { return nil }
    let x = CGFloat(bitmap.width) / size.width
    let y = CGFloat(bitmap.height) / size.height
    let pixelsPerPoint: CGFloat
    switch mode {
    case .scaleAspectFit: pixelsPerPoint = max(x, y)
    case .center: pixelsPerPoint = image.scale
    default: pixelsPerPoint = min(x, y)
    }
    let source = CIImage(cgImage: bitmap)
    let filtered = source.clampedToExtent().applyingGaussianBlur(
      sigma: Double(radius * pixelsPerPoint))
    guard let result = createCGImage(filtered, from: source.extent) else {
      return nil
    }
    return UIImage(cgImage: result, scale: image.scale, orientation: image.imageOrientation)
      .withRenderingMode(image.renderingMode)
  }
}

@MainActor protocol ForegroundBlurSurface: UIView {
  var foregroundInk: ForegroundBlurInk { get }
  var hasInk: Bool { get }
}

@MainActor final class ForegroundBlurInk {
  var renderer: CIContext?
  private var radius: CGFloat = 0
  private let layer = CALayer()

  func updateRadius(_ value: CGFloat, in view: ForegroundBlurSurface) {
    guard radius != value || (!view.hasInk && layer.contents != nil) else { return }
    radius = value
    if value <= 0 {
      layer.removeFromSuperlayer()
      renderer = nil
    }
    invalidate(view)
  }

  func invalidate(_ view: UIView) {
    layer.contents = nil
    view.setNeedsDisplay()
  }

  func draw(in view: UIView, bounds: CGRect, text: () -> Void) {
    guard let renderer, !view.bounds.isEmpty else { return text() }
    let format = UIGraphicsImageRendererFormat(for: view.traitCollection)
    format.opaque = false
    let source = UIGraphicsImageRenderer(bounds: bounds, format: format).image { _ in text() }
    guard let pixels = source.cgImage else {
      layer.contents = nil
      return
    }
    let scale = source.scale
    let blurred = CIImage(cgImage: pixels).applyingGaussianBlur(sigma: Double(radius * scale))
    let extent = blurred.extent.integral
    guard let image = renderer.createCGImage(blurred, from: extent) else {
      layer.contents = nil
      return
    }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    view.clipsToBounds = false
    if layer.superlayer == nil { view.layer.addSublayer(layer) }
    layer.frame = CGRect(
      x: bounds.minX + extent.minX / scale,
      y: bounds.minY + (CGFloat(pixels.height) - extent.maxY) / scale,
      width: extent.width / scale, height: extent.height / scale)
    layer.contentsScale = scale
    layer.contents = image
    CATransaction.commit()
  }
}

private final class BlurredTextLabel: PlatformLabel, ForegroundBlurSurface {
  let foregroundInk = ForegroundBlurInk()
  var hasInk: Bool { text?.isEmpty == false }

  override var bounds: CGRect {
    didSet {
      if bounds.size != oldValue.size { foregroundInk.invalidate(self) }
    }
  }

  // A zero radius keeps this label. UIKit draws the sharp edge strips itself.
  override func draw(_ rect: CGRect) {
    guard foregroundInk.renderer != nil else { return super.draw(rect) }
    foregroundInk.draw(in: self, bounds: prepareBlurBounds(self)) { super.drawText(in: bounds) }
  }
}

private final class BlurredFill: PlatformBox, ForegroundBlurSurface {
  let foregroundInk = ForegroundBlurInk()
  private var fill: UIColor?
  private var corner: CGFloat = 0
  var hasInk: Bool { fill != nil }

  // Keep the sharp fill off the backing layer underneath the blur.
  override var backgroundColor: UIColor? {
    get { fill }
    set {
      fill = newValue
      foregroundInk.invalidate(self)
    }
  }

  func updateCorner() {
    if corner != layer.cornerRadius {
      corner = layer.cornerRadius
      foregroundInk.invalidate(self)
    }
  }

  override var bounds: CGRect {
    didSet {
      if bounds.size != oldValue.size { foregroundInk.invalidate(self) }
    }
  }

  override func traitCollectionDidChange(_ previous: UITraitCollection?) {
    super.traitCollectionDidChange(previous)
    foregroundInk.invalidate(self)
  }

  override func draw(_ rect: CGRect) {
    guard let fill else { return }
    foregroundInk.draw(in: self, bounds: bounds) {
      fill.setFill()
      UIBezierPath(roundedRect: bounds, cornerRadius: corner).fill()
    }
  }
}

@MainActor private func prepareBlurBounds(_ label: some UIView) -> CGRect { label.bounds }
