@file:Suppress("NOTHING_TO_INLINE", "UNUSED_PARAMETER")
package exact.android

import android.content.Context

/**
 * Zero-class, compile-time-inlined wall-clock stub compiled into Android APKs whose plan does not
 * read wall clock, locale or installed package facts (LLP 1027.000.000, LLP 1172.014).
 */
internal const val EXACT_WALL_CLOCK = false
internal typealias WallClockSlot = Any

internal inline fun wallClockHost(
    context: Context,
    owner: OwnerGate,
    handleProvider: () -> Long,
    elapsedMs: () -> Long,
    onChanged: () -> Unit,
): WallClockSlot? = null

internal inline fun createWithWallClock(
    plan: ByteArray, sharedApp: Long, sid: Long, primary: Boolean, rooted: Boolean,
    initialUrl: String, savedNav: ByteArray?, kept: ByteArray?, ibc: ByteArray?,
    window: WindowSample, dark: Boolean, measurer: TextMeasurer, waker: AuthFenceWaker, context: Context?,
): Long = 0L

internal inline fun WallClockSlot.register() {}
internal inline fun WallClockSlot.onPause() {}
internal inline fun WallClockSlot.onResume() {}
internal inline fun WallClockSlot.onConfigurationChanged() {}
internal inline fun WallClockSlot.onDestroy() {}
