package exact.android

import android.graphics.Canvas
import android.view.MotionEvent
import android.view.View

internal const val GESTURE_TRANSFORMS = false

@Suppress("UNUSED_PARAMETER")
class GestureController(
    private val hostView: View,
    internal val scene: SceneState,
    internal val density: Float,
    touchSlopDp: Float,
    internal val onCommit: (Int, Int, String) -> Unit,
    onAutoScroll: (SceneNode, Boolean) -> Unit,
    onTransformsChanged: () -> Unit,
) : CanvasGestureState() {
    class TransformState : GestureTransform()
    enum class TouchDecision { PASS_THROUGH, CLAIMED, IGNORE_POINTER, RELEASE_HANDOFF, CANCEL_HANDOFF }
    internal val canvasRoot get() = (hostView as? ExactCanvasView)?.renderRootOverride ?: 0
    internal val handoffPointerId get() = -1
    internal val autoScrollListId get() = 0

    internal var onTransformUpdated: (() -> Unit)? = null
    val hiddenReorderRowId get() = 0

    fun syncFromScene() {
        fun missing(channel: String): Nothing = error("Rebuild with the gesture controller for $channel")
        if (scene.gestureNodeIds.isNotEmpty()) missing("gestures")
        if (scene.reorderLists.isNotEmpty() || scene.reorderHandles.isNotEmpty()) missing("reorder")
        for (id in scene.motionIds) {
            val motion = scene.nodes[id]?.motion ?: continue
            if (motion.kind != 0) missing("gesture handles")
            if (motion.timing != null || motion.opacityTiming != null || motion.translateTiming != null) missing("transitions")
            if (motion.scale != 1f) missing("scale")
        }
    }

    fun hasGestures() = false
    fun hasActiveTransforms() = false
    fun transformFor(id: Int): TransformState? = scene.transforms.visual(id, null)
    fun isAnimating() = false
    fun releaseSettlement(id: Int, wireKind: Int): (() -> Unit)? = null
    fun onTouchEvent(event: MotionEvent, chain: IntArray, scrollId: Int) = TouchDecision.PASS_THROUGH
    internal fun retireScrollHandoff(id: Int) = false
    internal fun claimDrag(
        hit: CanvasHitResult?, event: MotionEvent, downX: Float, downY: Float, scrolling: Boolean,
    ) = LAYOUT_PANS && beginLayoutPan(hit, event, downX, downY) {}
    fun isReorderAutoScrolling() = false
    fun drawReorderOverlay(canvas: Canvas, drawRowBody: (Canvas, SceneNode) -> Unit) {}
    fun reorderAvailableActions(handleNode: Int): Array<String>? = null
    fun performReorderAction(handleNode: Int, kind: Int, targetListNode: Long) = false
    fun rejectReorderHold() {}
    fun destroy() {}
}
