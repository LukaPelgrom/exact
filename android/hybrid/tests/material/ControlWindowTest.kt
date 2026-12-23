package exact.android

import android.app.Activity
import android.os.Looper
import android.os.SystemClock
import android.widget.FrameLayout
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.concurrent.TimeUnit
import java.util.concurrent.CountDownLatch

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29, 36, 37], manifest = Config.NONE)
class ControlWindowTest {
    @Test fun releaseOnReturnToTheSameWindow() {
        val controller = Robolectric.buildActivity(Activity::class.java).setup()
        val page = FrameLayout(controller.get())
        controller.get().setContentView(page)
        controller.windowFocusChanged(true)
        shadowOf(Looper.getMainLooper()).idle()
        val window = checkNotNull(page.windowId)
        val scene = SceneState()
        val item = SceneNode(21).apply { flags = FLAG_PRESSABLE }
        scene.nodes[item.id] = item
        scene.roots = intArrayOf(item.id)
        var calls = 0
        val press = NativePress(scene, { page.hasWindowFocus() }, { error("unguarded release") }) { _, _, _ -> calls++ }
        press.attach(page, scene.focus)
        val events = checkNotNull(scene.focus.events)
        fun settle() {
            val done = CountDownLatch(1)
            events.post { done.countDown() }
            check(done.await(3, TimeUnit.SECONDS))
            repeat(3) { shadowOf(Looper.getMainLooper()).idle() }
        }
        try {
            val sheet = NativePress(scene, { true }, { it() }) { _, _, _ -> error("unexpected click") }
            sheet.attach(page, scene.focus)
            try {
                check(scene.focus.events === events)
            } finally {
                sheet.detach()
            }
            settle()
            check(window.isFocused) { "WindowId missing focus" }
            for ((index, leave) in listOf(false, true, false).withIndex()) {
                SystemClock.sleep(2)
                val click = press.begin(item)
                if (leave) {
                    controller.windowFocusChanged(false)
                    controller.windowFocusChanged(true)
                }
                click()
                settle()
                check(calls == listOf(1, 1, 2)[index]) { "Wrong activation count $calls" }
            }
        } finally {
            press.detach()
            controller.pause().stop().destroy()
        }
        check(scene.focus.events == null)
        events.looper.thread.join(3000)
        check(!events.looper.thread.isAlive) { "Focus queue survived the last window" }
    }
}
