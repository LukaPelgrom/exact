import AppKit

class MacTextBox: MacTextBase {
  private(set) var trimInk: CALayer?
  override var bitmapHeight: CGFloat { trimInk?.bounds.height ?? super.bitmapHeight }

  nonisolated static func alphabetic(_ trim: UInt32, _ edge: UInt32) -> Bool {
    let cut = SceneKernelTextBoxTrim(rawValue: trim)
    guard cut == .trimend || cut == .trimboth else { return false }
    switch SceneKernelTextBoxEdge(rawValue: edge) {
    case .textalphabetic, .capalphabetic, .exalphabetic: return true
    default: return false
    }
  }

  nonisolated static func endsAtBaseline(_ p: ExactSceneMeasureParagraph) -> Bool {
    alphabetic(p.trim, p.edge)
  }

  nonisolated static func trim(
    _ result: inout ExactSceneMetrics, _ frame: CTFrame, _ height: CGFloat, _ lineHeight: CGFloat?,
    _ clamp: Int
  ) {
    let lines = CTFrameGetLines(frame)
    let count = min(CFArrayGetCount(lines), clamp > 0 ? clamp : Int.max)
    guard count > 0 else { return }
    func baseline(_ i: Int) -> CGFloat {
      if let lineHeight {
        let line = unsafeBitCast(CFArrayGetValueAtIndex(lines, i), to: CTLine.self)
        return CGFloat(i) * lineHeight + macLineMetrics(line, lineHeight).baseline
      }
      var origin = CGPoint.zero
      CTFrameGetLineOrigins(frame, CFRange(location: i, length: 1), &origin)
      return height - origin.y
    }
    let first = baseline(0)
    result.height = Float(count == 1 ? first : baseline(count - 1))
    result.baseline = clampBaseline(first, height: result.height)
  }

  func sizeTrimInk(_ lines: [CTLine], _ count: Int) {
    guard let trimInk else { return }
    // The final line can use a fallback face with deeper descenders.
    let extra =
      count == 0 ? 0 : max(0, ceil(-CTLineGetImageBounds(lines[count - 1], nil).minY)) + 1
    trimInk.frame = CGRect(x: 0, y: 0, width: bounds.width, height: bounds.height + extra)
  }

  override func clearDisplay() {
    trimInk?.contents = nil
    super.clearDisplay()
  }

  // Only the ink extends below the box. Leave paint, hits and accessibility on the view.
  func applyTextBox(_ row: ExactSceneTextStyle?) {
    let trimmed = row.map { Self.alphabetic($0.trim, $0.edge) } ?? false
    guard trimmed != (trimInk != nil) else { return }
    trimInk?.removeFromSuperlayer()
    trimInk = trimmed ? CALayer() : nil
    if let trimInk { layer?.addSublayer(trimInk) }
    layer?.contents = nil
    invalidateDisplay()
  }
}
