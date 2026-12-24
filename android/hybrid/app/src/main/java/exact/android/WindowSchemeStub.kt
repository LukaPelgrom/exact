@file:Suppress("UNUSED_PARAMETER")
package exact.android

internal const val VIEWPORT_SCHEME = false
typealias WindowScheme = Any

internal fun ExactThemeState.startScheme(dark: Boolean) {}
internal inline fun ExactThemeState.sampleScheme(dark: Boolean, paletteChanged: Boolean, post: (Boolean) -> Unit) = post(dark)
internal fun ExactThemeState.requestScheme(dark: Boolean, paletteChanged: Boolean) = false
internal fun ExactThemeState.setDark(handle: Long, dark: Boolean, nowMs: Long) = false
internal inline fun <T> ExactThemeState.drainScheme(accept: (Boolean) -> Boolean, take: () -> T): T = take()
internal fun ExactThemeState.takeScheme(ready: Boolean): Boolean? = null
