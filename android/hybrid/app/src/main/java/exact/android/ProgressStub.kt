@file:Suppress("UNUSED_PARAMETER")

package exact.android

import android.graphics.Canvas
import android.graphics.Paint

internal const val PROGRESS = false
internal typealias ProgressOwner = ControlOwner
internal fun SceneState.trackRing(node: SceneNode, mounted: Boolean) {}
internal fun SceneState.prepareRings(width: Float, height: Float, root: Int, enabled: Boolean) = false

internal fun Canvas.drawProgress(
    node: SceneNode, w: Float, h: Float, density: Float, paint: Paint, timeMs: Long,
) {}
