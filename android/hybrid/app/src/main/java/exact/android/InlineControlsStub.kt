@file:Suppress("UNUSED_PARAMETER")

package exact.android

internal const val INLINE_CONTROLS = false
internal const val INLINE_AX_FLAGS = 0

internal fun SceneState.invalidateInlineLayout(node: SceneNode) {}

internal fun SceneState.inlineHit(node: SceneNode, x: Float, y: Float, accessible: Boolean): Pair<SceneNode, android.graphics.RectF>? = null

internal fun CanvasHitResult.pressInline(
    scene: SceneState, node: SceneNode, sx: Float, sy: Float, x: Float, y: Float,
): Boolean = false

internal fun CanvasAccessibility.collectInline(
    view: ExactCanvasView, scene: SceneState,
    node: SceneNode, matrix: android.graphics.Matrix, left: Int, top: Int, right: Int, bottom: Int,
): Boolean = false
