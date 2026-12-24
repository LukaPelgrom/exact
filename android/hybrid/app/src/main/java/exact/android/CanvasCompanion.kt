package exact.android

import android.graphics.Canvas

// Rules of the canvas that hold no state of a view.

internal fun ExactCanvasView.Companion.isRippleTargetLive(scene: SceneState, nodeId: Int, generation: Int, rootOverride: Int = 0): Boolean =
    isCanvasTargetLive(scene, nodeId, generation, rootOverride) && scene.nodes[nodeId]?.isDisabled == false

internal fun ExactCanvasView.Companion.accessibilityScrollAxis(node: SceneNode, forward: Boolean, axis: Int): Int =
    computeCanvasAccessibilityScrollAxis(node, forward, axis)

internal fun ExactCanvasView.Companion.computeAccessibilityScrollStep(node: SceneNode, forward: Boolean, axis: Int = SCROLL_AXIS_NONE): ExactCanvasView.ScrollStepResult? =
    computeCanvasAccessibilityScrollStep(node, forward, axis)

internal fun ExactCanvasView.Companion.tryDrawSimpleNode(
    canvas: Canvas,
    scene: SceneState,
    node: SceneNode,
    xPx: Float,
    yPx: Float,
    wPx: Float,
    hPx: Float,
    colClipWPx: Float,
    gt: GestureController.TransformState?,
    isIncomingPreview: Boolean,
    isOutgoingPreview: Boolean,
    primitives: CanvasPrimitives,
): Boolean =
    colClipWPx <= 0f && (gt == null || !gt.hasNonIdentity()) &&
        (!ExactPredictiveBack.ENABLED || (!isIncomingPreview && !isOutgoingPreview)) &&
        primitives.tryDrawSimpleLeaf(canvas, scene, node, xPx, yPx, wPx, hPx)
