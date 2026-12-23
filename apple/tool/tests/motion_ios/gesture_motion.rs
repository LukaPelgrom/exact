use super::{anim_op, wire};

pub(super) fn checks() -> String {
    let mut hold = anim_op("hold", 0., 0., 1., 0, 1, false, 1., 0.55);
    hold.stops[1].scale = Some(2.);
    let hold_wire = wire(&[hold], &[]);
    let mut angle = anim_op("angle", 0., 0., 1., 0, 1, false, 1., 1.);
    for stop in &mut angle.stops {
        stop.opacity = None;
        stop.rotate = Some(stop.offset * 90.);
    }
    let angle_wire = wire(&[angle], &[]);
    format!(
        r#"
  let gesture = GestureProbe(session, btnId)
  let motion = MotionHost.attached(to: session)!
  motion.reduceMotionOverride = false
  let fill = CALayer()
  control.layer.insertSublayer(fill, at: 0)
  session.layers[btnId] = fill
  session.syncMotionApply([btnId])
  triggerEvent(control, .touchDown)
  check(abs(control.layer.opacity - 0.4) < 0.001 && fill.opacity == 1,
    "paint inside the pressed control faded twice")
  check(CATransform3DIsIdentity(fill.transform) && fill.animation(forKey: "exact.press.transform") == nil,
    "paint inside the pressed control scaled twice")
  check(fill.backgroundColor != nil, "the press colour missed the nested fill")
  triggerEvent(control, .touchUpOutside)
  session.syncMotionApply([btnId])
  check(fill.animation(forKey: "exact.press.opacity") == nil, "nested paint copied the release")
  fill.removeFromSuperlayer()
  session.layers[btnId] = paintLayer

  func checkPressCurve(_ expected: Bool) {{
    let key = "exact.press.transform"
    let curve = control.layer.animation(forKey: key) as? CABasicAnimation
    check((curve != nil) == expected, "unexpected press curve on the control")
    for layer in [paintLayer, gesture.hostSession.shadow] {{
      let other = layer.animation(forKey: key) as? CABasicAnimation
      check(curve?.duration == other?.duration &&
        (curve?.fromValue as? NSValue) == (other?.fromValue as? NSValue) &&
        (curve?.toValue as? NSValue) == (other?.toValue as? NSValue),
        "paint or shadow departed from the press curve")
    }}
  }}

  // The first shadow and border can appear separately during release.
  session.layers.removeValue(forKey: btnId)
  triggerEvent(control, .touchDown)
  triggerEvent(control, .touchUpOutside)
  CATransaction.flush()
  func checkRelease(_ layer: CALayer, _ key: String) {{
    let live = control.layer.animation(forKey: key) as? CABasicAnimation
    let joined = layer.animation(forKey: key) as? CABasicAnimation
    check(live != nil && joined?.beginTime == live?.beginTime &&
      joined?.duration == live?.duration &&
      (joined?.fromValue as? NSValue) == (live?.fromValue as? NSValue) &&
      (joined?.toValue as? NSValue) == (live?.toValue as? NSValue),
      "the new sibling missed the release curve for \(key)")
  }}
  let newShadow = gesture.hostSession.shadow
  session.outerShadows[btnId] = [newShadow]
  session.syncMotionApply([btnId])
  checkRelease(newShadow, "exact.press.transform")
  check(newShadow.animation(forKey: "exact.press.opacity") == nil,
    "the shadow inherited the button's opacity")
  let border = CALayer()
  session.layer.addSublayer(border)
  session.layers[btnId] = border
  border.transform = control.layer.transform
  border.opacity = control.layer.opacity
  session.syncMotionApply([btnId])
  checkRelease(border, "exact.press.transform")
  checkRelease(border, "exact.press.opacity")
  border.removeFromSuperlayer()
  session.layers[btnId] = paintLayer

  // The box presenter writes all three model layers before motion sees the delta.
  let nextBox = ExactSceneTransform(
    node: btnId, tx: 0, ty: 0, tx_pct: 0, ty_pct: 0, tz: 0, angle: 45)
  for (current, next) in [(turned, Optional(nextBox)), (nextBox, nil)] {{
    triggerEvent(control, .touchDown)
    triggerEvent(control, .touchUpOutside)
    session.reapplyMotionTransforms(MockRevision(transforms: [current]))
    checkPressCurve(true)
    snap.transforms[btnId] = next
    let target = next == nil ? CATransform3DIdentity : CATransform3DMakeRotation(.pi / 4, 0, 0, 1)
    let delta = next.map {{ MockRevision(transforms: [$0]) }} ?? MockRevision(removals: [
      ExactSceneRemoval(key: UInt64(btnId), table: SceneTable.transform.rawValue)
    ])
    let layers = [control.layer, paintLayer, gesture.hostSession.shadow]
    for layer in layers {{ layer.transform = target }}
    session.reapplyMotionTransforms(delta)
    for layer in layers {{
      check(layer.animation(forKey: "exact.press.transform") == nil &&
        CATransform3DEqualToTransform(layer.transform, target), "release masked the new box pose")
    }}
    for layer in [control.layer, paintLayer] {{
      check(layer.animation(forKey: "exact.press.opacity") != nil,
        "a transform edit stopped the opacity release")
    }}
  }}

  // Removing the gesture can return to identity without publishing a box row.
  for (angle, alpha) in [(Float(0), 0.8), (45, 0.8), (0, 0.35)] {{
    session.gesture = gesture
    snap.gestures[btnId] = ExactSceneGesture(rotate: angle)
    gesture.values = [0, 0, 1, Double(angle), alpha, -1]
    gesture.sampleAndApply(now: CACurrentMediaTime())
    triggerEvent(control, .touchDown)
    triggerEvent(control, .touchUpOutside)
    checkPressCurve(true)
    snap.gestures.removeValue(forKey: btnId)
    gesture.close(returningTo: session)
    session.gesture = nil
    session.syncMotionApply([btnId])
    session.reapplyMotionTransforms(MockRevision(removals: [
      ExactSceneRemoval(key: UInt64(btnId), table: SceneTable.gesture.rawValue)
    ]))
    for layer in [control.layer, paintLayer, gesture.hostSession.shadow] {{
      check(CATransform3DIsIdentity(layer.transform) &&
        (layer.animation(forKey: "exact.press.transform") != nil) == (angle == 0),
        "wrong release curve after gesture removal at \(angle)")
    }}
    for layer in [control.layer, paintLayer] {{
      check((layer.animation(forKey: "exact.press.opacity") != nil) == (alpha == 0.8),
        "wrong opacity release after gesture removal at \(alpha)")
    }}
  }}
  session.gesture = gesture
  gesture.values = [7, 9, 2, -90, 0.8, -1]
  triggerEvent(control, .touchDown)
  let held = control.layer.transform
  check(abs(held.m12 + 1.9) < 0.001 && abs(held.m41 - 7) < 0.001,
    "the press scales the current gesture pose")
  gesture.sampleAndApply(now: 1)
  checkPressCurve(true)
  gesture.values[3] = 90
  gesture.sampleAndApply(now: 2)
  checkPressCurve(false)
  for layer in [control.layer, paintLayer] {{
    check(abs(layer.transform.m12 - 1.9) < 0.001 && abs(layer.opacity - 0.4) < 0.001,
      "a gesture sample lost a press channel")
  }}
  triggerEvent(control, .touchUpOutside)
  checkPressCurve(true)
  check(abs(control.layer.transform.m12 - 2) < 0.001 && abs(paintLayer.transform.m12 - 2) < 0.001,
    "release uses the latest gesture angle on both layers")
  check(abs((session.shadowTransforms[btnId]?.m12 ?? 0) - 2) < 0.001,
    "the shadow follows the gesture on release")
  gesture.values = [7, 9, 1, 0, 0.6, -1]
  gesture.sampleAndApply(now: 3)
  checkPressCurve(false)
  for layer in [control.layer, paintLayer] {{
    check(layer.animation(forKey: "exact.press.opacity") == nil, "release hid a moving gesture")
  }}

  // A sibling's display link samples this gesture even when only the angle changes.
  snap.keyframeAnims[btnId] = ExactSceneKeyframeAnim(node: btnId, flags: 1)
  snap.gestures[btnId] = ExactSceneGesture(tx: 7, ty: 9)
  snap.keyframeWires[btnId] = Array({hold_wire:?}.utf8)
  session.syncMotionApply([btnId])
  check(abs(control.layer.transform.m11 - 2) < 0.001 && abs(control.alpha - 0.55) < 0.001,
    "the forwards keyframe did not commit")
  func sampleHeld(_ angle: Double, _ scale: CGFloat, _ alpha: Float) {{
    gesture.values[3] = angle
    gesture.sampleAndApply(now: CACurrentMediaTime())
    for layer in [control.layer, paintLayer, gesture.hostSession.shadow] {{
      check(abs(layer.transform.m12 - scale) < 0.001 && layer.transform.m41 == 7,
        "gesture lost held scale or translation")
    }}
    check(abs(paintLayer.opacity - alpha) < 0.001 && abs(control.layer.opacity - alpha) < 0.001,
      "gesture lost held opacity")
  }}
  sampleHeld(90, 2, 0.55)
  triggerEvent(control, .touchDown)
  sampleHeld(-90, -1.9, 0.275)
  triggerEvent(control, .touchUpOutside)
  sampleHeld(90, 2, 0.55)
  gesture.values[2] = 1.25
  session.syncMotionApply([btnId])
  sampleHeld(90, 2, 0.55)
  snap.gestures[btnId]?.scale = 1.5
  gesture.values[4] = 0.75
  snap.effects[btnId]?.opacity = 0.75
  session.syncMotionApply([btnId])
  // The target has changed before the spring can supply a new sample.
  sampleHeld(-90, -1.25, 0.75)
  gesture.values[2] = 1.5
  sampleHeld(-90, -1.5, 0.75)
  snap.gestures.removeValue(forKey: btnId)
  session.gesture = nil

  // The box and gesture encode the same angle with opposite signs.
  let box = ExactSceneTransform(
    node: btnId, tx: 0, ty: 0, tx_pct: 0, ty_pct: 0, tz: 0, angle: 45, axis_z: -1)
  snap.transforms[btnId] = box
  snap.keyframeWires[btnId] = Array({angle_wire:?}.utf8)
  func checkAngle(_ degrees: CGFloat, _ step: String) {{
    for layer in [control.layer, paintLayer] {{
      let t = layer.transform
      check(abs(t.m11 - cos(degrees * .pi / 180)) < 0.001 &&
        abs(t.m12 - sin(degrees * .pi / 180)) < 0.001, "held angle at \(step)")
    }}
  }}
  session.syncMotionApply([btnId])
  checkAngle(90, "commit")
  func attach() {{
    snap.transforms.removeValue(forKey: btnId)
    snap.gestures[btnId] = ExactSceneGesture(rotate: -45)
    session.gesture = gesture
    gesture.values = [0, 0, 1, -45, 0.75, -1]
    session.syncMotionApply([btnId])
    gesture.sampleAndApply(now: CACurrentMediaTime())
  }}
  attach()
  checkAngle(90, "attachment")
  gesture.values[3] = -10
  session.syncMotionApply([btnId])
  gesture.sampleAndApply(now: CACurrentMediaTime())
  checkAngle(90, "live sample")
  snap.gestures.removeValue(forKey: btnId)
  session.gesture = nil
  snap.transforms[btnId] = box
  session.reapplyMotionTransforms(MockRevision(transforms: [box]))
  checkAngle(90, "detachment")
  attach()
  snap.gestures[btnId]?.rotate = 30
  session.syncMotionApply([btnId])
  gesture.sampleAndApply(now: CACurrentMediaTime())
  checkAngle(-45, "start of spring")
  gesture.values[3] = 30
  gesture.sampleAndApply(now: CACurrentMediaTime())
  checkAngle(30, "authored change")
  snap.gestures.removeValue(forKey: btnId)
  session.gesture = nil
  session.outerShadows.removeValue(forKey: btnId)
  motion.reduceMotionOverride = nil
  snap.keyframeAnims.removeValue(forKey: btnId)
  snap.keyframeWires.removeValue(forKey: btnId)
"#
    )
}
