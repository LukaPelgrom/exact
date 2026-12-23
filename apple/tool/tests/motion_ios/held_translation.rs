use super::wire;
use exact_scene::motion::{WireAnim, WireEasing, WireStop};

pub(super) fn checks() -> String {
    let stop = |offset| WireStop {
        offset,
        easing: None,
        opacity: None,
        translate: Some([0.0, 0.0, 50.0 * offset, 0.0]),
        scale: None,
        rotate: None,
        background: None,
    };
    let pct_translate_wire = wire(
        &[WireAnim {
            name: "pctSlide".into(),
            duration_ms: 100.0,
            delay_ms: 0.0,
            iterations: 1.0,
            infinite: false,
            paused: false,
            direction: 0,
            fill_mode: 1,
            easing: WireEasing::Linear,
            stops: vec![stop(0.0), stop(1.0)],
        }],
        &[],
    );

    format!(
        r#"
  let pctId: UInt32 = 41
  let pctView = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 40))
  session.addSubview(pctView)
  session.views[pctId] = pctView
  snap.nodes[pctId] = ExactSceneNode(node: pctId, generation: 1, width: 200, height: 40)
  snap.keyframeAnims[pctId] = ExactSceneKeyframeAnim(node: pctId, flags: 1)
  snap.keyframeWires[pctId] = Array({pct_translate_wire:?}.utf8)
  session.syncMotionApply([pctId])
  let translationKey = "exact.keyframe.0.transform.translation.x"
  if let animObj = pctView.layer.animation(forKey: translationKey),
    let delegate = animObj.delegate
  {{
    delegate.animationDidStop?(animObj, finished: true)
  }} else {{
    check(false, "the translation needs a completion delegate")
  }}
  func checkTranslation(_ layer: CALayer, _ x: CGFloat) {{
    check(layer.animation(forKey: translationKey) == nil, "the finished entry replayed")
    check(abs(layer.transform.m41 - x) < 0.01, "expected a held translation of \(x), got \(layer.transform.m41)")
  }}
  checkTranslation(pctView.layer, 100)
  pctView.bounds.size = CGSize(width: 400, height: 40)
  snap.nodes[pctId] = ExactSceneNode(node: pctId, generation: 1, width: 400, height: 40)
  session.syncMotionApply([pctId])
  checkTranslation(pctView.layer, 200)

  // Unequal corner radii move the fill from the view to a sibling layer.
  let paint = CALayer()
  suppressLayerActions(paint)
  session.layers[pctId] = paint
  session.syncMotionApply([pctId])
  checkTranslation(pctView.layer, 200)
  checkTranslation(paint, 200)
  session.layers.removeValue(forKey: pctId)
  session.syncMotionApply([pctId])
  checkTranslation(pctView.layer, 200)
  snap.nodes[pctId] = ExactSceneNode(node: pctId, generation: 2, width: 400, height: 40)
  session.syncMotionApply([pctId])
  check(pctView.layer.animation(forKey: translationKey) != nil, "a new node generation must play its entry")"#
    )
}
