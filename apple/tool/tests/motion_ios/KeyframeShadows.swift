import UIKit

@MainActor
func checkKeyframeShadows(
  _ session: SessionView, _ snap: Snapshot, _ running: String, _ paused: String,
  _ filled: String, _ background: String
) {
  for id: UInt32 in [503, 501, 502] {
    let nested = id == 503
    let paint = CALayer()
    var shadows = [CALayer(), CALayer()]
    for layer in shadows + [paint] { session.layer.addSublayer(layer) }
    session.layers[id] = paint
    session.outerShadows[id] = shadows
    if id != 502 {
      let view = UIView()
      session.addSubview(view)
      session.views[id] = view
      if nested { view.layer.addSublayer(paint) }
    }
    let face = session.views[id]?.layer ?? paint
    snap.nodes[id] = ExactSceneNode(node: id, generation: 1, width: 80, height: 80)
    snap.keyframeAnims[id] = ExactSceneKeyframeAnim(node: id, flags: 1)
    func play(_ wire: String) {
      snap.keyframeWires[id] = Array(wire.utf8)
      session.syncMotionApply([id])
    }

    play(running)
    let late = CALayer()
    inheritShadowKeyframes(face, late)
    session.layer.insertSublayer(late, below: face)
    shadows.append(late)
    session.outerShadows[id] = shadows
    for path in ["opacity", "transform.translation.y"] {
      let key = "exact.keyframe.0." + path
      let track = face.animation(forKey: key) as? CAKeyframeAnimation
      if nested {
        check(paint.animation(forKey: key) == nil, "nested paint repeats the running \(path)")
      }
      for shadow in shadows {
        let copy = shadow.animation(forKey: key) as? CAKeyframeAnimation
        let values = track?.values as? [NSNumber]
        check(
          values?.count == 2 && copy?.values as? [NSNumber] == values
            && copy?.beginTime == track?.beginTime && copy?.duration == track?.duration
            && copy?.delegate == nil,
          "outer shadow missed the running \(path) track or its clock")
      }
    }
    play(paused)
    if nested {
      check(
        abs(face.opacity * paint.opacity - 0.5) < 0.001
          && abs(face.transform.m42 + paint.transform.m42 - 20) < 0.001,
        "nested paint must inherit opacity and translation exactly once")
    }
    for shadow in shadows {
      check(
        shadow.animationKeys()?.isEmpty != false && abs(shadow.opacity - 0.5) < 0.001
          && abs(shadow.transform.m42 - 20) < 0.001,
        "paused pose must replace both running shadow tracks")
    }
    play(filled)
    for shadow in shadows {
      check(
        abs(shadow.opacity - 0.65) < 0.001 && CATransform3DIsIdentity(shadow.transform),
        "the shadow must keep the final opacity and release translation")
    }
    play(background)
    for shadow in shadows {
      check(
        shadow.opacity == 1 && shadow.animationKeys()?.isEmpty != false,
        "the shadow must recover its opacity without animating the background")
    }
    session.retireMotion(id)
    session.views.removeValue(forKey: id)?.removeFromSuperview()
    session.layers.removeValue(forKey: id)?.removeFromSuperlayer()
    for shadow in shadows { shadow.removeFromSuperlayer() }
    session.outerShadows[id] = nil
  }
}
