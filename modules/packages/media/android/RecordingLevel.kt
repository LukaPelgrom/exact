package exact.modules.exact_media

import android.media.MediaRecorder
import exact.android.ExactModuleContext
import kotlin.coroutines.Continuation
import kotlin.coroutines.resume
import kotlin.coroutines.suspendCoroutine

internal class MeteredRecordingProvider : RecordingProvider() {
    private val readers = mutableSetOf<(Double) -> Unit>()
    private var timer: Runnable? = null
    private var recorder: MediaRecorder? = null

    init {
        onRecorder = { active ->
            timer?.let(main::removeCallbacks)
            timer = null
            recorder = active
            if (active == null) readers.toList().forEach { it(0.0) } else observe()
        }
    }

    private fun observe() {
        val active = recorder ?: return
        if (readers.isEmpty() || timer != null) return
        // The first read starts the platform's peak interval.
        try {
            active.maxAmplitude
        } catch (_: IllegalStateException) {
            onRecorder?.invoke(null)
            return
        }
        val tick = object : Runnable {
            override fun run() {
                if (timer !== this) return
                val peak = try {
                    active.maxAmplitude
                } catch (_: IllegalStateException) {
                    onRecorder?.invoke(null)
                    return
                }
                readers.toList().forEach { it((peak / 32767.0).coerceIn(0.0, 1.0)) }
                if (timer === this) main.postDelayed(this, 60)
            }
        }
        timer = tick
        main.postDelayed(tick, 60)
    }

    suspend fun audioLevel(context: ExactModuleContext, emit: suspend (Double) -> Unit): Double {
        suspendCoroutine<Unit> { ready -> main.post { ready.resume(Unit) } }
        var waiting: Continuation<Double?>? = null
        val reader = { peak: Double -> waiting?.resume(peak) ?: Unit }
        readers.add(reader)
        context.onStop {
            if (readers.remove(reader)) waiting?.resume(null)
        }
        try {
            observe()
            if (reader in readers) emit(0.0)
            while (reader in readers) {
                val peak = suspendCoroutine<Double?> { waiting = it } ?: break
                waiting = null
                emit(peak)
            }
        } finally {
            readers.remove(reader)
            if (readers.isEmpty()) {
                timer?.let(main::removeCallbacks)
                timer = null
            }
        }
        return 0.0
    }
}
