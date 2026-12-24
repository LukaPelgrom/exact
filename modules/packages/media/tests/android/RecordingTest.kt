package exact.android

import android.content.Context
import android.media.MediaRecorder
import android.os.Handler
import android.os.Looper
import android.view.Choreographer
import exact.android.app.Arguments
import exact.android.app.GeneratedLocalCalls
import java.util.concurrent.TimeUnit
import kotlin.coroutines.*

internal typealias CommandTargets = Map<Pair<String, String>, Pair<Any, (String, Map<String, Any?>) -> Unit>>

internal interface OwnerGate {
    fun post(block: Runnable): Boolean
}

fun main() {
    val frames = mutableListOf<Choreographer.FrameCallback>()
    val levels = mutableListOf<Double>()
    val context = ExactModuleContext(
        androidContext = Context(),
        scheduleFrameHook = { frames.add(it) },
        cancelFrameHook = { frames.remove(it) },
        publish = { bytes ->
            check(Looper.myLooper() != null)
            val value = Arguments(bytes)
            levels.add(value.number())
            value.end()
        },
    )
    fun frame(expected: Double) {
        check(frames.size == 1)
        frames.removeAt(0).doFrame(1)
        check(levels.single() == expected) { "expected $expected, got $levels" }
        levels.clear()
    }

    GeneratedLocalCalls().use { calls ->
        val id = "local/@exact/media"
        val start = "startAudioRecording"
        val stop = "stopAudioRecording"
        fun call(name: String, complete: (Result<ByteArray>) -> Unit = { it.getOrThrow() }) {
            val invoke = suspend {
                calls.invoke(context, id, name, byteArrayOf(6, 0, 0, 0, 0)) { _, _, _, _ -> error("view") }
            }
            invoke.startCoroutine(Continuation(EmptyCoroutineContext, complete))
        }

        check(calls.presentation(id, start) == setOf("android.permission.RECORD_AUDIO"))
        call("audioLevel")
        Handler.step()
        frame(0.0)

        var permission: Continuation<Boolean>? = null
        context.permission = { suspendCoroutine { permission = it } }
        var cancelled = false
        fun stopBeforeRecording() = call(stop) {
            val message = it.exceptionOrNull()?.message
            check(message?.startsWith("NotRecording") == true) { "stop before recording: $message" }
        }
        call(start) { cancelled = it.isFailure }
        stopBeforeRecording()
        Handler.step()
        Handler.step()
        permission!!.resume(true)
        check(cancelled && MediaRecorder.starts == 0)
        frame(0.0)

        context.permission = { true }
        cancelled = false
        call(start) { cancelled = it.isFailure }
        check(MediaRecorder.preparing.await(10, TimeUnit.SECONDS))
        stopBeforeRecording()
        Handler.step()
        MediaRecorder.prepared.countDown()
        Handler.step()
        Handler.step()
        check(cancelled && MediaRecorder.starts == 0 && MediaRecorder.releases == 1)
        frame(0.0)

        // Capture has begun, but the worker has not yet delivered its start reply.
        call(start)
        check(MediaRecorder.starting.await(10, TimeUnit.SECONDS))
        call(stop)
        Handler.step()
        MediaRecorder.started.countDown()
        Handler.step()
        Handler.step()
        check(MediaRecorder.releases == 2 && MediaRecorder.reads == 0 && Handler.timers.isEmpty())
        frame(0.0)

        call(start)
        Handler.step()
        MediaRecorder.peak = 32767
        Handler.tick()
        MediaRecorder.peak = 8192
        Handler.tick()
        frame(8192 / 32767.0)
        val old = Handler.timers.single()
        call(stop)
        Handler.step()
        Handler.step()
        frame(0.0)
        check(Handler.timers.isEmpty() && MediaRecorder.releases == 3)

        call(start)
        Handler.step()
        MediaRecorder.peak = 32768
        Handler.tick()
        old.run()
        frame(1.0)
        MediaRecorder.peak = -1
        Handler.tick()
        frame(0.0)
        check(Handler.timers.isEmpty())
        context.close()
    }
}
