import CoreGraphics
import CoreText
import Foundation
import os

/// Premultiplied sRGB color record for pure off-main painting (zero UIKit types).
public struct RowRasterRGBA: Hashable, Sendable {
  public let r, g, b, a: CGFloat
  public init(r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat = 1) {
    (self.r, self.g, self.b, self.a) = (r, g, b, a)
  }
}

/// Content scaling mode for pre-decoded `.image` items inside `RowRasterSnapshot`.
public enum RowRasterImageContentMode: Int, Equatable, Sendable {
  case fill = 0
  case aspectFit = 1
  case aspectFill = 2
}

/// Per-side CSS border specification (`LLP 1250.002` D1).
public struct RowRasterBorderSide: Equatable, Sendable {
  public let width: CGFloat
  public let color: RowRasterRGBA?
  public init(width: CGFloat = 0, color: RowRasterRGBA? = nil) {
    (self.width, self.color) = (width, color)
  }
}

/// Styled typography attributes captured from `Table::TextStyle` (`LLP 1250.002` D1).
public struct RowRasterTextStyle: Equatable, Sendable {
  public let weight, clamp: UInt32
  public let italic, ellipsis, tabularNums, rtl, monospace: Bool
  /// CSS `WhiteSpace` enum ordinal matching `kernel/tables/schema.json`:
  /// `0 = normal`, `1 = pre-wrap`, `2 = nowrap`, `3 = pre-line`, `4 = pre`.
  public let alignment, whiteSpace: UInt8
  public let lineHeight: CGFloat?

  public init(
    weight: UInt32 = 0, italic: Bool = false, alignment: UInt8 = 0, clamp: UInt32 = 0,
    ellipsis: Bool = false, tabularNums: Bool = false, lineHeight: CGFloat? = nil,
    rtl: Bool = false, monospace: Bool = false, whiteSpace: UInt8 = 0
  ) {
    (self.weight, self.italic, self.alignment, self.clamp, self.ellipsis) = (
      weight, italic, alignment, clamp, ellipsis
    )
    (self.tabularNums, self.lineHeight, self.rtl, self.monospace, self.whiteSpace) = (
      tabularNums, lineHeight, rtl, monospace, whiteSpace
    )
  }
}

/// Draw item inside an immutable `RowRasterSnapshot`.
public enum RowRasterDrawItem: Sendable {
  case box(
    rect: CGRect, fill: RowRasterRGBA?, borderColor: RowRasterRGBA?, borderWidth: CGFloat,
    cornerRadius: CGFloat)
  case styledBox(
    rect: CGRect, fill: RowRasterRGBA?, top: RowRasterBorderSide, right: RowRasterBorderSide,
    bottom: RowRasterBorderSide, left: RowRasterBorderSide, cornerRadius: CGFloat)
  case text(rect: CGRect, text: String, fontSize: CGFloat, bold: Bool, color: RowRasterRGBA)
  case styledText(
    rect: CGRect, text: String, fontSize: CGFloat, style: RowRasterTextStyle, color: RowRasterRGBA)
  case image(
    rect: CGRect, cgImage: CGImage, cornerRadius: CGFloat, contentMode: RowRasterImageContentMode)
  case pushClip(rect: CGRect, cornerRadius: CGFloat)
  case popClip
}

/// Immutable, `Sendable` snapshot captured on main from committed scene data (LLP 1238.000 D1).
public struct RowRasterSnapshot: Sendable {
  public let key: RowRasterKey
  public let sizePt: CGSize
  public let scale: CGFloat
  public let isOpaque: Bool
  public let items: [RowRasterDrawItem]

  public init(
    key: RowRasterKey, sizePt: CGSize, scale: CGFloat, isOpaque: Bool, items: [RowRasterDrawItem]
  ) {
    (self.key, self.sizePt, self.scale, self.isOpaque, self.items) = (
      key, sizePt, scale, isOpaque, items
    )
  }
}

/// Immutable Core Text attributes shared by a session’s raster workers.
public final class RowRasterRenderCache: @unchecked Sendable {
  fileprivate struct FontKey: Hashable {
    let sizeBits: UInt
    let weight: UInt32
    let flags: UInt8
    init(size: CGFloat, style: RowRasterTextStyle) {
      sizeBits = size.bitPattern
      weight = style.weight
      flags = (style.italic ? 1 : 0) | (style.tabularNums ? 2 : 0) | (style.monospace ? 4 : 0)
    }
  }

  fileprivate struct SingleLineKey: Hashable {
    let font: FontKey
    let color: RowRasterRGBA
  }

  fileprivate struct ParagraphKey: Hashable {
    let alignment: UInt8
    let rtl: Bool
    let lineHeightBits: UInt?
    init(_ style: RowRasterTextStyle) {
      alignment = style.alignment
      rtl = style.rtl
      lineHeightBits = style.lineHeight?.bitPattern
    }
  }

  fileprivate struct MultiLineKey: Hashable {
    let single: SingleLineKey
    let para: ParagraphKey
  }

  fileprivate struct FontEntry {
    let font: CTFont
    let ascent, descent, naturalLineH: CGFloat
    init(_ font: CTFont) {
      self.font = font
      ascent = CTFontGetAscent(font)
      descent = CTFontGetDescent(font)
      naturalLineH = ceil(ascent + descent + CTFontGetLeading(font))
    }
  }

  fileprivate typealias SingleLineResolved = (font: FontEntry, color: CGColor?, attrs: CFDictionary)

  private struct CacheState {
    var fonts: [FontKey: FontEntry] = [:]
    var colors: [RowRasterRGBA: CGColor] = [:]
    var singleLines: [SingleLineKey: SingleLineResolved] = [:]
    var multiAttrs: [MultiLineKey: CFDictionary] = [:]
    var paragraphs: [ParagraphKey: CTParagraphStyle] = [:]
  }

  public let colorSpace: CGColorSpace =
    CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
  private let state = OSAllocatedUnfairLock(initialState: CacheState())

  public init() {}

  private func cached<K: Hashable, V>(
    _ kp: WritableKeyPath<CacheState, [K: V]>, key: K, limit: Int, build: () -> V?
  ) -> V? {
    if let hit = state.withLock({ $0[keyPath: kp][key] }) { return hit }
    guard let value = build() else { return nil }
    state.withLock { s in
      if s[keyPath: kp].count >= limit { s[keyPath: kp].removeAll(keepingCapacity: true) }
      s[keyPath: kp][key] = value
    }
    return value
  }

  public func font(size: CGFloat, style: RowRasterTextStyle) -> CTFont? {
    fontEntry(size: size, style: style)?.font
  }

  fileprivate func fontEntry(size: CGFloat, style: RowRasterTextStyle) -> FontEntry? {
    cached(\.fonts, key: FontKey(size: size, style: style), limit: 256) {
      RowRasterPainter.buildCTFont(size: size, style: style).map(FontEntry.init)
    }
  }

  fileprivate func cgColor(for rgba: RowRasterRGBA) -> CGColor? {
    cached(\.colors, key: rgba, limit: 128) {
      RowRasterPainter.makeCGColor(rgba, colorSpace: colorSpace)
    }
  }

  fileprivate func singleLine(
    key sk: SingleLineKey, size: CGFloat, style: RowRasterTextStyle
  ) -> SingleLineResolved? {
    // A paragraph can reuse this color after the independent fill cache evicts it.
    cached(\.singleLines, key: sk, limit: 256) {
      guard let entry = fontEntry(size: size, style: style) else { return nil }
      let color = cgColor(for: sk.color)
      let attrs = RowRasterPainter.makeAttributes(font: entry.font, color: color, paragraph: nil)
      return (entry, color, attrs)
    }
  }

  fileprivate func multiLineAttrs(
    singleKey: SingleLineKey, resolved: SingleLineResolved, style: RowRasterTextStyle
  ) -> CFDictionary {
    let pk = ParagraphKey(style)
    return cached(\.multiAttrs, key: MultiLineKey(single: singleKey, para: pk), limit: 256) {
      let para = cached(\.paragraphs, key: pk, limit: 64) {
        RowRasterPainter.buildParagraphStyle(style)
      }!
      return RowRasterPainter.makeAttributes(
        font: resolved.font.font, color: resolved.color, paragraph: para)
    }!
  }

  public func clear() {
    state.withLock { $0 = CacheState() }
  }
}

/// Pure off-main CoreGraphics + CoreText tile painter (zero UIKit calls, LLP 1238.000 D2, LLP 1250.002 D1).
public enum RowRasterPainter {
  private struct LocalScratch {
    var lastColorRGBA: RowRasterRGBA?
    var lastCGColor: CGColor?
    var lastSingleKey: RowRasterRenderCache.SingleLineKey?
    var lastSingleResolved: RowRasterRenderCache.SingleLineResolved?
    var ellipsis: CTLine?
  }

  fileprivate static func makeCGColor(_ c: RowRasterRGBA, colorSpace: CGColorSpace) -> CGColor? {
    CGColor(colorSpace: colorSpace, components: [c.r, c.g, c.b, c.a])
  }

  fileprivate static func makeAttributes(
    font: CTFont, color: CGColor?, paragraph: CTParagraphStyle?
  ) -> CFDictionary {
    var attrs: [CFString: Any] = [kCTFontAttributeName: font]
    if let color { attrs[kCTForegroundColorAttributeName] = color }
    if let paragraph { attrs[kCTParagraphStyleAttributeName] = paragraph }
    return attrs as CFDictionary
  }

  private static func resolveColor(
    _ rgba: RowRasterRGBA, colorSpace: CGColorSpace, cache: RowRasterRenderCache?,
    scratch: inout LocalScratch
  ) -> CGColor? {
    if scratch.lastColorRGBA == rgba, let hit = scratch.lastCGColor { return hit }
    let cg = cache?.cgColor(for: rgba) ?? makeCGColor(rgba, colorSpace: colorSpace)
    if let cg {
      scratch.lastColorRGBA = rgba
      scratch.lastCGColor = cg
    }
    return cg
  }

  public static func render(_ snapshot: RowRasterSnapshot, cache: RowRasterRenderCache? = nil)
    -> CGImage?
  {
    let widthPx = Int(snapshot.key.widthPx)
    let heightPx = Int(snapshot.key.heightPx)
    guard widthPx > 0, heightPx > 0, snapshot.scale > 0, snapshot.key.alignedByteCount != nil else {
      return nil
    }
    let bytesPerRow = ((widthPx * 4) + 15) & ~15
    let colorSpace =
      cache?.colorSpace ?? CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
    // Native Apple GPU BGRA8 / BGRX8 format (zero CoreAnimation swizzle copy on upload, LLP 1250.002 D1).
    let alphaInfo: CGImageAlphaInfo = snapshot.isOpaque ? .noneSkipFirst : .premultipliedFirst
    let bitmapInfo = CGBitmapInfo.byteOrder32Little.rawValue | alphaInfo.rawValue
    guard
      let context = CGContext(
        data: nil, width: widthPx, height: heightPx, bitsPerComponent: 8, bytesPerRow: bytesPerRow,
        space: colorSpace, bitmapInfo: bitmapInfo)
    else { return nil }
    if !snapshot.isOpaque {
      context.clear(CGRect(x: 0, y: 0, width: widthPx, height: heightPx))
    }
    // Flip into top-left point coordinates for boxes.
    context.saveGState()
    context.translateBy(x: 0, y: CGFloat(heightPx))
    context.scaleBy(x: snapshot.scale, y: -snapshot.scale)

    var scratch = LocalScratch()
    var clipDepth = 0
    for item in snapshot.items {
      switch item {
      case .box(let rect, let fill, let borderColor, let borderWidth, let cornerRadius):
        let side = RowRasterBorderSide(width: borderWidth, color: borderColor)
        drawStyledBox(
          in: context, rect: rect, fill: fill, top: side, right: side, bottom: side, left: side,
          cornerRadius: cornerRadius, colorSpace: colorSpace, cache: cache, scratch: &scratch)
      case .styledBox(let rect, let fill, let top, let right, let bottom, let left, let radius):
        drawStyledBox(
          in: context, rect: rect, fill: fill, top: top, right: right, bottom: bottom, left: left,
          cornerRadius: radius, colorSpace: colorSpace, cache: cache, scratch: &scratch)
      case .text(let rect, let text, let fontSize, let bold, let color):
        guard !text.isEmpty, rect.width > 0, rect.height > 0, fontSize > 0 else { continue }
        let style = RowRasterTextStyle(weight: bold ? 600 : 0)
        drawStyledText(
          in: context, rect: rect, text: text, fontSize: fontSize, style: style, color: color,
          colorSpace: colorSpace, cache: cache, scratch: &scratch)
      case .styledText(let rect, let text, let fontSize, let style, let color):
        guard !text.isEmpty, rect.width > 0, rect.height > 0, fontSize > 0 else { continue }
        drawStyledText(
          in: context, rect: rect, text: text, fontSize: fontSize, style: style, color: color,
          colorSpace: colorSpace, cache: cache, scratch: &scratch)
      case .image(let rect, let cgImage, let cornerRadius, let contentMode):
        guard rect.width > 0, rect.height > 0, cgImage.width > 0, cgImage.height > 0 else {
          continue
        }
        drawImage(
          in: context, rect: rect, cgImage: cgImage, cornerRadius: cornerRadius,
          contentMode: contentMode)
      case .pushClip(let rect, let cornerRadius):
        context.saveGState()
        clipDepth += 1
        clipRect(rect, radius: cornerRadius, in: context)
      case .popClip:
        if clipDepth > 0 {
          context.restoreGState()
          clipDepth -= 1
        }
      }
    }
    while clipDepth > 0 {
      context.restoreGState()
      clipDepth -= 1
    }
    context.restoreGState()
    return context.makeImage()
  }

  @inline(__always)
  private static func clipRect(_ rect: CGRect, radius: CGFloat, in context: CGContext) {
    let r = min(max(0, radius), min(max(0, rect.width), max(0, rect.height)) * 0.5)
    if r > 0 {
      context.addPath(CGPath(roundedRect: rect, cornerWidth: r, cornerHeight: r, transform: nil))
      context.clip()
    } else {
      context.clip(to: rect)
    }
  }

  private static func setFill(
    _ rgba: RowRasterRGBA, in context: CGContext, colorSpace: CGColorSpace,
    cache: RowRasterRenderCache?, scratch: inout LocalScratch
  ) {
    if let cg = resolveColor(rgba, colorSpace: colorSpace, cache: cache, scratch: &scratch) {
      context.setFillColor(cg)
    } else {
      context.setFillColor(red: rgba.r, green: rgba.g, blue: rgba.b, alpha: rgba.a)
    }
  }

  private static func drawStyledBox(
    in context: CGContext, rect: CGRect, fill: RowRasterRGBA?, top: RowRasterBorderSide,
    right: RowRasterBorderSide, bottom: RowRasterBorderSide, left: RowRasterBorderSide,
    cornerRadius: CGFloat, colorSpace: CGColorSpace, cache: RowRasterRenderCache?,
    scratch: inout LocalScratch
  ) {
    guard rect.width > 0, rect.height > 0 else { return }
    let r = min(max(0, cornerRadius), min(rect.width, rect.height) * 0.5)
    let uniform = top == right && top == bottom && top == left
    var roundedPath: CGPath?
    if let fill, fill.a > 0 {
      setFill(fill, in: context, colorSpace: colorSpace, cache: cache, scratch: &scratch)
      if r > 0 {
        let path = CGPath(roundedRect: rect, cornerWidth: r, cornerHeight: r, transform: nil)
        roundedPath = path
        context.addPath(path)
        context.fillPath()
      } else {
        context.fill(rect)
      }
    }
    if uniform {
      if let bc = top.color, bc.a > 0, top.width > 0 {
        let bw = min(top.width, min(rect.width, rect.height) * 0.5)
        // Stroke the outline once so adjacent sides share fractional corner coverage.
        let inset = rect.insetBy(dx: bw * 0.5, dy: bw * 0.5)
        let ir = max(0, r - bw * 0.5)
        if let cg = resolveColor(bc, colorSpace: colorSpace, cache: cache, scratch: &scratch) {
          context.setStrokeColor(cg)
        } else {
          context.setStrokeColor(red: bc.r, green: bc.g, blue: bc.b, alpha: bc.a)
        }
        context.setLineWidth(bw)
        if ir > 0 {
          context.addPath(
            CGPath(roundedRect: inset, cornerWidth: ir, cornerHeight: ir, transform: nil))
        } else {
          context.addRect(inset)
        }
        context.strokePath()
      }
      return
    }
    // Apply one rounded mask to every side. Clipping each strip separately
    // changes corner coverage where the clip intersects the curve.
    if r > 0 {
      context.saveGState()
      context.addPath(
        roundedPath ?? CGPath(roundedRect: rect, cornerWidth: r, cornerHeight: r, transform: nil))
      context.clip()
    }
    func drawStrip(_ side: RowRasterBorderSide, _ strip: CGRect) {
      guard let bc = side.color, bc.a > 0, side.width > 0 else { return }
      setFill(bc, in: context, colorSpace: colorSpace, cache: cache, scratch: &scratch)
      context.fill(strip)
    }
    drawStrip(top, CGRect(x: rect.minX, y: rect.minY, width: rect.width, height: top.width))
    drawStrip(
      bottom,
      CGRect(x: rect.minX, y: rect.maxY - bottom.width, width: rect.width, height: bottom.width))
    drawStrip(left, CGRect(x: rect.minX, y: rect.minY, width: left.width, height: rect.height))
    drawStrip(
      right,
      CGRect(x: rect.maxX - right.width, y: rect.minY, width: right.width, height: rect.height))
    if r > 0 { context.restoreGState() }
  }

  private static let weightStops: [CGFloat] = [-0.8, -0.6, -0.4, 0.0, 0.23, 0.3, 0.4, 0.56, 0.62]

  fileprivate static func buildCTFont(size: CGFloat, style: RowRasterTextStyle) -> CTFont? {
    // Map CSS weight (100..900) to CoreText kCTFontWeightTrait (-0.8..0.62) matching Apple SF Pro.
    let weightTrait: CGFloat
    if style.weight == 0 || style.weight == 400 {
      weightTrait = 0.0
    } else {
      let p = min(8.0, max(0.0, CGFloat(style.weight) / 100.0 - 1.0))
      let lo = Int(p)
      let hi = min(8, lo + 1)
      weightTrait = weightStops[lo] + (weightStops[hi] - weightStops[lo]) * (p - CGFloat(lo))
    }
    let base =
      (style.monospace ? CTFontCreateUIFontForLanguage(.userFixedPitch, size, nil) : nil)
      ?? CTFontCreateUIFontForLanguage(.system, size, nil)
    guard let base else { return nil }
    if weightTrait == 0 && !style.italic && !style.tabularNums { return base }
    var traits: [CFString: Any] = [:]
    if weightTrait != 0 { traits[kCTFontWeightTrait] = weightTrait }
    if style.italic { traits[kCTFontSymbolicTrait] = CTFontSymbolicTraits.traitItalic.rawValue }
    var attrs: [CFString: Any] = traits.isEmpty ? [:] : [kCTFontTraitsAttribute: traits]
    if style.tabularNums {
      attrs[kCTFontFeatureSettingsAttribute] = [
        [kCTFontFeatureTypeIdentifierKey: 6, kCTFontFeatureSelectorIdentifierKey: 0]
          as [CFString: Any]
      ]
    }
    return CTFontCreateCopyWithAttributes(
      base, size, nil, CTFontDescriptorCreateWithAttributes(attrs as CFDictionary))
  }

  fileprivate static func buildParagraphStyle(_ style: RowRasterTextStyle) -> CTParagraphStyle {
    var ctAlign: CTTextAlignment
    switch style.alignment {
    case 1: ctAlign = .center
    case 2: ctAlign = .right
    case 3: ctAlign = .justified
    case 4: ctAlign = .left
    default: ctAlign = .natural
    }
    var baseDir: CTWritingDirection = style.rtl ? .rightToLeft : .natural
    var (minLH, maxLH): (CGFloat, CGFloat) = (style.lineHeight ?? 0, style.lineHeight ?? 0)
    return withUnsafePointer(to: &ctAlign) { alignPtr in
      withUnsafePointer(to: &baseDir) { dirPtr in
        withUnsafePointer(to: &minLH) { minPtr in
          withUnsafePointer(to: &maxLH) { maxPtr in
            var settings = [
              CTParagraphStyleSetting(
                spec: .alignment, valueSize: MemoryLayout<CTTextAlignment>.size, value: alignPtr),
              CTParagraphStyleSetting(
                spec: .baseWritingDirection, valueSize: MemoryLayout<CTWritingDirection>.size,
                value: dirPtr),
            ]
            if style.lineHeight != nil {
              let sz = MemoryLayout<CGFloat>.size
              settings.append(
                CTParagraphStyleSetting(spec: .minimumLineHeight, valueSize: sz, value: minPtr))
              settings.append(
                CTParagraphStyleSetting(spec: .maximumLineHeight, valueSize: sz, value: maxPtr))
            }
            return CTParagraphStyleCreate(settings, settings.count)
          }
        }
      }
    }
  }

  /// CSS `WhiteSpace` normalization matching `Typography.swift::paragraphText` and
  /// `CoreTextMeasure.swift::normalizeWhitespace` (`kernel/tables/schema.json`:
  /// `0 = normal`, `1 = pre-wrap`, `2 = nowrap`, `3 = pre-line`, `4 = pre`).
  private static func normalizeWhitespace(_ raw: String, whiteSpace: UInt8) -> String {
    guard !raw.isEmpty else { return raw }
    if whiteSpace == 1 || whiteSpace == 4 {
      guard raw.utf8.contains(0x0D) else { return raw }
      var out = ""
      out.reserveCapacity(raw.utf8.count)
      var prevCR = false
      for scalar in raw.unicodeScalars {
        if scalar == "\r" {
          out.append("\n")
          prevCR = true
        } else if scalar == "\n" && prevCR {
          prevCR = false
        } else {
          prevCR = false
          out.unicodeScalars.append(scalar)
        }
      }
      return out
    }
    let isPreLine = whiteSpace == 3
    var needsCollapse = false
    var prevSpace = true
    for b in raw.utf8 {
      if b == 0x20 || (isPreLine && b == 0x0A) {
        if prevSpace {
          needsCollapse = true
          break
        }
        prevSpace = true
      } else if b == 0x09 || b == 0x0A || b == 0x0C || b == 0x0D {
        needsCollapse = true
        break
      } else {
        prevSpace = false
      }
    }
    if !needsCollapse && !prevSpace { return raw }
    // Normalize CRLF/CR and collapse whitespace using Unicode scalars so Swift does not fuse
    // "\r\n" into a single grapheme cluster Character.
    var out = ""
    out.reserveCapacity(raw.utf8.count)
    var inSpace = false
    var prevWasCR = false
    for scalar in raw.unicodeScalars {
      if scalar == "\n" && prevWasCR {
        prevWasCR = false
        continue
      }
      if scalar == "\r" || scalar == "\n" {
        if isPreLine {
          if out.unicodeScalars.last == " " { out.unicodeScalars.removeLast() }
          out.append("\n")
          inSpace = true
        } else if !inSpace && !out.isEmpty {
          out.append(" ")
          inSpace = true
        }
        prevWasCR = scalar == "\r"
      } else if scalar == " " || scalar == "\t" || scalar == "\u{0C}" {
        prevWasCR = false
        if !inSpace && !out.isEmpty {
          out.append(" ")
          inSpace = true
        }
      } else {
        prevWasCR = false
        out.unicodeScalars.append(scalar)
        inSpace = false
      }
    }
    if out.unicodeScalars.last == " " { out.unicodeScalars.removeLast() }
    return out
  }

  @inline(__always)
  private static func horizontalOffset(
    style: RowRasterTextStyle, rectWidth: CGFloat, lineWidth: Double
  ) -> CGFloat {
    let dx: CGFloat
    switch style.alignment {
    case 1: dx = max(0, (rectWidth - CGFloat(lineWidth)) * 0.5)
    case 2: dx = max(0, rectWidth - CGFloat(lineWidth))
    case 4: dx = 0
    default: dx = style.rtl ? max(0, rectWidth - CGFloat(lineWidth)) : 0
    }
    return dx
  }

  private static func drawStyledText(
    in context: CGContext, rect: CGRect, text rawText: String, fontSize: CGFloat,
    style: RowRasterTextStyle, color: RowRasterRGBA, colorSpace: CGColorSpace,
    cache: RowRasterRenderCache?, scratch: inout LocalScratch
  ) {
    let text = normalizeWhitespace(rawText, whiteSpace: style.whiteSpace)
    guard !text.isEmpty else { return }
    let singleKey = RowRasterRenderCache.SingleLineKey(
      font: RowRasterRenderCache.FontKey(size: fontSize, style: style), color: color)
    let resolved: RowRasterRenderCache.SingleLineResolved
    if scratch.lastSingleKey == singleKey, let hit = scratch.lastSingleResolved {
      resolved = hit
    } else {
      if let hit = cache?.singleLine(key: singleKey, size: fontSize, style: style) {
        resolved = hit
      } else {
        guard let font = buildCTFont(size: fontSize, style: style) else { return }
        let cg = makeCGColor(color, colorSpace: colorSpace)
        let attrs = makeAttributes(font: font, color: cg, paragraph: nil)
        resolved = (RowRasterRenderCache.FontEntry(font), cg, attrs)
      }
      scratch.lastSingleKey = singleKey
      scratch.lastSingleResolved = resolved
      scratch.ellipsis = nil
    }

    func truncate(_ line: CTLine) -> CTLine? {
      // Keep layout objects local to the render even when workers share the same attributes.
      if scratch.ellipsis == nil {
        guard let token = CFAttributedStringCreate(nil, "…" as CFString, resolved.attrs) else {
          return nil
        }
        scratch.ellipsis = CTLineCreateWithAttributedString(token)
      }
      return CTLineCreateTruncatedLine(line, Double(rect.width), .end, scratch.ellipsis)
    }

    let font = resolved.font.font
    let ascent = resolved.font.ascent
    let descent = resolved.font.descent
    let naturalLineH = resolved.font.naturalLineH
    let isPre = style.whiteSpace == 4
    let isSingleLine =
      !text.utf8.contains(0x0A) && (style.clamp == 1 || isPre || rect.height <= naturalLineH * 1.45)

    let extraLeading = style.lineHeight.map { ($0 - ascent - descent) * 0.5 } ?? 0
    func drawLine(_ line: CTLine, width lineWidth: Double, baselineY: CGFloat) {
      let dx = horizontalOffset(style: style, rectWidth: rect.width, lineWidth: lineWidth)
      context.textMatrix = CGAffineTransform(
        a: 1, b: 0, c: 0, d: -1, tx: rect.minX + dx, ty: baselineY)
      CTLineDraw(line, context)
    }

    // Fast single-line CTLineDraw path (zero CTFramesetter allocation, LLP 1250.002 D1).
    if isSingleLine {
      guard
        let attributed = CFAttributedStringCreate(
          kCFAllocatorDefault, text as CFString, resolved.attrs)
      else { return }
      var line = CTLineCreateWithAttributedString(attributed)
      var lineWidth = CTLineGetTypographicBounds(line, nil, nil, nil)
      if style.ellipsis && lineWidth > rect.width + 0.5, let truncated = truncate(line) {
        line = truncated
        lineWidth = CTLineGetTypographicBounds(line, nil, nil, nil)
      }
      let baselineY = rect.minY + ascent + extraLeading
      // Typographic bounds omit glyph overhang and the offset from positive leading.
      context.saveGState()
      context.clip(to: rect)
      drawLine(line, width: lineWidth, baselineY: baselineY)
      context.restoreGState()
      return
    }

    // Multi-line `white-space: pre` (no soft wrapping; explicit `\n` breaks only, clipped to `rect`).
    if isPre {
      let stepH = style.lineHeight ?? naturalLineH
      let rawLines = text.split(separator: "\n", omittingEmptySubsequences: false)
      let maxLines = style.clamp > 0 ? min(Int(style.clamp), rawLines.count) : rawLines.count
      context.saveGState()
      context.clip(to: rect)
      for i in 0..<maxLines {
        let segment = String(rawLines[i])
        let hidesMoreLines =
          style.ellipsis && style.clamp > 0 && i == maxLines - 1 && rawLines.count > maxLines
        if segment.isEmpty && !hidesMoreLines { continue }
        guard
          let attributed = CFAttributedStringCreate(
            kCFAllocatorDefault, (segment.isEmpty ? "…" : segment) as CFString, resolved.attrs)
        else { continue }
        var line = CTLineCreateWithAttributedString(attributed)
        var lineWidth = CTLineGetTypographicBounds(line, nil, nil, nil)
        let truncatesWidth =
          style.ellipsis && style.clamp > 0 && i == maxLines - 1 && lineWidth > rect.width + 0.5
        if hidesMoreLines && !segment.isEmpty,
          let ellipAttr = CFAttributedStringCreate(
            kCFAllocatorDefault, (segment + "…") as CFString, resolved.attrs)
        {
          let ellipLine = CTLineCreateWithAttributedString(ellipAttr)
          let ellipWidth = CTLineGetTypographicBounds(ellipLine, nil, nil, nil)
          if ellipWidth <= rect.width + 0.5 {
            (line, lineWidth) = (ellipLine, ellipWidth)
          } else if let truncated = truncate(ellipLine) {
            line = truncated
            lineWidth = CTLineGetTypographicBounds(line, nil, nil, nil)
          }
        } else if truncatesWidth, let truncated = truncate(line) {
          line = truncated
          lineWidth = CTLineGetTypographicBounds(line, nil, nil, nil)
        }
        drawLine(
          line, width: lineWidth, baselineY: rect.minY + CGFloat(i) * stepH + ascent + extraLeading)
      }
      context.restoreGState()
      return
    }

    // Multi-line path with alignment, writing direction, optional line-clamp, and +4 pt height pad.
    let multiAttrs =
      cache?.multiLineAttrs(singleKey: singleKey, resolved: resolved, style: style)
      ?? makeAttributes(font: font, color: resolved.color, paragraph: buildParagraphStyle(style))
    guard
      let attributed = CFAttributedStringCreate(kCFAllocatorDefault, text as CFString, multiAttrs)
    else { return }
    let framesetter = CTFramesetterCreateWithAttributedString(attributed)
    let pad: CGFloat = 4.0
    let frameH = rect.height + pad
    let framePath = CGPath(
      rect: CGRect(x: 0, y: 0, width: rect.width, height: frameH), transform: nil)
    let frame = CTFramesetterCreateFrame(
      framesetter, CFRange(location: 0, length: 0), framePath, nil)
    context.saveGState()
    context.clip(to: rect)
    // CoreText frame space is bottom-left; align frame top (y=frameH) with rect.minY.
    context.translateBy(x: rect.minX, y: rect.minY + frameH)
    context.scaleBy(x: 1, y: -1)
    context.textMatrix = .identity
    let cfLines = CTFrameGetLines(frame)
    let lineCount = CFArrayGetCount(cfLines)
    let maxLines = style.clamp > 0 ? min(Int(style.clamp), lineCount) : lineCount
    if maxLines > 0 {
      withUnsafeTemporaryAllocation(of: CGPoint.self, capacity: maxLines) { origins in
        guard let base = origins.baseAddress else { return }
        CTFrameGetLineOrigins(frame, CFRange(location: 0, length: maxLines), base)
        for i in 0..<maxLines {
          var line = unsafeBitCast(CFArrayGetValueAtIndex(cfLines, i), to: CTLine.self)
          if style.ellipsis && style.clamp > 0 && i == maxLines - 1 && lineCount > maxLines {
            let range = CTLineGetStringRange(line)
            let restRange = CFRange(
              location: range.location,
              length: CFAttributedStringGetLength(attributed) - range.location
            )
            if let tailAttr = CFAttributedStringCreateWithSubstring(
              kCFAllocatorDefault, attributed, restRange),
              let truncated = truncate(CTLineCreateWithAttributedString(tailAttr))
            {
              line = truncated
            }
          }
          context.textPosition = base[i]
          CTLineDraw(line, context)
        }
      }
    }
    context.restoreGState()
  }

  private static func drawImage(
    in context: CGContext, rect: CGRect, cgImage: CGImage, cornerRadius: CGFloat,
    contentMode: RowRasterImageContentMode
  ) {
    let dest: CGRect
    if contentMode == .fill {
      dest = rect
    } else {
      let (srcW, srcH) = (CGFloat(cgImage.width), CGFloat(cgImage.height))
      let scale =
        contentMode == .aspectFit
        ? min(rect.width / srcW, rect.height / srcH) : max(rect.width / srcW, rect.height / srcH)
      let (w, h) = (srcW * scale, srcH * scale)
      dest = CGRect(
        x: rect.minX + (rect.width - w) * 0.5, y: rect.minY + (rect.height - h) * 0.5,
        width: w, height: h)
    }
    context.saveGState()
    clipRect(rect, radius: cornerRadius, in: context)
    // Flip locally back into upright CoreGraphics image space inside the top-left flipped context.
    context.translateBy(x: 0, y: dest.minY + dest.maxY)
    context.scaleBy(x: 1, y: -1)
    context.interpolationQuality = .low
    context.draw(cgImage, in: dest)
    context.restoreGState()
  }
}
