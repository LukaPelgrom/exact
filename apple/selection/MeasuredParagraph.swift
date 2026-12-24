import UIKit

@MainActor func paragraphType(_ host: SessionView, _ base: UIView.Type) -> UIView.Type {
  base == GlyphTextView.self ? MeasuredParagraph.self : SelectableParagraph.self
}

private final class MeasuredParagraph: SelectableParagraph, NSTextLayoutManagerDelegate {
  private var starts = Set<Int>() {
    didSet {
      guard starts != oldValue, let manager = textLayoutManager else { return }
      manager.delegate = starts.isEmpty ? nil : self
      manager.invalidateLayout(for: manager.documentRange)
    }
  }

  override func resetForReuse() {
    starts = []
    super.resetForReuse()
  }

  override func formatted(
    _ source: NSAttributedString, _ host: SessionView, _ id: UInt32, _ white: UInt32
  )
    -> NSAttributedString
  {
    var breaks = Set<Int>()
    defer { starts = breaks }
    guard source.length > 0, let session = host.session, let snapshot = host.snapshot else {
      return super.formatted(source, host, id, white)
    }
    let wire = stringBytes {
      exact_snapshot_side_text(snapshot.raw, SceneTable.glyphlines.rawValue, UInt64(id), $0)
    }
    guard let document = ExglWire.decodeWire(wire), let first = document.lines.first,
      document.sourceText.utf8.elementsEqual(source.string.utf8),
      let base = source.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle,
      let style = base.mutableCopy() as? NSMutableParagraphStyle
    else { return super.formatted(source, host, id, white) }
    host.ensureTier2EnvironmentObserver()
    let text = document.sourceText
    let bytes = text.utf8
    func position(_ offset: Int) -> Int {
      bytes.index(bytes.startIndex, offsetBy: offset).utf16Offset(in: text)
    }
    let content = NSMutableAttributedString(attributedString: source)
    let all = NSRange(location: 0, length: source.length)
    style.minimumLineHeight = first.height
    style.maximumLineHeight = first.height
    let marker = NSAttributedString.Key("ExactLineStart")
    for (i, line) in document.lines.enumerated() {
      // A fallback glyph can be taller than the surrounding text.
      style.minimumLineHeight = min(style.minimumLineHeight, line.height)
      style.maximumLineHeight = max(style.maximumLineHeight, line.height)
      for run in line.runs {
        guard let start = run.sourceStarts.min(), let end = run.sourceEnds.max(),
          let ref = exact_session_font_ref(session, run.faceIndex, run.sizeBits)
        else { continue }
        let font = Unmanaged<UIFont>.fromOpaque(ref).takeUnretainedValue()
        content.addAttribute(.font, value: font, range: NSRange(position(start)..<position(end)))
      }
      // Carry the line start through whitespace collapse without inserting a character.
      if i > 0, let start = line.runs.lazy.flatMap(\.sourceStarts).min(), start < bytes.count {
        content.addAttribute(marker, value: i, range: NSRange(location: position(start), length: 1))
      }
    }
    content.addAttribute(.paragraphStyle, value: style, range: all)
    // A baseline offset shortens TextKit’s line fragment even with a fixed height.
    content.removeAttribute(.baselineOffset, range: all)
    let result = super.formatted(content, host, id, white)
    let formatted =
      result as? NSMutableAttributedString ?? NSMutableAttributedString(attributedString: result)
    let range = NSRange(location: 0, length: formatted.length)
    formatted.enumerateAttribute(marker, in: range) { value, range, _ in
      if value != nil { breaks.insert(range.location) }
    }
    formatted.removeAttribute(marker, range: range)
    return formatted
  }

  func textLayoutManager(
    _ manager: NSTextLayoutManager, shouldBreakLineBefore location: NSTextLocation,
    hyphenating: Bool
  ) -> Bool {
    starts.contains(manager.offset(from: manager.documentRange.location, to: location))
  }
}
