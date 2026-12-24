import AppKit
import CoreText
import Foundation
import QuartzCore

enum SceneKernelTextBoxTrim: UInt32 { case none, trimstart, trimend, trimboth }
enum SceneKernelTextBoxEdge: UInt32 {
  case auto, text, cap, ex, textalphabetic, capalphabetic, exalphabetic
}

struct ExactSceneMetrics {
  var width: Float = 0
  var height: Float = 0
  var baseline: Float = 0
}

struct ExactSceneTextStyle {
  var trim: UInt32 = 0
  var edge: UInt32 = 0
  var weight: UInt32 = 0
  var size: Float = 14
  var spacing: Float = 0
  var alignment: UInt32 = 0
  var family: UInt32 = 0
  var slant: UInt32 = 0
  var numeric: UInt32 = 0
}

struct ExactSceneMeasureRun {
  var style = ExactSceneTextStyle()
  var text_offset: UInt32 = 0
  var text_count: UInt32 = 0
}

struct ExactSceneMeasureStrut {
  var size: Float = 14
  var line_height_set: UInt32 = 0
  var line_height: Float = 0
}

struct ExactSceneMeasureParagraph {
  var trim: UInt32 = 0
  var edge: UInt32 = 0
  var strut = ExactSceneMeasureStrut()
  var whitespace: UInt32 = 0
  var clamp: UInt32 = 0
}

struct ExactScenePaint {
  var background_light: UInt32 = 0
  var background_dark: UInt32 = 0
  var top: Float = 0
  var right: Float = 0
  var bottom: Float = 0
  var left: Float = 0
  var top_light: UInt32 = 0
  var right_light: UInt32 = 0
  var bottom_light: UInt32 = 0
  var left_light: UInt32 = 0
  var top_dark: UInt32 = 0
  var right_dark: UInt32 = 0
  var bottom_dark: UInt32 = 0
  var left_dark: UInt32 = 0
  var top_left_x: Float = 0
  var top_left_y: Float = 0
  var top_right_x: Float = 0
  var top_right_y: Float = 0
  var bottom_right_x: Float = 0
  var bottom_right_y: Float = 0
  var bottom_left_x: Float = 0
  var bottom_left_y: Float = 0
}

struct ExactSceneClipRect {
  var x: Float = 0
  var y: Float = 0
  var width: Float = 0
  var height: Float = 0
}

struct ExactSceneTextColour {
  var light: UInt32 = 0
  var dark: UInt32 = 0
}

struct ExactSceneNode {
  var node: UInt32 = 0
  var kind: UInt32 = 0
}

enum SceneKind: UInt32 {
  case box = 0
  case text = 1
  case pressable = 2
  case button = 3
}

struct MacBackground {
  var active = false
  mutating func detach() {}
  mutating func reset() {}
  func painted(_ layer: CALayer) {}
}

struct MacHeaderFace: Equatable {
  var pinned = false
  func ground(_ dark: Bool) -> CGColor? { nil }
}

struct MacGroupedLines {
  var shape: CAShapeLayer? = nil
  mutating func clear() {}
  func paint(_ layer: CALayer, _ fill: CALayer?, _ dark: Bool) {}
}

struct MacPointerTarget {
  var listens = false
  var hits = false
}

enum NativeGradient {
  struct Active { func paint(_ layer: CALayer, dark: Bool) {} }
  static func current(_ view: NSView) -> Active? { nil }
  static func clear(_ view: NSView) {}
}

struct MacInlineRuns: Hashable {
  var joined: String? = nil
  func attributed(_ style: NSMutableParagraphStyle, _ color: Any, _ dark: Bool)
    -> NSAttributedString?
  { nil }
}

struct MacInlineHits {
  mutating func link(in view: SceneTextView, at point: NSPoint) -> SceneLinkTextView? { nil }
}

enum MacParagraph {
  static func reader(_ view: SceneTextView) -> NSTextView? { nil }
  static func display(_ reader: NSTextView, _ text: NSAttributedString) {}
}

protocol MacAccessibilityLeaf: AnyObject {
  var axHidden: Bool { get set }
}

typealias MacInterestControl = SceneBoxView

let macHasTabRanks = false
let macosHasTypography = false
let macosHasScroll = false
typealias MacTextBase = SceneBitmapView
extension SceneTextView {
  var acceptsWheel: Bool { false }
}

func macTabRank(_ snapshot: Snapshot, _ id: UInt32) -> Int? { nil }
func macRetainsFocus(_ snapshot: Snapshot, _ id: UInt32) -> Bool { false }
func forwardBoxWheelToScrollOwner(_ view: NSView, _ event: NSEvent) -> Bool { false }
func removeAppMaterialFromBox(_ view: SceneBoxView) {}
func macGlassContent(_ view: NSView) -> NSView? { nil }
func macBackdropRadius(_ box: SceneBoxView) -> CGFloat? { nil }
func appContextClick(_ box: SceneBoxView) -> Bool { false }
func isLocalDropHit(_ box: SceneBoxView) -> Bool { false }
func paintMacChoice(_ view: SceneControlView, _ layer: CALayer, _ pressed: Bool) {}
func macButtonBezel(_ style: UInt32) -> MacButtonFaceSpec.Bezel { .push }
func macApplyButtonAccent(_ face: MacButtonFace, _ accent: Bool, _ disabled: Bool) {}
func macReturnPresses(_ view: SceneControlView) -> Bool { false }
func bindDragLink(_ view: SceneControlView, _ a: Any?, _ b: Any?) {}
func resolveMacCustomFont(
  _ host: SessionView?, _ family: UInt32, _ size: CGFloat, _ weight: UInt32, _ slant: UInt32,
  _ numeric: UInt32
) -> NSFont? { nil }
func macWhitespaceIsNowrap(_ w: UInt32) -> Bool { w == 1 }
func macWhitespaceWraps(_ w: UInt32) -> Bool { w != 1 }
func macWhitespaceIsPre(_ w: UInt32) -> Bool { w == 2 }
func macWhitespaceIsPreLine(_ w: UInt32) -> Bool { w == 3 }
func macTextDecoration(_ d: UInt32) -> [NSAttributedString.Key: Any] { [:] }
@MainActor func deferMacScrollText(_ view: NSView) -> Bool { false }
@MainActor func appRowImage(
  _ view: NSView, _ label: MacLabel, _ ink: CGColor, _ scale: CGFloat, _ space: CGColorSpace,
  _ draw: () -> CGImage?, centered: Bool = false
) -> CGImage? { draw() }

final class Snapshot { func node(_ id: UInt32) -> ExactSceneNode? { nil } }

final class SessionView: NSView {
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: NSView] = [:]
  var font = NSFont.systemFont(ofSize: 13)
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(font).toOpaque() }
  override var isFlipped: Bool { true }
  func flushPendingFocusOut() {}
  func performAccessiblePress(_ id: UInt32) -> Bool { true }
}

extension NSView { func acceptsPointerPress(at pt: NSPoint) -> Bool { true } }

func macTier2FontRef(_ session: UnsafeMutableRawPointer, _: UInt32, _: UInt32) -> UnsafeRawPointer?
{
  UnsafeRawPointer(session)
}

private final class ParityWindow: NSWindow {
  var scale: CGFloat = 2
  override var backingScaleFactor: CGFloat { scale }
}

extension MacVectorStore {
  func installParityIcon() {
    let path = CGPath(ellipseIn: CGRect(x: 2, y: 2, width: 12, height: 12), transform: nil)
    let shape = VectorShape(path: path, fill: .current)
    let rec = VectorRecord(
      viewBox: CGRect(x: 0, y: 0, width: 16, height: 16), align: (1, 1), slice: false,
      nodes: [VectorNode(opacity: 1, shape: shape)], rows: [])
    records[1] = (1, rec)
  }
}

private func makeWire(_ text: String, font: CTFont) -> String {
  let utf16 = Array(text.utf16)
  var glyphs = [CGGlyph](repeating: 0, count: utf16.count)
  CTFontGetGlyphsForCharacters(font, utf16, &glyphs, utf16.count)
  var advances = [CGSize](repeating: .zero, count: utf16.count)
  CTFontGetAdvancesForGlyphs(font, .horizontal, glyphs, &advances, utf16.count)
  let utf8 = Array(text.utf8)
  var data = Data("EXGL".utf8)
  func put<T>(_ v: T) { withUnsafeBytes(of: v) { data.append(contentsOf: $0) } }
  put(UInt16(2))
  put(UInt16(0))
  put(UInt32(1))
  put(UInt32(utf8.count))
  data.append(contentsOf: utf8)
  let asc = Float(CTFontGetAscent(font))
  let totalW = advances.reduce(Float(0)) { $0 + Float($1.width) }
  for v: Float in [0, 0, asc, totalW, 22] { put(v) }
  put(UInt32(1))
  put(UInt32(0))
  put(Float(CTFontGetSize(font)))
  put(UInt32(glyphs.count))
  var x: Float = 0
  for i in 0..<glyphs.count {
    put(glyphs[i])
    let adv = Float(advances[i].width)
    put(x)
    put(asc)
    put(adv)
    put(UInt32(i))
    put(UInt32(i + 1))
    x += adv
  }
  return data.base64EncodedString()
}

private func fullBitmap(_ bounds: CGRect, scale: CGFloat, space: CGColorSpace) -> CGContext {
  let w = Int(ceil(bounds.width * scale))
  let h = Int(ceil(bounds.height * scale))
  return CGContext(
    data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: space,
    bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue
      | CGBitmapInfo.byteOrder32Little.rawValue
  )!
}

private func pixels(_ view: NSView, scale: CGFloat, space: CGColorSpace, direct: Bool = false)
  -> Data
{
  let ctx = fullBitmap(view.bounds, scale: scale, space: space)
  ctx.translateBy(x: 0, y: CGFloat(ctx.height))
  ctx.scaleBy(x: scale, y: -scale)
  if direct {
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
    view.effectiveAppearance.performAsCurrentDrawingAppearance { view.draw(view.bounds) }
    NSGraphicsContext.restoreGraphicsState()
  } else {
    view.layer!.render(in: ctx)
  }
  return Data(bytes: ctx.data!, count: ctx.bytesPerRow * ctx.height)
}

private func renderUncroppedTextRGBA(
  _ text: String, font: NSFont, ink: UInt32, lineHeight: CGFloat, bounds: CGRect, scale: CGFloat,
  space: CGColorSpace, expectedLines: Int
) -> Data {
  let ctx = fullBitmap(bounds, scale: scale, space: space)
  ctx.scaleBy(x: scale, y: scale)
  ctx.textMatrix = .identity
  let style = NSMutableParagraphStyle()
  style.minimumLineHeight = lineHeight
  style.maximumLineHeight = lineHeight
  let attr = NSAttributedString(
    string: text,
    attributes: [.font: font, .foregroundColor: packedCGColor(ink), .paragraphStyle: style])
  let (frame, _) = macTextFrame(attr, width: max(1, bounds.width), clamp: 2)
  let lines = CTFrameGetLines(frame) as! [CTLine]
  precondition(lines.count == expectedLines, "unexpected number of reference lines")
  var origins = [CGPoint](repeating: .zero, count: lines.count)
  CTFrameGetLineOrigins(frame, CFRange(location: 0, length: lines.count), &origins)
  for i in lines.indices {
    var asc: CGFloat = 0
    var desc: CGFloat = 0
    var lead: CGFloat = 0
    _ = CTLineGetTypographicBounds(lines[i], &asc, &desc, &lead)
    let yFromTop = CGFloat(i) * lineHeight + (lineHeight - (asc + desc)) * 0.5 + asc
    ctx.textPosition = CGPoint(x: origins[i].x, y: bounds.height - yFromTop)
    CTLineDraw(lines[i], ctx)
  }
  return Data(bytes: ctx.data!, count: ctx.bytesPerRow * ctx.height)
}

@MainActor
private func checkAlphabeticEnd() {
  var paragraph = ExactSceneMeasureParagraph()
  paragraph.trim = SceneKernelTextBoxTrim.trimend.rawValue
  paragraph.edge = SceneKernelTextBoxEdge.textalphabetic.rawValue
  let rule: CGFloat = 160
  for (text, size, width, count) in [
    ("Daily goal", 28, 320 - 2 * 112, 2), ("74", 28, 96, 1),
    ("", 40, 160, 0), ("Daily goal", 40, 160, 2), ("Daily goal", 40, 240, 1),
    ("Daily မြန်မာ", 40, 130, 2),
  ] {
    paragraph.strut.size = Float(size)
    let bytes = Array(text.utf8)
    var run = ExactSceneMeasureRun()
    run.text_count = UInt32(bytes.count)
    run.style.size = paragraph.strut.size
    let view = SceneTextView(frame: NSRect(x: 0, y: 0, width: width, height: 140))
    view.wantsLayer = true
    for height: CGFloat? in [nil, 56] {
      paragraph.strut.line_height_set = height == nil ? 0 : 1
      paragraph.strut.line_height = Float(height ?? 0)
      var result = ExactSceneMetrics(width: -1, height: -1, baseline: -1)
      measureStyledTextMac(&run, 1, &paragraph, bytes, bytes.count, Float(width), &result)
      if text.isEmpty {
        precondition(result.width == 0 && result.height == 0 && result.baseline == 0)
        continue
      }
      view.configure(
        text: text, font: .systemFont(ofSize: CGFloat(size)), lightInk: 0, darkInk: 0,
        hasInk: false,
        alignment: .center, decoration: 0, spacing: 0, lineHeight: height, clamp: 0,
        ellipsis: false, whitespace: 0)
      let label = view.label!
      view.setFrameSize(NSSize(width: CGFloat(width), height: CGFloat(result.height)))
      let (lines, origins) = view.textLines(label, view.readerText(label))
      precondition(origins.count == count)
      let top = 180 - 20 - CGFloat(result.height)
      let last = top + origins.last!.y
      precondition(abs(last - rule) < 0.01, "\(text) ends at \(last), rule at \(rule)")
      precondition(abs(CGFloat(result.baseline) - origins.first!.y) < 0.01)
      view.applyTextBox(ExactSceneTextStyle(trim: paragraph.trim, edge: paragraph.edge))
      view.updateLayer()
      let ink = view.trimInk!
      let depth = -CTLineGetImageBounds(lines[count - 1], nil).minY
      precondition(ink.contents != nil && ink.frame.height >= view.bounds.height + depth)
      view.applyTextBox(nil)
      view.updateLayer()
      precondition(ink.superlayer == nil && view.layer?.contents != nil)
    }
  }
}

@MainActor
private func checkIdleLayerParity() {
  _ = NSApplication.shared
  checkAlphabeticEnd()
  let rect = NSRect(x: 0, y: 0, width: 640, height: 240)
  let window = ParityWindow(
    contentRect: rect, styleMask: .borderless, backing: .buffered, defer: false)
  window.colorSpace = .sRGB
  let host = SessionView(frame: rect)
  host.wantsLayer = true
  window.contentView = host

  let panel = SceneBoxView(nodeId: 1, frame: rect)
  panel.isFocusableNode = true
  host.addSubview(panel)
  host.views[1] = panel

  let font = host.font
  let label = SceneTextView(frame: NSRect(x: 0, y: 0, width: 520, height: 24))
  label.configure(
    text: "Inbox #42", font: font, lightInk: 0x1122_33ff, darkInk: 0xeeff_ddff, hasInk: true,
    alignment: .natural, decoration: 0, spacing: 0, lineHeight: 24, clamp: 1, ellipsis: true,
    whitespace: 0)
  panel.addSubview(label)

  let unicodeLabel = SceneTextView(frame: NSRect(x: 0, y: 28, width: 520, height: 24))
  unicodeLabel.configure(
    text: "Status ✓", font: font, lightInk: 0x1122_33ff, darkInk: 0xeeff_ddff, hasInk: true,
    alignment: .natural, decoration: 0, spacing: 0, lineHeight: 24, clamp: 1, ellipsis: false,
    whitespace: 0)
  panel.addSubview(unicodeLabel)

  let wrapped = "Incoming Correspondence"
  let wrappedLabel = SceneTextView(frame: NSRect(x: 0, y: 156, width: 140, height: 40))
  wrappedLabel.configure(
    text: wrapped, font: font, lightInk: 0x1122_33ff,
    darkInk: 0xeeff_ddff, hasInk: true, alignment: .natural, decoration: 0, spacing: 0,
    lineHeight: 20, clamp: 2, ellipsis: true, whitespace: 0)
  panel.addSubview(wrappedLabel)

  let padded = SceneTextView(frame: NSRect(x: 0, y: 0, width: 240, height: 64))
  func origins(_ insets: NSEdgeInsets, painted: Bool) -> [CGPoint] {
    padded.configure(
      text: wrapped, font: font, lightInk: 0, darkInk: 0, hasInk: false,
      alignment: .left, decoration: 0, spacing: 0, lineHeight: 20, clamp: 0, ellipsis: false,
      whitespace: 0, paint: painted ? ExactScenePaint() : nil, insets: insets)
    let value = padded.label!
    return padded.textLines(value, padded.readerText(value)).1
  }
  let plain = origins(NSEdgeInsets(), painted: false)
  let edges = NSEdgeInsets(top: 7, left: 16, bottom: 3, right: 84)
  let reference = wrappedLabel.label!
  let expected = wrappedLabel.textLines(reference, wrappedLabel.readerText(reference)).1.map {
    CGPoint(x: $0.x + edges.left, y: $0.y + edges.top)
  }
  precondition(plain.count == 1 && expected.count == 2)
  precondition(origins(edges, painted: false) == expected, "text ignored its content box")
  precondition(origins(edges, painted: true) == expected, "paint moved padded text")
  precondition(origins(NSEdgeInsets(), painted: false) == plain, "text kept stale insets")

  let glyph = MacGlyphTextView(frame: NSRect(x: 0, y: 56, width: 520, height: 24))
  let wire = makeWire("Tier-2 shaped label", font: font)
  glyph.apply(wire: wire, lightInk: 0x1122_33ff, darkInk: 0xeeff_ddff, hasInk: true, host: host)
  panel.addSubview(glyph)
  precondition(glyph.wantsUpdateLayer, "MacGlyphTextView must use wantsUpdateLayer")

  let store = MacVectorStore()
  store.installParityIcon()
  let icon = SceneVectorView(frame: NSRect(x: 0, y: 88, width: 20, height: 20))
  icon.configure(
    site: 1, store: store, currentLight: 0x2244_88ff, currentDark: 0x88aa_ffff, hasCurrent: false,
    label: "Status icon"
  ) { _, _, _ in nil }
  panel.addSubview(icon)

  let paintlessBox = SceneBoxView(nodeId: 3, frame: NSRect(x: 0, y: 120, width: 120, height: 32))
  let emptyRounded = ExactScenePaint(
    top_left_x: 8, top_left_y: 8, top_right_x: 8, top_right_y: 8,
    bottom_right_x: 8, bottom_right_y: 8, bottom_left_x: 8, bottom_left_y: 8)
  paintlessBox.paint = emptyRounded
  panel.addSubview(paintlessBox)
  paintlessBox.updateLayer()
  precondition(
    paintlessBox.layer?.sublayers?.isEmpty != false,
    "paintless rounded box allocated an empty fillLayer")

  // The last glyph can extend past its advance even when no text follows it.
  var slant = CGAffineTransform(a: 1, b: 0, c: 1.3, d: 1, tx: 0, ty: 0)
  host.font = CTFontCreateCopyWithAttributes(font, 48, &slant, nil)
  let overhang = MacGlyphTextView(frame: NSMakeRect(0, 0, 240, 100))
  panel.addSubview(overhang)
  overhang.apply(
    wire: makeWire("K", font: host.font), lightInk: 0, darkInk: 0, hasInk: false, host: host)
  let srgb = NSColorSpace.sRGB.cgColorSpace!
  final class FocusMask: SceneControlView {
    override func draw(_ dirtyRect: NSRect) { drawFocusRingMask() }
  }
  let mask = FocusMask(nodeId: 4, frame: NSMakeRect(0, 0, 16, 16))
  mask.paint = emptyRounded
  let rgba = pixels(mask, scale: 2, space: srgb, direct: true)
  func alpha(_ x: Int, _ y: Int) -> UInt8 { rgba[(y * 32 + x) * 4 + 3] }
  precondition(alpha(3, 3) == 0 && alpha(16, 3) == 255, "expected a circular focus mask")
  for scale: CGFloat in [1, 2] {
    window.scale = scale
    overhang.updateLayer()
    let full = pixels(overhang, scale: scale, space: srgb, direct: true)
    precondition(full.contains { $0 != 0 })
    precondition(pixels(overhang, scale: scale, space: srgb) == full, "clipped overhang")
  }
  overhang.removeFromSuperview()
  host.font = font

  for profile: NSColorSpace in [.sRGB, .displayP3] {
    window.colorSpace = profile
    let space = profile.cgColorSpace!
    for scale: CGFloat in [1, 2] {
      window.scale = scale
      for v: NSView in [label, unicodeLabel, wrappedLabel, glyph, icon] {
        v.viewDidChangeBackingProperties()
      }
      for name: NSAppearance.Name in [.aqua, .darkAqua] {
        host.appearance = NSAppearance(named: name)
        label.updateLayer()
        unicodeLabel.updateLayer()
        wrappedLabel.updateLayer()
        glyph.updateLayer()
        icon.repaint()

        let fullW = Int(ceil(520 * scale))
        let labelImg = label.layer!.contents as! CGImage
        let unicodeImg = unicodeLabel.layer!.contents as! CGImage
        let wrappedImg = wrappedLabel.layer!.contents as! CGImage
        let glyphImg = glyph.layer!.contents as! CGImage

        precondition(labelImg.colorSpace == space, "SceneTextView missed window colorSpace")
        precondition(glyphImg.colorSpace == space, "MacGlyphTextView missed window colorSpace")
        precondition(labelImg.width < fullW / 2, "short ASCII SceneTextView was not width-cropped")
        precondition(unicodeImg.width == fullW, "non-ASCII SceneTextView must preserve full width")
        precondition(
          wrappedImg.width < Int(ceil(wrappedLabel.bounds.width * scale)),
          "wrapped ASCII was not cropped")
        precondition(glyphImg.width < fullW / 2, "short MacGlyphTextView was not width-cropped")

        let inkHex: UInt32 = name == .darkAqua ? 0xeeff_ddff : 0x1122_33ff
        let labelLayerRGBA = pixels(label, scale: scale, space: space)
        let labelRefRGBA = renderUncroppedTextRGBA(
          "Inbox #42", font: font, ink: inkHex, lineHeight: 24, bounds: label.bounds, scale: scale,
          space: space, expectedLines: 1)
        precondition(labelLayerRGBA.contains { $0 != 0 }, "empty SceneTextView render")
        precondition(labelLayerRGBA == labelRefRGBA, "cropped SceneTextView RGBA mismatch")

        let wrappedLayerRGBA = pixels(wrappedLabel, scale: scale, space: space)
        let wrappedRefRGBA = renderUncroppedTextRGBA(
          wrapped, font: font, ink: inkHex, lineHeight: 20,
          bounds: wrappedLabel.bounds, scale: scale, space: space, expectedLines: 2)
        precondition(wrappedLayerRGBA == wrappedRefRGBA, "wrapped SceneTextView RGBA mismatch")

        let layerPixels = pixels(glyph, scale: scale, space: space)
        let directPixels = pixels(glyph, scale: scale, space: space, direct: true)
        precondition(layerPixels.contains { $0 != 0 }, "empty MacGlyphTextView render")
        precondition(layerPixels == directPixels, "MacGlyphTextView layer/draw RGBA mismatch")

        glyph.selectAll(nil)
        glyph.updateLayer()
        precondition((glyph.layer!.contents as! CGImage).width == fullW)
        let selLayer = pixels(glyph, scale: scale, space: space)
        let selDirect = pixels(glyph, scale: scale, space: space, direct: true)
        precondition(selLayer != layerPixels, "selection highlight missing")
        precondition(selLayer == selDirect, "selected MacGlyphTextView layer/draw RGBA mismatch")
        glyph.resetForRecycle(keeping: wire)
        glyph.updateLayer()
      }
    }
  }

  window.colorSpace = .sRGB
  window.scale = 2
  host.appearance = NSAppearance(named: .aqua)
  for v: NSView in [label, unicodeLabel, glyph, icon] { v.viewDidChangeBackingProperties() }
  label.updateLayer()
  glyph.updateLayer()
  icon.repaint()

  let button = MacButtonFace(frame: NSMakeRect(0, 180, 96, 32))
  button.cell.title = "Show"
  panel.addSubview(button)
  button.updateLayer()
  let buttonBefore = pixels(button, scale: 2, space: srgb)
  precondition(buttonBefore.contains { $0 != 0 })
  let labelBefore = pixels(label, scale: 2, space: srgb)
  let glyphBefore = pixels(glyph, scale: 2, space: srgb)
  let iconBefore = pixels(icon, scale: 2, space: srgb)
  precondition(labelBefore.contains { $0 != 0 } && glyphBefore.contains { $0 != 0 })
  precondition(iconBefore.contains { $0 != 0 })
  precondition(panel.canBecomeKeyView && window.makeFirstResponder(panel))

  panel.isHidden = true
  precondition(label.layer?.contents == nil && glyph.layer?.contents == nil)
  // Snapshot capture can request layer updates under a hidden panel.
  button.updateLayer()
  precondition(button.layer?.contents == nil && button.bitmap == nil, "hidden button kept bitmap")
  label.updateLayer()
  glyph.updateLayer()
  icon.repaint()
  precondition(label.layer?.contents == nil && label.bitmap == nil, "hidden label kept bitmap")
  precondition(glyph.layer?.contents == nil && glyph.bitmap == nil, "hidden glyph kept bitmap")
  precondition(
    icon.layer?.contents == nil && icon.layer?.sublayers?.isEmpty != false,
    "hidden vector kept backing")
  precondition(!panel.canBecomeKeyView, "hidden box remained focusable")
  precondition(
    label.accessibilityLabel() == "Inbox #42" && label.accessibilityRole() == .staticText)
  precondition(glyph.accessibilityLabel() == "Tier-2 shaped label" && !glyph.decodedLines.isEmpty)
  precondition(!label.acceptsFirstResponder && !glyph.acceptsFirstResponder)

  let lateLabel = SceneTextView(frame: NSRect(x: 0, y: 160, width: 300, height: 22))
  lateLabel.configure(
    text: "Born hidden", font: font, lightInk: 0x1111_11ff, darkInk: 0xeeee_eeff, hasInk: true,
    alignment: .natural, decoration: 0, spacing: 0, lineHeight: 22, clamp: 1, ellipsis: false,
    whitespace: 0)
  panel.addSubview(lateLabel)
  lateLabel.updateLayer()
  precondition(lateLabel.layer?.contents == nil, "view inside hidden panel allocated bitmap")

  panel.isHidden = false
  precondition(label.layer!.needsDisplay() && glyph.layer!.needsDisplay())
  precondition(lateLabel.layer!.needsDisplay())
  label.updateLayer()
  glyph.updateLayer()
  lateLabel.updateLayer()
  button.updateLayer()
  precondition(pixels(button, scale: 2, space: srgb) == buttonBefore, "button hide/show diff")
  precondition(pixels(label, scale: 2, space: srgb) == labelBefore, "label hide/show diff")
  precondition(pixels(glyph, scale: 2, space: srgb) == glyphBefore, "glyph hide/show diff")
  precondition(pixels(icon, scale: 2, space: srgb) == iconBefore, "vector hide/show diff")
  precondition(lateLabel.layer?.contents != nil, "late hidden label failed to draw on unhide")
  precondition(panel.canBecomeKeyView && window.makeFirstResponder(panel))

  // A zero-sized view can miss the display pass entirely.
  for view: NSView in [label, glyph, icon] {
    let size = view.frame.size
    view.setFrameSize(.zero)
    view.layout()
    if let text = view as? SceneBitmapView {
      precondition(
        text.layer?.contents == nil && text.bitmap == nil, "collapsed text kept bitmap")
    } else {
      precondition(
        icon.layer?.contents == nil && icon.layer?.sublayers?.isEmpty != false,
        "collapsed vector kept shapes")
    }
    view.setFrameSize(size)
    view.layout()
    view.displayIfNeeded()
  }
  CATransaction.flush()
  precondition(pixels(label, scale: 2, space: srgb) == labelBefore)
  precondition(pixels(glyph, scale: 2, space: srgb) == glyphBefore)
  precondition(pixels(icon, scale: 2, space: srgb) == iconBefore)
}

MainActor.assumeIsolated {
  checkIdleLayerParity()
}
