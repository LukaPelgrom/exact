package exact.android

import android.os.Handler
import android.os.Looper
import java.time.DateTimeException
import java.time.Instant
import java.util.TimeZone

internal const val WATCH_OFFSET = true

/** Refreshes when the zone next changes its offset. Android broadcasts nothing for daylight saving. */
internal abstract class OffsetWake {
    private val main = Handler(Looper.getMainLooper())
    @Volatile private var wake: Runnable? = null

    fun watchOffset(owner: OwnerGate, handleProvider: () -> Long, elapsedMs: () -> Long, onChanged: () -> Unit) {
        wake = Runnable {
            armOffset(TimeZone.getDefault())
            owner.post {
                val h = handleProvider()
                if (wake == null || owner.isClosed() || h == 0L) return@post
                if (offsetSample().refresh(h, elapsedMs())) onChanged()
            }
        }
        armOffset(TimeZone.getDefault())
    }

    /** Arm before sampling, so a change between the two still wakes. */
    fun armOffset(zone: TimeZone) {
        val wake = wake ?: return
        main.removeCallbacks(wake)
        val now = System.currentTimeMillis()
        val next = try {
            zone.toZoneId().rules.nextTransition(Instant.ofEpochMilli(now))
        } catch (_: DateTimeException) {
            null // An app can set a default zone whose name ZoneId does not know.
        } ?: return
        main.postDelayed(wake, next.instant.toEpochMilli() - now)
    }

    fun cancelOffset() {
        wake?.let { main.removeCallbacks(it) }
        wake = null
    }

    internal companion object {
        /** NaN keeps the launch time: only the offset has changed. */
        fun offsetSample() = ExactWallClock.sample().copy(epochMs = Double.NaN)
    }
}
