import UIKit

struct PlainButtonFace: Equatable {
  let title: String
  let font: UIFont
  let dynamicFont: Bool
  let ink: UInt64?
  #if TEXT_STYLES
    let textStyle: ExactSceneTextStyle?
    static func == (l: Self, r: Self) -> Bool {
      guard l.title == r.title, l.font == r.font, l.dynamicFont == r.dynamicFont, l.ink == r.ink
      else { return false }
      guard let a = l.textStyle, let b = r.textStyle else {
        return l.textStyle == nil && r.textStyle == nil
      }
      return withUnsafeBytes(of: a) { ab in withUnsafeBytes(of: b) { ab.elementsEqual($0) } }
    }
  #endif
}

final class SceneButton: SceneButtonBase {
  weak var host: SessionView?
  var slop = UIEdgeInsets.zero
  #if IMAGES
    var symbolKey: AnyHashable?
  #endif
  var plainFace: PlainButtonFace?
  var plainDisabled: (styled: Bool, ink: UInt64?) = (false, nil)
  func clearPlainState() {
    if plainDisabled.styled {
      (adjustsImageWhenDisabled, tintAdjustmentMode) = (true, .automatic)
      setTitleColor(nil, for: .disabled)
    }
    (plainFace, plainDisabled) = (nil, (false, nil))
  }
  override func tintColorDidChange() {
    super.tintColorDidChange()
    if configurationUpdateHandler != nil { setNeedsUpdateConfiguration() }
  }
  override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
    bounds.inset(by: slop).contains(point)
  }
}
extension SessionView {
  func resetRecycledButton(_ view: UIView) {
    guard let button = view as? SceneButton else { return }
    button.slop = .zero
    #if IMAGES
      button.symbolKey = nil
    #endif
    button.clearPlainState()
    button.tintAdjustmentMode = .automatic
    button.adjustsImageWhenDisabled = true
    if button.image(for: .normal) != nil {
      button.setImage(nil, for: .normal)
      button.setPreferredSymbolConfiguration(nil, forImageIn: .normal)
    }
    if button.configurationUpdateHandler != nil { button.configurationUpdateHandler = nil }
    if button.configuration != nil { button.configuration = nil }
    if let label = button.titleLabel {
      clearAttributedForTypography(self, label)
      button.setTitle(nil, for: .normal)
      label.textAlignment = .natural
      label.numberOfLines = 1
      label.lineBreakMode = .byTruncatingMiddle
    }
  }
  func buttonFace(
    _ id: UInt32, symbolUpdate: ((Snapshot, inout [UInt32], SceneButton) -> Bool)? = nil
  ) {
    guard let snapshot = snapshot, let button = views[id] as? SceneButton else { return }
    var ids = snapshot.subtree([id])
    // Resolve the symbol before the title so the two fonts stay independent.
    let symbolChanged = symbolUpdate?(snapshot, &ids, button) ?? false
    let slop: ExactSceneSlop? = snapshot.row(id, .slop)
    button.slop =
      slop.map {
        UIEdgeInsets(
          top: -CGFloat($0.top), left: -CGFloat($0.left), bottom: -CGFloat($0.bottom),
          right: -CGFloat($0.right))
      } ?? .zero
    if button.configuration != nil || usesButtonMaterialStyle(self, id) { button.clearPlainState() }
    // A configured button owns its title label. Clearing its attributed
    // text here can erase the foreground that UIKit chose for the fill.
    guard button.configuration == nil && !usesButtonMaterialStyle(self, id) else { return }
    let caption = snapshot.buttonCaption(ids)
    let titleNode = caption.first ?? id
    let size = snapshot.font(titleNode)
    let dynamicFont = size == nil
    let ink = snapshot.buttonTitleInk(caption.first, button: id)
    let inkKey = ink.map { (UInt64($0.light) << 32) | UInt64($0.dark) }
    func defaultFont() -> UIFont {
      let body = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traitCollection)
      return size.map { body.withSize(CGFloat($0)) } ?? body
    }
    #if TEXT_STYLES
      let textRow = textStyle(titleNode)
      let font = textRow != nil ? platformFont(titleNode) : defaultFont()
      let face = PlainButtonFace(
        title: caption.title, font: font, dynamicFont: dynamicFont, ink: inkKey, textStyle: textRow)
    #else
      let font = defaultFont()
      let face = PlainButtonFace(
        title: caption.title, font: font, dynamicFont: dynamicFont, ink: inkKey)
    #endif
    if button.plainFace == face {
      if symbolChanged { invalidateHatchFace(self, id) }
      return
    }
    button.plainFace = face
    if let label = button.titleLabel { clearAttributedForTypography(self, label) }
    button.setTitle(caption.title, for: .normal)
    button.titleLabel?.adjustsFontForContentSizeCategory = dynamicFont
    button.titleLabel?.font = font
    #if TEXT_STYLES
      if textRow != nil, let label = button.titleLabel { styleText(label, titleNode) }
    #endif
    button.setTitleColor(ink.map { packedControlColour($0.light, $0.dark) }, for: .normal)
    invalidateHatchFace(self, id)
  }
}
private func clearAttributedForTypography(_: some UIView, _: UILabel) {}
@MainActor private func usesButtonMaterialStyle(_: some UIView, _: UInt32) -> Bool { false }
@MainActor @inline(__always) private func invalidateHatchFace<T: UIView>(_: T, _: UInt32) {}
