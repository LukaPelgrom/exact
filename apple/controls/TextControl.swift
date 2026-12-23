import UIKit

// Inline controls leave their words to the paragraph. A standalone control owns its label.
final class TextControl: SceneControlBase {
  let label = PlatformLabel()

  override func layoutSubviews() {
    super.layoutSubviews()
    label.frame = bounds
  }

  func apply(_ host: SessionView, _ id: UInt32) {
    if label.superview == nil {
      label.numberOfLines = 0
      label.isAccessibilityElement = false
      addSubview(label)
    }
    #if HREFS
      let ink: ExactSceneTextColour? = host.snapshot?.row(id, .textcolour)
      let colour =
        ink.map { host.packedControlColour($0.light, $0.dark) }
        ?? (host.snapshot?.row(id, .href) as ExactSceneHref? == nil ? .label : .link)
    #elseif APPEARANCE
      let colour = host.labelInk(host.snapshot?.row(id, .textcolour))
    #else
      let colour = UIColor.label
    #endif
    if label.textColor != colour { label.textColor = colour }
    host.applyLabel(label, id)
  }
}
