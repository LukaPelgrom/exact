package exact.android

import android.widget.EditText

internal const val FIELD_SCHEME = true
internal const val DARK_FIELD_BIT = 1 shl 21

internal open class FieldSchemeHost : FieldCommandHost() {
    var fieldTheme: ExactThemeState? = null
}

internal open class FieldSchemeBinding : CaretBinding() {
    private var selectionTint = 0

    fun syncSelection(view: EditText, hints: FieldHints?, theme: ExactThemeState?) {
        if (hints == null || theme == null) return
        val tint = theme.primaryArgb(hints.traits and DARK_FIELD_BIT != 0)
        if (tint == selectionTint) return
        selectionTint = tint
        view.highlightColor = (view.highlightColor and 0xff000000.toInt()) or (tint and 0x00ffffff)
        // An authored caret filter takes precedence over the tint and reveals it again on auto.
        view.textCursorDrawable?.mutate()?.setTint(tint)
        view.textSelectHandle?.mutate()?.setTint(tint)
        view.textSelectHandleLeft?.mutate()?.setTint(tint)
        view.textSelectHandleRight?.mutate()?.setTint(tint)
        view.invalidate()
    }
}
