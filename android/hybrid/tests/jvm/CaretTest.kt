package exact.android

import android.graphics.BlendMode
import android.graphics.BlendModeColorFilter
import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.PixelFormat
import android.graphics.drawable.Drawable

private class Cursor(private var filter: ColorFilter?) : Drawable() {
    override fun draw(canvas: Canvas) {}
    override fun setAlpha(alpha: Int) {}
    override fun getColorFilter() = filter
    override fun setColorFilter(filter: ColorFilter?) { this.filter = filter }
    @Deprecated("Deprecated in Java")
    override fun getOpacity() = PixelFormat.TRANSLUCENT
    fun tint() = (filter as? BlendModeColorFilter)?.let { it.color to it.mode }
}

internal fun testCaretColour() {
    for (theme in listOf(null, ColorFilter())) {
        val cursor = Cursor(theme)
        val binding = CaretBinding()
        check(!binding.tintCursor(null, 0xff112233.toInt()))
        for (colour in listOf(0xff112233.toInt(), 0, 0xff445566.toInt())) {
            check(binding.tintCursor(cursor, colour))
            requireHybridEquals(colour to BlendMode.SRC_IN, cursor.tint(), "tint the cursor")
        }
        check(binding.tintCursor(cursor, null))
        check(cursor.colorFilter === theme) { "auto restores the cursor's own filter" }
        check(binding.tintCursor(cursor, 0))
        requireHybridEquals(0 to BlendMode.SRC_IN, cursor.tint(), "tint a restored cursor")
    }
}
