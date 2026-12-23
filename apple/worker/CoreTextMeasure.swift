import CoreGraphics
import CoreText
import Foundation
import ObjectiveC

/// Pure session-owned off-main CoreText measurer (`LLP 1250.001` D1, `P11`, `P12`).
/// Zero UIKit view calls (`UILabel`), zero `DispatchQueue.main.sync`, zero global mutable state.
/// Each worker session allocates its own instance and owns it exclusively on `exact.engine`.
final class WorkerCoreTextMeasurer {
  private struct FontKey: Hashable {
    let size: UInt32, weight: UInt32, slant: UInt32, family: UInt32, numeric: UInt32
  }
  private struct LabelKey: Hashable {
    let textHash: Int, font: FontKey
    let lineHeight: UInt32?
    let clamp, spacing, whitespace, alignment, direction: UInt32
    var width: UInt32?
  }
  private struct Entry {
    let text: String
    let metrics: ExactSceneMetrics
    let advance: CGFloat?
    let host: Bool

    // Core Text can choose different glyphs for canonically equivalent strings.
    func matches(_ bytes: UnsafeBufferPointer<UInt8>) -> Bool {
      var copy = text
      return copy.withUTF8 { stored in
        stored.count == bytes.count
          && memcmp(stored.baseAddress!, bytes.baseAddress!, bytes.count) == 0
      }
    }
  }
  private var fonts: [FontKey: CTFont] = [:]
  private static let labelLimit = 256, previewLimit = 64 * 1024
  private var labels: [LabelKey: Entry] = [:]
  private var previews: [LabelKey: Entry] = [:]
  private var previousPreviews: [LabelKey: Entry] = [:]
  private var previewBytes = 0
  private var scratchUTF8: [UInt8] = []
  private struct AttributeKey: Hashable {
    let font: ObjectIdentifier
    let spacing: UInt32
    let lineHeight: CGFloat?
  }
  private var attributes: [AttributeKey: CFDictionary] = [:]

  private func withNormalizedText(
    _ bytes: UnsafeBufferPointer<UInt8>, _ whitespace: UInt32,
    measure: (UnsafeBufferPointer<UInt8>) -> ExactSceneMetrics
  ) -> ExactSceneMetrics {
    let preserve = whitespace == Self.whiteSpacePreWrap || whitespace == Self.whiteSpacePre
    let lines = whitespace == Self.whiteSpacePreLine
    if preserve {
      if !bytes.contains(13) { return measure(bytes) }
    } else {
      var space = true
      var clean = true
      for byte in bytes {
        if (byte == 32 && space) || byte == 9 || byte == 10 || byte == 12 || byte == 13 {
          clean = false
          break
        }
        space = byte == 32
      }
      if clean && !space { return measure(bytes) }
    }
    scratchUTF8.removeAll(keepingCapacity: true)
    scratchUTF8.reserveCapacity(bytes.count)
    defer { if scratchUTF8.capacity > Self.previewLimit { scratchUTF8 = [] } }
    var pendingSpace = false
    var afterCR = false
    for b in bytes {
      if (preserve || lines) && (b == 10 || b == 13) {
        if b != 10 || !afterCR { scratchUTF8.append(10) }
        pendingSpace = false
      } else if !preserve && (b == 32 || b == 9 || b == 10 || b == 12 || b == 13) {
        pendingSpace = true
      } else {
        if pendingSpace, let last = scratchUTF8.last, last != 10 { scratchUTF8.append(32) }
        pendingSpace = false
        scratchUTF8.append(b)
      }
      afterCR = b == 13
    }
    return scratchUTF8.withUnsafeBufferPointer(measure)
  }

  private func attributed(
    _ text: String, _ font: CTFont, _ spacing: Float, lineHeight: CGFloat? = nil
  ) -> CFAttributedString {
    // The dictionary retains its font for the lifetime of the identity key.
    let key = AttributeKey(
      font: ObjectIdentifier(font), spacing: spacing.bitPattern, lineHeight: lineHeight)
    let attrs: CFDictionary
    if let hit = attributes[key] {
      attrs = hit
    } else {
      var values: [CFString: Any] = [kCTFontAttributeName: font]
      if spacing != 0 { values[kCTKernAttributeName] = CGFloat(spacing) }
      if var height = lineHeight {
        let style = withUnsafePointer(to: &height) { ptr in
          let settings = [
            CTParagraphStyleSetting(
              spec: .minimumLineHeight, valueSize: MemoryLayout<CGFloat>.size, value: ptr),
            CTParagraphStyleSetting(
              spec: .maximumLineHeight, valueSize: MemoryLayout<CGFloat>.size, value: ptr),
          ]
          return CTParagraphStyleCreate(settings, settings.count)
        }
        values[kCTParagraphStyleAttributeName] = style
      }
      attrs = values as CFDictionary
      if attributes.count >= 64 { attributes.removeAll(keepingCapacity: true) }
      attributes[key] = attrs
    }
    return CFAttributedStringCreate(nil, text as CFString, attrs)!
  }

  func resolveFont(_ style: ExactSceneResolvedStyle) -> CTFont {
    let key = FontKey(
      size: style.size.bitPattern, weight: style.weight, slant: style.slant,
      family: style.family, numeric: style.numeric)
    if let hit = fonts[key] { return hit }
    let points = CGFloat(style.size)
    let resolved: CTFont
    if let custom = resolveWorkerCustomFontHook(
      self, style.family, points, style.weight, style.slant)
    {
      resolved =
        style.numeric == 1
        ? CTFontCreateCopyWithAttributes(custom, points, nil, Self.tabularDescriptor) : custom
    } else {
      let wTrait = cssWeightTrait(style.weight)
      let base =
        ((style.family == 5 || style.family == 6)
          ? CTFontCreateUIFontForLanguage(.userFixedPitch, points, nil) : nil)
        ?? CTFontCreateUIFontForLanguage(.system, points, nil)!
      var traits: [CFString: Any] = [:]
      if wTrait != 0 { traits[kCTFontWeightTrait] = wTrait }
      if style.slant == 1 {
        traits[kCTFontSymbolicTrait] = CTFontSymbolicTraits.traitItalic.rawValue
      }
      var attrs: [CFString: Any] = [:]
      if !traits.isEmpty { attrs[kCTFontTraitsAttribute] = traits }
      if style.numeric == 1 { attrs[kCTFontFeatureSettingsAttribute] = Self.tabularFeature }
      resolved =
        attrs.isEmpty
        ? base
        : CTFontCreateCopyWithAttributes(
          base, points, nil, CTFontDescriptorCreateWithAttributes(attrs as CFDictionary))
    }
    if fonts.count >= 64 { fonts.removeAll(keepingCapacity: true) }
    fonts[key] = resolved
    return resolved
  }

  private static let tabularFeature: [[CFString: Any]] = [
    [kCTFontFeatureTypeIdentifierKey: 6, kCTFontFeatureSelectorIdentifierKey: 0]
  ]
  private static let tabularDescriptor: CTFontDescriptor = CTFontDescriptorCreateWithAttributes(
    [kCTFontFeatureSettingsAttribute: tabularFeature] as CFDictionary)

  private static let weightStops: [CGFloat] = [-0.8, -0.6, -0.4, 0.0, 0.23, 0.3, 0.4, 0.56, 0.62]

  private func cssWeightTrait(_ css: UInt32) -> CGFloat {
    if css == 0 || css == 400 { return 0.0 }
    let p = min(8.0, max(0.0, CGFloat(css) / 100.0 - 1.0))
    let lo = Int(p)
    let hi = min(8, lo + 1)
    return Self.weightStops[lo] + (Self.weightStops[hi] - Self.weightStops[lo]) * (p - CGFloat(lo))
  }

  private static let whiteSpacePreWrap: UInt32 = 1, whiteSpaceNoWrap: UInt32 = 2
  private static let whiteSpacePreLine: UInt32 = 3, whiteSpacePre: UInt32 = 4

  func measure(
    _ runs: UnsafeBufferPointer<ExactSceneMeasureRun>,
    _ paragraph: ExactSceneMeasureParagraph,
    _ bytes: UnsafeBufferPointer<UInt8>,
    _ offer: Float
  ) -> ExactSceneMetrics {
    let width: Float = offer == 0 ? .infinity : offer
    guard !runs.isEmpty else { return ExactSceneMetrics() }
    let fixedLH: CGFloat? =
      paragraph.strut.line_height_set == 0 ? nil : CGFloat(paragraph.strut.line_height)
    let nowrap = paragraph.whitespace == Self.whiteSpaceNoWrap
    let preserveNoWrap = paragraph.whitespace == Self.whiteSpacePre
    let clamp = nowrap ? 1 : Int(paragraph.clamp)
    let measureWidth: Float = preserveNoWrap ? .infinity : width

    // Fast single-run cached path (covers >99.9% of list row text).
    if runs.count == 1 {
      let run = runs[0]
      let start = Int(run.text_offset)
      let len = Int(run.text_count)
      guard len > 0, start + len <= bytes.count else { return ExactSceneMetrics() }
      let rawSlice = UnsafeBufferPointer(rebasing: bytes[start..<(start + len)])
      let labelWidth: Float = nowrap ? .infinity : measureWidth
      return withNormalizedText(rawSlice, paragraph.whitespace) { normalized in
        guard !normalized.isEmpty else { return ExactSceneMetrics() }
        #if os(macOS)
          let alphabetic = MacTextBox.endsAtBaseline(paragraph)
        #else
          let alphabetic = false
        #endif
        let short = normalized.count <= Self.labelLimit
        var cacheKey: LabelKey?
        // The ordinary label cache reuses advances independently of the final line origin.
        if !alphabetic && normalized.count <= Self.previewLimit {
          var hash = Hasher()
          hash.combine(bytes: UnsafeRawBufferPointer(normalized))
          let font = FontKey(
            size: run.style.size.bitPattern, weight: run.style.weight, slant: run.style.slant,
            family: run.style.family, numeric: run.style.numeric)
          var key = LabelKey(
            textHash: hash.finalize(), font: font, lineHeight: fixedLH.map { Float($0).bitPattern },
            clamp: UInt32(clamp), spacing: run.style.spacing.bitPattern,
            whitespace: paragraph.whitespace,
            alignment: paragraph.alignment, direction: paragraph.direction)
          if short, let entry = labels[key], let advance = entry.advance, entry.matches(normalized)
          {
            let offer = entry.host ? labelWidth : width
            // A finite Mac title can need a frame for fallback glyphs.
            if offer > 0 && advance <= CGFloat(offer)
              && !(entry.host && clamp == 1 && offer.isFinite
                && normalized.prefix(64).contains { $0 >= 128 })
            {
              return entry.metrics
            }
          }
          func atWidth(_ offer: Float) -> ExactSceneMetrics? {
            key.width = offer.bitPattern
            let entry = short ? labels[key] : previews[key] ?? previousPreviews[key]
            guard let entry, offer == (entry.host ? labelWidth : width), entry.matches(normalized)
            else { return nil }
            return entry.metrics
          }
          if let hit = atWidth(width) { return hit }
          if labelWidth != width, let hit = atWidth(labelWidth) { return hit }
          cacheKey = key
        }

        let decoded = String(decoding: normalized, as: UTF8.self)
        let host = workerLabelText(self, decoded, paragraph.whitespace)
        let text = host ?? decoded
        func store(_ metrics: ExactSceneMetrics, advance: CGFloat? = nil) -> ExactSceneMetrics {
          if var key = cacheKey {
            key.width =
              short && advance != nil ? nil : (host == nil ? width : labelWidth).bitPattern
            let entry = Entry(text: text, metrics: metrics, advance: advance, host: host != nil)
            storeCache(key, entry)
          }
          return metrics
        }

        let ctFont = resolveFont(run.style)
        let label = attributed(text, ctFont, run.style.spacing)
        if let measured = workerSingleLabel(
          self, text, label, ctFont, run.style.spacing, CGFloat(labelWidth), clamp, fixedLH,
          alphabetic)
        {
          return store(measured.metrics, advance: measured.singleLineAdvance)
        }
        let (naturalLH, baseAscender) = Self.fontMetrics(ctFont, fixedLH)

        if !text.utf8.contains(0x0A) {
          let line = CTLineCreateWithAttributedString(label)
          let lineW = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
          let advance = workerTextAdvance(self, lineW)
          let fitsUnwrapped = measureWidth.isInfinite || advance <= CGFloat(measureWidth)
          if clamp == 1 || fitsUnwrapped {
            let h = Float(ceil(fixedLH ?? naturalLH))
            let w = Float(
              workerTextAdvance(self, width.isFinite ? min(lineW, CGFloat(width)) : lineW))
            let result = ExactSceneMetrics(
              width: w, height: h, baseline: clampBaseline(baseAscender, height: h))
            return store(result, advance: advance <= CGFloat(width) ? advance : nil)
          }
        }
        let multiLabel =
          fixedLH != nil ? attributed(text, ctFont, run.style.spacing, lineHeight: fixedLH) : label
        let result = measureMultilineAttr(
          combined: multiLabel, width: measureWidth, clamp: clamp,
          fixedLH: fixedLH, naturalLH: naturalLH, baseAscender: baseAscender)
        return store(result)
      }
    }

    // Multi-run fallback using pure CoreText CTFramesetter.
    let combined = CFAttributedStringCreateMutable(kCFAllocatorDefault, 0)!
    var maxAscender: CGFloat = 0
    var maxNaturalLH: CGFloat = 0
    for run in runs {
      let start = Int(run.text_offset)
      let len = Int(run.text_count)
      guard len > 0, start + len <= bytes.count else { continue }
      let rawText = String(decoding: bytes[start..<(start + len)], as: UTF8.self)
      let ctFont = resolveFont(run.style)
      let (lh, asc) = Self.fontMetrics(ctFont, fixedLH)
      (maxNaturalLH, maxAscender) = (max(maxNaturalLH, lh), max(maxAscender, asc))
      let part = attributed(rawText, ctFont, run.style.spacing)
      CFAttributedStringReplaceAttributedString(
        combined, CFRange(location: CFAttributedStringGetLength(combined), length: 0), part)
    }
    return measureMultilineAttr(
      combined: combined, width: measureWidth, clamp: clamp, fixedLH: fixedLH,
      naturalLH: maxNaturalLH, baseAscender: maxAscender)
  }

  private static func fontMetrics(_ font: CTFont, _ fixedLH: CGFloat?) -> (CGFloat, CGFloat) {
    let (a, d, l) = (CTFontGetAscent(font), CTFontGetDescent(font), CTFontGetLeading(font))
    return (ceil(a + d + l), a + (fixedLH.map { ($0 - a - d) * 0.5 } ?? 0))
  }

  private func measureMultilineAttr(
    combined: CFAttributedString, width: Float, clamp: Int, fixedLH: CGFloat?,
    naturalLH: CGFloat, baseAscender: CGFloat
  ) -> ExactSceneMetrics {
    let maxW: CGFloat = width.isFinite ? CGFloat(width) : 1_000_000.0
    if clamp == 0 {
      let framesetter = CTFramesetterCreateWithAttributedString(combined)
      let fit = CTFramesetterSuggestFrameSizeWithConstraints(
        framesetter, CFRange(location: 0, length: 0), nil,
        CGSize(width: maxW, height: .greatestFiniteMagnitude), nil)
      let rawH =
        fixedLH.flatMap {
          $0 > 0 && fit.height > 0 ? $0 * max(1, (fit.height / $0).rounded()) : nil
        } ?? fit.height
      let mh = Float(ceil(rawH))
      return ExactSceneMetrics(
        width: Float(workerTextAdvance(self, fit.width)), height: mh,
        baseline: clampBaseline(baseAscender, height: mh))
    }
    let frame = workerTextFrame(self, combined, maxW, clamp)
    return measureFrame(
      frame, maxW: maxW, clamp: clamp, fixedLH: fixedLH, naturalLH: naturalLH,
      baseAscender: baseAscender)
  }

  private func measureFrame(
    _ frame: CTFrame, maxW: CGFloat, clamp: Int, fixedLH: CGFloat?,
    naturalLH: CGFloat, baseAscender: CGFloat
  ) -> ExactSceneMetrics {
    let cfLines = CTFrameGetLines(frame)
    let n = min(clamp, CFArrayGetCount(cfLines))
    guard n > 0 else { return ExactSceneMetrics() }
    var maxLineW: CGFloat = 0
    var totalH: CGFloat = 0
    for i in 0..<n {
      let line = unsafeBitCast(CFArrayGetValueAtIndex(cfLines, i), to: CTLine.self)
      var m = (ascent: CGFloat.zero, descent: CGFloat.zero, leading: CGFloat.zero)
      let lw = CGFloat(CTLineGetTypographicBounds(line, &m.ascent, &m.descent, &m.leading))
      maxLineW = max(maxLineW, lw)
      totalH += fixedLH ?? ceil(m.ascent + m.descent + m.leading)
    }
    let mh = Float(ceil(totalH > 0 ? totalH : naturalLH * CGFloat(n)))
    return ExactSceneMetrics(
      width: Float(workerTextAdvance(self, min(maxLineW, maxW))), height: mh,
      baseline: clampBaseline(baseAscender, height: mh))
  }

  private func storeCache(_ key: LabelKey, _ entry: Entry) {
    let bytes = entry.text.utf8.count
    if bytes <= Self.labelLimit {
      if labels.count >= 4_096 { labels.removeAll(keepingCapacity: true) }
      labels[key] = entry
      return
    }
    // Keep recent rows across a rotation so a small scroll back can reuse them.
    if previewBytes + bytes > 512 * 1024 {
      swap(&previews, &previousPreviews)
      previews.removeAll(keepingCapacity: true)
      previewBytes = 0
    }
    previews[key] = entry
    previewBytes += bytes
  }
}

/// Session-owned off-main worker host bridge (`LLP 1250.001` D1/D3, `P2`, `P12`).
/// Attached to `SessionView` via associated object; installs a GCD main-queue wake callback
/// that triggers `SessionView.take()` whenever the worker publishes a new revision.
private final class WorkerHostAssocKey { static let token = WorkerHostAssocKey() }
final class WorkerSessionHost {
  private weak var owner: SessionView?
  private let wakeBox: Unmanaged<WorkerWakeTarget>
  private final class WorkerWakeTarget {
    weak var host: WorkerSessionHost?
    weak var view: SessionView?
    init(_ view: SessionView) { self.view = view }
  }
  init(owner: SessionView, rawSession: UnsafeMutableRawPointer) {
    self.owner = owner
    let target = WorkerWakeTarget(owner)
    self.wakeBox = Unmanaged.passRetained(target)
    target.host = self
    exact_worker_set_wake(
      rawSession, self.wakeBox.toOpaque(),
      { rawCtx in
        guard let rawCtx else { return }
        let retained = Unmanaged<WorkerWakeTarget>.fromOpaque(rawCtx).retain()
        DispatchQueue.main.async {
          let target = retained.takeRetainedValue()
          // The same view can acquire a different session before this wake runs.
          guard target.host != nil else { return }
          target.view?.take()
        }
      },
      { rawCtx in
        if let rawCtx { Unmanaged<WorkerWakeTarget>.fromOpaque(rawCtx).release() }
      })
  }
  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(WorkerHostAssocKey.token).toOpaque())
  }
  static func attach(to view: SessionView, session: UnsafeMutableRawPointer) {
    let host = WorkerSessionHost(owner: view, rawSession: session)
    objc_setAssociatedObject(view, assocKey(), host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
  static func detach(from view: SessionView) {
    objc_setAssociatedObject(view, assocKey(), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
}

/// C-callable constructors/destructors/measurer for session-owned off-main CoreText (`P12`).
func createWorkerCoreTextContext() -> UnsafeMutableRawPointer? {
  Unmanaged.passRetained(WorkerCoreTextMeasurer()).toOpaque()
}
func dropWorkerCoreTextContext(_ raw: UnsafeMutableRawPointer?) {
  if let raw { Unmanaged<WorkerCoreTextMeasurer>.fromOpaque(raw).release() }
}
func measureWorkerCoreText(
  _ ctx: UnsafeMutableRawPointer?, _ runs: UnsafePointer<ExactSceneMeasureRun>?, _ count: Int,
  _ paragraph: UnsafePointer<ExactSceneMeasureParagraph>?, _ bytes: UnsafePointer<UInt8>?,
  _ byteCount: Int, _ width: Float, _ output: UnsafeMutablePointer<ExactSceneMetrics>?
) {
  guard let ctx, let runs, let paragraph, let bytes, let output else { return }
  let measurer = Unmanaged<WorkerCoreTextMeasurer>.fromOpaque(ctx).takeUnretainedValue()
  output.pointee = measurer.measure(
    UnsafeBufferPointer(start: runs, count: count), paragraph.pointee,
    UnsafeBufferPointer(start: bytes, count: byteCount), width)
}
@inline(__always) private func workerLabelText<T: AnyObject>(_: T, _: String, _: UInt32) -> String?
{ nil }
@inline(__always) private func workerSingleLabel<T: AnyObject>(
  _: T, _: String, _: CFAttributedString, _: CTFont, _: Float, _: CGFloat, _: Int, _: CGFloat?,
  _: Bool
) -> (metrics: ExactSceneMetrics, singleLineAdvance: CGFloat?)? { nil }
@inline(__always) private func workerTextFrame<T: AnyObject>(
  _: T, _ text: CFAttributedString, _ width: CGFloat, _: Int
) -> CTFrame {
  let setter = CTFramesetterCreateWithAttributedString(text)
  let path = CGPath(rect: CGRect(x: 0, y: 0, width: width, height: 100_000), transform: nil)
  return CTFramesetterCreateFrame(setter, CFRange(location: 0, length: 0), path, nil)
}
// AppKit supplies a concrete overload to keep the cached advance independent of the display.
@inline(__always) private func workerTextAdvance<T: AnyObject>(_: T, _ width: CGFloat) -> CGFloat {
  ceil(width)
}
@inline(__always) private func resolveWorkerCustomFontHook<T: AnyObject>(
  _: T, _: UInt32, _: CGFloat, _: UInt32, _: UInt32
) -> CTFont? { nil }
