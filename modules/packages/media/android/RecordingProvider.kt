package exact.modules.exact_media

import android.media.MediaRecorder
import android.os.Handler
import android.os.Looper
import exact.android.ExactModuleContext
import java.util.concurrent.Executors
import kotlin.coroutines.suspendCoroutine

/** Serialize prepare, stop and release off the UI thread. Permission and publication belong to main. */
internal open class RecordingProvider : AutoCloseable {
    protected val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor()
    private var session: ExactMediaSession? = null
    @Volatile private var current: Any? = null
    protected var onRecorder: ((MediaRecorder?) -> Unit)? = null

    private suspend fun <T> onWorker(block: () -> T): T = suspendCoroutine { reply ->
        worker.execute {
            val result = runCatching(block)
            main.post { reply.resumeWith(result) }
        }
    }

    suspend fun startAudioRecording(context: ExactModuleContext) {
        check(current == null)
        val token = Any()
        current = token
        try {
            check(context.requestPermission(android.Manifest.permission.RECORD_AUDIO))
            check(current === token)
            val app = checkNotNull(context.androidContext).applicationContext
            val recorder = onWorker {
                val active = session ?: ExactMediaSession(app).also { session = it }
                active.start { current === token }
            }
            if (current === token) onRecorder?.invoke(recorder)
        } catch (error: Throwable) {
            if (current === token) current = null
            throw error
        }
    }

    suspend fun stopAudioRecording(context: ExactModuleContext): RecordingOutput {
        suspendCoroutine<Unit> { ready -> main.post { ready.resumeWith(Result.success(Unit)) } }
        current = null
        onRecorder?.invoke(null)
        return onWorker { session?.stop() ?: error(ExactMediaSession.NOT_RECORDING) }
    }

    override fun close() {
        current = null
        onRecorder?.invoke(null)
        worker.execute { session?.close() }
        worker.shutdown()
    }
}
