@file:Suppress("NOTHING_TO_INLINE", "UNUSED_PARAMETER")

package exact.android

import android.graphics.Paint
import java.nio.ByteBuffer

internal const val EXACT_GRADIENTS_ENABLED: Boolean = false

internal class ExactGradients {
    inline fun clear() {}
    inline fun removeNode(id: Int) {}
    inline fun applyTail(buf: ByteBuffer, scene: SceneState, whole: Boolean): Boolean = false
    inline fun hasGradient(id: Int): Boolean = false
    inline fun isOpaque(id: Int): Boolean = false
    inline fun isPainted(id: Int): Boolean = false
    inline fun paintFor(id: Int, wPx: Float, hPx: Float): Paint? = null
}

internal typealias BackdropGradient = Unit
internal inline fun ExactGradients.backdrop(id: Int): BackdropGradient? = null
internal inline val BackdropGradient.isOpaque: Boolean get() = false
internal inline fun BackdropGradient.withPaint(paint: Paint, w: Float, h: Float, draw: () -> Unit) {}
