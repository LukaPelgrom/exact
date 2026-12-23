//! Opt-in UIKit tactile press feedback + CSS keyframe animation host wiring (`P9`).

use super::swift_hooks::SwiftHooks;

pub(super) const MOTION_HOOKS: &str = "@MainActor @inline(__always) func syncMotionApplyHook(_ view: SessionView, _ touched: Set<UInt32>) { view.syncMotionApply(touched) }\n\
     @MainActor @inline(__always) func restoreExitOrderHook(_ view: SessionView) { MotionHost.attached(to: view)?.restoreExitOrder() }\n\
     @MainActor @inline(__always) func reapplyMotionTransformsHook(_ view: SessionView, _ revision: SceneRevision) { view.reapplyMotionTransforms(revision) }\n\
     @MainActor @inline(__always) func prepareExitMotionHook(_ view: SessionView, _ id: UInt32) { view.prepareExitMotion(id) }\n\
     @MainActor @inline(__always) func retireMotionHook(_ view: SessionView, _ id: UInt32) { view.retireMotion(id) }\n\
     @MainActor @inline(__always) func resetRecycledMotion(_ view: SessionView, _ id: UInt32, _ child: UIView) { MotionHost.attached(to: view)?.resetRecycled(id, child, on: view) }\n\
     @MainActor @inline(__always) func resetPooledLayerMotion(_ view: SessionView, _ layer: CALayer) { MotionHost.attached(to: view)?.resetPooledLayer(layer) }\n\
     @MainActor @inline(__always) func refreshMotionAppearanceHook(_ view: SessionView) { view.refreshMotionAppearance() }\n\
     @MainActor @inline(__always) func closeMotionHost(_ view: SessionView) { MotionHost.detach(from: view) }\n";

pub(super) fn presents_transforms(hooks: &SwiftHooks) -> bool {
    hooks.gestures || hooks.transform || hooks.motion || hooks.hatches
}

pub(super) fn emit_effect_hooks(out: &mut String, hooks: &SwiftHooks) {
    crate::swift_sources! { out;
        hooks.appearance && presents_transforms(hooks) => [
            "@inline(__always) func presentsTransforms(_: SessionView) -> Bool { true }\n"
        ];
        hooks.scroll_edge => [super::swift_hooks::window_hooks::SCROLL_EDGE_HOOKS];
        hooks.scroll_edge && hooks.appearance => [r#"@MainActor func restoreBarEdge(_ nav: UINavigationController) {
  guard #available(iOS 26.0, *), let page = nav.topViewController,
    let scroll = page.contentScrollView(for: .top) as? SceneScroll,
    scroll.topEdgeEffect.style == .soft else { return }
  DispatchQueue.main.async { [weak page, weak scroll] in
    guard let page, let scroll, scroll.window != nil, let nav = page.navigationController,
      nav.topViewController === page, !nav.isNavigationBarHidden,
      page.contentScrollView(for: .top) === scroll, scroll.topEdgeEffect.style == .soft,
      !scroll.topEdgeEffect.isHidden else { return }
    scroll.lowerBarContent()
  }
}
"#];
        hooks.refresh => [super::swift_link::REFRESH_HOOKS];
        hooks.motion => [MOTION_HOOKS];
        hooks.motion && !hooks.keyframe_shadows => [r#"typealias KeyframePaint = CALayer?
@_transparent func keyframePaint(_ paint: CALayer?, _: SessionView, _: UInt32) -> KeyframePaint { paint }
@_transparent func cancelKeyframePaint(_ paint: KeyframePaint, _: String, _ cancel: (CALayer) -> Void) { if let paint { cancel(paint) } }
@_transparent func keyframeShadows(_: SessionView, _: UInt32) -> [CALayer] { [] }
@_transparent func siblingTime(_ index: Int, _ now: Double?) -> Double? { index == 1 ? now : nil }
"#];
        hooks.keyframe_shadows => ["@MainActor func keyframeShadows(_ view: SessionView, _ id: UInt32) -> [CALayer] { outerShadowLayers(view, id) }\n"];
        hooks.box_shadow => ["@MainActor @inline(__always) func outerShadowLayers(_ view: SessionView, _ id: UInt32) -> [CALayer] { BoxShadowHost.attached(to: view)?.outerLayers(for: id) ?? [] }\n"];
        hooks.motion && hooks.gestures => [include_str!("../../../motion/GestureMotion.swift")];
        hooks.motion && !hooks.gestures => [
            "@inline(__always) func gestureMotionTarget(_: SessionView, _: UInt32) -> MotionRestTransform? { nil }\n",
            "@inline(__always) func gestureMotionPose(_: SessionView, _: UInt32) -> (transform: MotionRestTransform, alpha: CGFloat)? { nil }\n"
        ];
        hooks.gestures && !hooks.motion => [
            "@inline(__always) func gestureMotionVisual(_: SessionView?, _: UInt64, _: ExactGestureBridge.Sample) -> (CATransform3D, CGFloat)? { nil }\n"
        ];
    }
}

/// One element can play an entry animation and paint an outer shadow. An exit
/// animates only its snapshot, never the shadow layers.
pub(super) fn keyframe_shadows(plan: &exact_plan::Plan) -> bool {
    use exact_core_plan::{binding_closed_values, node_bindings, BindingKey};
    use exact_kernel_style::style::BoxShadows;
    use exact_plan::Value;
    use exact_schema::StyleId;
    let inset = |s: &str| BoxShadows::parse(s).is_some_and(|b| b.shadows().iter().all(|s| s.inset));
    let still = |s: &str| matches!(s.trim(), "" | "none");
    plan.nodes.iter().any(|node| {
        let can_show = |style, absent: &dyn Fn(&str) -> bool| {
            node_bindings(plan, &node).any(|b| {
                let closed = binding_closed_values(plan, &b, |v| {
                    let absent = matches!(v, Value::Option(None)) || v.as_str().is_some_and(absent);
                    absent.then_some(())
                });
                b.is_style(style) && closed.is_none()
            })
        };
        can_show(StyleId::Animation, &still) && can_show(StyleId::BoxShadow, &inset)
    })
}
