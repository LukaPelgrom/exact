import UIKit

private struct ButtonSymbolKey: Hashable {
  let node: UInt32
  let generation: UInt32
  let source: String
  let style: ExactSceneImageStyle?
  let symbolConfig: UIImage.SymbolConfiguration?
  let scale: CGFloat
  let legibilityWeight: UILegibilityWeight
  let layoutDirection: UITraitEnvironmentLayoutDirection
  let scheme: UIUserInterfaceStyle?

  init(
    _ node: UInt32, _ generation: UInt32, _ source: String, _ style: ExactSceneImageStyle?,
    _ symbolConfig: UIImage.SymbolConfiguration?, _ traits: UITraitCollection
  ) {
    (self.node, self.generation, self.source, self.style, self.symbolConfig) = (
      node, generation, source, style, symbolConfig
    )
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
    guard l.node == r.node, l.generation == r.generation, l.source == r.source,
      l.symbolConfig == r.symbolConfig, l.scale == r.scale,
      l.legibilityWeight == r.legibilityWeight, l.layoutDirection == r.layoutDirection,
      l.scheme == r.scheme
    else { return false }
    guard let a = l.style, let b = r.style else { return l.style == nil && r.style == nil }
    return withUnsafeBytes(of: a) { ab in withUnsafeBytes(of: b) { ab.elementsEqual($0) } }
  }

  func hash(into hasher: inout Hasher) {
    hasher.combine(node)
    hasher.combine(generation)
    hasher.combine(source)
    hasher.combine(symbolConfig)
    hasher.combine(scale)
    hasher.combine(legibilityWeight)
    hasher.combine(layoutDirection)
    hasher.combine(scheme)
    hasher.combine(style != nil)
    if let style { withUnsafeBytes(of: style) { hasher.combine(bytes: $0) } }
  }
}

#if TEXT_STYLES
  private func symbolWeight(_ css: UInt32) -> UIImage.SymbolWeight {
    let weights: [UIImage.SymbolWeight] = [
      .ultraLight, .thin, .light, .regular, .medium, .semibold, .bold, .heavy, .black,
    ]
    return weights[min(8, max(0, (Int(css) + 50) / 100 - 1))]
  }
#endif

extension SessionView {
  func buttonSymbolUpdate(
    _ snapshot: Snapshot, _ ids: inout [UInt32], _ button: SceneButton
  ) -> Bool {
    func clear() -> Bool {
      guard
        button.symbolImage != nil || button.image(for: .normal) != nil || button.symbolKey != nil
          || button.symbolTint != nil || button.symbolConfig != nil
      else { return false }
      button.symbolImage = nil
      if button.image(for: .normal) != nil { button.setImage(nil, for: .normal) }
      button.symbolKey = nil
      button.symbolTint = nil
      button.symbolConfig = nil
      return true
    }
    guard let (id, source, style) = buttonSymbolEntry(snapshot, &ids) else { return clear() }
    let symbolConfig: UIImage.SymbolConfiguration?
    if snapshot.font(id) != nil {
      symbolConfig = UIImage.SymbolConfiguration(font: platformFont(id))
    } else {
      #if TEXT_STYLES
        if let weight = textStyle(id)?.weight, weight != 0 {
          symbolConfig = UIImage.SymbolConfiguration(weight: symbolWeight(weight))
        } else {
          symbolConfig = nil
        }
      #else
        symbolConfig = nil
      #endif
    }
    let generation = snapshot.node(id)?.generation ?? 0
    let next = ButtonSymbolKey(id, generation, source, style, symbolConfig, traitCollection)
    let key = AnyHashable(next)
    if button.symbolKey == key, button.symbolImage != nil { return false }
    guard let (image, tint) = styledButtonSymbolParts(source, style) else { return clear() }
    button.symbolImage = image
    button.symbolConfig = symbolConfig
    button.symbolKey = key
    button.symbolTint = tint
    return true
  }

  func buttonSymbolIdentity(_ button: SceneButton) -> (UInt32, UInt32, String)? {
    guard button.symbolImage != nil, let key = button.symbolKey as? ButtonSymbolKey else {
      return nil
    }
    return (key.node, key.generation, key.source)
  }
}
