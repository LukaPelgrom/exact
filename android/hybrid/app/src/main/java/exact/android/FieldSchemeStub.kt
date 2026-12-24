@file:Suppress("UNUSED_PARAMETER")
package exact.android

internal const val FIELD_SCHEME = false
internal const val DARK_FIELD_BIT = 0
internal typealias FieldSchemeHost = FieldCommandHost
internal typealias FieldSchemeBinding = CaretBinding

internal var FieldSchemeHost.fieldTheme: ExactThemeState?
    get() = null
    set(value) {}
internal fun FieldSchemeBinding.syncSelection(view: android.widget.EditText, hints: FieldHints?, theme: ExactThemeState?) {}
