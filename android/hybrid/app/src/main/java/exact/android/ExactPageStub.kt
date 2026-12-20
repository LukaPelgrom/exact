@file:Suppress("NOTHING_TO_INLINE", "UNUSED_PARAMETER")
package exact.android

import exact.android.power.WakeActivity

internal const val EXACT_PAGE = false
typealias PageActivity = WakeActivity

internal inline fun PageActivity.bindPage(
    owner: OwnerGate,
    handleProvider: () -> Long,
    elapsedMs: () -> Long,
    onChanged: () -> Unit,
) {}
