import UIKit

@MainActor func independentLayer(_ paint: CALayer?, beside view: UIView?) -> CALayer? {
  if let view, paint?.superlayer === view.layer { return nil }
  return paint
}
