package exact.android

import android.content.Context
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.view.ViewGroup
import kotlin.math.abs
import kotlin.math.roundToInt

internal const val CANVAS_SCROLL = true

abstract class ScrollCanvas(context: Context) : ViewGroup(context) {
    internal var wheelEnd: Runnable? = null
}

/** One wheel event in pixels, positive toward the end of the content. */
internal data class WheelStep(val across: Boolean, val px: Int) {
    val axis: Int get() = if (across) ExactCanvasView.SCROLL_AXIS_X else ExactCanvasView.SCROLL_AXIS_Y
}

internal fun ViewConfiguration.wheelStep(event: MotionEvent): WheelStep? {
    if (event.actionMasked != MotionEvent.ACTION_SCROLL || !event.isFromSource(InputDevice.SOURCE_CLASS_POINTER)) {
        return null
    }
    return wheelStep(
        right = event.getAxisValue(MotionEvent.AXIS_HSCROLL) * scaledHorizontalScrollFactor,
        up = event.getAxisValue(MotionEvent.AXIS_VSCROLL) * scaledVerticalScrollFactor,
        shift = event.metaState and KeyEvent.META_SHIFT_ON != 0,
    )
}

// Shift turns a vertical wheel sideways. Down becomes right.
internal fun wheelStep(right: Float, up: Float, shift: Boolean): WheelStep? {
    if (!right.isFinite() || !up.isFinite()) return null
    val turned = shift && up != 0f
    val x = if (turned) -up else right
    val y = if (turned) 0f else -up
    val across = abs(x) > abs(y)
    val px = (if (across) x else y).roundToInt()
    return if (px == 0) null else WheelStep(across, px)
}

/** Give the step to the innermost scroller that can still move that way. */
internal inline fun SceneState.scrollByWheel(
    hit: CanvasHitResult, step: WheelStep, density: Float, move: (SceneNode, Float) -> Unit,
): Boolean {
    for (index in hit.scrollables.indices) {
        val node = hit.scrollerAt(index, this, step.axis) ?: continue
        if (if (step.across) !node.canScrollX else !node.canScrollY) continue
        val from = if (step.across) node.scrollX else node.scrollY
        val to = (from + step.px / density).coerceIn(0f, scrollLimit(node, step.across))
        if (to == from) continue
        move(node, to)
        return true
    }
    return false
}

/** Keep a list's rows until the last step so it sends one completion. */
internal fun SceneState.holdForWheel(node: SceneNode, axis: Int, hit: CanvasHitResult) {
    if (LIST_PLACEMENT && axis == ExactCanvasView.SCROLL_AXIS_Y) placements.begin(this, node.id, hit)
}

internal inline fun SceneState.dispatchWheel(
    view: ExactCanvasView, event: MotionEvent, density: Float, blocked: Boolean, nativeFirst: Boolean,
    move: (SceneNode, CanvasHitResult, Int, Float) -> Unit,
): Boolean {
    val step = ViewConfiguration.get(view.context).wheelStep(event)
    if (step != null && blocked) return true
    val hit = view.hitTest(event.x / density, event.y / density, wheel = true)
    return takeWheel(
        hit, step, density, nativeFirst, { view.hasVisibleNativeViewAt?.invoke(event.x, event.y) == true },
    ) { node, offset -> move(node, hit, checkNotNull(step).axis, offset) }
}

/** Whether the canvas keeps the event. A null [step] is too small to scroll or not from a pointer. */
internal inline fun SceneState.takeWheel(
    hit: CanvasHitResult, step: WheelStep?, density: Float, nativeFirst: Boolean, nativeUnder: () -> Boolean,
    move: (SceneNode, Float) -> Unit,
): Boolean {
    if (nativeFirst && nodes[hit.nativeViewId]?.kind == KIND_NATIVE_VIEW) return false
    if (step != null && scrollByWheel(hit, step, density, move)) return true
    // Keep what does not scroll from reaching a native view behind a painted overlay.
    return nativeFirst && hit.nativeViewId == 0 && hit.hitAny && nativeUnder()
}
