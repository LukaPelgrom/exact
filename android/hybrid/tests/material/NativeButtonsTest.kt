package exact.android

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Rect
import android.os.Looper
import android.os.SystemClock
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import exact.android.images.ImageStore
import java.time.Duration
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29, 36, 37], manifest = Config.NONE, qualifiers = "mdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NativeButtonsTest {
    private val controller = Robolectric.buildActivity(Activity::class.java).setup()
    private val activity = controller.get()
    private val sent = mutableListOf<Int>()
    private val scene = SceneState()
    private val images = ImageStore(activity, activity.assets, HttpTransport({ error("No HTTP") }, false), { it }) {}
    private val page = FieldScrollLayout(activity)
    private val canvas = canvas()
    private val controls = mountControls(page, scene, canvas) { _, _, _ -> error("The canvas sends the press") }
    private val image = Bitmap.createBitmap(320, 240, Bitmap.Config.ARGB_8888)

    // A toolbar with two symbol buttons.
    private val bar = node(1, 0) { width = 320f; height = 48f; role = 85 }
    private val back = button(2, 0f)
    private val share = button(4, 272f)

    init {
        bar.children = intArrayOf(back.id, share.id)
        scene.roots = intArrayOf(bar.id)
        page.addView(canvas)
        activity.setContentView(controls)
        controller.windowFocusChanged(true)
        update()
    }

    @After fun finish() {
        images.shutdown()
        controller.pause().stop().destroy()
    }

    private fun canvas(root: Int = 0) = ExactCanvasView(
        activity, scene, TextMeasurer(1f), images, ExactVectorRenderer(activity.assets), ExactThemeState(),
        { _, id, _ -> sent.add(id) }, { _, _ -> }, { _, _, _, _, _ -> }, {},
    ).apply { renderRootOverride = root }

    private fun node(id: Int, parent: Int, change: SceneNode.() -> Unit) = SceneNode(id).apply {
        parentId = parent
        change()
        scene.nodes[id] = this
    }

    private fun button(id: Int, at: Float) = node(id, bar.id) {
        kind = KIND_PRESSABLE
        role = ROLE_BUTTON
        flags = FLAG_PRESSABLE
        label = "Action $id"
        x = at
        width = 48f
        height = 48f
        children = intArrayOf(id + 1)
    }.also {
        node(id + 1, id) {
            kind = KIND_IMAGE
            x = 14f
            y = 14f
            width = 20f
            height = 20f
            textFlags = 16
            textColor = Color.RED
            imageUrl = "exact-vec:0,0,20,20,1:M0,0;L0,20;L20,20;L20,0;Z"
        }
    }

    /** Give the canvas a new scene and draw a frame of it. */
    private fun update(target: ExactCanvasView = canvas) {
        change(target)
        // The highlight fades in.
        repeat(2) {
            image.eraseColor(Color.TRANSPARENT)
            target.draw(Canvas(image))
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
        }
    }

    private fun change(target: ExactCanvasView = canvas) {
        scene.revision++
        scene.axTopologyChanged = true
        target.onSceneUpdated()
    }

    private fun views(target: ExactCanvasView = canvas) =
        (0 until target.childCount).map(target::getChildAt).filterIsInstance<NativeButtons.Face>()

    private fun view(id: Int) = views().single { it.tag == id }

    private fun ids() = views().map { it.tag as Int }.sorted()

    private var down = 0L

    private fun key(action: Int, code: Int = KeyEvent.KEYCODE_ENTER, repeat: Int = 0, target: View = controls): List<Int> {
        SystemClock.sleep(2)
        if (action == KeyEvent.ACTION_DOWN && repeat == 0) down = SystemClock.uptimeMillis()
        target.dispatchKeyEvent(KeyEvent(down, SystemClock.uptimeMillis(), action, code, repeat))
        settle()
        return sent.toList().also { if (action == KeyEvent.ACTION_UP) sent.clear() }
    }

    /** A press waits until the window's focus events have arrived. */
    private fun settle() {
        val done = CountDownLatch(1)
        checkNotNull(scene.focus.events).post { done.countDown() }
        assertTrue(done.await(3, TimeUnit.SECONDS))
        repeat(3) { shadowOf(Looper.getMainLooper()).idle() }
    }

    private fun leave() {
        controller.windowFocusChanged(false)
        controller.windowFocusChanged(true)
        settle()
    }

    @Test fun aKeyPressesTheFocusedButton() {
        assertEquals(listOf(2, 4), ids())
        val view = view(share.id)
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO, view.importantForAccessibility)
        assertEquals(listOf(272, 0, 320, 48), listOf(view.left, view.top, view.right, view.bottom))
        assertTrue(view.requestFocusFromTouch())
        for (code in listOf(KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_DPAD_CENTER)) {
            assertEquals(emptyList<Int>(), key(KeyEvent.ACTION_DOWN, code))
            assertEquals(listOf(share.id), key(KeyEvent.ACTION_UP, code))
        }

        // A new name can mean another action, also before the next frame. It waits for its own key.
        val word = node(9, share.id) { kind = KIND_TEXT; text = "Save"; width = 40f; height = 20f }
        share.children = intArrayOf(word.id)
        share.label = ""
        update()
        val rename = { label: String, text: String -> share.label = label; word.text = text }
        rename("A B", "")
        for ((label, text) in listOf("" to "Delete", "Remove" to "", "A B" to "C", "A" to "B C")) {
            key(KeyEvent.ACTION_DOWN)
            rename(label, text)
            change()
            assertEquals("Renamed to $label, $text", emptyList<Int>(), key(KeyEvent.ACTION_UP))
        }

        // An icon without a name is known by its picture.
        val icon = scene.nodes.getValue(share.id + 1)
        val picture = icon.imageUrl
        rename("", "")
        share.children = intArrayOf(icon.id)
        update()
        for (other in listOf("exact-vec:0,0,20,20,1:M0,0;L9,9;Z", picture)) {
            key(KeyEvent.ACTION_DOWN)
            icon.imageUrl = other
            change()
            assertEquals(emptyList<Int>(), key(KeyEvent.ACTION_UP))
        }
        key(KeyEvent.ACTION_DOWN)
        assertEquals(listOf(share.id), key(KeyEvent.ACTION_UP))
        assertTrue(view.isFocused)

        // A repeat of a held key, or another key, does not start the press again.
        key(KeyEvent.ACTION_DOWN)
        share.label = "Undo"
        change()
        key(KeyEvent.ACTION_DOWN, repeat = 1)
        key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A)
        assertEquals(emptyList<Int>(), key(KeyEvent.ACTION_UP))
        update()

        // Another window took the focus while the key was down.
        key(KeyEvent.ACTION_DOWN)
        controller.windowFocusChanged(false)
        assertEquals(emptyList<Int>(), key(KeyEvent.ACTION_UP))
        controller.windowFocusChanged(true)
        settle()

        // Another window had the focus after the key went down, but the view has not heard of it.
        down = SystemClock.uptimeMillis()
        SystemClock.sleep(2)
        leave()
        for (action in listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) {
            controls.dispatchKeyEvent(KeyEvent(down, SystemClock.uptimeMillis(), action, KeyEvent.KEYCODE_ENTER, 0))
        }
        settle()
        assertEquals(emptyList<Int>(), sent)

        // A modal in the same window covers the page.
        share.inert = true
        change()
        key(KeyEvent.ACTION_DOWN)
        assertEquals("Before the next frame", emptyList<Int>(), key(KeyEvent.ACTION_UP))
        update()
        assertFalse(view.isFocused || view.isFocusable)
        share.inert = false
        update()
        assertTrue(view.requestFocusFromTouch())

        // A sheet has a window of its own. The page keeps its focus until the sheet closes.
        canvas.isAnnouncementSurfaceActive = { false }
        share.inert = true
        update()
        assertTrue(view.isFocused)
        key(KeyEvent.ACTION_DOWN)
        assertEquals(emptyList<Int>(), key(KeyEvent.ACTION_UP))
        canvas.isAnnouncementSurfaceActive = { true }
        share.inert = false
        update()
        key(KeyEvent.ACTION_DOWN)
        assertEquals(listOf(share.id), key(KeyEvent.ACTION_UP))
    }

    @Test fun theFocusStaysWithItsButton() {
        val view = view(share.id)
        assertTrue(view.requestFocusFromTouch())
        val search = button(6, 224f)
        bar.children = intArrayOf(search.id, share.id, back.id)
        share.x = 176f
        update()
        assertEquals(listOf(2, 4, 6), ids())
        assertSame(view, view(share.id))
        assertTrue(view.isFocused)
        assertEquals(176, view.left)

        // A change of the theme sends the whole scene again, in new objects.
        button(share.id, 176f)
        update()
        assertSame(view, view(share.id))
        assertTrue(view.isFocused)
        key(KeyEvent.ACTION_DOWN)
        assertEquals(listOf(share.id), key(KeyEvent.ACTION_UP))
    }

    @Test fun theKeyboardGoesFromActionToAction() {
        assertTrue(canvas.isFocused || canvas.requestFocusFromTouch())
        update()
        assertEquals("The canvas highlights the page", 0, image.getPixel(160, 100))
        val arrow = canvas.focusSearch(View.FOCUS_DOWN) as NativeButtons.Face
        assertEquals(back.id, arrow.tag)
        assertSame(view(back.id), canvas.focusSearch(View.FOCUS_FORWARD))
        assertSame(view(share.id), view(back.id).focusSearch(View.FOCUS_RIGHT))
        assertSame(view(share.id), view(back.id).focusSearch(View.FOCUS_FORWARD))
        assertSame("The canvas is a stop", view(back.id), view(share.id).focusSearch(View.FOCUS_FORWARD))

        // A field stands on its own above the canvas. Its place is where the scene has it.
        val name = node(6, bar.id) { kind = KIND_FIELD; x = 60f; width = 200f; height = 40f }
        scene.editableIds.add(name.id)
        bar.children = intArrayOf(back.id, name.id, share.id)
        val fields = ExactFieldHost(
            activity, activity.packageName, page, scene, canvas, onDispatchText = { _, _, _, _, _, _ -> },
            onDispatchSubmit = { _, _, _, _, _, _ -> }, onDispatchFocus = { _, _, _, _ -> },
        )
        fields.sync(darkMode = false)
        update()
        val field = fields.bindings.getValue(name.id).view
        assertSame(field, view(back.id).focusSearch(View.FOCUS_FORWARD))
        assertSame(view(share.id), field.focusSearch(View.FOCUS_FORWARD))
        assertSame(field, view(share.id).focusSearch(View.FOCUS_BACKWARD))

        // The scene keeps a removed node's object for its next node.
        val old = view(share.id)
        scene.nodes.remove(share.id)
        share.reset(20)
        share.apply { parentId = bar.id; kind = KIND_BOX; x = 272f; width = 48f; height = 48f; bgColor = Color.WHITE }
        scene.nodes[share.id] = share
        bar.children = intArrayOf(back.id, share.id)
        update()
        assertEquals(listOf(back.id), ids())
        assertFalse(old in views())

        bar.children = intArrayOf()
        update()
        val stops = arrayListOf<View>()
        page.addFocusables(stops, View.FOCUS_FORWARD)
        assertFalse("A page without actions has the canvas as a stop", canvas in stops)
    }

    @Test fun theHighlightIsPartOfTheScene() {
        share.bgColor = Color.WHITE
        share.radiusTL = 24f
        update()
        val before = image.copy(Bitmap.Config.ARGB_8888, false)
        fun changed(x: Int, y: Int) = image.getPixel(272 + x, y) != before.getPixel(272 + x, y)
        val view = view(share.id)
        assertTrue(view.requestFocusFromTouch())
        repaints(true) { canvas.onDescendantInvalidated(view, view) }
        update()
        assertTrue("The focus is not visible", changed(40, 40) && changed(24, 24))
        assertFalse("The highlight leaves the button's corner", changed(1, 1))
        assertFalse("The highlight leaves the button", image.getPixel(260, 24) != before.getPixel(260, 24))
        repaints(false) { canvas.draw(Canvas(image)) }

        // The part that is in sight has its whole highlight.
        bar.clipEnabled = true
        bar.clipX = 292f
        bar.clipW = 28f
        bar.clipH = 48f
        update()
        assertEquals(292, view.left)
        assertTrue(changed(40, 40))
        assertEquals("The highlight is not the button's", listOf(48, 48), listOf(view.width, view.height))
        val sight = Rect().also(view::getFocusedRect)
        assertEquals("The arrow keys go by a part out of sight", Rect(0, 0, 28, 48), sight)
        bar.clipEnabled = false

        // What lies above the button in the scene lies above its highlight.
        node(9, 0) { x = 272f; width = 24f; height = 48f; bgColor = Color.BLUE }
        scene.roots = intArrayOf(bar.id, 9)
        update()
        assertEquals(Color.BLUE, image.getPixel(292, 40))
        assertTrue(changed(40, 40))
        scene.roots = intArrayOf(bar.id)

        // A native button and a plain box show the focus too, and so does an action that a child covers.
        node(9, share.id) { width = 48f; height = 48f; bgColor = Color.GREEN }
        share.radiusTL = 0f
        for ((kind, content, color) in listOf(
            Triple(KIND_BUTTON, intArrayOf(), Color.WHITE), Triple(KIND_BOX, intArrayOf(), Color.WHITE),
            Triple(KIND_BOX, intArrayOf(9), Color.GREEN),
        )) {
            share.kind = kind
            share.children = content
            update()
            assertTrue(image.getPixel(312, 40) != color)
        }

        // The view loses the focus while the canvas matches it to the scene.
        share.inert = true
        repaints(true) { canvas.draw(Canvas(image)) }
        assertFalse(view.isFocused)
    }

    private fun repaints(expected: Boolean, action: () -> Unit) {
        share.renderDirty = false
        shadowOf(canvas).clearWasInvalidated()
        action()
        assertEquals("A new recording of the row", expected, share.renderDirty)
        assertEquals("Another frame", expected, shadowOf(canvas).wasInvalidated())
    }

    @Test fun onlyAnActionTheCanvasShowsTakesTheFocus() {
        fun gone(why: String, change: SceneNode.() -> Unit, undo: SceneNode.() -> Unit) {
            share.change()
            update()
            assertEquals(why, listOf(back.id), ids())
            share.undo()
            update()
            assertEquals(listOf(back.id, share.id), ids())
        }
        gone("Disabled", { flags = FLAG_PRESSABLE or FLAG_DISABLED }, { flags = FLAG_PRESSABLE })
        gone("No pointer events", { textFlags = 32 }, { textFlags = 0 })
        gone("Not an action", { flags = 0 }, { flags = FLAG_PRESSABLE })
        gone("Off the screen", { y = 4000f }, { y = 0f })
        bar.kind = KIND_TEXT
        update()
        assertEquals("Links in a paragraph", emptyList<Int>(), ids())
    }

    @Test fun theCanvasKeepsTheTouches() {
        for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
            val event = MotionEvent.obtain(100, 100, action, 300f, 24f, 0)
            assertTrue(controls.dispatchTouchEvent(event))
            event.recycle()
        }
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf(share.id), sent)
        assertFalse(view(share.id).isFocused)
    }

    @Test fun aSheetHasItsOwnViews() {
        val sheet = node(8, 0) {
            flags = FLAG_DIALOG_ROOT
            children = intArrayOf(bar.id)
            width = 320f
            height = 200f
        }
        bar.parentId = sheet.id
        scene.roots = intArrayOf(sheet.id)
        val surface = canvas(sheet.id)
        page.addView(surface)
        shadowOf(Looper.getMainLooper()).idle()
        update()
        update(surface)
        assertEquals("The page has the views of the sheet", emptyList<Int>(), ids())
        assertEquals(listOf(2, 4), views(surface).map { it.tag })
        val own = views(surface).last()
        assertTrue(own.requestFocusFromTouch())
        key(KeyEvent.ACTION_DOWN, target = own)
        assertEquals(listOf(share.id), key(KeyEvent.ACTION_UP, target = own))
    }
}
