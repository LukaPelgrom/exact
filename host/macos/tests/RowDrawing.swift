import AppKit

protocol MacAccessibilityLeaf: AnyObject {
  var axHidden: Bool { get set }
}

private final class DrawingWindow: NSWindow {
  var scale: CGFloat = 1
  override var backingScaleFactor: CGFloat { scale }
}

final class SessionView: NSView {
  var scrollReports: SessionView { self }
  var textImages: MacRowImages?
  let font = NSFont.systemFont(ofSize: 14)
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(font).toOpaque() }
}

final class SceneBoxView: NSView {
  let isPressable = false
  let isDisabled = false
}

func macTier2FontRef(_ session: UnsafeMutableRawPointer, _: UInt32, _: UInt32) -> UnsafeRawPointer?
{
  UnsafeRawPointer(session)
}

extension MacVectorStore {
  func installIcon() {
    let path = CGPath(ellipseIn: CGRect(x: 2, y: 3, width: 11, height: 8), transform: nil)
    var shape = VectorShape(path: path, fill: .row(0))
    shape.stroke = .color(0x2345_67ff, 0xabcd_efbb)
    let icon = VectorRecord(
      viewBox: CGRect(x: 0, y: 0, width: 16, height: 16), align: (1, 1), slice: false,
      nodes: [VectorNode(opacity: 1, shape: shape)], rows: [(1, 0)])
    records[1] = (1, icon)
    records[2] = records[1]
  }
}

private func pixels(_ view: NSView, scale: CGFloat) -> Data {
  let w = Int(view.bounds.width * scale)
  let h = Int(view.bounds.height * scale)
  let ctx = CGContext(
    data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
    space: CGColorSpaceCreateDeviceRGB(),
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
  ctx.translateBy(x: 0, y: CGFloat(h))
  ctx.scaleBy(x: scale, y: -scale)
  if let glyph = view as? MacGlyphTextView {
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
    view.effectiveAppearance.performAsCurrentDrawingAppearance { glyph.draw(view.bounds) }
    NSGraphicsContext.restoreGraphicsState()
  } else {
    view.layer!.render(in: ctx)
  }
  let result = Data(bytes: ctx.data!, count: h * w * 4)
  precondition(result.contains { $0 != 0 })
  return result
}

private func glyphWire(_ font: CTFont) -> String {
  var letter = UniChar(65)
  var glyph = CGGlyph()
  precondition(CTFontGetGlyphsForCharacters(font, &letter, &glyph, 1))
  var data = Data("EXGL".utf8)
  func put<T>(_ value: T) { withUnsafeBytes(of: value) { data.append(contentsOf: $0) } }
  put(UInt16(2))
  put(UInt16(0))
  put(UInt32(1))
  put(UInt32(1))
  put(UInt8(letter))
  for value: Float in [0, 0, 16, 10, 22] { put(value) }
  put(UInt32(1))
  put(UInt32(0))
  put(Float(14))
  put(UInt32(1))
  put(glyph)
  for value: Float in [1.25, 16, 10] { put(value) }
  put(UInt32(0))
  put(UInt32(1))
  return data.base64EncodedString()
}

private func checkDrawing() {
  _ = NSApplication.shared
  let frame = NSMakeRect(0, 0, 24, 24)
  let window = DrawingWindow(
    contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
  let host = SessionView(frame: frame)
  window.contentView = host
  let store = MacVectorStore()
  store.installIcon()
  let a = SceneVectorView(frame: frame)
  let b = SceneVectorView(frame: frame)
  let live = SceneVectorView(frame: frame)
  let glyph = MacGlyphTextView(frame: frame)
  let wire = glyphWire(host.font)
  for v in [a, b, live, glyph] { host.addSubview(v) }
  func configure(_ v: SceneVectorView, _ color: UInt32?, dark: UInt32 = 0xfedc_baff) {
    v.configure(
      site: v === b ? 2 : 1, store: store, currentLight: 0, currentDark: 0,
      hasCurrent: v !== live, label: "Circle"
    ) { _, _, _ in color.map { ($0, dark) } }
  }
  func apply(_ v: MacGlyphTextView) {
    v.apply(wire: wire, lightInk: 0x1122_33ff, darkInk: 0xeeee_eeff, hasInk: true, host: host)
  }
  func image(_ v: SceneVectorView) -> CGImage {
    v.layer!.contents as! CGImage
  }
  for scale: CGFloat in [1, 2] {
    window.scale = scale
    for v in [a, b, live, glyph] { v.viewDidChangeBackingProperties() }
    for name: NSAppearance.Name in [.aqua, .darkAqua] {
      host.appearance = NSAppearance(named: name)
      for v in [a, b, live] { configure(v, 0x9988_77ff) }
      let shared = image(a)
      precondition(shared === image(b) && shared.width == Int(24 * scale))
      a.isHidden = true
      precondition(a.layer!.contents == nil && a.layer!.sublayers?.isEmpty != false)
      a.isHidden = false
      precondition(image(a) === shared, "revealed icon missed the shared image")
      let original = pixels(live, scale: scale)
      precondition(original == pixels(b, scale: scale))
      configure(b, 0xabcd_efff)
      configure(live, 0xabcd_efff)
      precondition(pixels(live, scale: scale) == pixels(b, scale: scale))
      precondition((shared === image(b)) == (name == .darkAqua))
      configure(live, 0, dark: 0)
      let clear = pixels(live, scale: scale)
      configure(live, nil)
      let shape = live.layer!.sublayers!.first!.sublayers!.first as! CAShapeLayer
      precondition(
        shape.fillColor == macLabelInk(host.appearance!), "an inherited row uses label ink")
      precondition(pixels(live, scale: scale) != clear, "transparent paint stays clear")
      apply(glyph)
      let text = pixels(glyph, scale: scale)
      glyph.displayIfNeeded()
      glyph.resetForRecycle(keeping: wire)
      apply(glyph)
      precondition(!glyph.layer!.needsDisplay() && text == pixels(glyph, scale: scale))
      glyph.selectAll(nil)
      precondition(glyph.layer!.needsDisplay() && text != pixels(glyph, scale: scale))
      glyph.displayIfNeeded()
      glyph.resetForRecycle(keeping: wire)
      precondition(glyph.selectedRange == nil && glyph.layer!.needsDisplay())
      precondition(text == pixels(glyph, scale: scale))
      glyph.resetForRecycle(keeping: "")
      precondition(glyph.decodedLines.isEmpty)
    }
  }
  host.appearance = NSAppearance(named: .aqua)
  for i: UInt32 in 1...80 { configure(b, (i << 24) | 255) }
  MainActor.assumeIsolated { precondition(store.images.count <= 32) }
  configure(a, 0x9988_77ff)
  let held = image(a)
  configure(a, 0x9988_77ff)
  precondition(image(a) === held)
  window.scale = 1
  configure(a, 0x9988_77ff)
  precondition(image(a).width == 24)
  host.setBoundsSize(NSSize(width: 16, height: 16))
  a.needsDisplay = false
  a.layout()
  precondition(a.needsDisplay, "a zoomed vector needs a new raster at the same logical size")
  a.updateLayer()
  precondition(a.bounds.size == frame.size && image(a).width == 36)
  a.resetForRecycle()
  precondition(a.layer!.contents == nil)
}

@MainActor func referenceTextPixels(
  _ view: SceneTextView, _ label: MacLabel, _ ink: CGColor, _ scale: CGFloat
) -> Data {
  let style = NSMutableParagraphStyle()
  style.alignment = label.alignment
  if label.clips { style.lineBreakMode = .byClipping }
  var attrs: [NSAttributedString.Key: Any] = [
    .font: label.font, .foregroundColor: ink, .paragraphStyle: style,
  ]
  if label.spacing != 0 { attrs[.kern] = CGFloat(label.spacing) }
  let attr = NSAttributedString(string: label.text, attributes: attrs)
  let (lines, origins) = view.textLines(label, attr)
  let pw = max(1, Int(ceil(view.bounds.width * scale)))
  let ph = max(1, Int(ceil(view.bounds.height * scale)))
  let ctx = macBitmapContext(pw, ph, scale, macWindowRGBSpace(view.window))!
  ctx.textMatrix = .identity
  for (line, origin) in zip(lines, origins) {
    ctx.textPosition = CGPoint(x: origin.x, y: view.bounds.height - origin.y)
    CTLineDraw(line, ctx)
  }
  return imageBytes(ctx.makeImage()!)
}

extension SceneTextView {
  fileprivate func usesSingleLine(_ ink: CGColor) -> Bool {
    singleLineFit(label!, ink, ascii: false) != nil
  }
}

@MainActor private func checkTextRasters() {
  var badgePaint = ExactScenePaint()
  badgePaint.background_light = 0xE0F2_FEFF
  badgePaint.background_dark = 0x0C4A_6EFF
  let prefix = String(repeating: "Row ", count: 1024)
  precondition(macSameUTF8(prefix, String(repeating: "Row ", count: 1024)))
  precondition(!macSameUTF8(prefix + "é", prefix + "e\u{301}"))
  precondition(!macSameUTF8(prefix + "x", prefix + "y"))
  let spaced = collapseWhitespace(" \té  \r\n  日\t 本 \r", preservingLines: true)
  precondition(spaced == "é\n日 本\n")
  let black = CGColor(
    colorSpace: CGColorSpace(name: CGColorSpace.displayP3)!, components: [0, 0, 0, 1])!
  precondition(!macCGColorMatchesRGBA(black, 0x0000_00FF))
  precondition(macCGColorMatchesRGBA(packedCGColor(0x0000_00FF), 0x0000_00FF))
  precondition(!macCGColorMatchesRGBA(packedCGColor(0x0000_00FF), 0x0000_00FE))
  for scale in [CGFloat(1.0), CGFloat(2.0)] {
    let win = DrawingWindow(
      contentRect: NSRect(x: 0, y: 0, width: 320, height: 80), styleMask: [.titled],
      backing: .buffered, defer: false)
    win.scale = scale
    let host = SessionView(frame: NSRect(x: 0, y: 0, width: 320, height: 80))
    win.contentView = host
    let cases: [(String, NSFont, NSTextAlignment, Float, ExactScenePaint?, Bool)] = [
      (
        "Row #42: AppKit 120Hz", resolveMacFont(size: 13, weight: 600, slant: 0, numeric: 0), .left,
        0, nil, false
      ),
      (
        "Merged", resolveMacFont(size: 11, weight: 500, slant: 0, numeric: 0), .center, 0,
        badgePaint, false
      ),
      (
        "14:22", resolveMacFont(size: 11, weight: 400, slant: 0, numeric: 1), .right, 0.4, nil,
        false
      ),
      (
        "let x = snap(y)", resolveMacFont(size: 11.5, weight: 400, slant: 0, numeric: 0, family: 5),
        .natural, 0, nil, true
      ),
      (
        "مرحبا بالعالم", resolveMacFont(size: 13, weight: 400, slant: 0, numeric: 0), .natural, 0,
        nil, false
      ),
    ]
    for (str, font, align, spacing, paint, dark) in cases {
      win.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
      func mount() -> SceneTextView {
        let width: CGFloat = paint == nil ? 220 : 144
        let tv = SceneTextView(frame: NSRect(x: 0, y: 0, width: width, height: 24))
        host.addSubview(tv)
        tv.configure(
          text: str, font: font, lightInk: 0x0F17_2AFF, darkInk: 0xF8FA_FCFF, hasInk: true,
          alignment: align, decoration: 0, spacing: spacing, lineHeight: nil, clamp: 1,
          ellipsis: false,
          whitespace: 0, paint: paint)
        tv.updateLayer()
        return tv
      }
      let tv = mount()
      let image = tv.layer!.contents as! CGImage
      let ink = packedNSColor(dark ? 0xF8FA_FCFF : 0x0F17_2AFF).cgColor
      let rtl = str == "مرحبا بالعالم"
      precondition(tv.usesSingleLine(ink) == !rtl, "unexpected line path for \(str)")
      let ref = referenceTextPixels(tv, tv.label!, ink, scale)
      let padded = imageBytes(image, paddedTo: Int(ceil(tv.bounds.width * scale)))
      precondition(
        ref.contains { $0 != 0 } && padded == ref, "text pixels for \(str) at \(scale)x")
      let admitted = mount()
      let shared = admitted.layer!.contents as AnyObject? === image
      precondition(
        shared == (image.bytesPerRow * image.height <= 32 << 10),
        "only images that fit an average window slot should enter on their first draw")
      let second = mount()
      precondition(
        second.layer!.contents as AnyObject? === admitted.layer!.contents as AnyObject?,
        "repeated label drew twice")
      tv.removeFromSuperview()
      second.removeFromSuperview()
      admitted.removeFromSuperview()
    }
  }
}
