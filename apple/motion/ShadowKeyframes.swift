import UIKit

private func shadowTrack(_ key: String) -> Bool {
  key.hasSuffix(".opacity") || key.contains(".transform.")
}

typealias KeyframePaint = (paint: CALayer?, shadows: [CALayer])

@MainActor func keyframePaint(_ paint: CALayer?, _ host: SessionView, _ id: UInt32) -> KeyframePaint
{
  (paint, outerShadowLayers(host, id))
}

func cancelKeyframePaint(_ layers: KeyframePaint, _ key: String, _ cancel: (CALayer) -> Void) {
  if let paint = layers.paint { cancel(paint) }
  if shadowTrack(key) { layers.shadows.forEach(cancel) }
}

// All siblings share a local clock.
func siblingTime(_: Int, _ now: Double?) -> Double? { now }

// A new outer shadow joins the running tracks. Only the owner signals completion.
@MainActor func inheritShadowKeyframes(_ owner: CALayer, _ shadow: CALayer) {
  for key in owner.animationKeys() ?? []
  where key.hasPrefix("exact.keyframe.") && shadowTrack(key) {
    guard let track = owner.animation(forKey: key)?.copy() as? CAKeyframeAnimation else { continue }
    track.delegate = nil
    shadow.add(track, forKey: key)
  }
}
