package exact.android

import android.content.Context

/**
 * Zero-cost session boot helper compiled into Android APKs with no `app.ibc` (`P9`).
 * Replaced by `ibex/ExactIbexBoot.kt` when `assets/app.ibc` is packaged (`--features ibex-carrier`).
 */
internal object ExactIbexBoot {
    fun createSessionHandle(
        context: Context,
        sharedApp: Long,
        sidArg: Long,
        primaryArg: Boolean,
        rootedArg: Boolean,
        initialUrl: String,
        savedNav: ByteArray?,
        plan: ByteArray,
        keptBytes: ByteArray?,
        window: WindowSample,
        dark: Boolean,
        measurer: TextMeasurer,
        waker: AuthFenceWaker,
    ): Long {
        if (EXACT_WALL_CLOCK) return createWithWallClock(
            plan, sharedApp, sidArg, primaryArg, rootedArg, initialUrl, savedNav, keptBytes,
            null, window, dark, measurer, waker, context,
        )
        val (width, height, font, top, right, bottom, left) = window
        val created = if (sharedApp != 0L) {
            try {
                Native.createInApp(
                    sharedApp, sidArg, primaryArg, rootedArg, initialUrl,
                    savedNav, keptBytes,
                    width, height, font, top, right, bottom, left, dark,
                    measurer, waker,
                )
            } catch (_: UnsatisfiedLinkError) {
                0L
            }
        } else {
            0L
        }
        if (created != 0L) return created
        if (ROOT_SETTINGS) error("Persisted state requires a shared Android app session")
        if (EXACT_OPEN_URL) error("URL delivery requires an Android app session")
        return Native.createWithKept(
            plan, keptBytes, width, height, font, top, right, bottom, left, dark, measurer,
        )
    }
}
