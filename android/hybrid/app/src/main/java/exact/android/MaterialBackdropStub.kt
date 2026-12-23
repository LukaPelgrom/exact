@file:Suppress("UNUSED_PARAMETER")
package exact.android

import android.graphics.Canvas
import android.graphics.Path
import android.view.View
import java.nio.ByteBuffer

internal const val MATERIAL_BACKDROPS = false
typealias BackdropNode = ChildOrder
internal typealias BackdropCanvas = Any
internal val SceneNode.paintedBackground: Int get() = bgColor
internal val SceneNode.backdrop: Any? get() = null
internal fun SceneNode.updateBackdropLayer(scene: SceneState, gestureOpacity: Float) {}
internal fun SceneNode.resetBackdrop(stamp: Long) {}
internal fun SceneState.readBackdrops(buf: ByteBuffer) {}
internal fun BackdropCanvas.observeMaterialBackdrop(view: View, scene: SceneState) {}
internal fun BackdropCanvas.takeCoverageChange() = false
internal fun BackdropCanvas.drawBackdrop(
    canvas: Canvas, node: SceneNode, density: Float, width: Float, height: Float, path: Path?,
) = false
