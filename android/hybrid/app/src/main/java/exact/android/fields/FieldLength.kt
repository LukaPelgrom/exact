package exact.android

import android.text.Editable
import android.text.InputFilter
import android.text.Spannable
import android.text.Spanned
import android.view.inputmethod.BaseInputConnection
import android.widget.EditText
import java.nio.ByteBuffer

internal const val FIELD_LENGTH = true

internal open class FieldLengthHints : CaretHint() {
    var maxLength = -1
}

internal fun ByteBuffer.hasLimit(): Boolean = when (get(position()).toInt()) {
    9, 11, 13, 14 -> true
    else -> false
}

internal fun ByteBuffer.readLimitedField(): FieldHints {
    val tag = get().toInt()
    val limit = int
    return readFieldHints(tag - 8).also { it.maxLength = limit }
}

internal fun ExactFieldHost.FieldBinding.syncLength(hints: FieldHints?) {
    val limit = hints?.maxLength ?: -1
    val current = view.filters.singleOrNull() as? FieldLimit
    if ((current?.max ?: -1) == limit) return
    view.filters = if (limit < 0) emptyArray() else arrayOf(FieldLimit(this, limit))
}

internal fun EditText.commitComposition() {
    clearComposingText()
    finishLength()
}

internal fun EditText.finishLength() {
    (filters.singleOrNull() as? FieldLimit)?.finish(text ?: return)
}

private class FieldLimit(
    private val binding: ExactFieldHost.FieldBinding,
    limit: Int,
) : InputFilter.LengthFilter(limit) {
    // The text a composition has typed. A keyboard can also mark text that was already there.
    private var from = -1
    private var to = 0

    override fun filter(
        source: CharSequence, start: Int, end: Int, dest: Spanned, dstart: Int, dend: Int,
    ): CharSequence? {
        // An edit beside a live composition leaves it in place. An assignment replaces it.
        val assigned = binding.suppressWatch
        // TextView.setText passes a destination without spans.
        if (assigned || dest !is Spannable || BaseInputConnection.getComposingSpanStart(dest) < 0) from = -1
        if (assigned) return null
        if (source is Spannable && BaseInputConnection.getComposingSpanStart(source) >= 0) {
            from = dstart
            to = dstart + end - start
            return null
        }
        val kept = super.filter(source, start, end, dest, dstart, dend)
        val added = (kept?.length ?: end - start) - (dend - dstart)
        if (dend <= from) {
            from += added
            to += added
        } else if (from >= 0 && dstart < to) {
            from = minOf(from, dstart)
            to = maxOf(to, dend) + added
        }
        return kept
    }

    // finishComposingText removes the span without replacing any text. The span
    // can also have moved to older text, so it does not say what was typed.
    fun finish(value: Editable) {
        val start = from
        if (start < 0 || BaseInputConnection.getComposingSpanStart(value) >= 0) return
        from = -1
        if (to !in start..value.length) return
        val kept = super.filter(value, start, to, value, start, to) ?: return
        value.delete(start + kept.length, to)
    }
}
