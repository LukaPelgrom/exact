@file:Suppress("UNUSED_PARAMETER")

package exact.android

import android.graphics.Canvas
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout

internal const val NATIVE_CONTROLS = false
internal typealias ExactControls = FrameLayout
typealias ControlNode = BackdropNode
internal typealias ControlOwner = CanvasPanState
typealias ControlCanvas = ViewGroup
internal typealias ControlLayout = FrameLayout
internal typealias NativeButtons = FrameLayout

// Callers test NATIVE_CONTROLS, so the compiler drops these calls. An inline function would leave
// this file's name in the caller's debug map.
internal var SceneNode.nativeControl: Boolean
    get() = false
    set(value) {}
internal var SceneState.controls: ExactControls?
    get() = null
    set(value) {}

internal val ExactCanvasView.buttons: NativeButtons? get() = null

internal fun SceneState.indexControl(node: SceneNode) {}
internal fun SceneState.forgetControl(id: Int) {}
internal fun SceneState.forgetControls() {}

internal fun mountControls(
    page: FrameLayout,
    scene: SceneState,
    canvas: ExactCanvasView,
    dispatch: (Long, Int, Int) -> Unit,
): ExactControls? = null

internal fun ExactControls.sync() {}
internal fun ExactControls.interrupt() {}
internal fun ExactControls.clear() {}

internal fun ExactCanvasView.mountButtons(scene: SceneState) {}
internal fun View.standFor(id: Int) {}
internal fun NativeButtons.drawSwitch(canvas: Canvas, node: SceneNode, x: Float, y: Float) = false
internal fun NativeButtons.draw(canvas: Canvas, node: SceneNode, width: Float, height: Float) {}
