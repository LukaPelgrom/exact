@file:Suppress("NOTHING_TO_INLINE", "UNUSED_PARAMETER")
package exact.android

internal const val HAPTIC_COMMANDS = false
internal const val ACTION_COMMANDS = EXACT_OPEN_URL
typealias HapticActivity = MotionActivity

internal inline fun ExactActivity.bindHaptics(owner: java.util.concurrent.Executor) {}
internal inline fun ExactActivity.drainHaptics(handle: Long, crossinline active: () -> Boolean) {}
