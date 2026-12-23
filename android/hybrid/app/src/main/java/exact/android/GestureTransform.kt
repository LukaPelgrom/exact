package exact.android

import kotlin.math.abs

internal fun GestureController.TransformState?.heightOr(layoutHeight: Float): Float {
    val sampled = this?.heightOverride ?: return layoutHeight
    return if (sampled.isFinite() && sampled >= 0f) sampled else layoutHeight
}

open class GestureTransform {
    var tx: Float = 0f
    var ty: Float = 0f
    var scale: Float = 1f
    var rotateDeg: Float = 0f
    var opacity: Float = 1f
    var heightOverride: Float = Float.NaN

    internal fun readSample(values: DoubleArray) {
        tx = values[0].toFloat()
        ty = values[1].toFloat()
        scale = values[2].toFloat().coerceAtLeast(0.05f)
        rotateDeg = values[3].toFloat()
        opacity = values[4].toFloat().coerceIn(0f, 1f)
        heightOverride = values[5].toFloat()
    }

    fun hasNonIdentity(): Boolean =
        abs(tx) > 0.01f ||
            abs(ty) > 0.01f ||
            abs(scale - 1f) > 0.0005f ||
            abs(rotateDeg) > 0.01f ||
            abs(opacity - 1f) > 0.002f
}
