import UIKit

private struct ButtonSymbolKey: Hashable {
  let node: UInt32
  let source: String
  let style: ExactSceneImageStyle?
  let font: UIFont
  let scale: CGFloat
  let legibilityWeight: UILegibilityWeight
  let layoutDirection: UITraitEnvironmentLayoutDirection
  let scheme: UIUserInterfaceStyle?

  init(
    _ node: UInt32, _ source: String, _ style: ExactSceneImageStyle?, _ font: UIFont,
    _ traits: UITraitCollection
  ) {
    (self.node, self.source, self.style, self.font) = (node, source, style, font)
    (scale, legibilityWeight, layoutDirection) = (
      traits.displayScale, traits.legibilityWeight, traits.layoutDirection
    )
    #if COLOUR_SCOPES
      scheme = nil
    #else
      scheme = style?.tint == 1 ? traits.userInterfaceStyle : nil
    #endif
  }

  static func == (l: Self, r: Self) -> Bool {
    guard l.node == r.node, l.source == r.source, l.font == r.font, l.scale == r.scale,
      l.legibilityWeight == r.legibilityWeight, l.layoutDirection == r.layoutDirection,
      l.scheme == r.scheme
    else { return false }
    guard let a = l.style, let b = r.style else { return l.style == nil && r.style == nil }
    return withUnsafeBytes(of: a) { ab in withUnsafeBytes(of: b) { ab.elementsEqual($0) } }
  }

  func hash(into hasher: inout Hasher) {
    hasher.combine(node)
    hasher.combine(source)
    hasher.combine(font)
    hasher.combine(scale)
    hasher.combine(legibilityWeight)
    hasher.combine(layoutDirection)
    hasher.combine(scheme)
    hasher.combine(style != nil)
    if let style { withUnsafeBytes(of: style) { hasher.combine(bytes: $0) } }
  }
}

extension SessionView {
  func buttonSymbolUpdate(
    _ snapshot: Snapshot, _ ids: inout [UInt32], _ button: SceneButton
  ) -> Bool {
    func clear() -> Bool {
      guard button.image(for: .normal) != nil || button.symbolKey != nil else { return false }
      button.setImage(nil, for: .normal)
      button.setPreferredSymbolConfiguration(nil, forImageIn: .normal)
      button.symbolKey = nil
      return true
    }
    guard let (id, source, style) = buttonSymbolEntry(snapshot, &ids) else { return clear() }
    let next = ButtonSymbolKey(id, source, style, platformFont(id), traitCollection)
    let key = AnyHashable(next)
    if button.symbolKey == key, button.image(for: .normal) != nil { return false }
    guard let image = styledButtonSymbol(source, style) else { return clear() }
    button.setImage(image, for: .normal)
    button.setPreferredSymbolConfiguration(
      UIImage.SymbolConfiguration(font: next.font), forImageIn: .normal)
    button.symbolKey = key
    return true
  }
}
