package android.os

import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

object Build {
    object VERSION { const val SDK_INT = 36 }
    object VERSION_CODES { const val S = 31 }
}

object SystemClock {
    fun elapsedRealtime() = System.nanoTime() / 1_000_000
}

class Looper {
    companion object {
        private val main = Looper()
        private val thread = Thread.currentThread()
        fun getMainLooper() = main
        fun myLooper() = if (Thread.currentThread() === thread) main else null
    }
}

class Handler(looper: Looper) {
    companion object {
        private val replies = LinkedBlockingQueue<Runnable>()
        val timers = mutableListOf<Runnable>()

        fun step() = checkNotNull(replies.poll(10, TimeUnit.SECONDS)).run()
        fun tick() = timers.removeAt(0).run()
    }

    fun post(task: Runnable) = replies.add(task)
    fun postDelayed(task: Runnable, delay: Long): Boolean {
        check(Looper.myLooper() != null && delay == 60L)
        return timers.add(task)
    }
    fun removeCallbacks(task: Runnable) { timers.remove(task) }
}
