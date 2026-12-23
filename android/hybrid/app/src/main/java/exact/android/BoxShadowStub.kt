@file:Suppress("UNUSED_PARAMETER")
package exact.android

import android.graphics.Canvas
import java.nio.ByteBuffer

internal const val BOX_SHADOWS = false
typealias ShadowHost = StatusHost

internal val SceneState.shadowOutset get() = 0f
internal fun SceneState.removeShadow(node: SceneNode) {}
internal fun SceneState.readShadow(node: SceneNode, buf: ByteBuffer) {}
internal fun SceneState.indexShadows(moved: Boolean) {}
internal fun SceneState.castsShadow(node: SceneNode) = false
internal fun SceneState.shadowBranch(node: SceneNode) = false
internal fun SceneState.drawShadow(
    c: Canvas, p: CanvasPrimitives, node: SceneNode, w: Float, h: Float, overlay: GestureController?,
) {}
