import AppKit
import CoreText
import Foundation

private let macFontWeights: [NSFont.Weight] = [
  .ultraLight, .thin, .light, .regular, .medium, .semibold, .bold, .heavy, .black,
]
private let macTabularNumberAttributes: [NSFontDescriptor.AttributeName: Any] = [
  .featureSettings: [
    [
      NSFontDescriptor.FeatureKey.typeIdentifier: kNumberSpacingType,
      .selectorIdentifier: kMonospacedNumbersSelector,
    ]
  ]
]

func macTextWeight(_ css: UInt32) -> NSFont.Weight {
  let clamped = min(8, max(0, CGFloat(css) / 100.0 - 1.0))
  let lo = Int(clamped)
  let hi = min(8, lo + 1)
  return NSFont.Weight(
    rawValue: macFontWeights[lo].rawValue
      + (macFontWeights[hi].rawValue - macFontWeights[lo].rawValue) * (clamped - CGFloat(lo)))
}

func resolveMacFont(
  size: CGFloat, weight: UInt32, slant: UInt32, numeric: UInt32, family: UInt32 = 0
) -> NSFont {
  let points = max(1, size)
  let w = weight == 0 ? NSFont.Weight.regular : macTextWeight(weight)
  var font =
    family == 5 || family == 6
    ? NSFont.monospacedSystemFont(ofSize: points, weight: w)
    : NSFont.systemFont(ofSize: points, weight: w)
  if family == 3 || family == 4 || family == 7,
    let desc = font.fontDescriptor.withDesign(family == 7 ? .rounded : .serif),
    let styled = NSFont(descriptor: desc, size: points)
  {
    font = styled
  }
  if slant != 0,
    let italic = NSFont(
      descriptor: font.fontDescriptor.withSymbolicTraits(
        font.fontDescriptor.symbolicTraits.union(.italic)), size: points)
  {
    font = italic
  }
  return macNumericFont(font, numeric)
}

func macNumericFont(_ font: NSFont, _ numeric: UInt32) -> NSFont {
  guard numeric == 1 else { return font }
  return NSFont(
    descriptor: font.fontDescriptor.addingAttributes(macTabularNumberAttributes),
    size: font.pointSize) ?? font
}

/// Plain text measurement callback used by `#![no_std]` minimal core products (`apps/hello`).
func measurePlainTextMac(
  _ bytes: UnsafePointer<UInt8>?, _ count: Int, _ size: Float, _ width: Float,
  _ out: UnsafeMutablePointer<ExactSceneMetrics>?
) {
  guard let out else { return }
  autoreleasepool {
    let text =
      bytes.map { String(decoding: UnsafeBufferPointer(start: $0, count: count), as: UTF8.self) }
      ?? ""
    let font = NSFont.systemFont(ofSize: CGFloat(max(1, size)))
    out.pointee = measureAttributedMac(
      NSAttributedString(string: text, attributes: [.font: font]),
      font: font, width: width, lineHeight: nil, clamp: 0)
  }
}

/// Session-free CoreText measurement helper for `ExactStyledMeasure` (`LLP 1252` D4).
func measureStyledTextMac(
  _ runs: UnsafePointer<ExactSceneMeasureRun>?, _ count: Int,
  _ paragraph: UnsafePointer<ExactSceneMeasureParagraph>?, _ bytes: UnsafePointer<UInt8>?,
  _ byteCount: Int, _ width: Float, _ out: UnsafeMutablePointer<ExactSceneMetrics>?
) {
  guard let runs, let paragraph, let bytes, let out else { return }
  autoreleasepool {
    let (runBuf, arena, p) = (
      UnsafeBufferPointer(start: runs, count: count),
      UnsafeBufferPointer(start: bytes, count: byteCount), paragraph.pointee
    )
    let lineHeight: CGFloat? = p.strut.line_height_set == 0 ? nil : CGFloat(p.strut.line_height)
    let clamp = macWhitespaceIsNowrap(p.whitespace) ? 1 : Int(p.clamp)
    let effectiveWidth = macWhitespaceWraps(p.whitespace) ? width : Float.infinity
    func runFont(_ run: ExactSceneMeasureRun) -> NSFont {
      let s = run.style
      return resolveMacCustomFont(nil, s.family, CGFloat(s.size), s.weight, s.slant, s.numeric)
        ?? resolveMacFont(
          size: CGFloat(s.size), weight: s.weight, slant: s.slant, numeric: s.numeric,
          family: s.family)
    }
    func runText(_ run: ExactSceneMeasureRun) -> String {
      let start = Int(run.text_offset)
      let end = start + Int(run.text_count)
      return end <= arena.count ? String(decoding: arena[start..<end], as: UTF8.self) : ""
    }
    if runBuf.count == 1 {
      let run = runBuf[0]
      let font = runFont(run)
      let text = normalizeMacWhitespace(runText(run), whitespace: p.whitespace)
      let attrs: CFDictionary =
        run.style.spacing == 0
        ? [kCTFontAttributeName: font] as CFDictionary
        : [kCTFontAttributeName: font, kCTKernAttributeName: CGFloat(run.style.spacing)]
          as CFDictionary
      let label = CFAttributedStringCreate(nil, text as CFString, attrs)!
      out.pointee =
        measureMacLabel(
          text, label as NSAttributedString, font: font, spacing: run.style.spacing,
          width: CGFloat(effectiveWidth), clamp: clamp, lineHeight: lineHeight,
          alphabetic: MacTextBox.endsAtBaseline(p)
        ).metrics
      return
    }
    let composed = NSMutableAttributedString()
    var leadFont = NSFont.systemFont(ofSize: CGFloat(max(1, p.strut.size)))
    let paragraphStyle = lineHeight.map(macParagraphStyle)
    for (idx, run) in runBuf.enumerated() {
      let font = runFont(run)
      if idx == 0 { leadFont = font }
      var attrs: [NSAttributedString.Key: Any] = [.font: font]
      if run.style.spacing != 0 { attrs[.kern] = CGFloat(run.style.spacing) }
      if let paragraphStyle { attrs[.paragraphStyle] = paragraphStyle }
      composed.append(NSAttributedString(string: runText(run), attributes: attrs))
    }
    out.pointee = measureAttributedMac(
      composed, font: leadFont, width: effectiveWidth, lineHeight: lineHeight, clamp: clamp)
  }
}

func normalizeMacWhitespace(_ input: String, whitespace: UInt32) -> String {
  if macWhitespaceIsPre(whitespace) {
    guard input.utf8.contains(13) else { return input }
    return input.replacingOccurrences(of: "\r\n", with: "\n")
      .replacingOccurrences(of: "\r", with: "\n")
  }
  return collapseWhitespace(input, preservingLines: macWhitespaceIsPreLine(whitespace))
}

func collapseWhitespace(_ input: String, preservingLines: Bool = false) -> String {
  if input.isEmpty { return input }
  // Already normalized labels can share their original UTF-8 storage.
  if input.utf8.withContiguousStorageIfAvailable({ bytes in
    var previous: UInt8 = 32
    for byte in bytes {
      if byte < 32 || (byte == 32 && previous == 32) { return false }
      previous = byte
    }
    return previous != 32
  }) == true {
    return input
  }
  func write(_ bytes: some Sequence<UInt8>, _ dst: UnsafeMutableBufferPointer<UInt8>) -> Int {
    var (n, pending, afterCR) = (0, false, false)
    for byte in bytes {
      if preservingLines && (byte == 10 || byte == 13) {
        if byte != 10 || !afterCR { (dst[n], n) = (10, n + 1) }
        pending = false
      } else if byte == 32 || byte == 9 || byte == 10 || byte == 12 || byte == 13 {
        pending = true
      } else {
        if pending && n > 0 && dst[n - 1] != 10 { (dst[n], n) = (32, n + 1) }
        (pending, dst[n], n) = (false, byte, n + 1)
      }
      afterCR = byte == 13
    }
    return n
  }
  return String(unsafeUninitializedCapacity: input.utf8.count) { dst in
    input.utf8.withContiguousStorageIfAvailable { write($0, dst) } ?? write(input.utf8, dst)
  }
}

// Core Text breaks on the Unicode newline set. Scan normalized UTF-8 so a long
// single line needs no Character iteration or conversion to UTF-16.
private func macNeedsTextFrame(_ text: String) -> Bool {
  text.utf8.withContiguousStorageIfAvailable { bytes in
    for i in bytes.indices {
      let b = bytes[i]
      if (9...13).contains(b)
        || (b == 0xC2 && i + 1 < bytes.count && bytes[i + 1] == 0x85)
        || (b == 0xE2 && i + 2 < bytes.count && bytes[i + 1] == 0x80
          && (bytes[i + 2] == 0xA8 || bytes[i + 2] == 0xA9))
      {
        return true
      }
    }
    return false
  } ?? (text.rangeOfCharacter(from: .newlines) != nil || text.utf8.contains(9))
}

func clampBaseline(_ value: CGFloat, height: Float) -> Float {
  Float(min(CGFloat(height), max(0, value)))
}

private func macCanPreview(_ length: Int, _ clamp: Int) -> Bool {
  clamp > 0 && length >= 128 * (clamp + 2)
}

private func macPreviewPrefix(_ text: NSAttributedString, width: CGFloat, clamp: Int)
  -> NSAttributedString?
{
  guard macCanPreview(text.length, clamp), width.isFinite, width > 0 else { return nil }
  // Estimate only how much to try. Core Text must still confirm overflow and direction.
  var units = 64
  if let font = text.attribute(.font, at: 0, effectiveRange: nil),
    CFGetTypeID(font as CFTypeRef) == CTFontGetTypeID()
  {
    let ems = width / max(1, CTFontGetSize(font as! CTFont))
    guard ems < CGFloat(text.length) else { return nil }
    units = max(units, Int(min(512, ceil(2.75 * ems))))
  }
  let budget = min(text.length / 2, units * (clamp + 2))
  let string = text.string as NSString
  // In a series of short paragraphs the visible lines and both context
  // lines can end well before the estimate. Leave one more break for overflow.
  var start = 0
  for count in 1...(clamp + 3) {
    let next = string.range(
      of: "\n", options: .literal, range: NSRange(location: start, length: budget - start))
    if next.location == NSNotFound { break }
    start = NSMaxRange(next)
    if count == clamp + 3 {
      return text.attributedSubstring(from: NSRange(location: 0, length: start))
    }
  }
  var end = string.range(
    of: " ", options: .backwards, range: NSRange(location: budget / 2, length: budget / 2)
  ).location
  if end == NSNotFound {
    // Some scripts allow line breaks between characters without any spaces.
    guard
      let tokens = CFStringTokenizerCreate(
        nil, string, CFRange(location: 0, length: string.length), kCFStringTokenizerUnitLineBreak,
        nil),
      !CFStringTokenizerGoToTokenAtIndex(tokens, budget).isEmpty
    else { return nil }
    end = CFStringTokenizerGetCurrentTokenRange(tokens).location
    guard end >= budget / 2, end <= budget else { return nil }
  }
  return text.attributedSubstring(from: NSRange(location: 0, length: end))
}

enum MacTextFit {
  case line(CTLine)
  case frame(CTFrame)
}

func macTextFit(
  _ text: NSAttributedString, width: CGFloat, clamp: Int, lineHeight: CGFloat?, spacing: Float = 0
) -> MacTextFit {
  // Keep short labels on CTLine. For longer paragraphs without a preview,
  // reuse the fit probe's shaping if the whole line overflows.
  if width.isFinite, width >= 1, clamp != 1, text.length >= 64, !macCanPreview(text.length, clamp) {
    let styled = macPreviewLineHeight(text, lineHeight)
    let setter = CTTypesetterCreateWithAttributedString(styled)
    let line = CTTypesetterCreateLine(setter, CFRange(location: 0, length: styled.length))
    if CTLineGetTypographicBounds(line, nil, nil, nil) <= width { return .line(line) }
    let frame = macLayoutFrame(
      styled, width: width, clamp: clamp, maximum: 1_000_000, typesetter: setter)
    return .frame(frame.0)
  }
  guard spacing == 0, clamp > 0, width.isFinite, width >= 1,
    let part = macPreviewPrefix(text, width: width, clamp: clamp)
  else { return .line(CTLineCreateWithAttributedString(text)) }

  // Only a multiline preview can reuse the frame for measurement.
  if clamp > 1,
    let (frame, _) = macPreviewLayout(
      macPreviewLineHeight(part, lineHeight), width: width, clamp: clamp, maximum: 100_000)
  {
    var advance: CGFloat = 0
    for line in CTFrameGetLines(frame) as! [CTLine] {
      advance +=
        CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
        - CTLineGetTrailingWhitespaceWidth(line)
      if advance > 2 * width { return .frame(frame) }
    }
  }

  // A prefix can rule out a fit. Only the full line may establish one.
  let line = CTLineCreateWithAttributedString(part)
  if macLineOverflows(line, width: width, text: part.string as NSString) { return .line(line) }
  return .line(CTLineCreateWithAttributedString(text))
}

private func macLineOverflows(_ line: CTLine, width: CGFloat, text: NSString) -> Bool {
  let advance = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
  return advance - CTLineGetTrailingWhitespaceWidth(line) > 2 * width
    && macStableSingleLine(line, text: text)
}

private func macParagraphStyle(_ height: CGFloat) -> NSMutableParagraphStyle {
  let style = NSMutableParagraphStyle()
  (style.minimumLineHeight, style.maximumLineHeight) = (height, height)
  return style
}

private func macPreviewLineHeight(_ text: NSAttributedString, _ height: CGFloat?)
  -> NSAttributedString
{
  guard let height else { return text }
  let styled = NSMutableAttributedString(attributedString: text)
  styled.addAttribute(
    .paragraphStyle, value: macParagraphStyle(height),
    range: NSRange(location: 0, length: text.length))
  return styled
}

// Read through the first hidden line so truncation can distinguish a fit from overflow.
// Grow the path for large fonts and line heights until Core Text has answered that question.
private func macLayoutFrame(
  _ part: NSAttributedString, width: CGFloat, clamp: Int, maximum: CGFloat,
  typesetter: CTTypesetter? = nil
) -> (CTFrame, CGFloat) {
  let setter =
    typesetter.map(CTFramesetterCreateWithTypesetter)
    ?? CTFramesetterCreateWithAttributedString(part)
  var height = clamp > 0 ? min(maximum, 32 * (CGFloat(clamp) + 1)) : maximum
  while true {
    let path = CGPath(rect: CGRect(x: 0, y: 0, width: width, height: height), transform: nil)
    let frame = CTFramesetterCreateFrame(setter, CFRange(location: 0, length: 0), path, nil)
    if height == maximum || CFArrayGetCount(CTFrameGetLines(frame)) > clamp
      || CTFrameGetVisibleStringRange(frame).length == part.length
    {
      return (frame, height)
    }
    height = min(maximum, height * 2)
  }
}

private func macPreviewLayout(
  _ part: NSAttributedString, width: CGFloat, clamp: Int, maximum: CGFloat,
  leadingClip: Bool = false
) -> (CTFrame, CGFloat)? {
  let trial = macLayoutFrame(part, width: width, clamp: clamp, maximum: maximum)
  let lines = CTFrameGetLines(trial.0) as! [CTLine]
  // A left-aligned clipped line needs horizontal context in place of hidden lines.
  if leadingClip, clamp == 1, lines.count == 1, let line = lines.first,
    macLineOverflows(line, width: width, text: part.string as NSString)
  {
    return trial
  }
  guard lines.count >= clamp + 2,
    lines.count > clamp + 2 || CTFrameGetVisibleStringRange(trial.0).length < part.length,
    macPreviewHasContext(lines, clamp: clamp, text: part.string as NSString)
  else { return nil }
  return trial
}

func macTextFrame(
  _ text: NSAttributedString, width: CGFloat, clamp: Int, maximum: CGFloat = 100_000,
  leadingClip: Bool = false
) -> (CTFrame, CGFloat) {
  // A framesetter shapes its entire input before seeing the path.
  if let part = macPreviewPrefix(text, width: width, clamp: clamp),
    let trial = macPreviewLayout(
      part, width: width, clamp: clamp, maximum: maximum, leadingClip: leadingClip)
  {
    return trial
  }
  return macLayoutFrame(text, width: width, clamp: clamp, maximum: maximum)
}

// A paragraph separator fixes the direction of everything before it. A soft
// wrap or line separator can still share direction with text beyond the cut.
private func macEndsParagraph(_ line: CTLine, in text: NSString) -> Bool {
  let range = CTLineGetStringRange(line)
  guard range.length > 0 else { return false }
  let last = text.character(at: range.location + range.length - 1)
  return last == 10 || last == 0x2029
}

private func macPreviewHasContext(_ lines: [CTLine], clamp: Int, text: NSString) -> Bool {
  if macStableDirection(lines[...], text: text) { return true }
  guard let end = lines.lastIndex(where: { macEndsParagraph($0, in: text) }) else { return false }
  return end >= clamp - 1 || macStableDirection(lines[(end + 1)...], text: text)
}

private func macStablePrefix(_ text: NSString, start: Int, end: Int) -> Bool {
  var (hasLetter, i) = (false, start)
  while i < end {
    let u = text.character(at: i)
    if u >= 128 { break }
    if (10...13).contains(u) { return false }
    if (65...90).contains(u) || (97...122).contains(u) { hasLetter = true }
    i += 1
  }
  if i == end { return hasLetter }
  let prefix = text.substring(with: NSRange(location: start, length: end - start))
  return prefix.rangeOfCharacter(from: .letters) != nil
    && prefix.rangeOfCharacter(from: .newlines) == nil
    && !prefix.unicodeScalars.contains(where: { $0.properties.isBidiControl })
}

private func macLineHasNoRTL(_ line: CTLine) -> Bool {
  let runs = CTLineGetGlyphRuns(line)
  return (0..<CFArrayGetCount(runs)).allSatisfy {
    !CTRunGetStatus(unsafeBitCast(CFArrayGetValueAtIndex(runs, $0), to: CTRun.self))
      .contains(.rightToLeft)
  }
}

private func macStableSingleLine(_ line: CTLine, text: NSString) -> Bool {
  let r = CTLineGetStringRange(line)
  return macStablePrefix(text, start: r.location, end: r.location + r.length)
    && macLineHasNoRTL(line)
}

// A later word can determine the direction of a neutral prefix. Keep the full text
// for unresolved directions, paragraph boundaries, explicit changes and RTL runs.
private func macStableDirection(_ lines: ArraySlice<CTLine>, text: NSString) -> Bool {
  guard let first = lines.first, let last = lines.last else { return false }
  let r = CTLineGetStringRange(last)
  return macStablePrefix(
    text, start: CTLineGetStringRange(first).location, end: r.location + r.length)
    && lines.allSatisfy(macLineHasNoRTL)
}

// Leave enough shaped text for AppKit to tighten the line and choose its own break.
// A complete paragraph needs no more advances to decide its last visible line.
func macTruncationEnd(_ lines: [CTLine], from first: Int, width: CGFloat, text: NSString) -> Int {
  let length = text.length
  guard lines.count >= first + 3 else { return length }
  var advance: CGFloat = 0
  var complete = false
  for i in first..<lines.count {
    let line = lines[i]
    complete = complete || macEndsParagraph(line, in: text)
    advance +=
      CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
      - CTLineGetTrailingWhitespaceWidth(line)
    if i >= first + 2 && (complete || advance >= 2 * width) {
      let range = CTLineGetStringRange(line)
      let end = range.location + range.length
      guard end < length else { return length }
      return complete || macStableDirection(lines[first...i], text: text) ? end : length
    }
  }
  return length
}

// Use the same half-leading for measurement, drawing and link fragments.
func macLineMetrics(_ line: CTLine, _ lineHeight: CGFloat?)
  -> (width: CGFloat, height: CGFloat, baseline: CGFloat)
{
  var (asc, desc, lead): (CGFloat, CGFloat, CGFloat) = (0, 0, 0)
  let width = CGFloat(CTLineGetTypographicBounds(line, &asc, &desc, &lead))
  let height = lineHeight ?? ceil(asc + desc + lead)
  return (width, height, asc + (lineHeight.map { ($0 - asc - desc) / 2 } ?? 0))
}

// A single clamped line may use the whole offer for AppKit tightening.
// Its height and baseline come from the visible glyphs, including fallback fonts.
func measureMacLabel(
  _ text: String, _ label: NSAttributedString, font: CTFont, spacing: Float, width: CGFloat,
  clamp: Int, lineHeight: CGFloat?, alphabetic: Bool = false
) -> (metrics: ExactSceneMetrics, singleLineAdvance: CGFloat?) {
  let mandatory = macNeedsTextFrame(text)
  let title = clamp == 1 && width.isFinite && width > 0 && !mandatory
  // A taller fallback face may appear only in the hidden tail. Go straight
  // to the frame for titles likely to use more than one glyph run.
  let mayNeedFallback =
    title
    && text.utf8.withContiguousStorageIfAvailable { $0.prefix(64).contains { $0 >= 128 } } == true
  if alphabetic && text.isEmpty { return (ExactSceneMetrics(), nil) }
  if !alphabetic && !mandatory && !mayNeedFallback {
    switch macTextFit(label, width: width, clamp: clamp, lineHeight: lineHeight, spacing: spacing) {
    case .frame(let frame):
      return (
        measureMacLines(frame, font: font, maxW: width, lineHeight: lineHeight, clamp: clamp), nil
      )
    case .line(let line):
      let (advance, height, base) = macLineMetrics(line, lineHeight)
      // Check the actual runs for later characters and gaps in a custom face.
      let fitsUnwrapped = width.isInfinite || advance <= width
      if fitsUnwrapped || (title && CFArrayGetCount(CTLineGetGlyphRuns(line)) == 1) {
        let h = Float(ceil(height))
        return (
          ExactSceneMetrics(
            width: Float(min(width, advance)), height: h, baseline: clampBaseline(base, height: h)),
          fitsUnwrapped && !macCanPreview(label.length, clamp) ? advance : nil
        )
      }
    }
  }
  return (
    measureAttributedMac(
      macPreviewLineHeight(label, lineHeight), font: font, width: Float(width),
      lineHeight: lineHeight, clamp: clamp, fillWrappedTitle: title, alphabetic: alphabetic),
    nil
  )
}

private func emptyMacMetrics(_ font: CTFont, _ lineHeight: CGFloat?) -> ExactSceneMetrics {
  let asc = CTFontGetAscent(font)
  let h = Float(ceil(lineHeight ?? (asc + CTFontGetDescent(font) + CTFontGetLeading(font))))
  return ExactSceneMetrics(width: 0, height: h, baseline: clampBaseline(asc, height: h))
}

private func measureAttributedMac(
  _ attributed: NSAttributedString, font: CTFont, width: Float, lineHeight: CGFloat?, clamp: Int,
  fillWrappedTitle: Bool = false, alphabetic: Bool = false
) -> ExactSceneMetrics {
  guard attributed.length > 0 else { return emptyMacMetrics(font, lineHeight) }
  let maxW: CGFloat = width.isFinite ? CGFloat(max(1, width)) : 1_000_000
  let (frame, height) = macTextFrame(attributed, width: maxW, clamp: clamp, maximum: 1_000_000)
  var result = measureMacLines(frame, font: font, maxW: maxW, lineHeight: lineHeight, clamp: clamp)
  if alphabetic { MacTextBox.trim(&result, frame, height, lineHeight, clamp) }
  if fillWrappedTitle && CFArrayGetCount(CTFrameGetLines(frame)) > 1 { result.width = width }
  return result
}

private func measureMacLines(
  _ frame: CTFrame, font: CTFont, maxW: CGFloat, lineHeight: CGFloat?, clamp: Int
) -> ExactSceneMetrics {
  let rawLines = CTFrameGetLines(frame)
  let lineCount = CFArrayGetCount(rawLines)
  guard lineCount > 0 else { return emptyMacMetrics(font, lineHeight) }
  var (maxLineW, totalH, firstBaseline): (CGFloat, CGFloat, CGFloat) = (0, 0, 0)
  for i in 0..<(clamp > 0 ? min(clamp, lineCount) : lineCount) {
    let metrics = macLineMetrics(
      unsafeBitCast(CFArrayGetValueAtIndex(rawLines, i), to: CTLine.self), lineHeight)
    (maxLineW, totalH) = (max(maxLineW, metrics.width), totalH + metrics.height)
    if i == 0 { firstBaseline = metrics.baseline }
  }
  let h = Float(ceil(totalH))
  return ExactSceneMetrics(
    width: Float(min(maxW, maxLineW)), height: h, baseline: clampBaseline(firstBaseline, height: h))
}

// Canonically equivalent spellings can have different glyphs and edit offsets.
func macSameUTF8(_ lhs: String, _ rhs: String) -> Bool {
  var (left, right) = (lhs, rhs)
  return left.withUTF8 { a in
    right.withUTF8 { b in
      a.count == b.count
        && (a.baseAddress == b.baseAddress || a.count == 0
          || memcmp(a.baseAddress!, b.baseAddress!, a.count) == 0)
    }
  }
}

// Preserve the exact spelling that supplies both the pixels and the accessibility label.
struct MacLabelText: Hashable {
  let value: String
  static func == (lhs: Self, rhs: Self) -> Bool { macSameUTF8(lhs.value, rhs.value) }
  func hash(into hasher: inout Hasher) {
    var text = value
    text.withUTF8 { hasher.combine(bytes: UnsafeRawBufferPointer($0)) }
  }
}

struct MacLabel: Hashable {
  // Synthesized equality compares inexpensive style fields before the text and runs.
  let alignment: NSTextAlignment
  let decoration: UInt32
  let spacing: Float
  let lineHeight: CGFloat?
  let clamp: Int
  let clips, ellipsis: Bool
  let inset: CGPoint
  let insetSize: CGSize
  let font: NSFont
  fileprivate let source: MacLabelText
  let runs: MacInlineRuns
  var text: String { source.value }

  func contentRect(_ bounds: CGRect) -> CGRect {
    CGRect(
      origin: inset,
      size: CGSize(
        width: max(0, bounds.width - insetSize.width),
        height: max(0, bounds.height - insetSize.height)))
  }
}

@MainActor protocol MacTextRaster: NSView {
  func updateLayer(allowDefer: Bool)
}

// Drawing uses the retained label so scrolling never needs a snapshot read.
final class SceneTextView: MacTextBox, MacTextRaster, MacBorderSurface, MacAccessibilityLeaf {
  var edgeLayers: MacBorderLayers?
  var backgroundTransition = MacBackground()
  private(set) var label: MacLabel?
  var inlineHits = MacInlineHits()
  private var lightInk: UInt32 = 0, darkInk: UInt32 = 0
  private var hasAuthoredInk = false, paintedBox = false
  var axHidden = false

  // Only a painted label retains a scene paint row. A color or edge
  // change can reuse the glyphs while the label stays a painted box.
  private final class LabelPaint {
    var row: ExactScenePaint
    init(_ paint: ExactScenePaint) { row = paint }
  }

  private var boxPaint: LabelPaint?

  func resetForRecycle(live: Bool = false) {
    let reader = MacParagraph.reader(self)
    reader?.removeFromSuperview()
    backgroundTransition.reset()
    axHidden = false
    if !axIdentifier.isEmpty { setAccessibilityIdentifier("") }
    if live, reader == nil, appearance == nil, bitmap != nil, layer?.contents != nil { return }
    if appearance != nil { appearance = nil }
    (label, boxPaint, inlineHits) = (nil, nil, MacInlineHits())
    clearDisplay()
    clearBoxPaint()
  }

  private func clearBoxPaint() {
    guard paintedBox else { return }
    paintedBox = false
    applySurfacePaint(nil, dark: false)
  }

  func configure(
    text: String, font: NSFont, lightInk: UInt32, darkInk: UInt32, hasInk: Bool,
    alignment: NSTextAlignment, decoration: UInt32, spacing: Float, lineHeight: CGFloat?,
    clamp: Int, ellipsis: Bool, whitespace: UInt32, paint: ExactScenePaint? = nil,
    runs: MacInlineRuns = MacInlineRuns(), insets: NSEdgeInsets = NSEdgeInsets()
  ) {
    let displayed = runs.joined ?? normalizeMacWhitespace(text, whitespace: whitespace)
    let effectiveClamp = macWhitespaceIsNowrap(whitespace) ? 1 : clamp
    let next = MacLabel(
      alignment: alignment, decoration: decoration, spacing: spacing, lineHeight: lineHeight,
      clamp: effectiveClamp,
      clips: !macWhitespaceWraps(whitespace) && !(ellipsis && effectiveClamp == 1),
      ellipsis: ellipsis, inset: CGPoint(x: insets.left, y: insets.top),
      insetSize: CGSize(width: insets.left + insets.right, height: insets.top + insets.bottom),
      font: font, source: MacLabelText(value: displayed), runs: runs)
    if label == next && lightInk == self.lightInk && darkInk == self.darkInk
      && hasInk == hasAuthoredInk && (boxPaint == nil) == (paint == nil)
    {
      if let paint, let boxPaint, !macPaintMatches(boxPaint.row, paint) {
        boxPaint.row = paint
        needsDisplay = true
      }
      return
    }
    (label, self.lightInk, self.darkInk, self.hasAuthoredInk, boxPaint) = (
      next, lightInk, darkInk, hasInk, paint.map(LabelPaint.init)
    )
    invalidateDisplay()
  }

  override func invalidateDisplay() {
    inlineHits = MacInlineHits()
    super.invalidateDisplay()
  }

  private var isDark: Bool { macViewIsDark(self) }

  func readerText(_ label: MacLabel, dark: Bool? = nil) -> NSAttributedString {
    let color =
      hasAuthoredInk ? packedNSColor((dark ?? isDark) ? darkInk : lightInk) : NSColor.labelColor
    return makeAttributed(label, color, dark: dark)
  }

  private func makeAttributed(_ label: MacLabel, _ color: Any, dark: Bool? = nil)
    -> NSAttributedString
  {
    let style = label.lineHeight.map(macParagraphStyle) ?? NSMutableParagraphStyle()
    style.alignment = label.alignment
    if label.clips { style.lineBreakMode = .byClipping }
    if label.runs.joined != nil, let styled = label.runs.attributed(style, color, dark ?? isDark) {
      return styled
    }
    var attrs: [NSAttributedString.Key: Any] = [
      .font: label.font, .foregroundColor: color, .paragraphStyle: style,
    ]
    if label.spacing != 0 { attrs[.kern] = CGFloat(label.spacing) }
    if macosHasTypography && label.decoration != 0 {
      for (k, v) in macTextDecoration(label.decoration) { attrs[k] = v }
    }
    return NSAttributedString(string: label.text, attributes: attrs)
  }

  override func hitTest(_ point: NSPoint) -> NSView? {
    if let link = inlineHits.link(in: self, at: point) { return link }
    if acceptsWheel { return super.hitTest(point) }
    guard MacParagraph.reader(self)?.isSelectable == true else { return nil }
    let hit = super.hitTest(point)
    return hit === self ? nil : hit
  }

  override func layout() {
    super.layout()
    if let reader = MacParagraph.reader(self), let label {
      let rect = label.contentRect(bounds)
      if reader.frame != rect { reader.frame = rect }
      edgeLayers?.layout(self)
    }
  }

  // Scrolling can move the cached image without drawing the glyphs again.
  override func updateLayer() { updateLayer(allowDefer: true) }

  func updateLayer(allowDefer: Bool) {
    guard let layer else { return }
    let drawing = macViewAppearance(self)
    let dark = macAppearanceIsDark(drawing)
    if let boxPaint {
      applySurfacePaint(boxPaint.row, dark: dark, clampRadius: true)
      paintedBox = true
    } else {
      clearBoxPaint()
    }
    backgroundTransition.painted(layer)
    let reader = MacParagraph.reader(self)
    guard let label, reader == nil, !label.text.isEmpty else {
      clearDisplay()
      if let reader, let label { MacParagraph.display(reader, readerText(label, dark: dark)) }
      return
    }
    paintBitmap(drawing, target: trimInk) { scale, space in
      if allowDefer, deferMacScrollText(self) { return nil }
      let ink =
        hasAuthoredInk ? packedCGColor(dark ? darkInk : lightInk) : macLabelInk(drawing)
      if trimInk != nil { return self.drawText(label, ink, scale, space) }
      return appRowImage(
        self, label, ink, scale, space, { self.drawText(label, ink, scale, space) },
        centered: boxPaint != nil)
    }
  }

  func textLines(_ label: MacLabel, _ resolvedAttr: NSAttributedString) -> ([CTLine], [CGPoint]) {
    let leading = label.alignment == .left || label.alignment == .natural
    let rect = label.contentRect(bounds)
    let center = boxPaint != nil && label.insetSize == .zero
    let (frame, pathHeight) = macTextFrame(
      resolvedAttr, width: max(1, rect.width), clamp: label.clamp,
      leadingClip: label.clips && leading)
    let lines = CTFrameGetLines(frame) as! [CTLine]
    let limit = label.clamp > 0 ? min(label.clamp, lines.count) : lines.count
    var origins = [CGPoint](repeating: .zero, count: limit)
    CTFrameGetLineOrigins(frame, CFRange(location: 0, length: limit), &origins)

    var content = CGSize.zero
    for i in origins.indices {
      origins[i].y = pathHeight - origins[i].y
      if label.lineHeight != nil || center {
        let metrics = macLineMetrics(lines[i], label.lineHeight)
        if let height = label.lineHeight { origins[i].y = CGFloat(i) * height + metrics.baseline }
        content.width = max(content.width, metrics.width)
        content.height += metrics.height
      }
      origins[i].x += rect.minX
      origins[i].y += rect.minY
    }
    if center {
      let (dx, dy) = (bounds.width - content.width, bounds.height - content.height)
      for i in origins.indices {
        if dy > 0.5 { origins[i].y += floor(dy / 2) }
        if dx > 1 && leading { origins[i].x += floor(dx / 2) }
      }
    }
    return (lines, origins)
  }

  // Avoid shaping a long clamped paragraph just to discover that it wraps.
  private func singleLineFit(_ label: MacLabel, _ ink: CGColor, ascii: Bool) -> (
    CTLine, CGPoint
  )? {
    guard macosHasScroll || macosHasTypography, label.runs.joined == nil,
      label.lineHeight == nil, label.decoration == 0,
      label.text.utf8.count <= 256, ascii || !macNeedsTextFrame(label.text)
    else { return nil }
    let attrs: CFDictionary =
      label.spacing == 0
      ? [kCTFontAttributeName: label.font, kCTForegroundColorAttributeName: ink] as CFDictionary
      : [
        kCTFontAttributeName: label.font, kCTForegroundColorAttributeName: ink,
        kCTKernAttributeName: CGFloat(label.spacing),
      ] as CFDictionary
    let line = CTLineCreateWithAttributedString(
      CFAttributedStringCreate(nil, label.text as CFString, attrs)!)
    let (width, height, ascent) = macLineMetrics(line, nil)
    let rect = label.contentRect(bounds)
    let offer = max(1, rect.width)
    guard width <= offer - 1e-4 else { return nil }
    if label.alignment == .natural, !ascii, label.text.utf8.contains(where: { $0 >= 128 }),
      !macStableSingleLine(line, text: label.text as NSString)
    {
      return nil
    }
    let flush: Double = label.alignment == .center ? 0.5 : (label.alignment == .right ? 1 : 0)
    var x = flush == 0 ? 0 : CGFloat(CTLineGetPenOffsetForFlush(line, flush, Double(offer)))
    var y = max(ascent, CTFontGetAscent(label.font)).rounded()
    if boxPaint != nil && label.insetSize == .zero {
      if label.alignment == .left || label.alignment == .natural {
        x = floor((bounds.width - width) / 2)
      }
      y += max(0, floor((bounds.height - height) / 2))
    }
    return (line, CGPoint(x: x + rect.minX, y: y + rect.minY))
  }

  private func drawText(
    _ label: MacLabel, _ ink: CGColor, _ scale: CGFloat, _ colorSpace: CGColorSpace
  ) -> CGImage? {
    autoreleasepool {
      let rect = label.contentRect(bounds)
      guard !rect.isEmpty else { return nil }
      func bitmap(_ right: CGFloat) -> CGContext? {
        let ctx = textBitmap(right, scale, colorSpace)
        if label.insetSize != .zero {
          // Core Text gives us the entire unwrapped line. The bitmap counts up from the bottom.
          var clip = rect
          clip.origin.y = bounds.height - rect.maxY
          if trimInk != nil { clip.size.height += bitmapHeight - bounds.height }
          ctx?.clip(to: clip)
        }
        return ctx
      }
      let ascii =
        boxPaint == nil && label.decoration == 0 && label.runs.joined == nil
        && label.text.utf8.allSatisfy { (32...126).contains($0) }
      if trimInk == nil, let (line, origin) = singleLineFit(label, ink, ascii: ascii) {
        let right = ascii && origin.x == 0 ? CTLineGetImageBounds(line, nil).maxX : bounds.width
        guard let ctx = bitmap(right) else { return nil }
        (ctx.textMatrix, ctx.textPosition) = (
          .identity, CGPoint(x: origin.x, y: bounds.height - origin.y)
        )
        CTLineDraw(line, ctx)
        return ctx.makeImage()
      }
      let attr =
        label.runs.joined == nil
        ? makeAttributed(label, ink)
        : makeAttributed(label, NSColor(cgColor: ink) ?? NSColor.labelColor)
      let (lines, origins) = textLines(label, attr)
      let limit = origins.count
      let truncates =
        label.ellipsis && limit > 0
        && (limit < lines.count
          || CTLineGetTypographicBounds(lines[limit - 1], nil, nil, nil) > Double(rect.width))
      let right =
        limit > 0 && !truncates && ascii && (0..<limit).allSatisfy({ origins[$0].x == 0 })
        ? lines.prefix(limit).reduce(CGFloat.zero) { max($0, CTLineGetImageBounds($1, nil).maxX) }
        : bounds.width
      sizeTrimInk(lines, limit)
      guard let ctx = bitmap(right) else { return nil }
      ctx.textMatrix = .identity
      for i in 0..<limit {
        let (line, baseline) = (lines[i], bitmapHeight - origins[i].y)
        if i == limit - 1 && truncates {
          let start = CTLineGetStringRange(line).location
          let end = macTruncationEnd(
            lines, from: i, width: rect.width, text: attr.string as NSString)
          drawTruncatedTail(
            attr, from: start, to: end, label: label, ink: ink, baseline: baseline, in: ctx)
        } else {
          ctx.textPosition = CGPoint(x: origins[i].x, y: baseline)
          CTLineDraw(line, ctx)
        }
      }
      return ctx.makeImage()
    }
  }

  private func drawTruncatedTail(
    _ text: NSAttributedString, from start: Int, to end: Int, label: MacLabel, ink: CGColor,
    baseline: CGFloat, in context: CGContext
  ) {
    guard start >= 0 && start < text.length else { return }
    let paragraph = NSMutableParagraphStyle()
    (paragraph.alignment, paragraph.lineBreakMode, paragraph.allowsDefaultTighteningForTruncation) =
      (label.alignment, .byTruncatingTail, label.spacing == 0)
    func lineRect(_ asc: CGFloat, _ desc: CGFloat, _ lead: CGFloat) -> CGRect {
      let h = ceil(asc) + ceil(desc) + ceil(lead)
      let rect = label.contentRect(bounds)
      return CGRect(x: rect.minX, y: baseline + asc.rounded() - h, width: rect.width, height: h)
    }
    let range = NSRange(location: start, length: end - start)
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
    let options: NSString.DrawingOptions = [
      .usesLineFragmentOrigin, .usesFontLeading, .truncatesLastVisibleLine,
    ]
    if label.runs.joined != nil {
      let tail = NSMutableAttributedString(attributedString: text.attributedSubstring(from: range))
      // AppKit positions the baseline using every font before the first
      // hard break, even those it later replaces with the ellipsis.
      let first = (tail.string as NSString).lineRange(for: NSRange(location: 0, length: 0))
      var (asc, desc, lead): (CGFloat, CGFloat, CGFloat) = (0, 0, 0)
      tail.enumerateAttributes(in: first) { attrs, _, _ in
        if attrs[.kern] != nil { paragraph.allowsDefaultTighteningForTruncation = false }
        guard let font = attrs[.font] as? NSFont else { return }
        (asc, desc, lead) = (
          max(asc, font.ascender), max(desc, -font.descender), max(lead, font.leading)
        )
      }
      tail.addAttribute(
        .paragraphStyle, value: paragraph, range: NSRange(location: 0, length: tail.length))
      tail.draw(with: lineRect(asc, desc, lead), options: options)
      return
    }
    let font = label.font
    var attrs = text.attributes(at: start, effectiveRange: nil)
    (attrs[.paragraphStyle], attrs[.foregroundColor]) = (paragraph, NSColor(cgColor: ink))
    ((text.string as NSString).substring(with: range) as NSString).draw(
      with: lineRect(font.ascender, -font.descender, font.leading), options: options,
      attributes: attrs)
  }

  override func isAccessibilityElement() -> Bool { !axHidden && MacParagraph.reader(self) == nil }
  override func accessibilityRole() -> NSAccessibility.Role? { .staticText }
  override func accessibilityValue() -> Any? { label?.text ?? "" }
  override func accessibilityLabel() -> String? { label?.text ?? "" }
}

// The control owns input, focus and accessibility for pressable text.
final class SceneLinkTextView: SceneControlView {
  let textView = SceneTextView(frame: .zero)

  override init(nodeId: UInt32, frame: NSRect = .zero) {
    super.init(nodeId: nodeId, frame: frame)
    addSubview(textView)
  }

  override func layout() {
    super.layout()
    if textView.frame != bounds { textView.frame = bounds }
  }

  override func resetForRecycle(newId: UInt32) {
    super.resetForRecycle(newId: newId)
    textView.resetForRecycle()
  }
}

func macViewAppearance(_ view: NSView) -> NSAppearance {
  macAppearanceScope(view) ?? view.window?.appearance ?? view.effectiveAppearance
}

// Inline the scope walk so the field-specific fallback costs nothing in apps without fields.
@inline(__always) func macAppearanceScope(_ view: NSView) -> NSAppearance? {
  var cur: NSView? = view
  while let next = cur {
    if let explicit = next.appearance { return explicit }
    cur = next.superview
  }
  return nil
}

// Vibrant surfaces can use different label opacity within the same light or dark scheme.
func macLabelInk(_ drawing: NSAppearance) -> CGColor {
  var ink: CGColor?
  drawing.performAsCurrentDrawingAppearance { ink = NSColor.labelColor.cgColor }
  return ink ?? NSColor.labelColor.cgColor
}

private let macAppearanceNames: [NSAppearance.Name] = [.darkAqua, .aqua]

func macAppearanceIsDark(_ appearance: NSAppearance) -> Bool {
  let name = appearance.name
  if name == .darkAqua { return true }
  if name == .aqua { return false }
  return appearance.bestMatch(from: macAppearanceNames) == .darkAqua
}

func macViewIsDark(_ view: NSView) -> Bool { macAppearanceIsDark(macViewAppearance(view)) }

class SceneDrawingView: SceneIdentifiedView {
  override var wantsUpdateLayer: Bool { true }
  func clearDisplay() { layer?.contents = nil }
  func repaint() { needsDisplay = true }
  func invalidateDisplay() { needsDisplay = true }

  override func viewDidHide() {
    super.viewDidHide()
    clearDisplay()
  }
  override func viewDidUnhide() {
    super.viewDidUnhide()
    repaint()
  }
  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if window == nil { clearDisplay() } else { invalidateDisplay() }
  }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    invalidateDisplay()
  }
  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    needsDisplay = true
  }
}

// The layer owns the image. Retain only the inputs needed to detect an unchanged draw.
class SceneBitmapView: SceneDrawingView {
  var bitmapHeight: CGFloat { bounds.height }
  private(set) var bitmap:
    (size: CGSize, scale: CGFloat, appearance: NSAppearance, space: CGColorSpace)?
  private var backingScale: CGFloat {
    macRasterScale(self, window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2)
  }

  override func layout() {
    super.layout()
    if bounds.width <= 0.5 || bounds.height <= 0.5 {
      clearDisplay()
    } else if bitmap?.size != bounds.size || bitmap?.scale != backingScale {
      needsDisplay = true
    }
  }

  override func invalidateDisplay() {
    bitmap = nil
    super.invalidateDisplay()
  }
  override func clearDisplay() {
    bitmap = nil
    super.clearDisplay()
  }

  func paintBitmap(
    _ appearance: NSAppearance, space: CGColorSpace? = nil, target: CALayer? = nil,
    draw: (CGFloat, CGColorSpace) -> CGImage?
  ) {
    guard let layer = target ?? layer, !isHiddenOrHasHiddenAncestor, bounds.width > 0.5,
      bounds.height > 0.5
    else { return clearDisplay() }
    let scale = backingScale
    let space = space ?? macWindowRGBSpace(window)
    let key = (bounds.size, scale, appearance, space)
    if let bitmap, bitmap == key, layer.contents != nil { return }
    guard let image = draw(scale, space) else { return clearDisplay() }
    bitmap = key
    layer.contentsScale = scale
    // On flipped views this pins cropped text to the top left.
    if isFlipped { layer.contentsGravity = .bottomLeft }
    layer.contents = image
  }

  // Leave two device pixels for antialiasing at the trailing ink edge.
  func textBitmap(_ right: CGFloat, _ scale: CGFloat, _ space: CGColorSpace) -> CGContext? {
    let full = Int(ceil(bounds.width * scale))
    let width = right > 0 && right < bounds.width ? min(full, Int(ceil(right * scale)) + 2) : full
    return macBitmapContext(width, Int(ceil(bitmapHeight * scale)), scale, space)
  }
}
