package exact.android

import android.animation.ValueAnimator
import android.os.Build

internal const val EXACT_REDUCED_MOTION = true

internal object MotionNative {
    @JvmStatic external fun set(handle: Long, reduced: Boolean, nowMs: Long): Boolean
}

/** Rust reads the setting as the session opens. The activity reports later changes. */
open class MotionActivity : PageActivity() {
    private lateinit var report: () -> Unit
    private val listener = if (Build.VERSION.SDK_INT >= 33) {
        ValueAnimator.DurationScaleChangeListener { report() }
    } else null

    internal fun bindMotion(owner: OwnerGate, handle: () -> Long, nowMs: () -> Long, drain: () -> Unit) {
        report = {
            owner.execute {
                val h = handle()
                if (h != 0L && MotionNative.set(h, !ValueAnimator.areAnimatorsEnabled(), nowMs())) drain()
            }
        }
    }

    // Content mounted as the window becomes visible must read the current setting.
    override fun onStart() {
        report()
        super.onStart()
    }

    override fun onResume() {
        super.onResume()
        if (listener != null) ValueAnimator.registerDurationScaleChangeListener(listener)
        report()
    }

    override fun onPause() {
        if (listener != null) ValueAnimator.unregisterDurationScaleChangeListener(listener)
        super.onPause()
    }
}
