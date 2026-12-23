@file:Suppress("UNUSED_PARAMETER")
package exact.android

internal const val POPOVERS = false

internal fun dismissPopover(handle: Long, node: Int, generation: Int, outsideTarget: Int, nowMs: Long): Boolean =
    error("Popover support is not linked")

internal fun ExactCanvasView.outsidePressTarget(event: android.view.MotionEvent): Int =
    error("Popover support is not linked")
