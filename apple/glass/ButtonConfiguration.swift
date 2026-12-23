import UIKit

enum ButtonImageKey: Equatable {
  case none
  #if IMAGES
    case scene(AnyHashable)
    case direct(UIImage?, UIImage.SymbolConfiguration?)
    static func == (lhs: Self, rhs: Self) -> Bool {
      switch (lhs, rhs) {
      case (.none, .none): return true
      case (.scene(let a), .scene(let b)): return a == b
      case (.direct(let ai, let ac), .direct(let bi, let bc)): return ai === bi && ac == bc
      default: return false
      }
    }
  #endif
}

struct ButtonFaceOverride: Equatable {
  static let borderedProminent: UInt32 = 8

  var style: UInt32 = 0
  var controlSize: UInt32 = 0
  var imagePlacement: UInt32 = 0
  var flags: UInt32 = 0
  var imagePadding: Float = 0
  var insetTop: Float = 0
  var insetRight: Float = 0
  var insetBottom: Float = 0
  var insetLeft: Float = 0
  var cornerStyle: UInt32 = 0
  var cornerRadius: Float = 0
  var textAlign: UInt32 = 0
  var lineBreak: UInt32 = 0
  var tintLight: UInt32 = 0
  var tintDark: UInt32 = 0

  var tintPair: (light: UInt32, dark: UInt32)? {
    guard flags & (1 << 6) != 0, (tintLight | tintDark) & 255 != 0 else { return nil }
    return (tintLight, tintDark)
  }
}

struct ButtonFaceSignature: Equatable {
  let face: ButtonFaceOverride?
  let disabledStyled, isSelected, isRtl: Bool
  let title: String?
  let titleFont: UIFont?
  let titleInk: UInt64?
  let contentSizeCategory: UIContentSizeCategory
  let legibilityWeight: UILegibilityWeight
  let image: ButtonImageKey
  #if TEXT_STYLES
    let textStyle: ExactSceneTextStyle?
    static func == (l: Self, r: Self) -> Bool {
      guard l.face == r.face, l.disabledStyled == r.disabledStyled,
        l.isSelected == r.isSelected, l.isRtl == r.isRtl, l.title == r.title,
        l.titleFont == r.titleFont, l.titleInk == r.titleInk,
        l.contentSizeCategory == r.contentSizeCategory,
        l.legibilityWeight == r.legibilityWeight, l.image == r.image
      else { return false }
      guard let a = l.textStyle, let b = r.textStyle else {
        return l.textStyle == nil && r.textStyle == nil
      }
      return withUnsafeBytes(of: a) { ab in withUnsafeBytes(of: b) { ab.elementsEqual($0) } }
    }
  #endif
}

func negatedEdgeInsets(_ top: Float, _ left: Float, _ bottom: Float, _ right: Float) -> UIEdgeInsets
{
  UIEdgeInsets(
    top: -CGFloat(top), left: -CGFloat(left), bottom: -CGFloat(bottom), right: -CGFloat(right))
}

@MainActor
func buttonConfiguration(style: UInt32, size: UInt32) -> UIButton.Configuration {
  var configuration = platformConfiguration(style)
  if size != 0 {
    configuration.titleLineBreakMode = .byWordWrapping
  }
  switch size {
  case 1: configuration.buttonSize = .mini
  case 2: configuration.buttonSize = .small
  case 3: configuration.buttonSize = .medium
  case 4: configuration.buttonSize = .large
  default: break
  }
  return configuration
}

@MainActor
private func platformConfiguration(_ style: UInt32) -> UIButton.Configuration {
  // Ordinals match 1 + index in `kernel/tables/schema.json` `buttonStyles`:
  // 1 plain, 2 gray, 3 tinted, 4 filled, 5 borderless, 6 bordered,
  // 7 bordered-tinted, 8 bordered-prominent, 9 glass, 10 prominent-glass,
  // 11 clear-glass, 12 prominent-clear-glass.
  switch style {
  case 1: return .plain()
  case 2: return .gray()
  case 3: return .tinted()
  case 4: return .filled()
  case 5: return .borderless()
  case 6: return .bordered()
  case 7: return .borderedTinted()
  case ButtonFaceOverride.borderedProminent: return .borderedProminent()
  case 9:
    if #available(iOS 26.0, *) { return .glass() }
    return .bordered()
  case 10:
    if #available(iOS 26.0, *) { return .prominentGlass() }
    return .borderedProminent()
  case 11:
    if #available(iOS 26.0, *) { return .clearGlass() }
    return .bordered()
  case 12:
    if #available(iOS 26.0, *) { return .prominentClearGlass() }
    return .borderedProminent()
  default: return .plain()
  }
}

@MainActor
func applyButtonFaceOverrides(
  _ config: inout UIButton.Configuration, on button: UIButton,
  face: ButtonFaceOverride?, isRtl: Bool
) {
  let textAlign = face?.textAlign ?? 0
  let horizontal: UIControl.ContentHorizontalAlignment
  switch textAlign {
  case 1:
    horizontal = .leading
    config.titleAlignment = .leading
  case 2:
    horizontal = .trailing
    config.titleAlignment = .trailing
  case 3:
    horizontal = .left
    config.titleAlignment = isRtl ? .trailing : .leading
  case 4:
    horizontal = .right
    config.titleAlignment = isRtl ? .leading : .trailing
  case 5:
    horizontal = .center
    config.titleAlignment = .center
  default:
    horizontal = .center
    config.titleAlignment = .automatic
  }
  if button.contentHorizontalAlignment != horizontal {
    button.contentHorizontalAlignment = horizontal
  }
  button.tintAdjustmentMode = .automatic
  guard let face else { return }
  switch face.imagePlacement {
  case 1: config.imagePlacement = .leading
  case 2: config.imagePlacement = .trailing
  case 3: config.imagePlacement = .top
  case 4: config.imagePlacement = .bottom
  default: break
  }
  if face.flags & (1 << 4) != 0 {
    config.imagePadding = CGFloat(face.imagePadding)
  }
  if face.flags & 0xF != 0 {
    var insets = config.contentInsets
    if face.flags & 1 != 0 { insets.top = CGFloat(face.insetTop) }
    if face.flags & 4 != 0 { insets.bottom = CGFloat(face.insetBottom) }
    let leftBit: UInt32 = 8
    let rightBit: UInt32 = 2
    let leadBit = isRtl ? rightBit : leftBit
    let trailBit = isRtl ? leftBit : rightBit
    if face.flags & leadBit != 0 {
      insets.leading = CGFloat(isRtl ? face.insetRight : face.insetLeft)
    }
    if face.flags & trailBit != 0 {
      insets.trailing = CGFloat(isRtl ? face.insetLeft : face.insetRight)
    }
    config.contentInsets = insets
  }
  switch face.cornerStyle {
  case 1: config.cornerStyle = .dynamic
  case 2: config.cornerStyle = .small
  case 3: config.cornerStyle = .medium
  case 4: config.cornerStyle = .large
  case 5: config.cornerStyle = .capsule
  case 6:
    config.cornerStyle = .fixed
    config.background.cornerRadius = CGFloat(face.cornerRadius)
  default:
    if face.flags & (1 << 5) != 0 {
      config.cornerStyle = .fixed
      config.background.cornerRadius = CGFloat(face.cornerRadius)
    }
  }
  switch face.lineBreak {
  case 1: config.titleLineBreakMode = .byTruncatingTail
  case 2: config.titleLineBreakMode = .byWordWrapping
  default: break
  }
}

@MainActor
func applyButtonImage(
  _ config: inout UIButton.Configuration, rawImage: UIImage?, symbolTint: UIColor?,
  symbolConfig: UIImage.SymbolConfiguration?, isGlassStyle: Bool
) {
  if let tint = symbolTint, let rawImage {
    if isGlassStyle {
      config.image = rawImage.withTintColor(tint, renderingMode: .alwaysOriginal)
    } else {
      config.image = rawImage
      config.imageColorTransformer = UIConfigurationColorTransformer { _ in tint }
    }
  } else {
    config.image = rawImage
  }
  config.preferredSymbolConfigurationForImage = symbolConfig
}

#if TEXT_STYLES
  @MainActor
  func applyButtonTitleTextStyle(
    _ config: inout UIButton.Configuration, explicitFont: UIFont?, textRow: ExactSceneTextStyle?,
    traits: UITraitCollection, familyFont: () -> UIFont, styledFont: @escaping (UIFont) -> UIFont
  ) {
    var (hasFontDelta, deco, kern): (Bool, UInt32, Float) = (false, 0, 0)
    var customFamilyFont: UIFont? = nil
    if let textRow {
      #if TYPOGRAPHY
        (deco, kern) = (textRow.decoration, textRow.spacing)
        hasFontDelta =
          explicitFont == nil
          && (textRow.weight != 0 || textRow.slant != 0 || textRow.numeric != 0
            || textRow.family != 0)
        customFamilyFont = textRow.family != 0 ? familyFont() : nil
      #else
        hasFontDelta = explicitFont == nil && textRow.weight != 0
      #endif
    }
    applyButtonTitleAttributes(
      &config, explicitFont: explicitFont, hasFontDelta: hasFontDelta, deco: deco, kern: kern,
      fallbackFont: UIFont.preferredFont(forTextStyle: .body, compatibleWith: traits),
      customFamilyFont: customFamilyFont, styledFont: styledFont)
  }
#endif

@MainActor
func applyButtonTitleAttributes(
  _ config: inout UIButton.Configuration, explicitFont: UIFont?, hasFontDelta: Bool,
  deco: UInt32, kern: Float, fallbackFont: UIFont, customFamilyFont: UIFont?,
  styledFont: ((UIFont) -> UIFont)?
) {
  if let explicitFont {
    config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
      var out = incoming
      out.font = explicitFont
      return out
    }
  }
  guard hasFontDelta || deco != 0 || kern != 0 else { return }
  let prior = config.titleTextAttributesTransformer
  config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
    var out = prior?(incoming) ?? incoming
    if hasFontDelta {
      let base = out.font ?? fallbackFont
      if let customFamilyFont {
        out.font = customFamilyFont.withSize(base.pointSize)
      } else if let styledFont {
        out.font = styledFont(base)
      }
    }
    if deco & 1 != 0 { out.uiKit.underlineStyle = .single }
    if deco & 2 != 0 { out.uiKit.strikethroughStyle = .single }
    if kern != 0 { out.uiKit.kern = CGFloat(kern) }
    return out
  }
}

#if VISUAL_STYLE
  @MainActor
  func applyDisabledButtonStyle(
    _ config: inout UIButton.Configuration, on button: UIButton,
    style: UInt32, isSelected: Bool, isGlassStyle: Bool, hasSymbolTint: Bool
  ) {
    let keepFill =
      style == 4 || style == ButtonFaceOverride.borderedProminent || (isSelected && !isGlassStyle)
    if keepFill { config.background.backgroundColor = config.baseBackgroundColor }
    let foreground = config.baseForegroundColor
    guard foreground != nil || keepFill || !isGlassStyle else { return }
    let fill = config.baseBackgroundColor
    let resolvedInk = { [weak button] in
      if let foreground { return foreground }
      if keepFill {
        return (fill ?? button?.tintColor ?? .tintColor)
          .contrastingForeground(with: button?.traitCollection ?? .current)
      }
      return button?.tintColor ?? .tintColor
    }
    let titleTransform = config.titleTextAttributesTransformer
    config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
      var attributes = titleTransform?(incoming) ?? incoming
      attributes.foregroundColor = resolvedInk()
      return attributes
    }
    if !hasSymbolTint {
      config.imageColorTransformer = UIConfigurationColorTransformer { _ in resolvedInk() }
    }
  }
#endif

extension UIButton {
  func resetSceneConfiguration() {
    contentHorizontalAlignment = .center
    tintAdjustmentMode = .automatic
    configurationUpdateHandler = nil
    configuration = nil
    if image(for: .normal) != nil { setImage(nil, for: .normal) }
    if title(for: .normal) != nil { setTitle(nil, for: .normal) }
  }

  func applySceneConfiguration(_ face: UIButton.Configuration) {
    // Legacy state titles and images override later configuration content on transition.
    if configuration == nil && title(for: .normal) != nil {
      setTitle(nil, for: .normal)
    }
    if configuration == nil && image(for: .normal) != nil {
      setImage(nil, for: .normal)
    }
    configuration = face
    if configurationUpdateHandler != nil { setNeedsUpdateConfiguration() }
  }
}

extension UIColor {
  func contrastingForeground(with traits: UITraitCollection) -> UIColor {
    func linearizeSRGB(_ channel: CGFloat) -> CGFloat {
      let c = min(max(channel, 0), 1)
      return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)
    }

    let base = resolvedColor(with: traits)
    var r: CGFloat = 0
    var g: CGFloat = 0
    var b: CGFloat = 0
    var a: CGFloat = 0
    // Relative luminance crossover where black contrast (L+0.05)/0.05 > white 1.05/(L+0.05).
    let crossover: CGFloat = 0.179128784747792
    if base.getRed(&r, green: &g, blue: &b, alpha: &a) {
      if a < 0.01 { return UIColor.label.resolvedColor(with: traits) }
      let lum =
        0.2126 * linearizeSRGB(r) + 0.7152 * linearizeSRGB(g) + 0.0722 * linearizeSRGB(b)
      return lum > crossover ? .black : .white
    }
    var w: CGFloat = 0
    if base.getWhite(&w, alpha: &a) {
      if a < 0.01 { return UIColor.label.resolvedColor(with: traits) }
      return linearizeSRGB(w) > crossover ? .black : .white
    }
    return .white
  }
}
