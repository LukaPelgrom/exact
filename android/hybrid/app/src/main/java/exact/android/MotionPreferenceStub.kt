@file:Suppress("NOTHING_TO_INLINE", "UNUSED_PARAMETER")
package exact.android

internal const val EXACT_REDUCED_MOTION = false
typealias MotionActivity = PageActivity

internal inline fun MotionActivity.bindMotion(
    owner: OwnerGate,
    handle: () -> Long,
    nowMs: () -> Long,
    drain: () -> Unit,
) {}
