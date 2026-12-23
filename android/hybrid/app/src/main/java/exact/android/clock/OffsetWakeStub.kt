@file:Suppress("NOTHING_TO_INLINE", "UNUSED_PARAMETER")
package exact.android

import java.util.TimeZone

internal const val WATCH_OFFSET = false
internal typealias OffsetWake = Any

internal inline fun OffsetWake.watchOffset(
    owner: OwnerGate, noinline handleProvider: () -> Long, noinline elapsedMs: () -> Long, noinline onChanged: () -> Unit,
) {}
internal inline fun OffsetWake.armOffset(zone: TimeZone) {}
internal inline fun OffsetWake.cancelOffset() {}
