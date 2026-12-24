@file:Suppress("NOTHING_TO_INLINE", "UNUSED_PARAMETER")
package exact.android

internal const val EXACT_OPEN_URL = false
internal inline fun urlApp(plan: ByteArray, shared: Long?): Long = shared ?: 0L

// Share one guard in drainOwner. A second discarded lambda changes the plain DEX.
internal inline fun ExactActivity.drainActions(handle: Long, app: Long, crossinline active: () -> Boolean) {
    drainHaptics(handle, active)
}
