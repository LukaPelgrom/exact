package exact.android

import android.content.ActivityNotFoundException
import android.view.HapticFeedbackConstants.*
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

object OpenUrlTest {
    private val feedback = listOf(
        "selection" to CLOCK_TICK,
        "impact" to KEYBOARD_TAP,
        "impact-light" to CONTEXT_CLICK,
        "impact-medium" to KEYBOARD_TAP,
        "impact-heavy" to LONG_PRESS,
        "impact-soft" to CONTEXT_CLICK,
        "impact-rigid" to KEYBOARD_TAP,
        "success" to CONFIRM,
        "warning" to REJECT,
        "error" to REJECT,
    )
    private val batch = listOf(LONG_PRESS) + feedback.map { it.second } + LONG_PRESS

    private val dropped = listOf("pause", "finish", "destroy", "session-changed")

    private fun checkHaptics(activity: ExactActivity, h: Long, app: Long, mode: String) {
        val view = activity.window.decorView
        val queued = mutableListOf<Runnable>()
        activity.posted = queued
        var active = true
        repeat(2) { activity.drainActions(h, app) { active } }
        activity.posted = null
        check(queued.size == (if (mode == "command") 2 else 1) && view.played.isEmpty())
        if (mode == "pause") activity.onPause()
        activity.isFinishing = mode == "finish"
        activity.isDestroyed = mode == "destroy"
        active = mode != "session-changed"
        queued.forEach(Runnable::run)
        activity.isFinishing = false
        activity.isDestroyed = false
        val expected = if (mode in dropped) emptyList() else batch
        check(view.played == expected) { "$mode played ${view.played}" }
    }

    private fun checkResume(activity: ExactActivity, h: Long, press: () -> Unit) {
        val view = activity.window.decorView
        view.played.clear()
        val queued = mutableListOf<Runnable>()
        activity.posted = queued
        fun turn(beforeDrain: () -> Unit = {}) {
            press()
            check(Native.takeDelta(h) == null)
            beforeDrain()
            activity.drainHaptics(h) { true }
        }
        fun checkFreshTurn() {
            turn()
            check(view.played == batch) { "fresh turn played ${view.played}" }
            view.played.clear()
        }

        repeat(3) { turn() }
        activity.onPause()
        repeat(3) { turn() }
        activity.onResume()
        activity.runOwner()
        queued.forEach(Runnable::run)
        check(queued.size == 3) { "queued ${queued.size} batches across pause" }
        check(view.played.isEmpty()) { "resume replayed ${view.played}" }
        activity.posted = null
        checkFreshTurn()

        // Resume while the owner is still in the turn that committed the cues.
        for (paused in listOf(false, true)) {
            if (paused) activity.onPause()
            turn {
                if (!paused) activity.onPause()
                activity.onResume()
            }
            activity.runOwner()
            check(view.played.isEmpty()) { "delayed drain (paused=$paused) replayed ${view.played}" }
            checkFreshTurn()
        }
    }

    @JvmStatic fun main(args: Array<String>) {
        check(args[2].split(",") == feedback.map { it.first }) { "HAPTIC_KINDS changed to ${args[2]}" }
        for (code in Byte.MIN_VALUE..Byte.MAX_VALUE) {
            val current = feedback.getOrNull(code)?.second
            val api29 = when (code) {
                7 -> VIRTUAL_KEY
                8, 9 -> LONG_PRESS
                else -> current
            }
            val api34 = if (code == 0) SEGMENT_TICK else current
            check(hapticFeedback(code.toByte(), 29) == api29) { "haptic code $code on API 29" }
            check(hapticFeedback(code.toByte(), 30) == current) { "haptic code $code on API 30" }
            check(hapticFeedback(code.toByte(), 34) == api34) { "haptic code $code on API 34" }
        }
        check(hapticFeedback(0, 33) == CLOCK_TICK)
        for (scheme in listOf("http", "https", "mailto", "tel", "editor", "own+app")) {
            check(openUrlScheme(scheme.uppercase() + "://example.com") == scheme)
        }
        check(openUrlScheme("app-settings:") == "app-settings")
        check(openUrlScheme("https://例え.test:8443/🚀") == "https")
        check(openUrlScheme("http://[::1]:80/") == "http")
        check(openUrlScheme("tel:+123") == "tel")
        val invalid = listOf(
            "/relative", "APP-SETTINGS:", "app-settings://other", "1bad:x", "https://%zz",
            "https:example.com", "http:/missing", "https://:443", "https://example.com:bad",
            "https://example.com:65536", "http://example.com:-1", "http://example.com:+80",
            "https://例え.test:bad", "tel:%20",
        ) + (prohibited + "unknown").map { it.uppercase() + ":payload" }
        val accepted = invalid.filter { openUrlScheme(it) != null }
        check(accepted.isEmpty()) { "Unexpectedly accepted $accepted" }
        System.load(args[0])
        val waker = object : AuthFenceWaker {
            override fun onAuthFenceWake() {}
        }
        val signedOut = setOf("sign-out", "sign-out-queued")
        val ids = args.drop(3).map { it.toInt() }
        for (mode in listOf("command", "ack", "refuse", "errors") + dropped + signedOut) {
            val plan = File(args[1], if (mode == "command") "command.plan" else "update.plan").readBytes()
            val app = urlApp(plan, null)
            check(app != 0L && urlApp(plan, app) == app && Native.appAuthEpoch(app) == 0L)
            val h = Native.createInApp(app, 1, true, false, "/", null, null, 390f, 844f, 16f, 0f, 0f, 0f, 0f, true, Measurer, waker)
            try {
                check(h != 0L)
                val activity = ExactActivity()
                activity.onResume()
                activity.runOwner()
                var active = true
                fun drain() = activity.drainActions(h, app) { active }
                if (mode == "finish") activity.onLaunch = { activity.isFinishing = true }
                if (mode == "errors") activity.onLaunch = { intent ->
                    val data = intent.data.text
                    if (data.startsWith("package:")) throw ActivityNotFoundException(data)
                    if (data.startsWith("https:")) throw SecurityException(data)
                }
                fun delta() = ByteBuffer.wrap(checkNotNull(Native.takeDelta(h))).order(ByteOrder.LITTLE_ENDIAN)
                fun signOut(rev: Long) {
                    check(Native.press(h, rev, ids[2], ids[3], 20))
                    check(Native.appAuthEpoch(app) == 1L) { "sign-out left epoch ${Native.appAuthEpoch(app)}" }
                }
                val first = delta()
                val rev = first.long
                val gen = first.int
                check(Native.acknowledgeDelta(h, Native.inFlightSeq(h), rev, gen))
                check(Native.press(h, rev, ids[0], ids[1], 10))
                val next = Native.takeDelta(h)
                checkHaptics(activity, h, app, mode)
                if (mode == "command") {
                    check(next == null)
                } else {
                    val frame = ByteBuffer.wrap(checkNotNull(next)).order(ByteOrder.LITTLE_ENDIAN)
                    val seq = Native.inFlightSeq(h)
                    val revision = frame.long
                    val generation = frame.int
                    check(!Native.acknowledgeDelta(h, seq + 1, revision, generation))
                    drain()
                    check(activity.launched.isEmpty())
                    if (mode != "refuse") {
                        check(Native.acknowledgeDelta(h, seq, revision, generation))
                    } else {
                        check(Native.refuseDelta(h, seq, revision, generation))
                    }
                    if (mode == "sign-out") signOut(revision)
                    if (mode == "sign-out-queued" || mode == "pause") {
                        val queued = mutableListOf<Runnable>()
                        activity.posted = queued
                        drain()
                        activity.posted = null
                        check(queued.size == 1) { "drain queued ${queued.size}" }
                        if (mode == "pause") active = false else signOut(revision)
                        queued.forEach(Runnable::run)
                        active = true
                    }
                }
                drain()
                drain()
                val expected = listOf(
                    "android.settings.APPLICATION_DETAILS_SETTINGS" to "package:org.exact.settings",
                    "android.intent.action.VIEW" to "https://example.com",
                    "android.intent.action.VIEW" to "editor://item/🚀",
                )
                val delivered = when (mode) {
                    "refuse", "pause", in signedOut -> emptyList()
                    "finish" -> expected.take(1)
                    "errors" -> expected.takeLast(1)
                    else -> expected
                }
                check(activity.launched == delivered) { "$mode delivered ${activity.launched}" }
                if (mode == "command") {
                    var time = 10L
                    checkResume(activity, h) { check(Native.press(h, rev, ids[0], ids[1], ++time)) }
                }
            } finally {
                Native.destroy(h)
                Native.appDestroy(app)
            }
        }
    }
}
