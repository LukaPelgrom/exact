import UIKit

@MainActor func foregroundGlyphType(_ base: UIView.Type) -> UIView.Type {
  base == GlyphTextView.self ? BlurredGlyphTextView.self : base
}

private final class BlurredGlyphTextView: GlyphTextView, ForegroundBlurSurface {
  let foregroundInk = ForegroundBlurInk()
  var hasBlurText: Bool { !decodedLines.isEmpty }

  override var bounds: CGRect {
    didSet {
      if bounds.size != oldValue.size { foregroundInk.invalidate(self) }
    }
  }

  override func draw(_ rect: CGRect) {
    var margin: CGFloat = 0
    if foregroundInk.renderer != nil, let session = host?.session {
      for line in decodedLines {
        for run in line.runs where !run.glyphs.isEmpty {
          guard let ref = exact_session_font_ref(session, run.faceIndex, run.sizeBits) else {
            continue
          }
          let font = Unmanaged<CTFont>.fromOpaque(ref).takeUnretainedValue()
          let box = CTFontGetBoundingRectsForGlyphs(
            font, .horizontal, run.glyphs, nil, run.glyphs.count)
          for point in run.positions {
            let y = point.y - line.originY
            margin = max(margin, box.maxY - y, y - box.minY - line.height)
          }
        }
      }
    }
    let ink = bounds.insetBy(dx: 0, dy: -ceil(margin))
    foregroundInk.draw(in: self, bounds: ink) { super.draw(rect) }
  }
}
