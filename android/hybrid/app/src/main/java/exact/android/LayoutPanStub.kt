package exact.android

import android.view.MotionEvent
import android.view.VelocityTracker

// LAYOUT_PANS guards each call. Scrolling still needs the canvas origin at touch-down.
internal const val LAYOUT_PANS = false
internal fun hasLayoutPan(scene: SceneState, nodeId: Int, root: Int, dx: Float, dy: Float) = false
internal typealias CanvasHitState = Any
internal typealias CanvasGestureState = CanvasTouchOrigin
internal typealias CanvasPanState = PlacementOwner

internal fun SceneState.interruptPan() {}
internal fun SceneState.retireChangedPan(removed: IntArray, renewed: IntArray) {}
internal fun SceneState.finishInterruptedPan() {}

internal fun includePan(hit: CanvasHitState, node: SceneNode, scrollCount: Int) {}
internal val CanvasHitResult.hasPan get() = false
internal fun CanvasHitResult.rememberPanDown(event: MotionEvent) {}
internal fun CanvasHitResult.discardPans() {}
internal fun CanvasHitResult.refreshPans(scene: SceneState, root: Int) {}
internal val GestureController.hasActivePan get() = false
internal fun CanvasHitResult.choosePan(scene: SceneState, root: Int, dx: Float, dy: Float): Any? = null
internal fun GestureController.startPanVelocity(tracker: VelocityTracker, event: MotionEvent, hit: CanvasHitResult?) {}
internal fun GestureController.refreshLayoutPans(hit: CanvasHitResult?) {}
internal fun GestureController.cancelLayoutPan(hit: CanvasHitResult? = null, drain: Boolean = false) {}
internal fun GestureController.beginLayoutPan(
    hit: CanvasHitResult?, event: MotionEvent, downX: Float, downY: Float, cancelPending: () -> Unit,
) = false
internal fun GestureController.continueLayoutPan(event: MotionEvent, velocity: VelocityTracker?) = false
