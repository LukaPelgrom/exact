import UIKit

@MainActor func groupedPaint(_ host: SessionView, _ id: UInt32) -> Bool {
  guard let view = host.views[id] else { return false }
  return host.layers[id]?.superlayer === view.layer
}

@MainActor func groupPaint(
  _ host: SessionView, _ layer: CALayer, _ node: ExactSceneNode, _ paint: ExactScenePaint
) -> Bool {
  guard let view = host.views[node.node], view is SceneBox || view is SceneControl else {
    return false
  }
  let face = view.layer
  let nested = layer.superlayer === face
  let effect: ExactSceneEffect? = host.snapshot?.row(node.node, .effect)
  // An inset content clip would cut off the border.
  let inside =
    (effect?.opacity ?? 1) < 1 && host.snapshot?.firstChild(node.node) != nil
    && (face.mask == nil
      || (paint.top == 0 && paint.right == 0 && paint.bottom == 0 && paint.left == 0))
  if inside != nested {
    // The fill owns its colour clock in both positions. Only the sibling needs a copy of the pose.
    let source = inside ? layer : face
    for key in source.animationKeys() ?? [] {
      guard let curve = source.animation(forKey: key) as? CAPropertyAnimation,
        let path = curve.keyPath, path == "opacity" || path.hasPrefix("transform")
      else { continue }
      if inside {
        layer.removeAnimation(forKey: key)
      } else if let copy = curve.copy() as? CAPropertyAnimation {
        copy.delegate = nil
        layer.add(copy, forKey: key)
      }
    }
    layer.opacity = inside ? 1 : face.opacity
    layer.transform = inside ? CATransform3DIdentity : face.transform
    if inside {
      layer.zPosition = -CGFloat(1 << 34)
      face.insertSublayer(layer, at: 0)
    } else {
      layer.removeFromSuperlayer()
    }
  }
  if inside { host.frameLayer(layer, host.paintBounds(node.node, view)) }
  return inside
}

func inheritsPose(_: SessionView, _ layer: CALayer, _ layers: [CALayer]) -> Bool {
  layer.superlayer === layers.first
}

func fadeOwner(_ layers: [CALayer]) -> CALayer? {
  guard let paint = layers.last else { return nil }
  return paint.superlayer === layers.first ? layers.first : paint
}
