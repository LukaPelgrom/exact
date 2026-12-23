@file:JvmName("PopoverNative")
package exact.android

import android.view.MotionEvent

internal const val POPOVERS = true

internal external fun dismissPopover(
    handle: Long, node: Int, generation: Int, outsideTarget: Int, nowMs: Long,
): Boolean

// ACTION_OUTSIDE is in the popover window. Hit-test in the receiving canvas
// so the owner can distinguish the popover’s own invoker from another control.
internal fun ExactCanvasView.outsidePressTarget(event: MotionEvent): Int {
    val origin = IntArray(2)
    getLocationOnScreen(origin)
    val density = resources.displayMetrics.density
    return hitTest((event.rawX - origin[0]) / density, (event.rawY - origin[1]) / density).pressableId
}
