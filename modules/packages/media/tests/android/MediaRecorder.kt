package android.media

import android.content.Context
import android.os.Looper
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class MediaRecorder(context: Context? = null) {
    object AudioSource { const val MIC = 1 }
    object OutputFormat { const val MPEG_4 = 2 }
    object AudioEncoder { const val AAC = 3 }

    companion object {
        val preparing = CountDownLatch(1)
        val prepared = CountDownLatch(1)
        val starting = CountDownLatch(1)
        val started = CountDownLatch(1)
        var starts = 0
        var releases = 0
        var peak = 0
        var reads = 0
    }

    fun setAudioSource(value: Int) {}
    fun setOutputFormat(value: Int) {}
    fun setAudioEncoder(value: Int) {}
    fun setAudioSamplingRate(value: Int) {}
    fun setMaxDuration(value: Int) {}
    fun setMaxFileSize(value: Long) {}
    fun setOutputFile(path: String) {}

    fun prepare() {
        check(Looper.myLooper() == null)
        preparing.countDown()
        check(prepared.await(10, TimeUnit.SECONDS))
    }

    private var recording = false
    fun start() {
        starts++
        recording = true
        starting.countDown()
        check(started.await(10, TimeUnit.SECONDS))
    }
    fun stop() { recording = false }
    fun release() {
        check(!recording)
        releases++
    }

    val maxAmplitude: Int
        get() {
            reads++
            check(recording && peak >= 0)
            return peak
        }
}
