import AppKit
import Darwin

/// Track direct assignments too so row updates need no native identifier lookup.
class SceneIdentifiedView: NSView {
  private(set) var axIdentifier = ""

  override var isFlipped: Bool { true }
  override var isOpaque: Bool { false }

  init(frame: NSRect, autoresizes: Bool = false) {
    super.init(frame: frame)
    translatesAutoresizingMaskIntoConstraints = autoresizes
    wantsLayer = true
    layerContentsRedrawPolicy = .onSetNeedsDisplay
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  override func setAccessibilityIdentifier(_ value: String?) {
    axIdentifier = value ?? ""
    super.setAccessibilityIdentifier(value)
  }

  func syncMacIdentifier(_ identifier: String) {
    if axIdentifier.utf8.elementsEqual(identifier.utf8) { return }
    setAccessibilityIdentifier(identifier)
  }
}

class SceneLayerNode: SceneIdentifiedView {
  var nodeId: UInt32
  var incarnation: UInt64 = 1

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
  }

  override var wantsUpdateLayer: Bool { true }
}

func macBitmapContext(
  _ width: Int, _ height: Int, _ scale: CGFloat = 1,
  _ space: CGColorSpace = macDeviceRGB
) -> CGContext? {
  guard
    let ctx = CGContext(
      data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: space,
      bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue
        | CGBitmapInfo.byteOrder32Little.rawValue)
  else { return nil }
  if scale != 1 { ctx.scaleBy(x: scale, y: scale) }
  return ctx
}

func macDrawBitmap(
  _ size: CGSize, _ scale: CGFloat, _ space: CGColorSpace = macDeviceRGB,
  draw: (CGContext) -> Void
) -> CGImage? {
  guard let width = Int(exactly: ceil(size.width * scale)), width > 0,
    let height = Int(exactly: ceil(size.height * scale)), height > 0,
    let context = macBitmapContext(width, height, scale, space)
  else { return nil }
  return autoreleasepool {
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
    draw(context)
    return context.makeImage()
  }
}

let macDeviceRGB = CGColorSpaceCreateDeviceRGB()

@MainActor func macWindowRGBSpace(_ window: NSWindow?) -> CGColorSpace {
  if let rgb = window?.colorSpace?.cgColorSpace, rgb.model == .rgb, rgb.supportsOutput,
    !CGColorSpaceUsesExtendedRange(rgb)
  {
    return rgb
  }
  return macDeviceRGB
}

func compactMacDict<K, V>(_ values: inout [K: V], floor: Int) {
  guard values.capacity > max(floor, values.count * 4) else { return }
  var compact = [K: V](minimumCapacity: values.count)
  for (key, value) in values { compact[key] = value }
  values = compact
}

func compactMacSet<T>(_ values: inout Set<T>, floor: Int) {
  guard values.capacity > max(floor, values.count * 4) else { return }
  var compact = Set<T>(minimumCapacity: values.count)
  compact.formUnion(values)
  values = compact
}

func compactMacArray<T>(_ values: inout [T], floor: Int) {
  guard values.capacity > max(floor, values.count * 4) else { return }
  values = values.map { $0 }
}

func releaseMacAllocatorPages() {
  DispatchQueue.global(qos: .utility).async { _ = Darwin.malloc_zone_pressure_relief(nil, 0) }
}
