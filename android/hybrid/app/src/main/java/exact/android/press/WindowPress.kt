package exact.android

import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.view.ViewTreeObserver
import android.view.WindowId

/** The thread that hears of window focus. The page and its sheets share it until the last window closes. */
internal class FocusQueue {
    var events: Handler? = null
    var windows = 0
}

/** One attachment. Only the UI thread touches the view tree and gestures. */
internal class WindowPress(
    private val focus: FocusQueue,
    private val window: WindowId,
    private val tree: ViewTreeObserver,
    initiallyFocused: Boolean,
) {
    private val focusEvents = focus.events ?: Handler(
        HandlerThread("WindowPress").apply { start() }.looper
    ).also { focus.events = it }
    private val main = Handler(Looper.getMainLooper())

    // A Binder callback is addressed to the observer registered at the
    // time of the change. Retire it at each root gain instead of matching
    // counts. One root gain may represent several losses and regains.
    // Cover the handoff synchronously, including the very first DOWN on
    // a new sheet. Android binds callbacks to the creating thread. This
    // listener runs on main, while the long-lived one runs on focusEvents.
    private class Interval(private val window: WindowId) : WindowId.FocusObserver() {
        // Loss and regain can straddle the handoff. Both registrations
        // must close the same interval, even if gain arrives on another
        // thread. An unpaired gain can be the initial root gain itself.
        @Volatile var since = 0L
            private set

        @Synchronized
        override fun onFocusLost(token: WindowId?) {
            // A temporary loss queued on main can run *after* the new
            // observer received its gain. Never let a pre-loss press
            // through, but don't wait for another gain in a focused window.
            // The callback token can be null after unregister. This interval
            // is still bound to the same window as its replacement.
            since = if (window.isFocused) SystemClock.uptimeMillis() + 1 else Long.MAX_VALUE
        }

        @Synchronized
        override fun onFocusGained(token: WindowId?) {
            if (since == Long.MAX_VALUE) since = SystemClock.uptimeMillis() + 1
        }
    }

    private class Observer(private val owner: Interval) : WindowId.FocusObserver() {
        override fun onFocusLost(token: WindowId?) = owner.onFocusLost(token)
        override fun onFocusGained(token: WindowId?) = owner.onFocusGained(token)
    }

    private var observer: Observer? = null
    private var interval = Interval(window)
    // A new canvas can attach to an already focused window while input
    // for the previous attachment is still waiting to be dispatched.
    private var regained = if (initiallyFocused) SystemClock.uptimeMillis() else Long.MAX_VALUE
    private var pressedAt = 0L
    private var interruptions = 0L
    private var atPress = 0L

    private val listener = ViewTreeObserver.OnWindowFocusChangeListener { gained ->
        interruptions++
        // No earlier observation can move this boundary back. A DOWN
        // queued after one observed gain can still span a second trip
        // whose Binder notifications haven't arrived, even at idle.
        regained = if (gained) SystemClock.uptimeMillis() else Long.MAX_VALUE
        if (gained) observe(Interval(window))
    }

    private fun observe(next: Interval) {
        window.registerFocusObserver(next)
        interval = next
        focusEvents.post {
            val retired = observer
            observer = Observer(next).also(window::registerFocusObserver)
            window.unregisterFocusObserver(next)
            retired?.let(window::unregisterFocusObserver)
        }
    }

    init {
        focus.windows++
        tree.addOnWindowFocusChangeListener(listener)
        observe(interval)
    }

    fun begin(downTime: Long) {
        atPress = interruptions
        pressedAt = downTime
    }

    fun cancel() {
        interruptions++
        pressedAt = 0L
    }

    fun afterFocusEvents(activate: () -> Unit) {
        // A later DOWN must not replace a completed tap or its target.
        val start = pressedAt
        val expected = atPress
        focusEvents.post {
            main.post {
                // Let the window root process pending input even when
                // Binder hasn't delivered anything to the observer yet.
                Looper.myQueue().addIdleHandler {
                    if (interruptions == expected && start >= regained &&
                        start >= interval.since && window.isFocused
                    ) activate()
                    false
                }
            }
        }
    }

    fun close() {
        if (tree.isAlive) tree.removeOnWindowFocusChangeListener(listener)
        focusEvents.post { observer?.let(window::unregisterFocusObserver) }
        if (--focus.windows == 0) {
            focus.events = null
            // Drain pending observer handoffs and the final unregister before leaving.
            focusEvents.looper.quitSafely()
        }
    }
}
