package exact.android

import android.graphics.BlendMode
import android.graphics.BlendModeColorFilter
import android.graphics.ColorFilter
import android.graphics.drawable.Drawable
import android.widget.EditText

internal const val CARET_COLOR = true

internal open class CaretHint {
    var caretColor: Int? = null
}

internal open class CaretBinding {
    private var caretColor: Int? = null
    private var nativeCursorFilter: ColorFilter? = null

    fun syncCaret(edit: EditText, hints: FieldHints?) {
        val caret = hints?.caretColor
        if (caretColor != caret && tintCursor(edit.textCursorDrawable, caret)) edit.invalidate()
    }

    /** Tint the cursor, or restore its own filter when [caret] is null. */
    fun tintCursor(drawable: Drawable?, caret: Int?): Boolean {
        val cursor = drawable?.mutate() ?: return false
        if (caretColor == null) nativeCursorFilter = cursor.colorFilter
        cursor.colorFilter = if (caret == null) nativeCursorFilter else BlendModeColorFilter(caret, BlendMode.SRC_IN)
        caretColor = caret
        return true
    }
}
