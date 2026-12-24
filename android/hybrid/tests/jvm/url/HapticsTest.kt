package exact.android

import android.view.HapticFeedbackConstants.LONG_PRESS
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** An app that calls `haptic` and never `openURL` links the URL stub beside the haptic bridge. */
object HapticsTest {
    @JvmStatic fun main(args: Array<String>) {
        System.load(args[0])
        val plan = File(args[1], "command.plan").readBytes()
        check(!EXACT_OPEN_URL && ACTION_COMMANDS && urlApp(plan, null) == 0L)
        val app = Native.appCreate(plan)
        val waker = object : AuthFenceWaker {
            override fun onAuthFenceWake() {}
        }
        val h = Native.createInApp(app, 1, true, false, "/", null, null, 390f, 844f, 16f, 0f, 0f, 0f, 0f, true, Measurer, waker)
        try {
            val activity = ExactActivity()
            activity.onResume()
            activity.runOwner()
            val first = ByteBuffer.wrap(checkNotNull(Native.takeDelta(h))).order(ByteOrder.LITTLE_ENDIAN)
            val rev = first.long
            check(Native.acknowledgeDelta(h, Native.inFlightSeq(h), rev, first.int))
            check(Native.press(h, rev, args[3].toInt(), args[4].toInt(), 10))
            check(Native.takeDelta(h) == null)
            repeat(2) { activity.drainActions(h, app) { true } }
            val played = activity.window.decorView.played
            check(played.size == args[2].toInt() && played.first() == LONG_PRESS) { "played $played" }
            check(activity.launched.isEmpty())
        } finally {
            Native.destroy(h)
            Native.appDestroy(app)
        }
    }
}
