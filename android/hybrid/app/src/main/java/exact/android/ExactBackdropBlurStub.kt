@file:Suppress("NOTHING_TO_INLINE", "UNUSED_PARAMETER")

package exact.android

import android.graphics.Canvas
import android.view.View
import java.nio.ByteBuffer

internal const val EXACT_BACKDROP_BLUR_ENABLED: Boolean = false

internal class ExactBackdropBlur {
    inline val recording: Boolean get() = false
    inline val stopped: Boolean get() = false
    inline fun clear() {}
    inline fun applyTail(buf: ByteBuffer, whole: Boolean): Boolean = false
    inline fun blocksCache(id: Int): Boolean = false
    inline fun prepare(
        scene: SceneState, surface: Int, view: View, density: Float, live: Boolean, surfaceColor: Int,
        drawBehind: (Canvas) -> Unit,
    ) {}
    inline fun holds(scene: SceneState, id: Int): Boolean = false
    inline fun reaches(canvas: Canvas, id: Int, wPx: Float, hPx: Float): Boolean = false
    inline fun drawn(id: Int): Boolean = false
    inline fun draw(canvas: Canvas, id: Int) {}
}
