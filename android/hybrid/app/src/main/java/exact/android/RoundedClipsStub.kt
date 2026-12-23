@file:Suppress("UNUSED_PARAMETER")
package exact.android

import android.graphics.Matrix
import android.graphics.RectF

internal const val ROUNDED_CLIPS = false
internal typealias ClipMatrix = Matrix
internal typealias SceneNodes<K, V> = HashMap<K, V>

internal fun SceneState.outsideRoundedClip(n: SceneNode, x: Float, y: Float, h: Float) = false
internal fun Matrix.mapInlineFragment(box: RectF, density: Float) {}
internal fun ClipMatrix.mapVisible(box: RectF, density: Float) {}
internal fun ClipMatrix.clipChildren(
    scene: SceneState, n: SceneNode, h: Float, density: Float,
    left: Int, top: Int, right: Int, bottom: Int,
) {}
