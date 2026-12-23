@file:Suppress("UNUSED_PARAMETER")
package exact.android

import android.widget.EditText

internal const val CARET_COLOR = false
internal typealias CaretHint = Any
internal typealias CaretBinding = Any

internal var CaretHint.caretColor: Int?
    get() = null
    set(value) {}
internal fun CaretBinding.syncCaret(edit: EditText, hints: FieldHints?) {}
