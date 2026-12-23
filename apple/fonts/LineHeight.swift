import CoreText
import UIKit

@MainActor func clipsTextInk(_ host: SessionView, _ id: UInt32) -> Bool {
  host.snapshot?.row(id, .cliprect) as ExactSceneClipRect? != nil
}

// Keep UIKit's label layer and backing format. Only ink outside the label
// needs a separate strip, and each strip belongs to the same clip hierarchy.
private final class InkEdge: CALayer {}

@MainActor func prepareBlurBounds(_ label: PlainTypographyLabel) -> CGRect {
  (label.layer.sublayers ?? []).reduce(label.bounds) { rect, layer in
    guard layer is InkEdge else { return rect }
    // The blurred image includes this ink. Clear the sharp copy underneath it.
    layer.contents = nil
    return rect.union(layer.frame)
  }
}

extension PlainTypographyLabel {
  override func layoutSubviews() {
    super.layoutSubviews()
    let strips = inkStrips()
    let old = layer.sublayers?.compactMap { $0 as? InkEdge } ?? []
    guard strips != old.map(\.frame) else { return }
    for edge in old { edge.removeFromSuperlayer() }
    for strip in strips {
      let edge = InkEdge()
      edge.frame = strip
      edge.actions = ["contents": NSNull()]
      layer.addSublayer(edge)
    }
    setNeedsDisplay()
  }

  private func inkStrips() -> [CGRect] {
    let box = textContentBounds
    guard !box.isEmpty, var text = attributedText, text.length > 0,
      let style = text.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle,
      style.maximumLineHeight > 0, style.maximumLineHeight < font.ascender - font.descender
    else { return [] }
    if let label = self as? TypographyLabel { text = label.layoutText(text) { _ in } }
    // UILabel wraps until the last visible line. Core Text would truncate
    // each paragraph at its first break.
    if style.lineBreakMode == .byTruncatingTail && numberOfLines > 1 {
      let wrapped = NSMutableAttributedString(attributedString: text)
      let paragraph = style.mutableCopy() as! NSMutableParagraphStyle
      paragraph.lineBreakMode = .byWordWrapping
      wrapped.addAttribute(
        .paragraphStyle, value: paragraph, range: NSRange(location: 0, length: text.length))
      text = wrapped
    }
    let path = CGPath(rect: box, transform: nil)
    let frame = CTFramesetterCreateFrame(
      CTFramesetterCreateWithAttributedString(text), CFRange(), path, nil)
    var top = bounds.minY
    var bottom = bounds.maxY
    for (i, line) in (CTFrameGetLines(frame) as! [CTLine]).enumerated() {
      if numberOfLines > 0 && i == numberOfLines { break }
      // Image bounds already include the signed baseline offset.
      let base = box.minY + style.maximumLineHeight * CGFloat(i + 1) + font.descender
      let ink = CTLineGetImageBounds(line, nil)
      top = min(top, base - ink.maxY)
      bottom = max(bottom, base - ink.minY)
    }
    // Allow a point for UIKit's baseline and raster rounding at the outer edge.
    var strips = [CGRect]()
    if top < bounds.minY {
      let height = ceil(bounds.minY - top) + 1
      strips.append(
        CGRect(x: bounds.minX, y: bounds.minY - height, width: bounds.width, height: height))
    }
    if bottom > bounds.maxY {
      let height = ceil(bottom - bounds.maxY) + 1
      strips.append(CGRect(x: bounds.minX, y: bounds.maxY, width: bounds.width, height: height))
    }
    return strips
  }

  override func draw(_ rect: CGRect) {
    for case let edge as InkEdge in layer.sublayers ?? [] {
      // UIKit can already expose part of an accent. Paint each row once.
      UIGraphicsGetCurrentContext()?.clip(to: bounds)
      let format = UIGraphicsImageRendererFormat(for: traitCollection)
      format.scale = contentScaleFactor
      format.preferredRange = .standard
      edge.contentsScale = contentScaleFactor
      edge.contents =
        UIGraphicsImageRenderer(size: edge.bounds.size, format: format).image { r in
          r.cgContext.translateBy(x: -edge.frame.minX, y: -edge.frame.minY)
          drawText(in: bounds)
        }.cgImage
    }
    super.draw(rect)
  }
}
