import AppKit

// The icons an app names in its Forma file. They follow the plan's drawings in vectors.bin.
private let templateIcons: [String: VectorRecord] = {
  guard let url = Bundle.main.url(forResource: "vectors", withExtension: "bin"),
    let data = try? Data(contentsOf: url, options: .mappedIfSafe)
  else { return [:] }
  var at = 0
  func word() -> Int? {
    guard at + 4 <= data.count else { return nil }
    defer { at += 4 }
    return data.withUnsafeBytes {
      Int(UInt32(littleEndian: $0.loadUnaligned(fromByteOffset: at, as: UInt32.self)))
    }
  }
  func block() -> Range<Int>? {
    guard let size = word(), at + size <= data.count else { return nil }
    defer { at += size }
    return at..<at + size
  }
  for _ in 0..<(word() ?? 0) {
    guard word() != nil, let drawing = block() else { return [:] }
    // An empty block names the site whose drawing it shares.
    if drawing.isEmpty { _ = word() }
  }
  var icons: [String: VectorRecord] = [:]
  for _ in 0..<(word() ?? 0) {
    guard let name = block(), let record = block(),
      let key = String(data: data[name], encoding: .utf8),
      let (icon, _) = try? VectorRecord.decode(data, range: record)
    else { break }
    icons[key] = icon
  }
  return icons
}()

/// An icon whose longest side is `points`: a template, or filled with `tint`.
func macTemplateIcon(_ name: String, _ points: CGFloat, tint: NSColor? = nil) -> NSImage? {
  guard let icon = templateIcons[name], let box = icon.viewBox else { return nil }
  let factor = points / max(box.width, box.height)
  let size = NSSize(width: box.width * factor, height: box.height * factor)
  let image = NSImage(size: size, flipped: true) { rect in
    guard let context = NSGraphicsContext.current?.cgContext else { return false }
    context.concatenate(icon.viewBoxTransform(rect.size))
    // Shapes can overlap, so a translucent tint covers the finished icon once.
    let color = (tint ?? .black).cgColor
    context.setAlpha(color.alpha)
    context.beginTransparencyLayer(auxiliaryInfo: nil)
    context.setFillColor(color.copy(alpha: 1) ?? color)
    for case let shape? in icon.nodes.map(\.shape) {
      context.addPath(shape.path)
      context.fillPath(using: shape.evenOdd ? .evenOdd : .winding)
    }
    context.endTransparencyLayer()
    return true
  }
  image.isTemplate = tint == nil
  return image
}
