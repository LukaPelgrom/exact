import AppKit
import QuartzCore

private let macSRGBSpace = CGColorSpace(name: CGColorSpace.sRGB)!

func packedCGColor(_ rgba: UInt32) -> CGColor {
  CGColor(
    srgbRed: CGFloat((rgba >> 24) & 255) / 255.0, green: CGFloat((rgba >> 16) & 255) / 255.0,
    blue: CGFloat((rgba >> 8) & 255) / 255.0, alpha: CGFloat(rgba & 255) / 255.0)
}

func macCGColorMatchesRGBA(_ existing: CGColor?, _ rgba: UInt32) -> Bool {
  guard rgba & 255 != 0 else { return existing == nil }
  guard let existing, existing.numberOfComponents == 4,
    let space = existing.colorSpace, space === macSRGBSpace || space == macSRGBSpace,
    let c = existing.__unsafeComponents
  else { return false }
  return withExtendedLifetime(existing) {
    c[0] == CGFloat((rgba >> 24) & 255) / 255.0
      && c[1] == CGFloat((rgba >> 16) & 255) / 255.0
      && c[2] == CGFloat((rgba >> 8) & 255) / 255.0 && c[3] == CGFloat(rgba & 255) / 255.0
  }
}

func packedNSColor(_ rgba: UInt32) -> NSColor { NSColor(cgColor: packedCGColor(rgba))! }

func macPaintMatches(_ row: ExactScenePaint?, _ p: ExactScenePaint?) -> Bool {
  guard let row, let p else { return row == nil && p == nil }
  return (row.background_light, row.background_dark, row.top, row.right, row.bottom, row.left)
    == (p.background_light, p.background_dark, p.top, p.right, p.bottom, p.left)
    && (row.top_light, row.right_light, row.bottom_light, row.left_light)
      == (p.top_light, p.right_light, p.bottom_light, p.left_light)
    && (row.top_dark, row.right_dark, row.bottom_dark, row.left_dark)
      == (p.top_dark, p.right_dark, p.bottom_dark, p.left_dark)
    && (row.top_left_x, row.top_left_y, row.top_right_x, row.top_right_y)
      == (p.top_left_x, p.top_left_y, p.top_right_x, p.top_right_y)
    && (row.bottom_left_x, row.bottom_left_y, row.bottom_right_x, row.bottom_right_y)
      == (p.bottom_left_x, p.bottom_left_y, p.bottom_right_x, p.bottom_right_y)
}

@MainActor struct MacBoxBorder: Equatable {
  private let widths, x, y: SIMD4<Float>
  let colors: SIMD4<UInt32>
  init(p: ExactScenePaint, dark: Bool) {
    widths = pointwiseMax(SIMD4(p.top, p.right, p.bottom, p.left), .zero)
    x = pointwiseMax(SIMD4(p.top_left_x, p.top_right_x, p.bottom_right_x, p.bottom_left_x), .zero)
    y = pointwiseMax(SIMD4(p.top_left_y, p.top_right_y, p.bottom_right_y, p.bottom_left_y), .zero)
    colors =
      dark
      ? SIMD4(p.top_dark, p.right_dark, p.bottom_dark, p.left_dark)
      : SIMD4(p.top_light, p.right_light, p.bottom_light, p.left_light)
  }
  var top: CGFloat { CGFloat(widths[0]) }
  private var right: CGFloat { CGFloat(widths[1]) }
  private var bottom: CGFloat { CGFloat(widths[2]) }
  private var left: CGFloat { CGFloat(widths[3]) }
  var sameRadius: Bool { x.min() == x.max() && y == x }
  var maxXRadius: CGFloat { CGFloat(x.max()) }
  var maxRadius: CGFloat { max(maxXRadius, CGFloat(y.max())) }
  var anyRadius: Bool { maxRadius > 0 }
  var uniform: Bool {
    widths.min() == widths.max() && sameRadius && (top == 0 || colors.min() == colors.max())
  }

  private static let suppressedActions: NSDictionary = [
    "position": NSNull(), "bounds": NSNull(), "frame": NSNull(),
    "backgroundColor": NSNull(), "borderColor": NSNull(), "borderWidth": NSNull(),
    "cornerRadius": NSNull(), "path": NSNull(), "fillColor": NSNull(), "strokeColor": NSNull(),
    "mask": NSNull(), "opacity": NSNull(), "zPosition": NSNull(),
  ]

  static func paintUniform(
    _ target: CALayer, bg: CGColor? = nil, radius: CGFloat = 0, width: CGFloat = 0,
    border: CGColor? = nil, curve: CALayerCornerCurve = .continuous
  ) {
    if target.backgroundColor !== bg && target.backgroundColor != bg { target.backgroundColor = bg }
    if target.cornerRadius != radius { target.cornerRadius = radius }
    if radius > 0 && target.cornerCurve != curve { target.cornerCurve = curve }
    if target.borderWidth != width { target.borderWidth = width }
    if target.borderColor !== border && target.borderColor != border { target.borderColor = border }
  }

  @discardableResult
  static func suppress<T: CALayer>(_ layer: T) -> T {
    layer.setValue(suppressedActions, forKey: #keyPath(CALayer.actions))
    return layer
  }

  private func roundedBoxPath(
    _ rect: CGRect, _ c0: (CGFloat, CGFloat), _ c1: (CGFloat, CGFloat),
    _ c2: (CGFloat, CGFloat), _ c3: (CGFloat, CGFloat)
  ) -> CGPath {
    let (x, y, w, h) = (rect.minX, rect.minY, rect.width, rect.height)
    let f = min(
      1, w / max(0.001, max(c0.0 + c1.0, c3.0 + c2.0)),
      h / max(0.001, max(c0.1 + c3.1, c1.1 + c2.1)))
    let (r0x, r0y, r1x, r1y) = (c0.0 * f, c0.1 * f, c1.0 * f, c1.1 * f)
    let (r2x, r2y, r3x, r3y) = (c2.0 * f, c2.1 * f, c3.0 * f, c3.1 * f)
    let (m, x1, y1): (CGFloat, CGFloat, CGFloat) = (1.0 - 0.552284749831, x + w, y + h)
    let p = CGMutablePath()
    func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }
    p.move(to: pt(x + r0x, y))
    p.addLine(to: pt(x1 - r1x, y))
    p.addCurve(to: pt(x1, y + r1y), control1: pt(x1 - r1x * m, y), control2: pt(x1, y + r1y * m))
    p.addLine(to: pt(x1, y1 - r2y))
    p.addCurve(
      to: pt(x1 - r2x, y1), control1: pt(x1, y1 - r2y * m), control2: pt(x1 - r2x * m, y1))
    p.addLine(to: pt(x + r3x, y1))
    p.addCurve(to: pt(x, y1 - r3y), control1: pt(x + r3x * m, y1), control2: pt(x, y1 - r3y * m))
    p.addLine(to: pt(x, y + r0y))
    p.addCurve(to: pt(x + r0x, y), control1: pt(x, y + r0y * m), control2: pt(x + r0x * m, y))
    p.closeSubpath()
    return p
  }

  func outerPath(_ size: CGSize) -> CGPath {
    roundedBoxPath(
      CGRect(origin: .zero, size: size),
      (CGFloat(x[0]), CGFloat(y[0])), (CGFloat(x[1]), CGFloat(y[1])),
      (CGFloat(x[2]), CGFloat(y[2])), (CGFloat(x[3]), CGFloat(y[3])))
  }

  func innerPath(_ rect: CGRect) -> CGPath {
    roundedBoxPath(
      rect,
      (max(0, CGFloat(x[0]) - left), max(0, CGFloat(y[0]) - top)),
      (max(0, CGFloat(x[1]) - right), max(0, CGFloat(y[1]) - top)),
      (max(0, CGFloat(x[2]) - right), max(0, CGFloat(y[2]) - bottom)),
      (max(0, CGFloat(x[3]) - left), max(0, CGFloat(y[3]) - bottom)))
  }

  static func clear(_ layers: inout [CALayer]) {
    guard !layers.isEmpty else { return }
    for sub in layers { sub.removeFromSuperlayer() }
    layers.removeAll()
  }

  func draw(on layer: CALayer, bounds: CGRect, scale: CGFloat, layers borderLayers: inout [CALayer])
  {
    let (w, h, t, rt, b, l) = (bounds.width, bounds.height, top, right, bottom, left)
    guard w > 0, h > 0, let first = (0..<4).first(where: { widths[$0] > 0 }) else {
      return Self.clear(&borderLayers)
    }

    // Fast path 2: square per-side borders (e.g. `border-bottom: 1px solid #e5e5ea`, dividers, tabs).
    if !anyRadius {
      let (topH, botH) = (min(t, max(0, h - b)), min(b, max(0, h - t)))
      let (leftW, rightW, midH) = (
        min(l, max(0, w - rt)), min(rt, max(0, w - l)), max(0, h - topH - botH)
      )
      if borderLayers.first is CAShapeLayer { Self.clear(&borderLayers) }
      var used = 0
      func paintSide(_ side: Int, _ rect: CGRect) {
        let rgba = colors[side]
        guard (rgba & 255) != 0, !rect.isEmpty else { return }
        let edge: CALayer
        if used < borderLayers.count {
          edge = borderLayers[used]
        } else {
          edge = Self.suppress(CALayer())
          layer.addSublayer(edge)
          borderLayers.append(edge)
        }
        if edge.frame != rect { edge.frame = rect }
        if edge.contentsScale != scale { edge.contentsScale = scale }
        if !macCGColorMatchesRGBA(edge.backgroundColor, rgba) {
          edge.backgroundColor = packedCGColor(rgba)
        }
        used += 1
      }
      paintSide(0, CGRect(x: 0, y: 0, width: w, height: topH))
      paintSide(1, CGRect(x: w - rightW, y: topH, width: rightW, height: midH))
      paintSide(2, CGRect(x: 0, y: h - botH, width: w, height: botH))
      paintSide(3, CGRect(x: 0, y: topH, width: leftW, height: midH))
      while borderLayers.count > used { borderLayers.removeLast().removeFromSuperlayer() }
      return
    }

    // Full path: rounded per-corner + per-side mitered border ring (matching `apple/swift/Style.swift`).
    let ring = CGMutablePath()
    ring.addPath(outerPath(bounds.size))
    if w > l + rt && h > t + b {
      ring.addPath(innerPath(CGRect(x: l, y: t, width: w - l - rt, height: h - t - b)))
    }
    let rgba = colors[first]
    if (0..<4).allSatisfy({ widths[$0] == 0 || colors[$0] == rgba }) {
      guard (rgba & 255) != 0 else { return Self.clear(&borderLayers) }
      let edge: CAShapeLayer
      if borderLayers.count == 1, let reused = borderLayers[0] as? CAShapeLayer, reused.mask == nil
      {
        edge = reused
      } else {
        Self.clear(&borderLayers)
        edge = Self.suppress(CAShapeLayer())
        edge.fillRule = .evenOdd
        layer.addSublayer(edge)
        borderLayers.append(edge)
      }
      if edge.frame != bounds { edge.frame = bounds }
      if edge.contentsScale != scale { edge.contentsScale = scale }
      edge.path = ring
      if !macCGColorMatchesRGBA(edge.fillColor, rgba) { edge.fillColor = packedCGColor(rgba) }
      return
    }
    Self.clear(&borderLayers)
    let (across, down) = (max(0.001, l + rt), max(0.001, t + b))
    let (tl, tr, br, bl) = (
      CGPoint.zero, CGPoint(x: w, y: 0), CGPoint(x: w, y: h), CGPoint(x: 0, y: h)
    )
    let own: [CGRect] = [
      CGRect(x: 0, y: 0, width: w, height: max(0, h - b)),
      CGRect(x: min(l, w), y: 0, width: max(0, w - l), height: h),
      CGRect(x: 0, y: min(t, h), width: w, height: max(0, h - t)),
      CGRect(x: 0, y: 0, width: max(0, w - rt), height: h),
    ]
    for side in 0..<4 where widths[side] > 0 {
      let rgba = colors[side]
      guard (rgba & 255) != 0 else { continue }
      let clip = own[side]
      let edge = Self.suppress(CAShapeLayer())
      (edge.frame, edge.bounds, edge.contentsScale) = (clip, clip, scale)
      edge.masksToBounds = true
      (edge.path, edge.fillRule, edge.fillColor) = (ring, .evenOdd, packedCGColor(rgba))
      let g = CGMutablePath()
      if (side & 1 == 0) ? l + rt == 0 : t + b == 0 {
        g.addRect(CGRect(x: 0, y: 0, width: w, height: h))
      } else {
        let (a, c, apex): (CGPoint, CGPoint, CGPoint) =
          switch side {
          case 0: (tl, tr, CGPoint(x: l * w / across, y: t * w / across))
          case 1: (tr, br, CGPoint(x: w - rt * h / down, y: t * h / down))
          case 2: (br, bl, CGPoint(x: l * w / across, y: h - b * w / across))
          default: (bl, tl, CGPoint(x: l * h / down, y: t * h / down))
          }
        g.move(to: a)
        g.addLine(to: c)
        g.addLine(to: apex)
        g.closeSubpath()
      }
      let wedgeMask = Self.suppress(CAShapeLayer())
      (wedgeMask.frame, wedgeMask.bounds, wedgeMask.contentsScale, wedgeMask.path) = (
        clip, clip, scale, g
      )
      edge.mask = wedgeMask
      layer.addSublayer(edge)
      borderLayers.append(edge)
    }
  }
}

// Keep separate layers only for borders the backing layer cannot draw.
// AppKit can place or resize the view after it receives the paint.
@MainActor protocol MacBorderSurface: NSView {
  var edgeLayers: MacBorderLayers? { get set }
}

@MainActor final class MacBorderLayers {
  private var border: MacBoxBorder
  private weak var owner: CALayer?
  private var bounds = CGRect.null
  private var scale: CGFloat = 0
  private var layers: [CALayer] = []
  private var mask: CAShapeLayer?

  init(_ border: MacBoxBorder) { self.border = border }

  func clear() {
    MacBoxBorder.clear(&layers)
    if let mask, owner?.mask === mask { owner?.mask = nil }
    (owner, bounds, scale) = (nil, .null, 0)
  }

  func layout(_ view: NSView, applying next: MacBoxBorder? = nil) {
    if let next, border != next {
      border = next
      bounds = .null
    }
    guard let layer = view.layer else { return }
    let nextScale =
      view.window.map { macRasterScale(view, $0.backingScaleFactor) } ?? layer.contentsScale
    guard owner !== layer || bounds != view.bounds || scale != nextScale else { return }
    if owner !== layer || view.bounds.isEmpty { clear() }
    (owner, bounds, scale) = (layer, view.bounds, nextScale)
    guard !bounds.isEmpty else { return }
    if !border.sameRadius {
      let shape = mask ?? MacBoxBorder.suppress(CAShapeLayer())
      if shape.frame != bounds { shape.frame = bounds }
      if shape.contentsScale != scale { shape.contentsScale = scale }
      shape.path = border.outerPath(bounds.size)
      if layer.mask !== shape { layer.mask = shape }
      mask = shape
    } else if let mask {
      if layer.mask === mask { layer.mask = nil }
      self.mask = nil
    }
    border.draw(on: layer, bounds: bounds, scale: scale, layers: &layers)
  }
}

extension MacBorderSurface {
  func applySurfacePaint(
    _ paint: ExactScenePaint?, dark: Bool, clampRadius: Bool = false,
    curve: CALayerCornerCurve = .continuous
  ) {
    guard let layer else { return }
    let border = paint.map { MacBoxBorder(p: $0, dark: dark) }
    let uniform = border?.uniform ?? true
    let bg = paint.map { dark ? $0.background_dark : $0.background_light } ?? 0
    var radius = border.map { $0.sameRadius ? $0.maxRadius : 0 } ?? 0
    if clampRadius { radius = min(radius, min(bounds.width, bounds.height) * 0.5) }
    let width = uniform ? (border?.top ?? 0) : 0
    let edge = width > 0 ? (border?.colors[0] ?? 0) : 0
    MacBoxBorder.paintUniform(
      layer,
      bg: macCGColorMatchesRGBA(layer.backgroundColor, bg)
        ? layer.backgroundColor : (bg & 255 != 0 ? packedCGColor(bg) : nil),
      radius: radius, width: width,
      border: macCGColorMatchesRGBA(layer.borderColor, edge)
        ? layer.borderColor : (edge & 255 != 0 ? packedCGColor(edge) : nil),
      curve: curve)
    if let border, !uniform {
      if edgeLayers == nil { edgeLayers = MacBorderLayers(border) }
      edgeLayers?.layout(self, applying: border)
    } else if let old = edgeLayers {
      old.clear()
      edgeLayers = nil
    }
  }
}
