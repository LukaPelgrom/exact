import AppKit
import CoreText
import Foundation

/// AppKit gestures, ink and accessibility for Tier-2 glyphs (LLP 1186.003 D4).
final class MacGlyphTextView: SceneBitmapView, MacTextRaster, MacAccessibilityLeaf {
  weak var host: SessionView?
  private var wireString: String = "", ink: (UInt32, UInt32)?
  private var document = ExglWire.DecodedDocument.empty
  var decodedLines: [ExglWire.DecodedLine] { document.lines }
  private var sourceText: String { document.sourceText }
  private(set) var selectedRange: Range<Int>? {
    didSet { if oldValue != selectedRange { invalidateDisplay() } }
  }
  private var selectionAnchor: Int?
  private var cachedGlyphBounds: (session: UnsafeMutableRawPointer, end: CGFloat, right: CGFloat)?
  var axHidden: Bool = false

  /// Static text never enters the Tab key-view loop (`LLP 1252` D3.1).
  override var acceptsFirstResponder: Bool { false }

  private var isInsidePressableControl: Bool {
    var cur = superview
    while let v = cur {
      if let box = v as? SceneBoxView, box.isPressable && !box.isDisabled { return true }
      cur = v.superview
    }
    return false
  }

  override func hitTest(_ point: NSPoint) -> NSView? {
    guard !isHidden, !sourceText.isEmpty, !isInsidePressableControl else { return nil }
    return super.hitTest(point)
  }

  func resetForRecycle(keeping wire: String? = nil) {
    (selectedRange, selectionAnchor) = (nil, nil)
    if wire == nil { (host, ink, cachedGlyphBounds) = (nil, nil, nil) }
    // The wire includes font, positions and run paint. Only the selection belongs to the old row.
    if wire.map({ macSameUTF8($0, wireString) }) != true {
      (wireString, document, cachedGlyphBounds) = ("", .empty, nil)
      clearDisplay()
      if window != nil && !isHiddenOrHasHiddenAncestor { needsDisplay = true }
    }
    axHidden = false
    if !axIdentifier.isEmpty { setAccessibilityIdentifier("") }
    if appearance != nil { appearance = nil }
  }

  func apply(wire: String, lightInk: UInt32, darkInk: UInt32, hasInk: Bool, host: SessionView) {
    let nextInk = hasInk ? (lightInk, darkInk) : nil
    let sameGlyphs = macSameUTF8(wire, wireString)
    if sameGlyphs && ink?.0 == nextInk?.0 && ink?.1 == nextInk?.1 && self.host === host { return }
    if self.host !== host { cachedGlyphBounds = nil }
    (self.host, ink) = (host, nextInk)
    if !sameGlyphs {
      let old = sourceText
      (wireString, document, cachedGlyphBounds) = (wire, ExglWire.decodeWire(wire) ?? .empty, nil)
      if selectedRange != nil || selectionAnchor != nil, !macSameUTF8(old, sourceText) {
        (selectedRange, selectionAnchor) = (nil, nil)
      }
    }
    invalidateDisplay()
  }

  override func mouseDown(with event: NSEvent) {
    guard let offset = document.hitTestCharacter(at: convert(event.locationInWindow, from: nil))
    else {
      selectedRange = nil
      return
    }
    window?.makeFirstResponder(self)
    if event.clickCount >= 2 {
      (selectedRange, selectionAnchor) = (0..<sourceText.utf8.count, nil)
      return
    }
    (selectionAnchor, selectedRange) = (offset, nil)
  }

  override func mouseDragged(with event: NSEvent) {
    guard let anchor = selectionAnchor,
      let cur = document.hitTestCharacter(at: convert(event.locationInWindow, from: nil))
    else { return }
    selectedRange = anchor == cur ? nil : min(anchor, cur)..<max(anchor, cur)
  }

  @objc func copy(_ sender: Any?) {
    guard let text = document.text(in: selectedRange), !text.isEmpty else { return }
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(text, forType: .string)
  }

  override func selectAll(_ sender: Any?) {
    if !sourceText.isEmpty { selectedRange = 0..<sourceText.utf8.count }
  }

  private func renderGlyphs(in ctx: CGContext, drawing: NSAppearance) {
    guard !decodedLines.isEmpty, let session = host?.session else { return }
    if let sel = selectedRange {
      ctx.saveGState()
      drawing.performAsCurrentDrawingAppearance {
        ctx.setFillColor(NSColor.selectedTextBackgroundColor.cgColor)
      }
      for rect in document.selectionRects(for: sel) { ctx.fill(rect) }
      ctx.restoreGState()
    }
    let dark = macAppearanceIsDark(drawing)
    let inkCG = ink.map { packedCGColor(dark ? $0.1 : $0.0) } ?? macLabelInk(drawing)
    ExglWire.draw(
      decodedLines, in: ctx, origin: .zero, height: bounds.height,
      font: { macTier2FontRef(session, $0, $1) },
      ink: { $0 == 0 ? inkCG : packedCGColor($0) })
  }

  private func glyphEdge(_ session: UnsafeMutableRawPointer) -> CGFloat {
    let full = bounds.width
    guard selectedRange == nil else { return full }
    if let cached = cachedGlyphBounds, cached.session == session {
      return cached.end >= full ? full : cached.right
    }
    var maxLineEnd: CGFloat = 0
    for line in decodedLines {
      maxLineEnd = max(maxLineEnd, line.originX + line.used)
      if maxLineEnd >= full { return full }
    }
    var right: CGFloat = 0
    for line in decodedLines {
      for run in line.runs where !run.glyphs.isEmpty {
        guard run.decorations == 0, let ref = macTier2FontRef(session, run.faceIndex, run.sizeBits)
        else { return full }
        // A glyph can overhang its advance. Bound the ink at the rightmost origin in each run.
        let face = Unmanaged<CTFont>.fromOpaque(ref).takeUnretainedValue()
        let ink = CTFontGetBoundingRectsForGlyphs(
          face, .horizontal, run.glyphs, nil, run.glyphs.count)
        var origin: CGFloat = 0
        for pt in run.positions where pt.x > origin { origin = pt.x }
        right = max(right, origin + ink.maxX)
      }
    }
    cachedGlyphBounds = (session, maxLineEnd, right)
    return right
  }

  override func updateLayer() { updateLayer(allowDefer: true) }

  func updateLayer(allowDefer: Bool) {
    guard !decodedLines.isEmpty, let session = host?.session else { return clearDisplay() }
    let drawing = macViewAppearance(self)
    paintBitmap(drawing) { scale, space in
      if allowDefer, deferMacScrollText(self) { return nil }
      return autoreleasepool {
        guard let ctx = textBitmap(glyphEdge(session), scale, space) else { return nil }
        ctx.translateBy(x: 0, y: CGFloat(ctx.height) / scale)
        ctx.scaleBy(x: 1, y: -1)
        renderGlyphs(in: ctx, drawing: drawing)
        return ctx.makeImage()
      }
    }
  }

  override func draw(_ dirtyRect: NSRect) {
    guard let ctx = NSGraphicsContext.current?.cgContext else { return }
    renderGlyphs(in: ctx, drawing: macViewAppearance(self))
  }

  override func isAccessibilityElement() -> Bool { !axHidden }
  override func accessibilityRole() -> NSAccessibility.Role? { .staticText }
  override func accessibilityValue() -> Any? { sourceText }
  override func accessibilityLabel() -> String? { sourceText }
}
